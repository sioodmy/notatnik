use crate::*;
use gpui_component::{
    button::{Button as MenuButton, ButtonVariants},
    calendar::Date,
    date_picker::{DatePicker, DatePickerEvent, DatePickerState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::Scrollbar,
};
use notatnik_core::note_table::{
    Column, Kind, MAX_BYTES, MAX_COLUMNS, MAX_ROWS, Row, Summary, Table, valid_label,
};
use uuid::Uuid;

const PAGE_SIZE: usize = 18;
const PREVIEW_ROWS: usize = 6;
const MIN_COLUMN_WIDTH: f32 = 150.;
const ROW_ACTION_WIDTH: f32 = 34.;

actions!(note_table, [NextCell, PreviousCell]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextCell, Some("NoteTable")),
        KeyBinding::new("shift-tab", PreviousCell, Some("NoteTable")),
    ]);
}

pub struct ViewState {
    scroll: ScrollHandle,
    page: usize,
    focus: FocusHandle,
    selected: Option<(String, String)>,
    reveal: bool,
}

impl ViewState {
    pub fn new(cx: &App) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            page: 0,
            focus: cx.focus_handle().tab_stop(true),
            selected: None,
            reveal: false,
        }
    }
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
        summary: Option<Summary>,
    },
    Cell {
        row: String,
        column: String,
        kind: Kind,
        field: Field,
        grid_focus: FocusHandle,
    },
    DeleteRow(String),
    DeleteColumn(String),
    DeleteTable,
}

