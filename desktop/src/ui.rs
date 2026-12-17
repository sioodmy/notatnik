use super::*;
pub use gpui_kit_assets::IconName as I;

pub type Button = Stateful<Div>;
pub const DATE_LABEL_SIZE: f32 = 12.5;
pub const NOTE_FONT: &str = "Lexend";
pub const DARK_ACCENT: u32 = 0x8eafea;
const SIDEBAR_WIDTH: f32 = 236.;

#[derive(Clone)]
pub struct DraggedNote {
    pub id: String,
    pub title: String,
    pub colors: Colors,
}

impl Render for DraggedNote {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(280.))
            .truncate()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(self.colors.paper)
            .border_1()
            .border_color(self.colors.line)
            .shadow_md()
            .text_color(self.colors.ink)
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.title.clone())
    }
}

#[derive(Clone)]
pub struct DraggedWidget {
    pub id: String,
    pub title: String,
    pub colors: Colors,
}

impl Render for DraggedWidget {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .max_w(px(280.))
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(self.colors.paper)
            .border_1()
            .border_color(self.colors.line)
            .shadow_md()
            .text_color(self.colors.ink)
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                icon(I::GripVertical)
                    .size(px(14.))
                    .text_color(self.colors.dim),
            )
            .child(div().truncate().child(self.title.clone()))
    }
}

fn motion_progress(started: Instant, millis: f32) -> Option<f32> {
    let t = started.elapsed().as_secs_f32() * 1000. / millis;
    (t < 1.).then(|| gpui::ease_out_quint()(t))
}

pub struct NoteMove {
    upper: String,
    lower: String,
    upper_height: Pixels,
    lower_height: Pixels,
    started: Option<Instant>,
}

impl NoteMove {
    fn progress(&self) -> Option<f32> {
        self.started
            .and_then(|started| motion_progress(started, 320.))
    }

    fn offset(&self, id: &str) -> Option<Pixels> {
        let progress = self.progress()?;
        let distance = if id == self.upper {
            -self.lower_height
        } else if id == self.lower {
            self.upper_height
        } else {
            return None;
        };
        Some(distance * (1. - progress))
    }
}

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn topbar() -> Div {
    row().w_full().h(px(68.)).flex_none().px_5()
}
pub fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn space() -> Div {
    div().flex_1()
}
pub fn icon(name: I) -> gpui_component::Icon {
    gpui_component::Icon::new(name).flex_none().size(px(17.))
}

/// Sputnik's spherical body and four swept antennas, matching the launcher mark.
fn sputnik_icon(size: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = size / 24.;
            let point_at = |x: f32, y: f32| {
                point(
                    bounds.origin.x + px(x * scale),
                    bounds.origin.y + px(y * scale),
                )
            };
            let mut antennas = PathBuilder::stroke(px(1.5 * scale));
            for (x, y, end_x, end_y) in [
                (12.6, 11.4, 3.2, 16.4),
                (13.2, 12.2, 5.4, 20.4),
                (14.4, 12.6, 10.2, 21.2),
                (12., 10.2, 2.6, 11.6),
            ] {
                antennas.move_to(point_at(x, y));
                antennas.line_to(point_at(end_x, end_y));
            }
            if let Ok(path) = antennas.build() {
                window.paint_path(path, color);
            }
            for (radius, filled) in [(6.3, false), (4.6, true)] {
                let mut circle = if filled {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(px(1.1 * scale))
                };
                for step in 0..=48 {
                    let angle = step as f32 / 48. * std::f32::consts::TAU;
                    let p = point_at(15.2 + radius * angle.cos(), 8.8 + radius * angle.sin());
                    if step == 0 {
                        circle.move_to(p);
                    } else {
                        circle.line_to(p);
                    }
                }
                circle.close();
                if let Ok(path) = circle.build() {
                    let mut paint = color;
                    if !filled {
                        paint.a *= 0.32;
                    }
                    window.paint_path(path, paint);
                }
            }
        },
    )
    .size(px(size))
    .flex_none()
}
pub fn label(name: I, text: &'static str) -> Div {
    row().gap_2().child(icon(name)).child(text)
}

