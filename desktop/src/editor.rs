use super::*;
use crate::rich_doc::{Block, BlockKind, Mark, Run, parse_block_line, parse_inline_runs};
use crate::rich_editor::{RichEditor, RichEditorEvent, RichTextBlockElement};
use gpui_component::{
    Sizable,
    button::{Button as MenuButton, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};

fn rich_text_from_runs(runs: &[Run], lang: &str, c: Colors) -> StyledText {
    let mut plain = String::new();
    let mut highlights = vec![];
    for run in runs {
        let start = plain.len();
        match run {
            Run::Text { text, marks } => {
                plain.push_str(text);
                if !marks.is_empty() {
                    let mut style = HighlightStyle::default();
                    if marks.bold {
                        style.font_weight = Some(FontWeight::BOLD);
                    }
                    if marks.italic {
                        style.font_style = Some(FontStyle::Italic);
                    }
                    if marks.strike {
                        style.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        });
                    }
                    highlights.push((start..plain.len(), style));
                }
            }
            Run::Date(tag) => {
                plain.push('\u{00A0}');
                plain.push_str(&tag.short_text(lang));
                if tag.repeat.is_some() {
                    plain.push_str(" ↻");
                }
                plain.push('\u{00A0}');
                let style = HighlightStyle {
                    color: Some(c.red.into()),
                    background_color: Some(c.peach.into()),
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                };
                highlights.push((start..plain.len(), style));
            }
        }
    }
    StyledText::new(plain).with_highlights(highlights)
}

fn line_range(body: &str, index: usize) -> Range<usize> {
    let start = body
        .split_inclusive('\n')
        .take(index)
        .map(str::len)
        .sum::<usize>();
    let len = body[start..].find('\n').unwrap_or(body.len() - start);
    start..start + len
}

impl Notebook {
    pub fn new_note(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(book) = self
            .active()
            .or_else(|| self.db.books.iter().find(|b| !b.read_only))
        else {
            return;
        };
        if book.read_only {
            return;
        }
        self.edit(
            Note {
                book_id: book.id.clone(),
                ..Default::default()
            },
            None,
            w,
            cx,
        );
    }

    pub fn jump(&mut self, target: &Hit, w: &mut Window, cx: &mut Cx) {
        if let Some(note) = self.note(&target.id).cloned() {
            self.dismiss(w, cx);
            let marker_sheet = target.media_id.as_ref().and_then(|mid| {
                note.media
                    .iter()
                    .find(|m| m.id == *mid && m.kind == "sheet")
                    .cloned()
            });
            self.edit(note, Some(target.line), w, cx);
            if let Some(sheet_block) = marker_sheet {
                self.open_sheet_at(
                    Some(sheet_block),
                    target.marker_id.clone(),
                    target.marker_y,
                    w,
                    cx,
                );
                return;
            }
            if target.line > 0
                && let Some(d) = &self.draft
            {
                let col = target.column.filter(|_| target.length.is_some());
                d.body.update(cx, |ed, cx| {
                    ed.reveal_line(target.line - 1, col, cx);
                });
            }
        }
    }

