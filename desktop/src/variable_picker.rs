use super::*;
use notatnik_core::variables::{self, NotebookVariables, Value as VariableValue};

#[derive(PartialEq)]
enum Mode {
    Browse,
    Create,
    Update(String),
}

pub struct Picker {
    mode: Mode,
    search: Field,
    name: Field,
    value: Field,
    numeric: bool,
}

impl Picker {
    fn declaration(&self, name: &str, value: &str) -> Option<String> {
        if self.mode == Mode::Create {
            variables::initializer(name, value, self.numeric)
        } else {
            variables::declaration(name, value, self.numeric)
        }
    }

    fn focus(&self, w: &mut Window, cx: &mut Cx) {
        let field = match self.mode {
            Mode::Browse => &self.search,
            Mode::Create => &self.name,
            Mode::Update(_) => &self.value,
        };
        field.update(cx, |field, cx| field.focus(w, cx));
    }

    fn results<'a>(
        &self,
        variables: &'a NotebookVariables,
        cx: &Cx,
    ) -> Vec<(&'a String, &'a VariableValue)> {
        let query = self
            .search
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('$')
            .to_lowercase();
        variables
            .values
            .iter()
            .filter(|(name, value)| {
                name.to_lowercase().contains(&query)
                    || value.label().to_lowercase().contains(&query)
            })
            .collect()
    }
}

