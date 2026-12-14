use super::*;
pub use gpui_kit_assets::IconName as I;

pub type Button = Stateful<Div>;

pub struct ViewMotion {
    started: Instant,
    distance: f32,
}

impl ViewMotion {
    pub fn new(distance: f32) -> Self {
        Self {
            started: Instant::now(),
            distance,
        }
    }

    fn progress(&self) -> Option<f32> {
        motion_progress(self.started, 230.)
    }

    pub fn apply(&self, view: Div) -> Div {
        view.when_some(self.progress(), |view, progress| {
            view.relative()
                .top(px(self.distance * (1. - progress)))
                .opacity(0.25 + 0.75 * progress)
        })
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
            if s.busy.is_none() {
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

#[derive(Clone, Copy)]
pub struct Colors {
    pub paper: Rgba,
    pub ink: Rgba,
    pub dim: Rgba,
    pub wash: Rgba,
    pub line: Rgba,
    pub red: Rgba,
    pub peach: Rgba,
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
        let [paper, ink, dim, wash, line, red, peach] = match self.db.settings.theme.as_str() {
            "dark" => [
                0x19191b, 0xfaf9fa, 0xadadb2, 0x252527, 0x38383c, 0xff8b76, 0x482f2b,
            ],
            "rose" => [
                0xfff9fc, 0x543144, 0x98697f, 0xf6e8f0, 0xeed6e0, 0xa84c76, 0xf8e4ef,
            ],
            _ => [
                0xffffff, 0x202022, 0x74747b, 0xf6f6f7, 0xe9e9eb, 0x4263a6, 0xedf2fb,
            ],
        }
        .map(rgb);
        Colors {
            paper,
            ink,
            dim,
            wash,
            line,
            red,
            peach,
        }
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
        let (upper, lower) = (index.min(other), index.max(other));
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
        self.command(
            Effect::MoveNote,
            json!({"op":"move","id":id,"direction":direction}),
            cx,
        );
        if self.busy != Some(Effect::MoveNote) {
            self.note_move = None;
        }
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
        let mut books = col().gap_1();
        for book in std::iter::once(None).chain(self.db.books.iter().map(Some)) {
            let selected = book.map(|b| b.id.clone());
            let current = selected == self.selected && !self.agenda;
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
                    label(I::Link, self.t("Dołącz z kodem", "Join with code")),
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
            .w(px(236.))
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
        let mut head = row().gap_1().h(px(68.)).flex_none().px_5().child(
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
        head = head.child(space()).child(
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
            head = head
                .child(
                    btn(
                        cx,
                        "vault",
                        icon(if book.unlocked { I::LockOpen } else { I::Lock }),
                        |s, w, cx| {
                            if s.active().is_some_and(|b| b.unlocked) {
                                s.lock(w, cx);
                            } else {
                                s.show(Panel::Unlock, w, cx);
                            }
                        },
                    )
                    .when(book.unlocked, |b| b.text_color(c.red)),
                )
                .child(btn(cx, "share", icon(I::Share), |s, w, cx| {
                    s.show(Panel::Share, w, cx)
                }));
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
            .when(self.db.settings.theme == "rose", |button| button.bg(c.red))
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
        col().flex_1().min_h_0().child(
            col()
                .size_full()
                .child(pages)
                .when_some(self.view_motion.as_ref(), |view, motion| motion.apply(view)),
        )
    }
}

impl Render for Notebook {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let c = self.colors();
        let reading = self.draft.is_some();
        if reading != self.was_reading {
            self.was_reading = reading;
            self.view_motion = Some(ViewMotion::new(if reading { 16. } else { -6. }));
        }
        let reduce_motion = cx.reduce_motion();
        if reduce_motion
            || self
                .view_motion
                .as_ref()
                .is_some_and(|motion| motion.progress().is_none())
        {
            self.view_motion = None;
        }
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
        if self.view_motion.is_some()
            || self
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
            .on_scroll(cx.listener(|s, _, _, _| s.last_input = Instant::now()));
        let morph_active = self.sheet_morph.as_ref().is_some_and(|m| !m.is_done());
        if morph_active {
            w.request_animation_frame();
        } else if self.sheet_morph.as_ref().is_some_and(|m| !m.opening) {
            self.sheet_morph = None;
        }
        if let Some(session) = &self.sheet {
            if let Some(morph) = &self.sheet_morph
                && morph.opening
                && !morph.is_done()
            {
                if let Some(d) = &self.draft {
                    root = root.child(self.editor(d, w, cx));
                }
                return root.child(self.sheet_morph_overlay(morph, w, cx));
            }
            return root
                .bg(rgb(0xeeece9))
                .child(div().relative().size_full().child(session.view.clone()));
        }
        if let Some(d) = &self.draft {
            root = root.child(self.editor(d, w, cx));
        } else {
            if !self.collapsed {
                root = root.child(self.sidebar(cx));
            }
            let main_body = if self.agenda {
                self.agenda_view(cx)
            } else {
                self.list(cx)
            };
            root = root.child(col().flex_1().child(self.header(cx)).child(main_body));
        }
        if self.panel == Panel::None && self.draft.is_some() && self.emoji_picker.open {
            root = root.child(self.emoji_popover(cx));
        }
        if self.panel == Panel::None
            && let Some(progress) = self.proofreading.download_progress()
        {
            let caption = self.t("Wstrzymaj pobieranie Bielika", "Pause Bielik download");
            root = root.child(
                row()
                    .absolute()
                    .bottom(px(13.))
                    .right(px(14.))
                    .gap(px(6.))
                    .h(px(25.))
                    .pl(px(8.))
                    .pr(px(3.))
                    .rounded_full()
                    .bg(c.paper)
                    .border_1()
                    .border_color(c.line)
                    .text_size(px(10.))
                    .text_color(c.dim)
                    .child(
                        div().w(px(23.)).h(px(2.)).rounded_full().bg(c.wash).child(
                            div()
                                .h_full()
                                .w(px(0.23 * progress as f32))
                                .rounded_full()
                                .bg(c.red.opacity(0.6)),
                        ),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(format!("Bielik {progress}%"))
                    .child(
                        tip_btn_plain(
                            cx,
                            "pause-bielik",
                            icon(I::X).size(px(10.)),
                            caption,
                            |s, _, cx| {
                                s.proofreading.pause_download();
                                cx.notify();
                            },
                        )
                        .size(px(18.))
                        .px_0()
                        .rounded_full()
                        .text_color(c.dim)
                        .hover(|b| b.bg(c.wash)),
                    ),
            );
        }
        if self.panel != Panel::None {
            root = root.child(self.dialog(w, cx));
        }
        if let Some(message) = self.message.as_ref() {
            root = root.child(
                row()
                    .absolute()
                    .bottom_4()
                    .left_4()
                    .right_4()
                    .justify_center()
                    .child(
                        btn(cx, "notice", message.clone(), |s, _, _| s.message = None)
                            .bg(c.ink)
                            .text_color(c.paper)
                            .max_w_full()
                            .shadow_lg()
                            .h_auto()
                            .py_2()
                            .px_4()
                            .child(icon(I::X)),
                    ),
            );
        }
        if let Some(morph) = &self.sheet_morph
            && !morph.opening
            && !morph.is_done()
        {
            root = root.child(self.sheet_morph_overlay(morph, w, cx));
        }
        if self.busy.is_some() {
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
