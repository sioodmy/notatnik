use crate::*;
use gpui_component::{
    button::{Button as MenuButton, ButtonVariants},
    calendar::Date,
    date_picker::{DatePicker, DatePickerEvent, DatePickerState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::Scrollbar,
};
use notatnik_core::note_table::{
    Column, Kind, MAX_BYTES, MAX_COLUMNS, MAX_ROWS, Row, Table, valid_label,
};
use uuid::Uuid;

const PAGE_SIZE: usize = 18;
const PREVIEW_ROWS: usize = 6;
const MIN_COLUMN_WIDTH: f32 = 150.;
const ROW_ACTION_WIDTH: f32 = 34.;

#[derive(Default)]
pub struct ViewState {
    scroll: ScrollHandle,
    page: usize,
}

pub struct FullTable {
    id: String,
    draft: EntityId,
    view: Entity<ViewState>,
    filter: Field,
}

pub struct Session {
    media_id: String,
    edit: Edit,
    error: Option<&'static str>,
    _blur: Option<Subscription>,
}

enum Edit {
    Title(Field),
    Column {
        id: Option<String>,
        title: Field,
        kind: Kind,
        options: Field,
    },
    Cell(String, String, Field),
    DeleteRow(String),
    DeleteColumn(String),
    DeleteTable,
}

impl Edit {
    fn field(&self) -> Option<&Field> {
        match self {
            Self::Title(field) | Self::Cell(_, _, field) => Some(field),
            Self::Column { title, .. } => Some(title),
            _ => None,
        }
    }
}

pub(crate) fn table_id() -> String {
    Uuid::new_v4().simple().to_string()
}

pub(crate) fn read(media: &Media) -> Option<Table> {
    Table::parse(media.text.as_deref()?)
}

pub(crate) fn kind_icon(kind: Kind) -> I {
    match kind {
        Kind::Text => I::Type,
        Kind::Select => I::List,
        Kind::Status => I::CircleDot,
        Kind::Date => I::CalendarDays,
        Kind::Checkbox => I::SquareCheck,
        Kind::Rating => I::Star,
    }
}

fn cell_frame(kind: Kind, c: Colors) -> Div {
    row()
        .min_w(px(column_width(kind)))
        .h(px(34.))
        .flex_1()
        .gap_1()
        .px_2()
        .border_r_1()
        .border_b_1()
        .border_color(c.line)
}

fn column_width(kind: Kind) -> f32 {
    if kind == Kind::Rating {
        172.
    } else {
        MIN_COLUMN_WIDTH
    }
}

fn rating_icon(star: i32, rating: f32, c: Colors) -> gpui_component::Icon {
    icon(if rating >= star as f32 {
        I::StarFill
    } else if rating > (star - 1) as f32 {
        I::StarHalf
    } else {
        I::Star
    })
    .size(px(17.))
    .text_color(if rating > (star - 1) as f32 {
        rgb(0xb77b22)
    } else {
        c.dim
    })
}

fn choice_label(label: String, kind: Kind, index: Option<usize>, c: Colors) -> Div {
    let tint = match index.map(|i| i % 4) {
        Some(1) => rgb(0xb27922),
        Some(2) => rgb(0x398364),
        Some(3) => rgb(0x6577ba),
        _ => c.dim,
    };
    row()
        .min_w_0()
        .gap_1()
        .px_2()
        .rounded(px(7.))
        .bg(tint.opacity(0.13))
        .when(kind == Kind::Status, |pill| {
            pill.child(div().flex_none().size(px(6.)).rounded_full().bg(tint))
        })
        .child(div().truncate().child(label))
}

impl Notebook {
    pub fn new_table(&mut self, w: &mut Window, cx: &mut Cx) {
        let table = Table {
            columns: vec![Column {
                id: table_id(),
                title: self.t("Nazwa", "Name").into(),
                kind: Kind::Text,
                options: Vec::new(),
            }],
            rows: vec![Row {
                id: table_id(),
                cells: Default::default(),
            }],
        };
        let id = table_id();
        let media = Media {
            id: id.clone(),
            kind: "table".into(),
            title: self.t("Tabela", "Table").into(),
            text: serde_json::to_string(&table).ok().map(Into::into),
            files: Vec::new(),
            peaks: Vec::new(),
            pages: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: Vec::new(),
        };
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        draft.media.push(media);
        draft.media_changed = true;
        draft.body.update(cx, |ed, cx| ed.insert_media(id, w, cx));
    }

    fn table_kind_label(&self, kind: Kind) -> &'static str {
        match kind {
            Kind::Text => self.t("Tekst", "Text"),
            Kind::Select => self.t("Wybór", "Select"),
            Kind::Status => self.t("Status", "Status"),
            Kind::Date => self.t("Data", "Date"),
            Kind::Checkbox => self.t("Pole wyboru", "Checkbox"),
            Kind::Rating => self.t("Ocena", "Rating"),
        }
    }

    fn table_media(&self, id: &str) -> Option<&Media> {
        self.draft
            .as_ref()?
            .media
            .iter()
            .find(|media| media.id == id && media.kind == "table")
    }

    pub(crate) fn update_table(
        &mut self,
        id: &str,
        update: impl FnOnce(&mut Table),
        cx: &mut Cx,
    ) -> bool {
        if self.busy == Some(Effect::SubmitForm) {
            return false;
        }
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return false;
        };
        let Some(media) = draft
            .media
            .iter_mut()
            .find(|media| media.id == id && media.kind == "table")
        else {
            return false;
        };
        let Some(mut table) = read(media) else {
            return false;
        };
        update(&mut table);
        let Ok(value) = serde_json::to_string(&table) else {
            return false;
        };
        if !table.valid() || value.len() > MAX_BYTES {
            return false;
        }
        if media.text.as_deref() != Some(value.as_str()) {
            media.text = Some(value.into());
            draft.media_changed = true;
            self.last_input = Instant::now();
            cx.notify();
        }
        true
    }

    fn start_table_edit(&mut self, id: &str, edit: Edit, w: &mut Window, cx: &mut Cx) {
        if !self.commit_active_table_cell(w, cx) {
            return;
        }
        if let Some(field) = edit.field() {
            field.update(cx, |field, cx| field.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
        let blur = if let Edit::Cell(row, column, field) = &edit {
            let (id, row, column, field) =
                (id.to_owned(), row.clone(), column.clone(), field.clone());
            let focus = field.read(cx).focus_handle(cx);
            Some(cx.on_focus_out(&focus, w, move |s, _, _, cx| {
                let active = s
                    .table_edit
                    .as_ref()
                    .and_then(|session| session.edit.field());
                if active != Some(&field) {
                    return;
                }
                let value = field.read(cx).value().to_string();
                if Kind::Text.accepts(&value)
                    && s.update_table(&id, |table| table.set_cell(&row, &column, value), cx)
                {
                    s.table_edit = None;
                } else {
                    let error = s.t(
                        "Sprawdź długość wartości i rozmiar tabeli.",
                        "Check the value length and table size.",
                    );
                    if let Some(session) = &mut s.table_edit {
                        session.error = Some(error);
                    }
                }
                cx.notify();
            }))
        } else {
            None
        };
        self.flashcard_edit = None;
        self.table_edit = Some(Session {
            media_id: id.into(),
            edit,
            error: None,
            _blur: blur,
        });
        self.board = None;
        self.insert_open = false;
        cx.notify();
    }

    pub fn close_table_edit(&mut self, w: &mut Window, cx: &mut Cx) {
        self.table_edit = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn table_edit_key(&mut self, key: &str, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(session) = self.table_edit.as_ref() else {
            return false;
        };
        if self.table_media(&session.media_id).is_none() {
            self.table_edit = None;
            return false;
        }
        let input_focused = match &session.edit {
            Edit::Column { title, options, .. } => [title, options]
                .iter()
                .any(|field| field.read(cx).focus_handle(cx).is_focused(w)),
            edit => edit
                .field()
                .is_some_and(|field| field.read(cx).focus_handle(cx).is_focused(w)),
        };
        match key {
            "escape" if input_focused || self.focus.is_focused(w) => self.close_table_edit(w, cx),
            "enter" if input_focused => self.save_table_edit(w, cx),
            _ => return false,
        }
        true
    }

    fn save_table_edit(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(session) = self.table_edit.as_ref() else {
            return;
        };
        let id = session.media_id.clone();
        let invalid = self.t("Sprawdź nazwę i wartości.", "Check the name and values.");
        let Err(error) = (match &session.edit {
            Edit::Title(field) => {
                let title = field.read(cx).value().trim().to_owned();
                if valid_label(&title) {
                    if let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only)
                        && let Some(media) = draft.media.iter_mut().find(|media| media.id == id)
                        && media.title != title
                    {
                        media.title = title;
                        draft.media_changed = true;
                        self.last_input = Instant::now();
                    }
                    Ok(())
                } else {
                    Err(invalid)
                }
            }
            Edit::Column {
                id: column,
                title,
                kind,
                options,
            } => {
                let column = column.clone();
                let mut options = if kind.has_options() {
                    let mut seen = HashSet::new();
                    options
                        .read(cx)
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty() && seen.insert((*value).to_owned()))
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                if *kind == Kind::Status && options.is_empty() {
                    options = [
                        self.t("Do zrobienia", "To do"),
                        self.t("W toku", "In progress"),
                        self.t("Gotowe", "Done"),
                    ]
                    .map(str::to_owned)
                    .to_vec();
                }
                let next = Column {
                    id: column.clone().unwrap_or_else(table_id),
                    title: title.read(cx).value().trim().to_owned(),
                    kind: *kind,
                    options,
                };
                if !next.valid() || (next.kind == Kind::Select && next.options.is_empty()) {
                    Err(invalid)
                } else if self.table_media(&id).and_then(read).is_some_and(|table| {
                    table
                        .columns
                        .iter()
                        .any(|old| old.id == next.id && old.kind != next.kind)
                        && table
                            .rows
                            .iter()
                            .any(|row| row.cells.contains_key(&next.id))
                }) {
                    Err(self.t(
                        "Wyczyść kolumnę przed zmianą typu.",
                        "Clear the column before changing its type.",
                    ))
                } else {
                    self.update_table(
                        &id,
                        |table| {
                            if let Some(existing) =
                                table.columns.iter_mut().find(|item| item.id == next.id)
                            {
                                *existing = next;
                            } else if column.is_none() && table.columns.len() < MAX_COLUMNS {
                                table.columns.push(next);
                            }
                        },
                        cx,
                    )
                    .then_some(())
                    .ok_or(invalid)
                }
            }
            Edit::Cell(row, column, field) => {
                let (row, column) = (row.clone(), column.clone());
                let value = field.read(cx).value().to_string();
                if !Kind::Text.accepts(&value) {
                    Err(self.t(
                        "Komórka mieści do 500 znaków.",
                        "A cell can hold up to 500 characters.",
                    ))
                } else {
                    self.update_table(&id, |table| table.set_cell(&row, &column, value), cx)
                        .then_some(())
                        .ok_or(invalid)
                }
            }
            Edit::DeleteRow(row) => {
                let row = row.clone();
                self.update_table(&id, |table| table.rows.retain(|item| item.id != row), cx);
                Ok(())
            }
            Edit::DeleteColumn(column) => {
                let column = column.clone();
                self.update_table(&id, |table| table.remove_column(&column), cx);
                Ok(())
            }
            Edit::DeleteTable => {
                if let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) {
                    draft.media.retain(|media| media.id != id);
                    draft.media_changed = true;
                    draft.body.update(cx, |ed, cx| ed.remove_media(&id, w, cx));
                }
                Ok(())
            }
        }) else {
            self.close_table_edit(w, cx);
            return;
        };
        if let Some(session) = self.table_edit.as_mut() {
            session.error = Some(error);
            cx.notify();
        }
    }

    fn change_table_cell(&mut self, id: &str, row: &str, column: &str, value: String, cx: &mut Cx) {
        if self.busy != Some(Effect::Save)
            && !self.update_table(id, |table| table.set_cell(row, column, value), cx)
        {
            self.message = Some(
                self.t(
                    "Nie udało się zmienić komórki.",
                    "Could not update the cell.",
                )
                .into(),
            );
            cx.notify();
        }
    }

    pub(crate) fn table_choices(
        &self,
        id: String,
        column: &Column,
        value: &str,
        placeholder: &'static str,
        choose: impl Fn(&mut Self, String, &mut Cx) + Clone + 'static,
        cx: &Cx,
    ) -> AnyElement {
        let c = self.colors();
        let view = cx.weak_entity();
        let options = column.options.clone();
        let selected = value.to_owned();
        let label = if value.is_empty() {
            div().text_color(c.dim).child(placeholder)
        } else {
            choice_label(
                value.to_owned(),
                column.kind,
                column.options.iter().position(|v| v == value),
                c,
            )
        };
        let clear = self.t("Wyczyść", "Clear");
        MenuButton::new(id)
            .ghost()
            .w_full()
            .h(px(32.))
            .px_0()
            .child(
                row()
                    .w_full()
                    .gap_2()
                    .justify_between()
                    .child(label)
                    .child(icon(I::ChevronDown).size(px(13.)).text_color(c.dim)),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in options
                    .iter()
                    .map(|value| (value.clone(), value.clone()))
                    .chain(std::iter::once((String::new(), clear.into())))
                {
                    let (view, choose) = (view.clone(), choose.clone());
                    let checked = selected == value;
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |s, cx| choose(s, value.clone(), cx));
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    pub(crate) fn table_date(
        &self,
        id: String,
        value: &str,
        placeholder: &'static str,
        choose: impl Fn(&mut Self, String, &mut Cx) + 'static,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let view = cx.weak_entity();
        let format = self.t("%d.%m.%Y", "%Y-%m-%d");
        let picker = w.use_keyed_state(format!("date-{id}-{value}"), cx, |w, cx| {
            let field = cx.new(|cx| {
                let mut state = DatePickerState::new(w, cx).date_format(format);
                if let Ok(date) = value.parse() {
                    state.set_date(Date::Single(Some(date)), w, cx);
                }
                state
            });
            let subscription = cx.subscribe_in(&field, w, move |_, _, event, _, cx| {
                let DatePickerEvent::Change(value) = event;
                let value = value
                    .start()
                    .map(|date| date.date().to_string())
                    .unwrap_or_default();
                let _ = view.update(cx, |s, cx| choose(s, value, cx));
            });
            (field, subscription)
        });
        DatePicker::new(&picker.read(cx).0)
            .appearance(false)
            .cleanable(true)
            .placeholder(placeholder)
            .into_any_element()
    }

    pub(crate) fn table_rating(
        &self,
        value: &str,
        choose: impl Fn(&mut Self, String, &mut Cx) + Clone + 'static,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let rating = value.parse::<f32>().unwrap_or_default();
        row()
            .children((1..=5).map(|star| {
                row()
                    .relative()
                    .w(px(25.))
                    .h(px(32.))
                    .justify_center()
                    .child(rating_icon(star, rating, c))
                    .child(
                        row()
                            .absolute()
                            .inset_0()
                            .children([star * 2 - 1, star * 2].map(|half| {
                                let choose = choose.clone();
                                let score = half as f32 / 2.;
                                let tooltip = if self.db.settings.language == "pl" {
                                    score.to_string().replace('.', ",")
                                } else {
                                    score.to_string()
                                };
                                div()
                                    .id(("rating-half", half as usize))
                                    .h_full()
                                    .flex_1()
                                    .cursor_pointer()
                                    .hover(|d| d.bg(rgb(0xb77b22).opacity(0.16)).rounded_sm())
                                    .tooltip(move |w, cx| {
                                        gpui_component::tooltip::Tooltip::new(tooltip.clone())
                                            .build(w, cx)
                                    })
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        choose(
                                            s,
                                            if score == rating {
                                                String::new()
                                            } else {
                                                score.to_string()
                                            },
                                            cx,
                                        );
                                    }))
                            })),
                    )
            }))
            .child(
                div()
                    .ml_1()
                    .text_xs()
                    .text_color(c.dim)
                    .child(value.to_owned()),
            )
    }

    fn open_full_table(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        if !self.commit_active_table_cell(w, cx) {
            return;
        }
        let Some(draft) = &self.draft else { return };
        let draft = draft.body.entity_id();
        let filter = input(
            "",
            self.t("Szukaj w tabeli…", "Search table…"),
            false,
            w,
            cx,
        );
        let view = cx.new(|_| ViewState::default());
        let search_view = view.clone();
        cx.subscribe(&filter, move |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                search_view.update(cx, |view, _| view.page = 0);
                cx.notify();
            }
        })
        .detach();
        self.full_table = Some(FullTable {
            id,
            draft,
            filter,
            view,
        });
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn close_full_table_key(&mut self, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(full) = &self.full_table else {
            return false;
        };
        if !self.focus.is_focused(w) && !full.filter.read(cx).focus_handle(cx).is_focused(w) {
            return false;
        }
        self.full_table = None;
        self.close_table_edit(w, cx);
        true
    }

    pub fn commit_active_table_cell(&mut self, w: &mut Window, cx: &mut Cx) -> bool {
        if self
            .table_edit
            .as_ref()
            .is_some_and(|session| matches!(session.edit, Edit::Cell(..)))
        {
            self.save_table_edit(w, cx);
            self.table_edit.is_none()
        } else {
            true
        }
    }

    pub fn full_table_page(&self, w: &mut Window, cx: &mut Cx) -> Option<Div> {
        let full = self.full_table.as_ref()?;
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.body.entity_id() == full.draft)?;
        let media = self.table_media(&full.id)?;
        let c = self.colors();
        Some(
            col()
                .size_full()
                .gap_3()
                .px_5()
                .pb_5()
                .bg(c.paper)
                .child(
                    topbar()
                        .px_0()
                        .gap_3()
                        .child(btn_plain(
                            cx,
                            "close-full-table",
                            ui::label(I::ChevronLeft, self.t("Wróć do notatki", "Back to note")),
                            |s, w, cx| {
                                if !s.commit_active_table_cell(w, cx) {
                                    return;
                                }
                                s.full_table = None;
                                s.close_table_edit(w, cx);
                            },
                        ))
                        .child(space())
                        .child(Input::new(&full.filter).w(px(235.))),
                )
                .child(self.table_widget(
                    media,
                    draft.read_only || self.busy == Some(Effect::Save),
                    &full.view,
                    true,
                    w,
                    cx,
                )),
        )
    }

    fn table_editor(&self, session: &Session, table: &Table, cx: &Cx) -> Div {
        let c = self.colors();
        let back = tip_btn_plain(
            cx,
            "cancel",
            icon(I::X),
            self.t("Anuluj", "Cancel"),
            |s, w, cx| s.close_table_edit(w, cx),
        )
        .size(px(30.))
        .px_0();
        let mut panel = col()
            .gap_2()
            .p_2()
            .bg(c.wash)
            .border_b_1()
            .border_color(c.line);
        let title = match &session.edit {
            Edit::Title(_) => self.t("Nazwa tabeli", "Table name"),
            Edit::Column { id: None, .. } => self.t("Nowa kolumna", "New column"),
            Edit::Column { .. } => self.t("Ustawienia kolumny", "Column settings"),
            Edit::Cell(..) => self.t("Edytuj komórkę", "Edit cell"),
            Edit::DeleteRow(_) => self.t("Usunąć wiersz?", "Delete row?"),
            Edit::DeleteColumn(_) => self.t(
                "Usunąć kolumnę wraz z jej danymi?",
                "Delete this column and its data?",
            ),
            Edit::DeleteTable => self.t("Usunąć tabelę z notatki?", "Delete table from this note?"),
        };
        panel = panel.child(row().gap_2().child(div().flex_1().child(title)).child(back));
        if let Some(field) = session.edit.field() {
            panel = panel.child(Input::new(field).h(px(36.)));
        }
        if let Edit::Column {
            id, kind, options, ..
        } = &session.edit
        {
            let has_cells = id
                .as_ref()
                .is_some_and(|id| table.rows.iter().any(|row| row.cells.contains_key(id)));
            if !has_cells {
                panel = panel.child(
                    row().flex_wrap().gap_1().children(
                        [
                            Kind::Text,
                            Kind::Select,
                            Kind::Status,
                            Kind::Date,
                            Kind::Checkbox,
                            Kind::Rating,
                        ]
                        .map(|target| {
                            btn_plain(
                                cx,
                                self.table_kind_label(target),
                                ui::label(kind_icon(target), self.table_kind_label(target)),
                                move |s, _, _| {
                                    if let Some(Session {
                                        edit: Edit::Column { kind, .. },
                                        error,
                                        ..
                                    }) = &mut s.table_edit
                                    {
                                        *kind = target;
                                        *error = None;
                                    }
                                },
                            )
                            .when(target == *kind, |button| {
                                button.bg(c.peach).text_color(c.red)
                            })
                        }),
                    ),
                );
            }
            if kind.has_options() {
                panel = panel.child(div().text_xs().text_color(c.dim).child(
                    if *kind == Kind::Status {
                        self.t("Statusy oddziel przecinkami. Puste pole użyje domyślnej listy.", "Separate statuses with commas. Leave blank for the default list.")
                    } else {
                        self.t("Opcje oddziel przecinkami.", "Separate options with commas.")
                    }
                )).child(Input::new(options).h(px(36.)));
            }
        }
        let deleting = matches!(
            session.edit,
            Edit::DeleteTable | Edit::DeleteRow(_) | Edit::DeleteColumn(_)
        );
        let mut actions = row().gap_1().justify_end();
        if let Edit::Column {
            id: Some(column), ..
        } = &session.edit
            && table.columns.len() > 1
        {
            let (id, column) = (session.media_id.clone(), column.clone());
            actions = actions.child(
                btn_plain(
                    cx,
                    "delete-column",
                    self.t("Usuń kolumnę", "Delete column"),
                    move |s, w, cx| {
                        s.start_table_edit(&id, Edit::DeleteColumn(column.clone()), w, cx)
                    },
                )
                .text_color(c.dim),
            );
        }
        panel = panel.child(
            actions.child(
                btn(
                    cx,
                    "save",
                    if deleting {
                        self.t("Usuń", "Delete")
                    } else {
                        self.t("Gotowe", "Done")
                    },
                    |s, w, cx| s.save_table_edit(w, cx),
                )
                .bg(c.peach)
                .text_color(c.red),
            ),
        );
        panel.when_some(session.error, |panel, error| {
            panel.child(div().text_color(c.red).child(error))
        })
    }

    fn table_cell(&self, column: &Column, value: &str) -> Div {
        let c = self.colors();
        let content = match (column.kind, value) {
            (Kind::Checkbox, value) => div()
                .text_color(if value == "true" { c.red } else { c.dim })
                .child(
                    icon(if value == "true" {
                        I::SquareCheck
                    } else {
                        I::Square
                    })
                    .size(px(15.)),
                ),
            (Kind::Rating, value) => {
                let rating = value.parse().unwrap_or_default();
                row()
                    .gap_1()
                    .children((1..=5).map(|star| rating_icon(star, rating, c)))
                    .when(!value.is_empty(), |row| {
                        row.child(div().text_xs().text_color(c.dim).child(value.to_owned()))
                    })
            }
            (_, "") => div().text_color(c.dim.opacity(0.55)).child("—"),
            (kind @ (Kind::Select | Kind::Status), value) => choice_label(
                value.to_owned(),
                kind,
                column.options.iter().position(|label| label == value),
                c,
            ),
            _ => div().min_w_0().truncate().child(value.to_owned()),
        };
        cell_frame(column.kind, c).child(content)
    }

    pub fn table_widget(
        &self,
        media: &Media,
        frozen: bool,
        view: &Entity<ViewState>,
        expanded: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let id = &media.id;
        let mut widget = col()
            .id(format!("table-{id}"))
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .overflow_hidden()
            .text_size(px(13.));
        let Some(table) = read(media) else {
            return widget.child(div().p_2().child(media.title.clone()));
        };
        let view_state = view.read(cx);
        let query = if expanded {
            self.full_table
                .as_ref()
                .map(|full| {
                    notatnik_core::note_widgets::search_key(full.filter.read(cx).value().trim())
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        let rows: Vec<_> = table
            .rows
            .iter()
            .filter(|row| {
                query.is_empty()
                    || row.cells.values().any(|value| {
                        notatnik_core::note_widgets::match_rank(value, &query).is_some()
                    })
            })
            .collect();
        let last = rows.len().saturating_sub(1) / PAGE_SIZE;
        let page = view_state.page.min(last);
        let scroll = view_state.scroll.clone();
        let title = row()
            .gap_2()
            .min_w_0()
            .child(icon(I::Table).size(px(15.)))
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(media.title.clone()),
            );
        let mut bar = row()
            .h(px(if expanded { 52. } else { 42. }))
            .gap_1()
            .px_1()
            .bg(c.paper)
            .border_b_1()
            .border_color(c.line);
        if frozen {
            bar = bar.child(title.px_2());
        } else {
            let (rename, value) = (id.clone(), media.title.clone());
            let add = id.clone();
            let remove = id.clone();
            bar = bar
                .child(
                    tip_btn_plain(
                        cx,
                        "rename",
                        title,
                        self.t("Zmień nazwę tabeli", "Rename table"),
                        move |s, w, cx| {
                            let field =
                                input(&value, s.t("Nazwa tabeli", "Table name"), false, w, cx);
                            s.start_table_edit(&rename, Edit::Title(field), w, cx);
                        },
                    )
                    .min_w_0()
                    .flex_shrink(1.)
                    .hover(|bar| bar.bg(c.wash)),
                )
                .child(space())
                .when(table.columns.len() < MAX_COLUMNS, |bar| {
                    bar.child(
                        tip_btn_plain(
                            cx,
                            "add-column",
                            icon(I::Plus).size(px(15.)),
                            self.t("Dodaj kolumnę", "Add column"),
                            move |s, w, cx| {
                                let title =
                                    input("", s.t("Nazwa kolumny", "Column name"), false, w, cx);
                                let options = input("", s.t("Opcje", "Options"), false, w, cx);
                                s.start_table_edit(
                                    &add,
                                    Edit::Column {
                                        id: None,
                                        title,
                                        kind: Kind::Text,
                                        options,
                                    },
                                    w,
                                    cx,
                                );
                            },
                        )
                        .size(px(31.))
                        .px_0()
                        .text_color(c.dim)
                        .hover(|button| button.bg(c.wash)),
                    )
                })
                .child(
                    tip_btn_plain(
                        cx,
                        "delete-table",
                        icon(I::Trash).size(px(15.)),
                        self.t("Usuń tabelę", "Delete table"),
                        move |s, w, cx| s.start_table_edit(&remove, Edit::DeleteTable, w, cx),
                    )
                    .size(px(31.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|button| button.bg(c.wash)),
                );
        }
        if !expanded {
            let id = id.clone();
            bar = bar.child(
                tip_btn_plain(
                    cx,
                    "expand",
                    icon(I::Maximize),
                    self.t("Otwórz pełną tabelę", "Open full table"),
                    move |s, w, cx| s.open_full_table(id.clone(), w, cx),
                )
                .size(px(32.))
                .px_0()
                .text_color(c.dim),
            );
        }
        let count = if query.is_empty() {
            table.rows.len().to_string()
        } else {
            format!("{} / {}", rows.len(), table.rows.len())
        };
        widget = widget
            .when(expanded, |widget| widget.flex_1().min_h_0())
            .child(
                bar.child(
                    div()
                        .px_2()
                        .text_xs()
                        .text_color(c.dim)
                        .child(format!("{} · {count}", self.t("Wiersze", "Rows"))),
                ),
            );
        if !frozen
            && let Some(session) = self.table_edit.as_ref().filter(|edit| edit.media_id == *id)
            && !matches!(session.edit, Edit::Cell(..))
        {
            widget = widget.child(self.table_editor(session, &table, cx));
        }
        if let Some(Session {
            media_id,
            edit: Edit::Cell(..),
            error: Some(error),
            ..
        }) = &self.table_edit
            && media_id == id
        {
            widget = widget.child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(c.red)
                    .child(*error),
            );
        }
        let has_row_actions = !frozen && !table.rows.is_empty();
        let header = row()
            .bg(c.wash)
            .children(table.columns.iter().map(|column| {
                let content = row()
                    .gap_1()
                    .min_w_0()
                    .child(icon(kind_icon(column.kind)).size(px(13.)))
                    .child(div().truncate().child(column.title.clone()));
                cell_frame(column.kind, c)
                    .text_color(c.dim)
                    .child(if frozen {
                        content.into_any_element()
                    } else {
                        let (id, column) = (id.clone(), column.clone());
                        tip_btn_plain(
                            cx,
                            format!("column-{}", column.id),
                            content,
                            self.t("Ustawienia kolumny", "Column settings"),
                            move |s, w, cx| {
                                let title = input(
                                    &column.title,
                                    s.t("Nazwa kolumny", "Column name"),
                                    false,
                                    w,
                                    cx,
                                );
                                let options = input(
                                    &column.options.join(", "),
                                    s.t("Opcje", "Options"),
                                    false,
                                    w,
                                    cx,
                                );
                                s.start_table_edit(
                                    &id,
                                    Edit::Column {
                                        id: Some(column.id.clone()),
                                        title,
                                        kind: column.kind,
                                        options,
                                    },
                                    w,
                                    cx,
                                );
                            },
                        )
                        .w_full()
                        .min_w_0()
                        .px_0()
                        .justify_start()
                        .into_any_element()
                    })
            }))
            .when(has_row_actions, |row| {
                row.child(
                    div()
                        .w(px(ROW_ACTION_WIDTH))
                        .h(px(34.))
                        .border_b_1()
                        .border_color(c.line),
                )
            });
        let grid_width = table
            .columns
            .iter()
            .map(|column| column_width(column.kind))
            .sum::<f32>()
            + if has_row_actions {
                ROW_ACTION_WIDTH
            } else {
                0.
            };
        let mut grid = col()
            .flex_none()
            .w(px(grid_width))
            .min_w_full()
            .child(header);
        let (start, size) = if expanded {
            (page * PAGE_SIZE, PAGE_SIZE)
        } else {
            (rows.len().saturating_sub(PREVIEW_ROWS), PREVIEW_ROWS)
        };
        for item in rows.iter().skip(start).take(size) {
            let mut cells = Vec::with_capacity(table.columns.len());
            for column in &table.columns {
                let value = item.cells.get(&column.id).map_or("", String::as_str);
                let cell = self.table_cell(column, value);
                if frozen {
                    cells.push(cell.into_any_element());
                    continue;
                }
                let (id, row_id, column_id, kind) =
                    (id.clone(), item.id.clone(), column.id.clone(), column.kind);
                let cell_id = format!("cell-{id}-{row_id}-{column_id}");
                if kind == Kind::Text
                    && let Some(Session {
                        media_id,
                        edit: Edit::Cell(row, col, field),
                        ..
                    }) = &self.table_edit
                    && media_id == &id
                    && row == &row_id
                    && col == &column_id
                {
                    cells.push(
                        cell_frame(kind, c)
                            .bg(c.peach)
                            .px_0()
                            .child(Input::new(field).h(px(31.)).w_full().appearance(false))
                            .into_any_element(),
                    );
                    continue;
                }
                let change = move |s: &mut Self, next: String, cx: &mut Cx| {
                    s.change_table_cell(&id, &row_id, &column_id, next, cx)
                };
                let cell = match kind {
                    Kind::Select | Kind::Status => cell_frame(kind, c)
                        .child(self.table_choices(cell_id, column, value, "—", change, cx))
                        .into_any_element(),
                    Kind::Date => cell_frame(kind, c)
                        .child(self.table_date(cell_id, value, "—", change, w, cx))
                        .into_any_element(),
                    Kind::Rating => cell_frame(kind, c)
                        .id(cell_id)
                        .child(self.table_rating(value, change, cx))
                        .into_any_element(),
                    Kind::Checkbox => {
                        let next = if value == "true" { "" } else { "true" };
                        cell.id(cell_id)
                            .cursor_pointer()
                            .hover(|cell| cell.bg(c.wash))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                change(s, next.to_owned(), cx);
                            }))
                            .into_any_element()
                    }
                    Kind::Text => {
                        let (id, row_id, column_id, value) = (
                            media.id.clone(),
                            item.id.clone(),
                            column.id.clone(),
                            value.to_owned(),
                        );
                        cell.id(cell_id)
                            .cursor_text()
                            .hover(|cell| cell.bg(c.wash))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                if s.busy != Some(Effect::Save) {
                                    let field = input(&value, "", false, w, cx);
                                    s.start_table_edit(
                                        &id,
                                        Edit::Cell(row_id.clone(), column_id.clone(), field),
                                        w,
                                        cx,
                                    );
                                }
                            }))
                            .into_any_element()
                    }
                };
                cells.push(cell);
            }
            grid = grid.child(row().children(cells).when(has_row_actions, |line| {
                let (id, row_id) = (id.clone(), item.id.clone());
                line.child(
                    div()
                        .w(px(ROW_ACTION_WIDTH))
                        .h(px(34.))
                        .border_b_1()
                        .border_color(c.line)
                        .child(
                            tip_btn_plain(
                                cx,
                                format!("remove-row-{row_id}"),
                                icon(I::X).size(px(12.)),
                                self.t("Usuń wiersz", "Delete row"),
                                move |s, w, cx| {
                                    s.start_table_edit(&id, Edit::DeleteRow(row_id.clone()), w, cx)
                                },
                            )
                            .size(px(32.))
                            .px_0()
                            .text_color(c.dim)
                            .hover(|button| button.bg(c.wash)),
                        ),
                )
            }));
        }
        widget = widget.child(
            div()
                .relative()
                .min_w_0()
                .when(expanded, |grid| grid.flex_1().min_h_0())
                .child(
                    div()
                        .id("table-grid")
                        .w_full()
                        .when(expanded, |grid| grid.size_full().overflow_scroll())
                        .when(!expanded, |grid| grid.overflow_x_scroll())
                        .track_scroll(&scroll)
                        .child(grid),
                )
                .child(Scrollbar::horizontal(&scroll))
                .when(expanded, |grid| grid.child(Scrollbar::vertical(&scroll))),
        );
        if rows.is_empty() {
            widget = widget.child(div().px_3().py_2().text_color(c.dim).child(
                if query.is_empty() {
                    self.t("Brak wierszy", "No rows yet")
                } else {
                    self.t("Brak wyników", "No matches")
                },
            ));
        }
        if !frozen || last > 0 {
            let id = id.clone();
            let count = table.rows.len();
            let view_for_add = view.clone();
            let mut footer = row()
                .min_h(px(35.))
                .px_1()
                .gap_1()
                .when(!frozen && count < MAX_ROWS, |footer| {
                    footer.child(
                        btn_plain(
                            cx,
                            "add-row",
                            ui::label(I::Plus, self.t("Nowy wiersz", "New row")),
                            move |s, w, cx| {
                                if !s.commit_active_table_cell(w, cx) {
                                    return;
                                }
                                if s.update_table(
                                    &id,
                                    |table| {
                                        if table.rows.len() < MAX_ROWS {
                                            table.rows.push(Row {
                                                id: table_id(),
                                                cells: Default::default(),
                                            });
                                        }
                                    },
                                    cx,
                                ) {
                                    view_for_add.update(cx, |state, cx| {
                                        state.page = count / PAGE_SIZE;
                                        cx.notify();
                                    });
                                }
                            },
                        )
                        .text_color(c.dim)
                        .hover(|button| button.bg(c.wash)),
                    )
                })
                .child(space());
            if !expanded && count > PREVIEW_ROWS {
                let id = media.id.clone();
                footer = footer.child(
                    btn_plain(
                        cx,
                        "all-rows",
                        self.t("Wszystkie wiersze", "All rows"),
                        move |s, w, cx| s.open_full_table(id.clone(), w, cx),
                    )
                    .text_color(c.red)
                    .hover(|b| b.bg(c.peach)),
                );
            }
            if expanded && last > 0 {
                for (target, icon_name, label) in [
                    (
                        page.checked_sub(1),
                        I::ChevronLeft,
                        self.t("Poprzednie wiersze", "Previous rows"),
                    ),
                    (
                        (page < last).then_some(page + 1),
                        I::ChevronRight,
                        self.t("Następne wiersze", "Next rows"),
                    ),
                ] {
                    if let Some(target) = target {
                        let view = view.clone();
                        footer = footer.child(
                            tip_btn_plain(cx, label, icon(icon_name), label, move |s, w, cx| {
                                if !s.commit_active_table_cell(w, cx) {
                                    return;
                                }
                                view.update(cx, |state, cx| {
                                    state.page = target;
                                    cx.notify();
                                });
                            })
                            .px_1(),
                        );
                    }
                    if icon_name == I::ChevronLeft {
                        footer = footer.child(div().text_xs().text_color(c.dim).child(format!(
                            "{} / {}",
                            page + 1,
                            last + 1
                        )));
                    }
                }
            }
            widget = widget.child(footer);
        }
        widget
    }

    pub fn table_preview(&self, media: &Media, note: &Note, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let (id, note_id) = (media.id.clone(), note.id.clone());
        col()
            .id(format!("table-preview-{id}"))
            .w_full()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(c.line)
            .cursor_pointer()
            .hover(|card| card.bg(c.wash))
            .text_size(px(13.))
            .child(
                row()
                    .p_2()
                    .gap_2()
                    .child(icon(I::Table))
                    .child(div().truncate().child(media.title.clone())),
            )
            .when_some(read(media), |card, table| {
                card.child(
                    row()
                        .bg(c.wash)
                        .children(table.columns.iter().map(|column| {
                            cell_frame(column.kind, c)
                                .text_color(c.dim)
                                .child(icon(kind_icon(column.kind)).size(px(13.)))
                                .child(div().truncate().child(column.title.clone()))
                        })),
                )
                .children(table.rows.iter().take(2).map(|row_data| {
                    row().children(table.columns.iter().map(|column| {
                        self.table_cell(
                            column,
                            row_data.cells.get(&column.id).map_or("", String::as_str),
                        )
                    }))
                }))
            })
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
