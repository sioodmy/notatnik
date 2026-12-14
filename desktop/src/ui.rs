use super::*;
pub use gpui_kit_assets::IconName as I;

pub type Button = Stateful<Div>;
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
pub fn label(name: I, text: &'static str) -> Div {
    row().gap_2().child(icon(name)).child(text)
}

pub fn btn(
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
        .hover(|b| b.opacity(0.82))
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
                0xfffbfb, 0x3d2631, 0x895e70, 0xf9eef1, 0xefdee4, 0xbb3e63, 0xffe3ea,
            ],
            _ => [
                0xffffff, 0x202022, 0x74747b, 0xf6f6f7, 0xe9e9eb, 0xd94b38, 0xfff0eb,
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
                    .child(icon(I::NotebookPen).size(px(22.)).text_color(c.red))
                    .child("Notatnik"),
            )
            .child(
                div()
                    .id("books")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(books.p_1()),
            )
            .child(div().px_2().child(self.month_grid(false, cx)))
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
                .child(btn(cx, "share", icon(I::Share2), |s, w, cx| {
                    s.show(Panel::Share, w, cx)
                }));
            if book.read_only {
                return head.child(self.caption(self.t("Tylko odczyt", "Read only")));
            }
        }
        head.child(
            self.strong(btn(cx, "new", icon(I::Plus).size(px(20.)), |s, w, cx| {
                s.new_note(w, cx)
            }))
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
                col()
                    .px_8()
                    .items_center()
                    .child(s.card(&s.db.notes[s.rows[i]], cx))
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
        if self.sheet.is_some() {
            self.sync_sheet_viewport(w);
        }
        let morph_active = self.sheet_morph.as_ref().is_some_and(|m| !m.is_done());
        if morph_active {
            w.request_animation_frame();
        } else if self.sheet_morph.as_ref().is_some_and(|m| !m.opening) {
            self.sheet_morph = None;
        }
        if let Some(session) = &self.sheet {
            if let Some(morph) = &self.sheet_morph
                && morph.opening
                && (!morph.is_done() || !session.ready)
            {
                if let Some(d) = &self.draft {
                    root = root.child(self.editor(d, w, cx));
                }
                return root.child(self.sheet_morph_overlay(morph, w, cx));
            }
            if session.embedded {
                return root.bg(rgb(0xeeece9));
            }
            return root
                .bg(rgb(0xeeece9))
                .justify_center()
                .items_center()
                .child(
                col()
                    .items_center()
                    .gap_3()
                    .p_6()
                    .rounded(px(14.))
                    .bg(rgb(0xfffefa))
                    .border_1()
                    .border_color(rgb(0xe5dfd8))
                    .shadow_md()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0x242120))
                            .child(session.title.clone()),
                    )
                    .child(self.caption(self.t(
                        "Kartka jest aktywna (na Wayland system wyświetla ją w dopasowanym oknie).",
                        "Sheet is active (Wayland presents it in a matched window).",
                    )))
                    .child(
                        btn(
                            cx,
                            "sheet-close-req",
                            self.t("Zapisz i wróć", "Save and return"),
                            |s, _, _| {
                                if let Some(sess) = &s.sheet {
                                    sess.send_command(json!({"type": "close"}));
                                }
                            },
                        )
                        .bg(rgb(0xf9eae5))
                        .text_color(rgb(0xb44635))
                        .font_weight(FontWeight::SEMIBOLD),
                    ),
            );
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