pub fn btn_plain(
    cx: &Cx,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    action: impl Fn(&mut Notebook, &mut Window, &mut Cx) + 'static,
) -> Button {
    row()
        .id(id)
        .h(px(32.))
        .flex_none()
        .justify_center()
        .gap_1()
        .rounded(px(8.))
        .px(px(9.))
        .cursor_pointer()
        .active(|b| b.opacity(0.72))
        .child(content)
        .on_click(cx.listener(move |s, _, w, cx| {
            cx.stop_propagation();
            s.last_input = Instant::now();
            if !s.input_blocked() {
                action(s, w, cx);
                cx.notify();
            }
        }))
}

pub fn btn(
    cx: &Cx,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    action: impl Fn(&mut Notebook, &mut Window, &mut Cx) + 'static,
) -> Button {
    btn_plain(cx, id, content, action).hover(|b| b.opacity(0.82))
}

pub fn tip_btn_plain(
    cx: &Cx,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    tip: &'static str,
    action: impl Fn(&mut Notebook, &mut Window, &mut Cx) + 'static,
) -> Button {
    btn_plain(cx, id, content, action)
        .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip).build(w, cx))
}

pub fn tip_btn(
    cx: &Cx,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    tip: &'static str,
    action: impl Fn(&mut Notebook, &mut Window, &mut Cx) + 'static,
) -> Button {
    btn(cx, id, content, action)
        .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip).build(w, cx))
}

#[derive(Clone, Copy, PartialEq)]
pub struct Colors {
    pub paper: Rgba,
    pub ink: Rgba,
    pub dim: Rgba,
    pub wash: Rgba,
    pub line: Rgba,
    pub red: Rgba,
    pub peach: Rgba,
}

impl Colors {
    /// Soft highlighter tint derived from the date tag color (`red`).
    pub fn time_highlight(self) -> Hsla {
        let alpha = if self.dark() { 0.24 } else { 0.17 };
        self.red.opacity(alpha).into()
    }

    /// Page is a dark paper. Channel weights are sRGB, which is enough to
    /// separate the bundled dark papers (all under 0.2) from the light ones.
    pub fn dark(self) -> bool {
        0.2126 * self.paper.r + 0.7152 * self.paper.g + 0.0722 * self.paper.b < 0.4
    }
}

pub fn book_icon(color: &str) -> Div {
    let tint = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x5b83cd);
    div()
        .relative()
        .flex_none()
        .rounded(px(3.))
        .w(px(16.))
        .h(px(20.))
        .bg(rgb(tint))
        .child(
            div()
                .absolute()
                .left(px(2.))
                .top_0()
                .w(px(1.))
                .h(px(17.))
                .bg(rgba(0xffffff66)),
        )
        .child(
            div()
                .absolute()
                .right(px(3.))
                .top_0()
                .w(px(2.))
                .h(px(18.))
                .bg(rgba(0x00000028)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(1.))
                .left(px(2.))
                .w(px(13.))
                .h(px(2.))
                .bg(rgb(0xfff7df)),
        )
}

impl Notebook {
    pub fn colors(&self) -> Colors {
        themes::selected(self.theme_id()).1.into()
    }

    pub fn caption(&self, text: impl IntoElement) -> Div {
        div()
            .text_size(px(13.))
            .text_color(self.colors().dim)
            .child(text)
    }

    pub fn strong(&self, b: Button) -> Button {
        let c = self.colors();
        b.bg(c.ink)
            .text_color(c.paper)
            .font_weight(FontWeight::SEMIBOLD)
            .px_4()
    }

