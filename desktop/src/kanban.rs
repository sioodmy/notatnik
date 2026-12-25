use crate::rich_doc::DateTag;
use crate::*;
use gpui_component::input::{Textarea, TextareaState};
use notatnik_core::note_widgets::{Board, Card, Column, HeadingQuery};
use uuid::Uuid;

pub struct Session {
    media_id: String,
    edit: Option<Edit>,
    moving: Option<(String, String)>,
    field_subscription: Option<Subscription>,
}

enum Edit {
    Column(Option<String>, Field, ScrollHandle),
    Card(String, Option<String>, Entity<TextareaState>),
    Links(String, String, Field),
    DeleteBoard,
    DeleteColumn(String),
    DeleteCard(String, String),
    UnlinkCanvas(String, String),
    Date(String),
}

const BOARD_FRAME_OVERHEAD: f32 = 22.; // border_1 (2) + columns p_2 (16) + selected border (4)

fn board_inner_width(viewport_w: f32, container_max_w: f32, inset_x: f32, has_grip: bool) -> f32 {
    let page_inner =
        (viewport_w - crate::editor::NOTE_PAGE_PAD_X * 2. - crate::editor::NOTE_SCROLL_GUTTER)
            .max(0.);
    let container_w = page_inner.min(container_max_w);
    let grip = if has_grip {
        crate::editor::WIDGET_GRIP_W
    } else {
        0.
    };
    (container_w - inset_x - grip - BOARD_FRAME_OVERHEAD).max(120.)
}

fn board_visible_columns(width: f32, column_count: usize, min_lane_w: f32, gap: f32) -> usize {
    let fit = ((width + gap) / (min_lane_w + gap)).floor().max(1.) as usize;
    fit.min(column_count.max(1))
}

#[derive(Clone)]
struct DragCard {
    board: String,
    column: String,
    id: String,
    text: String,
    colors: Colors,
}

impl Render for DragCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(224.))
            .rounded(px(11.))
            .p_3()
            .bg(self.colors.paper)
            .border_1()
            .border_color(self.colors.line)
            .shadow_md()
            .line_clamp(2)
            .child(self.text.clone())
    }
}

fn card_input(
    value: &str,
    placeholder: &'static str,
    w: &mut Window,
    cx: &mut Cx,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        TextareaState::new(w, cx)
            .auto_grow(2, 6)
            .placeholder(placeholder)
            .default_value(value.to_owned())
    })
}

fn id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn read(media: &Media) -> Option<Board> {
    serde_json::from_str(media.text.as_deref()?).ok()
}

pub fn board_canvases(media: &Media) -> Vec<String> {
    if media.kind != "kanban" {
        return Vec::new();
    }
    read(media)
        .into_iter()
        .flat_map(|board| board.columns)
        .flat_map(|column| column.cards)
        .filter_map(|card| card.canvas_id)
        .collect()
}