    pub fn edit(&mut self, note: Note, line: Option<usize>, w: &mut Window, cx: &mut Cx) {
        self.emoji_picker.close();
        if matches!(self.mic_mode, MicUiMode::Recording(_)) {
            self.sound(audio::Action::Stop);
        }
        self.mic_mode = MicUiMode::Idle;
        self.dictation_preview = None;
        let read_only = !self.writable(&note.book_id);
        let title = input(
            &note.title,
            self.t("Tytuł notatki", "Note title"),
            false,
            w,
            cx,
        );
        let emoji = note.emoji.clone();
        let placeholder = self.t("Zacznij pisać…", "Start writing…");
        let lang = self.db.settings.language.clone();
        let model = self.proofreading.clone();
        let body =
            cx.new(|cx| RichEditor::new(&note.body, placeholder, &lang, read_only, model, w, cx));
        cx.subscribe_in(
            &body,
            w,
            |s, _, event: &RichEditorEvent, w, cx| match event {
                RichEditorEvent::Change => {
                    s.last_input = Instant::now();
                    cx.notify();
                }
                RichEditorEvent::Suggestions => cx.notify(),
                RichEditorEvent::OpenDate { target, tag } => {
                    s.open_date(Some((target.clone(), tag.clone())), w, cx);
                }
                RichEditorEvent::RemoveMedia(ids) => {
                    if let Some(d) = s.draft.as_mut() {
                        let before = d.media.len();
                        d.media.retain(|m| !ids.contains(&m.id));
                        if d.media.len() != before {
                            d.media_changed = true;
                        }
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        if note.id.is_empty() || line == Some(0) {
            title.update(cx, |state, cx| {
                state.focus(w, cx);
                state.set_selected_range(0..note.title.len(), cx);
            });
        } else {
            self.focus.focus(w, cx);
            if let Some(n) = line.filter(|n| *n > 0) {
                body.update(cx, |ed, cx| {
                    ed.reveal_line(n - 1, None, cx);
                });
            }
        }
        self.draft = Some(Draft {
            title,
            emoji,
            body,
            media: note.media.clone(),
            media_changed: false,
            read_only,
            original: note,
        });
        self.message = None;
        self.close_after_save = false;
        cx.notify();
    }

    pub fn changed(&self, cx: &Cx) -> Option<Note> {
        let draft = self.draft.as_ref()?;
        if draft.read_only {
            return None;
        }
        let title = draft.title.read(cx).value();
        let body = draft.body.read(cx).value_ref();
        if draft.original.body == body
            && draft.original.emoji == draft.emoji
            && draft.original.title == title.as_str()
            && !draft.media_changed
        {
            return None;
        }
        let mut note = draft.original.clone();
        note.body = body.to_owned();
        note.emoji = draft.emoji.clone();
        note.title = title.to_string();
        note.media = draft.media.clone();
        Some(note)
    }

    pub fn finish(&mut self, w: &mut Window, cx: &mut Cx) {
        self.emoji_picker.close();
        if matches!(self.mic_mode, MicUiMode::Recording(_)) {
            self.sound(audio::Action::Stop);
        }
        self.mic_mode = MicUiMode::Idle;
        self.dictation_preview = None;
        if let Some(draft) = &self.draft {
            draft.body.update(cx, |ed, _| ed.stop_punctuation());
        }
        if self.live_sent.is_some() {
            self.finish_after_live = true;
            return;
        }
        if let Some(note) = self.changed(cx) {
            self.send(
                Effect::Save,
                Job::SaveDraft(
                    note,
                    Box::new(self.draft.as_ref().unwrap().original.clone()),
                ),
                cx,
            );
        } else {
            self.draft = None;
            self.dismiss(w, cx);
        }
        cx.notify();
    }

    fn toggle(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        if let Some(d) = &self.draft {
            d.body.update(cx, |ed, cx| ed.toggle_task_at(line, w, cx));
            return;
        }
        let Some(mut note) = self.note(id).cloned() else {
            return;
        };
        let range = line_range(&note.body, line);
        let replacement = match note.body[range.clone()].get(..5) {
            Some("- [ ]") => "x",
            Some("- [x]" | "- [X]") => " ",
            _ => return,
        };
        let mark = range.start + 3..range.start + 4;
        note.body.replace_range(mark, replacement);
        if !cx.reduce_motion() {
            self.task_pulse = Some((id.to_owned(), line, Instant::now()));
        }
        self.send(Effect::Refresh, Job::Save(note), cx);
    }

    fn rendered(
        &self,
        note: &Note,
        body: &str,
        media: &[Media],
        line_number: Option<usize>,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let lang = &self.db.settings.language;
        let mut lines = col()
            .flex_none()
            .w_full()
            .gap_1()
            .text_size(px(16.))
            .line_height(px(24.));
        let full = line_number.is_some();
        let body = if full {
            body
        } else {
            &body[..body.floor_char_boundary(4096.min(body.len()))]
        };
        for (n, line) in body
            .lines()
            .take(if full { usize::MAX } else { 12 })
            .enumerate()
        {
            let n = line_number.unwrap_or(n);
            match parse_block_line(line) {
                Block::Media { id } => {
                    if let Some(block) = media.iter().find(|b| b.id == id) {
                        lines = lines.child(
                            div()
                                .id(("block-line", n))
                                .child(self.media_card(block, note, full, cx)),
                        );
                    }
                }
                Block::Text { kind, runs } => {
                    let done = matches!(kind, BlockKind::Task { checked: true });
                    let mut item = row()
                        .items_start()
                        .min_h(px(24.))
                        .gap_2()
                        .when(!full, |item| item.text_color(c.ink.opacity(0.9)));
                    match kind {
                        BlockKind::Task { checked } => {
                            let scale = self
                                .task_pulse
                                .as_ref()
                                .filter(|(id, line, _)| id == &note.id && *line == n && !full)
                                .map_or(1., |(_, _, started)| {
                                    let t = (started.elapsed().as_secs_f32() / 0.23).min(1.);
                                    if t < 0.5 {
                                        0.76 + 0.37 * ease_out_quint()(2. * t)
                                    } else {
                                        1.13 - 0.13 * ease_out_quint()(2. * t - 1.)
                                    }
                                });
                            let mark = row()
                                .size(px(18. * scale))
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { c.red } else { c.dim.opacity(0.55) })
                                .when(checked, |m| {
                                    m.bg(c.red).child(
                                        icon(I::Check).size(px(12.)).text_color(rgb(0xffffff)),
                                    )
                                });
                            if self.writable(&note.book_id) && !full {
                                let id = note.id.clone();
                                item = item.child(
                                    btn(cx, ("todo", n), mark, move |s, w, cx| {
                                        s.toggle(&id, n, w, cx)
                                    })
                                    .size(px(24.))
                                    .px_0(),
                                );
                            } else {
                                item = item.child(row().size(px(24.)).justify_center().child(mark));
                            }
                        }
                        BlockKind::Heading => {
                            item = item.font_weight(FontWeight::BOLD).text_size(px(19.)).mt_1();
                        }
                        BlockKind::Bullet => {
                            item = item.child(
                                div()
                                    .w(px(20.))
                                    .text_center()
                                    .text_color(c.dim)
                                    .font_weight(FontWeight::BOLD)
                                    .child("•"),
                            );
                        }
                        BlockKind::Paragraph => {}
                    }
                    let has_dates = runs.iter().any(|r| matches!(r, Run::Date(_)));
                    let line_body: AnyElement = if has_dates {
                        let mut parts = row().flex_wrap().items_center().gap_y(px(2.));
                        let mut text_chunk: Vec<Run> = Vec::new();
                        let flush_chunk = |parts: Div, chunk: &mut Vec<Run>| -> Div {
                            if chunk.is_empty() {
                                return parts;
                            }
                            let styled = rich_text_from_runs(chunk, lang, c);
                            chunk.clear();
                            parts.child(
                                div()
                                    .when(done, |t| t.text_color(c.dim).line_through())
                                    .child(styled),
                            )
                        };
                        for run in &runs {
                            match run {
                                Run::Text { .. } => text_chunk.push(run.clone()),
                                Run::Date(tag) => {
                                    parts = flush_chunk(parts, &mut text_chunk);
                                    parts = parts.child(
                                        row()
                                            .mx(px(3.))
                                            .h(px(22.))
                                            .px(px(7.))
                                            .gap(px(5.))
                                            .rounded(px(7.))
                                            .bg(c.peach)
                                            .text_color(c.red)
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(
                                                icon(I::Calendar).size(px(13.)).text_color(c.red),
                                            )
                                            .child(tag.short_text(lang))
                                            .when(tag.repeat.is_some(), |r| {
                                                r.child(
                                                    icon(I::RefreshCw)
                                                        .size(px(11.5))
                                                        .text_color(c.red),
                                                )
                                            }),
                                    );
                                }
                            }
                        }
                        parts = flush_chunk(parts, &mut text_chunk);
                        parts.flex_1().min_w_0().into_any_element()
                    } else {
                        let styled = if runs.is_empty() {
                            rich_text_from_runs(&parse_inline_runs(""), lang, c)
                        } else {
                            rich_text_from_runs(&runs, lang, c)
                        };
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(done, |t| t.text_color(c.dim).line_through())
                            .child(styled)
                            .into_any_element()
                    };
                    lines = lines.child(item.child(line_body));
                }
            }
        }
        lines
    }

    fn note_stamp(&self, modified: i64) -> Option<String> {
        if modified <= 0 {
            return None;
        }
        let date = chrono::DateTime::from_timestamp_millis(modified)?
            .with_timezone(&Local)
            .date_naive();
        let today = Local::now().date_naive();
        Some(match (today - date).num_days() {
            0 => self.t("Dziś", "Today").into(),
            1 => self.t("Wczoraj", "Yesterday").into(),
            _ => rich_doc::DateTag {
                date: date.to_string(),
                repeat: None,
            }
            .short_text(&self.db.settings.language),
        })
    }

    fn note_menu(&self, note: &Note, index: usize, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let book = self.book(&note.book_id)?;
        let can_move = self.selected.is_some() && self.rows.len() > 1 && !book.read_only;
        let can_protect = book.unlocked && !book.read_only;
        if !can_move && !can_protect {
            return None;
        }
        let moves = [
            (
                I::ArrowUp,
                self.t("Przenieś wyżej", "Move up"),
                -1,
                index == 0,
            ),
            (
                I::ArrowDown,
                self.t("Przenieś niżej", "Move down"),
                1,
                index + 1 == self.rows.len(),
            ),
        ];
        let (lock_icon, lock_label) = if note.hidden {
            (I::LockOpen, self.t("Usuń blokadę", "Remove protection"))
        } else {
            (I::Lock, self.t("Zaszyfruj i ukryj", "Protect and hide"))
        };
        let view = cx.weak_entity();
        let id = note.id.clone();
        let dim = self.colors().dim;
        Some(
            MenuButton::new(format!("note-menu-{id}"))
                .ghost()
                .with_size(px(29.))
                .icon(icon(I::Ellipsis).text_color(dim))
                .tooltip(self.t("Opcje notatki", "Note options"))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    if can_move {
                        for (icon, label, direction, disabled) in moves {
                            let (view, id) = (view.clone(), id.clone());
                            menu = menu.item(PopupMenuItem::new(label).icon(icon).disabled(disabled)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |s, cx| {
                                        if s.busy.is_none() {
                                            s.move_note(&id, direction, cx);
                                        }
                                    });
                                }));
                        }
                    }
                    if can_protect {
                        if can_move {
                            menu = menu.item(PopupMenuItem::separator());
                        }
                        let (view, id) = (view.clone(), id.clone());
                        menu = menu.item(PopupMenuItem::new(lock_label).icon(lock_icon)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |s, cx| {
                                    if s.busy.is_none() && let Some(note) = s.note(&id) {
                                        s.command(
                                            Effect::Refresh,
                                            json!({"op":"protect","id":id,"revision":note.revision,"hidden":!note.hidden}),
                                            cx,
                                        );
                                    }
                                });
                            }));
                    }
                    menu
                }),
        )
    }

    pub fn card(&self, note: &Note, index: usize, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let id = note.id.clone();
        let transcript_open = note.media.iter().any(|block| {
            self.expanded_transcripts
                .contains(&(id.clone(), block.id.clone()))
        });
        let overflow = self.expanded.contains(&id) && !transcript_open;
        let open = {
            let id = id.clone();
            move |s: &mut Self, _: &ClickEvent, w: &mut Window, cx: &mut Cx| {
                if s.busy.is_none()
                    && let Some(note) = s.note(&id).cloned()
                {
                    s.edit(note, None, w, cx);
                }
            }
        };
        let head = row()
            .w_full()
            .gap(px(12.))
            .mb(px(12.))
            .child(
                row()
                    .id("title")
                    .flex_1()
                    .min_w_0()
                    .gap(px(9.))
                    .text_size(px(29.))
                    .line_height(px(37.))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|title| title.text_color(c.red))
                    .when(!note.emoji.is_empty(), |title| {
                        title.child(div().flex_none().child(note.emoji.clone()))
                    })
                    .child(div().min_w_0().child(if note.title.is_empty() {
                        self.t("Bez tytułu", "Untitled").to_owned()
                    } else {
                        note.title.clone()
                    }))
                    .on_click(cx.listener(open.clone())),
            )
            .when(note.hidden, |head| {
                head.child(icon(I::LockOpen).size(px(14.)).text_color(c.dim))
            })
            .when_some(
                if self.selected.is_some() {
                    self.note_stamp(note.modified)
                } else {
                    self.book(&note.book_id).map(|book| book.name.clone())
                },
                |head, stamp| {
                    head.child(self.caption(stamp).flex_none().max_w(px(125.)).truncate())
                },
            )
            .children(self.note_menu(note, index, cx));
        let view = cx.weak_entity();
        let key = id.clone();
        let preview = col()
            .relative()
            .when(!transcript_open, |preview| {
                preview.max_h(px(210.)).overflow_hidden()
            })
            .on_children_prepainted(move |bounds, w, _| {
                if transcript_open {
                    return;
                }
                let clipped = bounds.first().is_some_and(|b| b.size.height > px(210.));
                if clipped != overflow {
                    let key = key.clone();
                    let view = view.clone();
                    w.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |s, cx| {
                            if clipped {
                                s.expanded.insert(key.clone());
                            } else {
                                s.expanded.remove(&key);
                            }
                            s.invalidate_note(&key);
                            cx.notify();
                        });
                    });
                }
            })
            .id("preview")
            .cursor_pointer()
            .on_click(cx.listener(open.clone()))
            .child(self.rendered(note, &note.body, &note.media, None, cx))
            .when(overflow, |p| {
                p.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(56.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(c.paper.opacity(0.), 0.),
                            linear_color_stop(c.paper, 1.),
                        )),
                )
            });
        col()
            .id(format!("note-{id}"))
            .w_full()
            .flex_none()
            .max_w(px(690.))
            .pt(px(if index == 0 { 25. } else { 32. }))
            .pb(px(32.))
            .when(index > 0, |card| card.border_t_1().border_color(c.line))
            .child(head)
            .child(preview)
            .when_some(
                note.conflict_of.as_deref().and_then(|id| self.note(id)),
                |card, original| {
                    let comparing = self.comparing.as_ref() == Some(&note.id);
                    let key = note.id.clone();
                    let card = card.child(btn(
                        cx,
                        "compare",
                        self.t("Porównaj wersje", "Compare versions"),
                        move |s, _, _| {
                            let prior = s.comparing.take();
                            if let Some(id) = prior {
                                s.invalidate_note(&id);
                            }
                            s.comparing = (!comparing).then(|| key.clone());
                            s.invalidate_note(&key);
                        },
                    ));
                    if !comparing {
                        return card;
                    }
                    let mut actions = row().gap_2();
                    if self.writable(&note.book_id) {
                        for (keep, label) in [
                            (true, self.t("Zachowaj tę wersję", "Keep this version")),
                            (false, self.t("Zachowaj oryginał", "Keep original")),
                        ] {
                            let command = json!({"op":"resolveConflict","id":note.id,"revision":note.revision,
                                "originalRevision":original.revision,"keepVariant":keep});
                            actions = actions.child(btn(cx, label, label, move |s, _, cx| {
                                s.command(Effect::Refresh, command.clone(), cx)
                            }));
                        }
                    }
                    let mut versions = col().gap_3().p_3().rounded_lg().bg(c.wash);
                    for (label, version) in [
                        (self.t("Oryginał", "Original"), original),
                        (self.t("Równoległa edycja", "Concurrent edit"), note),
                    ] {
                        versions = versions
                            .child(self.caption(label).font_weight(FontWeight::SEMIBOLD))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} {}", version.emoji, version.title)),
                            )
                            .child(self.rendered(version, &version.body, &version.media, Some(0), cx));
                    }
                    card.child(versions).child(actions)
                },
            )
            .child(
                row()
                    .id("open-note")
                    .self_start()
                    .mt(px(12.))
                    .gap(px(5.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.dim)
                    .cursor_pointer()
                    .hover(|link| link.text_color(c.red))
                    .child(if overflow {
                        self.t("Pokaż więcej", "Show more")
                    } else {
                        self.t("Otwórz notatkę", "Open note")
                    })
                    .child(icon(I::ChevronRight).size(px(13.)))
                    .on_click(cx.listener(open)),
            )
    }

    fn mic_toolbar_control(&self, cx: &Cx) -> AnyElement {
        let c = self.colors();
        let dark = self.db.settings.theme == "dark";
        let dictate_accent = if dark { rgb(0x88a4ff) } else { rgb(0x4a66e0) };
        let dictate_tint = if dark { rgb(0x232a45) } else { rgb(0xedf1ff) };

        match self.mic_mode {
            MicUiMode::Idle => tip_btn_plain(
                cx,
                "audio",
                ui::icon(I::Mic),
                self.t("Głosówka lub dyktowanie", "Voice note or dictation"),
                |s, _, _| {
                    s.mic_mode = MicUiMode::Picker;
                },
            )
            .size(px(32.))
            .px_0()
            .rounded(px(9.))
            .hover(|b| b.bg(c.wash).text_color(c.ink))
            .into_any_element(),

            MicUiMode::Picker => row()
                .h(px(34.))
                .px(px(4.))
                .gap(px(3.))
                .rounded_full()
                .bg(c.wash)
                .border_1()
                .border_color(c.line)
                .shadow_sm()
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-voice",
                        row()
                            .gap(px(5.))
                            .child(icon(I::AudioLines).size(px(15.)).text_color(c.red))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .child(self.t("Głosówka", "Voice")),
                            ),
                        self.t("Nagraj głosówkę do notatki", "Record a voice note"),
                        |s, _, _| {
                            s.mic_mode = MicUiMode::Recording(MicCaptureKind::Voice);
                            s.sound(audio::Action::Record);
                        },
                    )
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(c.paper)
                    .shadow_xs(),
                )
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-dictate",
                        row()
                            .gap(px(5.))
                            .child(icon(I::Speech).size(px(15.)).text_color(dictate_accent))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .child(self.t("Dyktuj", "Dictate")),
                            ),
                        self.t("Dyktuj tekst w miejsce kursora", "Dictate text at cursor"),
                        |s, _, _| {
                            s.dictation_preview = None;
                            s.mic_mode = MicUiMode::Recording(MicCaptureKind::Dictate);
                            s.sound(audio::Action::Record);
                        },
                    )
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(c.paper)
                    .shadow_xs(),
                )
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-file",
                        icon(I::Paperclip).size(px(14.)),
                        self.t("Dodaj plik audio", "Attach audio file"),
                        |s, w, cx| {
                            s.mic_mode = MicUiMode::Idle;
                            s.pick_file(Effect::Attach, w, cx);
                        },
                    )
                    .size(px(26.))
                    .px_0()
                    .rounded_full()
                    .text_color(c.dim),
                )
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-close",
                        icon(I::X).size(px(14.)),
                        self.t("Zamknij", "Close"),
                        |s, _, _| s.mic_mode = MicUiMode::Idle,
                    )
                    .size(px(26.))
                    .px_0()
                    .rounded_full()
                    .text_color(c.dim),
                )
                .into_any_element(),

            MicUiMode::Recording(kind) => {
                let is_voice = kind == MicCaptureKind::Voice;
                let accent = if is_voice { c.red } else { dictate_accent };
                let surface = if is_voice { c.peach } else { dictate_tint };
                let secs = self.player.position as u32;
                let mut eq = row().h(px(20.)).gap(px(2.)).items_center();
                let bar_count = 14usize;
                let bars = &self.player.live_bars;
                let start = bars.len().saturating_sub(bar_count);
                for i in 0..bar_count {
                    let level = bars.get(start + i).copied().unwrap_or(0.08);
                    let h = if self.player.paused {
                        3.5
                    } else {
                        3.5 + level.clamp(0.0, 1.0) * 14.5
                    };
                    eq = eq.child(
                        div()
                            .w(px(2.5))
                            .h(px(h))
                            .rounded_full()
                            .bg(accent.opacity(if self.player.paused { 0.35 } else { 0.85 })),
                    );
                }

                let mut capsule = row()
                    .h(px(34.))
                    .px(px(6.))
                    .gap(px(6.))
                    .rounded_full()
                    .bg(surface)
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .shadow_sm()
                    .child(
                        div()
                            .ml(px(3.))
                            .size(px(8.))
                            .rounded_full()
                            .bg(if self.player.paused { c.dim } else { accent }),
                    )
                    .child(
                        tip_btn(
                            cx,
                            "mic-switch-mode",
                            icon(if is_voice { I::AudioLines } else { I::Speech })
                                .size(px(15.))
                                .text_color(accent),
                            if is_voice {
                                self.t(
                                    "Tryb: Głosówka (kliknij, aby przełączyć na dyktowanie)",
                                    "Mode: Voice note (click to switch to dictation)",
                                )
                            } else {
                                self.t(
                                    "Tryb: Dyktowanie (kliknij, aby przełączyć na głosówkę)",
                                    "Mode: Dictation (click to switch to voice note)",
                                )
                            },
                            |s, _, _| {
                                if let MicUiMode::Recording(cur) = s.mic_mode {
                                    s.dictation_preview = None;
                                    s.mic_mode = MicUiMode::Recording(match cur {
                                        MicCaptureKind::Voice => MicCaptureKind::Dictate,
                                        MicCaptureKind::Dictate => MicCaptureKind::Voice,
                                    });
                                }
                            },
                        )
                        .size(px(24.))
                        .px_0()
                        .rounded_full()
                        .bg(c.paper.opacity(0.7)),
                    )
                    .child(eq)
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .child(transcript::format_duration(secs)),
                    );

                if is_voice && secs >= 180 {
                    let (_, kbps) = audio::speech_profile_for_duration(u64::from(secs));
                    capsule = capsule.child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(c.paper.opacity(0.75))
                            .text_size(px(10.5))
                            .text_color(c.dim)
                            .child(format!("{kbps}k")),
                    );
                }

                capsule
                    .child(
                        tip_btn(
                            cx,
                            "mic-pause",
                            icon(if self.player.paused {
                                I::Play
                            } else {
                                I::Pause
                            })
                            .size(px(14.)),
                            if self.player.paused {
                                self.t("Wznów nagrywanie", "Resume recording")
                            } else {
                                self.t("Wstrzymaj nagrywanie", "Pause recording")
                            },
                            |s, _, _| s.sound(audio::Action::PauseRecording),
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .bg(c.paper.opacity(0.8))
                        .text_color(c.ink),
                    )
                    .child(
                        tip_btn(
                            cx,
                            "mic-cancel",
                            icon(I::Trash).size(px(14.)),
                            self.t("Odrzuć nagranie", "Discard recording"),
                            |s, _, _| {
                                s.sound(audio::Action::Stop);
                                s.dictation_preview = None;
                                s.mic_mode = MicUiMode::Idle;
                            },
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .text_color(c.dim),
                    )
                    .child(
                        tip_btn(
                            cx,
                            "mic-finish",
                            icon(I::Check).size(px(15.)).text_color(rgb(0xffffff)),
                            if is_voice {
                                self.t("Zakończ i wstaw głosówkę", "Finish and insert voice note")
                            } else {
                                self.t("Zakończ i wstaw tekst", "Finish and insert dictated text")
                            },
                            move |s, _, _| {
                                if is_voice {
                                    s.sound(audio::Action::Finish);
                                } else {
                                    s.sound(audio::Action::FinishDictate);
                                }
                            },
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .bg(accent),
                    )
                    .into_any_element()
            }

            MicUiMode::TranscribingDictation(_) => {
                let status_text = match &self.whisper_state {
                    whisper::WhisperState::Downloading { progress, .. } => {
                        format!("Whisper {progress}%…")
                    }
                    _ => self.t("Dyktowanie…", "Dictating…").into(),
                };
                row()
                    .h(px(34.))
                    .px(px(10.))
                    .gap(px(6.))
                    .rounded_full()
                    .bg(dictate_tint)
                    .border_1()
                    .border_color(dictate_accent.opacity(0.35))
                    .child(icon(I::Speech).size(px(15.)).text_color(dictate_accent))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(status_text),
                    )
                    .into_any_element()
            }
        }
    }

    fn toolbar(&self, draft: &Draft, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let editor = draft.body.read(cx);
        let marks = editor.active_marks();
        let block_kind = editor.active_block_kind();
        let has_date = editor.date_at_cursor().is_some();

        let mut bar = row()
            .id("floating-toolbar")
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(18.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_lg()
            .text_color(c.dim)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        for (id, icon_name, tip, mark, active) in [
            (
                "fmt-bold",
                I::Bold,
                self.t("Pogrubienie (Ctrl+B)", "Bold (Ctrl+B)"),
                Mark::Bold,
                marks.bold,
            ),
            (
                "fmt-italic",
                I::Italic,
                self.t("Kursywa (Ctrl+I)", "Italic (Ctrl+I)"),
                Mark::Italic,
                marks.italic,
            ),
            (
                "fmt-strike",
                I::Strikethrough,
                self.t(
                    "Przekreślenie (Ctrl+Shift+X)",
                    "Strikethrough (Ctrl+Shift+X)",
                ),
                Mark::Strike,
                marks.strike,
            ),
        ] {
            bar = bar.child(
                tip_btn_plain(cx, id, ui::icon(icon_name), tip, move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body.update(cx, |ed, cx| ed.toggle_mark(mark, w, cx));
                    }
                })
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .when(active, |b| {
                    b.bg(c.peach).text_color(c.red).hover(|s| s.opacity(0.82))
                })
                .when(!active, |b| b.hover(|s| s.bg(c.wash).text_color(c.ink))),
            );
        }

        bar = bar.child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line));

        for (id, icon_name, tip, target, active) in [
            (
                "fmt-heading",
                I::Heading2,
                self.t("Nagłówek", "Heading"),
                BlockKind::Heading,
                block_kind == Some(BlockKind::Heading),
            ),
            (
                "fmt-bullet",
                I::List,
                self.t("Lista punktowana", "Bullet list"),
                BlockKind::Bullet,
                block_kind == Some(BlockKind::Bullet),
            ),
            (
                "fmt-task",
                I::ListChecks,
                self.t("Lista zadań", "Checklist"),
                BlockKind::Task { checked: false },
                matches!(block_kind, Some(BlockKind::Task { .. })),
            ),
        ] {
            bar = bar.child(
                tip_btn_plain(cx, id, ui::icon(icon_name), tip, move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body
                            .update(cx, |ed, cx| ed.toggle_block_kind(target, w, cx));
                    }
                })
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .when(active, |b| {
                    b.bg(c.peach).text_color(c.red).hover(|s| s.opacity(0.82))
                })
                .when(!active, |b| b.hover(|s| s.bg(c.wash).text_color(c.ink))),
            );
        }

        bar.child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line))
            .child(
                tip_btn_plain(
                    cx,
                    "sheet",
                    ui::icon(I::PenTool),
                    self.t("Kartka", "Sheet"),
                    |s, w, cx| s.open_sheet(None, w, cx),
                )
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            )
            .child(
                tip_btn_plain(
                    cx,
                    "date",
                    ui::icon(I::CalendarDays),
                    self.t("Data i powtarzanie", "Date & repeat"),
                    |s, w, cx| s.open_date(None, w, cx),
                )
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .when(has_date, |b| {
                    b.bg(c.peach).text_color(c.red).hover(|s| s.opacity(0.82))
                })
                .when(!has_date, |b| b.hover(|s| s.bg(c.wash).text_color(c.ink))),
            )
            .child(
                tip_btn_plain(
                    cx,
                    "album",
                    ui::icon(I::Image),
                    self.t("Album zdjęć", "Photo album"),
                    |s, w, cx| s.media_editor(None, true, w, cx),
                )
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            )
            .child(
                tip_btn_plain(
                    cx,
                    "pdf",
                    ui::icon(I::FileText),
                    self.t("Dokument PDF", "PDF document"),
                    |s, w, cx| s.pick_file(Effect::AttachPdf, w, cx),
                )
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            )
            .child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line))
            .child(self.mic_toolbar_control(cx))
            .child(
                tip_btn_plain(
                    cx,
                    "toolbar-done",
                    ui::icon(I::Check),
                    self.t("Ukryj pasek narzędzi", "Hide toolbar"),
                    |s, w, cx| {
                        s.focus.focus(w, cx);
                    },
                )
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .text_color(c.red)
                .hover(|b| b.bg(c.peach)),
            )
    }

    pub fn editor(&self, draft: &Draft, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let note = &draft.original;
        let name = self
            .book(&note.book_id)
            .map_or("", |b| b.name.as_str())
            .to_owned();
        let back_label = if name.is_empty() {
            self.t("Wróć", "Back").to_owned()
        } else {
            name
        };
        let frozen = draft.read_only || self.busy == Some(Effect::Save);
        let has_changes = self.changed(cx).is_some();

        let status_label =
            if !note.id.is_empty() && self.book(&note.book_id).is_some_and(|b| b.connected) {
                Some(self.t("Autozapis", "Autosave"))
            } else if !note.id.is_empty() && !has_changes {
                Some(self.t("Zapisano", "Saved"))
            } else {
                None
            };

        let mut head = row()
            .w_full()
            .h(px(52.))
            .flex_none()
            .px_6()
            .gap_2()
            .child(
                btn_plain(
                    cx,
                    "back",
                    row()
                        .gap(px(5.))
                        .child(icon(I::ChevronLeft).size(px(18.)))
                        .child(div().max_w(px(260.)).truncate().child(back_label)),
                    |s, w, cx| s.finish(w, cx),
                )
                .px(px(6.))
                .text_size(px(15.))
                .text_color(c.dim)
                .hover(|b| b.text_color(c.ink)),
            )
            .when(note.hidden, |r| {
                r.child(icon(I::Lock).size(px(14.)).text_color(c.dim))
            })
            .child(space())
            .when_some(status_label, |r, text| {
                r.child(
                    div()
                        .text_size(px(12.))
                        .text_color(c.dim)
                        .mr_1()
                        .child(text),
                )
            });

        if !draft.read_only {
            if has_changes {
                head = head.child(
                    tip_btn_plain(
                        cx,
                        "discard",
                        icon(I::Undo2).size(px(16.)),
                        self.t("Odrzuć zmiany", "Discard changes"),
                        |s, w, cx| s.show(Panel::Discard, w, cx),
                    )
                    .size(px(30.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|b| b.bg(c.wash).text_color(c.ink)),
                );
            }
            if !note.id.is_empty() {
                head = head.child(
                    tip_btn_plain(
                        cx,
                        "delete",
                        icon(I::Trash).size(px(16.)),
                        self.t("Usuń notatkę", "Delete note"),
                        |s, w, cx| s.show(Panel::Delete, w, cx),
                    )
                    .size(px(30.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|b| b.bg(c.peach).text_color(c.red)),
                );
            }
        }
        head = head.child(
            btn_plain(cx, "finish", self.t("Gotowe", "Done"), |s, w, cx| {
                s.finish(w, cx)
            })
            .px(px(8.))
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c.red)
            .hover(|b| b.opacity(0.75)),
        );

        let mut content = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(740.))
            .px_8()
            .gap_3();

        if !note.id.is_empty()
            && self
                .note(&note.id)
                .is_none_or(|latest| latest.revision != note.revision)
        {
            let mut conflict = row()
                .gap_2()
                .rounded_md()
                .bg(c.peach)
                .px_3()
                .py_2()
                .text_color(c.red)
                .child(div().flex_1().child(self.t(
                    "Na innym urządzeniu zmieniono tę notatkę. Otwarty tekst nie został zastąpiony.",
                    "The note changed on another device. Your open text has not been replaced.",
                )));
            if !note.hidden && !draft.read_only {
                conflict = conflict.child(
                    btn(
                        cx,
                        "copy-draft",
                        self.t("Zapisz jako kopię", "Save as copy"),
                        |s, _, cx| {
                            let mut copy = s
                                .changed(cx)
                                .unwrap_or_else(|| s.draft.as_ref().unwrap().original.clone());
                            copy.id.clear();
                            copy.revision.clear();
                            s.send(Effect::Save, Job::Save(copy), cx);
                        },
                    )
                    .bg(c.paper),
                );
            }
            content = content.child(conflict);
        }

        let mut title_row = row().gap_2().mb_3().items_center();
        if !frozen || !draft.emoji.is_empty() {
            let picker_open = self.emoji_picker.open;
            let bounds_cell = self.emoji_picker.trigger_bounds.clone();
            let trigger_content = if draft.emoji.is_empty() {
                icon(I::FaceSlightlySmilingPlus)
                    .size(px(21.))
                    .text_color(if picker_open { c.ink } else { c.dim })
                    .into_any_element()
            } else {
                div()
                    .text_size(px(28.))
                    .line_height(px(32.))
                    .child(draft.emoji.clone())
                    .into_any_element()
            };
            let trigger = div()
                .id("note-emoji-trigger")
                .flex()
                .items_center()
                .justify_center()
                .w(px(44.))
                .h(px(44.))
                .rounded(px(10.))
                .when(!frozen, |d| {
                    d.cursor_pointer()
                        .when(picker_open, |d| d.bg(c.wash))
                        .when(!picker_open, |d| d.hover(|s| s.bg(c.wash)))
                        .on_click(cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.last_input = Instant::now();
                            s.toggle_emoji_picker(w, cx);
                            cx.notify();
                        }))
                })
                .child(trigger_content);
            title_row = title_row.child(
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(&b) = bounds.first() {
                            bounds_cell.set(Some(b));
                        }
                    })
                    .child(trigger),
            );
        }
        title_row = title_row.child(
            div().flex_1().min_w_0().child(
                Input::new(&draft.title)
                    .appearance(false)
                    .readonly(frozen)
                    .h(px(44.))
                    .px_0()
                    .py_0()
                    .text_size(px(28.))
                    .line_height(px(38.))
                    .font_weight(FontWeight::BOLD),
            ),
        );

        let body_entity = draft.body.clone();
        let body_state = body_entity.read(cx);
        let focus_handle = body_state.focus_handle.clone();
        let scroll_handle = body_state.scroll_handle.clone();
        let blocks = &body_state.doc.blocks;
        let selection = body_state.doc.selection;

        let is_single_empty = blocks.len() == 1
            && matches!(&blocks[0], Block::Text { kind: BlockKind::Paragraph, runs } if runs.is_empty());

        let first_text_idx = blocks
            .iter()
            .position(|b| matches!(b, Block::Text { .. }))
            .unwrap_or(0);
        let input_handler_idx =
            if matches!(blocks.get(selection.head.block), Some(Block::Text { .. })) {
                selection.head.block
            } else {
                first_text_idx
            };

        let mut doc_rows = col().w_full().gap(px(4.));
        for (idx, block) in blocks.iter().enumerate() {
            match block {
                Block::Media { id } => {
                    if let Some(media) = draft.media.iter().find(|m| m.id == *id) {
                        let selected = selection.head.block == idx;
                        doc_rows = doc_rows.child(
                            div()
                                .id(("editor-media", idx))
                                .my_2()
                                .rounded_lg()
                                .cursor_default()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .when(selected, |d| d.border_2().border_color(c.red))
                                .child(self.media_card(media, note, true, cx)),
                        );
                    }
                }
                Block::Text { kind, .. } => {
                    let is_heading = *kind == BlockKind::Heading;
                    let mut block_row = row()
                        .w_full()
                        .items_start()
                        .gap_2()
                        .when(is_heading && idx > 0, |r| r.mt_3());

                    match *kind {
                        BlockKind::Task { checked } => {
                            let mark = row()
                                .size(px(19.))
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { c.red } else { c.dim })
                                .when(checked, |m| {
                                    m.bg(c.red).child(
                                        icon(I::Check).size(px(12.)).text_color(rgb(0xffffff)),
                                    )
                                });
                            if !frozen {
                                block_row = block_row.child(
                                    div()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .child(
                                            btn(cx, ("ed-todo", idx), mark, move |s, w, cx| {
                                                if let Some(d) = s.draft.as_ref() {
                                                    d.body.update(cx, |ed, cx| {
                                                        ed.toggle_task_at(idx, w, cx);
                                                    });
                                                }
                                            })
                                            .size(px(26.))
                                            .px_0(),
                                        ),
                                );
                            } else {
                                block_row = block_row
                                    .child(row().size(px(26.)).justify_center().child(mark));
                            }
                        }
                        BlockKind::Bullet => {
                            block_row = block_row.child(
                                div()
                                    .w(px(22.))
                                    .h(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(c.dim)
                                    .child("•"),
                            );
                        }
                        BlockKind::Heading | BlockKind::Paragraph => {}
                    }

                    block_row =
                        block_row.child(div().flex_1().min_w_0().child(RichTextBlockElement::new(
                            body_entity.clone(),
                            idx,
                            c,
                            is_single_empty && idx == 0,
                            idx == input_handler_idx,
                        )));
                    doc_rows = doc_rows.child(block_row);
                }
            }
        }

        let body_down = body_entity.clone();
        let body_move = body_entity.clone();
        let body_up = body_entity.clone();
        let body_key = body_entity.clone();

        let editor_canvas = div()
            .id("rich-editor-canvas")
            .track_focus(&focus_handle)
            .w_full()
            .min_h(px(340.))
            .pb(px(180.))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, event: &MouseDownEvent, w, cx| {
                    s.last_input = Instant::now();
                    body_down.update(cx, |ed, cx| ed.handle_mouse_down(event, w, cx));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, event: &MouseMoveEvent, w, cx| {
                body_move.update(cx, |ed, cx| ed.handle_mouse_move(event, w, cx));
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseUpEvent, _, cx| {
                    body_up.update(cx, |ed, cx| ed.handle_mouse_up(event, cx));
                }),
            )
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                s.last_input = Instant::now();
                let handled = body_key.update(cx, |ed, cx| ed.handle_key_down(event, w, cx));
                if handled {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(doc_rows);

        let page = div()
            .id("editor-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .on_scroll({
                let body = body_entity.clone();
                move |_, _, cx| {
                    body.update(cx, |ed, cx| {
                        ed.dismiss_suggestion(cx);
                    });
                }
            })
            .track_scroll(&scroll_handle)
            .pr_2()
            .child(col().w_full().pt_2().child(title_row).child(editor_canvas));

        let body_focused = focus_handle.is_focused(w);
        let show_dock = !draft.read_only
            && (body_focused
                || draft.title.read(cx).focus_handle(cx).is_focused(w)
                || self.mic_mode != MicUiMode::Idle
                || matches!(self.panel, Panel::Date | Panel::Album | Panel::Voice));

        content = content
            .child(page)
            .when_some(self.view_motion.as_ref(), |content, motion| {
                motion.apply(content)
            });
        col()
            .relative()
            .size_full()
            .items_center()
            .child(head)
            .child(content)
            .when(show_dock, |root| {
                root.child(
                    row()
                        .absolute()
                        .bottom(px(18.))
                        .left_0()
                        .right_0()
                        .justify_center()
                        .child(self.toolbar(draft, cx)),
                )
            })
            .when(
                self.proofreading.activity().is_some() && !frozen && self.panel == Panel::None,
                |root| {
                    root.child(
                        div()
                            .absolute()
                            .bottom(px(18.))
                            .right(px(18.))
                            .child(self.bielik_badge.clone()),
                    )
                },
            )
            .when_some(
                body_state
                    .suggestion()
                    .filter(|_| !frozen && self.panel == Panel::None),
                |root, popup| {
                    let width = px(206.);
                    let height = px(32.) + px(29.) * popup.hint.choices.len() as f32;
                    let x = popup
                        .position
                        .x
                        .min(w.bounds().size.width - width - px(8.))
                        .max(px(8.));
                    let y = if popup.position.y + height + px(70.) > w.bounds().size.height {
                        (popup.position.y - height - px(34.)).max(px(8.))
                    } else {
                        popup.position.y
                    };
                    let heading = match popup.hint.kind {
                        crate::proofreading::Kind::Grammar
                        | crate::proofreading::Kind::Punctuation => self.t("Korekta", "Correction"),
                        crate::proofreading::Kind::Repetition => self.t("Synonimy", "Synonyms"),
                    };
                    let menu =
                        col()
                            .absolute()
                            .left(x)
                            .top(y)
                            .w(width)
                            .p(px(5.))
                            .bg(c.paper)
                            .border_1()
                            .border_color(c.line)
                            .rounded_lg()
                            .shadow_md()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_size(px(11.))
                                    .text_color(c.dim)
                                    .child(heading),
                            )
                            .children(popup.hint.choices.iter().enumerate().map(
                                |(index, choice)| {
                                    btn_plain(
                                        cx,
                                        ("prose-choice", index),
                                        choice.clone(),
                                        move |s, w, cx| {
                                            if let Some(draft) = &s.draft {
                                                draft.body.update(cx, |ed, cx| {
                                                    ed.apply_suggestion(index, w, cx)
                                                });
                                            }
                                        },
                                    )
                                    .w_full()
                                    .h(px(29.))
                                    .justify_start()
                                    .text_size(px(13.))
                                    .hover(|b| b.bg(c.wash))
                                },
                            ));
                    root.child(menu)
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::line_range;
    #[test]
    fn context_line_uses_utf8_offsets() {
        let text = "Łódź\n🌱 Ogród\n";
        assert_eq!(&text[line_range(text, 1)], "🌱 Ogród");
        assert_eq!(&text[line_range(text, 2)], "");
    }
}
