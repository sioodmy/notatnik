use crate::{note_table, *};
use gpui_component::{
    button::{Button as MenuButton, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use notatnik_core::note_table::{
    Column, Form, FormAccent, FormField, Kind, Row, Table, valid_label,
};

#[derive(Clone)]
pub(crate) struct Source {
    note_id: String,
    pub(crate) note_title: String,
    pub(crate) table_id: String,
    pub(crate) table_title: String,
    pub(crate) local: bool,
    text: std::sync::Arc<str>,
}

impl Source {
    pub(crate) fn table(&self) -> Option<Table> {
        Table::parse(&self.text)
    }
}

pub struct Settings {
    media_id: String,
    form: Form,
    title: Field,
    description: Field,
    button: Field,
    fields: HashMap<String, (Field, Field)>,
    selected: Option<String>,
    search: Field,
    preview: bool,
    delete: bool,
    error: bool,
}

impl Settings {
    fn value(&self, cx: &Cx) -> Form {
        let mut form = self.form.clone();
        form.description = self.description.read(cx).value().trim().to_owned();
        form.button = self.button.read(cx).value().trim().to_owned();
        for field in &mut form.fields {
            if let Some((label, hint)) = self.fields.get(&field.column) {
                field.label = label.read(cx).value().trim().to_owned();
                field.hint = hint.read(cx).value().trim().to_owned();
            }
        }
        form
    }
}

#[derive(Default)]
pub struct ResponseForm {
    values: HashMap<String, String>,
    inputs: HashMap<String, Field>,
    response_id: Option<String>,
    message: Option<(&'static str, bool)>,
}

impl Notebook {
    pub(crate) fn table_sources(&self, cx: &Cx) -> Vec<Source> {
        let Some(draft) = &self.draft else {
            return Vec::new();
        };
        let original = &draft.original;
        let mut sources = Vec::new();
        let body = draft.body.read(cx).value_ref();
        let mut collect = |note: &Note, body: &str, media: &[Media], local| {
            if !media.iter().any(|m| m.kind == "table") {
                return;
            }
            let markers: HashSet<_> = body
                .lines()
                .filter_map(rich_doc::media_id_from_line)
                .collect();
            for item in media {
                if item.kind == "table"
                    && markers.contains(item.id.as_str())
                    && let Some(text) = &item.text
                {
                    sources.push(Source {
                        note_id: note.id.clone(),
                        note_title: note.title.clone(),
                        table_id: item.id.clone(),
                        table_title: item.title.clone(),
                        local,
                        text: text.clone(),
                    });
                }
            }
        };
        collect(original, &body, &draft.media, true);
        for note in self.db.notes.iter().filter(|note| {
            note.id != original.id
                && note.book_id == original.book_id
                && note.hidden == original.hidden
                && note.conflict_of.is_none()
        }) {
            collect(note, &note.body, &note.media, false);
        }
        let mut counts = HashMap::new();
        for source in &sources {
            *counts.entry(source.table_id.clone()).or_insert(0) += 1;
        }
        sources.retain(|source| counts[&source.table_id] == 1);
        sources
    }

    pub fn new_form(&mut self, w: &mut Window, cx: &mut Cx) {
        let id = note_table::table_id();
        let title = self.t("Formularz", "Form").into();
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        draft.media.push(Media {
            id: id.clone(),
            kind: "form".into(),
            title,
            files: Vec::new(),
            text: serde_json::to_string(&Form::default()).ok().map(Into::into),
            peaks: Vec::new(),
            pages: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: Vec::new(),
        });
        draft.media_changed = true;
        draft
            .body
            .update(cx, |ed, cx| ed.insert_media(id.clone(), w, cx));
        self.open_form_settings(&id, w, cx);
    }

    fn open_form_settings(&mut self, id: &str, w: &mut Window, cx: &mut Cx) {
        let Some(media) = self
            .draft
            .as_ref()
            .filter(|draft| !draft.read_only)
            .and_then(|draft| {
                draft
                    .media
                    .iter()
                    .find(|media| media.id == id && media.kind == "form")
            })
        else {
            return;
        };
        let Some(form) = media.text.as_deref().and_then(Form::parse) else {
            return;
        };
        let title = input(
            &media.title,
            self.t("Tytuł formularza", "Form title"),
            false,
            w,
            cx,
        );
        let description = input(
            &form.description,
            self.t("Opis formularza", "Form description"),
            false,
            w,
            cx,
        );
        let button = input(
            &form.button,
            self.t("Dodaj wpis", "Add entry"),
            false,
            w,
            cx,
        );
        let fields = form
            .fields
            .iter()
            .map(|field| {
                (
                    field.column.clone(),
                    (
                        input(
                            &field.label,
                            self.t("Etykieta pola", "Field label"),
                            false,
                            w,
                            cx,
                        ),
                        input(
                            &field.hint,
                            self.t("Podpowiedź dla użytkownika", "Help text"),
                            false,
                            w,
                            cx,
                        ),
                    ),
                )
            })
            .collect();
        let search = input(
            "",
            self.t("Szukaj tabeli lub notatki…", "Find a table or note…"),
            false,
            w,
            cx,
        );
        cx.subscribe(&search, |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.form_settings = Some(Settings {
            media_id: id.into(),
            form,
            title,
            description,
            button,
            fields,
            selected: None,
            search,
            preview: false,
            delete: false,
            error: false,
        });
        self.table_edit = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn add_form_field(&mut self, column: String, w: &mut Window, cx: &mut Cx) {
        let label = input("", self.t("Etykieta pola", "Field label"), false, w, cx);
        let hint = input(
            "",
            self.t("Podpowiedź dla użytkownika", "Help text"),
            false,
            w,
            cx,
        );
        if let Some(settings) = &mut self.form_settings
            && !settings
                .form
                .fields
                .iter()
                .any(|field| field.column == column)
        {
            settings.fields.insert(column.clone(), (label, hint));
            settings.form.fields.push(FormField {
                column,
                ..Default::default()
            });
            cx.notify();
        }
    }

    fn select_form_table(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        let Some(source) = self
            .table_sources(cx)
            .into_iter()
            .find(|source| source.table_id == id)
        else {
            return;
        };
        let Some(table) = source.table() else { return };
        if let Some(settings) = &mut self.form_settings {
            if settings.form.table.as_ref() == Some(&id) {
                return;
            }
            settings.form.table = Some(id);
            settings.form.fields.clear();
            settings.fields.clear();
            settings.selected = None;
        }
        for column in table.columns {
            self.add_form_field(column.id, w, cx);
        }
        cx.notify();
    }

    pub fn close_form_settings(&mut self, w: &mut Window, cx: &mut Cx) {
        self.form_settings = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn save_form_settings(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(settings) = &self.form_settings else {
            return;
        };
        let form = settings.value(cx);
        let title = settings.title.read(cx).value().trim().to_owned();
        if !valid_label(&title) || !form.valid() {
            if let Some(settings) = &mut self.form_settings {
                settings.error = true;
            }
            cx.notify();
            return;
        }
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        let Some(media) = draft
            .media
            .iter_mut()
            .find(|media| media.id == settings.media_id)
        else {
            return;
        };
        let Ok(value) = serde_json::to_string(&form) else {
            return;
        };
        media.title = title;
        media.text = Some(value.into());
        draft.media_changed = true;
        self.last_input = Instant::now();
        self.close_form_settings(w, cx);
    }

    fn remove_form(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(id) = self
            .form_settings
            .as_ref()
            .map(|settings| settings.media_id.clone())
        else {
            return;
        };
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        draft.media.retain(|media| media.id != id);
        draft.media_changed = true;
        draft.body.update(cx, |ed, cx| ed.remove_media(&id, w, cx));
        self.close_form_settings(w, cx);
    }

    fn form_accent(&self, accent: FormAccent) -> Rgba {
        match accent {
            FormAccent::Theme => self.colors().red,
            FormAccent::Blue => rgb(0x507bd1),
            FormAccent::Green => rgb(0x318767),
            FormAccent::Purple => rgb(0x885ac3),
        }
    }

    pub fn form_settings_page(&self, w: &mut Window, cx: &mut Cx) -> Option<Div> {
        let settings = self.form_settings.as_ref()?;
        let draft = self.draft.as_ref().filter(|draft| !draft.read_only)?;
        let c = self.colors();
        let sources = self.table_sources(cx);
        let source = sources
            .iter()
            .find(|source| settings.form.table.as_ref() == Some(&source.table_id));
        let form = settings.value(cx);
        let title = settings.title.read(cx).value().trim().to_owned();
        let preview = settings.preview;
        let heading = self.t("Ustawienia formularza", "Form settings");

        let header = topbar()
            .gap_3()
            .child(btn_plain(
                cx,
                "form-back",
                ui::label(I::ChevronLeft, self.t("Wróć", "Back")),
                move |s, w, cx| {
                    if preview {
                        if let Some(settings) = &mut s.form_settings {
                            settings.preview = false;
                        }
                        cx.notify();
                    } else {
                        s.close_form_settings(w, cx);
                    }
                },
            ))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
            .child(space())
            .when(!preview, |header| {
                header.child(
                    btn_plain(
                        cx,
                        "form-preview",
                        self.t("Podgląd", "Preview"),
                        |s, _, cx| {
                            if let Some(settings) = &mut s.form_settings {
                                settings.preview = true;
                            }
                            cx.notify();
                        },
                    )
                    .bg(c.wash),
                )
            })
            .child(
                btn(
                    cx,
                    "form-save",
                    self.t("Zapisz formularz", "Save form"),
                    |s, w, cx| s.save_form_settings(w, cx),
                )
                .bg(c.peach)
                .text_color(c.red),
            );

        let mut content = col()
            .w_full()
            .max_w(px(690.))
            .mx_auto()
            .gap_4()
            .px_5()
            .pb_5();
        if preview {
            content = content.child(self.form_card(
                &settings.media_id,
                &title,
                &form,
                source,
                true,
                true,
                w,
                cx,
            ));
        } else {
            let query = settings.search.read(cx).value();
            let current = source.map_or(
                self.t(
                    "Wybierz tabelę z tego notatnika",
                    "Choose a table in this notebook",
                )
                .into(),
                |source| source.table_title.clone(),
            );
            let matching: Vec<_> = sources
                .iter()
                .filter(|source| {
                    notatnik_core::note_widgets::match_rank(
                        &format!("{} {}", source.table_title, source.note_title),
                        query.as_str(),
                    )
                    .is_some()
                })
                .map(|source| {
                    let owner = if source.local {
                        self.t("Ta notatka", "This note")
                    } else {
                        &source.note_title
                    };
                    (
                        source.table_id.clone(),
                        format!("{} · {owner}", source.table_title),
                    )
                })
                .collect();
            let view = cx.weak_entity();
            let active = form.table.clone();
            let none = self.t("Brak pasujących tabel", "No matching tables");
            content = content
                .child(
                    col()
                        .gap_2()
                        .p_3()
                        .rounded_lg()
                        .bg(c.wash)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.t("Tabela docelowa", "Destination table")),
                        )
                        .child(Input::new(&settings.search))
                        .child(
                            MenuButton::new("form-table")
                                .ghost()
                                .w_full()
                                .label(current)
                                .icon(I::ChevronDown)
                                .dropdown_menu(move |mut menu, _, _| {
                                    if matching.is_empty() {
                                        return menu.item(PopupMenuItem::new(none).disabled(true));
                                    }
                                    for (id, label) in &matching {
                                        let (id, view) = (id.clone(), view.clone());
                                        menu = menu.item(
                                            PopupMenuItem::new(label.clone())
                                                .checked(active.as_ref() == Some(&id))
                                                .on_click(move |_, w, cx| {
                                                    let _ = view.update(cx, |s, cx| {
                                                        s.select_form_table(id.clone(), w, cx)
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                }),
                        ),
                )
                .child(
                    col()
                        .gap_2()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.t("Wygląd formularza", "Form appearance")),
                        )
                        .child(Input::new(&settings.title))
                        .child(Input::new(&settings.description))
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.dim)
                                .child(self.t("Tekst przycisku", "Button text")),
                        )
                        .child(Input::new(&settings.button))
                        .child(
                            row().flex_wrap().gap_2().children(
                                [
                                    (FormAccent::Theme, self.t("Motyw", "Theme")),
                                    (FormAccent::Blue, self.t("Niebieski", "Blue")),
                                    (FormAccent::Green, self.t("Zielony", "Green")),
                                    (FormAccent::Purple, self.t("Fioletowy", "Purple")),
                                ]
                                .map(|(accent, label)| {
                                    btn_plain(cx, label, label, move |s, _, cx| {
                                        if let Some(settings) = &mut s.form_settings {
                                            settings.form.accent = accent;
                                        }
                                        cx.notify();
                                    })
                                    .border_1()
                                    .border_color(self.form_accent(accent).opacity(0.35))
                                    .when(form.accent == accent, |button| {
                                        button.bg(self.form_accent(accent).opacity(0.15))
                                    })
                                }),
                            ),
                        ),
                );
            if let Some(table) = source.and_then(Source::table) {
                content = content.child(self.form_field_settings(settings, &table, cx));
            }
            if settings.error {
                content = content.child(div().text_color(c.red).child(self.t(
                    "Sprawdź tytuł i długość opisów.",
                    "Check the title and field lengths.",
                )));
            }
            let deleting = settings.delete;
            content = content.child(
                btn_plain(
                    cx,
                    "form-remove",
                    ui::label(
                        I::Trash,
                        if deleting {
                            self.t(
                                "Potwierdź usunięcie formularza",
                                "Confirm deleting the form",
                            )
                        } else {
                            self.t("Usuń formularz", "Delete form")
                        },
                    ),
                    move |s, w, cx| {
                        if deleting {
                            s.remove_form(w, cx);
                        } else if let Some(settings) = &mut s.form_settings {
                            settings.delete = true;
                            cx.notify();
                        }
                    },
                )
                .self_start()
                .text_color(c.red),
            );
        }
        Some(
            col().size_full().gap_2().child(header).child(
                div()
                    .id((
                        "form-settings-view",
                        draft.body.entity_id().as_u64() as usize,
                    ))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            ),
        )
    }

    fn form_field_settings(&self, settings: &Settings, table: &Table, cx: &Cx) -> Div {
        let c = self.colors();
        let mut fields = col().gap_2().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.t("Pola formularza", "Form fields")),
        );
        for (index, field) in settings.form.fields.iter().enumerate() {
            let column = table
                .columns
                .iter()
                .find(|column| column.id == field.column);
            let id = field.column.clone();
            let selected = settings.selected.as_ref() == Some(&id);
            let label = column.map_or_else(
                || self.t("Brakująca kolumna", "Missing column").into(),
                |column| column.title.clone(),
            );
            let mut item = col()
                .gap_2()
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(c.line)
                .child(
                    row()
                        .gap_1()
                        .child(
                            btn_plain(
                                cx,
                                ("form-field", index),
                                row()
                                    .gap_2()
                                    .child(icon(
                                        column.map_or(I::X, |col| note_table::kind_icon(col.kind)),
                                    ))
                                    .child(label),
                                move |s, _, cx| {
                                    if let Some(settings) = &mut s.form_settings {
                                        settings.selected = (!selected).then(|| id.clone());
                                    }
                                    cx.notify();
                                },
                            )
                            .flex_1()
                            .justify_start(),
                        )
                        .children(
                            [
                                (
                                    I::ArrowUp,
                                    index.checked_sub(1),
                                    self.t("Przesuń pole wyżej", "Move field up"),
                                ),
                                (
                                    I::ArrowDown,
                                    (index + 1 < settings.form.fields.len()).then_some(index + 1),
                                    self.t("Przesuń pole niżej", "Move field down"),
                                ),
                            ]
                            .into_iter()
                            .filter_map(|(icon_name, to, label)| {
                                to.map(|to| {
                                    tip_btn_plain(
                                        cx,
                                        label,
                                        icon(icon_name),
                                        label,
                                        move |s, _, cx| {
                                            if let Some(settings) = &mut s.form_settings
                                                && to < settings.form.fields.len()
                                                && index < settings.form.fields.len()
                                            {
                                                settings.form.fields.swap(index, to);
                                            }
                                            cx.notify();
                                        },
                                    )
                                })
                            }),
                        ),
                );
            if selected && let Some((label, hint)) = settings.fields.get(&field.column) {
                item = item.child(
                    col()
                        .gap_2()
                        .p_2()
                        .child(Input::new(label))
                        .child(Input::new(hint))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .children(
                                    [
                                        (false, field.required, self.t("Wymagane", "Required")),
                                        (
                                            true,
                                            field.today,
                                            self.t("Domyślnie dzisiaj", "Default to today"),
                                        ),
                                    ]
                                    .into_iter()
                                    .filter(|(today, _, _)| {
                                        !*today || column.is_some_and(|col| col.kind == Kind::Date)
                                    })
                                    .map(
                                        |(today, checked, text)| {
                                            let id = field.column.clone();
                                            btn_plain(
                                                cx,
                                                text,
                                                ui::label(
                                                    if checked {
                                                        I::SquareCheck
                                                    } else {
                                                        I::Square
                                                    },
                                                    text,
                                                ),
                                                move |s, _, cx| {
                                                    if let Some(field) = s
                                                        .form_settings
                                                        .as_mut()
                                                        .and_then(|settings| {
                                                            settings
                                                                .form
                                                                .fields
                                                                .iter_mut()
                                                                .find(|field| field.column == id)
                                                        })
                                                    {
                                                        if today {
                                                            field.today = !field.today;
                                                        } else {
                                                            field.required = !field.required;
                                                        }
                                                    }
                                                    cx.notify();
                                                },
                                            )
                                            .bg(c.wash)
                                        },
                                    ),
                                )
                                .child(
                                    btn_plain(
                                        cx,
                                        "hide-field",
                                        self.t("Ukryj pole", "Hide field"),
                                        {
                                            let id = field.column.clone();
                                            move |s, _, cx| {
                                                if let Some(settings) = &mut s.form_settings {
                                                    settings
                                                        .form
                                                        .fields
                                                        .retain(|field| field.column != id);
                                                    settings.selected = None;
                                                }
                                                cx.notify();
                                            }
                                        },
                                    )
                                    .text_color(c.dim),
                                ),
                        ),
                );
            }
            fields = fields.child(item.id(("form-setting-field", index)));
        }
        fields.child(
            row().gap_2().flex_wrap().children(
                table
                    .columns
                    .iter()
                    .filter(|column| {
                        !settings
                            .form
                            .fields
                            .iter()
                            .any(|field| field.column == column.id)
                    })
                    .map(|column| {
                        let id = column.id.clone();
                        btn_plain(
                            cx,
                            format!("add-field-{id}"),
                            row()
                                .gap_2()
                                .child(icon(I::Plus))
                                .child(column.title.clone()),
                            move |s, w, cx| s.add_form_field(id.clone(), w, cx),
                        )
                        .bg(c.wash)
                    }),
            ),
        )
    }

    pub fn note_form_widget(
        &self,
        media: &Media,
        frozen: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let Some(form) = media.text.as_deref().and_then(Form::parse) else {
            return col()
                .id(format!("form-{}", media.id))
                .child(media.title.clone());
        };
        let sources = self.table_sources(cx);
        let source = sources
            .iter()
            .find(|source| form.table.as_ref() == Some(&source.table_id));
        self.form_card(&media.id, &media.title, &form, source, frozen, false, w, cx)
    }

    fn form_card(
        &self,
        id: &str,
        title: &str,
        form: &Form,
        source: Option<&Source>,
        frozen: bool,
        preview: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let accent = self.form_accent(form.accent);
        let table = source.and_then(Source::table);
        let fields: Vec<_> = form
            .fields
            .iter()
            .filter_map(|field| {
                let column = table
                    .as_ref()?
                    .columns
                    .iter()
                    .find(|column| column.id == field.column)?;
                Some((field, column))
            })
            .collect();
        let key = fields
            .iter()
            .map(|(_, column)| format!("{}:{:?}", column.id, column.kind))
            .collect::<Vec<_>>()
            .join("/");
        let response = w.use_keyed_state(
            format!("form-response-{id}-{preview}-{key}"),
            cx,
            |w, cx| {
                let inputs = fields
                    .iter()
                    .filter(|(_, column)| matches!(column.kind, Kind::Text | Kind::Number))
                    .map(|(_, column)| {
                        (
                            column.id.clone(),
                            input(
                                "",
                                if column.kind == Kind::Number {
                                    self.t("Wpisz liczbę", "Enter a number")
                                } else {
                                    self.t("Wpisz odpowiedź", "Enter a response")
                                },
                                false,
                                w,
                                cx,
                            ),
                        )
                    })
                    .collect();
                ResponseForm {
                    inputs,
                    ..Default::default()
                }
            },
        );
        let mut header = col()
            .gap_2()
            .p_4()
            .bg(accent.opacity(0.09))
            .border_b_1()
            .border_color(c.line)
            .child(
                row()
                    .gap_3()
                    .child(
                        row()
                            .size(px(38.))
                            .rounded_lg()
                            .justify_center()
                            .text_color(accent)
                            .bg(accent.opacity(0.14))
                            .child(icon(I::ListChecks)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .when(!frozen, |row| {
                        let id = id.to_owned();
                        row.child(
                            tip_btn_plain(
                                cx,
                                "form-tune",
                                icon(I::SlidersHorizontal),
                                self.t("Ustawienia formularza", "Form settings"),
                                move |s, w, cx| s.open_form_settings(&id, w, cx),
                            )
                            .text_color(accent),
                        )
                    }),
            );
        if !form.description.is_empty() {
            header = header.child(div().text_color(c.dim).child(form.description.clone()));
        }
        let mut body = col().p_4().gap_3();
        if fields.is_empty() {
            body = body.child(div().text_color(c.dim).child(if source.is_some() {
                self.t(
                    "Wybierz pola, które chcesz pokazać.",
                    "Choose which fields to include.",
                )
            } else if form.table.is_some() {
                self.t(
                    "Połączona tabela jest niedostępna.",
                    "The linked table is unavailable.",
                )
            } else {
                self.t(
                    "Połącz formularz z tabelą w tym notatniku.",
                    "Connect this form to a table in this notebook.",
                )
            }));
            if !frozen {
                let id = id.to_owned();
                body = body.child(
                    btn_plain(
                        cx,
                        "form-setup",
                        self.t("Skonfiguruj formularz", "Set up form"),
                        move |s, w, cx| s.open_form_settings(&id, w, cx),
                    )
                    .self_start()
                    .text_color(accent),
                );
            }
        } else if let Some(source) = source {
            for (field, column) in fields {
                let value = response
                    .read(cx)
                    .values
                    .get(&column.id)
                    .cloned()
                    .unwrap_or_else(|| {
                        if field.today && column.kind == Kind::Date {
                            Local::now().date_naive().to_string()
                        } else {
                            String::new()
                        }
                    });
                let label = if field.label.is_empty() {
                    &column.title
                } else {
                    &field.label
                };
                let group = col()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                icon(note_table::kind_icon(column.kind))
                                    .size(px(14.))
                                    .text_color(c.dim),
                            )
                            .child(label.clone())
                            .when(field.required, |line| {
                                line.child(div().text_color(accent).child("*"))
                            }),
                    )
                    .when(!field.hint.is_empty(), |group| {
                        group.child(div().text_xs().text_color(c.dim).child(field.hint.clone()))
                    });
                let control = self.form_control(
                    id,
                    column,
                    &value,
                    &response,
                    frozen || self.form_pending.is_some(),
                    w,
                    cx,
                );
                body = body.child(group.id(format!("form-field-{}", column.id)).child(control));
            }
            if let Some((message, success)) = response.read(cx).message {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(if success { c.ink } else { c.red })
                        .child(message),
                );
            }
            body = body.child(div().text_xs().text_color(c.dim).child(format!(
                "{} · {}",
                self.t("Tabela", "Table"),
                source.table_title
            )));
            if !frozen || preview {
                let (form, source, response) = (form.clone(), source.clone(), response.clone());
                let pending = self.form_pending.as_ref() == Some(&response);
                let caption = if pending {
                    self.t("Zapisywanie…", "Saving…").into()
                } else if form.button.is_empty() {
                    self.t("Dodaj wpis", "Add entry").into()
                } else {
                    form.button.clone()
                };
                body = body.child(
                    btn(
                        cx,
                        "form-submit",
                        row().gap_2().child(icon(I::ArrowRight)).child(caption),
                        move |s, w, cx| {
                            if !preview {
                                s.submit_form(&source, &form, &response, w, cx);
                            }
                        },
                    )
                    .self_start()
                    .bg(accent.opacity(0.16))
                    .text_color(accent)
                    .when(pending || preview, |button| button.opacity(0.55)),
                );
            }
        }
        col()
            .id(format!("form-{id}"))
            .w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .child(header)
            .child(body)
    }

    fn form_control(
        &self,
        id: &str,
        column: &Column,
        value: &str,
        response: &Entity<ResponseForm>,
        frozen: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.colors();
        let id = format!("{id}-{}", column.id);
        let (field, state) = (column.id.clone(), response.clone());
        let change = move |_: &mut Self, next: String, cx: &mut Cx| {
            state.update(cx, |state, cx| {
                state.values.insert(field.clone(), next);
                state.response_id = None;
                state.message = None;
                cx.notify();
            })
        };
        if frozen {
            return div()
                .rounded_md()
                .p_2()
                .bg(c.wash)
                .text_color(c.dim)
                .child(match column.kind {
                    Kind::Checkbox => if value == "true" {
                        self.t("Tak", "Yes")
                    } else {
                        self.t("Zaznacz", "Check")
                    }
                    .into(),
                    Kind::Rating if !value.is_empty() => format!("★ {value} / 5"),
                    Kind::Rating => "☆ ☆ ☆ ☆ ☆".into(),
                    Kind::Date if !value.is_empty() => value.to_owned(),
                    Kind::Date => self.t("Wybierz datę", "Choose a date").into(),
                    Kind::Select | Kind::Status if !value.is_empty() => value.to_owned(),
                    Kind::Select | Kind::Status => {
                        self.t("Wybierz opcję", "Choose an option").into()
                    }
                    Kind::Text | Kind::Number => {
                        let text = response.read(cx).inputs[&column.id].read(cx).value();
                        if text.is_empty() {
                            if column.kind == Kind::Number {
                                self.t("Wpisz liczbę", "Enter a number").into()
                            } else {
                                self.t("Wpisz odpowiedź", "Enter a response").into()
                            }
                        } else {
                            text.to_string()
                        }
                    }
                })
                .into_any_element();
        }
        match column.kind {
            Kind::Text | Kind::Number => {
                Input::new(&response.read(cx).inputs[&column.id]).into_any_element()
            }
            Kind::Select | Kind::Status => div()
                .bg(c.wash)
                .rounded_md()
                .px_2()
                .child(self.table_choices(
                    id,
                    column,
                    value,
                    self.t("Wybierz opcję", "Choose an option"),
                    change,
                    cx,
                ))
                .into_any_element(),
            Kind::Date => div()
                .bg(c.wash)
                .rounded_md()
                .px_2()
                .child(self.table_date(
                    id,
                    value,
                    self.t("Wybierz datę", "Choose a date"),
                    change,
                    w,
                    cx,
                ))
                .into_any_element(),
            Kind::Rating => self.table_rating(value, change, cx).into_any_element(),
            Kind::Checkbox => {
                let checked = value == "true";
                btn_plain(
                    cx,
                    id,
                    ui::label(
                        if checked { I::SquareCheck } else { I::Square },
                        if checked {
                            self.t("Tak", "Yes")
                        } else {
                            self.t("Zaznacz", "Check")
                        },
                    ),
                    move |s, _, cx| {
                        change(s, if checked { "".into() } else { "true".into() }, cx);
                    },
                )
                .self_start()
                .bg(c.wash)
                .into_any_element()
            }
        }
    }

    fn submit_form(
        &mut self,
        source: &Source,
        form: &Form,
        response: &Entity<ResponseForm>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.busy.is_some() || self.form_pending.is_some() {
            return;
        }
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return;
        };
        let book_id = draft.original.book_id.clone();
        let source_note_id = (!draft.original.id.is_empty()).then(|| draft.original.id.clone());
        let Some(target) = self
            .table_sources(cx)
            .into_iter()
            .find(|target| target.table_id == source.table_id)
        else {
            return;
        };
        let Some(mut table) = target.table() else {
            return;
        };
        let state = response.read(cx);
        let mut invalid_number = None;
        let cells = form
            .fields
            .iter()
            .filter_map(|field| {
                let column = table
                    .columns
                    .iter()
                    .find(|column| column.id == field.column)?;
                let value = state
                    .inputs
                    .get(&field.column)
                    .map(|input| input.read(cx).value().to_string())
                    .or_else(|| state.values.get(&column.id).cloned())
                    .unwrap_or_else(|| {
                        if field.today && column.kind == Kind::Date {
                            Local::now().date_naive().to_string()
                        } else {
                            String::new()
                        }
                    });
                let value = column.kind.normalize_input(&value);
                if column.kind == Kind::Number && !value.is_empty() && !column.kind.accepts(&value)
                {
                    invalid_number = Some(self.t(
                        "Wpisz poprawną liczbę, np. -12,5.",
                        "Enter a valid number, e.g. -12.5.",
                    ));
                }
                (!value.trim().is_empty()).then(|| (column.id.clone(), value.into_owned()))
            })
            .collect();
        if let Some(message) = invalid_number {
            response.update(cx, |state, cx| {
                state.message = Some((message, false));
                cx.notify();
            });
            return;
        }
        let row = Row {
            id: state
                .response_id
                .clone()
                .unwrap_or_else(note_table::table_id),
            cells,
        };
        if let Err(error) = table.append_response(form, row.clone()) {
            let message = match error.to_string().as_str() {
                "Table is full" => self.t(
                    "Tabela osiągnęła limit wierszy.",
                    "The table has reached its row limit.",
                ),
                "A required field is missing" => self.t(
                    "Uzupełnij pola oznaczone gwiazdką.",
                    "Fill in the fields marked with an asterisk.",
                ),
                "Enter at least one value" => self.t(
                    "Uzupełnij przynajmniej jedno pole.",
                    "Fill in at least one field.",
                ),
                _ => self.t(
                    "Sprawdź ustawienia i wartości formularza.",
                    "Check the form settings and values.",
                ),
            };
            response.update(cx, |state, cx| {
                state.message = Some((message, false));
                cx.notify();
            });
            return;
        }
        let saved_local = target.local
            && source_note_id.is_some()
            && self.changed(cx).is_none()
            && self.live_sent.is_none();
        if target.local && !saved_local {
            if self.update_table(&source.table_id, |latest| *latest = table, cx) {
                let message = self.t(
                    "Dodano do tabeli w szkicu. Zapisz notatkę, aby zachować wpis.",
                    "Added to the draft table. Save the note to keep the entry.",
                );
                Self::form_success(response, message, w, cx);
            } else {
                let message = self.t(
                    "Tabela osiągnęła limit danych.",
                    "The table has reached its data limit.",
                );
                response.update(cx, |state, cx| {
                    state.message = Some((message, false));
                    cx.notify();
                });
            }
        } else {
            response.update(cx, |state, cx| {
                state.response_id = Some(row.id.clone());
                state.message = None;
                cx.notify();
            });
            self.form_pending = Some(response.clone());
            self.command(
                Effect::SubmitForm,
                json!({"op":"submitTableForm","bookId":book_id,"sourceNoteId":source_note_id,
                "targetNoteId":target.note_id,"form":form,"row":row}),
                cx,
            );
        }
    }

    fn form_success(
        response: &Entity<ResponseForm>,
        message: &'static str,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        response.update(cx, |state, cx| {
            for field in state.inputs.values() {
                field.update(cx, |field, cx| field.set_value("", w, cx));
            }
            state.values.clear();
            state.response_id = None;
            state.message = Some((message, true));
            cx.notify();
        });
    }

    pub fn finish_form_submission(&mut self, success: bool, w: &mut Window, cx: &mut Cx) {
        let Some(response) = self.form_pending.take() else {
            return;
        };
        if success {
            Self::form_success(
                &response,
                self.t("Dodano wpis do tabeli.", "Entry added to the table."),
                w,
                cx,
            );
        } else {
            let message = self.t(
                "Nie udało się dodać wpisu. Sprawdź tabelę lub spróbuj ponownie.",
                "Could not add the entry. Check the table or try again.",
            );
            response.update(cx, |state, cx| {
                state.message = Some((message, false));
                cx.notify();
            });
        }
    }

    pub fn form_preview(&self, media: &Media, note: &Note, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let (id, note_id) = (media.id.clone(), note.id.clone());
        row()
            .id(format!("form-preview-{id}"))
            .w_full()
            .gap_2()
            .p_2()
            .rounded_lg()
            .border_1()
            .border_color(c.line)
            .cursor_pointer()
            .hover(|card| card.bg(c.wash))
            .child(icon(I::ListChecks).text_color(c.red))
            .child(div().flex_1().truncate().child(media.title.clone()))
            .child(icon(I::ChevronRight).size(px(14.)).text_color(c.dim))
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                if let Some(note) = s.note(&note_id).cloned() {
                    let line = note
                        .body
                        .lines()
                        .position(|line| rich_doc::media_id_from_line(line) == Some(id.as_str()));
                    s.edit(note, line.map(|index| index + 1), w, cx);
                }
            }))
    }
}
