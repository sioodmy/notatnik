use super::*;
use chrono::Days;
use gpui_component::input::{Textarea, TextareaState};
use gpui_kit_assets::IconName as I;
use notatnik_core::routines::{ItemEdit, Routine, RoutineItem, is_placed};
use std::{cell::Cell, rc::Rc};
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq, Hash)]
enum RoutineLocation {
    Legacy,
    Draft(String),
    Note { note_id: String, media_id: String },
}

impl RoutineLocation {
    fn check_key(&self, item_id: Uuid) -> (Option<Uuid>, Uuid) {
        let note_id = match self {
            Self::Note { note_id, .. } => Uuid::parse_str(note_id).ok(),
            _ => None,
        };
        (note_id, item_id)
    }
}

enum RoutineFormTarget {
    Legacy(String),
    Draft(Option<String>),
}

fn read_routine(media: &Media) -> Option<Routine> {
    (media.kind == "routine").then_some(())?;
    Routine::parse(media.text.as_deref()?)
}

struct QuickCapture {
    book_id: String,
    book_name: String,
    text: String,
    audio: Option<Media>,
}

enum QuickStatus {
    Saving(QuickCapture),
    Failed(QuickCapture),
    Saved {
        book_name: String,
        id: Option<String>,
        at: Instant,
    },
}

pub struct Home {
    pub active: bool,
    pub inbox: bool,
    pub day: NaiveDate,
    pub upcoming: Vec<Hit>,
    pub upcoming_id: u64,
    pub upcoming_pending: bool,
    pub upcoming_error: bool,
    pub checks_pending: HashMap<(Option<Uuid>, Uuid), (NaiveDate, bool)>,
    routine_history: HashSet<(RoutineLocation, Uuid)>,
    pub search_anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub search_origin: Option<Bounds<Pixels>>,
    pub search_return: Option<Bounds<Pixels>>,
    quick: Entity<TextareaState>,
    quick_book: Option<String>,
    quick_status: Option<QuickStatus>,
    quick_attempt: u64,
    pub recording: bool,
    pub finishing: bool,
    pub clip: Option<Media>,
    routine: Option<RoutineFormTarget>,
    items: Vec<(Option<String>, Field)>,
    delete_routine: bool,
    filing: Option<String>,
    file_target: Option<String>,
}

impl Home {
    pub fn new(w: &mut Window, cx: &mut Cx) -> Self {
        Self {
            active: true,
            inbox: false,
            day: Local::now().date_naive(),
            upcoming: Vec::new(),
            upcoming_id: 0,
            upcoming_pending: true,
            upcoming_error: false,
            checks_pending: HashMap::new(),
            routine_history: HashSet::new(),
            search_anchor: Rc::default(),
            search_origin: None,
            search_return: None,
            quick: cx.new(|cx| TextareaState::new(w, cx).placeholder("…").auto_grow(3, 5)),
            quick_book: None,
            quick_status: None,
            quick_attempt: 0,
            recording: false,
            finishing: false,
            clip: None,
            routine: None,
            items: Vec::new(),
            delete_routine: false,
            filing: None,
            file_target: None,
        }
    }

    pub fn reset_panel(&mut self) {
        self.items.clear();
        self.delete_routine = false;
        self.routine = None;
        self.filing = None;
        self.file_target = None;
        self.search_origin = None;
        self.search_return = None;
    }

    pub fn quick_pending(&self) -> bool {
        matches!(self.quick_status, Some(QuickStatus::Saving(_)))
    }

    fn quick_ready(&self) -> bool {
        matches!(self.quick_status, None | Some(QuickStatus::Saved { .. }))
    }

    fn quick_has_content(&self, cx: &Cx) -> bool {
        !self.quick.read(cx).value().trim().is_empty() || self.clip.is_some()
    }

    fn take_failed_quick(&mut self) -> Option<QuickCapture> {
        if matches!(self.quick_status, Some(QuickStatus::Failed(_)))
            && let Some(QuickStatus::Failed(capture)) = self.quick_status.take()
        {
            return Some(capture);
        }
        None
    }

    pub fn finish_quick(&mut self, saved: bool, id: Option<String>) {
        if self.quick_pending()
            && let Some(QuickStatus::Saving(capture)) = self.quick_status.take()
        {
            self.quick_status = Some(if saved {
                QuickStatus::Saved {
                    book_name: capture.book_name,
                    id,
                    at: Instant::now(),
                }
            } else {
                QuickStatus::Failed(capture)
            });
        }
    }
}

impl Notebook {
    pub fn show_home(&mut self, cx: &mut Cx) {
        self.select(None);
        self.home.active = true;
        self.home.routine_history.clear();
        self.refresh_upcoming(cx);
    }

    pub fn show_inbox(&mut self, id: String) {
        self.select(Some(id));
        self.home.inbox = true;
    }

    pub fn refresh_upcoming(&mut self, cx: &mut Cx) {
        self.home.day = Local::now().date_naive();
        self.home.upcoming_id += 1;
        self.home.upcoming_pending = true;
        self.home.upcoming_error = false;
        self.command(
            Effect::Upcoming(self.home.upcoming_id),
            json!({
                "op": "upcoming", "day": self.home.day.to_string(),
            }),
            cx,
        );
    }

    fn capture_book(&self) -> Option<&Book> {
        if self.home.inbox {
            return self.active().filter(|book| !book.read_only);
        }
        self.home
            .quick_book
            .as_deref()
            .and_then(|id| self.book(id))
            .or_else(|| self.db.quick_book.as_deref().and_then(|id| self.book(id)))
            .filter(|book| !book.read_only)
            .or_else(|| self.db.books.iter().find(|book| !book.read_only))
    }