    pub fn move_note(&mut self, id: &str, direction: i32, cx: &mut Cx) {
        let Some(index) = self.rows.iter().position(|&i| self.db.notes[i].id == id) else {
            return;
        };
        let Some(other) = index
            .checked_add_signed(direction as isize)
            .filter(|&i| i < self.rows.len())
        else {
            return;
        };
        self.animate_note_swap(index, other);
        self.command(
            Effect::MoveNote,
            json!({"op":"move","id":id,"direction":direction}),
            cx,
        );
        if self.busy != Some(Effect::MoveNote) {
            self.note_move = None;
        }
    }

    pub fn swap_notes(&mut self, id: &str, target: &str, cx: &mut Cx) {
        if self.busy.is_some()
            || self.panel != Panel::None
            || !self.active().is_some_and(|book| !book.read_only)
            || id == target
        {
            return;
        }
        let row_of = |id| self.rows.iter().position(|&i| self.db.notes[i].id == id);
        let (Some(source), Some(dest)) = (row_of(id), row_of(target)) else {
            return;
        };
        self.note_move = None;
        if source.abs_diff(dest) == 1 {
            self.animate_note_swap(source, dest);
        }
        self.command(
            Effect::MoveNote,
            json!({"op":"swapNotes","id":id,"targetId":target}),
            cx,
        );
        if self.busy != Some(Effect::MoveNote) {
            self.note_move = None;
        }
    }

    fn animate_note_swap(&mut self, first: usize, second: usize) {
        let (upper, lower) = (first.min(second), first.max(second));
        self.note_move = self
            .list_scroll
            .bounds_for_item(upper)
            .zip(self.list_scroll.bounds_for_item(lower))
            .map(|(upper_bounds, lower_bounds)| NoteMove {
                upper: self.db.notes[self.rows[upper]].id.clone(),
                lower: self.db.notes[self.rows[lower]].id.clone(),
                upper_height: upper_bounds.size.height,
                lower_height: lower_bounds.size.height,
                started: None,
            });
    }

    pub fn finish_note_move(&mut self) {
        let Some(mut motion) = self.note_move.take() else {
            return;
        };
        if self.rows.windows(2).any(|pair| {
            self.db.notes[pair[0]].id == motion.lower && self.db.notes[pair[1]].id == motion.upper
        }) {
            motion.started = Some(Instant::now());
            self.note_move = Some(motion);
        }
    }

    pub fn done(&self, cx: &Cx) -> Button {
        self.strong(btn(cx, "done", self.t("Gotowe", "Done"), |s, w, cx| {
            s.apply(w, cx)
        }))
    }

