use super::*;
use crate::rich_doc::{DocPos, plain_snippet};
use directories::UserDirs;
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

impl Notebook {
    pub fn dismiss(&mut self, w: &mut Window, cx: &mut Cx) {
        self.emoji_picker.close();
        self.pending_files = None;
        if self.panel == Panel::Voice {
            self.sound(audio::Action::Stop);
        }
        if self.panel == Panel::PdfViewer {
            self.pdf_viewer = None;
        }
        if self.panel == Panel::Search {
            self.query.update(cx, |q, cx| q.set_value("", w, cx));
            self.search_pending = false;
            self.matches.clear();
            self.cursor = 0;
            self.search_scroll.set_offset(point(px(0.), px(0.)));
        }
        self.panel = Panel::None;
        self.secret = input("", "", true, w, cx);
        self.form = input("", "", false, w, cx);
        self.media = None;
        self.invite = None;
        self.addresses.clear();
        self.message = None;
        if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
            d.body.update(cx, |s, cx| s.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub fn show(&mut self, panel: Panel, w: &mut Window, cx: &mut Cx) {
        self.emoji_picker.close();
        self.panel = panel;
        self.message = None;
        self.focus.focus(w, cx);
        match panel {
            Panel::Create | Panel::Rename => {
                let book = self.active().filter(|_| panel == Panel::Rename);
                let name = book.map_or("", |b| &b.name).to_string();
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
                self.form.update(cx, |s, cx| s.focus(w, cx));
            }
            Panel::Unlock | Panel::Join => {
                let hint = if panel == Panel::Unlock {
                    self.t("Hasło lub PIN", "Password or PIN")
                } else {
                    self.t("Wklej kod zaproszenia", "Paste invitation code")
                };
                self.secret = input("", hint, true, w, cx);
                self.secret.update(cx, |s, cx| s.focus(w, cx));
            }
            Panel::Search => {
                self.scope = self.selected.is_some();
                let hint = self.t("Szukaj w treści…", "Search notes…");
                self.query.update(cx, |s, cx| {
                    s.set_placeholder(hint, w, cx);
                    s.focus(w, cx);
                });
                self.search(cx);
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
            Panel::Search => {
                if let Some(hit) = self.matches.get(self.cursor).cloned() {
                    self.jump(&hit, w, cx);
                }
            }
            Panel::Create | Panel::Rename => {
                let name = self.form.read(cx).value().trim().to_owned();
                let mut cmd = json!({"op":"createBook","name":name,"color":self.color});
                if self.panel == Panel::Rename {
                    cmd["op"] = json!("renameBook");
                    cmd["bookId"] = json!(self.selected);
                }
                self.command(Effect::Finish, cmd, cx);
            }
            Panel::Join | Panel::Unlock => {
                let value = self.secret.read(cx).value();
                let cmd = if self.panel == Panel::Join {
                    json!({"op":"join","invite":value.trim()})
                } else {
                    json!({"op":"unlock","password":value.as_str(),"bookId":self.selected})
                };
                let effect = if self.panel == Panel::Join {
                    Effect::Finish
                } else {
                    Effect::Unlock
                };
                self.command(effect, cmd, cx);
            }
            Panel::Share => {
                let value = self.form.read(cx).value();
                if value.trim().parse::<std::net::SocketAddr>().is_err() {
                    self.message = Some(
                        self.t(
                            "Podaj lokalny adres IP i port, np. 192.168.1.10:43797.",
                            "Use a local IP and port, such as 192.168.1.10:43797.",
                        )
                        .into(),
                    );
                    return;
                }
                self.command(
                    Effect::Refresh,
                    json!({"op":"connect","bookId":self.selected,"address":value.trim()}),
                    cx,
                );
            }
            Panel::Delete => {
                if let Some(d) = &self.draft {
                    self.command(Effect::Save,json!({"op":"deleteNote","id":d.original.id,"revision":d.original.revision}),cx);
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

    pub fn search(&mut self, cx: &mut Cx) {
        self.search_id += 1;
        let query = self.query.read(cx).value();
        if query.trim().is_empty() {
            self.search_pending = false;
            let scope_book = self.scope.then(|| self.selected.as_deref()).flatten();
            let mut notes: Vec<&Note> = self
                .db
                .notes
                .iter()
                .filter(|n| scope_book.is_none_or(|b| n.book_id == b))
                .collect();
            notes.sort_by_key(|n| std::cmp::Reverse(n.modified));
            let lang = self.db.settings.language.clone();
            self.matches = notes
                .into_iter()
                .map(|n| {
                    let preview = n
                        .body
                        .lines()
                        .find_map(|line| {
                            if let Some(id) = rich_doc::media_id_from_line(line) {
                                n.media
                                    .iter()
                                    .find(|m| m.id == id)
                                    .map(|m| m.title.clone())
                                    .filter(|t| !t.trim().is_empty())
                            } else {
                                let clean = plain_snippet(line, &lang, false);
                                (!clean.is_empty()).then_some(clean)
                            }
                        })
                        .unwrap_or_else(|| {
                            self.book(&n.book_id)
                                .map_or_else(String::new, |b| b.name.clone())
                        });
                    Hit {
                        id: n.id.clone(),
                        line: 0,
                        text: preview,
                        column: None,
                        length: None,
                        date: String::new(),
                        media_id: None,
                        marker_id: None,
                        marker_y: None,
                    }
                })
                .collect();
            self.cursor = 0;
            self.search_scroll.set_offset(point(px(0.), px(0.)));
        } else {
            // Keep existing hits on screen until the worker responds so typing doesn't flash empty results.
            self.search_pending = true;
            let mut cmd = json!({"op":"search","query":query.as_str()});
            if self.scope {
                cmd["bookId"] = json!(self.selected);
            }
            self.command(Effect::Search(self.search_id), cmd, cx);
        }
        cx.notify();
    }

    fn format_modified(&self, modified_ms: i64) -> String {
        use chrono::TimeZone;
        let Some(dt) = Local.timestamp_millis_opt(modified_ms).single() else {
            return String::new();
        };
        let today = Local::now().date_naive();
        let d = dt.date_naive();
        if d == today {
            format!("{}, {}", self.t("Dziś", "Today"), dt.format("%H:%M"))
        } else if d == today.pred_opt().unwrap_or(today) {
            format!("{}, {}", self.t("Wczoraj", "Yesterday"), dt.format("%H:%M"))
        } else {
            let months_pl = [
                "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
            ];
            let months_en = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m = if self.db.settings.language == "en" {
                months_en[d.month0() as usize]
            } else {
                months_pl[d.month0() as usize]
            };
            if d.year() == today.year() {
                format!("{} {m}", d.day())
            } else {
                format!("{} {m} {}", d.day(), d.year())
            }
        }
    }

    fn search_modal(&self, w: &Window, cx: &Cx) -> Stateful<Div> {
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

        let scope_content = if self.scope
            && let Some(book) = self.active()
        {
            row()
                .gap(px(7.))
                .child(mini_book(&book.color))
                .child(
                    div()
                        .max_w(px(150.))
                        .truncate()
                        .text_size(px(13.))
                        .text_color(c.ink)
                        .child(book.name.clone()),
                )
                .child(icon(I::ChevronDown).size(px(13.)).text_color(c.dim))
        } else {
            row()
                .gap(px(7.))
                .child(icon(I::Layers).size(px(14.)).text_color(c.dim))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(c.ink)
                        .child(self.t("Wszystkie", "All notes")),
                )
                .when(self.active().is_some(), |r| {
                    r.child(icon(I::ChevronDown).size(px(13.)).text_color(c.dim))
                })
        };

        let top = row()
            .px(px(20.))
            .py(px(14.))
            .gap(px(12.))
            .border_b_1()
            .border_color(c.line)
            .child(icon(I::Search).size(px(20.)).text_color(c.dim))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.query)
                        .appearance(false)
                        .px_0()
                        .py_0()
                        .text_size(px(18.)),
                ),
            )
            .child(
                btn(cx, "search-scope", scope_content, |s, _, cx| {
                    if s.active().is_some() {
                        s.scope = !s.scope;
                        s.search(cx);
                    }
                })
                .h(px(32.))
                .px(px(10.))
                .rounded(px(9.))
                .bg(c.wash),
            )
            .child(
                btn(cx, "close", icon(I::X).size(px(18.)), |s, w, cx| {
                    s.dismiss(w, cx)
                })
                .size(px(28.))
                .px_0()
                .text_color(c.dim),
            );

        let mut list = col()
            .id("results")
            .w(relative(0.46))
            .h(split_h)
            .p(px(8.))
            .gap(px(2.))
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll);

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

        for (i, hit) in self.matches.iter().enumerate() {
            let Some(note) = self.note(&hit.id) else {
                continue;
            };
            let hit = hit.clone();
            let selected = i == self.cursor;
            let is_marker = hit.marker_id.is_some();
            let hit_preview = if is_marker || hit.line == 0 {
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
                            .child(format!("L{}", hit.line + 1)),
                    )
                });
            list = list.child(
                btn_plain(cx, ("hit", i), content, move |s, w, cx| s.jump(&hit, w, cx))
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
            );
        }

        if self.matches.is_empty() && !self.search_pending {
            list = list.child(
                div()
                    .w_full()
                    .py_10()
                    .text_center()
                    .text_size(px(13.5))
                    .text_color(c.dim)
                    .child(self.t("Brak wyników", "No results")),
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
            && let Some(note) = self.note(&hit.id)
        {
            let book = self.book(&note.book_id);
            let book_name = book.map_or("", |b| b.name.as_str());
            let meta_right = if hit.marker_id.is_some() {
                self.t("Znacznik na kartce", "Sheet marker").to_owned()
            } else if !query_empty && hit.line > 0 {
                format!("{} {}", self.t("Wiersz", "Line"), hit.line + 1)
            } else {
                self.format_modified(note.modified)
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

            if hit.marker_id.is_some() {
                detail = detail
                    .child(
                        row()
                            .gap_2()
                            .mt_1()
                            .text_color(c.red)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon(I::Bookmark).size(px(15.)).text_color(c.red))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(hit.text.trim_start_matches("§ ").to_owned()),
                            ),
                    )
                    .child(
                        self.caption(self.t(
                            "Enter otworzy kartkę bezpośrednio przy tym znaczniku.",
                            "Press Enter to open the sheet right at this marker.",
                        ))
                        .mt_1(),
                    );
            } else if query_empty {
                let mut shown = 0;
                for line in note.body.lines() {
                    if shown >= 8 {
                        break;
                    }
                    let clean = if let Some(id) = rich_doc::media_id_from_line(line) {
                        note.media
                            .iter()
                            .find(|m| m.id == id)
                            .map(|m| m.title.clone())
                            .unwrap_or_default()
                    } else {
                        plain_snippet(line, &self.db.settings.language, false)
                    };
                    if clean.trim().is_empty() {
                        continue;
                    }
                    shown += 1;
                    detail = detail.child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .text_color(c.dim)
                            .child(clean),
                    );
                }
            } else {
                let start = hit.line.saturating_sub(2);
                for (i, line) in std::iter::once(note.title.as_str())
                    .chain(note.body.lines())
                    .enumerate()
                    .skip(start)
                    .take(6)
                {
                    if i == 0 {
                        continue;
                    }
                    let clean = if let Some(id) = rich_doc::media_id_from_line(line) {
                        note.media
                            .iter()
                            .find(|m| m.id == id)
                            .map(|m| m.title.clone())
                            .unwrap_or_default()
                    } else {
                        plain_snippet(line, &self.db.settings.language, false)
                    };
                    if clean.trim().is_empty() {
                        continue;
                    }
                    let is_match = i == hit.line;
                    detail = detail.child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .text_color(if is_match { c.ink } else { c.dim })
                            .when(is_match, |d| {
                                d.px(px(6.))
                                    .py(px(2.))
                                    .mx(px(-6.))
                                    .rounded(px(6.))
                                    .bg(c.peach)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .child(clean),
                    );
                }
            }
        }

        let footer = row()
            .px(px(20.))
            .py(px(11.))
            .gap(px(8.))
            .border_t_1()
            .border_color(c.line)
            .text_size(px(12.))
            .text_color(c.dim)
            .child(kbd("↑"))
            .child(kbd("↓"))
            .child(self.t("Nawigacja", "Navigate"))
            .child(div().ml(px(6.)).child(kbd("esc")))
            .child(self.t("Zamknij", "Close"))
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
                            .child(self.t("Otwórz w notatce", "Open in note"))
                            .child(kbd("↵")),
                        |s, w, cx| s.apply(w, cx),
                    )
                    .h(px(28.))
                    .px(px(6.)),
                )
            });

        col()
            .id("search-modal")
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
        let mut pane = col().gap_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(book.name.clone()))
            .child(self.caption(self.t("Bezpośrednio w LAN lub Tailscale. Obie aplikacje muszą być otwarte. Połączenie jest szyfrowane.",
                "Direct encrypted exchange over LAN or Tailscale. Keep both apps open.")));
        if !book.connected {
            pane = pane.child(self.caption(self.t(
                "1. Wybierz lokalny adres tego komputera i port.",
                "1. Choose this computer’s local address and port.",
            )));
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
            return pane
                .child(addresses)
                .child(Input::new(&self.form))
                .child(self.strong(btn(
                    cx,
                    "listen",
                    self.t("Włącz połączenia P2P", "Enable peer connections"),
                    |s, w, cx| s.apply(w, cx),
                )));
        }
        if let Some(address) = &book.address {
            let status = if book.listening {
                self.t("Nasłuchiwanie", "Listening")
            } else {
                self.t("Brak połączenia", "Not listening")
            };
            pane = pane
                .child(self.caption(format!("{status}  ·  {address}")))
                .child(self.caption(self.t(
                    "2. Utwórz prywatny kod. Na drugim urządzeniu wybierz „Dołącz z kodem”.",
                    "2. Create a private code. Choose “Join with code” on the other device.",
                )));
            let mut invite = row().gap_2();
            for read_only in [true, false] {
                let label = if read_only {
                    self.t("Tylko odczyt", "Read only")
                } else {
                    self.t("Z edycją", "Can edit")
                };
                invite = invite.child(
                    btn(cx, label, label, move |s, _, cx| {
                        s.invite = None;
                        s.command(
                            Effect::Invite,
                            json!({"op":"invite","bookId":s.selected,"readOnly":read_only}),
                            cx,
                        );
                    })
                    .bg(c.wash),
                );
            }
            pane = pane.child(invite);
            if self.invite.is_some() {
                pane = pane.child(self.strong(btn(
                    cx,
                    "copy-code",
                    label(I::Copy, self.t("Kopiuj prywatny kod", "Copy private code")),
                    |s, _, cx| {
                        if let Some(code) = &s.invite {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                            s.message = Some(
                                s.t(
                                    "Skopiowano. Przekaż kod tylko zaufanej osobie.",
                                    "Copied. Share only with a trusted recipient.",
                                )
                                .into(),
                            );
                        }
                    },
                )));
            }
            pane = pane.child(self.caption(self.t(
                "Odłączenie unieważni oba kody. Kod nie zawiera hasła do sejfu.",
                "Disconnecting revokes both codes. Codes do not include the vault password.",
            )));
        } else {
            pane = pane.child(self.caption(if book.read_only {
                self.t("Połączono · tylko odczyt", "Paired · read only")
            } else {
                self.t("Połączono · edycja", "Paired · can edit")
            }));
        }
        pane.child(
            row()
                .justify_between()
                .child(
                    btn(
                        cx,
                        "sync",
                        label(I::RefreshCw, self.t("Synchronizuj", "Sync now")),
                        |s, _, cx| {
                            s.command(Effect::Sync, json!({"op":"sync","bookId":s.selected}), cx);
                        },
                    )
                    .bg(c.wash),
                )
                .child(
                    btn(
                        cx,
                        "disconnect",
                        self.t("Odłącz", "Disconnect"),
                        |s, _, cx| {
                            s.command(
                                Effect::Finish,
                                json!({"op":"disconnect","bookId":s.selected}),
                                cx,
                            );
                        },
                    )
                    .text_color(c.red),
                ),
        )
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
            let open = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: album,
                prompt: None,
            });
            cx.spawn_in(w, async move |this, cx| {
                let paths = open.await;
                let _ = this.update_in(cx, |s, w, cx| match paths {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if effect == Effect::Import {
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
        let mut themes = row().gap_2();
        let mut languages = row().gap_2();
        let mut sleep = row().gap_1().flex_wrap();
        let mut audio_days = row().gap_1().flex_wrap();
        let mut audio_min = row().gap_1().flex_wrap();
        let settings = &self.db.settings;
        for (theme, name) in [
            ("light", self.t("Jasny", "Light")),
            ("dark", self.t("Ciemny", "Dark")),
            ("rose", self.t("Różany", "Rose")),
        ] {
            themes = themes.child(
                self.chip(cx, name, settings.theme == theme, move |s, _, cx| {
                    s.setting("theme", json!(theme), cx)
                }),
            );
        }
        for (language, name) in [("pl", "Polski"), ("en", "English")] {
            languages = languages.child(self.chip(
                cx,
                name,
                settings.language == language,
                move |s, _, cx| s.setting("language", json!(language), cx),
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
            .child(self.caption(self.t("Motyw", "Appearance")))
            .child(themes)
            .child(self.caption(self.t("Język", "Language")))
            .child(languages)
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

    fn setting(&mut self, key: &str, value: Value, cx: &mut Cx) {
        let mut cmd = json!(self.db.settings);
        cmd["op"] = json!("settings");
        cmd[key] = value;
        self.command(Effect::Settings, cmd, cx);
    }

    pub fn dialog(&self, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let overlay = row()
            .absolute()
            .inset_0()
            .justify_center()
            .bg(rgba(0x14141e55))
            .occlude();
        if self.panel == Panel::Gallery {
            return overlay.child(self.gallery(w, cx));
        }
        if self.panel == Panel::PdfViewer {
            return overlay.child(self.pdf_viewer_view(w, cx));
        }
        if self.panel == Panel::Search {
            return overlay
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                )
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(self.search_modal(w, cx)),
                );
        }
        let title = match self.panel {
            Panel::Create => self.t("Nowy notatnik", "New notebook"),
            Panel::Rename => self.t("Edytuj notatnik", "Edit notebook"),
            Panel::Settings => self.t("Ustawienia", "Settings"),
            Panel::Unlock => self.t("Prywatne notatki", "Private notes"),
            Panel::Share => self.t("Udostępnij notatnik", "Share notebook"),
            Panel::Join => self.t("Dołącz z kodem", "Join with code"),
            Panel::Date => self.t("Data i powtarzanie", "Date and repeat"),
            Panel::Album => "Album",
            Panel::Voice => self.t("Głosówka", "Voice note"),
            Panel::Delete => self.t("Usunąć notatkę?", "Delete note?"),
            Panel::Discard => self.t("Odrzucić zmiany?", "Discard changes?"),
            _ => "",
        };
        let width = match self.panel {
            Panel::Date => 722.,
            _ => 520.,
        };
        let mut content = col().gap_4().child(
            row()
                .justify_between()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .child(title),
                )
                .child(btn(cx, "close", icon(I::X), |s, w, cx| s.dismiss(w, cx)).text_color(c.dim)),
        );
        let pane = match self.panel {
            Panel::Share => self.share_panel(cx),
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
                col()
                    .gap_3()
                    .child(Input::new(&self.form))
                    .child(swatches)
                    .child(self.done(cx))
            }
            Panel::Join | Panel::Unlock => {
                let hint = if self.panel == Panel::Join {
                    self.t("Wklej kod z drugiego urządzenia. Obie aplikacje muszą być otwarte w LAN lub Tailscale.",
                        "Paste the other device’s code. Keep both apps open on LAN or Tailscale.")
                } else if self.active().is_some_and(|b| b.protected) {
                    self.t("Po odblokowaniu zmienisz widoczność kłódką przy tytule. Sejf zamyka się po utracie fokusu lub 5 minutach bezczynności.",
                        "Use the lock beside each title to change visibility. The vault locks on focus loss or after 5 idle minutes.")
                } else {
                    self.t("Ustaw osobne hasło (min. 8 znaków) lub 6-cyfrowy PIN. Potem użyj kłódki obok notatki, aby ją ukryć. Nie można wycofać wcześniejszych kopii.",
                        "Set a separate password (8+ characters) or 6-digit PIN. Use the lock beside a note to hide it. Earlier copies cannot be recalled.")
                };
                col()
                    .gap_3()
                    .child(self.caption(hint))
                    .child(Input::new(&self.secret).mask_toggle())
                    .child(self.done(cx))
            }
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
        overlay.child(
            div()
                .id("dialog")
                .rounded(px(18.))
                .shadow_xl()
                .bg(c.paper)
                .p_6()
                .max_h(w.viewport_size().height - px(36.))
                .w(px(width))
                .overflow_y_scroll()
                .child(content),
        )
    }
}
