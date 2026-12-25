#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod attachment_clipboard;
mod audio;
mod dates;
mod editor;
mod emoji;
mod feed;
mod flashcards;
mod heading_links;
mod home;
mod image_search;
mod inline_math;
mod kanban;
mod media;
mod motion;
mod note_form;
mod note_links;
mod note_search;
mod note_table;
mod panels;
mod pdf_viewer;
mod presentation;
mod proofreading;
mod rich_doc;
mod rich_editor;
mod scroll;
mod search_list;
mod sheet;
mod social_preview;
mod speech;
#[path = "../../assets/sputnik/sputnik.rs"]
#[allow(dead_code)]
mod sputnik_asset;
mod stash;
mod store;
mod table_query;
mod themes;
mod transcript;
mod ui;
mod variable_picker;
mod variable_ui;
mod vault;

use chrono::{Datelike, Local, NaiveDate};
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{Input, InputEvent, InputState},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::mpsc,
    time::{Duration, Instant},
};
use store::{Book, Effect, Hit, Job, Media, Note, Reply, Snapshot};
use ui::*;

type Cx<'a> = Context<'a, Notebook>;
type Field = Entity<InputState>;
const CONFLICT_DELAY: Duration = Duration::from_secs(3);

fn ensure_ui_font_has_bold(cx: &mut App) {
    // Embed the display family so packaged builds use the same typography.
    let fonts: &[&[u8]] = &[
        include_bytes!("../assets/fonts/InterDisplay-Regular.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Medium.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-SemiBold.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Bold.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Italic.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-BoldItalic.ttf"),
        include_bytes!("../assets/fonts/Lexend-Regular.ttf"),
        include_bytes!("../assets/fonts/Lexend-Medium.ttf"),
        include_bytes!("../assets/fonts/Lexend-SemiBold.ttf"),
        include_bytes!("../assets/fonts/Lexend-Bold.ttf"),
    ];
    if cx
        .text_system()
        .add_fonts(
            fonts
                .iter()
                .map(|font| std::borrow::Cow::Borrowed(*font))
                .collect(),
        )
        .is_ok()
    {
        Theme::update(cx, |theme| theme.font_family = "Inter Display".into());
    }
    let current = Theme::global(cx).font_family.clone();
    let has_distinct_bold = |family: &str| {
        let regular = Font {
            family: family.to_owned().into(),
            weight: FontWeight::NORMAL,
            ..Default::default()
        };
        let bold = Font {
            family: family.to_owned().into(),
            weight: FontWeight::BOLD,
            ..Default::default()
        };
        cx.text_system().resolve_font(&regular) != cx.text_system().resolve_font(&bold)
    };
    if has_distinct_bold(&current) {
        return;
    }
    let installed = cx.text_system().all_font_names();
    let candidates = [
        "Inter",
        "IBM Plex Sans",
        "Ubuntu",
        "Cantarell",
        "Adwaita Sans",
        "Segoe UI",
        "DejaVu Sans",
        "Liberation Sans",
        "Arial",
    ];
    if let Some(chosen) = candidates
        .iter()
        .find(|name| installed.iter().any(|f| f == **name) && has_distinct_bold(name))
    {
        let chosen: SharedString = (*chosen).into();
        Theme::update(cx, |theme| {
            theme.font_family = chosen;
        });
    }
}