    pub fn chip(
        &self,
        cx: &Cx,
        text: &'static str,
        on: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Cx) + 'static,
    ) -> Button {
        let c = self.colors();
        btn(cx, text, text, action)
            .text_size(px(13.))
            .rounded(px(9.))
            .bg(c.wash)
            .when(on, |b| {
                b.bg(c.peach)
                    .text_color(c.red)
                    .font_weight(FontWeight::SEMIBOLD)
            })
    }

    fn sidebar(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let mut books = col().gap_1().child(
            btn(
                cx,
                "home-nav",
                row()
                    .gap_3()
                    .w_full()
                    .child(icon(I::House))
                    .child(div().flex_1().child(self.t("Dzisiaj", "Today"))),
                |s, _, cx| s.show_home(cx),
            )
            .h(px(38.))
            .justify_start()
            .mb_1()
            .when(self.home.active, |b| {
                b.bg(c.paper).shadow_sm().font_weight(FontWeight::SEMIBOLD)
            }),
        );
        for book in std::iter::once(None).chain(self.db.books.iter().map(Some)) {
            let selected = book.map(|b| b.id.clone());
            let current = selected == self.selected && !self.agenda && !self.home.active;
            let mut item = row().gap_3().w_full();
            if let Some(book) = book {
                item = item
                    .child(book_icon(&book.color))
                    .child(div().min_w_0().flex_1().truncate().child(book.name.clone()))
                    .when(book.connected, |r| {
                        r.child(icon(I::RefreshCw).size(px(12.)).text_color(c.dim))
                    });
            } else {
                item = item
                    .child(icon(I::Layers))
                    .child(div().flex_1().child(self.t("Wszystkie", "All notes")));
            }
            let n = selected.as_ref().map_or(self.db.notes.len(), |id| {
                self.book_counts.get(id).copied().unwrap_or(0)
            });
            item = item.child(self.caption(n.to_string()));
            books = books.child(
                btn(cx, format!("book-{:?}", selected), item, move |s, _, _| {
                    s.select(selected.clone())
                })
                .h(px(38.))
                .justify_start()
                .when(current, |b| {
                    b.bg(c.paper).shadow_sm().font_weight(FontWeight::SEMIBOLD)
                }),
            );
            if book.is_none() {
                books = books.child(
                    btn(
                        cx,
                        "calendar-nav",
                        row()
                            .gap_3()
                            .w_full()
                            .child(icon(I::Calendar))
                            .child(div().flex_1().child(self.t("Kalendarz", "Calendar"))),
                        |s, _, cx| {
                            s.select(None);
                            s.agenda = true;
                            s.calendar(cx);
                        },
                    )
                    .h(px(38.))
                    .justify_start()
                    .when(self.agenda, |b| {
                        b.bg(c.paper).shadow_sm().font_weight(FontWeight::SEMIBOLD)
                    }),
                );
                books = books.child(
                    row()
                        .justify_between()
                        .pl_2()
                        .mt_3()
                        .child(
                            self.caption(self.t("Notatniki", "Notebooks"))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(btn(cx, "add-book", icon(I::Plus), |s, w, cx| {
                            s.show(Panel::Create, w, cx)
                        })),
                );
            }
        }
        let footer = col()
            .gap_1()
            .border_t_1()
            .border_color(c.line)
            .pt_2()
            .text_color(c.dim)
            .child(
                btn(
                    cx,
                    "join",
                    label(
                        I::ScanQrCode,
                        self.t("Dołącz do notatnika", "Join notebook"),
                    ),
                    |s, w, cx| s.show(Panel::Join, w, cx),
                )
                .justify_start(),
            )
            .child(
                btn(
                    cx,
                    "settings",
                    label(I::Settings, self.t("Ustawienia", "Settings")),
                    |s, w, cx| s.show(Panel::Settings, w, cx),
                )
                .justify_start(),
            );
        col()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .bg(c.wash)
            .px_3()
            .py_3()
            .gap_2()
            .child(
                row()
                    .px_2()
                    .h(px(40.))
                    .gap_2()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child(sputnik_icon(28., c.red))
                    .child("Sputnik"),
            )
            .child(
                div()
                    .id("books")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(books.p_1()),
            )
            .child(footer)
    }

    fn header(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let book = self.active();
        let name = if self.agenda {
            self.t("Kalendarz", "Calendar")
        } else {
            book.map_or(self.t("Wszystkie", "All notes"), |b| b.name.as_str())
        };
        let title = div()
            .truncate()
            .text_size(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name.to_owned());
        let mut head = topbar().gap_1().child(
            btn(cx, "collapse", icon(I::PanelLeft), |s, _, _| {
                s.collapsed = !s.collapsed
            })
            .text_color(c.dim),
        );
        if let Some(book) = book.filter(|_| !self.agenda) {
            head = head.child(
                btn(cx, "rename", title, |s, w, cx| {
                    if s.active().is_some_and(|b| !b.read_only) {
                        s.show(Panel::Rename, w, cx);
                    }
                })
                .max_w(relative(0.31))
                .overflow_hidden()
                .when(!book.read_only, |b| {
                    b.child(icon(I::ChevronDown).size(px(14.)))
                }),
            );
        } else {
            head = head.child(title);
        }
        head = head
            .child(space())
            .children(self.image_search_header_status(cx))
            .when(self.returning_draft.is_some(), |head| {
                head.child(self.caption(self.t("Zapisywanie…", "Saving…")))
            })
            .child(
                btn(
                    cx,
                    "search",
                    row()
                        .w_full()
                        .gap_2()
                        .child(icon(I::Search))
                        .child(self.t("Szukaj", "Search"))
                        .child(space())
                        .child(self.caption("Ctrl K").text_size(px(11.))),
                    |s, w, cx| s.show(Panel::Search, w, cx),
                )
                .bg(c.wash)
                .text_color(c.dim)
                .w(relative(0.26))
                .min_w(px(129.)),
            );
        if self.agenda {
            return head.child(
                btn_plain(cx, "agenda-today", self.t("Dziś", "Today"), |s, _, cx| {
                    s.date = Local::now().date_naive();
                    s.calendar(cx);
                })
                .text_color(c.red)
                .font_weight(FontWeight::MEDIUM)
                .hover(|b| b.opacity(0.75)),
            );
        }
        if let Some(book) = book {
            let count = self
                .db
                .inbox
                .iter()
                .filter(|n| n.book_id == book.id)
                .count();
            let id = book.id.clone();
            head = head.child(
                btn(
                    cx,
                    "notebook-inbox",
                    row()
                        .gap_1()
                        .child(icon(I::Inbox).size(px(16.)))
                        .child(if self.home.inbox {
                            self.t("Notatki", "Notes")
                        } else {
                            self.t("Skrzynka", "Inbox")
                        })
                        .when(!self.home.inbox && count > 0, |r| {
                            r.child(self.caption(count.to_string()))
                        }),
                    move |s, _, _| {
                        if s.home.inbox {
                            s.select(Some(id.clone()));
                        } else {
                            s.show_inbox(id.clone());
                        }
                    },
                )
                .text_color(c.dim),
            );
            let privacy = vault::colors(c);
            head = head
                .child(
                    tip_btn(
                        cx,
                        "vault",
                        vault::lock_mark(
                            21.,
                            if book.unlocked { privacy.ink } else { c.ink },
                            self.vault_motion.progress(),
                        ),
                        if book.unlocked {
                            self.t("Zablokuj prywatne", "Lock private notes")
                        } else {
                            self.t("Odblokuj prywatne", "Unlock private notes")
                        },
                        |s, w, cx| {
                            if s.active().is_some_and(|b| b.unlocked) {
                                s.lock(w, cx);
                            } else {
                                s.show(Panel::Unlock, w, cx);
                            }
                        },
                    )
                    .rounded_full()
                    .when(book.unlocked, |b| b.bg(privacy.badge)),
                )
                .child(
                    tip_btn_plain(
                        cx,
                        "share",
                        icon(I::Users),
                        self.t("Synchronizacja", "Sync"),
                        |s, w, cx| s.show(Panel::Share, w, cx),
                    )
                    .when(book.connected, |b| b.text_color(c.red)),
                );
            if book.read_only {
                return head.child(self.caption(self.t("Tylko odczyt", "Read only")));
            }
        }
        head.child(
            self.strong(btn(
                cx,
                "new",
                icon(I::SquarePen).size(px(18.)),
                |s, w, cx| s.new_note(w, cx),
            ))
            .when(!matches!(self.theme_id(), "light" | "dark"), |button| {
                button.bg(c.red)
            })
            .rounded_full()
            .ml_1()
            .size(px(36.))
            .px_0(),
        )
    }

    fn list(&self, cx: &Cx) -> Div {
        if self.db.books.is_empty() && self.busy.is_some() {
            let mut loading = col().flex_1().px_8().py_5().gap_4();
            for w in [0.42, 0.78, 0.62] {
                loading = loading.child(
                    gpui_component::skeleton::Skeleton::new()
                        .w(relative(w))
                        .h(px(18.)),
                );
            }
            return loading;
        }
        if self.rows.is_empty() {
            let mut blank = col()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .pb_16()
                .child(
                    icon(I::NotebookPen)
                        .size(px(42.))
                        .text_color(self.colors().red),
                )
                .child(
                    div()
                        .text_size(px(23.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("Tu zaczynają się notatki", "Your notes start here")),
                );
            if self.db.books.is_empty() {
                if self.busy.is_none() {
                    blank = blank.child(btn(
                        cx,
                        "retry",
                        self.t("Spróbuj ponownie", "Retry"),
                        |s, _, cx| s.command(Effect::Refresh, json!({"op":"snapshot"}), cx),
                    ));
                }
            } else if !self.active().is_some_and(|b| b.read_only) {
                blank = blank
                    .child(
                        self.strong(btn(
                            cx,
                            "first",
                            label(I::Plus, self.t("Nowa notatka", "New note")),
                            |s, w, cx| s.new_note(w, cx),
                        ))
                        .mt_2(),
                    )
                    .child(self.caption("Ctrl N"));
            }
            return col().flex_1().min_h_0().child(blank);
        }
        let pages = gpui::list(
            self.list_scroll.clone(),
            cx.processor(|s, i: usize, _, cx| {
                let note = &s.db.notes[s.rows[i]];
                col()
                    .w_full()
                    .px_8()
                    .items_center()
                    .child(
                        s.card(note, i, cx).when_some(
                            s.note_move
                                .as_ref()
                                .and_then(|motion| motion.offset(&note.id)),
                            |card, offset| card.relative().top(offset),
                        ),
                    )
                    .into_any_element()
            }),
        )
        .size_full();
        col().flex_1().min_h_0().child(pages)
    }
}

impl Render for Notebook {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let c = self.colors();
        if self.presentation.is_some() {
            if self.presentation_matches_draft() {
                return self.presentation_view(w, cx);
            }
            self.close_presentation(w, cx);
        }
        if self.feed.reader.is_some() {
            return div()
                .relative()
                .size_full()
                .child(scroll::capture())
                .child(self.feed_reader_view(w, cx));
        }
        let reduce_motion = cx.reduce_motion();
        let book = self
            .selected
            .as_deref()
            .and_then(|id| self.db.books.iter().find(|book| book.id == id));
        self.vault_motion.update(book, reduce_motion, w);
        if reduce_motion
            || self
                .note_move
                .as_ref()
                .is_some_and(|motion| motion.started.is_some() && motion.progress().is_none())
        {
            self.note_move = None;
        }
        if reduce_motion
            || self
                .voice_wake
                .as_ref()
                .is_some_and(|(_, start)| start.elapsed() >= Duration::from_millis(1200))
        {
            self.voice_wake = None;
        }
        if reduce_motion
            || self
                .task_pulse
                .as_ref()
                .is_some_and(|(_, _, start)| start.elapsed() >= Duration::from_millis(230))
        {
            self.task_pulse = None;
        }
        if self
            .note_move
            .as_ref()
            .is_some_and(|motion| motion.started.is_some())
            || self.voice_wake.is_some()
            || self.task_pulse.is_some()
        {
            w.request_animation_frame();
        }
        let mut root = row()
            .track_focus(&self.focus)
            .items_stretch()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(c.paper)
            .text_color(c.ink)
            .text_size(px(14.))
            .line_height(px(21.))
            .on_mouse_move(cx.listener(|s, _, _, _| s.last_input = Instant::now()))
            .on_scroll(cx.listener(|s, _, _, _| s.last_input = Instant::now()))
            .child(scroll::capture());
        if reduce_motion || self.sheet_morph.as_ref().is_some_and(sheet::Morph::is_done) {
            self.sheet_morph = None;
        }
        if self.sheet_morph.is_some() {
            w.request_animation_frame();
        }
        if let Some(session) = &self.sheet {
            if let Some(morph) = &self.sheet_morph
                && morph.opening
            {
                if let Some(d) = &self.draft {
                    root = root.child(self.editor(d, w, cx));
                }
                return root.child(self.sheet_morph_overlay(morph, w, cx));
            }
            return root
                .bg(rgb(0xeeece9))
                .child(self.sheet_page(session, w, cx));
        }
        if self.panel == Panel::None
            && let Some(form) = self.form_settings_page(w, cx)
        {
            return root.child(form);
        }
        if self.panel == Panel::None
            && let Some(table) = self.full_table_page(w, cx)
        {
            return root.child(table);
        }
        let page = if self.panel == Panel::PdfViewer {
            motion::Page::Pdf(self.pdf_seq)
        } else if let Some(d) = &self.draft {
            motion::Page::Note(d.body.entity_id())
        } else if self.home.active {
            motion::Page::Home
        } else if self.home.inbox {
            motion::Page::Inbox(self.library_revision)
        } else if self.agenda {
            motion::Page::Calendar
        } else {
            motion::Page::Library(self.library_revision)
        };
        let show_sidebar = page.is_library() && !self.collapsed;
        let dialog = match self.panel {
            Panel::PdfViewer => Panel::None,
            Panel::Date if self.card_date_target().is_some() => Panel::None,
            panel => panel,
        };
        let frame = self.motion.frame(
            page,
            dialog,
            show_sidebar,
            reduce_motion || self.sheet_morph.is_some(),
            Instant::now(),
        );
        if frame.animating {
            w.request_animation_frame();
        }
        if frame.scrim == 0. || page != motion::Page::Home {
            self.home.search_return = None;
        }
        let content = match page {
            motion::Page::Home => self.home_view(
                w.viewport_size().width - px(if show_sidebar { SIDEBAR_WIDTH } else { 0. }),
                cx,
            ),
            motion::Page::Inbox(_) => col()
                .size_full()
                .child(self.header(cx))
                .child(self.inbox_view(cx)),
            motion::Page::Pdf(_) => self.pdf_viewer_view(w, cx),
            motion::Page::Note(_) => self.editor(self.draft.as_ref().unwrap(), w, cx),
            motion::Page::Library(_) | motion::Page::Calendar => {
                let body = if self.agenda {
                    self.agenda_view(cx)
                } else {
                    self.list(cx)
                };
                col().size_full().child(self.header(cx)).child(body)
            }
        };
        // Lay out the page at its final width so text, PDF tiles and the virtual list
        // do not have to reflow each time the sidebar moves.
        let resting_rail = if show_sidebar { SIDEBAR_WIDTH } else { 0. };
        let painted_rail = SIDEBAR_WIDTH * frame.sidebar;
        root = root.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .left(px(resting_rail))
                .child(frame.page(content, (painted_rail - resting_rail) * 0.5)),
        );
        if frame.sidebar > 0. {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(painted_rail - SIDEBAR_WIDTH))
                    .occlude()
                    .child(self.sidebar(cx))
                    .when(!show_sidebar, |rail| {
                        rail.child(div().absolute().inset_0().occlude())
                    }),
            );
        }
        if self.panel == Panel::None && self.draft.is_some() && self.emoji_picker.open {
            root = root.child(self.emoji_popover(cx));
        }
        if dialog != Panel::None {
            root = root.child(self.dialog(w, cx, &frame));
        } else if frame.scrim > 0. {
            root = root.child(crate::panels::dialog_scrim(frame.scrim));
            if let Some(origin) = self.home.search_return {
                root = root.child(self.home_search_morph(origin, frame.scrim, w, cx));
            }
        }
        if let Some(message) = self.message.as_ref() {
            root = root.child(
                row()
                    .absolute()
                    .bottom_4()
                    .left_4()
                    .right_4()
                    .justify_center()
                    .child(motion::appear(
                        btn(cx, "notice", message.clone(), |s, _, _| s.message = None)
                            .bg(c.ink)
                            .text_color(c.paper)
                            .max_w_full()
                            .shadow_lg()
                            .h_auto()
                            .py_2()
                            .px_4()
                            .child(icon(I::X)),
                        "notice-entrance",
                        6.,
                    )),
            );
        }
        if let Some(morph) = &self.sheet_morph
            && !morph.opening
        {
            root = root.child(self.sheet_morph_overlay(morph, w, cx));
        }
        if self.input_blocked() && self.preview_theme.is_none() {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .child(div().w_full().h(px(2.)).bg(c.red)),
            );
        }
        root
    }
}