impl Notebook {
    pub fn new_board(&mut self, w: &mut Window, cx: &mut Cx) {
        let board = Board {
            columns: [
                self.t("Do zrobienia", "To do"),
                self.t("W toku", "In progress"),
                self.t("Gotowe", "Done"),
            ]
            .into_iter()
            .map(|title| Column {
                id: id(),
                title: title.into(),
                cards: Vec::new(),
            })
            .collect(),
        };
        let media_id = id();
        let media = Media {
            id: media_id.clone(),
            kind: "kanban".into(),
            title: "Kanban".into(),
            text: serde_json::to_string(&board).ok().map(Into::into),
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
        draft
            .body
            .update(cx, |ed, cx| ed.insert_media(media_id.clone(), w, cx));
        self.insert_open = false;
        cx.notify();
    }

    pub fn board_preview(&self, media: &Media, note: &Note, full: bool, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let board = read(media).unwrap_or_default();
        let note_id = note.id.clone();
        let media_id = media.id.clone();
        let header = ui::row()
            .gap_3()
            .child(
                div()
                    .size(px(34.))
                    .rounded(px(9.))
                    .bg(c.peach)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon(ui::I::Columns3).size(px(17.)).text_color(c.red)),
            )
            .child(
                ui::col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Kanban"))
                    .when(!full, |label| {
                        label.child(
                            div().text_xs().text_color(c.dim).truncate().child(
                                board
                                    .columns
                                    .iter()
                                    .take(3)
                                    .map(|column| {
                                        format!("{} · {}", column.title, column.cards.len())
                                    })
                                    .collect::<Vec<_>>()
                                    .join("    "),
                            ),
                        )
                    }),
            )
            .child(
                ui::icon(ui::I::ChevronRight)
                    .size(px(15.))
                    .text_color(c.dim),
            );
        ui::col()
            .id(format!("kanban-preview-{}", media.id))
            .gap_2()
            .w_full()
            .rounded(px(15.))
            .p_3()
            .border_1()
            .border_color(c.line)
            .hover(|r| r.bg(c.wash))
            .cursor_pointer()
            .child(header)
            .when(full && !board.columns.is_empty(), |preview| {
                preview.child(ui::row().items_stretch().gap_2().children(
                    board.columns.iter().take(3).map(|column| {
                        ui::col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .p_2()
                            .rounded(px(10.))
                            .bg(c.wash)
                            .child(
                                ui::row()
                                    .gap_1()
                                    .text_xs()
                                    .child(div().flex_1().truncate().child(column.title.clone()))
                                    .child(
                                        div()
                                            .text_color(c.dim)
                                            .child(column.cards.len().to_string()),
                                    ),
                            )
                            .when_some(column.cards.first(), |column, card| {
                                column.child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(7.))
                                        .bg(c.paper)
                                        .text_xs()
                                        .truncate()
                                        .child(card.text.clone()),
                                )
                            })
                    }),
                ))
            })
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                if let Some(note) = s.note(&note_id).cloned() {
                    let line = note
                        .body
                        .lines()
                        .position(|line| {
                            rich_doc::media_id_from_line(line) == Some(media_id.as_str())
                        })
                        .map(|index| index + 1);
                    s.edit(note, line, w, cx);
                }
            }))
    }

    fn activate_board(&mut self, media_id: &str) -> &mut Session {
        self.insert_open = false;
        self.table_edit = None;
        self.flashcard_edit = None;
        if self
            .board
            .as_ref()
            .is_none_or(|session| session.media_id != media_id)
        {
            self.board = Some(Session {
                media_id: media_id.to_owned(),
                edit: None,
                moving: None,
                field_subscription: None,
            });
        }
        self.board.as_mut().unwrap()
    }

    pub fn close_board(&mut self, w: &mut Window, cx: &mut Cx) {
        self.board = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn board_has_focus(&self, w: &Window, cx: &App) -> bool {
        self.board
            .as_ref()
            .is_some_and(|session| match session.edit.as_ref() {
                Some(Edit::Column(_, field, _) | Edit::Links(_, _, field)) => {
                    field.read(cx).focus_handle(cx).is_focused(w)
                }
                Some(Edit::Card(_, _, field)) => field.read(cx).focus_handle(cx).is_focused(w),
                Some(_) => self.focus.is_focused(w),
                None => session.moving.is_some() && self.focus.is_focused(w),
            })
    }

    fn update_board(&mut self, update: impl FnOnce(&mut Board), cx: &mut Cx) {
        if let Some(session) = &self.board {
            self.update_board_media(&session.media_id.clone(), update, cx);
        }
    }

    fn update_board_media(&mut self, media_id: &str, update: impl FnOnce(&mut Board), cx: &mut Cx) {
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        let Some(media) = draft.media.iter_mut().find(|media| media.id == media_id) else {
            return;
        };
        let mut board = read(media).unwrap_or_default();
        let before = board.clone();
        update(&mut board);
        if board == before {
            return;
        }
        let Ok(value) = serde_json::to_string(&board) else {
            return;
        };
        let removed_canvases = before
            .columns
            .iter()
            .flat_map(|column| &column.cards)
            .filter_map(|card| card.canvas_id.as_deref())
            .filter(|id| {
                !board
                    .columns
                    .iter()
                    .flat_map(|column| &column.cards)
                    .any(|card| card.canvas_id.as_deref() == Some(id))
            })
            .collect::<Vec<_>>();
        media.text = Some(value.into());
        draft
            .media
            .retain(|media| !removed_canvases.contains(&media.id.as_str()));
        draft.media_changed = true;
        self.last_input = Instant::now();
        cx.notify();
    }

    fn start_board_edit(&mut self, media_id: &str, edit: Edit, w: &mut Window, cx: &mut Cx) {
        self.activate_board(media_id);
        self.begin_board_edit(edit, w, cx);
    }

    fn begin_board_edit(&mut self, edit: Edit, w: &mut Window, cx: &mut Cx) {
        if let Some(session) = &mut self.board {
            session.field_subscription = None;
            match &edit {
                Edit::Column(_, field, _) | Edit::Links(_, _, field) => {
                    field.update(cx, |state, cx| state.focus(w, cx));
                    if matches!(edit, Edit::Links(..)) {
                        session.field_subscription =
                            Some(cx.observe(field, |_, _, cx| cx.notify()));
                    }
                }
                Edit::Card(_, _, field) => {
                    field.update(cx, |state, cx| state.focus(w, cx));
                    session.field_subscription = Some(cx.observe(field, |_, _, cx| cx.notify()));
                }
                _ => self.focus.focus(w, cx),
            }
            session.edit = Some(edit);
            session.moving = None;
            cx.notify();
        }
    }

    pub fn board_enter(&mut self, ctrl: bool, w: &mut Window, cx: &mut Cx) -> bool {
        let edit = self
            .board
            .as_ref()
            .and_then(|session| session.edit.as_ref());
        if matches!(edit, Some(Edit::Column(..))) || (ctrl && matches!(edit, Some(Edit::Card(..))))
        {
            self.save_board_edit(w, cx);
            true
        } else {
            false
        }
    }

    fn save_board_edit(&mut self, w: &mut Window, cx: &mut Cx) {
        if self
            .board
            .as_ref()
            .and_then(|session| session.edit.as_ref())
            .is_some_and(|edit| match edit {
                Edit::Column(_, field, _) => field.read(cx).value().trim().is_empty(),
                Edit::Card(_, None, field) => field.read(cx).value().trim().is_empty(),
                _ => false,
            })
        {
            return;
        }
        let edit = self.board.as_mut().and_then(|session| {
            session.field_subscription = None;
            session.edit.take()
        });
        match edit {
            Some(Edit::Column(column, field, scroll)) => {
                let name: String = field.read(cx).value().trim().chars().take(120).collect();
                if !name.is_empty() {
                    self.update_board(
                        |board| {
                            if let Some(column_id) = column {
                                if let Some(column) = board
                                    .columns
                                    .iter_mut()
                                    .find(|column| column.id == column_id)
                                {
                                    column.title = name;
                                }
                            } else {
                                scroll.scroll_to_item(board.columns.len());
                                board.columns.push(Column {
                                    id: id(),
                                    title: name,
                                    cards: Vec::new(),
                                });
                            }
                        },
                        cx,
                    );
                }
            }
            Some(Edit::Card(column, card, field)) => {
                let text: String = field.read(cx).value().trim().chars().take(4000).collect();
                self.update_board(
                    |board| {
                        let Some(column) = board.columns.iter_mut().find(|item| item.id == column)
                        else {
                            return;
                        };
                        if let Some(card_id) = card {
                            if let Some(card) =
                                column.cards.iter_mut().find(|card| card.id == card_id)
                            {
                                card.text = text;
                            }
                        } else {
                            column.cards.insert(
                                0,
                                Card {
                                    id: id(),
                                    text,
                                    links: Vec::new(),
                                    canvas_id: None,
                                    date_tag: None,
                                },
                            );
                        }
                    },
                    cx,
                );
            }
            _ => {}
        }
        self.close_board(w, cx);
    }

    pub fn set_card_canvas(&mut self, board_id: &str, card_id: &str, media_id: &str, cx: &mut Cx) {
        self.update_board_media(
            board_id,
            |board| {
                if let Some(card) = board
                    .columns
                    .iter_mut()
                    .flat_map(|column| &mut column.cards)
                    .find(|card| card.id == card_id)
                {
                    card.canvas_id = Some(media_id.into());
                }
            },
            cx,
        );
    }

    pub fn board_widget(
        &self,
        draft: &Draft,
        media: &Media,
        scroll: &ScrollHandle,
        container_max_w: f32,
        inset_x: f32,
        has_grip: bool,
        w: &mut Window,
        cx: &Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let board = read(media).unwrap_or_default();
        let session = self
            .board
            .as_ref()
            .filter(|session| session.media_id == media.id);
        let edit = session.and_then(|session| session.edit.as_ref());
        let moving = session.and_then(|session| session.moving.as_ref());
        const LANE_GAP: f32 = 8.;
        const MIN_LANE_W: f32 = 190.;
        let width = board_inner_width(
            f32::from(w.viewport_size().width),
            container_max_w,
            inset_x,
            has_grip,
        );
        let visible = board_visible_columns(width, board.columns.len(), MIN_LANE_W, LANE_GAP);
        let lane_width = px((width - LANE_GAP * (visible - 1) as f32) / visible as f32);
        let date_picker = self.card_date_target().is_some();
        let read_only = draft.read_only || self.busy.is_some() || date_picker;
        let mut header = ui::row()
            .h(px(47.))
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(c.line)
            .child(
                div()
                    .size(px(29.))
                    .rounded(px(9.))
                    .bg(c.peach)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon(ui::I::Columns3).size(px(15.)).text_color(c.red)),
            )
            .child(div().flex_1());
        if board.columns.len() > visible && !date_picker {
            for (direction, icon, label) in [
                (
                    1.,
                    ui::I::ChevronLeft,
                    self.t("Poprzednia kolumna", "Previous column"),
                ),
                (
                    -1.,
                    ui::I::ChevronRight,
                    self.t("Następna kolumna", "Next column"),
                ),
            ] {
                let scroll = scroll.clone();
                header = header.child(
                    ui::tip_btn(
                        cx,
                        label,
                        ui::icon(icon).size(px(15.)),
                        label,
                        move |_, _, _| {
                            let x = scroll.offset().x + (lane_width + px(LANE_GAP)) * direction;
                            scroll
                                .set_offset(point(x.clamp(-scroll.max_offset().x, px(0.)), px(0.)));
                        },
                    )
                    .size(px(29.))
                    .px_0()
                    .bg(c.wash)
                    .text_color(c.dim),
                );
            }
        }
        if !read_only {
            let (add, remove, add_scroll) = (media.id.clone(), media.id.clone(), scroll.clone());
            header = header
                .child(
                    ui::tip_btn(
                        cx,
                        "board-column-add",
                        ui::icon(ui::I::Plus).size(px(17.)),
                        self.t("Dodaj kolumnę", "Add column"),
                        move |s, w, cx| {
                            let field =
                                input("", s.t("Nazwa kolumny", "Column name"), false, w, cx);
                            s.start_board_edit(
                                &add,
                                Edit::Column(None, field, add_scroll.clone()),
                                w,
                                cx,
                            );
                        },
                    )
                    .size(px(29.))
                    .px_0()
                    .bg(c.peach)
                    .text_color(c.red),
                )
                .child(
                    ui::tip_btn(
                        cx,
                        "board-remove",
                        ui::icon(ui::I::Trash).size(px(15.)),
                        self.t("Usuń tablicę", "Delete board"),
                        move |s, w, cx| s.start_board_edit(&remove, Edit::DeleteBoard, w, cx),
                    )
                    .size(px(29.))
                    .px_0()
                    .text_color(c.dim),
                );
        }
        let mut widget = ui::col()
            .id(format!("kanban-{}", media.id))
            .w_full()
            .min_w_0()
            .rounded(px(17.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .overflow_hidden()
            .child(header);
        if date_picker && matches!(edit, Some(Edit::Date(_))) {
            return widget.child(
                ui::col().items_center().p_2().child(crate::motion::appear(
                    ui::col()
                        .w(px(340.))
                        .max_w_full()
                        .p_2()
                        .rounded(px(12.))
                        .bg(c.wash)
                        .child(
                            ui::row().justify_end().child(
                                ui::tip_btn(
                                    cx,
                                    "close-card-date",
                                    ui::icon(ui::I::X),
                                    self.t("Anuluj", "Cancel"),
                                    |s, w, cx| s.dismiss(w, cx),
                                )
                                .size(px(28.))
                                .px_0()
                                .text_color(c.dim),
                            ),
                        )
                        .child(self.date_panel(cx)),
                    "kanban-date-entrance",
                    5.,
                )),
            );
        }
        if !read_only
            && let Some(edit) = edit
            && !matches!(edit, Edit::Card(..))
        {
            widget = widget.child(crate::motion::appear(
                self.board_edit(edit, &board, scroll, cx).mx_2().mt_2(),
                "kanban-edit-entrance",
                4.,
            ));
        }
        let mut columns = ui::row()
            .id("kanban-columns")
            .items_stretch()
            .gap_2()
            .p_2()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(scroll);
        for column in &board.columns {
            let mut list = ui::col()
                .id(format!("kanban-cards-{}", column.id))
                .gap_1()
                .max_h(px(272.))
                .min_h_0()
                .overflow_y_scroll();
            for card in &column.cards {
                if !read_only
                    && let Some(Edit::Card(target, Some(card_id), field)) = edit
                    && target == &column.id
                    && card_id == &card.id
                {
                    list = list.child(crate::motion::appear(
                        self.board_card_editor(field, false, cx),
                        ("kanban-card-edit-entrance", field.entity_id()),
                        4.,
                    ));
                } else {
                    list = list.child(
                        self.board_card(column, card, draft, media, &board, read_only, moving, cx),
                    );
                }
            }
            let drop_column = column.id.clone();
            let drop_board = media.id.clone();
            let title = column.title.clone();
            let column_id = column.id.clone();
            let board_id = media.id.clone();
            let lane_scroll = scroll.clone();
            let mut lane = ui::col()
                .id(format!("kanban-column-{}", column.id))
                .w(lane_width)
                .flex_none()
                .when(board.columns.len() <= visible, |lane| {
                    lane.flex_1().min_w_0()
                })
                .min_h(px(105.))
                .p_1p5()
                .gap_1()
                .rounded(px(12.))
                .bg(c.wash)
                .when(!read_only, |lane| {
                    let highlight_board = drop_board.clone();
                    lane.drag_over::<DragCard>(move |v, drag, _, _| {
                        if drag.board == highlight_board {
                            v.bg(c.peach)
                        } else {
                            v
                        }
                    })
                    .on_drop(cx.listener(move |s, drag: &DragCard, _, cx| {
                        if drag.board == drop_board {
                            cx.stop_propagation();
                            s.update_board_media(
                                &drop_board,
                                |board| board.move_card(&drag.column, &drag.id, &drop_column, None),
                                cx,
                            );
                        }
                    }))
                })
                .child(
                    ui::row()
                        .h(px(32.))
                        .gap_1()
                        .pl_2()
                        .pr_1()
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(column.title.clone()),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .rounded_full()
                                .bg(c.paper)
                                .text_xs()
                                .text_color(c.dim)
                                .child(column.cards.len().to_string()),
                        )
                        .when(!read_only, |row| {
                            row.child(
                                ui::tip_btn(
                                    cx,
                                    "edit-column",
                                    ui::icon(ui::I::Ellipsis).size(px(15.)),
                                    self.t("Opcje kolumny", "Column options"),
                                    move |s, w, cx| {
                                        let field = input(&title, "", false, w, cx);
                                        s.start_board_edit(
                                            &board_id,
                                            Edit::Column(
                                                Some(column_id.clone()),
                                                field,
                                                lane_scroll.clone(),
                                            ),
                                            w,
                                            cx,
                                        );
                                    },
                                )
                                .size(px(26.))
                                .px_0()
                                .text_color(c.dim),
                            )
                        }),
                );
            if !read_only
                && let Some(Edit::Card(target, None, field)) = edit
                && target == &column.id
            {
                lane = lane.child(self.board_card_editor(field, true, cx));
            } else if !read_only {
                let column_id = column.id.clone();
                let board_id = media.id.clone();
                lane = lane.child(
                    ui::tip_btn(
                        cx,
                        "kanban-add-card",
                        ui::icon(ui::I::Plus).size(px(16.)),
                        self.t("Dodaj kartę", "Add card"),
                        move |s, w, cx| {
                            let field = card_input("", s.t("Treść karty…", "Card text…"), w, cx);
                            s.start_board_edit(
                                &board_id,
                                Edit::Card(column_id.clone(), None, field),
                                w,
                                cx,
                            );
                        },
                    )
                    .h(px(30.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(c.line)
                    .bg(c.paper)
                    .text_color(c.red),
                );
            }
            columns = columns.child(lane.child(list));
        }
        if board.columns.is_empty() && !read_only && edit.is_none() {
            let media_id = media.id.clone();
            let add_scroll = scroll.clone();
            columns = columns.child(
                ui::btn(
                    cx,
                    "board-first-column",
                    ui::label(ui::I::Plus, self.t("Dodaj kolumnę", "Add column")),
                    move |s, w, cx| {
                        let field = input("", s.t("Nazwa kolumny", "Column name"), false, w, cx);
                        s.start_board_edit(
                            &media_id,
                            Edit::Column(None, field, add_scroll.clone()),
                            w,
                            cx,
                        );
                    },
                )
                .bg(c.wash)
                .text_color(c.red),
            );
        }
        widget.child(columns)
    }

    fn board_card_editor(&self, field: &Entity<TextareaState>, adding: bool, cx: &Cx) -> Div {
        let c = self.colors();
        let can_save = !adding || !field.read(cx).value().trim().is_empty();
        ui::col()
            .gap_1()
            .p_2()
            .rounded(px(12.))
            .bg(c.wash)
            .border_1()
            .border_color(c.line)
            .child(Textarea::new(field))
            .child(
                ui::row()
                    .justify_end()
                    .gap_1()
                    .child(
                        ui::tip_btn(
                            cx,
                            "cancel-card",
                            ui::icon(ui::I::X),
                            self.t("Anuluj", "Cancel"),
                            |s, w, cx| s.close_board(w, cx),
                        )
                        .text_color(c.dim)
                        .size(px(30.))
                        .px_0(),
                    )
                    .child(
                        ui::tip_btn(
                            cx,
                            "save-card",
                            ui::icon(ui::I::Check),
                            self.t("Zapisz", "Save"),
                            |s, w, cx| s.save_board_edit(w, cx),
                        )
                        .bg(c.peach)
                        .text_color(c.red)
                        .size(px(30.))
                        .px_0()
                        .when(!can_save, |button| button.opacity(0.45)),
                    ),
            )
    }

    fn board_card(
        &self,
        column: &Column,
        card: &Card,
        draft: &Draft,
        media: &Media,
        board: &Board,
        read_only: bool,
        moving: Option<&(String, String)>,
        cx: &Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let card_id = card.id.clone();
        let column_id = column.id.clone();
        let text = card.text.clone();
        let selected = moving.is_some_and(|(_, id)| *id == card_id);
        let mut view = ui::col()
            .id(format!("kanban-card-{}", card.id))
            .gap_1()
            .p(px(5.))
            .rounded(px(10.))
            .bg(c.paper)
            .border_1()
            .border_color(if selected { c.red } else { c.line });
        if !read_only {
            let drag = DragCard {
                board: media.id.clone(),
                column: column_id.clone(),
                id: card_id.clone(),
                text: text.clone(),
                colors: c,
            };
            let (to, before) = (column_id.clone(), card_id.clone());
            let (drop_board, highlight_board) = (media.id.clone(), media.id.clone());
            view = view
                .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .drag_over::<DragCard>(move |v, drag, _, _| {
                    if drag.board == highlight_board {
                        v.border_color(c.red)
                    } else {
                        v
                    }
                })
                .on_drop(cx.listener(move |s, drag: &DragCard, _, cx| {
                    if drag.board == drop_board {
                        cx.stop_propagation();
                        s.update_board_media(
                            &drop_board,
                            |board| board.move_card(&drag.column, &drag.id, &to, Some(&before)),
                            cx,
                        );
                    }
                }));
        }
        let text = if text.is_empty() {
            self.t("Karta", "Card").to_owned()
        } else {
            text
        };
        let text = div().text_sm().line_height(px(20.)).child(text);
        let mut header = ui::row().items_start().gap_1();
        if read_only {
            header = header.child(text.flex_1().px_1());
        } else {
            let edit_column = column_id.clone();
            let edit_card = card_id.clone();
            let initial_text = card.text.clone();
            let move_column = column_id.clone();
            let move_card = card_id.clone();
            let (edit_board, menu_board) = (media.id.clone(), media.id.clone());
            header = header
                .child(
                    ui::btn_plain(cx, "card-text", text, move |s, w, cx| {
                        let field = card_input(&initial_text, "", w, cx);
                        s.start_board_edit(
                            &edit_board,
                            Edit::Card(edit_column.clone(), Some(edit_card.clone()), field),
                            w,
                            cx,
                        );
                    })
                    .flex_1()
                    .min_w_0()
                    .h_auto()
                    .px_1()
                    .py_1()
                    .justify_start(),
                )
                .child(
                    ui::tip_btn_plain(
                        cx,
                        "card-options",
                        ui::icon(if selected {
                            ui::I::ChevronUp
                        } else {
                            ui::I::Ellipsis
                        })
                        .size(px(15.)),
                        self.t("Opcje karty", "Card options"),
                        move |s, w, cx| {
                            let session = s.activate_board(&menu_board);
                            session.edit = None;
                            session.field_subscription = None;
                            session.moving =
                                (!selected).then(|| (move_column.clone(), move_card.clone()));
                            s.focus.focus(w, cx);
                        },
                    )
                    .size(px(28.))
                    .px_0()
                    .text_color(c.dim),
                );
        }
        view = view.child(header);
        let mut chips = ui::row().flex_wrap().gap_1();
        let date = card.date_tag.as_deref().and_then(DateTag::parse);
        if let Some(tag) = &date {
            let label = ui::row()
                .gap_1()
                .child(ui::icon(ui::I::CalendarDays).size(px(13.)))
                .child(
                    tag.display_label(&self.db.settings.language)
                        .trim()
                        .to_owned(),
                );
            let chip = if read_only {
                label.px_2().h(px(24.)).into_any_element()
            } else {
                let (board, card, tag) = (media.id.clone(), card.id.clone(), tag.clone());
                ui::tip_btn(
                    cx,
                    "card-date-tag",
                    label,
                    self.t("Zmień datę", "Edit date"),
                    move |s, w, cx| s.open_card_date(&board, &card, Some(&tag), w, cx),
                )
                .h(px(24.))
                .into_any_element()
            };
            chips = chips.child(
                div()
                    .rounded(px(7.))
                    .bg(c.peach)
                    .text_xs()
                    .text_color(c.red)
                    .child(chip),
            );
        }
        for (index, link) in card.links.iter().cloned().enumerate() {
            let label = format!("↗ {}", link.heading);
            chips = chips.child(
                ui::btn_plain(
                    cx,
                    (SharedString::from(card.id.clone()), index),
                    label,
                    move |s, w, cx| s.follow_heading(&link, w, cx),
                )
                .h(px(24.))
                .max_w_full()
                .text_xs()
                .truncate()
                .rounded(px(7.))
                .bg(c.peach)
                .text_color(c.red),
            );
        }
        let canvas = card
            .canvas_id
            .as_ref()
            .and_then(|id| draft.media.iter().find(|m| m.id == *id));
        if let Some(canvas) = canvas {
            let canvas = canvas.clone();
            let (board_id, target) = (media.id.clone(), card_id.clone());
            chips = chips.child(
                ui::btn_plain(
                    cx,
                    format!("card-canvas-{}", card_id),
                    ui::row()
                        .gap_1()
                        .child(ui::icon(ui::I::PenTool).size(px(13.)))
                        .child(canvas.title.clone()),
                    move |s, w, cx| {
                        s.open_card_canvas(
                            board_id.clone(),
                            target.clone(),
                            Some(canvas.clone()),
                            w,
                            cx,
                        );
                    },
                )
                .h(px(24.))
                .text_xs()
                .rounded(px(7.))
                .bg(c.wash),
            );
        }
        if !card.links.is_empty() || canvas.is_some() || date.is_some() {
            view = view.child(chips);
        }
        if read_only {
            return view;
        }
        view.when(selected, |view| {
            view.child(self.card_actions(column, card, media, board, cx))
        })
    }

    fn card_actions(
        &self,
        column: &Column,
        card: &Card,
        media: &Media,
        board: &Board,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let source = column.id.clone();
        let card_id = card.id.clone();
        let mut actions = ui::col().border_t_1().border_color(c.line).pt_1();
        let (link_column, link_card) = (source.clone(), card_id.clone());
        let mut toolbar = ui::row().flex_wrap();
        toolbar = toolbar.child(
            ui::tip_btn(
                cx,
                "card-link",
                ui::icon(ui::I::Link).size(px(14.)),
                self.t("Link do nagłówka", "Heading link"),
                move |s, w, cx| {
                    let field = input("", s.t("Szukaj nagłówka", "Find heading"), false, w, cx);
                    s.begin_board_edit(
                        Edit::Links(link_column.clone(), link_card.clone(), field),
                        w,
                        cx,
                    );
                },
            )
            .size(px(25.))
            .px_0()
            .text_color(c.dim),
        );
        if card.date_tag.as_deref().and_then(DateTag::parse).is_none() {
            let (board, card) = (media.id.clone(), card.id.clone());
            toolbar = toolbar.child(
                ui::tip_btn(
                    cx,
                    "card-add-date",
                    ui::icon(ui::I::CalendarDays).size(px(14.)),
                    self.t("Dodaj datę", "Add date"),
                    move |s, w, cx| s.open_card_date(&board, &card, None, w, cx),
                )
                .size(px(25.))
                .px_0()
                .text_color(c.dim),
            );
        }
        if card.canvas_id.is_none() {
            let (board_id, canvas_card) = (media.id.clone(), card_id.clone());
            toolbar = toolbar.child(
                ui::tip_btn(
                    cx,
                    "card-new-canvas",
                    ui::icon(ui::I::PenTool).size(px(14.)),
                    "Canvas",
                    move |s, w, cx| {
                        s.open_card_canvas(board_id.clone(), canvas_card.clone(), None, w, cx)
                    },
                )
                .size(px(25.))
                .px_0()
                .text_color(c.dim),
            );
        }
        for (index, target) in board
            .columns
            .iter()
            .filter(|target| target.id != source)
            .enumerate()
        {
            let (from, card, target_id) = (source.clone(), card_id.clone(), target.id.clone());
            actions = actions.child(
                ui::btn_plain(
                    cx,
                    ("card-destination", index),
                    format!("→ {}", target.title),
                    move |s, _, cx| {
                        if let Some(session) = &mut s.board {
                            session.moving = None;
                        }
                        s.update_board(|board| board.move_card(&from, &card, &target_id, None), cx);
                    },
                )
                .justify_start()
                .truncate()
                .text_xs(),
            );
        }
        if let Some(position) = column.cards.iter().position(|item| item.id == card_id) {
            for (index, label, icon, before) in [
                (
                    position.checked_sub(1),
                    self.t("W górę", "Move up"),
                    ui::I::ArrowUp,
                    position.checked_sub(1),
                ),
                (
                    (position + 1 < column.cards.len()).then_some(position + 1),
                    self.t("W dół", "Move down"),
                    ui::I::ArrowDown,
                    Some(position + 2),
                ),
            ] {
                if index.is_none() {
                    continue;
                }
                let destination = before
                    .and_then(|index| column.cards.get(index))
                    .map(|item| item.id.clone());
                let (from, card) = (source.clone(), card_id.clone());
                toolbar = toolbar.child(
                    ui::tip_btn(
                        cx,
                        label,
                        ui::icon(icon).size(px(14.)),
                        label,
                        move |s, _, cx| {
                            if let Some(session) = &mut s.board {
                                session.moving = None;
                            }
                            s.update_board(
                                |board| {
                                    board.move_card(&from, &card, &from, destination.as_deref())
                                },
                                cx,
                            );
                        },
                    )
                    .size(px(25.))
                    .px_0()
                    .text_color(c.dim),
                );
            }
        }
        if card.canvas_id.is_some() {
            let (column, card) = (source.clone(), card_id.clone());
            toolbar = toolbar.child(
                ui::tip_btn(
                    cx,
                    "unlink-canvas",
                    ui::icon(ui::I::Minus).size(px(14.)),
                    self.t("Usuń canvas", "Remove canvas"),
                    move |s, w, cx| {
                        s.begin_board_edit(Edit::UnlinkCanvas(column.clone(), card.clone()), w, cx)
                    },
                )
                .size(px(25.))
                .px_0()
                .text_color(c.dim),
            );
        }
        actions.child(
            toolbar.child(
                ui::tip_btn(
                    cx,
                    "delete-card",
                    ui::icon(ui::I::Trash).size(px(14.)),
                    self.t("Usuń kartę", "Delete card"),
                    move |s, w, cx| {
                        s.begin_board_edit(Edit::DeleteCard(source.clone(), card_id.clone()), w, cx)
                    },
                )
                .size(px(25.))
                .px_0()
                .text_color(c.dim),
            ),
        )
    }

    pub fn open_card_date(
        &mut self,
        board: &str,
        card: &str,
        tag: Option<&DateTag>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.start_board_edit(board, Edit::Date(card.to_owned()), w, cx);
        self.picker = dates::Picker::for_card(tag);
        self.panel = Panel::Date;
    }

    pub fn card_date_target(&self) -> Option<(&str, &str)> {
        if self.panel == Panel::Date
            && let Some(session) = &self.board
            && let Some(Edit::Date(card)) = &session.edit
        {
            return Some((&session.media_id, card));
        }
        None
    }

    pub fn set_card_date(&mut self, board: &str, card: &str, tag: Option<DateTag>, cx: &mut Cx) {
        self.update_board_media(
            board,
            |board| {
                if let Some(card) = board
                    .columns
                    .iter_mut()
                    .flat_map(|column| &mut column.cards)
                    .find(|item| item.id == card)
                {
                    card.date_tag = tag.map(|tag| tag.to_markdown());
                }
            },
            cx,
        );
    }

    fn board_edit(&self, edit: &Edit, board: &Board, scroll: &ScrollHandle, cx: &Cx) -> Div {
        let c = self.colors();
        let mut content = ui::col()
            .gap_1()
            .p_2()
            .rounded(px(12.))
            .bg(c.wash)
            .border_1()
            .border_color(c.line);
        let close = ui::tip_btn(
            cx,
            "close-board-edit",
            ui::icon(ui::I::X),
            self.t("Anuluj", "Cancel"),
            |s, w, cx| s.close_board(w, cx),
        )
        .size(px(30.))
        .px_0()
        .text_color(c.dim);
        match edit {
            Edit::Column(_, field, _) | Edit::Links(_, _, field) => {
                content = content.child(Input::new(field).h(px(42.)));
            }
            _ => {}
        }
        match edit {
            Edit::Column(column, _, _) => {
                let mut actions = ui::row().gap_1();
                if let Some((id, position)) = column.as_ref().and_then(|id| {
                    board
                        .columns
                        .iter()
                        .position(|item| item.id == *id)
                        .map(|position| (id, position))
                }) {
                    for (target, icon, label) in [
                        (
                            position.checked_sub(1),
                            ui::I::ArrowLeft,
                            self.t("Przesuń w lewo", "Move left"),
                        ),
                        (
                            (position + 1 < board.columns.len()).then_some(position + 1),
                            ui::I::ArrowRight,
                            self.t("Przesuń w prawo", "Move right"),
                        ),
                    ] {
                        if let Some(target) = target {
                            let scroll = scroll.clone();
                            actions = actions.child(ui::tip_btn_plain(
                                cx,
                                label,
                                ui::icon(icon),
                                label,
                                move |s, _, cx| {
                                    s.update_board(
                                        |board| {
                                            if board.columns.get(target).is_some()
                                                && board.columns.get(position).is_some()
                                            {
                                                board.columns.swap(position, target);
                                            }
                                        },
                                        cx,
                                    );
                                    scroll.scroll_to_item(target);
                                },
                            ));
                        }
                    }
                    let id = id.clone();
                    actions = actions.child(
                        ui::tip_btn_plain(
                            cx,
                            "remove-column",
                            ui::icon(ui::I::Trash),
                            self.t("Usuń kolumnę", "Delete column"),
                            move |s, w, cx| {
                                s.begin_board_edit(Edit::DeleteColumn(id.clone()), w, cx);
                            },
                        )
                        .text_color(c.red),
                    );
                }
                content = content.child(
                    actions.child(div().flex_1()).child(close).child(
                        ui::tip_btn(
                            cx,
                            "save-column",
                            ui::icon(ui::I::Check),
                            self.t("Zapisz", "Save"),
                            |s, w, cx| s.save_board_edit(w, cx),
                        )
                        .size(px(30.))
                        .px_0()
                        .bg(c.peach)
                        .text_color(c.red),
                    ),
                );
            }
            Edit::Card(..) | Edit::Date(..) => {}
            Edit::Links(column, card, field) => {
                let mut results = ui::col()
                    .id("card-links")
                    .max_h(px(200.))
                    .overflow_y_scroll();
                let value = field.read(cx).value();
                let (note, heading) = value
                    .split_once(':')
                    .map_or(("", value.as_ref()), |(a, b)| (a, b));
                if let Some(card) = board
                    .columns
                    .iter()
                    .find(|item| item.id == *column)
                    .and_then(|column| column.cards.iter().find(|item| item.id == *card))
                {
                    for (index, link) in card.links.iter().enumerate() {
                        let (card, link) = (card.id.clone(), link.clone());
                        results = results.child(
                            ui::btn_plain(
                                cx,
                                ("remove-card-link", index),
                                format!("×  {}", link.heading),
                                move |s, _, cx| {
                                    s.update_board(
                                        |board| {
                                            if let Some(card) = board
                                                .columns
                                                .iter_mut()
                                                .flat_map(|column| &mut column.cards)
                                                .find(|item| item.id == card)
                                            {
                                                card.links.retain(|item| *item != link);
                                            }
                                        },
                                        cx,
                                    );
                                },
                            )
                            .justify_start()
                            .truncate()
                            .text_color(c.red),
                        );
                    }
                }
                for (index, choice) in self
                    .heading_choices(
                        &HeadingQuery {
                            note: Some(note),
                            heading,
                        },
                        None,
                        cx,
                    )
                    .into_iter()
                    .enumerate()
                {
                    let (column, card, link) = (column.clone(), card.clone(), choice.link);
                    results = results.child(
                        ui::btn_plain(
                            cx,
                            ("add-card-link", index),
                            ui::col()
                                .min_w_0()
                                .child(div().truncate().child(link.heading.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(c.dim)
                                        .child(choice.note_title),
                                ),
                            move |s, w, cx| {
                                s.update_board(
                                    |board| {
                                        if let Some(card) = board
                                            .columns
                                            .iter_mut()
                                            .find(|item| item.id == column)
                                            .and_then(|column| {
                                                column.cards.iter_mut().find(|item| item.id == card)
                                            })
                                            && !card.links.contains(&link)
                                        {
                                            card.links.push(link.clone());
                                        }
                                    },
                                    cx,
                                );
                                s.close_board(w, cx);
                            },
                        )
                        .h(px(42.))
                        .justify_start(),
                    );
                }
                content = content
                    .child(results)
                    .child(ui::row().justify_end().child(close));
            }
            Edit::DeleteColumn(_)
            | Edit::DeleteBoard
            | Edit::DeleteCard(_, _)
            | Edit::UnlinkCanvas(_, _) => {
                let unlink_canvas = matches!(edit, Edit::UnlinkCanvas(..));
                let (title, column, card) = match edit {
                    Edit::DeleteColumn(id) => (
                        self.t(
                            "Usunąć kolumnę i jej karty?",
                            "Delete column and its cards?",
                        ),
                        Some(id.clone()),
                        None,
                    ),
                    Edit::DeleteCard(column, card) => (
                        self.t("Usunąć kartę?", "Delete card?"),
                        Some(column.clone()),
                        Some(card.clone()),
                    ),
                    Edit::UnlinkCanvas(column, card) => (
                        self.t("Usunąć canvas z karty?", "Remove canvas from card?"),
                        Some(column.clone()),
                        Some(card.clone()),
                    ),
                    _ => (self.t("Usunąć tablicę?", "Delete board?"), None, None),
                };
                content = content.child(
                    ui::row()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .pl_1()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(close)
                        .child(
                            ui::tip_btn(
                                cx,
                                "confirm-delete",
                                ui::icon(ui::I::Trash),
                                self.t("Usuń", "Delete"),
                                move |s, w, cx| {
                                    if let Some(column_id) = &column {
                                        s.update_board(
                                            |board| {
                                                if let Some(card_id) = &card {
                                                    if let Some(column) = board
                                                        .columns
                                                        .iter_mut()
                                                        .find(|column| column.id == *column_id)
                                                    {
                                                        if unlink_canvas {
                                                            if let Some(card) = column
                                                                .cards
                                                                .iter_mut()
                                                                .find(|card| card.id == *card_id)
                                                            {
                                                                card.canvas_id = None;
                                                            }
                                                        } else {
                                                            column
                                                                .cards
                                                                .retain(|card| card.id != *card_id);
                                                        }
                                                    }
                                                } else {
                                                    board
                                                        .columns
                                                        .retain(|column| column.id != *column_id);
                                                }
                                            },
                                            cx,
                                        );
                                    } else {
                                        s.update_board(|board| board.columns.clear(), cx);
                                        if let Some(session) = &s.board
                                            && let Some(draft) = s.draft.as_mut()
                                        {
                                            draft.media.retain(|m| m.id != session.media_id);
                                            draft.media_changed = true;
                                            draft.body.update(cx, |ed, cx| {
                                                ed.remove_media(&session.media_id, w, cx)
                                            });
                                        }
                                    }
                                    s.close_board(w, cx);
                                },
                            )
                            .size(px(30.))
                            .px_0()
                            .bg(c.peach)
                            .text_color(c.red),
                        ),
                );
            }
        }
        content
    }
}

#[cfg(test)]
mod tests {
    use super::{board_inner_width, board_visible_columns};
    use crate::editor::{NOTE_TEXT_MAX_W, NOTE_WIDE_MAX_W};

    #[test]
    fn board_width_expands_on_wide_screens() {
        let narrow = board_inner_width(780., NOTE_WIDE_MAX_W, 0., true);
        let default_win = board_inner_width(1100., NOTE_WIDE_MAX_W, 0., true);
        let wide = board_inner_width(1600., NOTE_WIDE_MAX_W, 0., true);
        let nested = board_inner_width(1600., NOTE_TEXT_MAX_W, 26., true);

        assert_eq!(narrow, 660.);
        assert_eq!(default_win, 980.);
        assert_eq!(wide, 1312.);
        assert_eq!(nested, 746.);

        assert_eq!(board_visible_columns(narrow, 4, 190., 8.), 3);
        assert_eq!(board_visible_columns(default_win, 4, 190., 8.), 4);
        assert_eq!(board_visible_columns(wide, 6, 190., 8.), 6);
        assert_eq!(board_visible_columns(wide, 3, 190., 8.), 3);
    }
}