fn input(
    value: &str,
    hint: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut App,
) -> Field {
    cx.new(|cx| {
        InputState::new(window, cx)
            .masked(masked)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}

#[derive(PartialEq, Eq, Clone, Copy, Default)]
enum Panel {
    #[default]
    None,
    Search,
    NoteSearch,
    Routine,
    QuickDestination,
    FileQuick,
    Create,
    Rename,
    DeleteBook,
    Settings,
    Themes,
    Unlock,
    Share,
    Join,
    Date,
    TableQuery,
    Formula,
    VariablePicker,
    Variables,
    Album,
    Voice,
    Gallery,
    PdfViewer,
    Delete,
    Discard,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum MicUiMode {
    #[default]
    Idle,
    Picker,
    Recording,
}

struct Draft {
    original: Note,
    title: Field,
    emoji: String,
    body: Entity<rich_editor::RichEditor>,
    media: Vec<Media>,
    imported_attachments: HashSet<String>,
    media_changed: bool,
    read_only: bool,
    conflict_since: Option<Instant>,
}

struct PairingCode {
    id: String,
    code: String,
    qr: std::sync::Arc<Image>,
    expires_at: u64,
}

struct Notebook {
    focus: FocusHandle,
    db: Snapshot,
    note_indices: HashMap<String, usize>,
    preview_theme: Option<&'static str>,
    selected: Option<String>,
    collapsed: bool,
    agenda: bool,
    home: home::Home,
    date: NaiveDate,
    events: Vec<Hit>,
    calendar_id: u64,
    picker: dates::Picker,
    emoji_picker: emoji::EmojiPicker,
    draft: Option<Draft>,
    presentation: Option<presentation::Presentation>,
    panel: Panel,
    delete_target: Option<(String, String)>,
    form: Field,
    secret: Field,
    vault_entry: vault::Entry,
    vault_motion: vault::LockMotion,
    color: String,
    invite: Option<PairingCode>,
    share_read_only: bool,
    share_network: bool,
    choosing_qr: bool,
    addresses: Vec<String>,
    query: Field,
    scope: bool,
    search_id: u64,
    search_pending: bool,
    matches: Vec<Hit>,
    cursor: usize,
    list_scroll: ListState,
    motion: motion::Navigation,
    library_revision: u64,
    note_move: Option<ui::NoteMove>,
    task_pulse: Option<(String, usize, Instant)>,
    rows: Vec<usize>,
    book_counts: HashMap<String, usize>,
    link_results: ListState,
    note_search: Option<note_search::NoteSearch>,
    image_search: image_search::ImageSearch,
    search_list: search_list::SearchList,
    expanded: HashSet<String>,
    comparing: Option<String>,
    live_sent: Option<Note>,
    live_sync_pending: bool,
    live_sync_failed: bool,
    finish_after_live: bool,
    returning_draft: Option<Draft>,
    media: Option<Media>,
    pending_files: Option<panels::PendingFiles>,
    photo: usize,
    zoom: bool,
    player: audio::Status,
    playback_speeds: HashMap<String, f32>,
    voice_wake: Option<(String, Instant)>,
    audio: mpsc::Sender<(u64, audio::Action)>,
    worker: mpsc::Sender<store::Request>,
    pdf_render: mpsc::Sender<pdf_viewer::RenderJob>,
    pdf_viewer: Option<pdf_viewer::PdfViewer>,
    pdf_seq: u64,
    feed: feed::FeedStore,
    speech: speech::SpeechHandle,
    speech_state: speech::SpeechState,
    mic_mode: MicUiMode,
    variable_history: Option<variable_ui::History>,
    table_query: Option<table_query::Setup>,
    formula_target: Option<(usize, usize, String)>,
    variable_picker: Option<variable_picker::Picker>,
    variable_jump: Option<(String, usize, usize)>,
    note_link_jump: Option<(String, usize)>,
    link_search: Option<note_links::LinkSearch>,
    insert_open: bool,
    board: Option<kanban::Session>,
    table_edit: Option<note_table::Session>,
    full_table: Option<note_table::FullTable>,
    form_settings: Option<note_form::Settings>,
    form_pending: Option<Entity<note_form::ResponseForm>>,
    flashcard_edit: Option<flashcards::Session>,
    expanded_transcripts: HashSet<(String, String)>,
    transcribing_media: HashSet<(String, String)>,
    lazy_queued_media: HashSet<(String, String)>,
    transcript_progress: HashMap<(String, String), (u8, String)>,
    transcript_search_open: HashSet<(String, String)>,
    transcript_search_inputs: HashMap<(String, String), Field>,
    transcript_grep_only: HashSet<(String, String)>,
    transcript_match_cursor: HashMap<(String, String), usize>,
    copied_transcript: Option<(String, String, Instant)>,
    epoch: u64,
    busy: Option<Effect>,
    message: Option<String>,
    last_input: Instant,
    last_sync: Instant,
    last_poll: Instant,
    close_after_save: bool,
    sheet: Option<sheet::Session>,
    sheet_morph: Option<sheet::Morph>,
    sheet_card_bounds: HashMap<String, Bounds<Pixels>>,
}

impl Notebook {
    fn new(w: &mut Window, cx: &mut Cx) -> Self {
        attachment_clipboard::install(w, cx);
        #[cfg(target_os = "linux")]
        sheet::tablet::wayland::install(w, cx);

        let (worker, results) = store::start();
        let (audio, sound) = audio::start();
        let (pdf_render, pdf_pages) = pdf_viewer::start_renderer();
        let (speech, speech_events) = speech::start();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(response) = results.recv().await {
                if this
                    .update_in(cx, |s, w, cx| s.receive(response, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok((epoch, event)) = sound.recv().await {
                if this
                    .update_in(cx, |s, w, cx| {
                        if epoch == s.epoch {
                            s.sound_event(event, w, cx);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(page) = pdf_pages.recv().await {
                if this
                    .update_in(cx, |s, _, cx| s.receive_pdf_page(page, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(ev) = speech_events.recv().await {
                if this
                    .update_in(cx, |s, _, cx| s.receive_speech_event(ev, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this.update_in(cx, |s, w, cx| s.tick(w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_window_activation(w, |s, w, cx| {
            if !w.is_window_active() {
                if s.sheet.is_some() && s.db.books.iter().any(|b| b.unlocked) {
                    s.close_sheet_for_lock(true, w, cx);
                } else if s.sheet.is_none() {
                    s.lock(w, cx);
                }
            } else {
                s.last_input = Instant::now();
            }
        })
        .detach();
        // Text controls bind Enter, Escape and arrows. Route app shortcuts before
        // those bindings run, leaving normal editing and AltGr characters alone.
        let keyboard = cx.listener(Self::key);
        cx.intercept_keystrokes(keyboard).detach();
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |s, cx| {
                if s.busy.is_some() || !s.home.checks_pending.is_empty() || s.home.quick_pending() {
                    return false;
                }
                if s.sheet.is_some() {
                    s.close_sheet_for_lock(false, w, cx);
                    return false;
                }
                if s.draft.is_some() {
                    s.close_after_save = true;
                    s.finish(w, cx);
                    return s.draft.is_none();
                }
                s.sound(audio::Action::Stop);
                true
            })
            .unwrap_or(true)
        });
        let query = input("", "Szukaj…", false, w, cx);
        cx.subscribe_in(&query, w, |s, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                match s.panel {
                    Panel::Search => s.search(cx),
                    Panel::NoteSearch => s.search_note(cx),
                    _ => {}
                }
            }
        })
        .detach();
        let emoji_picker = emoji::EmojiPicker::new(w, cx);
        let emoji_search = emoji_picker.search.clone();
        cx.subscribe_in(&emoji_search, w, |s, _, ev: &InputEvent, _, cx| {
            if s.emoji_picker.open && matches!(ev, InputEvent::Change) {
                s.emoji_picker.on_search_change(&s.db.settings.language, cx);
                cx.notify();
            }
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let mut this = Self {
            focus,
            worker,
            audio,
            pdf_render,
            pdf_viewer: None,
            pdf_seq: 0,
            feed: feed::FeedStore::new(),
            speech,
            speech_state: speech::SpeechState::Idle,
            mic_mode: MicUiMode::Idle,
            variable_history: None,
            table_query: None,
            formula_target: None,
            variable_picker: None,
            variable_jump: None,
            note_link_jump: None,
            link_search: None,
            insert_open: false,
            board: None,
            table_edit: None,
            full_table: None,
            form_settings: None,
            form_pending: None,
            flashcard_edit: None,
            expanded_transcripts: HashSet::new(),
            transcribing_media: HashSet::new(),
            lazy_queued_media: HashSet::new(),
            transcript_progress: HashMap::new(),
            transcript_search_open: HashSet::new(),
            transcript_search_inputs: HashMap::new(),
            transcript_grep_only: HashSet::new(),
            transcript_match_cursor: HashMap::new(),
            copied_transcript: None,
            query,
            form: input("", "", false, w, cx),
            secret: input("", "", true, w, cx),
            vault_entry: vault::Entry::default(),
            vault_motion: vault::LockMotion::default(),
            db: Snapshot::default(),
            note_indices: HashMap::new(),
            preview_theme: None,
            selected: None,
            collapsed: false,
            agenda: false,
            home: home::Home::new(w, cx),
            date: Local::now().date_naive(),
            events: vec![],
            calendar_id: 0,
            picker: dates::Picker::default(),
            emoji_picker,
            draft: None,
            presentation: None,
            panel: Panel::None,
            delete_target: None,
            color: String::new(),
            invite: None,
            share_read_only: false,
            share_network: false,
            choosing_qr: false,
            scope: false,
            search_id: 0,
            search_pending: false,
            matches: vec![],
            cursor: 0,
            list_scroll: ListState::new(0, ListAlignment::Top, px(360.)),
            motion: motion::Navigation::default(),
            library_revision: 0,
            note_move: None,
            task_pulse: None,
            rows: Vec::new(),
            book_counts: HashMap::new(),
            link_results: ListState::new(0, ListAlignment::Top, px(120.)),
            note_search: None,
            image_search: Default::default(),
            search_list: Default::default(),
            expanded: HashSet::new(),
            comparing: None,
            live_sent: None,
            live_sync_pending: false,
            live_sync_failed: false,
            finish_after_live: false,
            returning_draft: None,
            media: None,
            pending_files: None,
            photo: 0,
            zoom: false,
            player: audio::Status::default(),
            playback_speeds: HashMap::new(),
            voice_wake: None,
            epoch: 0,
            busy: None,
            message: None,
            last_input: Instant::now(),
            last_sync: Instant::now(),
            last_poll: Instant::now(),
            addresses: vec![],
            close_after_save: false,
            sheet: None,
            sheet_morph: None,
            sheet_card_bounds: HashMap::new(),
        };
        this.observe_quick_field(w, cx);
        this.start_image_search(cx);
        this.command(Effect::Refresh, json!({"op":"snapshot"}), cx);
        this
    }

    fn t(&self, pl: &'static str, en: &'static str) -> &'static str {
        if self.db.settings.language == "en" {
            en
        } else {
            pl
        }
    }

    fn book(&self, id: &str) -> Option<&Book> {
        self.db.books.iter().find(|b| b.id == id)
    }
    fn active(&self) -> Option<&Book> {
        self.book(self.selected.as_deref()?)
    }
    fn note(&self, id: &str) -> Option<&Note> {
        self.note_indices
            .get(id)
            .map(|&index| &self.db.notes[index])
    }
    fn writable(&self, id: &str) -> bool {
        self.book(id).is_some_and(|b| !b.read_only)
    }

    fn input_blocked(&self) -> bool {
        self.busy.is_some() && !(self.busy == Some(Effect::Save) && self.returning_draft.is_some())
    }

    fn command(&mut self, effect: Effect, cmd: Value, cx: &mut Cx) {
        self.send(effect, Job::Command(cmd), cx)
    }

    fn send(&mut self, effect: Effect, job: Job, cx: &mut Cx) {
        if effect.blocking() {
            if self.busy.is_some() {
                return;
            }
            self.busy = Some(effect);
            self.message = None;
        }
        if self.worker.send((self.epoch, effect, job)).is_err() {
            if let Effect::RoutineCheck(id) = effect {
                self.home.checks_pending.remove(&id);
            }
            if effect == Effect::SubmitForm {
                self.form_pending = None;
            }
            if effect == Effect::CaptureQuick {
                self.home.finish_quick(false, None);
            }
            if effect.blocking() {
                self.busy = None;
            }
            self.message = Some(
                self.t(
                    "Błąd procesu danych. Uruchom ponownie.",
                    "Data worker stopped. Restart the app.",
                )
                .into(),
            );
        }
        cx.notify();
    }

    fn receive(&mut self, (epoch, effect, result): store::Response, w: &mut Window, cx: &mut Cx) {
        if effect == Effect::CaptureQuick {
            let id = match &result {
                Ok(Reply::Snapshot(db, _, _)) => db.created_id.clone(),
                _ => None,
            };
            self.home.finish_quick(result.is_ok(), id);
            cx.notify();
            if result.is_err() {
                return;
            }
        }
        // A reply from before a lock, or from an obsolete query, must never re-open private data.
        if epoch != self.epoch {
            if effect == Effect::Save
                && let Some(draft) = self.returning_draft.take()
            {
                if let Err(error) = result {
                    self.restore_returning_draft(draft, error, w, cx);
                }
                cx.notify();
                return;
            }
            // A concurrent lock invalidates the snapshot, but a committed public
            // edit must still close its draft so a new note isn't created twice.
            if effect == Effect::Save
                && result.is_ok()
                && self.draft.as_ref().is_some_and(|d| !d.original.hidden)
            {
                self.draft = None;
                self.focus.focus(w, cx);
                cx.notify();
            }
            return;
        }
        if matches!(effect, Effect::Search(i) if i != self.search_id || self.panel != Panel::Search)
            || matches!(effect, Effect::Calendar(i) if i != self.calendar_id)
            || matches!(effect, Effect::Upcoming(i) if i != self.home.upcoming_id)
        {
            return;
        }
        if let Effect::RoutineCheck(id) = effect {
            self.home.checks_pending.remove(&id);
        }
        if effect == Effect::BackgroundSync {
            self.live_sync_failed = result.is_err();
            self.live_sync_pending = false;
        }
        let returning = effect == Effect::Save && self.returning_draft.is_some();
        let resuming_return =
            effect == Effect::LiveSave && self.finish_after_live && self.returning_draft.is_some();
        if resuming_return {
            self.busy = None;
            if result.is_ok() {
                self.draft = self.returning_draft.take();
            }
        }
        if effect == Effect::LiveSave && result.is_err() {
            self.live_sent = None;
            self.finish_after_live = false;
        }
        if effect.blocking() {
            self.busy = None;
        }
        if matches!(effect, Effect::Search(_)) {
            self.search_pending = false;
        }
        if matches!(effect, Effect::Upcoming(_)) {
            self.home.upcoming_pending = false;
            self.home.upcoming_error = result.is_err();
            if let Ok(Reply::Hits(hits)) = result {
                self.home.upcoming = hits;
            }
            cx.notify();
            return;
        }
        if effect == Effect::SubmitForm {
            self.finish_form_submission(result.is_ok(), w, cx);
        }
        match result {
            Err(error) => {
                if effect == Effect::Unlock && self.panel == Panel::Unlock {
                    self.vault_error(if self.vault_entry.pin_mode {
                        self.t(
                            "Nie udało się odblokować. Sprawdź PIN.",
                            "Could not unlock. Check your PIN.",
                        )
                    } else {
                        self.t(
                            "Nie udało się odblokować. Sprawdź hasło.",
                            "Could not unlock. Check your password.",
                        )
                    });
                    cx.notify();
                    return;
                }
                if matches!(effect, Effect::Save | Effect::LiveSave)
                    && let Some(draft) = self.returning_draft.take()
                {
                    self.restore_returning_draft(draft, error, w, cx);
                    return;
                }
                if effect == Effect::Settings && self.preview_theme.take().is_some() {
                    themes::apply(&self.db.settings.theme, w, cx);
                }
                if matches!(effect, Effect::Save | Effect::LiveSave) {
                    self.variable_jump = None;
                    self.note_link_jump = None;
                }
                if effect == Effect::MoveNote {
                    self.note_move = None;
                }
                if matches!(effect, Effect::Search(_)) {
                    self.matches.clear();
                    self.cursor = 0;
                }
                self.close_after_save = false;
                self.message = Some(format!(
                    "{}: {error}",
                    self.t("Nie udało się wykonać operacji", "Operation failed")
                ));
            }
            Ok(Reply::Hits(hits)) => match effect {
                Effect::Search(_) => {
                    self.matches = hits;
                    self.cursor = 0;
                    self.scroll_link_preview();
                    self.link_results.reset(self.matches.len());
                }
                _ => self.events = hits,
            },
            Ok(Reply::Touched) => return,
            Ok(Reply::ScannedQr(code)) => {
                if self.panel == Panel::Join {
                    self.secret.update(cx, |f, cx| f.set_value(code, w, cx));
                    self.message = Some(self.t("Odczytano kod QR.", "QR code scanned.").into());
                }
            }
            Ok(Reply::Addresses(items)) => {
                if self.panel == Panel::Share
                    && self.form.read(cx).value().trim().is_empty()
                    && let Some(address) = items.first()
                {
                    self.form
                        .update(cx, |f, cx| f.set_value(address.clone(), w, cx));
                }
                self.addresses = items;
            }
            Ok(Reply::Exported) => {
                self.message = Some(self.t("Kopia została zapisana.", "Backup saved.").into())
            }
            Ok(Reply::Files(files)) => {
                if let Some(block) = self.media.as_mut() {
                    if block.kind == "audio" {
                        block.files.clear();
                        block.peaks.clear();
                        block.transcript = None;
                    }
                    block.files.extend(files);
                }
            }
            Ok(Reply::AudioClip {
                file,
                peaks,
                duration_secs,
                title,
            }) => {
                let now_ms = Local::now().timestamp_millis().max(0) as u64;
                let fallback_title = self.t("Głosówka", "Voice note").to_owned();
                if self.panel == Panel::Voice
                    && let Some(block) = self.media.as_mut()
                {
                    block.files = vec![file];
                    block.peaks = peaks;
                    block.duration_secs = duration_secs;
                    block.recorded_at = Some(now_ms);
                    block.transcript = None;
                    if self.form.read(cx).value().trim().is_empty() && !title.is_empty() {
                        self.form.update(cx, |f, cx| f.set_value(title, w, cx));
                    }
                } else if let Some(d) = self.draft.as_mut()
                    && !d.read_only
                {
                    let id = uuid::Uuid::new_v4().simple().to_string();
                    let block = Media {
                        id: id.clone(),
                        title: if title.is_empty() {
                            fallback_title
                        } else {
                            title
                        },
                        kind: "audio".into(),
                        peaks,
                        pages: None,
                        text: None,
                        transcript: None,
                        duration_secs,
                        recorded_at: Some(now_ms),
                        audio_policy: None,
                        pdf_annotations: vec![],
                        files: vec![file],
                    };
                    d.media.push(block);
                    d.media_changed = true;
                    let body = d.body.clone();
                    body.update(cx, |ed, cx| ed.insert_media(id, w, cx));
                    self.mic_mode = MicUiMode::Idle;
                }
            }
            Ok(Reply::Pdf(block)) => {
                if let Some(d) = self.draft.as_mut()
                    && !d.read_only
                {
                    let id = block.id.clone();
                    d.media.push(block);
                    d.media_changed = true;
                    let body = d.body.clone();
                    body.update(cx, |ed, cx| ed.insert_media(id, w, cx));
                }
            }
            Ok(Reply::NoteAttachments(blocks)) => self.insert_note_attachments(blocks, w, cx),
            Ok(Reply::Snapshot(mut db, recovered, pending)) => {
                if let Some(invite) = db.invitation.take()
                    && self.panel == Panel::Share
                {
                    use base64::{Engine as _, engine::general_purpose::STANDARD};
                    if let Ok(bytes) = STANDARD.decode(invite.qr) {
                        self.invite = Some(PairingCode {
                            id: invite.id,
                            code: invite.code,
                            qr: std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
                            expires_at: invite.expires_at,
                        });
                    }
                }
                let first = self.db.books.is_empty();
                let displayed_theme = self.theme_id();
                if first
                    || ((self.preview_theme.is_none() || effect == Effect::Settings)
                        && displayed_theme != db.settings.theme)
                {
                    themes::apply(&db.settings.theme, w, cx);
                }
                if effect == Effect::Settings {
                    self.preview_theme = None;
                }

                let variant = db.created_id.clone();
                if let Some(id) = db.created_id.take()
                    && db.books.iter().any(|b| b.id == id)
                {
                    self.select(Some(id));
                }
                self.db = db;
                self.index_note_ids();
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|id| self.book(id).is_none())
                {
                    self.select(None);
                }
                if first || effect == Effect::Settings {
                    self.update_quick_placeholder(w, cx);
                }
                if matches!(effect, Effect::HomeEdit | Effect::FileQuick) {
                    self.dismiss(w, cx);
                    if effect == Effect::FileQuick {
                        self.message = Some(
                            self.t("Przeniesiono szybką notatkę.", "Quick note moved.")
                                .into(),
                        );
                    }
                }
                if matches!(effect, Effect::RoutineCheck(_) | Effect::HomeEdit) {
                    cx.notify();
                    return;
                }
                if let Some(d) = self.draft.as_ref() {
                    let lang = self.db.settings.language.clone();
                    d.body.update(cx, |ed, _| ed.set_language(&lang));
                }
                self.index_rows();
                if effect == Effect::MoveNote {
                    self.finish_note_move();
                }
                if !self.agenda
                    && let Some(book_id) = &self.selected
                    && variant
                        .as_ref()
                        .and_then(|id| self.note(id))
                        .is_some_and(|note| &note.book_id == book_id)
                {
                    self.list_scroll.scroll_to_end();
                }
                if matches!(
                    effect,
                    Effect::Poll
                        | Effect::BackgroundSync
                        | Effect::LiveSave
                        | Effect::SetTranscript
                        | Effect::AudioAction
                        | Effect::SubmitForm
                ) {
                    self.refresh_editor(effect, variant, w, cx);
                    if effect == Effect::LiveSave && std::mem::take(&mut self.finish_after_live) {
                        if resuming_return {
                            self.finish_editor(true, w, cx);
                        } else {
                            self.finish(w, cx);
                        }
                    }
                }
                if effect == Effect::Lock && pending {
                    self.message = Some(self.t("Nie zapisano zmian prywatnych. Odblokuj sejf przed zamknięciem aplikacji, aby odzyskać szkic.",
                        "Private changes could not be saved. Unlock the vault before quitting to recover the draft.").into());
                }
                if effect == Effect::Sync {
                    self.message = Some(
                        self.t("Synchronizacja zakończona.", "Sync complete.")
                            .into(),
                    );
                }
                let files = if effect == Effect::Unlock {
                    self.pending_files.take()
                } else {
                    None
                };
                if !returning
                    && matches!(
                        effect,
                        Effect::Save | Effect::Finish | Effect::Unlock | Effect::Import
                    )
                {
                    self.dismiss(w, cx);
                }
                if effect == Effect::Save {
                    if returning {
                        self.returning_draft = None;
                    } else {
                        self.draft = None;
                        self.focus.focus(w, cx);
                    }
                    if self.close_after_save {
                        w.remove_window();
                        return;
                    }
                }
                if let Some(note) = recovered {
                    self.edit(*note, None, w, cx);
                    if let Some(d) = &mut self.draft {
                        d.media_changed = true;
                    }
                    self.message = Some(
                        self.t(
                            "Odzyskano niezapisany szkic. Sprawdź i zapisz.",
                            "Recovered unsaved draft. Review and save.",
                        )
                        .into(),
                    );
                }
                if let Some(files) = files {
                    self.resume_files(files, w, cx);
                }
                self.refresh_image_library();
                if self.panel == Panel::Search {
                    self.search(cx);
                }
                self.refresh_variables(cx);
                if effect == Effect::Save
                    && let Some((id, line, column)) = self.variable_jump.take()
                {
                    self.reveal_variable_note(&id, line, column, w, cx);
                }
                if effect == Effect::Save {
                    self.finish_note_link_jump(w, cx);
                }
                self.calendar(cx);
                if self.home.active {
                    self.refresh_upcoming(cx);
                }
                self.enqueue_lazy_transcriptions();
                self.update_conflict(cx);
                self.sync_note_feeds(cx);
            }
        }
        cx.notify();
    }

    fn update_conflict(&mut self, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let note = &draft.original;
        let stale = !note.id.is_empty()
            && self
                .note(&note.id)
                .is_none_or(|latest| latest.revision != note.revision);
        let draft = self.draft.as_mut().unwrap();
        if !stale {
            draft.conflict_since = None;
        } else if draft.conflict_since.is_none() {
            draft.conflict_since = Some(Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CONFLICT_DELAY).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn refresh_editor(
        &mut self,
        effect: Effect,
        variant: Option<String>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let submitted = if effect == Effect::LiveSave {
            self.live_sent.take()
        } else {
            None
        };
        if self.sheet.is_some() && submitted.is_none() {
            // Keep the base revision the sheet was opened from. The core merges
            // against any incoming peer changes when the note is saved.
            return;
        }
        let Some(d) = self.draft.as_ref() else { return };
        let id = &d.original.id;
        let submitted = submitted.filter(|n| &n.id == id);
        let fork = self
            .db
            .notes
            .iter()
            .find(|n| n.conflict_of.as_ref() == Some(id) && n.revision == d.original.revision);
        let target = submitted
            .as_ref()
            .and(variant.as_ref())
            .or_else(|| fork.map(|n| &n.id))
            .unwrap_or(id);
        let Some(remote) = self.note(target).cloned() else {
            return;
        };
        if remote.revision == d.original.revision && remote.id == *id {
            return;
        }
        let dirty = self.changed(cx);
        if dirty.is_some() && submitted.is_none() {
            if fork.is_some() {
                self.draft.as_mut().unwrap().original = remote;
            }
            return;
        }
        let d = self.draft.as_mut().unwrap();
        // Keep typing that arrived while the worker was saving. The next save
        // rebases those keystrokes against the submitted text.
        let local = dirty.as_ref().unwrap_or(&d.original);
        if let Some(mut sent) = submitted
            && (local.body != sent.body
                || local.emoji != sent.emoji
                || local.title != sent.title
                || local.media != sent.media)
        {
            sent.id = remote.id.clone();
            d.original = sent;
            return;
        }
        if d.title.read(cx).value().as_str() != remote.title {
            d.title
                .update(cx, |v, cx| v.set_value(remote.title.clone(), w, cx));
        }
        if d.emoji != remote.emoji {
            d.emoji = remote.emoji.clone();
        }
        if d.body.read(cx).value_ref() != remote.body.as_ref() {
            d.body
                .update(cx, |ed, cx| ed.set_from_markdown(&remote.body, cx));
            d.imported_attachments.clear();
        }
        let mut media = remote.media.clone();
        // The text history can still restore an attachment removed by an autosaved undo.
        media.extend(d.media.drain(..).filter(|block| {
            d.imported_attachments.contains(&block.id)
                && !remote.media.iter().any(|current| current.id == block.id)
        }));
        d.media = media;
        d.media_changed = false;
        d.original = remote;
        self.refresh_note_search(cx);
    }

    fn tick(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.sheet.is_some() {
            return;
        }
        if self.home.active && self.home.day != Local::now().date_naive() {
            self.refresh_upcoming(cx);
        }
        if self.last_input.elapsed().as_secs() >= 300 {
            self.lock(w, cx);
            self.last_input = Instant::now();
        }
        if self.panel == Panel::Share
            && self.busy.is_none()
            && self.last_poll.elapsed().as_secs() >= 2
            && self.active().is_some_and(|book| book.address.is_some())
        {
            self.last_poll = Instant::now();
            if self.invite.as_ref().is_some_and(|invite| {
                invite.expires_at <= Local::now().timestamp_millis().max(0) as u64
            }) {
                self.invite = None;
                cx.notify();
            }
            self.command(
                Effect::Poll,
                json!({"op":"snapshot","changesOnly":true}),
                cx,
            );
        }
        if w.is_window_active()
            && self.busy.is_none()
            && self.panel == Panel::None
            && let Some(d) = self.draft.as_ref()
            && !d.original.id.is_empty()
            && self.book(&d.original.book_id).is_some_and(|b| b.connected)
        {
            let book_id = d.original.book_id.clone();
            if self.live_sent.is_none()
                && let Some(note) = self.changed(cx)
            {
                let base = d.original.clone();
                self.live_sent = Some(note.clone());
                self.send(Effect::LiveSave, Job::SaveDraft(note, Box::new(base)), cx);
            }
            if !self.live_sync_pending
                && self.last_sync.elapsed().as_secs() >= if self.live_sync_failed { 15 } else { 2 }
            {
                self.live_sync_pending = true;
                self.command(
                    Effect::BackgroundSync,
                    json!({"op":"sync","bookId":book_id,"changesOnly":true}),
                    cx,
                );
                self.last_sync = Instant::now();
            }
            return;
        }
        if self.busy.is_none()
            && self.last_poll.elapsed().as_secs() >= 15
            && self.db.books.iter().any(|b| b.connected)
        {
            self.last_poll = Instant::now();
            self.command(
                Effect::Poll,
                json!({"op":"snapshot","changesOnly":true}),
                cx,
            );
        }
    }

    fn lock(&mut self, w: &mut Window, cx: &mut Cx) {
        self.stop_quick_recording();
        self.sound(audio::Action::Stop);
        if matches!(self.panel, Panel::Unlock | Panel::Share)
            || (self.panel == Panel::Join && !self.choosing_qr)
        {
            self.dismiss(w, cx);
        }
        if !self.db.books.iter().any(|b| b.unlocked) && self.busy != Some(Effect::Unlock) {
            return;
        }
        self.insert_open = false;
        if self.link_search.is_some() {
            self.dismiss(w, cx);
        }
        let saving = self.busy == Some(Effect::Save)
            && !(self.returning_draft.is_some() && self.finish_after_live);
        // The lock job owns recovery of private drafts, even if the editor is already closed.
        if (self.finish_after_live
            || self
                .returning_draft
                .as_ref()
                .is_some_and(|d| d.original.hidden))
            && let Some(draft) = self.returning_draft.take()
        {
            self.draft = Some(draft);
        }
        let private = self.draft.as_ref().is_some_and(|d| d.original.hidden);
        let draft = if private {
            self.close_presentation(w, cx);
            self.board = None;
            self.table_edit = None;
            self.full_table = None;
            self.form_settings = None;
            self.flashcard_edit = None;
            self.emoji_picker.close();
            let note = self.changed(cx);
            self.draft = None;
            note
        } else {
            None
        };
        media::clear_image_cache(cx);
        self.image_search.close();
        self.live_sent = None;
        self.finish_after_live = false;
        self.live_sync_pending = false;
        self.epoch += 1;
        self.form_pending = None;
        self.busy = None;
        if self.preview_theme.take().is_some() {
            themes::apply(&self.db.settings.theme, w, cx);
        }
        self.db.notes.retain(|n| !n.hidden);
        self.index_note_ids();
        self.db.inbox.retain(|n| !n.hidden);
        self.home.upcoming.clear();
        self.home.checks_pending.clear();
        self.refresh_image_library();
        self.db.variables.clear();
        self.variable_history = None;
        if matches!(
            self.panel,
            Panel::VariablePicker | Panel::TableQuery | Panel::Formula
        ) {
            self.dismiss(w, cx);
        }
        self.variable_jump = None;
        self.note_link_jump = None;
        self.refresh_variables(cx);
        self.index_rows();
        self.db.books.iter_mut().for_each(|b| b.unlocked = false);
        self.events.clear();
        self.matches.clear();
        self.player = Default::default();
        self.playback_speeds.clear();
        self.voice_wake = None;
        self.note_move = None;
        self.task_pulse = None;
        self.mic_mode = MicUiMode::Idle;
        self.pdf_viewer = None;
        self.feed.clear_memory();
        self.expanded_transcripts.clear();
        self.transcribing_media.clear();
        self.lazy_queued_media.clear();
        self.transcript_progress.clear();
        self.transcript_search_open.clear();
        self.transcript_search_inputs.clear();
        self.transcript_grep_only.clear();
        self.transcript_match_cursor.clear();
        self.copied_transcript = None;
        self.sheet_morph = None;
        self.sheet_card_bounds.clear();
        if private
            || !matches!(
                self.panel,
                Panel::Album | Panel::Voice | Panel::Settings | Panel::Themes
            )
        {
            self.dismiss(w, cx);
        }
        self.send(Effect::Lock, Job::Lock { draft, saving }, cx);
    }

    fn invalidate_note(&self, id: &str) {
        if let Some(row) = self.rows.iter().position(|i| self.db.notes[*i].id == id) {
            self.list_scroll.splice(row..row + 1, 1);
        }
    }

    fn index_note_ids(&mut self) {
        self.note_indices.clear();
        for (index, note) in self.db.notes.iter().enumerate() {
            self.note_indices.entry(note.id.clone()).or_insert(index);
        }
    }

    fn index_rows(&mut self) {
        let anchor = self.list_scroll.logical_scroll_top();
        self.rows.clear();
        self.book_counts.clear();
        for (i, note) in self.db.notes.iter().enumerate() {
            if let Some(count) = self.book_counts.get_mut(&note.book_id) {
                *count += 1;
            } else {
                self.book_counts.insert(note.book_id.clone(), 1);
            }
            if self.selected.as_ref().is_none_or(|id| id == &note.book_id) {
                self.rows.push(i);
            }
        }
        if self.selected.is_none() {
            self.rows
                .sort_by_key(|i| std::cmp::Reverse(self.db.notes[*i].modified));
        }
        self.list_scroll.reset(self.rows.len());
        if anchor.item_ix < self.rows.len() {
            self.list_scroll.scroll_to(anchor);
        }
    }

    fn select(&mut self, id: Option<String>) {
        if self.selected != id || self.home.active || self.home.inbox {
            self.library_revision = self.library_revision.wrapping_add(1);
        }
        self.note_move = None;
        self.stop_quick_recording();
        self.selected = id;
        self.agenda = false;
        self.home.active = false;
        self.home.inbox = false;
        self.list_scroll.reset(0);
        self.index_rows();
    }

    fn key(&mut self, e: &KeystrokeEvent, w: &mut Window, cx: &mut Cx) {
        self.last_input = Instant::now();
        let key = e.keystroke.key.as_str();
        let ctrl = e.keystroke.modifiers.control && !e.keystroke.modifiers.alt;
        if self.presentation.is_some() {
            self.presentation_key(&e.keystroke, w, cx);
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.input_blocked() {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.quick_key(key, ctrl, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            cx.notify();
            return;
        }
        if self.feed.reader.is_some() {
            match key {
                "escape" => self.close_feed_reader(w, cx),
                "up" | "down" | "pageup" | "pagedown" | " " | "home" | "end" => {
                    self.scroll_feed_reader(key);
                }
                "o" if !ctrl => {
                    if let Some(url) = self
                        .feed
                        .reader
                        .as_ref()
                        .and_then(|reader| reader.article.as_ref())
                        .and_then(|article| article.url.clone())
                    {
                        cx.open_url(&url);
                    }
                }
                "r" if !ctrl => self.refresh_reader_force(cx),
                _ => {}
            }
            cx.stop_propagation();
            w.prevent_default();
            cx.notify();
            return;
        }
        if let Some(session) = &self.sheet {
            let consumed = if let Some(view) = session.view().cloned() {
                view.update(cx, |ed, cx| ed.handle_keystroke(e, w, cx))
            } else {
                if key == "escape" {
                    self.close_sheet_for_lock(false, w, cx);
                }
                true
            };
            if consumed {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.panel == Panel::None && self.emoji_picker.open {
            match key {
                "escape" => {
                    if self.emoji_picker.tone_bar != emoji::ToneBar::Closed {
                        self.emoji_picker.tone_bar = emoji::ToneBar::Closed;
                    } else {
                        self.close_emoji_picker(w, cx);
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    cx.notify();
                    return;
                }
                "enter" => {
                    if let Some(emo) = self.emoji_picker.selected_emoji() {
                        self.select_emoji(emo, w, cx);
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    cx.notify();
                    return;
                }
                "up" | "down" | "left" | "right" => {
                    let search_empty = self.emoji_picker.search.read(cx).value().trim().is_empty();
                    if self.emoji_picker.move_selection(key, search_empty) {
                        cx.stop_propagation();
                        w.prevent_default();
                        cx.notify();
                    }
                    return;
                }
                "k" if ctrl => {}
                _ => return,
            }
        }
        if self.panel == Panel::None
            && (self.flashcard_escape(key, w, cx) || self.table_edit_key(key, w, cx))
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.panel == Panel::None && key == "s" && ctrl && self.form_settings.is_some() {
            self.save_form_settings(w, cx);
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.panel == Panel::None && key == "escape" && self.form_settings.is_some() {
            self.close_form_settings(w, cx);
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.panel == Panel::None && key == "escape" && self.close_full_table_key(w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.panel == Panel::None && self.board_has_focus(w, cx) {
            if key == "escape" {
                self.close_board(w, cx);
                cx.stop_propagation();
                w.prevent_default();
            } else if key == "enter" && self.board_enter(ctrl, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.insert_open && key == "escape" {
            self.insert_open = false;
            cx.notify();
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.panel == Panel::None
            && let Some(draft) = &self.draft
            && draft
                .body
                .update(cx, |ed, cx| ed.handle_variable_key(&e.keystroke, w, cx))
        {
            cx.stop_propagation();
            w.prevent_default();
            cx.notify();
            return;
        }
        if self.panel == Panel::None
            && key == "escape"
            && let Some(draft) = &self.draft
            && draft.body.update(cx, |ed, cx| {
                ed.dismiss_suggestion(cx)
                    || (ed.date_menu(w).is_some() && ed.ignore_date_at_cursor(cx))
            })
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        match (self.panel, key) {
            (Panel::None, "escape") if self.mic_mode != MicUiMode::Idle => match self.mic_mode {
                MicUiMode::Recording => {
                    self.sound(audio::Action::Stop);
                    self.mic_mode = MicUiMode::Idle;
                }
                _ => self.mic_mode = MicUiMode::Idle,
            },
            (Panel::None, "escape") if self.draft.is_some() => self.finish(w, cx),
            (Panel::None, "escape") if self.agenda => self.agenda = false,
            (Panel::Themes, "escape") => self.show(Panel::Settings, w, cx),
            (Panel::PdfViewer, "escape")
                if self
                    .pdf_viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.search_open) =>
            {
                self.close_pdf_search(w, cx);
            }
            (Panel::TableQuery, _) if self.query_key(key, ctrl, w, cx) => {}
            (_, "escape") => self.dismiss(w, cx),
            (Panel::VariablePicker, "tab") if self.tab_variable_picker(w, cx) => {}
            (Panel::VariablePicker, "enter") => self.confirm_variable_picker(w, cx),
            (Panel::None, "k") if ctrl && e.keystroke.modifiers.shift && self.draft.is_some() => {
                self.open_link_search(w, cx);
            }
            (Panel::None, "k") if ctrl => self.show(
                if self.draft.is_some() {
                    Panel::NoteSearch
                } else {
                    Panel::Search
                },
                w,
                cx,
            ),
            (Panel::Search | Panel::NoteSearch, "k") if ctrl && !e.keystroke.modifiers.shift => {
                self.query.update(cx, |input, cx| input.focus(w, cx));
            }
            (Panel::None, "n") if ctrl && self.draft.is_none() => self.new_note(w, cx),
            (Panel::None, "enter")
                if self
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.title.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                let d = self.draft.as_ref().unwrap();
                d.body.update(cx, |s, cx| s.focus(w, cx));
            }
            (Panel::None, "tab")
                if !e.keystroke.modifiers.shift
                    && !ctrl
                    && !e.keystroke.modifiers.alt
                    && !e.keystroke.modifiers.platform
                    && self
                        .draft
                        .as_ref()
                        .is_some_and(|d| d.title.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                let d = self.draft.as_ref().unwrap();
                d.body.update(cx, |s, cx| s.focus(w, cx));
            }
            (Panel::None, "s") if ctrl && self.draft.is_some() => self.finish(w, cx),
            (Panel::None, "b" | "i") if ctrl && self.draft.is_some() => {
                let mark = if key == "b" {
                    rich_doc::Mark::Bold
                } else {
                    rich_doc::Mark::Italic
                };
                if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
                    d.body.update(cx, |ed, cx| ed.toggle_mark(mark, w, cx));
                }
            }
            (Panel::Search | Panel::NoteSearch, "up" | "down" | "n" | "p")
                if ctrl || matches!(key, "up" | "down") =>
            {
                let backward = matches!(key, "up" | "p");
                if self.link_search.is_some() {
                    let len = self.matches.len();
                    if len > 0 {
                        self.cursor = if backward {
                            (self.cursor + len - 1) % len
                        } else {
                            (self.cursor + 1) % len
                        };
                        self.link_results.scroll_to_reveal_item(self.cursor);
                        self.scroll_link_preview();
                    }
                } else {
                    self.step_search_result(backward);
                }
            }
            (Panel::Gallery, "left" | "right") => self.step_photo(key == "right"),
            (Panel::PdfViewer, "left" | "pageup") if !self.pdf_search_focused(w, cx) => {
                self.step_pdf_page(-1);
            }
            (Panel::PdfViewer, "right" | "pagedown") if !self.pdf_search_focused(w, cx) => {
                self.step_pdf_page(1);
            }
            (Panel::PdfViewer, "=" | "+") if ctrl => self.zoom_pdf(0.2),
            (Panel::PdfViewer, "-") if ctrl => self.zoom_pdf(-0.2),
            (Panel::PdfViewer, "f") if ctrl => self.open_pdf_search(w, cx),
            (Panel::PdfViewer, "z")
                if ctrl && !e.keystroke.modifiers.shift && !self.pdf_search_focused(w, cx) =>
            {
                self.undo_pdf_annotation(w, cx);
            }
            (Panel::PdfViewer, "tab")
                if self.pdf_search_focused(w, cx) && !e.keystroke.modifiers.shift =>
            {
                if !self.accept_pdf_suggestion(0, w, cx) {
                    return;
                }
            }
            (Panel::PdfViewer, "enter" | "up" | "down") if self.pdf_search_focused(w, cx) => {
                self.step_pdf_search(key != "up" && !e.keystroke.modifiers.shift);
            }
            (Panel::Unlock, "backspace") if self.vault_entry.pin_mode => {
                self.vault_digit(None, w, cx);
            }
            (Panel::Unlock, _)
                if self.vault_entry.pin_mode
                    && !ctrl
                    && !e.keystroke.modifiers.platform
                    && e.keystroke.key_char.as_deref().is_some_and(|text| {
                        text.len() == 1 && text.as_bytes()[0].is_ascii_digit()
                    }) =>
            {
                let digit = e
                    .keystroke
                    .key_char
                    .as_deref()
                    .and_then(|text| text.chars().next());
                self.vault_digit(digit, w, cx);
            }
            (
                Panel::Search
                | Panel::NoteSearch
                | Panel::Date
                | Panel::Unlock
                | Panel::Join
                | Panel::Create
                | Panel::Rename
                | Panel::DeleteBook
                | Panel::Routine
                | Panel::Album,
                "enter",
            ) => self.apply(w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }
}

#[cfg(windows)]
fn installer_mutex() -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::{os::windows::io::FromRawHandle, ptr};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    // Inno Setup checks for this handle before installing or uninstalling.
    let name: Vec<_> = "Local\\SputnikDesktop-22F553E8-D693-4192-B994-DC4BEAE231FE\0"
        .encode_utf16()
        .collect();
    // SAFETY: name is NUL-terminated and the null attributes select the default ACL.
    let handle = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a successful call returns a handle owned by this process.
    Ok(unsafe { FromRawHandle::from_raw_handle(handle) })
}

fn main() -> anyhow::Result<()> {
    // Development builds can run the service from the same executable.
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--sync-daemon")) {
        return sputnik_desktop::sync_service::run(arg.as_deref());
    }
    #[cfg(windows)]
    let _installer_mutex = installer_mutex()?;
    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .run(|cx| {
            gpui_component::init(cx);
            cx.set_global(scroll::Scrolling::load());
            note_table::init(cx);
            ensure_ui_font_has_bold(cx);
            let _ = cx.text_system().add_fonts(vec![std::borrow::Cow::Borrowed(
                sheet::HANDWRITING_FONT_BYTES,
            )]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1100.), px(780.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(780.), px(570.))),
                    app_id: Some("sputnik-desktop".into()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Sputnik");
                    let app = cx.new(|cx| Notebook::new(window, cx));
                    cx.new(|cx| Root::new(app, window, cx))
                },
            )
            .expect("Nie można otworzyć okna");
            cx.activate(true);
        });
    Ok(())
}