    pub fn observe_quick_field(&self, w: &mut Window, cx: &mut Cx) {
        let has_text = Cell::new(false);
        cx.subscribe_in(
            &self.home.quick,
            w,
            move |_, field, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let ready = !field.read(cx).value().trim().is_empty();
                    if has_text.replace(ready) != ready {
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn update_quick_placeholder(&mut self, w: &mut Window, cx: &mut Cx) {
        let hint = self.t("Co chcesz zapamiętać?", "What do you want to remember?");
        self.home
            .quick
            .update(cx, |field, cx| field.set_placeholder(hint, w, cx));
    }

    pub fn quick_key(&mut self, key: &str, ctrl: bool, w: &mut Window, cx: &mut Cx) -> bool {
        if self.panel != Panel::None
            || self.draft.is_some()
            || !(self.home.active || self.home.inbox)
        {
            return false;
        }
        if ctrl && key == "k" && self.home.active {
            self.launch_home_search(w, cx);
        } else if ctrl && key == "enter" && self.home.quick.read(cx).focus_handle(cx).is_focused(w)
        {
            self.capture_quick(w, cx);
        } else {
            return false;
        }
        true
    }

    fn launch_home_search(&mut self, w: &mut Window, cx: &mut Cx) {
        self.home.search_return = None;
        self.home.search_origin = self.home.search_anchor.get();
        self.show(Panel::Search, w, cx);
    }

    pub fn capture_quick(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(book) = self.capture_book() else {
            return;
        };
        if self.home.recording || !self.home.quick_ready() || !self.home.quick_has_content(cx) {
            return;
        }
        let capture = QuickCapture {
            book_id: book.id.clone(),
            book_name: book.name.clone(),
            text: self.home.quick.read(cx).value().to_string(),
            audio: self.home.clip.take(),
        };
        self.home
            .quick
            .update(cx, |field, cx| field.set_value("", w, cx));
        self.send_quick(capture, cx);
    }

    fn send_quick(&mut self, capture: QuickCapture, cx: &mut Cx) {
        let job = Job::CaptureQuick {
            book_id: capture.book_id.clone(),
            text: capture.text.clone(),
            audio: capture.audio.clone(),
        };
        self.home.quick_attempt += 1;
        self.home.quick_status = Some(QuickStatus::Saving(capture));
        self.send(Effect::CaptureQuick, job, cx);
    }

    fn toggle_quick_recording(&mut self) {
        if self.home.recording {
            if self.player.recording && !self.home.finishing {
                self.home.finishing = true;
                self.sound(audio::Action::Finish);
            }
        } else if self.home.clip.is_none() && self.home.quick_ready() {
            self.home.recording = true;
            self.sound(audio::Action::Record);
        }
    }

    pub fn stop_quick_recording(&mut self) {
        if self.home.recording {
            self.home.recording = false;
            self.home.finishing = false;
            self.sound(audio::Action::Stop);
        }
    }

    pub fn edit_draft_routine(&mut self, media_id: Option<String>, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return;
        };
        let routine = media_id
            .as_ref()
            .and_then(|id| draft.media.iter().find(|media| &media.id == id))
            .and_then(read_routine);
        if media_id.is_some() && routine.is_none() {
            return;
        }
        self.begin_routine(RoutineFormTarget::Draft(media_id), routine.as_ref(), w, cx);
    }

    fn begin_routine(
        &mut self,
        target: RoutineFormTarget,
        routine: Option<&Routine>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let title = routine.map_or("", |routine| routine.title.as_str());
        self.form = input(
            title,
            self.t("Np. Poranna rutyna", "e.g. Morning routine"),
            false,
            w,
            cx,
        );
        let hint = self.t("Nazwa czynności", "Item name");
        self.home.items = routine
            .into_iter()
            .flat_map(|routine| &routine.items)
            .filter(|item| item.archived_on.is_none())
            .map(|item| {
                (
                    Some(item.id.to_string()),
                    input(&item.label, hint, false, w, cx),
                )
            })
            .collect();
        self.home.routine = Some(target);
        self.home.delete_routine = false;
        self.panel = Panel::Routine;
        self.form.update(cx, |field, cx| field.focus(w, cx));
    }

    pub fn save_routine(&mut self, w: &mut Window, cx: &mut Cx) {
        let title = self.form.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return;
        }
        let items: Vec<_> = self
            .home
            .items
            .iter()
            .filter_map(|(id, field)| {
                let label = field.read(cx).value().trim().to_owned();
                (!label.is_empty()).then_some(ItemEdit {
                    id: id.as_deref().and_then(|id| Uuid::parse_str(id).ok()),
                    label,
                })
            })
            .collect();
        let day = Local::now().date_naive();
        match self.home.routine.as_ref() {
            Some(RoutineFormTarget::Legacy(id)) => {
                self.command(Effect::HomeEdit, json!({
                    "op":"saveRoutine", "id":id, "title":title, "items":items, "day":day.to_string(),
                }), cx);
            }
            Some(RoutineFormTarget::Draft(media_id)) => {
                let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
                    return;
                };
                let existing = media_id
                    .as_ref()
                    .and_then(|id| draft.media.iter_mut().find(|media| &media.id == id));
                if media_id.is_some() && existing.is_none() {
                    return;
                }
                let result = Routine::edited(
                    existing.as_deref().and_then(read_routine),
                    title,
                    items,
                    day,
                )
                .and_then(|routine| Ok((routine.title.clone(), serde_json::to_string(&routine)?)));
                match result {
                    Ok((title, text)) => {
                        if let Some(media) = existing {
                            media.title = title;
                            media.text = Some(text.into());
                        } else {
                            let id = Uuid::new_v4().simple().to_string();
                            draft.media.push(Media {
                                id: id.clone(),
                                kind: "routine".into(),
                                title,
                                text: Some(text.into()),
                                files: Vec::new(),
                                peaks: Vec::new(),
                                pages: None,
                                transcript: None,
                                duration_secs: None,
                                recorded_at: None,
                                audio_policy: None,
                                pdf_annotations: Vec::new(),
                            });
                            draft
                                .body
                                .update(cx, |editor, cx| editor.insert_media(id, w, cx));
                        }
                        draft.media_changed = true;
                        self.dismiss(w, cx);
                    }
                    Err(error) => {
                        self.message = Some(error.to_string());
                        cx.notify();
                    }
                }
            }
            None => {}
        }
    }