impl Notebook {
    pub fn open_variable_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return;
        };
        let empty = draft.body.read(cx).variables().values.is_empty();
        let fields = [
            self.t("Szukaj po nazwie lub wartości…", "Search by name or value…"),
            self.t("np. budżet", "e.g. budget"),
            "",
        ]
        .map(|placeholder| {
            let field = input("", placeholder, false, w, cx);
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            field
        });
        let [search, name, value] = fields;
        let picker = Picker {
            mode: if empty { Mode::Create } else { Mode::Browse },
            search,
            name,
            value,
            numeric: true,
        };
        self.show(Panel::VariablePicker, w, cx);
        picker.focus(w, cx);
        self.variable_picker = Some(picker);
    }

    fn variable_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Cx) {
        let Some(picker) = &mut self.variable_picker else {
            return;
        };
        if matches!(mode, Mode::Update(_)) || matches!(picker.mode, Mode::Update(_)) {
            picker.numeric = match (&mode, &self.draft) {
                (Mode::Update(name), Some(draft)) => {
                    matches!(
                        draft.body.read(cx).variables().values.get(name),
                        Some(VariableValue::Number(_))
                    )
                }
                _ => true,
            };
            picker
                .name
                .update(cx, |field, cx| field.set_value("", w, cx));
            picker
                .value
                .update(cx, |field, cx| field.set_value("", w, cx));
        }
        picker.mode = mode;
        picker.focus(w, cx);
    }

    pub fn tab_variable_picker(&self, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(picker) = &self.variable_picker else {
            return false;
        };
        if picker.mode != Mode::Create {
            return false;
        }
        let field = if picker.name.read(cx).focus_handle(cx).is_focused(w) {
            &picker.value
        } else {
            &picker.name
        };
        field.update(cx, |field, cx| field.focus(w, cx));
        true
    }

    fn insert_picked_variable(&mut self, source: &str, w: &mut Window, cx: &mut Cx) {
        self.dismiss(w, cx);
        if let Some(draft) = &self.draft {
            draft
                .body
                .update(cx, |ed, cx| ed.insert_variable(source, w, cx));
        }
    }

    pub fn confirm_variable_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        let (Some(picker), Some(draft)) = (&self.variable_picker, &self.draft) else {
            return;
        };
        let variables = draft.body.read(cx).variables();
        let name_text = picker.name.read(cx).value();
        let value_text = picker.value.read(cx).value();
        let name = match &picker.mode {
            Mode::Browse => {
                if let [(name, _)] = picker.results(variables, cx).as_slice() {
                    let source = format!("${name}");
                    self.insert_picked_variable(&source, w, cx);
                }
                return;
            }
            Mode::Create => {
                let name = name_text.trim();
                if variables.values.contains_key(name) || !variables::valid_name(name) {
                    return;
                }
                name
            }
            Mode::Update(name) => name,
        };
        if let Some(source) = picker.declaration(name, &value_text) {
            self.insert_picked_variable(&source, w, cx);
        } else if picker.mode == Mode::Create {
            picker.value.update(cx, |field, cx| field.focus(w, cx));
        }
    }

    pub fn variable_picker_dialog(&self, w: &Window, cx: &Cx) -> AnyElement {
        let (Some(picker), Some(draft)) = (&self.variable_picker, &self.draft) else {
            return col().into_any_element();
        };
        let c = self.colors();
        let variables = draft.body.read(cx).variables();
        let updating = matches!(picker.mode, Mode::Update(_));
        let title = if updating {
            self.t("Zmień wartość", "Change value")
        } else {
            self.t("Wstaw zmienną", "Insert a variable")
        };
        let mut header = row().gap_3();
        if updating {
            header = header.child(
                tip_btn_plain(
                    cx,
                    "variable-picker-back",
                    icon(I::ChevronLeft),
                    self.t("Wróć do zmiennych", "Back to variables"),
                    |s, w, cx| s.variable_mode(Mode::Browse, w, cx),
                )
                .size(px(38.))
                .px_0()
                .bg(c.wash),
            );
        } else {
            header = header.child(
                row()
                    .size(px(42.))
                    .justify_center()
                    .rounded(px(13.))
                    .bg(c.peach)
                    .text_color(c.red)
                    .child(icon(I::Brain).size(px(22.))),
            );
        }
        let book_name = self
            .book(&draft.original.book_id)
            .map_or("", |book| book.name.as_str());
        header = header
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(self.caption(div().truncate().child(book_name.to_owned()))),
            )
            .child(
                tip_btn_plain(
                    cx,
                    "variable-picker-close",
                    icon(I::X),
                    self.t("Zamknij", "Close"),
                    |s, w, cx| s.dismiss(w, cx),
                )
                .size(px(36.))
                .px_0()
                .text_color(c.dim)
                .hover(|b| b.bg(c.wash)),
            );

        let mut content = col().gap_4().child(header);
        if !updating {
            let tab = |id, label, active, create| {
                btn_plain(cx, id, label, move |s, w, cx| {
                    let mode = if create { Mode::Create } else { Mode::Browse };
                    if s.variable_picker
                        .as_ref()
                        .is_some_and(|picker| picker.mode != mode)
                    {
                        s.variable_mode(mode, w, cx);
                    }
                })
                .flex_1()
                .h(px(36.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(active, |b| b.bg(c.paper).text_color(c.red).shadow_sm())
                .when(!active, |b| {
                    b.text_color(c.dim).hover(|b| b.text_color(c.ink))
                })
            };
            content = content.child(
                row()
                    .gap_1()
                    .p_1()
                    .rounded(px(12.))
                    .bg(c.wash)
                    .child(tab(
                        "variable-browse",
                        self.t("Z notatnika", "From notebook"),
                        picker.mode == Mode::Browse,
                        false,
                    ))
                    .child(tab(
                        "variable-create",
                        self.t("Nowa zmienna", "New variable"),
                        picker.mode == Mode::Create,
                        true,
                    )),
            );
        }
        content = content.child(if picker.mode == Mode::Browse {
            self.variable_browse(picker, variables, cx)
        } else {
            self.variable_form(picker, variables, cx)
        });
        col()
            .id("variable-picker")
            .my_auto()
            .w(px(512.))
            .max_w(w.viewport_size().width - px(36.))
            .max_h(w.viewport_size().height - px(36.))
            .overflow_y_scroll()
            .rounded(px(22.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .shadow_xl()
            .p_5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(content)
            .into_any_element()
    }

    fn variable_browse(&self, picker: &Picker, variables: &NotebookVariables, cx: &Cx) -> Div {
        let c = self.colors();
        let mut content = col().gap_4();
        let results = picker.results(variables, cx);
        if variables.values.is_empty() {
            content = content.child(
                col()
                    .gap_3()
                    .items_center()
                    .text_center()
                    .py_5()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(self.t(
                        "Tu pojawią się Twoje zmienne",
                        "Your variables will appear here",
                    )))
                    .child(self.caption(self.t(
                        "Utwórz zmienną, by użyć jej w innych notatkach.",
                        "Create a variable to reuse it in other notes.",
                    )))
                    .child(
                        btn(
                            cx,
                            "variable-empty-create",
                            self.t("Utwórz zmienną", "Create a variable"),
                            |s, w, cx| s.variable_mode(Mode::Create, w, cx),
                        )
                        .bg(c.peach)
                        .text_color(c.red),
                    ),
            );
        } else {
            content = content.child(Input::new(&picker.search).w_full());
            let mut list = col()
                .id("variable-picker-values")
                .gap_2()
                .max_h(px(280.))
                .overflow_y_scroll();
            if results.is_empty() {
                list = list.child(
                    self.caption(self.t("Brak pasujących zmiennych.", "No matching variables."))
                        .py_4(),
                );
            }
            for (index, (name, value)) in results.into_iter().enumerate() {
                let source = format!("${name}");
                let name = name.clone();
                list = list.child(
                    row()
                        .gap_1()
                        .p_1()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(c.line)
                        .child(
                            btn_plain(
                                cx,
                                ("pick-variable", index),
                                row()
                                    .gap_3()
                                    .w_full()
                                    .child(variable_preview(c, name.clone(), value.label()))
                                    .child(div().flex_1())
                                    .child(
                                        row()
                                            .gap_1()
                                            .flex_none()
                                            .text_color(c.red)
                                            .child(icon(I::Plus).size(px(15.)))
                                            .child(self.t("Wstaw", "Insert")),
                                    ),
                                move |s, w, cx| s.insert_picked_variable(&source, w, cx),
                            )
                            .flex_1()
                            .min_w_0()
                            .h(px(41.))
                            .hover(|b| b.bg(c.wash)),
                        )
                        .child(
                            tip_btn_plain(
                                cx,
                                ("edit-variable", index),
                                icon(I::Pencil).size(px(16.)),
                                self.t("Zmień wartość", "Change value"),
                                move |s, w, cx| s.variable_mode(Mode::Update(name.clone()), w, cx),
                            )
                            .size(px(38.))
                            .px_0()
                            .text_color(c.dim)
                            .hover(|b| b.bg(c.wash).text_color(c.ink)),
                        ),
                );
            }
            content = content.child(list).child(self.caption(self.t(
                "Wstawiona zmienna pokazuje aktualną wartość z notatnika.",
                "Inserted variables show the current value from this notebook.",
            )));
        }
        content
    }

    fn variable_form(&self, picker: &Picker, variables: &NotebookVariables, cx: &Cx) -> Div {
        let c = self.colors();
        let updating = matches!(picker.mode, Mode::Update(_));
        let mut content = col().gap_4();
        let name_text = picker.name.read(cx).value();
        let value_text = picker.value.read(cx).value();
        let name = match &picker.mode {
            Mode::Update(name) => name,
            _ => name_text.trim(),
        };
        let valid_name = variables::valid_name(name);
        let duplicate = !updating && variables.values.contains_key(name);
        let source = picker.declaration(name, &value_text);
        let can_insert = !duplicate && source.is_some();
        if let Some(current) = variables.values.get(name).filter(|_| updating) {
            content = content.child(
                row()
                    .justify_between()
                    .gap_2()
                    .p_3()
                    .bg(c.wash)
                    .rounded(px(12.))
                    .child(self.caption(self.t("Obecna wartość", "Current value")))
                    .child(variable_preview(c, name.to_owned(), current.label())),
            );
        }
        if !updating {
            let label = if duplicate {
                self.t(
                    "Ta nazwa już istnieje. Zmień jej wartość w zakładce „Z notatnika”.",
                    "That name already exists. Change its value under “From notebook”.",
                )
            } else {
                self.t(
                    "Zacznij od litery lub _. Użyj _ zamiast spacji.",
                    "Start with a letter or _. Use _ in place of spaces.",
                )
            };
            content = content.child(
                col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t("Nazwa", "Name")),
                    )
                    .child(Input::new(&picker.name).w_full())
                    .child(
                        self.caption(label)
                            .when(duplicate || (!name.is_empty() && !valid_name), |hint| {
                                hint.text_color(c.red)
                            }),
                    ),
            );
        }
        let mut types = row().gap_1().p_1().rounded(px(10.)).bg(c.wash);
        for (numeric, label) in [
            (true, self.t("Liczba", "Number")),
            (false, self.t("Tekst", "Text")),
        ] {
            types = types.child(
                btn_plain(
                    cx,
                    if numeric {
                        "variable-number"
                    } else {
                        "variable-text"
                    },
                    label,
                    move |s, w, cx| {
                        if let Some(picker) = &mut s.variable_picker {
                            picker.numeric = numeric;
                            picker.value.update(cx, |field, cx| field.focus(w, cx));
                        }
                    },
                )
                .h(px(27.))
                .text_sm()
                .when(picker.numeric == numeric, |b| {
                    b.bg(c.paper).text_color(c.red)
                }),
            );
        }
        let value_invalid = picker.numeric
            && !value_text.trim().is_empty()
            && variables::declaration("test", &value_text, true).is_none();
        content = content.child(
            col()
                .gap_2()
                .child(
                    row()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(if updating {
                            self.t("Nowa wartość", "New value")
                        } else {
                            self.t("Wartość", "Value")
                        }))
                        .child(types),
                )
                .child(Input::new(&picker.value).w_full())
                .when(value_invalid, |pane| {
                    pane.child(
                        self.caption(
                            self.t("Wpisz liczbę, np. 120,50.", "Enter a number, e.g. 120.50."),
                        )
                        .text_color(c.red),
                    )
                }),
        );
        let mut preview = row()
            .justify_between()
            .gap_2()
            .min_h(px(55.))
            .border_1()
            .border_color(c.line)
            .rounded(px(12.))
            .p_3()
            .child(self.caption(self.t("W notatce", "In the note")));
        if can_insert {
            let shown_value = if picker.numeric {
                value_text
                    .trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .map(VariableValue::Number)
                    .map_or_else(|| value_text.trim().to_owned(), |value| value.label())
            } else {
                value_text.trim().to_owned()
            };
            preview = preview.child(variable_preview(c, name.to_owned(), shown_value));
        } else {
            preview = preview.child(self.caption("—"));
        }
        content = content.child(preview);
        let action = row()
            .gap_2()
            .child(icon(if updating { I::Check } else { I::Plus }).size(px(17.)))
            .child(if updating {
                self.t("Zapisz zmianę w notatce", "Record change in note")
            } else {
                self.t("Utwórz i wstaw", "Create and insert")
            });
        let footer = if can_insert {
            btn(cx, "confirm-variable-picker", action, |s, w, cx| {
                s.confirm_variable_picker(w, cx)
            })
            .h(px(42.))
            .px_4()
            .bg(c.red)
            .text_color(c.paper)
            .into_any_element()
        } else {
            row()
                .justify_center()
                .h(px(42.))
                .px_4()
                .rounded(px(8.))
                .bg(c.wash)
                .text_color(c.dim)
                .child(action)
                .into_any_element()
        };
        content = content.child(row().justify_end().child(footer));
        content
    }
}

fn variable_preview(c: Colors, name: String, value: String) -> Div {
    row()
        .min_w_0()
        .max_w(px(280.))
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(8.))
        .bg(c.peach)
        .text_color(c.red)
        .child(icon(I::Brain).size(px(14.)).flex_none())
        .child(div().min_w_0().truncate().child(name))
        .child(
            div()
                .max_w(px(140.))
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(if value.is_empty() {
                    "“”".to_owned()
                } else {
                    value
                }),
        )
}
