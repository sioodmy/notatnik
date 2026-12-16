use crate::rich_doc::{DocSelection, media_id_from_line, plain_snippet};
use crate::rich_editor::RichEditor;
use crate::*;
use notatnik_core::note_links::{NoteLink, PositionLink, subnote_line};
use std::sync::{Arc, OnceLock};

pub struct LinkSearch {
    pub source: Entity<RichEditor>,
    pub note: Note,
    pub preview_scroll: UniformListScrollHandle,
    pub preview: bool,
}

pub(crate) struct CachedParent {
    note_id: String,
    book_id: String,
    hidden: bool,
    parent: Option<(usize, usize)>,
}

impl Notebook {
    pub fn open_link_search(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return;
        };
        let mut note = draft.original.clone();
        note.title = draft.title.read(cx).value().to_string();
        note.body = draft.body.read(cx).value_ref().into();
        note.emoji.clone_from(&draft.emoji);
        note.media.clone_from(&draft.media);
        if note.id.is_empty() {
            note.id = uuid::Uuid::nil().to_string();
        }
        note.modified = i64::MAX;
        self.link_search = Some(LinkSearch {
            source: draft.body.clone(),
            note,
            preview_scroll: UniformListScrollHandle::default(),
            preview: false,
        });
        self.insert_open = false;
        self.query
            .update(cx, |query, cx| query.set_value("", w, cx));
        self.show(Panel::Search, w, cx);
    }

    pub fn search_result_note(&self, id: &str) -> Option<&Note> {
        if let Some(search) = &self.link_search {
            if id == search.note.id {
                return Some(&search.note);
            }
            return self
                .note(id)
                .filter(|note| note.book_id == search.note.book_id);
        }
        self.note(id)
    }

    pub fn scroll_link_preview(&self) {
        if let Some(search) = &self.link_search {
            let line = self.matches.get(self.cursor).map_or(0, |hit| hit.line);
            search
                .preview_scroll
                .scroll_to_item(line.saturating_sub(2), ScrollStrategy::Top);
        }
    }

    pub fn choose_search_result(&mut self, hit: &Hit, w: &mut Window, cx: &mut Cx) {
        if self.link_search.is_some() {
            self.insert_link_to(&hit.id, hit.line, w, cx);
        } else {
            self.jump(hit, w, cx);
        }
    }

    fn insert_link_to(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        let Some(search) = &self.link_search else {
            return;
        };
        let Some(draft) = self.draft.as_ref().filter(|draft| {
            draft.body == search.source
                && !draft.read_only
                && self.writable(&draft.original.book_id)
        }) else {
            self.dismiss(w, cx);
            return;
        };
        let Some(note) = self.search_result_note(id) else {
            return;
        };
        let local = id == search.note.id;
        let raw = if line == 0 {
            ""
        } else {
            let Some(raw) = note.body.split('\n').nth(line - 1) else {
                return;
            };
            raw
        };
        let private_target = note.hidden && !draft.original.hidden;
        let label = if private_target {
            self.t("Prywatna notatka", "Private note").into()
        } else {
            self.link_line_label(note, raw)
        };
        let target_id = if local {
            draft.original.id.clone()
        } else {
            id.to_owned()
        };
        let mut link = PositionLink::new(target_id, line, raw, &label);
        link.preview = search.preview;
        if private_target {
            link.anchor.clear();
        }
        let editor = draft.body.clone();
        self.dismiss(w, cx);
        editor.update(cx, |editor, cx| {
            editor.insert_link(NoteLink::Position(link), w, cx)
        });
    }

    pub fn create_subnote(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(search) = &self.link_search else {
            return;
        };
        let Some(draft) = self.draft.as_ref().filter(|draft| {
            draft.body == search.source
                && !draft.read_only
                && self.writable(&draft.original.book_id)
        }) else {
            return;
        };
        if self.busy.is_some() || self.live_sent.is_some() {
            return;
        }

        let title: String = self
            .query
            .read(cx)
            .value()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(200)
            .collect();
        let label = if title.is_empty() {
            self.t("Podnotatka", "Subnote")
        } else {
            &title
        };
        let id = uuid::Uuid::new_v4();
        let mut link = PositionLink::new(id.to_string(), 0, "", label);
        link.subnote = true;
        link.preview = search.preview;

        let base = draft.original.clone();
        let mut parent = self.changed(cx).unwrap_or_else(|| base.clone());
        let mut doc = draft.body.read(cx).doc.clone();
        // Keep the current draft and its undo history intact if the write fails.
        // Insert beside selected text so creating a child preserves existing content.
        doc.selection = DocSelection::collapsed(doc.selection.ordered().1);
        doc.insert_link(NoteLink::Position(link), &self.db.settings.language);
        parent.body = doc.to_markdown().into();
        self.send(
            Effect::CreateSubnote(id),
            Job::CreateSubnote(parent, Box::new(base), id, title),
            cx,
        );
        if self.busy.is_none() {
            return;
        }
        self.dismiss(w, cx);
        w.blur(cx);
    }

    pub fn subnote_parent(&self, note: &Note) -> Option<(&Note, usize)> {
        if note.id.is_empty() {
            return None;
        }
        let mut cache = self.subnote_parent_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && cached.note_id == note.id
            && cached.book_id == note.book_id
            && cached.hidden == note.hidden
        {
            return cached
                .parent
                .map(|(index, line)| (&self.db.notes[index], line));
        }
        let parent = self
            .db
            .notes
            .iter()
            .enumerate()
            .filter(|(_, parent)| {
                parent.id != note.id
                    && parent.book_id == note.book_id
                    && (note.hidden || !parent.hidden)
            })
            .find_map(|(index, parent)| {
                subnote_line(&parent.body, &note.id).map(|line| (index, line))
            });
        *cache = Some(CachedParent {
            note_id: note.id.clone(),
            book_id: note.book_id.clone(),
            hidden: note.hidden,
            parent,
        });
        parent.map(|(index, line)| (&self.db.notes[index], line))
    }

    pub fn note_preview_card(
        &self,
        source: &Note,
        draft: Option<&Draft>,
        position: (usize, usize),
        link: &PositionLink,
        cx: &Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let local = link.note_id.is_empty() || link.note_id == source.id;
        let target = if local {
            Some(source)
        } else {
            self.note(&link.note_id)
                .filter(|note| note.book_id == source.book_id && (source.hidden || !note.hidden))
        };
        let live = draft.filter(|_| local);
        let title = live
            .map(|draft| draft.title.read(cx).value().to_string())
            .or_else(|| target.map(|note| note.title.clone()))
            .unwrap_or_else(|| link.label.clone());
        let emoji = live
            .map(|draft| draft.emoji.as_str())
            .or_else(|| target.map(|note| note.emoji.as_str()));
        let title = if title.trim().is_empty() {
            self.t("Bez tytułu", "Untitled").to_owned()
        } else {
            title
        };
        let text = live
            .map(|draft| draft.body.read(cx).value_ref())
            .or_else(|| target.map(|note| note.body.as_ref()));
        let line = text.map_or(0, |body| link.resolve(body));
        let mut excerpt = col().w_full().gap(px(2.));
        if let (Some(target), Some(body)) = (target, text) {
            let media = live.map_or(target.media.as_slice(), |draft| draft.media.as_slice());
            let mut rows = body
                .lines()
                .skip(line.saturating_sub(1))
                .take(32)
                .filter_map(|raw| {
                    let raw = &raw[..raw.floor_char_boundary(raw.len().min(1024))];
                    let label = if let Some(id) = media_id_from_line(raw) {
                        let media = media.iter().find(|media| media.id == id)?;
                        if media.title.trim().is_empty() {
                            self.t("Załącznik", "Attachment").to_owned()
                        } else {
                            media.title.clone()
                        }
                    } else {
                        plain_snippet(raw, &self.db.settings.language, false)
                    };
                    (!label.trim().is_empty()).then_some(label)
                })
                .take(3)
                .peekable();
            if rows.peek().is_none() {
                excerpt = excerpt.child(div().child(self.t("Pusta notatka", "Empty note")));
            } else {
                excerpt = excerpt.children(rows.map(|text| div().truncate().child(text)));
            }
        } else {
            excerpt =
                excerpt.child(div().child(self.t("Podgląd niedostępny", "Preview unavailable")));
        }

        let link = NoteLink::Position(link.clone());
        let open = link.clone();
        let target_id = target.map(|note| note.id.clone());
        let content = col()
            .w_full()
            .gap(px(7.))
            .child(
                row()
                    .w_full()
                    .gap_2()
                    .child(
                        row()
                            .size(px(30.))
                            .rounded_md()
                            .justify_center()
                            .bg(c.peach)
                            .child(match emoji.filter(|emoji| !emoji.is_empty()) {
                                Some(emoji) => div()
                                    .text_size(px(17.))
                                    .child(emoji.to_owned())
                                    .into_any_element(),
                                None => icon(I::FileText)
                                    .size(px(15.))
                                    .text_color(c.red)
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .child(title),
                    )
                    .child(icon(I::ArrowUpRight).size(px(15.)).text_color(c.dim)),
            )
            .child(
                excerpt
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(c.dim),
            );

        col()
            .id(format!(
                "note-preview-{}-{}-{}",
                source.id, position.0, position.1
            ))
            .relative()
            .w_full()
            .mt(px(3.))
            .mb(px(6.))
            .rounded(px(11.))
            .border_1()
            .border_color(c.line)
            .bg(c.wash.opacity(0.52))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                btn_plain(cx, "open-note-preview", content, move |s, w, cx| {
                    if s.draft.is_some() {
                        s.follow_note_link(&open, w, cx);
                    } else if let Some(target) =
                        target_id.as_deref().and_then(|id| s.note(id)).cloned()
                    {
                        s.edit(target, Some(line), w, cx);
                    }
                })
                .w_full()
                .h_auto()
                .justify_start()
                .p_3()
                .when(draft.is_some(), |button| button.pr(px(48.)))
                .hover(|button| button.bg(c.wash)),
            )
            .when_some(draft, |card, draft| {
                let editor = draft.body.clone();
                card.child(
                    div().absolute().top(px(12.)).right(px(9.)).child(
                        tip_btn_plain(
                            cx,
                            "collapse-note-preview",
                            icon(I::Minimize2).size(px(14.)),
                            self.t("Zwiń do pigułki", "Collapse to pill"),
                            move |_, _, cx| {
                                editor.update(cx, |editor, cx| {
                                    editor.toggle_link_preview(position.0, position.1, &link, cx)
                                })
                            },
                        )
                        .size(px(28.))
                        .px_0()
                        .text_color(c.dim)
                        .hover(|button| button.bg(c.paper).text_color(c.ink)),
                    ),
                )
            })
    }

    fn link_line_label(&self, note: &Note, raw: &str) -> String {
        let label = media_id_from_line(raw)
            .and_then(|id| note.media.iter().find(|m| m.id == id))
            .map_or_else(
                || plain_snippet(raw, &self.db.settings.language, false),
                |m| m.title.clone(),
            );
        if !label.trim().is_empty() {
            label
        } else if !note.title.trim().is_empty() {
            note.title.clone()
        } else {
            self.t("Bez tytułu", "Untitled").into()
        }
    }

    pub fn link_preview_rows(&self, indices: Range<usize>, cx: &Cx) -> Vec<Div> {
        let Some(hit) = self.matches.get(self.cursor) else {
            return Vec::new();
        };
        let Some(note) = self.search_result_note(&hit.id) else {
            return Vec::new();
        };
        let c = self.colors();
        std::iter::once("")
            .chain(note.body.split('\n'))
            .enumerate()
            .skip(indices.start)
            .take(indices.len())
            .map(|(line, raw)| {
                let id = note.id.clone();
                let text = if line == 0 {
                    self.t("Początek notatki", "Start of note").into()
                } else if raw.trim().is_empty() {
                    self.t("Pusty wiersz", "Empty line").into()
                } else {
                    self.link_line_label(note, raw)
                };
                div().h(px(32.)).w_full().child(
                    btn_plain(
                        cx,
                        ("link-preview-line", line),
                        row()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(32.))
                                    .flex_none()
                                    .text_xs()
                                    .text_color(c.dim)
                                    .child(if line == 0 {
                                        "↥".into()
                                    } else {
                                        line.to_string()
                                    }),
                            )
                            .child(div().flex_1().min_w_0().truncate().text_sm().child(text))
                            .child(icon(I::ExternalLink).size(px(13.)).text_color(c.dim)),
                        move |s, w, cx| s.insert_link_to(&id, line, w, cx),
                    )
                    .w_full()
                    .h(px(30.))
                    .rounded_md()
                    .justify_start()
                    .when(line == hit.line, |row| row.bg(c.peach))
                    .hover(|row| row.bg(c.wash)),
                )
            })
            .collect()
    }

    pub fn follow_note_link(&mut self, link: &NoteLink, w: &mut Window, cx: &mut Cx) {
        match link {
            NoteLink::Heading(link) => self.follow_heading(link, w, cx),
            NoteLink::Web { url, .. } | NoteLink::Feed { url, .. } => {
                cx.open_url(url.as_str())
            }
            NoteLink::Position(link) => {
                let Some(draft) = &self.draft else { return };
                let body = if link.note_id.is_empty() || link.note_id == draft.original.id {
                    Some(draft.body.read(cx).value_ref())
                } else {
                    self.note(&link.note_id)
                        .filter(|n| n.book_id == draft.original.book_id)
                        .map(|n| n.body.as_ref())
                };
                if let Some(body) = body {
                    self.navigate_note_link(&link.note_id, link.resolve(body), w, cx);
                } else {
                    self.message = Some(
                        self.t(
                            "Miejsce w notatce jest niedostępne.",
                            "Note location unavailable.",
                        )
                        .into(),
                    );
                    cx.notify();
                }
            }
        }
    }

    pub fn navigate_note_link(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        if self.busy.is_some() {
            return;
        }
        let Some(draft) = &self.draft else { return };
        self.board = None;
        if id.is_empty() || id == draft.original.id {
            draft
                .body
                .update(cx, |ed, cx| ed.reveal_link_line(line.saturating_sub(1), cx));
            self.focus.focus(w, cx);
        } else {
            self.note_link_jump = Some((id.to_owned(), line));
            self.finish(w, cx);
        }
        cx.notify();
    }

    pub fn finish_note_link_jump(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some((id, line)) = self.note_link_jump.take()
            && let Some(note) = self.note(&id).cloned()
        {
            self.edit(note, Some(line), w, cx);
            if line > 0
                && let Some(draft) = &self.draft
            {
                draft
                    .body
                    .update(cx, |ed, cx| ed.reveal_link_line(line - 1, cx));
            }
        }
    }
}

pub struct Favicon;
impl Asset for Favicon {
    type Source = String;
    type Output = Option<Arc<RenderImage>>;

    fn load(url: String, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.background_executor().spawn(async move {
            static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
            let agent = AGENT.get_or_init(|| {
                ureq::Agent::config_builder()
                    .tls_config(
                        ureq::tls::TlsConfig::builder()
                            .provider(ureq::tls::TlsProvider::NativeTls)
                            .root_certs(ureq::tls::RootCerts::WebPki)
                            .build(),
                    )
                    .max_redirects(0)
                    .timeout_global(Some(std::time::Duration::from_secs(3)))
                    .build()
                    .into()
            });
            let bytes = agent
                .get(&url)
                .call()
                .ok()?
                .body_mut()
                .with_config()
                .limit(128 * 1024)
                .read_to_vec()
                .ok()?;
            let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(512);
            limits.max_image_height = Some(512);
            limits.max_alloc = Some(4 * 1024 * 1024);
            reader.limits(limits);
            let mut pixels = reader.decode().ok()?.thumbnail_exact(24, 24).into_rgba8();
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
        })
    }
}