    fn delete_routine(&mut self, w: &mut Window, cx: &mut Cx) {
        if !self.home.delete_routine {
            self.home.delete_routine = true;
            return;
        }
        match self.home.routine.as_ref() {
            Some(RoutineFormTarget::Legacy(id)) => {
                self.command(Effect::HomeEdit, json!({"op":"deleteRoutine","id":id}), cx);
            }
            Some(RoutineFormTarget::Draft(Some(id))) => {
                if let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) {
                    draft.media.retain(|media| &media.id != id);
                    draft
                        .body
                        .update(cx, |editor, cx| editor.remove_media(id, w, cx));
                    draft.media_changed = true;
                }
                self.dismiss(w, cx);
            }
            _ => {}
        }
    }

    fn can_edit_routine(&self) -> bool {
        matches!(
            self.home.routine,
            Some(RoutineFormTarget::Legacy(_) | RoutineFormTarget::Draft(Some(_)))
        )
    }

    fn home_card(&self) -> Div {
        let c = self.colors();
        col()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(px(18.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
    }

    fn home_heading(&self, label: &'static str) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(17.))
            .child(label)
    }

    fn home_search_label(&self) -> Div {
        let c = self.colors();
        row()
            .w_full()
            .gap_2()
            .text_color(c.dim)
            .child(icon(I::Search).size(px(17.)))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(self.t("Szukaj w notatkach…", "Search notes…")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .px_2()
                    .rounded_md()
                    .border_1()
                    .border_color(c.line)
                    .child("Ctrl + K"),
            )
    }

    fn home_search(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let anchor = self.home.search_anchor.clone();
        let morphing = (self.panel == Panel::Search && self.home.search_origin.is_some())
            || self.home.search_return.is_some();
        row()
            .relative()
            .w_full()
            .h(px(44.))
            .child(
                canvas(
                    move |bounds, _, _| anchor.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                btn_plain(cx, "home-search", self.home_search_label(), |s, w, cx| {
                    s.launch_home_search(w, cx)
                })
                .size_full()
                .px_3()
                .rounded(px(12.))
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .aria_label(self.t("Szukaj w notatkach", "Search notes"))
                .aria_keyshortcuts("Control+K")
                .hover(|b| b.border_color(c.red).bg(c.wash))
                .tab_index(0)
                .focus_visible(|b| b.border_color(c.red))
                .when(morphing, |b| b.opacity(0.)),
            )
    }

    pub fn home_search_morph(
        &self,
        origin: Bounds<Pixels>,
        progress: f32,
        w: &Window,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let modal = Self::unified_search_size(w);
        let x = (w.viewport_size().width - modal.width) / 2.;
        let y = (w.viewport_size().height * 0.15).min(px(120.));
        let blend = |from: Pixels, to: Pixels| from + (to - from) * progress;
        let shell = col()
            .absolute()
            .left(blend(origin.origin.x, x))
            .top(blend(origin.origin.y, y))
            .w(blend(origin.size.width, modal.width))
            .h(blend(origin.size.height, modal.height + px(112.)))
            .rounded(blend(px(12.), px(20.)))
            .overflow_hidden()
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_lg()
            .child(
                row()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(43.))
                    .px_3()
                    .opacity((1. - progress * 2.8).max(0.))
                    .child(self.home_search_label()),
            );
        if self.panel == Panel::Search {
            shell.child(
                div()
                    .opacity((progress * 1.65 - 0.65).clamp(0., 1.))
                    .child(self.unified_search_modal(w, cx)),
            )
        } else {
            // The input entity is already dismissed. Only its surface returns to Today.
            shell.child(
                col()
                    .absolute()
                    .top(px(50.))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .opacity(progress * 0.65)
                    .border_t_1()
                    .border_color(c.line),
            )
        }
    }

    fn quick_composer(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let target = self.capture_book();
        let ready = self.home.quick_ready();
        let available = target.is_some() && !self.home.recording && ready;
        let has_content = self.home.quick_has_content(cx);
        let destination = target.map_or_else(
            || {
                self.t("Brak notatnika z edycją", "No writable notebook")
                    .to_owned()
            },
            |book| book.name.clone(),
        );
        let inbox = target
            .filter(|_| !self.home.inbox)
            .map(|book| book.id.clone());
        let count = inbox.as_ref().map_or(0, |id| {
            self.db.inbox.iter().filter(|n| &n.book_id == id).count()
        });
        let destination = row()
            .min_w_0()
            .gap_2()
            .when_some(target, |r, book| r.child(book_icon(&book.color)))
            .child(self.caption(destination).truncate());
        let destination = if !self.home.inbox
            && self
                .db
                .books
                .iter()
                .filter(|book| !book.read_only)
                .nth(1)
                .is_some()
        {
            btn_plain(
                cx,
                "quick-destination",
                destination.child(icon(I::ChevronDown).size(px(13.))),
                |s, w, cx| {
                    if !s.home.recording {
                        s.panel = Panel::QuickDestination;
                        s.focus.focus(w, cx);
                    }
                },
            )
            .min_w_0()
            .flex_shrink_1()
            .text_color(c.dim)
            .hover(|b| b.bg(c.wash))
            .tab_index(0)
            .focus_visible(|b| b.bg(c.wash))
            .px_1()
            .into_any_element()
        } else {
            destination.into_any_element()
        };
        let title = self.t("Szybka notatka", "Quick note");
        self.home_card()
            .p(px(18.))
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .child(self.home_heading(title))
                    .when_some(inbox, |r, id| {
                        r.child(
                            btn_plain(
                                cx,
                                "quick-inbox",
                                row()
                                    .gap_2()
                                    .child(icon(I::Inbox).size(px(15.)))
                                    .child(self.t("Skrzynka", "Inbox"))
                                    .when(count > 0, |r| {
                                        r.child(
                                            div()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(c.wash)
                                                .text_size(px(12.))
                                                .text_color(c.ink)
                                                .child(count.to_string()),
                                        )
                                    }),
                                move |s, _, _| s.show_inbox(id.clone()),
                            )
                            .h(px(34.))
                            .text_color(c.dim)
                            .hover(|b| b.bg(c.wash))
                            .tab_index(0)
                            .focus_visible(|b| b.bg(c.wash)),
                        )
                    }),
            )
            .child(
                Textarea::new(&self.home.quick)
                    .aria_label(title)
                    .disabled(target.is_none())
                    .bg(c.wash)
                    .rounded(px(10.)),
            )
            .when_some(self.home.clip.as_ref(), |card, clip| {
                card.child(
                    row()
                        .gap_2()
                        .child(icon(I::Mic).size(px(15.)).text_color(c.red))
                        .child(div().flex_1().child(format!(
                            "{} · {}:{:02}",
                            clip.title,
                            clip.duration_secs.unwrap_or_default() / 60,
                            clip.duration_secs.unwrap_or_default() % 60
                        )))
                        .child(tip_btn(
                            cx,
                            "remove-quick-audio",
                            icon(I::X),
                            self.t("Usuń nagranie", "Remove recording"),
                            |s, _, _| {
                                s.home.clip = None;
                            },
                        )),
                )
            })
            .child(
                row()
                    .gap_2()
                    .child(destination)
                    .child(space())
                    .when(self.home.clip.is_none() && target.is_some() && ready, |r| {
                        r.child(
                            tip_btn(
                                cx,
                                "record-quick",
                                icon(if self.home.recording {
                                    I::Square
                                } else {
                                    I::Mic
                                })
                                .size(px(16.)),
                                if self.home.recording {
                                    self.t("Zakończ nagranie", "Finish recording")
                                } else {
                                    self.t("Nagraj głosówkę", "Record voice note")
                                },
                                |s, _, _| s.toggle_quick_recording(),
                            )
                            .size(px(36.))
                            .px_0()
                            .border_1()
                            .border_color(c.line)
                            .tab_index(0)
                            .focus_visible(|b| b.border_color(c.red))
                            .when(self.home.recording, |b| b.text_color(c.red).bg(c.peach)),
                        )
                    })
                    .child(if available && has_content {
                        self.strong(tip_btn(
                            cx,
                            "save-quick",
                            self.t("Zapisz", "Save"),
                            "Ctrl+Enter",
                            |s, w, cx| s.capture_quick(w, cx),
                        ))
                        .h(px(36.))
                        .tab_index(0)
                        .focus_visible(|b| b.bg(c.red))
                        .into_any_element()
                    } else {
                        row()
                            .h(px(36.))
                            .flex_none()
                            .rounded(px(8.))
                            .bg(c.wash)
                            .text_color(c.dim)
                            .font_weight(FontWeight::SEMIBOLD)
                            .px_4()
                            .child(self.t("Zapisz", "Save"))
                            .into_any_element()
                    }),
            )
            .when(self.home.recording, |card| {
                card.child(self.caption(if self.home.finishing {
                    self.t("Zapisywanie…", "Preparing…")
                } else {
                    self.t("Nagrywanie…", "Recording…")
                }))
            })
            .when_some(self.quick_feedback(has_content, cx), |card, feedback| {
                card.child(feedback)
            })
    }

    fn quick_feedback(&self, has_content: bool, cx: &Cx) -> Option<AnyElement> {
        let c = self.colors();
        let feedback = row().gap_2().rounded(px(9.)).px_2().min_h(px(30.));
        let attempt = self.home.quick_attempt;
        let (stage, feedback) = match self.home.quick_status.as_ref()? {
            QuickStatus::Saving(_) => (
                "saving",
                feedback
                    .bg(c.wash)
                    .child(icon(I::ArrowUp).size(px(15.)).text_color(c.dim))
                    .child(self.caption(self.t("Zapisywanie w tle…", "Saving in the background…"))),
            ),
            QuickStatus::Saved { book_name, .. } => (
                "saved",
                feedback
                    .bg(c.peach)
                    .text_color(c.red)
                    .child(icon(I::Check).size(px(15.)))
                    .child(div().text_size(px(13.)).child(format!(
                        "{} · {book_name}",
                        self.t("Zapisano w skrzynce", "Saved to inbox"),
                    ))),
            ),
            QuickStatus::Failed(capture) => (
                "failed",
                feedback
                    .bg(c.peach)
                    .flex_wrap()
                    .child(self.caption(self.t(
                        "Nie zapisano szybkiej notatki.",
                        "Quick note couldn’t be saved.",
                    )))
                    .when(self.writable(&capture.book_id), |bar| {
                        bar.child(
                            btn_plain(cx, "retry-quick", self.t("Ponów", "Retry"), |s, _, cx| {
                                if let Some(capture) = s.home.take_failed_quick() {
                                    s.send_quick(capture, cx);
                                }
                            })
                            .text_color(c.red)
                            .tab_index(0),
                        )
                    })
                    .when(!has_content, |bar| {
                        bar.child(
                            btn_plain(
                                cx,
                                "recover-quick",
                                self.t("Przywróć do pola", "Restore to editor"),
                                |s, w, cx| {
                                    if !s.home.quick_has_content(cx)
                                        && let Some(capture) = s.home.take_failed_quick()
                                    {
                                        s.home.quick.update(cx, |field, cx| {
                                            field.set_value(capture.text, w, cx)
                                        });
                                        s.home.clip = capture.audio;
                                    }
                                },
                            )
                            .text_color(c.red)
                            .tab_index(0),
                        )
                    }),
            ),
        };
        Some(if cx.reduce_motion() {
            feedback.into_any_element()
        } else {
            motion::appear(feedback, format!("quick-{stage}-{attempt}"), 7.).into_any_element()
        })
    }

    fn routine_checked(
        &self,
        routine: &Routine,
        item: &RoutineItem,
        day: NaiveDate,
        location: &RoutineLocation,
    ) -> bool {
        self.home
            .checks_pending
            .get(&location.check_key(item.id))
            .filter(|(pending_day, _)| *pending_day == day)
            .map_or_else(
                || {
                    routine
                        .checks
                        .get(&day)
                        .is_some_and(|ids| ids.contains(&item.id))
                },
                |(_, checked)| *checked,
            )
    }

    fn routine_check(
        &self,
        routine: &Routine,
        item: &RoutineItem,
        location: &RoutineLocation,
        writable: bool,
        cx: &Cx,
    ) -> Button {
        let c = self.colors();
        let today = Local::now().date_naive();
        let checked = self.routine_checked(routine, item, today, location);
        let (id, item_id) = (routine.id, item.id);
        let location = location.clone();
        btn(
            cx,
            format!("routine-check-{item_id}"),
            row()
                .w_full()
                .gap_2()
                .child(
                    row()
                        .size(px(19.))
                        .justify_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if checked { c.red } else { c.dim })
                        .when(checked, |mark| {
                            mark.bg(c.peach)
                                .child(icon(I::Check).size(px(13.)).text_color(c.red))
                        }),
                )
                .child(div().min_w_0().flex_1().child(item.label.clone())),
            move |s, _, cx| {
                if !writable {
                    return;
                }
                if let RoutineLocation::Draft(media_id) = &location {
                    if let Some(draft) = s.draft.as_mut().filter(|draft| !draft.read_only)
                        && let Some(media) =
                            draft.media.iter_mut().find(|media| &media.id == media_id)
                        && let Some(mut routine) = read_routine(media)
                        && routine.set_checked(item_id, today, !checked).is_ok()
                        && let Ok(text) = serde_json::to_string(&routine)
                    {
                        media.text = Some(text.into());
                        draft.media_changed = true;
                    }
                    return;
                }
                let key = location.check_key(item_id);
                if s.home.checks_pending.contains_key(&key) {
                    return;
                }
                let (note_id, media_id) = match &location {
                    RoutineLocation::Note { note_id, media_id } => (Some(note_id), Some(media_id)),
                    _ => (None, None),
                };
                s.home.checks_pending.insert(key, (today, !checked));
                s.command(
                    Effect::RoutineCheck(key),
                    json!({
                        "op":"checkRoutine", "id":id, "itemId":item_id, "checked":!checked,
                        "day":today.to_string(), "noteId":note_id, "mediaId":media_id,
                    }),
                    cx,
                );
            },
        )
        .flex_1()
        .min_w_0()
        .h_auto()
        .min_h(px(36.))
        .py_1()
        .px_1()
        .justify_start()
        .role(Role::CheckBox)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .when(writable, |b| {
            b.tab_index(0).focus_visible(|b| b.bg(c.peach))
        })
        .when(!writable, |b| b.cursor_default())
        .when(checked, |b| b.text_color(c.dim))
    }

    fn routine_card(
        &self,
        routine: &Routine,
        location: RoutineLocation,
        writable: bool,
        source: Option<(&Note, &Book)>,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let items: Vec<_> = routine
            .items
            .iter()
            .filter(|item| item.archived_on.is_none() && item.applies_on(Local::now().date_naive()))
            .collect();
        let edit_location = location.clone();
        let id = routine.id.to_string();
        let edit = tip_btn(
            cx,
            format!("edit-routine-{id}"),
            icon(I::Ellipsis).size(px(17.)),
            self.t("Edytuj rutynę", "Edit routine"),
            move |s, w, cx| match &edit_location {
                RoutineLocation::Legacy => {
                    let routine =
                        s.db.routines
                            .iter()
                            .find(|routine| routine.id.to_string() == id)
                            .cloned();
                    s.begin_routine(
                        RoutineFormTarget::Legacy(id.clone()),
                        routine.as_ref(),
                        w,
                        cx,
                    );
                }
                RoutineLocation::Draft(media_id) => {
                    s.edit_draft_routine(Some(media_id.clone()), w, cx)
                }
                RoutineLocation::Note { note_id, media_id } => {
                    if let Some(note) = s.note(note_id).cloned() {
                        s.edit(note, None, w, cx);
                        s.edit_draft_routine(Some(media_id.clone()), w, cx);
                    }
                }
            },
        )
        .size(px(30.))
        .px_0()
        .text_color(c.dim)
        .aria_label(self.t("Edytuj rutynę", "Edit routine"))
        .tab_index(0)
        .focus_visible(|b| b.bg(c.peach));
        let mut card = self.home_card().gap_2();
        if let [item] = items.as_slice()
            && item.label == routine.title
        {
            card = card.child(
                row()
                    .gap_2()
                    .child(self.routine_check(routine, item, &location, writable, cx))
                    .when(writable, |header| header.child(edit)),
            );
        } else {
            let done = items
                .iter()
                .filter(|item| {
                    self.routine_checked(routine, item, Local::now().date_naive(), &location)
                })
                .count();
            card = card
                .child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(routine.title.clone()),
                        )
                        .when(!items.is_empty(), |header| {
                            header.child(
                                self.caption(format!("{done}/{}", items.len()))
                                    .px_2()
                                    .rounded_md()
                                    .bg(c.wash)
                                    .when(done == items.len(), |el| el.text_color(c.red)),
                            )
                        })
                        .when(writable, |header| header.child(edit)),
                )
                .when(items.is_empty(), |card| {
                    card.child(
                        self.caption(self.t("Brak czynności na dziś.", "No steps for today.")),
                    )
                });
            for item in items {
                card = card
                    .child(row().child(self.routine_check(routine, item, &location, writable, cx)));
            }
        }
        let on_home = source.is_some() || matches!(location, RoutineLocation::Legacy);
        let card = card.when_some(source, |card, (note, book)| {
            let id = note.id.clone();
            let line = match &location {
                RoutineLocation::Note { media_id, .. } => {
                    let marker = format!("!{{{media_id}}}");
                    note.body
                        .lines()
                        .position(|line| line.trim() == marker)
                        .map(|row| row + 1)
                }
                _ => None,
            };
            let title = if note.title.is_empty() {
                self.t("Bez tytułu", "Untitled")
            } else {
                &note.title
            };
            card.child(
                btn(
                    cx,
                    format!("routine-source-{id}-{}", routine.id),
                    row()
                        .gap_2()
                        .min_w_0()
                        .child(book_icon(&book.color))
                        .child(div().truncate().child(format!("{} / {title}", book.name))),
                    move |s, w, cx| {
                        if let Some(note) = s.note(&id).cloned() {
                            s.edit(note, line, w, cx);
                        }
                    },
                )
                .min_w_0()
                .justify_start()
                .h(px(26.))
                .text_size(px(12.))
                .text_color(c.dim)
                .tab_index(0)
                .focus_visible(|b| b.bg(c.peach)),
            )
        });
        if !on_home {
            return card.child(self.routine_grid(routine, &location));
        }
        let key = (location.clone(), routine.id);
        let expanded = self.home.routine_history.contains(&key);
        card.child(
            btn_plain(
                cx,
                format!("routine-history-{}", routine.id),
                row()
                    .gap_2()
                    .child(
                        icon(if expanded {
                            I::ChevronUp
                        } else {
                            I::ChevronDown
                        })
                        .size(px(14.)),
                    )
                    .child(self.t("Historia rutyny", "Routine history")),
                move |s, _, _| {
                    if !s.home.routine_history.remove(&key) {
                        s.home.routine_history.insert(key.clone());
                    }
                },
            )
            .h(px(32.))
            .justify_start()
            .text_size(px(13.))
            .text_color(c.dim)
            .aria_expanded(expanded)
            .hover(|b| b.bg(c.wash))
            .tab_index(0)
            .focus_visible(|b| b.bg(c.peach)),
        )
        .when(expanded, |card| {
            card.child(self.routine_grid(routine, &location))
        })
    }

    pub fn note_routine_widget(
        &self,
        media: &Media,
        note: &Note,
        in_editor: bool,
        cx: &Cx,
    ) -> Stateful<Div> {
        let widget = col().id(format!("routine-widget-{}", media.id)).w_full();
        let Some(routine) = read_routine(media) else {
            return widget;
        };
        let location = if in_editor {
            RoutineLocation::Draft(media.id.clone())
        } else {
            RoutineLocation::Note {
                note_id: note.id.clone(),
                media_id: media.id.clone(),
            }
        };
        widget.child(self.routine_card(&routine, location, self.writable(&note.book_id), None, cx))
    }

    fn routine_grid(&self, routine: &Routine, location: &RoutineLocation) -> Div {
        let c = self.colors();
        let today = Local::now().date_naive();
        let monday = today - Days::new(today.weekday().num_days_from_monday() as u64 + 15 * 7);
        let mut grid = row().gap(px(4.));
        for week in 0..16 {
            let mut column = col().gap(px(4.));
            for weekday in 0..7 {
                let day = monday + Days::new(week * 7 + weekday);
                let mut square = div().size(px(9.)).rounded(px(2.5)).flex_none();
                if day <= today {
                    let total = routine.items.iter().filter(|i| i.applies_on(day)).count();
                    let checked = if day == today {
                        routine
                            .items
                            .iter()
                            .filter(|item| self.routine_checked(routine, item, day, location))
                            .count()
                    } else {
                        routine.checks.get(&day).map_or(0, |ids| ids.len())
                    };
                    let label = format!("{} · {checked}/{total}", self.format_agenda_heading(day));
                    square = square
                        .bg(if checked == 0 {
                            c.wash
                        } else {
                            c.red.opacity(
                                0.24 + 0.76 * (checked as f32 / total.max(1) as f32).min(1.),
                            )
                        })
                        .when(day == today, |cell| cell.border_1().border_color(c.red));
                    column = column.child(
                        square
                            .id(format!("routine-day-{}-{day}", routine.id))
                            .tooltip(move |w, cx| {
                                gpui_component::tooltip::Tooltip::new(label.clone()).build(w, cx)
                            }),
                    );
                } else {
                    column = column.child(square);
                }
            }
            grid = grid.child(column);
        }
        col()
            .gap_2()
            .mt_2()
            .pt_3()
            .border_t_1()
            .border_color(c.line)
            .child(
                self.caption(self.t("Ostatnie 16 tygodni", "Last 16 weeks"))
                    .text_size(px(11.)),
            )
            .child(grid)
    }

    fn upcoming_card(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let today = self.home.day.to_string();
        let tomorrow = self.home.day.succ_opt().map(|day| day.to_string());
        let mut card = self
            .home_card()
            .p(px(18.))
            .child(self.home_heading(self.t("Najbliższe terminy", "Upcoming events")));
        let mut count = 0;
        for (index, hit) in self.home.upcoming.iter().enumerate() {
            let Some(note) = self.note(&hit.id) else {
                continue;
            };
            if count == 5 {
                break;
            }
            let hit = hit.clone();
            let title = if note.title.trim().is_empty() {
                self.t("Bez tytułu", "Untitled").to_owned()
            } else {
                note.title.clone()
            };
            let date = if hit.date == today {
                self.t("Dzisiaj", "Today").to_owned()
            } else if tomorrow.as_deref() == Some(&hit.date) {
                self.t("Jutro", "Tomorrow").to_owned()
            } else {
                NaiveDate::parse_from_str(&hit.date, "%Y-%m-%d")
                    .map_or_else(|_| hit.date.clone(), |d| d.format("%d.%m").to_string())
            };
            let snippet =
                crate::rich_doc::plain_snippet(&hit.text, &self.db.settings.language, true);
            let snippet = snippet.trim();
            let summary = hit.time_label.as_deref().map_or(snippet, |label| {
                notatnik_core::time_nlp::extract_times_skipping(snippet, &[])
                    .first()
                    .filter(|time| time.start_byte == 0 && time.spec.format_label() == label)
                    .map_or(snippet, |time| {
                        snippet[time.end_byte..].trim_start_matches(|c: char| {
                            c.is_whitespace() || matches!(c, ':' | '–' | '—' | '-' | ',')
                        })
                    })
            });
            let (summary, source) = if summary.is_empty() || summary == title {
                (title, None)
            } else {
                (summary.to_owned(), Some(title))
            };
            card = card.child(
                div().border_t_1().border_color(c.line).pt_1().child(
                    btn_plain(
                        cx,
                        ("home-event", index),
                        row()
                            .gap_3()
                            .w_full()
                            .child(
                                col()
                                    .w(px(90.))
                                    .flex_none()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if hit.date == today {
                                                c.red
                                            } else {
                                                c.ink
                                            })
                                            .child(date),
                                    )
                                    .when_some(hit.time_label.clone(), |date, time| {
                                        date.child(self.caption(time).text_size(px(12.)))
                                    }),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .line_clamp(2)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(summary),
                                    )
                                    .when_some(source, |event, title| {
                                        event.child(self.caption(title).truncate())
                                    }),
                            )
                            .child(icon(I::ChevronRight).size(px(15.)).text_color(c.dim)),
                        move |s, w, cx| s.jump(&hit, w, cx),
                    )
                    .w_full()
                    .h_auto()
                    .min_h(px(48.))
                    .py_2()
                    .px_1()
                    .justify_start()
                    .hover(|b| b.bg(c.wash))
                    .tab_index(0)
                    .focus_visible(|b| b.bg(c.wash)),
                ),
            );
            count += 1;
        }
        if count == 0 {
            card = card.child(if self.home.upcoming_error {
                btn(
                    cx,
                    "retry-upcoming",
                    self.t("Ponów wczytywanie", "Retry loading"),
                    |s, _, cx| s.refresh_upcoming(cx),
                )
                .into_any_element()
            } else {
                self.caption(if self.home.upcoming_pending {
                    self.t("Wczytywanie…", "Loading…")
                } else {
                    self.t(
                        "Brak terminów w najbliższych 7 dniach.",
                        "No events in the next 7 days.",
                    )
                })
                .py_2()
                .into_any_element()
            });
        }
        card.child(
            div().border_t_1().border_color(c.line).pt_2().child(
                btn_plain(
                    cx,
                    "home-calendar",
                    row()
                        .gap_2()
                        .child(icon(I::Calendar).size(px(16.)))
                        .child(self.t("Otwórz kalendarz", "Open calendar"))
                        .child(icon(I::ArrowRight).size(px(14.))),
                    |s, _, cx| {
                        s.select(None);
                        s.agenda = true;
                        s.date = Local::now().date_naive();
                        s.calendar(cx);
                    },
                )
                .justify_start()
                .text_color(c.red)
                .px_1()
                .hover(|b| b.bg(c.wash))
                .tab_index(0)
                .focus_visible(|b| b.bg(c.wash)),
            ),
        )
    }

    pub fn home_view(&self, width: Pixels, cx: &Cx) -> Div {
        let c = self.colors();
        let wide = width >= px(744.);
        let title = row()
            .gap_3()
            .min_w_0()
            .child(
                tip_btn_plain(
                    cx,
                    "home-sidebar",
                    icon(I::PanelLeft).size(px(18.)),
                    if self.collapsed {
                        self.t("Pokaż pasek boczny", "Show sidebar")
                    } else {
                        self.t("Ukryj pasek boczny", "Hide sidebar")
                    },
                    |s, _, _| s.collapsed = !s.collapsed,
                )
                .size(px(38.))
                .px_0()
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .hover(|b| b.bg(c.wash).border_color(c.red))
                .tab_index(0)
                .focus_visible(|b| b.border_color(c.red)),
            )
            .child(
                col()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(34.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.t("Dzisiaj", "Today")),
                    )
                    .child(
                        self.caption(self.format_agenda_heading(self.home.day))
                            .text_size(px(14.)),
                    ),
            );
        let header = col().gap_4().pb_5().border_b_1().border_color(c.line);
        let header = if wide {
            header.child(
                row()
                    .justify_between()
                    .gap_5()
                    .child(title)
                    .child(div().w(px(300.)).child(self.home_search(cx))),
            )
        } else {
            header.child(title).child(self.home_search(cx))
        };
        let mut routines = col()
            .min_w_0()
            .gap_3()
            .child(self.home_heading(self.t("Rutyny", "Routines")).flex_none());
        let mut count = 0;
        for note in self
            .db
            .notes
            .iter()
            .filter(|note| note.conflict_of.is_none())
        {
            let Some(book) = self.book(&note.book_id) else {
                continue;
            };
            for media in &note.media {
                if let Some(routine) = read_routine(media)
                    && is_placed(&note.body, &media.id)
                {
                    count += 1;
                    routines = routines.child(self.routine_card(
                        &routine,
                        RoutineLocation::Note {
                            note_id: note.id.clone(),
                            media_id: media.id.clone(),
                        },
                        !book.read_only,
                        Some((note, book)),
                        cx,
                    ));
                }
            }
        }
        for routine in &self.db.routines {
            count += 1;
            routines =
                routines.child(self.routine_card(routine, RoutineLocation::Legacy, true, None, cx));
        }
        if count == 0 {
            routines = routines.child(self.home_card().child(self.caption(self.t(
                "Dodaj rutynę z menu + w dowolnej notatce.",
                "Add a routine from the + menu in any note.",
            ))));
        }
        let body = if wide {
            row()
                .items_start()
                .gap_5()
                .child(
                    col()
                        .flex_1()
                        .flex_grow(1.45)
                        .min_w_0()
                        .gap_5()
                        .child(self.quick_composer(cx))
                        .child(routines),
                )
                .child(col().flex_1().min_w_0().child(self.upcoming_card(cx)))
        } else {
            col()
                .gap_5()
                .child(self.quick_composer(cx))
                .child(self.upcoming_card(cx))
                .child(routines)
        };
        col()
            .size_full()
            .bg(c.paper.blend(c.wash.opacity(0.33)))
            .child(
                div()
                    .id("home-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        col()
                            .mx_auto()
                            .w_full()
                            .max_w(px(1120.))
                            .px(px(if wide { 28. } else { 20. }))
                            .pt(px(if wide { 30. } else { 22. }))
                            .pb_8()
                            .gap_5()
                            .child(header)
                            .child(body),
                    ),
            )
    }

    pub fn inbox_view(&self, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let Some(book) = self.active() else {
            return col().id("inbox-empty");
        };
        let mut entries: Vec<_> = self
            .db
            .inbox
            .iter()
            .filter(|n| n.book_id == book.id)
            .collect();
        entries.sort_by_key(|n| std::cmp::Reverse(n.modified));
        let mut content = col()
            .mx_auto()
            .w_full()
            .max_w(px(710.))
            .p_6()
            .gap_3()
            .child(
                col()
                    .child(
                        div()
                            .text_size(px(28.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.t("Skrzynka", "Inbox")),
                    )
                    .child(self.caption(book.name.clone())),
            );
        if !book.read_only {
            content = content.child(self.quick_composer(cx));
        }
        if entries.is_empty() {
            content = content.child(
                col()
                    .items_center()
                    .gap_2()
                    .py_6()
                    .child(icon(I::Inbox).size(px(23.)).text_color(c.dim))
                    .child(self.caption(self.t("Skrzynka jest pusta", "Your inbox is empty"))),
            );
        }
        for note in entries {
            let id = note.id.clone();
            let stamp = chrono::DateTime::from_timestamp_millis(note.modified).map_or_else(
                String::new,
                |date| {
                    date.with_timezone(&Local)
                        .format("%d.%m · %H:%M")
                        .to_string()
                },
            );
            let text = note
                .body
                .lines()
                .filter(|line| {
                    !note
                        .media
                        .iter()
                        .any(|clip| line.trim() == format!("!{{{}}}", clip.id))
                })
                .collect::<Vec<_>>()
                .join("\n");
            let mut entry = self
                .home_card()
                .child(self.caption(stamp).text_size(px(12.)));
            if !text.trim().is_empty() {
                entry = entry.child(div().child(text));
            }
            for clip in &note.media {
                entry = entry.child(self.audio_controls(clip, note, None, cx));
            }
            if !book.read_only {
                entry = entry.child(
                    row()
                        .justify_end()
                        .gap_2()
                        .child(
                            tip_btn(
                                cx,
                                format!("drop-quick-{id}"),
                                icon(I::Trash).size(px(16.)),
                                self.t("Usuń", "Delete"),
                                {
                                    let id = id.clone();
                                    let revision = note.revision.clone();
                                    move |s, w, cx| {
                                        s.show(Panel::Delete, w, cx);
                                        s.delete_target = Some((id.clone(), revision.clone()));
                                    }
                                },
                            )
                            .text_color(c.dim),
                        )
                        .child(
                            btn(
                                cx,
                                format!("file-quick-{id}"),
                                self.t("Przenieś do…", "Move to…"),
                                move |s, w, cx| {
                                    s.home.filing = Some(id.clone());
                                    s.home.file_target = None;
                                    s.form = input(
                                        "",
                                        s.t("Znajdź notatkę lub Stash…", "Find a note or Stash…"),
                                        false,
                                        w,
                                        cx,
                                    );
                                    s.panel = Panel::FileQuick;
                                    cx.subscribe_in(
                                        &s.form,
                                        w,
                                        |_, _, event: &InputEvent, _, cx| {
                                            if matches!(event, InputEvent::Change) {
                                                cx.notify();
                                            }
                                        },
                                    )
                                    .detach();
                                    s.form.update(cx, |field, cx| field.focus(w, cx));
                                },
                            )
                            .bg(c.peach)
                            .text_color(c.red),
                        ),
                );
            }
            content = if !cx.reduce_motion()
                && matches!(&self.home.quick_status,
                    Some(QuickStatus::Saved { id: Some(saved), at, .. })
                    if saved == &note.id && at.elapsed() < Duration::from_millis(450))
            {
                content.child(motion::appear(
                    entry,
                    format!("quick-entry-{}", note.id),
                    13.,
                ))
            } else {
                content.child(entry)
            };
        }
        div()
            .id("inbox-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(content)
    }

    pub fn home_panel(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let title = match self.panel {
            Panel::Routine if self.can_edit_routine() => self.t("Edytuj rutynę", "Edit routine"),
            Panel::Routine => self.t("Nowa rutyna", "New routine"),
            Panel::QuickDestination => self.t("Zapisz do skrzynki", "Save to inbox"),
            _ => self.t("Przenieś szybką notatkę", "Move quick note"),
        };
        let mut panel = col()
            .w(px(440.))
            .max_w_full()
            .gap_4()
            .p_5()
            .rounded(px(18.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .child(row().gap_2().child(self.home_heading(title)).child(tip_btn(
                cx,
                "close-home-panel",
                icon(I::X),
                self.t("Zamknij", "Close"),
                |s, w, cx| s.dismiss(w, cx),
            )));
        match self.panel {
            Panel::Routine => {
                panel = panel.child(Input::new(&self.form));
                let mut items = col().gap_2();
                for (i, (_, field)) in self.home.items.iter().enumerate() {
                    items = items.child(
                        row()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(field)))
                            .child(tip_btn(
                                cx,
                                ("remove-routine-item", i),
                                icon(I::X).size(px(15.)),
                                self.t("Usuń czynność", "Remove item"),
                                move |s, _, _| {
                                    s.home.items.remove(i);
                                },
                            )),
                    );
                }
                panel = panel
                    .child(
                        div()
                            .id("routine-fields")
                            .max_h(px(270.))
                            .overflow_y_scroll()
                            .child(items),
                    )
                    .when(self.home.items.len() < 24, |p| {
                        p.child(
                            btn(
                                cx,
                                "add-routine-item",
                                row()
                                    .gap_2()
                                    .child(icon(I::Plus).size(px(15.)))
                                    .child(self.t("Dodaj czynność", "Add an item")),
                                |s, w, cx| {
                                    let field = input(
                                        "",
                                        s.t("Nazwa czynności", "Item name"),
                                        false,
                                        w,
                                        cx,
                                    );
                                    field.update(cx, |f, cx| f.focus(w, cx));
                                    s.home.items.push((None, field));
                                },
                            )
                            .self_start()
                            .text_color(c.red),
                        )
                    })
                    .when(self.home.items.is_empty(), |p| {
                        p.child(self.caption(self.t(
                            "Bez dodatkowych czynności odhaczasz całą rutynę.",
                            "Leave the list empty to check off the whole routine at once.",
                        )))
                    })
                    .child(
                        row()
                            .gap_2()
                            .when(self.can_edit_routine(), |r| {
                                r.child(
                                    btn(
                                        cx,
                                        "delete-routine",
                                        if self.home.delete_routine {
                                            self.t("Usuń wraz z historią", "Delete with history")
                                        } else {
                                            self.t("Usuń", "Delete")
                                        },
                                        |s, w, cx| s.delete_routine(w, cx),
                                    )
                                    .text_color(c.red),
                                )
                            })
                            .child(space())
                            .child(self.strong(btn(
                                cx,
                                "save-routine",
                                self.t("Zapisz", "Save"),
                                |s, w, cx| s.save_routine(w, cx),
                            ))),
                    );
            }
            Panel::QuickDestination => {
                let mut books = col().gap_1();
                for book in self.db.books.iter().filter(|b| !b.read_only) {
                    let id = book.id.clone();
                    let current = self.capture_book().is_some_and(|target| target.id == id);
                    books = books.child(
                        btn(
                            cx,
                            format!("quick-book-{id}"),
                            row()
                                .w_full()
                                .gap_2()
                                .child(book_icon(&book.color))
                                .child(div().flex_1().truncate().child(book.name.clone()))
                                .when(current, |r| {
                                    r.child(icon(I::Check).size(px(16.)).text_color(c.red))
                                }),
                            move |s, w, cx| {
                                s.home.quick_book = Some(id.clone());
                                s.dismiss(w, cx);
                                s.home.quick.update(cx, |field, cx| field.focus(w, cx));
                            },
                        )
                        .w_full()
                        .justify_start()
                        .h(px(40.))
                        .when(current, |b| b.bg(c.wash)),
                    );
                }
                panel = panel.child(
                    div()
                        .id("capture-books")
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .child(books),
                );
            }
            Panel::FileQuick => {
                if let Some(source) = self
                    .home
                    .filing
                    .as_ref()
                    .and_then(|id| self.db.inbox.iter().find(|n| &n.id == id))
                {
                    panel = panel.child(self.caption(source.title.clone()).truncate());
                    if let Some(note) = self
                        .home
                        .file_target
                        .as_deref()
                        .and_then(|id| self.note(id))
                    {
                        let title = if note.title.is_empty() {
                            self.t("Bez tytułu", "Untitled")
                        } else {
                            &note.title
                        };
                        let id = note.id.clone();
                        let mut options = col().gap_1();
                        for stash in crate::stash::stashes(note) {
                            let stash_id = stash.id.clone();
                            let note_id = id.clone();
                            options = options.child(
                                btn(
                                    cx,
                                    format!("file-stash-{stash_id}"),
                                    row()
                                        .gap_2()
                                        .child(icon(I::Inbox).text_color(c.red))
                                        .child(div().truncate().child(stash.title.clone())),
                                    move |s, _, cx| {
                                        s.file_quick(Some(&note_id), Some(&stash_id), cx)
                                    },
                                )
                                .justify_start()
                                .w_full()
                                .h(px(39.))
                                .tab_index(0),
                            );
                        }
                        options = options.child(
                            btn(
                                cx,
                                "file-note-body",
                                label(
                                    I::FileText,
                                    self.t("Dopisz do treści notatki", "Append to note body"),
                                ),
                                move |s, _, cx| s.file_quick(Some(&id), None, cx),
                            )
                            .justify_start()
                            .w_full()
                            .h(px(39.))
                            .tab_index(0),
                        );
                        return panel
                            .child(
                                btn(
                                    cx,
                                    "file-back",
                                    row()
                                        .gap_2()
                                        .child(icon(I::ChevronLeft).text_color(c.dim))
                                        .child(div().truncate().child(title.to_owned())),
                                    |s, w, cx| {
                                        s.home.file_target = None;
                                        s.form.update(cx, |field, cx| field.focus(w, cx));
                                    },
                                )
                                .justify_start()
                                .bg(c.wash)
                                .tab_index(0),
                            )
                            .child(
                                div()
                                    .id("file-stashes")
                                    .max_h(px(300.))
                                    .overflow_y_scroll()
                                    .child(options),
                            );
                    }
                    let query = self.form.read(cx).value();
                    let mut destinations: Vec<_> = self
                        .db
                        .notes
                        .iter()
                        .filter(|n| n.book_id == source.book_id)
                        .filter_map(|n| {
                            let title = if n.title.is_empty() {
                                self.t("Bez tytułu", "Untitled")
                            } else {
                                &n.title
                            };
                            let stashes = crate::stash::stashes(n);
                            let rank = std::iter::once(title)
                                .chain(stashes.iter().map(|stash| stash.title.as_str()))
                                .filter_map(|label| {
                                    notatnik_core::note_widgets::match_rank(label, &query)
                                })
                                .min()?;
                            Some((rank, n, stashes.len()))
                        })
                        .collect();
                    destinations
                        .sort_by_key(|(rank, note, _)| (*rank, std::cmp::Reverse(note.modified)));
                    let mut list = col().gap_1();
                    if destinations.is_empty() {
                        list = list.child(
                            self.caption(self.t("Brak pasujących notatek.", "No matching notes.")),
                        );
                    }
                    let has_more = destinations.len() > 60;
                    for (_, note, stashes) in destinations.into_iter().take(60) {
                        let id = note.id.clone();
                        let title = if note.title.is_empty() {
                            self.t("Bez tytułu", "Untitled").into()
                        } else {
                            note.title.clone()
                        };
                        list = list.child(
                            btn(
                                cx,
                                format!("file-destination-{id}"),
                                row()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        icon(if note.hidden { I::Lock } else { I::FileText })
                                            .size(px(16.))
                                            .text_color(c.dim),
                                    )
                                    .child(div().flex_1().truncate().child(title))
                                    .child(self.caption(if stashes > 0 {
                                        format!("Stash · {stashes}")
                                    } else {
                                        self.t("Dopisz do treści", "Append to note").to_owned()
                                    }))
                                    .child(
                                        icon(if stashes > 0 {
                                            I::ChevronRight
                                        } else {
                                            I::ArrowRight
                                        })
                                        .size(px(15.))
                                        .text_color(c.dim),
                                    ),
                                move |s, w, cx| {
                                    if stashes > 0 {
                                        s.home.file_target = Some(id.clone());
                                        s.focus.focus(w, cx);
                                    } else {
                                        s.file_quick(Some(&id), None, cx);
                                    }
                                },
                            )
                            .w_full()
                            .h(px(39.))
                            .justify_start()
                            .tab_index(0),
                        );
                    }
                    if has_more {
                        list = list.child(self.caption(self.t(
                            "Wpisz więcej znaków, aby zawęzić listę.",
                            "Type more to narrow the list.",
                        )));
                    }
                    panel = panel
                        .child(Input::new(&self.form))
                        .child(
                            div()
                                .id("file-notes")
                                .max_h(px(300.))
                                .overflow_y_scroll()
                                .child(list),
                        )
                        .child(
                            btn(
                                cx,
                                "file-new",
                                row().gap_2().child(icon(I::Plus).size(px(16.))).child(
                                    self.t("Utwórz z tego notatkę", "Create a note from this"),
                                ),
                                |s, _, cx| s.file_quick(None, None, cx),
                            )
                            .self_start()
                            .text_color(c.red)
                            .tab_index(0),
                        );
                }
            }
            _ => {}
        }
        panel
    }

    fn file_quick(&mut self, destination: Option<&str>, stash: Option<&str>, cx: &mut Cx) {
        let Some(source) = self
            .home
            .filing
            .as_ref()
            .and_then(|id| self.db.inbox.iter().find(|n| &n.id == id))
        else {
            return;
        };
        let target = destination.and_then(|id| self.note(id));
        if destination.is_some() && target.is_none() {
            return;
        }
        self.command(
            Effect::FileQuick,
            json!({
                "op":"fileQuickNote", "id":source.id, "revision":source.revision,
                "targetId":target.map(|n| &n.id), "targetRevision":target.map(|n| &n.revision),
                "stashId":stash,
            }),
            cx,
        );
    }
}
