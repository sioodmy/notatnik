#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod audio;
mod dates;
mod editor;
mod emoji;
mod media;
mod panels;
mod pdf_viewer;
mod proofreading;
mod rich_doc;
mod rich_editor;
mod sheet;
mod store;
mod transcript;
mod ui;
mod whisper;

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

fn ensure_ui_font_has_bold(cx: &mut App) {
    // Embed the display family so packaged builds use the same typography.
    let fonts: &[&[u8]] = &[
        include_bytes!("../assets/fonts/InterDisplay-Regular.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Medium.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-SemiBold.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Bold.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-Italic.ttf"),
        include_bytes!("../assets/fonts/InterDisplay-BoldItalic.ttf"),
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

#[derive(PartialEq, Clone, Copy, Default)]
enum Panel {
    #[default]
    None,
    Search,
    Create,
    Rename,
    Settings,
    Unlock,
    Share,
    Join,
    Date,
    Album,
    Voice,
    Gallery,
    PdfViewer,
    Delete,
    Discard,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum MicCaptureKind {
    #[default]
    Voice,
    Dictate,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum MicUiMode {
    #[default]
    Idle,
    Picker,
    Recording(MicCaptureKind),
    TranscribingDictation(u64),
}

struct Draft {
    original: Note,
    title: Field,
    emoji: String,
    body: Entity<rich_editor::RichEditor>,
    media: Vec<Media>,
    media_changed: bool,
    read_only: bool,
}

struct Notebook {
    focus: FocusHandle,
    db: Snapshot,
    selected: Option<String>,
    collapsed: bool,
    agenda: bool,
    date: NaiveDate,
    events: Vec<Hit>,
    calendar_id: u64,
    picker: dates::Picker,
    emoji_picker: emoji::EmojiPicker,
    draft: Option<Draft>,
    panel: Panel,
    form: Field,
    secret: Field,
    color: String,
    invite: Option<String>,
    addresses: Vec<String>,
    query: Field,
    scope: bool,
    search_id: u64,
    search_pending: bool,
    matches: Vec<Hit>,
    cursor: usize,
    list_scroll: ListState,
    view_motion: Option<ui::ViewMotion>,
    was_reading: bool,
    note_move: Option<ui::NoteMove>,
    task_pulse: Option<(String, usize, Instant)>,
    rows: Vec<usize>,
    book_counts: HashMap<String, usize>,
    search_scroll: ScrollHandle,
    expanded: HashSet<String>,
    comparing: Option<String>,
    live_sent: Option<Note>,
    live_sync_pending: bool,
    live_sync_failed: bool,
    finish_after_live: bool,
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
    whisper: whisper::WhisperHandle,
    proofreading: proofreading::Model,
    bielik_badge: Entity<proofreading::Badge>,
    whisper_state: whisper::WhisperState,
    mic_mode: MicUiMode,
    dictation_seq: u64,
    dictation_preview: Option<(u64, std::sync::Arc<()>)>,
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
    sync_index: usize,
    close_after_save: bool,
    sheet: Option<sheet::Session>,
    sheet_morph: Option<sheet::Morph>,
    sheet_card_bounds: HashMap<String, Bounds<Pixels>>,
}

impl Notebook {
    fn new(w: &mut Window, cx: &mut Cx) -> Self {
        let (worker, results) = store::start();
        let (audio, sound) = audio::start();
        let (pdf_render, pdf_pages) = pdf_viewer::start_renderer();
        let (proofreading, proofreading_events) = proofreading::Model::start();
        let (whisper, whisper_events) = whisper::start(proofreading.clone());
        let notebook = cx.weak_entity();
        let bielik_badge = cx.new(|_| proofreading::Badge::new(notebook, proofreading.clone()));
        cx.spawn_in(w, async move |this, cx| {
            while proofreading_events.recv().await.is_ok() {
                if this.update_in(cx, |_, _, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.on_app_quit(|s, _| {
            s.proofreading.shutdown();
            async {}
        })
        .detach();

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
            while let Ok(ev) = whisper_events.recv().await {
                if this
                    .update_in(cx, |s, w, cx| s.receive_whisper_event(ev, w, cx))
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
                if s.busy.is_some() {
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
            if s.panel == Panel::Search && matches!(ev, InputEvent::Change) {
                s.search(cx);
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
            whisper,
            proofreading,
            bielik_badge,
            whisper_state: whisper::WhisperState::Idle,
            mic_mode: MicUiMode::Idle,
            dictation_seq: 0,
            dictation_preview: None,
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
            db: Snapshot::default(),
            selected: None,
            collapsed: false,
            agenda: false,
            date: Local::now().date_naive(),
            events: vec![],
            calendar_id: 0,
            picker: dates::Picker::default(),
            emoji_picker,
            draft: None,
            panel: Panel::None,
            color: String::new(),
            invite: None,
            scope: false,
            search_id: 0,
            search_pending: false,
            matches: vec![],
            cursor: 0,
            list_scroll: ListState::new(0, ListAlignment::Top, px(360.)),
            view_motion: None,
            was_reading: false,
            note_move: None,
            task_pulse: None,
            rows: Vec::new(),
            book_counts: HashMap::new(),
            search_scroll: ScrollHandle::new(),
            expanded: HashSet::new(),
            comparing: None,
            live_sent: None,
            live_sync_pending: false,
            live_sync_failed: false,
            finish_after_live: false,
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
            sync_index: 0,
            addresses: vec![],
            close_after_save: false,
            sheet: None,
            sheet_morph: None,
            sheet_card_bounds: HashMap::new(),
        };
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
        self.db.notes.iter().find(|n| n.id == id)
    }
    fn writable(&self, id: &str) -> bool {
        self.book(id).is_some_and(|b| !b.read_only)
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
            self.busy = None;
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
        // A reply from before a lock, or from an obsolete query, must never re-open private data.
        if epoch != self.epoch {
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
        {
            return;
        }
        if effect == Effect::BackgroundSync {
            self.live_sync_failed = result.is_err();
            self.live_sync_pending = false;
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
        match result {
            Err(error) => {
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
                    self.search_scroll.set_offset(point(px(0.), px(0.)));
                }
                _ => self.events = hits,
            },
            Ok(Reply::Touched) => return,
            Ok(Reply::Invite(invite)) => {
                if self.panel == Panel::Share {
                    self.invite = Some(invite);
                }
            }
            Ok(Reply::Addresses(items)) => self.addresses = items,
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
            Ok(Reply::Snapshot(mut db, recovered, pending)) => {
                let first = self.db.books.is_empty();
                if first || self.db.settings.theme != db.settings.theme {
                    let mode = if db.settings.theme == "dark" {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    };
                    Theme::change(mode, Some(w), cx);
                    ensure_ui_font_has_bold(cx);
                }
                if first {
                    self.selected = db.books.first().map(|b| b.id.clone());
                }
                let variant = db.created_id.clone();
                if let Some(id) = db.created_id.take()
                    && db.books.iter().any(|b| b.id == id)
                {
                    self.select(Some(id));
                }
                self.db = db;
                if let Some(d) = self.draft.as_ref() {
                    let lang = self.db.settings.language.clone();
                    d.body.update(cx, |ed, _| ed.set_language(&lang));
                }
                self.index_rows();
                if effect == Effect::MoveNote {
                    self.finish_note_move();
                }
                if !self.agenda
                    && self.selected.is_some()
                    && variant.as_ref().is_some_and(|id| self.note(id).is_some())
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
                ) {
                    self.refresh_editor(effect, variant, w, cx);
                    if effect == Effect::LiveSave && std::mem::take(&mut self.finish_after_live) {
                        self.finish(w, cx);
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
                if matches!(
                    effect,
                    Effect::Save | Effect::Finish | Effect::Unlock | Effect::Import
                ) {
                    self.dismiss(w, cx);
                }
                if effect == Effect::Save {
                    self.draft = None;
                    self.focus.focus(w, cx);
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
                if self.panel == Panel::Search {
                    self.search(cx);
                }
                self.calendar(cx);
                self.enqueue_lazy_transcriptions();
            }
        }
        cx.notify();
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
        if d.body.read(cx).value_ref() != remote.body {
            d.body
                .update(cx, |ed, cx| ed.set_from_markdown(&remote.body, cx));
        }
        d.media = remote.media.clone();
        d.media_changed = false;
        d.original = remote;
    }

    fn tick(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.sheet.is_some() {
            return;
        }
        if self.last_input.elapsed().as_secs() >= 300 {
            self.lock(w, cx);
            self.last_input = Instant::now();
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
        if w.is_window_active()
            && self.last_sync.elapsed().as_secs() >= 60
            && self.busy.is_none()
            && self.draft.is_none()
            && self.panel == Panel::None
        {
            let books: Vec<_> = self.db.books.iter().filter(|b| b.connected).collect();
            if !books.is_empty() {
                let id = &books[self.sync_index % books.len()].id;
                self.sync_index += 1;
                self.command(Effect::BackgroundSync, json!({"op":"sync","bookId":id}), cx);
            }
            self.last_sync = Instant::now();
        }
    }

    fn lock(&mut self, w: &mut Window, cx: &mut Cx) {
        self.dictation_preview = None;
        self.sound(audio::Action::Stop);
        if matches!(self.panel, Panel::Unlock | Panel::Share | Panel::Join) {
            self.dismiss(w, cx);
        }
        if !self.db.books.iter().any(|b| b.unlocked) && self.busy != Some(Effect::Unlock) {
            return;
        }
        let private = self.draft.as_ref().is_some_and(|d| d.original.hidden);
        let saving = self.busy == Some(Effect::Save);
        let draft = if private {
            self.emoji_picker.close();
            let note = self.changed(cx);
            self.draft = None;
            note
        } else {
            None
        };
        media::clear_image_cache(cx);
        self.live_sent = None;
        self.finish_after_live = false;
        self.live_sync_pending = false;
        self.epoch += 1;
        self.busy = None;
        self.db.notes.retain(|n| !n.hidden);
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
        if private || !matches!(self.panel, Panel::Album | Panel::Voice | Panel::Settings) {
            self.dismiss(w, cx);
        }
        self.send(Effect::Lock, Job::Lock { draft, saving }, cx);
    }

    fn invalidate_note(&self, id: &str) {
        if let Some(row) = self.rows.iter().position(|i| self.db.notes[*i].id == id) {
            self.list_scroll.splice(row..row + 1, 1);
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
        self.view_motion = Some(ui::ViewMotion::new(9.));
        self.note_move = None;
        self.selected = id;
        self.agenda = false;
        self.list_scroll.reset(0);
        self.index_rows();
    }

    fn key(&mut self, e: &KeystrokeEvent, w: &mut Window, cx: &mut Cx) {
        self.last_input = Instant::now();
        let key = e.keystroke.key.as_str();
        let ctrl = e.keystroke.modifiers.control && !e.keystroke.modifiers.alt;
        if self.busy.is_some() {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if let Some(session) = &self.sheet {
            let view = session.view.clone();
            let consumed = view.update(cx, |ed, cx| ed.handle_keystroke(e, w, cx));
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
                _ => return,
            }
        }
        if self.panel == Panel::None
            && key == "escape"
            && let Some(draft) = &self.draft
            && draft.body.update(cx, |ed, cx| ed.dismiss_suggestion(cx))
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        match (self.panel, key) {
            (Panel::None, "escape") if self.mic_mode != MicUiMode::Idle => {
                self.dictation_preview = None;
                if matches!(self.mic_mode, MicUiMode::Recording(_)) {
                    self.sound(audio::Action::Stop);
                }
                self.mic_mode = MicUiMode::Idle;
            }
            (Panel::None, "escape") if self.draft.is_some() => self.finish(w, cx),
            (Panel::None, "escape") if self.agenda => self.agenda = false,
            (_, "escape") => self.dismiss(w, cx),
            (Panel::None, "k") if ctrl && self.draft.is_none() => self.show(Panel::Search, w, cx),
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
            (Panel::Search, "up" | "down") | (Panel::Search, "n" | "p")
                if ctrl || matches!(key, "up" | "down") =>
            {
                if !self.matches.is_empty() {
                    let len = self.matches.len();
                    self.cursor = if matches!(key, "up" | "p") {
                        (self.cursor + len - 1) % len
                    } else {
                        (self.cursor + 1) % len
                    };
                    self.search_scroll.scroll_to_item(self.cursor + 1);
                }
            }
            (Panel::Gallery, "left" | "right") => self.step_photo(key == "right"),
            (Panel::PdfViewer, "left" | "pageup")
                if !self
                    .pdf_viewer
                    .as_ref()
                    .is_some_and(|v| v.search_input.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                self.step_pdf_page(-1);
            }
            (Panel::PdfViewer, "right" | "pagedown")
                if !self
                    .pdf_viewer
                    .as_ref()
                    .is_some_and(|v| v.search_input.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                self.step_pdf_page(1);
            }
            (Panel::PdfViewer, "=" | "+") if ctrl => self.zoom_pdf(0.2),
            (Panel::PdfViewer, "-") if ctrl => self.zoom_pdf(-0.2),
            (Panel::PdfViewer, "f") if ctrl => {
                if let Some(v) = self.pdf_viewer.as_mut() {
                    v.search_open = true;
                    v.search_input.update(cx, |inp, cx| inp.focus(w, cx));
                }
            }
            (Panel::PdfViewer, "enter")
                if self
                    .pdf_viewer
                    .as_ref()
                    .is_some_and(|v| v.search_input.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                self.step_pdf_search(!e.keystroke.modifiers.shift);
            }
            (
                Panel::Search
                | Panel::Date
                | Panel::Unlock
                | Panel::Join
                | Panel::Create
                | Panel::Rename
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

fn main() {
    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .run(|cx| {
            gpui_component::init(cx);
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
}
