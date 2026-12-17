use super::*;
use crate::rich_doc::{DocPos, plain_snippet};
use directories::UserDirs;
use gpui_component::{
    Disableable,
    button::{Button as DialogButton, ButtonVariants},
};
use std::path::PathBuf;

pub struct PendingFiles {
    note_id: String,
    book_id: String,
    cursor: DocPos,
    block: Media,
    paths: Vec<PathBuf>,
}

const COLORS: [&str; 8] = [
    "#5b83cd", "#387c68", "#bf7267", "#c49a45", "#9674b8", "#de8c47", "#51728b", "#d86180",
];

pub fn dialog_scrim(visibility: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x14141e55).opacity(visibility))
}

fn dialog_surface(content: impl IntoElement, progress: f32, fullscreen: bool) -> Div {
    div()
        .relative()
        .when(fullscreen, |el| el.size_full())
        .top(px(if fullscreen { 5. } else { 12. } * (1. - progress)))
        .opacity(0.42 + 0.58 * progress)
        .child(content)
}

impl Notebook {
    pub fn dismiss(&mut self, w: &mut Window, cx: &mut Cx) {
        let restore_focus = self
            .note_search
            .take()
            .and_then(|search| search.restore_focus);
        self.emoji_picker.close();
        self.insert_open = false;
        self.board = None;
        self.table_edit = None;
        self.flashcard_edit = None;
        self.pending_files = None;
        if self.panel == Panel::Voice {
            self.sound(audio::Action::Stop);
        }
        if self.panel == Panel::PdfViewer {
            self.pdf_viewer = None;
        }
        if self.panel == Panel::Gallery {
            media::clear_gallery_preview(cx);
        }
        self.link_search = None;
        if matches!(self.panel, Panel::Search | Panel::NoteSearch) {
            self.panel = Panel::None;
            self.image_search.close();
            self.search_list.reset();
            self.query.update(cx, |q, cx| q.set_value("", w, cx));
            self.search_pending = false;
            self.matches.clear();
            self.cursor = 0;
            self.link_results.reset(0);
        }
        let home_search = self.home.search_origin;
        self.panel = Panel::None;
        self.home.reset_panel();
        self.home.search_return = home_search;
        self.feed.reader = None;
        self.variable_history = None;
        self.table_query = None;
        self.formula_target = None;
        self.variable_picker = None;
        self.delete_target = None;
        self.secret = input("", "", true, w, cx);
        self.vault_entry = vault::Entry::default();
        self.form = input("", "", false, w, cx);
        self.media = None;
        self.invite = None;
        self.share_network = false;
        self.addresses.clear();
        self.message = None;
        if let Some(focus) = restore_focus
            && self.draft.is_some()
        {
            focus.focus(w, cx);
        } else if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
            d.body.update(cx, |s, cx| s.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub fn show(&mut self, panel: Panel, w: &mut Window, cx: &mut Cx) {
        let previous_focus = if panel == Panel::NoteSearch && !self.emoji_picker.open {
            w.focused(cx)
        } else {
            None
        };
        self.emoji_picker.close();
        self.panel = panel;
        self.delete_target = None;
        self.message = None;
        self.focus.focus(w, cx);
        match panel {
            Panel::Create | Panel::Rename => {
                let book = self.active().filter(|_| panel == Panel::Rename);
                let name = book.map_or("", |b| &b.name).to_string();
                let editable = book.is_none_or(|book| !book.read_only);
                self.color = book
                    .map_or(COLORS[self.db.books.len() % COLORS.len()], |b| {
                        b.color.as_str()
                    })
                    .into();
                self.form = input(
                    &name,
                    self.t("Nazwa notatnika", "Notebook name"),
                    false,
                    w,
                    cx,
                );
                if editable {
                    self.form.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            Panel::DeleteBook => {
                self.form = input(
                    "",
                    self.t("Przepisz nazwę notatnika", "Type the notebook name"),
                    false,
                    w,
                    cx,
                );
                cx.subscribe(&self.form, |_, _, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                self.form.update(cx, |s, cx| s.focus(w, cx));
            }
            Panel::Unlock => self.open_vault_entry(w, cx),
            Panel::Join => {
                let hint = self.t("Wklej kod zaproszenia", "Paste invitation code");
                self.secret = input("", hint, true, w, cx);
                self.form = input(
                    "",
                    self.t("Nazwa urządzenia (opcjonalnie)", "Device name (optional)"),
                    false,
                    w,
                    cx,
                );
            }
            Panel::Search => {
                self.scope = self.selected.is_some();
                let hint = if self.link_search.is_some() {
                    self.t("Znajdź miejsce…", "Find a place…")
                } else {
                    self.t("Szukaj tekstu lub zdjęć…", "Search text or photos…")
                };
                self.query.update(cx, |s, cx| {
                    s.set_placeholder(hint, w, cx);
                    s.focus(w, cx);
                });
                self.search(cx);
            }
            Panel::NoteSearch => {
                let mut search = note_search::NoteSearch::default();
                search.restore_focus = previous_focus;
                self.note_search = Some(search);
                let hint = self.t("Szukaj w tej notatce…", "Search this note…");
                self.query.update(cx, |input, cx| {
                    input.set_value("", w, cx);
                    input.set_placeholder(hint, w, cx);
                    input.focus(w, cx);
                });
                self.refresh_note_search(cx);
            }
            Panel::Share if self.active().is_some_and(|b| !b.connected) => {
                self.form = input("", "192.168.1.10:43797", false, w, cx);
                self.command(Effect::Addresses, json!({"op":"addresses"}), cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn apply(&mut self, w: &mut Window, cx: &mut Cx) {
        match self.panel {
            Panel::Date => self.apply_date(false, w, cx),
            Panel::Routine => self.save_routine(w, cx),
            Panel::Search | Panel::NoteSearch if self.link_search.is_none() => {
                self.open_search_result(None, w, cx);
            }
            Panel::Search => {
                if let Some(hit) = self.matches.get(self.cursor).cloned() {
                    self.choose_search_result(&hit, w, cx);
                }
            }
            Panel::Create | Panel::Rename => {
                let name = self.form.read(cx).value().trim().to_owned();
                let mut cmd = json!({"op":"createBook","name":name,"color":self.color});
                if self.panel == Panel::Rename {
                    if self.active().is_none_or(|book| book.read_only) {
                        return;
                    }
                    cmd["op"] = json!("renameBook");
                    cmd["bookId"] = json!(self.selected);
                }
                self.command(Effect::Finish, cmd, cx);
            }
            Panel::DeleteBook => {
                let Some(book) = self.active() else { return };
                let confirmation = self.form.read(cx).value();
                if confirmation.as_str() == book.name {
                    self.command(
                        Effect::Finish,
                        json!({"op":"deleteBook","bookId":book.id,"confirmation":confirmation.as_str()}),
                        cx,
                    );
                }
            }
            Panel::Unlock => self.submit_vault(w, cx),
            Panel::Join => {
                let value = self.secret.read(cx).value();
                if value.trim().is_empty() {
                    self.message = Some(
                        self.t(
                            "Wczytaj QR lub wklej kod zaproszenia.",
                            "Load a QR image or paste the invitation code.",
                        )
                        .into(),
                    );
                    return;
                }
                let name = self.form.read(cx).value();
                let name = if name.trim().is_empty() {
                    self.t("Komputer", "Computer")
                } else {
                    name.trim()
                };
                self.command(
                    Effect::Finish,
                    json!({"op":"join","invite":value.trim(),"name":name}),
                    cx,
                );
            }
            Panel::Share => {
                let Some(book) = self.active() else { return };
                if book.connected && book.address.is_none() {
                    return;
                }
                let address = self
                    .form
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<std::net::SocketAddr>()
                    .ok();
                if !book.connected && address.is_none() {
                    self.share_network = true;
                    self.message = Some(
                        self.t(
                            "Wybierz adres sieci lokalnej lub Tailscale.",
                            "Choose a local network or Tailscale address.",
                        )
                        .into(),
                    );
                    cx.notify();
                    return;
                }
                self.message = None;
                self.command(
                    Effect::Invite,
                    json!({"op":"invite","bookId":self.selected,"address":address,"readOnly":self.share_read_only}),
                    cx,
                );
            }
            Panel::Delete => {
                if let Some((id, revision)) = &self.delete_target {
                    self.command(
                        Effect::Finish,
                        json!({"op":"deleteNote","id":id,"revision":revision}),
                        cx,
                    );
                }
            }
            Panel::Discard => {
                self.draft = None;
                self.dismiss(w, cx);
            }
            Panel::Album | Panel::Voice => self.commit_media(false, w, cx),
            _ => self.dismiss(w, cx),
        }
    }

    fn delete_book_panel(&self, cx: &Cx) -> Div {
        let Some(book) = self.active() else {
            return col();
        };
        let c = self.colors();
        let matches = self.form.read(cx).value().as_str() == book.name;
        col()
            .gap_3()
            .child(
                col()
                    .gap_2()
                    .p_3()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c.red)
                    .bg(c.peach)
                    .child(
                        div().font_weight(FontWeight::BOLD).text_color(c.red).child(self.t(
                            "TEJ OPERACJI NIE MOŻNA COFNĄĆ",
                            "THIS ACTION CANNOT BE UNDONE",
                        )),
                    )
                    .child(self.t(
                        "Wszystkie notatki (także prywatne), zawartość skrzynki i załączniki zostaną trwale usunięte z tego urządzenia.",
                        "All notes (including private notes), inbox items and attachments will be permanently deleted from this device.",
                    ))
                    .when(book.connected, |warning| warning.child(self.t(
                        "Synchronizacja tego notatnika zakończy się na tym urządzeniu. Kopie na pozostałych urządzeniach pozostaną.",
                        "This device will stop syncing this notebook. Copies on other devices will remain.",
                    ))),
            )
            .child(self.t("Przepisz dokładnie nazwę notatnika", "Type the notebook name exactly"))
            .child(div().font_weight(FontWeight::BOLD).child(book.name.clone()))
            .child(Input::new(&self.form))
            .child(
                row().gap_2().justify_end()
                    .child(btn(cx, "cancel", self.t("Anuluj", "Cancel"), |s, w, cx| s.dismiss(w, cx)))
                    .child(
                        DialogButton::new("confirm")
                            .label(self.t("Usuń notatnik na zawsze", "Permanently delete notebook"))
                            .danger()
                            .disabled(!matches)
                            .on_click(cx.listener(|s, _, w, cx| s.apply(w, cx))),
                    ),
            )
    }

    pub fn search(&mut self, cx: &mut Cx) {
        self.search_id += 1;
        self.message = None;
        let query = self.query.read(cx).value();
        if self.link_search.is_none() {
            self.search_list.reset();
            self.search_photos(cx);
        }
        let scope_book = self
            .link_search
            .as_ref()
            .map(|search| search.note.book_id.as_str())
            .or_else(|| self.scope.then_some(self.selected.as_deref()).flatten());
        if query.trim().is_empty() {
            self.search_pending = false;
            let mut notes: Vec<&Note> = self
                .db
                .notes
                .iter()
                .filter(|n| scope_book.is_none_or(|b| n.book_id == b))
                .collect();
            if let Some(search) = &self.link_search {
                notes.retain(|note| note.id != search.note.id);
                notes.push(&search.note);
            }
            notes.sort_by_key(|n| std::cmp::Reverse(n.modified));
            self.matches = notes
                .into_iter()
                .map(|note| Hit {
                    id: note.id.clone(),
                    line: 0,
                    text: String::new(),
                    column: None,
                    length: None,
                    date: String::new(),
                    start_time: None,
                    end_time: None,
                    time_label: None,
                    media_id: None,
                    marker_id: None,
                    marker_y: None,
                })
                .collect();
            self.cursor = 0;
            self.scroll_link_preview();
            self.link_results.reset(self.matches.len());
        } else {
            self.search_pending = true;
            let mut cmd = json!({"op":"search","query":query.as_str()});
            if let Some(book_id) = scope_book {
                cmd["bookId"] = json!(book_id);
            }
            self.matches.clear();
            self.link_results.reset(0);
            self.cursor = 0;
            if let Some(search) = &self.link_search {
                let note = &search.note;
                cmd["linkDraft"] = json!({"id": note.id, "title": note.title, "body": note.body});
            }
            self.command(Effect::Search(self.search_id), cmd, cx);
        }
        cx.notify();
    }

    fn link_result_row(&self, i: usize, query_empty: bool, cx: &Cx) -> Div {
        let c = self.colors();
        let Some(hit) = self.matches.get(i) else {
            return div();
        };
        let Some(note) = self.search_result_note(&hit.id) else {
            return div();
        };
        let selected = i == self.cursor;
        let is_marker = hit.marker_id.is_some();
        let hit_preview = if query_empty {
            self.recent_note_preview(note)
        } else if is_marker || hit.line == 0 {
            hit.text.clone()
        } else {
            plain_snippet(&hit.text, &self.db.settings.language, false)
        };
        let subtitle = if is_marker {
            row()
                .gap_1()
                .text_size(px(13.))
                .text_color(c.red)
                .child(icon(I::Bookmark).size(px(12.)).text_color(c.red))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(hit_preview.trim_start_matches("§ ").to_owned()),
                )
        } else {
            div()
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(c.dim)
                .truncate()
                .child(hit_preview)
        };
        let title_str = if note.title.is_empty() {
            self.t("Bez tytułu", "Untitled").to_owned()
        } else {
            note.title.clone()
        };
        let lead = if note.emoji.is_empty() {
            row()
                .w(px(26.))
                .h(px(24.))
                .justify_center()
                .child(icon(I::FileText).size(px(16.)).text_color(c.dim))
        } else {
            row()
                .w(px(26.))
                .h(px(24.))
                .justify_center()
                .text_size(px(19.))
                .child(note.emoji.clone())
        };
        let content = row()
            .w_full()
            .items_start()
            .gap(px(10.))
            .child(lead)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .truncate()
                            .child(title_str),
                    )
                    .child(subtitle),
            )
            .when(!query_empty && hit.line > 0, |r| {
                r.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(if selected { c.red } else { c.dim })
                        .child(format!("L{}", hit.line)),
                )
            });
        div().pb(px(2.)).child(
            btn_plain(cx, ("hit", i), content, move |s, _, cx| {
                s.cursor = i;
                s.scroll_link_preview();
                cx.notify();
            })
            .w_full()
            .h_auto()
            .px(px(10.))
            .py(px(9.))
            .rounded(px(12.))
            .justify_start()
            .border_1()
            .border_color(if selected { c.line } else { rgba(0x00000000) })
            .when(selected, |b| b.bg(c.wash))
            .when(!selected, |b| b.hover(|h| h.bg(c.wash.opacity(0.6)))),
        )
    }

    fn link_search_modal(&self, w: &Window, cx: &Cx) -> Stateful<Div> {
        let Some(link) = &self.link_search else {
            return col().id("link-search-modal");
        };
        let c = self.colors();
        let query_text = self.query.read(cx).value();
        let query_empty = query_text.trim().is_empty();
        let modal_w = (w.viewport_size().width - px(44.)).min(px(832.));
        let split_h = (w.viewport_size().height - px(200.)).clamp(px(280.), px(376.));

        let kbd = |label: &'static str| {
            row()
                .justify_center()
                .min_w(px(22.))
                .h(px(22.))
                .px(px(6.))
                .rounded(px(5.))
                .bg(c.wash)
                .text_size(px(11.5))
                .text_color(c.dim)
                .child(label)
        };

        let mini_book = |color: &str| {
            let tint = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x5b83cd);
            div()
                .relative()
                .flex_none()
                .rounded(px(2.5))
                .w(px(13.))
                .h(px(17.))
                .bg(rgb(tint))
                .child(
                    div()
                        .absolute()
                        .left(px(1.5))
                        .top_0()
                        .w(px(1.))
                        .h(px(14.))
                        .bg(rgba(0xffffff66)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .left(px(1.5))
                        .w(px(10.))
                        .h(px(1.5))
                        .bg(rgb(0xfff7df)),
                )
        };

        let scope_control = self.book(&link.note.book_id).map(|book| {
            row()
                .h(px(32.))
                .px(px(10.))
                .gap_2()
                .rounded(px(9.))
                .bg(c.wash)
                .child(mini_book(&book.color))
                .child(
                    div()
                        .max_w(px(150.))
                        .truncate()
                        .text_sm()
                        .child(book.name.clone()),
                )
        });

        let top = row()
            .px(px(20.))
            .py(px(14.))
            .gap(px(12.))
            .border_b_1()
            .border_color(c.line)
            .child(icon(I::Link2).size(px(20.)).text_color(c.dim))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.query)
                        .appearance(false)
                        .px_0()
                        .py_0()
                        .text_size(px(18.)),
                ),
            )
            .children(scope_control)
            .child(
                btn(cx, "close", icon(I::X).size(px(18.)), |s, w, cx| {
                    s.dismiss(w, cx)
                })
                .size(px(28.))
                .px_0()
                .text_color(c.dim),
            );

        let mut list = col().w(relative(0.46)).h(split_h).p(px(8.));
        if !self.matches.is_empty() {
            let summary = if query_empty {
                format!("{} · {}", self.t("Notatki", "Notes"), self.matches.len())
            } else {
                format!("{} · {}", self.t("Wyniki", "Results"), self.matches.len())
            };
            list = list.child(
                div()
                    .px(px(11.))
                    .pt(px(6.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.dim)
                    .child(summary),
            );
        }

        if !self.matches.is_empty() {
            list = list.child(
                gpui::list(
                    self.link_results.clone(),
                    cx.processor(move |s, i, _, cx| {
                        s.link_result_row(i, query_empty, cx).into_any_element()
                    }),
                )
                .flex_1()
                .min_h_0(),
            );
        }

        if self.matches.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .py_10()
                    .text_center()
                    .text_size(px(13.5))
                    .text_color(c.dim)
                    .child(
                        if self.search_pending {
                            self.t("Wyszukiwanie…", "Searching…")
                        } else if let Some(message) = &self.message {
                            message.as_str()
                        } else {
                            self.t("Brak wyników", "No results")
                        }
                        .to_owned(),
                    ),
            );
        }