impl Edit {
    fn field(&self) -> Option<&Field> {
        match self {
            Self::Title(field) | Self::Cell { field, .. } => Some(field),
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

fn matching_rows<'a>(table: &'a Table, query: &str) -> Vec<&'a Row> {
    table
        .rows
        .iter()
        .filter(|row| {
            query.is_empty()
                || row
                    .cells
                    .values()
                    .any(|value| notatnik_core::note_widgets::match_rank(value, query).is_some())
        })
        .collect()
}

pub(crate) fn kind_icon(kind: Kind) -> I {
    match kind {
        Kind::Text => I::Type,
        Kind::Select => I::List,
        Kind::Status => I::CircleDot,
        Kind::Date => I::CalendarDays,
        Kind::Checkbox => I::SquareCheck,
        Kind::Rating => I::Star,
        Kind::Number => I::Hash,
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
                summary: None,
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
            Kind::Number => self.t("Liczba", "Number"),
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
            self.refresh_query_results(cx);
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
        let blur = if let Edit::Cell {
            row,
            column,
            kind,
            field,
            ..
        } = &edit
        {
            let (id, row, column, field) =
                (id.to_owned(), row.clone(), column.clone(), field.clone());
            let (kind, focus) = (*kind, field.read(cx).focus_handle(cx));
            Some(cx.on_focus_out(&focus, w, move |s, _, _, cx| {
                let active = s
                    .table_edit
                    .as_ref()
                    .and_then(|session| session.edit.field());
                if active != Some(&field) {
                    return;
                }
                let value = field.read(cx).value().to_string();
                match s.save_table_cell(&id, &row, &column, kind, &value, cx) {
                    Ok(()) => s.table_edit = None,
                    Err(error) => {
                        if let Some(session) = &mut s.table_edit {
                            session.error = Some(error);
                        }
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
        let edited = self.table_edit.take();
        if let Some(Session {
            edit: Edit::Cell { grid_focus, .. },
            ..
        }) = edited
        {
            grid_focus.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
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
                summary,
            } => {
                let column = column.clone();
                let summary = summary.filter(|_| kind.supports_summary());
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
                    summary,
                };
                if !next.valid() || (next.kind == Kind::Select && next.options.is_empty()) {
                    Err(invalid)
                } else {
                    let is_number = next.kind == Kind::Number;
                    let mut applied = false;
                    let saved = self.update_table(
                        &id,
                        |table| {
                            let column_id = next.id.clone();
                            if column.is_some() {
                                applied = table.replace_column(next);
                            } else if table.columns.len() < MAX_COLUMNS {
                                table.columns.push(next);
                                applied = true;
                            }
                            if applied {
                                table.set_summary(&column_id, summary);
                            }
                        },
                        cx,
                    );
                    if !applied && is_number {
                        Err(self.t(
                            "Wszystkie wpisy w tej kolumnie muszą być liczbami.",
                            "All entries in this column must be numbers.",
                        ))
                    } else {
                        (saved && applied).then_some(()).ok_or(invalid)
                    }
                }
            }
            Edit::Cell {
                row,
                column,
                kind,
                field,
                ..
            } => {
                let (row, column, kind) = (row.clone(), column.clone(), *kind);
                let value = field.read(cx).value().to_string();
                self.save_table_cell(&id, &row, &column, kind, &value, cx)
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

    fn save_table_cell(
        &mut self,
        id: &str,
        row: &str,
        column: &str,
        kind: Kind,
        input: &str,
        cx: &mut Cx,
    ) -> Result<(), &'static str> {
        let value = kind.normalize_input(input);
        if !value.is_empty() && !kind.accepts(&value) {
            return Err(if kind == Kind::Number {
                self.t(
                    "Wpisz poprawną liczbę, np. -12,5.",
                    "Enter a valid number, e.g. -12.5.",
                )
            } else {
                self.t(
                    "Komórka mieści do 500 znaków.",
                    "A cell can hold up to 500 characters.",
                )
            });
        }
        let mut found = false;
        let saved = self.update_table(
            id,
            |table| {
                found = table
                    .columns
                    .iter()
                    .any(|item| item.id == column && item.kind == kind)
                    && table.rows.iter().any(|item| item.id == row);
                if found {
                    table.set_cell(row, column, value.into_owned());
                }
            },
            cx,
        );
        (found && saved).then_some(()).ok_or_else(|| {
            self.t(
                "Sprawdź wartość i rozmiar tabeli.",
                "Check the value and table size.",
            )
        })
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
        let view = cx.new(|cx| ViewState::new(cx));
        let search_view = view.clone();
        cx.subscribe(&filter, move |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                search_view.update(cx, |view, _| {
                    view.page = 0;
                    view.selected = None;
                });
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
            .is_some_and(|session| matches!(session.edit, Edit::Cell { .. }))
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
            Edit::Cell { .. } => self.t("Edytuj komórkę", "Edit cell"),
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
            id,
            kind,
            options,
            summary,
            ..
        } = &session.edit
        {
            let has_cells = id
                .as_ref()
                .is_some_and(|id| table.rows.iter().any(|row| row.cells.contains_key(id)));
            let original_kind = id
                .as_ref()
                .and_then(|id| table.columns.iter().find(|column| &column.id == id))
                .map(|column| column.kind);
            let text_or_number = original_kind.is_some_and(Kind::is_text_or_number);
            if !has_cells || text_or_number {
                panel = panel.child(
                    row().flex_wrap().gap_1().children(
                        [
                            Kind::Text,
                            Kind::Select,
                            Kind::Status,
                            Kind::Date,
                            Kind::Checkbox,
                            Kind::Rating,
                            Kind::Number,
                        ]
                        .into_iter()
                        .filter(|target| !has_cells || target.is_text_or_number())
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
            if kind.supports_summary() {
                let view = cx.weak_entity();
                let selected = *summary;
                let none = self.t("Bez podsumowania", "No summary");
                let choices =
                    Summary::ALL.map(|summary| (Some(summary), self.summary_label(summary, false)));
                panel = panel.child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.dim)
                                .child(self.t("Podsumowanie", "Summary")),
                        )
                        .child(
                            MenuButton::new("column-summary")
                                .ghost()
                                .label(
                                    selected
                                        .map_or(none, |summary| self.summary_label(summary, false)),
                                )
                                .icon(icon(I::ChevronDown).size(px(12.)))
                                .dropdown_menu(move |mut menu, _, _| {
                                    for (choice, label) in choices.into_iter().chain([(None, none)])
                                    {
                                        let view = view.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(label)
                                                .checked(selected == choice)
                                                .on_click(move |_, _, cx| {
                                                    let _ = view.update(cx, |s, cx| {
                                                        if let Some(Session {
                                                            edit: Edit::Column { summary, .. },
                                                            ..
                                                        }) = &mut s.table_edit
                                                        {
                                                            *summary = choice;
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                }),
                        ),
                );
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

    fn table_input_display(&self, kind: Kind, value: &str) -> String {
        if kind == Kind::Number && self.db.settings.language == "pl" {
            value.replace('.', ",")
        } else {
            value.to_owned()
        }
    }

    fn edit_grid_input(
        &mut self,
        id: &str,
        row: &str,
        column: &str,
        kind: Kind,
        value: &str,
        focus: &FocusHandle,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let field = input(&self.table_input_display(kind, value), "", false, w, cx);
        self.start_table_edit(
            id,
            Edit::Cell {
                row: row.to_owned(),
                column: column.to_owned(),
                kind,
                field,
                grid_focus: focus.clone(),
            },
            w,
            cx,
        );
    }

    fn table_filter(&self, expanded: bool, cx: &App) -> String {
        if !expanded {
            return String::new();
        }
        self.full_table
            .as_ref()
            .map(|full| {
                notatnik_core::note_widgets::search_key(full.filter.read(cx).value().trim())
            })
            .unwrap_or_default()
    }

    fn grid_key(
        &mut self,
        id: &str,
        view: &Entity<ViewState>,
        expanded: bool,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> bool {
        let state = view.read(cx);
        let focus = state.focus.clone();
        let input_focused = self.table_edit.as_ref().is_some_and(|session| {
            session.media_id == id
                && matches!(&session.edit, Edit::Cell { field, .. }
                if field.read(cx).focus_handle(cx).is_focused(w))
        });
        if !focus.is_focused(w) && !(input_focused && key == "tab") {
            return false;
        }
        let Some(table) = self.table_media(id).and_then(read) else {
            return false;
        };
        let matching = matching_rows(&table, &self.table_filter(expanded, cx));
        let page = state.page.min(matching.len().saturating_sub(1) / PAGE_SIZE);
        let first = if expanded {
            page * PAGE_SIZE
        } else {
            matching.len().saturating_sub(PREVIEW_ROWS)
        };
        let rows = if expanded {
            matching.as_slice()
        } else {
            &matching[first..]
        };
        let current = state.selected.as_ref().and_then(|(row, col)| {
            Some((
                rows.iter().position(|item| item.id == *row)?,
                table.columns.iter().position(|item| item.id == *col)?,
            ))
        });
        if rows.is_empty() {
            return false;
        }
        let columns = table.columns.len();
        let (r, c) = current.unwrap_or((if expanded { first } else { 0 }, 0));
        let next = match key {
            "tab" => {
                let index = r * columns + c;
                let next = if shift {
                    index.checked_sub(1)
                } else {
                    (index + 1 < rows.len() * columns).then_some(index + 1)
                };
                if !self.commit_active_table_cell(w, cx) {
                    return true;
                }
                let Some(next) = next else {
                    if shift {
                        w.focus_prev(cx);
                    } else {
                        w.focus_next(cx);
                    }
                    return true;
                };
                (next / columns, next % columns)
            }
            "left" => (r, c.saturating_sub(1)),
            "right" => (r, (c + 1).min(columns - 1)),
            "up" => (r.saturating_sub(1), c),
            "down" => ((r + 1).min(rows.len() - 1), c),
            "enter" | "f2" | "space" | " "
                if self.busy.is_none()
                    && self.draft.as_ref().is_some_and(|draft| !draft.read_only) =>
            {
                let (row, column) = (rows[r], &table.columns[c]);
                let value = row.cells.get(&column.id).map_or("", String::as_str);
                match column.kind {
                    Kind::Text | Kind::Number if !matches!(key, "space" | " ") => {
                        view.update(cx, |state, cx| {
                            state.selected = Some((row.id.clone(), column.id.clone()));
                            cx.notify();
                        });
                        self.edit_grid_input(
                            id,
                            &row.id,
                            &column.id,
                            column.kind,
                            value,
                            &focus,
                            w,
                            cx,
                        );
                    }
                    Kind::Checkbox => self.change_table_cell(
                        id,
                        &row.id,
                        &column.id,
                        if value == "true" {
                            String::new()
                        } else {
                            "true".into()
                        },
                        cx,
                    ),
                    _ => return false,
                }
                return true;
            }
            _ => return false,
        };
        let (row, col) = next;
        view.update(cx, |state, cx| {
            state.selected = Some((rows[row].id.clone(), table.columns[col].id.clone()));
            state.reveal = true;
            if expanded {
                state.page = row / PAGE_SIZE;
            }
            cx.notify();
        });
        focus.focus(w, cx);
        true
    }

    fn grid_cell(
        &self,
        kind: Kind,
        row: &str,
        column: &str,
        view: &Entity<ViewState>,
        selected: bool,
        editing: bool,
        cx: &Cx,
    ) -> Div {
        let colors = self.colors();
        let state = view.read(cx);
        let reveal = selected && state.reveal;
        let editing_cell = editing;
        let cursor = (row.to_owned(), column.to_owned());
        let target_view = view.clone();
        let reveal_view = view.clone();
        let focus = state.focus.clone();
        cell_frame(kind, colors)
            .when(selected, |cell| cell.bg(colors.peach))
            .capture_any_mouse_down(move |event, w, cx| {
                if event.button != MouseButton::Left || editing_cell {
                    return;
                }
                target_view.update(cx, |state, cx| {
                    state.selected = Some(cursor.clone());
                    state.reveal = false;
                    cx.notify();
                });
                if !matches!(kind, Kind::Select | Kind::Status | Kind::Date) {
                    focus.focus(w, cx);
                }
            })
            .when(reveal, |cell| {
                cell.on_children_prepainted(move |children, w, cx| {
                    let Some(bounds) = children.first().copied() else {
                        return;
                    };
                    let state = reveal_view.read(cx);
                    let viewport = state.scroll.bounds();
                    if !state.reveal
                        || viewport.size.width <= px(0.)
                        || viewport.size.height <= px(0.)
                    {
                        return;
                    }
                    let adjust = |start, end, view_start, view_end| {
                        if start < view_start {
                            view_start - start
                        } else if end > view_end {
                            view_end - end
                        } else {
                            px(0.)
                        }
                    };
                    let dx = adjust(
                        bounds.left(),
                        bounds.right(),
                        viewport.left(),
                        viewport.right(),
                    );
                    let dy = adjust(
                        bounds.top(),
                        bounds.bottom(),
                        viewport.top(),
                        viewport.bottom(),
                    );
                    let scroll = state.scroll.clone();
                    if dx != px(0.) || dy != px(0.) {
                        scroll.set_offset(scroll.offset() + point(dx, dy));
                        w.request_animation_frame();
                    }
                    reveal_view.update(cx, |state, _| {
                        state.reveal = false;
                    });
                })
            })
    }

    fn table_cell(&self, column: &Column, value: &str) -> Div {
        cell_frame(column.kind, self.colors()).child(self.cell_content(column, value))
    }

    fn cell_content(&self, column: &Column, value: &str) -> Div {
        let c = self.colors();
        match (column.kind, value) {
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
            (Kind::Number, value) => div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_right()
                .child(self.table_input_display(Kind::Number, value)),
            _ => div().min_w_0().truncate().child(value.to_owned()),
        }
    }

    pub(crate) fn summary_label(&self, summary: Summary, filtered: bool) -> &'static str {
        match (summary, filtered) {
            (Summary::Sum, false) => self.t("Suma", "Sum"),
            (Summary::Sum, true) => self.t("Suma wyników", "Sum of matches"),
            (Summary::Average, false) => self.t("Średnia", "Average"),
            (Summary::Average, true) => self.t("Średnia wyników", "Average of matches"),
            (Summary::Min, false) => self.t("Minimum", "Minimum"),
            (Summary::Min, true) => self.t("Minimum wyników", "Minimum of matches"),
            (Summary::Max, false) => self.t("Maksimum", "Maximum"),
            (Summary::Max, true) => self.t("Maksimum wyników", "Maximum of matches"),
            (Summary::Count, false) => self.t("Liczba wpisów", "Count"),
            (Summary::Count, true) => self.t("Wpisy w wynikach", "Filled matches"),
        }
    }

    fn summary_row(
        &self,
        table: &Table,
        rows: &[&Row],
        filtered: bool,
        has_row_actions: bool,
    ) -> Option<Div> {
        let c = self.colors();
        let results: Vec<_> = table
            .columns
            .iter()
            .map(|column| {
                let summary = column.summary?;
                let value = summary.calculate(column, rows.iter().copied())?;
                if summary == Summary::Count && value == "0" {
                    return None;
                }
                Some((
                    self.summary_label(summary, filtered),
                    self.table_input_display(Kind::Number, &value),
                ))
            })
            .collect();
        if results.iter().all(Option::is_none) {
            return None;
        }
        let cells = table.columns.iter().zip(results).map(|(column, result)| {
            cell_frame(column.kind, c)
                .border_color(transparent_black())
                .gap_2()
                .justify_end()
                .when_some(result, |cell, (label, value)| {
                    cell.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(c.dim)
                            .child(label),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                })
        });
        Some(
            row()
                .border_t_1()
                .border_color(c.line)
                .children(cells)
                .when(has_row_actions, |row| {
                    row.child(div().w(px(ROW_ACTION_WIDTH)))
                }),
        )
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
        let query = self.table_filter(expanded, cx);
        let rows = matching_rows(&table, &query);
        let last = rows.len().saturating_sub(1) / PAGE_SIZE;
        let page = view_state.page.min(last);
        let scroll = view_state.scroll.clone();
        let grid_focus = view_state.focus.clone();
        let grid_selected = view_state.selected.clone();
        let grid_focused = grid_focus.contains_focused(w, cx);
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
                                        summary: None,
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
            && !matches!(session.edit, Edit::Cell { .. })
        {
            widget = widget.child(self.table_editor(session, &table, cx));
        }
        if let Some(Session {
            media_id,
            edit: Edit::Cell { .. },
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
                                        summary: column.summary,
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
        let visible = &rows[start..(start + size).min(rows.len())];
        let pinned = grid_selected.as_ref().filter(|(row, col)| {
            visible.iter().any(|item| item.id == *row)
                && table.columns.iter().any(|column| column.id == *col)
        });
        for (row_index, item) in visible.iter().enumerate() {
            let mut cells = Vec::with_capacity(table.columns.len());
            for (col_index, column) in table.columns.iter().enumerate() {
                let value = item.cells.get(&column.id).map_or("", String::as_str);
                let (id, row_id, column_id, kind) =
                    (id.clone(), item.id.clone(), column.id.clone(), column.kind);
                let cell_id = format!("cell-{id}-{row_id}-{column_id}");
                let active_input =
                    self.table_edit
                        .as_ref()
                        .and_then(|session| match &session.edit {
                            Edit::Cell {
                                row, column, field, ..
                            } if !frozen
                                && session.media_id == id
                                && row == &row_id
                                && column == &column_id =>
                            {
                                Some(field.clone())
                            }
                            _ => None,
                        });
                let selected = grid_focused
                    && pinned.map_or(row_index == 0 && col_index == 0, |(r, c)| {
                        r == &row_id && c == &column_id
                    });
                let frame = self.grid_cell(
                    kind,
                    &row_id,
                    &column_id,
                    view,
                    selected,
                    active_input.is_some(),
                    cx,
                );
                if frozen {
                    cells.push(
                        frame
                            .child(self.cell_content(column, value))
                            .into_any_element(),
                    );
                    continue;
                }
                if let Some(field) = active_input {
                    cells.push(
                        frame
                            .bg(c.peach)
                            .child(
                                Input::new(&field)
                                    .h(px(31.))
                                    .w_full()
                                    .min_w_0()
                                    .px_0()
                                    .appearance(false),
                            )
                            .into_any_element(),
                    );
                    continue;
                }
                let change = move |s: &mut Self, next: String, cx: &mut Cx| {
                    s.change_table_cell(&id, &row_id, &column_id, next, cx)
                };
                let cell = match kind {
                    Kind::Select | Kind::Status => frame
                        .child(self.table_choices(cell_id, column, value, "—", change, cx))
                        .into_any_element(),
                    Kind::Date => frame
                        .child(self.table_date(cell_id, value, "—", change, w, cx))
                        .into_any_element(),
                    Kind::Rating => frame
                        .id(cell_id)
                        .child(self.table_rating(value, change, cx))
                        .into_any_element(),
                    Kind::Checkbox => {
                        let next = if value == "true" { "" } else { "true" };
                        frame
                            .child(self.cell_content(column, value))
                            .id(cell_id)
                            .cursor_pointer()
                            .hover(|cell| cell.bg(c.wash))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                change(s, next.to_owned(), cx);
                            }))
                            .into_any_element()
                    }
                    Kind::Text | Kind::Number => {
                        let (id, row_id, column_id, value) = (
                            media.id.clone(),
                            item.id.clone(),
                            column.id.clone(),
                            value.to_owned(),
                        );
                        let focus = grid_focus.clone();
                        frame
                            .child(self.cell_content(column, &value))
                            .id(cell_id)
                            .cursor_text()
                            .hover(|cell| cell.bg(c.wash))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                if s.busy != Some(Effect::Save) {
                                    s.edit_grid_input(
                                        &id, &row_id, &column_id, kind, &value, &focus, w, cx,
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
        if rows.is_empty() {
            grid = grid.child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(c.dim)
                    .child(if query.is_empty() {
                        self.t("Brak wierszy", "No rows yet")
                    } else {
                        self.t("Brak wyników", "No matches")
                    }),
            );
        }
        let count = table.rows.len();
        if !frozen && count < MAX_ROWS {
            let id = id.clone();
            let view = view.clone();
            grid = grid.child(
                row().min_h(px(35.)).px_1().child(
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
                                view.update(cx, |state, cx| {
                                    state.page = count / PAGE_SIZE;
                                    cx.notify();
                                });
                            }
                        },
                    )
                    .text_color(c.dim)
                    .hover(|button| button.bg(c.wash)),
                ),
            );
        }
        if let Some(summary) = self.summary_row(&table, &rows, !query.is_empty(), has_row_actions) {
            grid = grid.child(summary);
        }
        let keyboard_view = view.clone();
        let keyboard_id = id.clone();
        let forward_view = view.clone();
        let forward_id = id.clone();
        let backward_view = view.clone();
        let backward_id = id.clone();
        widget = widget.child(
            div()
                .relative()
                .min_w_0()
                .when(expanded, |grid| grid.flex_1().min_h_0())
                .child(
                    div()
                        .id("table-grid")
                        .track_focus(&grid_focus)
                        .key_context("NoteTable")
                        .on_action(cx.listener(move |s, _: &NextCell, w, cx| {
                            if !s.grid_key(
                                &forward_id,
                                &forward_view,
                                expanded,
                                "tab",
                                false,
                                w,
                                cx,
                            ) {
                                cx.propagate();
                            }
                        }))
                        .on_action(cx.listener(move |s, _: &PreviousCell, w, cx| {
                            if !s.grid_key(
                                &backward_id,
                                &backward_view,
                                expanded,
                                "tab",
                                true,
                                w,
                                cx,
                            ) {
                                cx.propagate();
                            }
                        }))
                        .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                            let modifiers = event.keystroke.modifiers;
                            if !modifiers.control
                                && !modifiers.platform
                                && !modifiers.alt
                                && s.grid_key(
                                    &keyboard_id,
                                    &keyboard_view,
                                    expanded,
                                    &event.keystroke.key,
                                    modifiers.shift,
                                    w,
                                    cx,
                                )
                            {
                                cx.stop_propagation();
                                w.prevent_default();
                            }
                        }))
                        .w_full()
                        .when(expanded, |grid| grid.size_full().overflow_scroll())
                        .when(!expanded, |grid| grid.overflow_x_scroll())
                        .track_scroll(&scroll)
                        .child(grid),
                )
                .child(Scrollbar::horizontal(&scroll))
                .when(expanded, |grid| grid.child(Scrollbar::vertical(&scroll))),
        );
        if (expanded && last > 0) || (!expanded && count > PREVIEW_ROWS) {
            let mut footer = row()
                .min_h(px(35.))
                .px_1()
                .gap_1()
                .border_t_1()
                .border_color(c.line)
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
                                    state.selected = None;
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