        let mut detail = col()
            .id("search-context")
            .w(relative(0.54))
            .h(split_h)
            .border_l_1()
            .border_color(c.line)
            .p(px(24.))
            .gap(px(10.))
            .overflow_y_scroll();

        if let Some(hit) = self.matches.get(self.cursor)
            && let Some(note) = self.search_result_note(&hit.id)
        {
            let book = self.book(&note.book_id);
            let book_name = book.map_or("", |b| b.name.as_str());
            let meta_right = if !query_empty && hit.line > 0 {
                format!("{} {}", self.t("Wiersz", "Line"), hit.line)
            } else {
                self.t("Wybierz wiersz", "Choose a line").into()
            };
            detail = detail
                .child(
                    row()
                        .gap(px(7.))
                        .mb(px(4.))
                        .text_size(px(12.5))
                        .text_color(c.dim)
                        .when_some(book, |r, b| r.child(mini_book(&b.color)))
                        .child(div().truncate().child(book_name.to_owned()))
                        .child(space())
                        .child(div().flex_none().child(meta_right)),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .items_start()
                        .mb(px(2.))
                        .when(!note.emoji.is_empty(), |r| {
                            r.child(div().text_size(px(22.)).child(note.emoji.clone()))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(20.))
                                .line_height(px(26.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(c.ink)
                                .child(if note.title.is_empty() {
                                    self.t("Bez tytułu", "Untitled").to_owned()
                                } else {
                                    note.title.clone()
                                }),
                        ),
                );

            detail = detail.child(
                uniform_list(
                    "link-destination-lines",
                    note.body.split('\n').count() + 1,
                    cx.processor(|s, indices, _, cx| s.link_preview_rows(indices, cx)),
                )
                .track_scroll(&link.preview_scroll)
                .flex_1()
                .min_h_0()
                .w_full(),
            );
        }

        let format = row().gap_1().p(px(3.)).rounded_md().bg(c.wash).children(
            [
                (false, I::Link2, self.t("Pigułka", "Pill")),
                (true, I::FileText, self.t("Karta", "Card")),
            ]
            .into_iter()
            .map(|(preview, glyph, title)| {
                btn_plain(
                    cx,
                    ("link-format", usize::from(preview)),
                    row().gap_1().child(icon(glyph).size(px(14.))).child(title),
                    move |s, _, cx| {
                        if let Some(search) = &mut s.link_search {
                            search.preview = preview;
                        }
                        cx.notify();
                    },
                )
                .h(px(27.))
                .when(link.preview == preview, |button| {
                    button.bg(c.paper).text_color(c.ink)
                })
                .hover(|button| button.text_color(c.ink))
            }),
        );
        let footer = row()
            .px(px(20.))
            .py(px(11.))
            .gap(px(8.))
            .border_t_1()
            .border_color(c.line)
            .text_size(px(12.))
            .text_color(c.dim)
            .child(format)
            .child(space())
            .when(!self.matches.is_empty(), |r| {
                r.child(
                    btn(
                        cx,
                        "search-open-hit",
                        row()
                            .gap(px(8.))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(self.t("Wstaw link", "Insert link"))
                            .child(kbd("↵")),
                        |s, w, cx| s.apply(w, cx),
                    )
                    .h(px(28.))
                    .px(px(6.)),
                )
            });

        col()
            .id("link-search-modal")
            .w(modal_w)
            .rounded(px(20.))
            .shadow_xl()
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .overflow_hidden()
            .child(top)
            .child(row().items_stretch().child(list).child(detail))
            .child(footer)
    }

    fn share_panel(&self, cx: &Cx) -> Div {
        let Some(book) = self.active() else {
            return col();
        };
        let c = self.colors();
        let now = Local::now().timestamp_millis().max(0) as u64;
        let mut pane = col()
            .gap_4()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(book.name.clone()),
            )
            .child(self.caption(self.t(
                "Otwórz Sputnik na obu urządzeniach w tej samej sieci lokalnej lub Tailscale.",
                "Keep Sputnik open on both devices on the same local network or Tailscale.",
            )));

        if !book.connected || book.address.is_some() {
            let code = self.invite.as_ref().filter(|invite| {
                book.devices.iter().any(|device| {
                    device.id == invite.id && device.expires_at.is_some_and(|until| until > now)
                })
            });
            if let Some(invite) = code {
                pane = pane.child(
                    col()
                        .gap_2()
                        .items_center()
                        .p_3()
                        .rounded_lg()
                        .bg(c.wash)
                        .child(img(invite.qr.clone()).size(px(220.)).rounded_md())
                        .child(self.caption(self.t(
                            "Na drugim urządzeniu wybierz „Dołącz do notatnika”.",
                            "On the other device, choose “Join notebook”.",
                        )))
                        .child(self.caption(self.t(
                            "Kod dla jednego urządzenia · ważny 10 minut",
                            "One device per code · valid for 10 minutes",
                        )))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    btn(
                                        cx,
                                        "copy-qr",
                                        self.t("Kopiuj obraz QR", "Copy QR image"),
                                        |s, _, cx| {
                                            if let Some(invite) = &s.invite {
                                                cx.write_to_clipboard(ClipboardItem::new_image(
                                                    &invite.qr,
                                                ));
                                                s.message = Some(
                                                    s.t("Skopiowano obraz QR.", "QR image copied.")
                                                        .into(),
                                                );
                                            }
                                        },
                                    )
                                    .bg(c.paper),
                                )
                                .child(
                                    btn(
                                        cx,
                                        "copy-code",
                                        self.t("Kopiuj kod tekstowy", "Copy text code"),
                                        |s, _, cx| {
                                            if let Some(invite) = &s.invite {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    invite.code.clone(),
                                                ));
                                                s.message = Some(
                                                    s.t("Skopiowano kod.", "Code copied.").into(),
                                                );
                                            }
                                        },
                                    )
                                    .bg(c.paper),
                                ),
                        ),
                );
            } else {
                let mut permissions = row().gap_2();
                for read_only in [false, true] {
                    let label = if read_only {
                        self.t("Tylko odczyt", "Read only")
                    } else {
                        self.t("Z edycją", "Can edit")
                    };
                    permissions = permissions.child(
                        btn(cx, label, label, move |s, _, _| {
                            s.share_read_only = read_only
                        })
                        .bg(if self.share_read_only == read_only {
                            c.peach
                        } else {
                            c.wash
                        })
                        .when(self.share_read_only == read_only, |b| b.text_color(c.red)),
                    );
                }
                let mut add = col()
                    .gap_2()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(c.line)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t("Dodaj urządzenie", "Add device")),
                    )
                    .child(permissions);
                if !book.connected {
                    if self.share_network || self.addresses.is_empty() {
                        let mut addresses = row().gap_2().flex_wrap();
                        for address in &self.addresses {
                            let value = address.clone();
                            addresses = addresses.child(
                                btn(cx, address.clone(), address.clone(), move |s, w, cx| {
                                    s.form.update(cx, |f, cx| f.set_value(value.clone(), w, cx));
                                })
                                .bg(c.wash),
                            );
                        }
                        add = add
                            .child(
                                self.caption(
                                    self.t("Adres tego urządzenia", "This device’s address"),
                                ),
                            )
                            .child(Input::new(&self.form))
                            .child(addresses);
                    } else {
                        add = add.child(
                            btn(
                                cx,
                                "change-network",
                                self.t("Zmień adres sieciowy", "Change network address"),
                                |s, _, _| {
                                    s.share_network = true;
                                },
                            )
                            .self_start()
                            .text_color(c.dim),
                        );
                    }
                }
                pane = pane.child(add.child(self.strong(btn(
                    cx,
                    "show-qr",
                    label(I::QrCode, self.t("Pokaż kod QR", "Show QR code")),
                    |s, w, cx| s.apply(w, cx),
                ))));
            }

            if book.connected {
                let mut devices = col().gap_2().child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("Urządzenia", "Devices")),
                );
                let mut any = false;
                for device in &book.devices {
                    if device.expires_at.is_some_and(|until| until <= now) {
                        continue;
                    }
                    any = true;
                    let id = device.id.clone();
                    let access = if device.read_only {
                        self.t("Tylko odczyt", "Read only")
                    } else {
                        self.t("Z edycją", "Can edit")
                    };
                    devices = devices.child(row().gap_2().p_2().rounded_md().bg(c.wash)
                        .child(icon(if device.name.is_some() { I::Monitor } else { I::QrCode }))
                        .child(col().flex_1().min_w_0()
                            .child(div().truncate().child(device.name.clone().unwrap_or_else(|| self.t("Oczekuje na sparowanie", "Waiting to pair").into())))
                            .child(self.caption(access)))
                        .child(btn(cx, id.clone(), self.t("Usuń dostęp", "Remove access"), move |s, _, cx| {
                            s.command(Effect::Refresh, json!({"op":"revokeDevice","bookId":s.selected,"deviceId":id}), cx);
                        }).text_color(c.red)));
                }
                if !any {
                    devices =
                        devices.child(self.caption(
                            self.t("Brak sparowanych urządzeń.", "No paired devices yet."),
                        ));
                }
                pane = pane.child(devices);
            }
        } else {
            pane = pane.child(self.caption(if book.read_only {
                self.t("Dołączono · tylko odczyt", "Joined · read only")
            } else {
                self.t("Dołączono · z edycją", "Joined · can edit")
            }));
        }
        if book.connected {
            let sync_label = if book.address.is_some() && !book.listening {
                self.t("Wznów udostępnianie", "Resume sharing")
            } else {
                self.t("Synchronizuj", "Sync now")
            };
            pane = pane.child(
                row()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        btn(cx, "sync", label(I::RefreshCw, sync_label), |s, _, cx| {
                            s.command(Effect::Sync, json!({"op":"sync","bookId":s.selected}), cx);
                        })
                        .bg(c.wash),
                    )
                    .child(
                        btn(
                            cx,
                            "disconnect",
                            if book.address.is_some() {
                                self.t("Wyłącz udostępnianie", "Stop sharing")
                            } else {
                                self.t("Odłącz", "Disconnect")
                            },
                            |s, _, cx| {
                                s.command(
                                    Effect::Finish,
                                    json!({"op":"disconnect","bookId":s.selected}),
                                    cx,
                                )
                            },
                        )
                        .text_color(c.red),
                    ),
            );
        }
        pane
    }

    fn join_panel(&self, cx: &Cx) -> Div {
        let c = self.colors();
        col().gap_3()
            .child(self.caption(self.t(
                "Na urządzeniu udostępniającym wybierz „Pokaż kod QR”. Obie aplikacje muszą być otwarte w tej samej sieci lokalnej lub Tailscale.",
                "Choose “Show QR code” on the sharing device. Keep both apps open on the same local network or Tailscale.",
            )))
            .child(row().gap_2().flex_wrap()
                .child(self.strong(btn(cx, "open-qr", label(I::ScanQrCode, self.t("Wczytaj obraz QR", "Open QR image")),
                    |s, w, cx| s.pick_file(Effect::ScanQr, w, cx))))
                .child(btn(cx, "paste-qr", label(I::Clipboard, self.t("Wklej QR", "Paste QR")), |s, _, cx| {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(ClipboardEntry::Image(image)) = item.entries.into_iter()
                            .find(|entry| matches!(entry, ClipboardEntry::Image(_)))
                    {
                        s.send(Effect::ScanQr, Job::DecodeQr(image.bytes), cx);
                    } else {
                        s.message = Some(s.t("Schowek nie zawiera obrazu QR.", "The clipboard does not contain a QR image.").into());
                    }
                }).bg(c.wash)))
            .child(Input::new(&self.secret).mask_toggle())
            .child(Input::new(&self.form))
            .child(self.strong(btn(cx, "join-confirm", self.t("Dołącz", "Join"), |s, w, cx| s.apply(w, cx))))
    }

    pub fn resume_files(&mut self, files: PendingFiles, w: &mut Window, cx: &mut Cx) {
        let Some(note) = self
            .note(&files.note_id)
            .filter(|n| n.book_id == files.book_id)
            .cloned()
        else {
            return;
        };
        if self.draft.as_ref().is_none_or(|d| d.original.id != note.id) {
            self.edit(note, None, w, cx);
        }
        if let Some(d) = &self.draft {
            d.body.update(cx, |ed, cx| {
                ed.focus_line(files.cursor.block, None, w, cx);
            });
        }
        let album = files.block.kind == "album";
        self.media_editor(Some(files.block), album, w, cx);
        self.send(
            Effect::Attach,
            Job::Attach(
                files.paths,
                if album {
                    store::AttachKind::Album
                } else {
                    store::AttachKind::Audio
                },
            ),
            cx,
        );
    }

    pub fn pick_file(&mut self, effect: Effect, w: &mut Window, cx: &mut Cx) {
        let is_pdf = effect == Effect::AttachPdf;
        let album = !is_pdf && self.panel == Panel::Album;
        let panel = self.panel;
        // A system picker can deactivate the window and lock a private draft.
        // Remember the destination, then require a fresh unlock before attaching.
        let private = self
            .draft
            .as_ref()
            .filter(|d| d.original.hidden && !is_pdf)
            .and_then(|d| {
                let mut block = self.media.clone()?;
                block.title = self.form.read(cx).value().to_string();
                Some(PendingFiles {
                    book_id: d.original.book_id.clone(),
                    note_id: d.original.id.clone(),
                    cursor: d.body.read(cx).doc.selection.head,
                    block,
                    paths: vec![],
                })
            });
        if effect == Effect::Export {
            let Some(dirs) = UserDirs::new() else {
                self.message = Some(
                    self.t(
                        "Nie znaleziono katalogu użytkownika.",
                        "Home directory unavailable.",
                    )
                    .into(),
                );
                return;
            };
            let save = cx.prompt_for_new_path(
                dirs.document_dir().unwrap_or(dirs.home_dir()),
                Some("Sputnik.json"),
            );
            cx.spawn_in(w, async move |this, cx| {
                let path = save.await;
                let _ = this.update_in(cx, |s, _, cx| match path {
                    Ok(Ok(Some(path))) => s.send(effect, Job::Export(path), cx),
                    Ok(Ok(None)) => {}
                    _ => s.file_error(cx),
                });
            })
            .detach();
        } else {
            if effect == Effect::ScanQr {
                self.choosing_qr = true;
            }
            let open = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: album,
                prompt: None,
            });
            cx.spawn_in(w, async move |this, cx| {
                let paths = open.await;
                let _ = this.update_in(cx, |s, w, cx| {
                    if effect == Effect::ScanQr {
                        s.choosing_qr = false;
                    }
                    match paths {
                        Ok(Ok(Some(paths))) if !paths.is_empty() => {
                            if effect == Effect::ScanQr {
                                if s.panel == Panel::Join {
                                    s.send(effect, Job::ReadQr(paths[0].clone()), cx);
                                }
                            } else if effect == Effect::Import {
                                s.send(effect, Job::Import(paths[0].clone()), cx);
                            } else if is_pdf {
                                if s.draft.is_some() {
                                    s.send(
                                        Effect::AttachPdf,
                                        Job::Attach(paths, store::AttachKind::Pdf),
                                        cx,
                                    );
                                }
                            } else if s.panel == panel {
                                s.send(
                                    effect,
                                    Job::Attach(
                                        paths,
                                        if album {
                                            store::AttachKind::Album
                                        } else {
                                            store::AttachKind::Audio
                                        },
                                    ),
                                    cx,
                                );
                            } else if let Some(mut pending) = private {
                                pending.paths = paths;
                                s.select(Some(pending.book_id.clone()));
                                s.pending_files = Some(pending);
                                s.show(Panel::Unlock, w, cx);
                            }
                        }
                        Ok(Ok(_)) => {}
                        _ => s.file_error(cx),
                    }
                });
            })
            .detach();
        }
    }

    fn file_error(&mut self, cx: &mut Cx) {
        self.message = Some(
            self.t(
                "Nie można otworzyć okna plików. Sprawdź obsługę okien systemowych.",
                "File dialog unavailable. Check desktop portal support.",
            )
            .into(),
        );
        cx.notify();
    }

    fn settings_panel(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let mut languages = row().gap_2();
        let mut scroll_speeds = row().gap_1().flex_wrap();
        let mut sleep = row().gap_1().flex_wrap();
        let mut audio_days = row().gap_1().flex_wrap();
        let mut audio_min = row().gap_1().flex_wrap();
        let settings = &self.db.settings;
        let (family, _, dark) = themes::selected(self.theme_id());
        let variant = if dark {
            self.t("Ciemny", "Dark")
        } else {
            self.t("Jasny", "Light")
        };
        let current = format!("{} · {variant}", self.t(family.pl, family.en));
        for (language, name) in [("pl", "Polski"), ("en", "English")] {
            languages = languages.child(self.chip(
                cx,
                name,
                settings.language == language,
                move |s, _, cx| s.setting("language", json!(language), cx),
            ));
        }
        let scroll_speed = scroll::Scrolling::speed(cx);
        for (speed, label) in scroll::SPEEDS {
            scroll_speeds = scroll_speeds.child(self.chip(
                cx,
                label,
                scroll_speed == speed,
                move |s, _, cx| {
                    if let Err(error) = scroll::Scrolling::set_speed(speed, cx) {
                        eprintln!("Could not save scroll speed: {error:#}");
                        s.message = Some(
                            s.t(
                                "Nie udało się zapisać prędkości przewijania.",
                                "Could not save scroll speed.",
                            )
                            .into(),
                        );
                    }
                },
            ));
        }
        for (days, name) in [
            (0, self.t("Nigdy", "Never")),
            (7, "7"),
            (14, "14"),
            (30, "30"),
            (90, "90"),
        ] {
            sleep = sleep.child(self.chip(
                cx,
                name,
                settings.sleep_days == days,
                move |s, _, cx| s.setting("sleepDays", json!(days), cx),
            ));
        }
        for (days, id, name) in [
            (0, "ac-0", self.t("Nigdy", "Never")),
            (7, "ac-7", "7"),
            (14, "ac-14", "14"),
            (30, "ac-30", "30"),
            (90, "ac-90", "90"),
        ] {
            let on = settings.audio_cleanup_days == days;
            let c = self.colors();
            audio_days = audio_days.child(
                btn(cx, id, name, move |s, _, cx| {
                    s.setting("audioCleanupDays", json!(days), cx)
                })
                .text_size(px(13.))
                .rounded(px(9.))
                .bg(c.wash)
                .when(on, |b| {
                    b.bg(c.peach)
                        .text_color(c.red)
                        .font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }
        for (mb, id, name) in [
            (0, "amb-0", self.t("Wszystkie", "All")),
            (1, "amb-1", "1 MB"),
            (2, "amb-2", "2 MB"),
            (5, "amb-5", "5 MB"),
            (10, "amb-10", "10 MB"),
        ] {
            let on = settings.audio_cleanup_min_mb == mb;
            let c = self.colors();
            audio_min = audio_min.child(
                btn(cx, id, name, move |s, _, cx| {
                    s.setting("audioCleanupMinMb", json!(mb), cx)
                })
                .text_size(px(13.))
                .rounded(px(9.))
                .bg(c.wash)
                .when(on, |b| {
                    b.bg(c.peach)
                        .text_color(c.red)
                        .font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }
        let mut pane = col()
            .gap_3()
            .child(
                btn_plain(
                    cx,
                    "open-themes",
                    row()
                        .w_full()
                        .gap_2()
                        .child(div().size(px(10.)).rounded_full().bg(c.red))
                        .child(self.t("Motywy", "Themes"))
                        .child(space())
                        .child(self.caption(current))
                        .child(icon(I::ChevronRight).text_color(c.dim)),
                    |s, w, cx| s.show(Panel::Themes, w, cx),
                )
                .w_full()
                .h(px(42.))
                .px_3()
                .bg(c.wash)
                .hover(|button| button.bg(c.peach)),
            )
            .child(self.caption(self.t("Język", "Language")))
            .child(languages)
            .child(self.caption(self.t("Prędkość przewijania", "Scroll speed")))
            .child(scroll_speeds)
            .child(self.caption(self.t(
                "Lokalna, bezstratna kompresja notatek z mediami po dniach bezczynności:",
                "Losslessly compress notes with media locally after this many idle days:",
            )))
            .child(sleep)
            .child(self.caption(self.t(
                "Automatycznie zamieniaj duże głosówki (z gotową transkrypcją) na zwijany blok tekstu po dniach:",
                "Auto-convert large transcribed voice notes into a collapsible text block after days:",
            )))
            .child(audio_days);
        if settings.audio_cleanup_days > 0 {
            pane = pane
                .child(self.caption(self.t(
                    "Minimalny rozmiar pliku audio do auto-zamiany:",
                    "Minimum audio file size for auto-convert:",
                )))
                .child(audio_min);
        }
        pane.child(self.caption(self.t(
            "Kopia JSON zawiera zwykłe notatki i multimedia w postaci jawnej. Sejf pozostaje zaszyfrowany. Import dodaje oddzielne notatniki.",
            "JSON backups include ordinary notes and media in plain text. Vaults remain encrypted. Import adds separate notebooks.",
        )))
        .child(
            row()
                .gap_2()
                .child(self.strong(btn(
                    cx,
                    "export",
                    self.t("Eksportuj JSON", "Export JSON"),
                    |s, w, cx| s.pick_file(Effect::Export, w, cx),
                )))
                .child(
                    btn(
                        cx,
                        "import",
                        self.t("Importuj JSON", "Import JSON"),
                        |s, w, cx| s.pick_file(Effect::Import, w, cx),
                    )
                    .bg(self.colors().wash),
                ),
        )
    }

    pub(crate) fn setting(&mut self, key: &str, value: Value, cx: &mut Cx) {
        let mut cmd = json!(self.db.settings);
        cmd["op"] = json!("settings");
        cmd[key] = value;
        self.command(Effect::Settings, cmd, cx);
    }

    pub fn dialog(&self, w: &mut Window, cx: &mut Cx, frame: &motion::Frame) -> Div {
        let c = self.colors();
        let overlay = row()
            .absolute()
            .inset_0()
            .justify_center()
            .child(dialog_scrim(frame.scrim))
            .occlude();
        let surface = frame.panel_enter;
        if matches!(
            self.panel,
            Panel::Routine | Panel::QuickDestination | Panel::FileQuick
        ) {
            return overlay.items_center().child(dialog_surface(
                self.home_panel(cx),
                surface,
                false,
            ));
        }
        if self.panel == Panel::Search
            && surface < 1.
            && let Some(origin) = self.home.search_origin
        {
            return overlay.child(self.home_search_morph(origin, surface, w, cx));
        }
        if self.panel == Panel::Gallery {
            return overlay.child(dialog_surface(self.gallery(w, cx), surface, true));
        }
        if self.panel == Panel::Variables {
            return overlay.child(dialog_surface(
                self.variable_history_dialog(cx),
                surface,
                false,
            ));
        }
        if self.panel == Panel::Formula {
            return overlay
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                )
                .child(dialog_surface(self.formula_dialog(w, cx), surface, false));
        }
        if self.panel == Panel::TableQuery {
            return overlay
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                )
                .child(dialog_surface(self.query_dialog(w, cx), surface, false));
        }
        if self.panel == Panel::VariablePicker {
            return overlay
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                )
                .child(dialog_surface(
                    self.variable_picker_dialog(w, cx),
                    surface,
                    false,
                ));
        }
        if self.panel == Panel::Themes {
            return overlay.child(dialog_surface(self.theme_gallery(w, cx), surface, false));
        }
        if matches!(self.panel, Panel::Search | Panel::NoteSearch) {
            let link_search = self.link_search.is_some();
            let modal = if link_search {
                self.link_search_modal(w, cx).into_any_element()
            } else {
                self.unified_search_modal(w, cx).into_any_element()
            };
            return overlay
                // Keep the search field in place as results arrive or the query changes.
                .when(!link_search, |overlay| {
                    overlay
                        .items_start()
                        .pt((w.viewport_size().height * 0.15).min(px(120.)))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                )
                .child(
                    dialog_surface(modal, surface, false)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                );
        }
        let title = match self.panel {
            Panel::Create => self.t("Nowy notatnik", "New notebook"),
            Panel::Rename => self.t("Opcje notatnika", "Notebook options"),
            Panel::DeleteBook => self.t("Usunąć notatnik?", "Delete notebook?"),
            Panel::Settings => self.t("Ustawienia", "Settings"),
            Panel::Share => self.t("Synchronizacja", "Sync"),
            Panel::Join => self.t("Dołącz do notatnika", "Join notebook"),
            Panel::Date if !self.picker.show_repeat => self.t("Data w tekście", "Inline date"),
            Panel::Album => "Album",
            Panel::Voice => self.t("Głosówka", "Voice note"),
            Panel::Delete => self.t("Usunąć notatkę?", "Delete note?"),
            Panel::Discard => self.t("Odrzucić zmiany?", "Discard changes?"),
            _ => "",
        };
        let width = match self.panel {
            Panel::Date => 362.,
            Panel::Unlock => 384.,
            _ => 520.,
        };
        let mut content = col().gap_4().when(
            !title.is_empty() || self.panel == Panel::Unlock,
            |content| {
                content.child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD)
                                .child(title),
                        )
                        .child(
                            btn(cx, "close", icon(I::X), |s, w, cx| s.dismiss(w, cx))
                                .text_color(c.dim),
                        ),
                )
            },
        );
        let pane = match self.panel {
            Panel::Share => self.share_panel(cx),
            Panel::Join => self.join_panel(cx),
            Panel::Settings => self.settings_panel(cx),
            Panel::Date => self.date_panel(cx),
            Panel::Album | Panel::Voice => self.media_panel(cx),
            Panel::Create | Panel::Rename => {
                let mut swatches = row().gap_2();
                for color in COLORS {
                    swatches = swatches.child(
                        btn(cx, color, book_icon(color), move |s, _, _| {
                            s.color = color.into()
                        })
                        .when(color == self.color, |b| {
                            b.bg(c.wash).border_1().border_color(c.dim)
                        }),
                    );
                }
                let book = self.active().filter(|_| self.panel == Panel::Rename);
                let mut pane = col().gap_3();
                if let Some(book) = book.filter(|book| book.read_only) {
                    pane = pane.child(book.name.clone());
                } else {
                    pane = pane
                        .child(Input::new(&self.form))
                        .child(swatches)
                        .child(self.done(cx));
                }
                pane.when(book.is_some(), |pane| {
                    pane.child(
                        btn(
                            cx,
                            "delete-book",
                            self.t("Usuń notatnik…", "Delete notebook…"),
                            |s, w, cx| s.show(Panel::DeleteBook, w, cx),
                        )
                        .text_color(c.red),
                    )
                })
            }
            Panel::DeleteBook => self.delete_book_panel(cx),
            Panel::Unlock => self.vault_dialog(w, cx),
            Panel::Delete | Panel::Discard => row()
                .gap_2()
                .justify_end()
                .child(
                    btn(cx, "cancel", self.t("Anuluj", "Cancel"), |s, w, cx| {
                        s.dismiss(w, cx)
                    })
                    .bg(c.wash),
                )
                .child(
                    btn(
                        cx,
                        "confirm",
                        if self.panel == Panel::Delete {
                            self.t("Usuń", "Delete")
                        } else {
                            self.t("Odrzuć", "Discard")
                        },
                        |s, w, cx| s.apply(w, cx),
                    )
                    .bg(c.peach)
                    .text_color(c.red),
                ),
            _ => col(),
        };
        content = content.child(pane);
        overlay.child(dialog_surface(
            div()
                .id("dialog")
                .rounded(px(18.))
                .shadow_xl()
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .p_6()
                .max_h(w.viewport_size().height - px(36.))
                .w(px(width))
                .overflow_y_scroll()
                .child(content),
            surface,
            false,
        ))
    }
}
