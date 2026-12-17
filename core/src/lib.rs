//! One offline engine per app installation. UI commands are serialized by the
//! caller. Incoming peer changes commit under the same lock as local writes.
mod archive;
mod crypto;
pub mod dates_nlp;
pub mod feed;
pub mod flashcards;
pub mod inline_math;
mod inbox;
mod model;
pub mod note_links;
pub mod note_table;
pub mod note_widgets;
pub mod pdf;
pub mod queries;
mod reconcile;
pub mod routines;
pub mod social_preview;
mod storage;
mod sync;
pub mod table_query;
#[cfg(test)]
mod tests;
pub mod themes;
pub mod time_nlp;
mod transport;
pub mod variables;

use anyhow::{Context, Result, anyhow, ensure};
use crypto::{Secret, Vault};
use model::{Backup, Book, Content, Document, Entry, Id, Library, Media};
use queries::Indexed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, Weak},
};
use storage::Storage;
use sync::{Connection, Listener};
use zeroize::Zeroizing;

pub fn is_pairing_invitation(code: &str) -> bool {
    sync::Invite::parse(code).is_ok()
}

/// Replaces a recording's media marker with editable transcript paragraphs.
/// Older notes can have attachments without a marker, so append in that case.
pub fn replace_audio_with_transcript(
    body: &str,
    media_id: &str,
    transcript: &str,
) -> Option<String> {
    use grep_matcher::Matcher;
    static TIMESTAMP: std::sync::LazyLock<grep_regex::RegexMatcher> =
        std::sync::LazyLock::new(|| {
            grep_regex::RegexMatcher::new(r"^\[[0-9]{1,2}:[0-9]{2}(?::[0-9]{2})?\]\s*").unwrap()
        });
    let paragraphs: Vec<_> = transcript
        .lines()
        .map(str::trim)
        .map(|line| {
            TIMESTAMP
                .find(line.as_bytes())
                .ok()
                .flatten()
                .map_or(line, |matched| &line[matched.end()..])
        })
        .filter(|line| !line.is_empty())
        .collect();
    if paragraphs.is_empty() {
        return None;
    }

    let marker = format!("!{{{media_id}}}");
    let mut found = false;
    let mut lines = Vec::new();
    for line in body.split('\n') {
        if line.trim() == marker {
            let indent = &line[..line.len() - line.trim_start_matches('\t').len()];
            lines.extend(paragraphs.iter().map(|text| format!("{indent}{text}")));
            found = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    if !found {
        if lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.extend(paragraphs.iter().map(ToString::to_string));
    }
    Some(lines.join("\n"))
}

#[derive(Deserialize)]
struct LinkDraft {
    id: Option<Id>,
    title: String,
    body: String,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Command {
    Snapshot {
        #[serde(default)]
        changes_only: bool,
    },
    PreviewVariables {
        book_id: Id,
        id: Option<Id>,
        title: String,
        body: String,
    },
    CreateBook {
        name: String,
        color: String,
    },
    RenameBook {
        book_id: Id,
        name: String,
        color: String,
    },
    DeleteBook {
        book_id: Id,
        confirmation: String,
    },
    SaveNote {
        book_id: Id,
        id: Option<Id>,
        revision: Option<Id>,
        base: Option<Content>,
        #[serde(default)]
        was_hidden: bool,
        #[serde(default)]
        inherit_media: bool,
        title: String,
        emoji: String,
        body: String,
        media: Vec<Media>,
    },
    SaveRoutine {
        id: Option<Id>,
        title: String,
        items: Vec<routines::ItemEdit>,
        day: chrono::NaiveDate,
    },
    PreviewRoutine {
        routine: Option<routines::Routine>,
        title: String,
        items: Vec<routines::ItemEdit>,
        day: chrono::NaiveDate,
    },
    SubmitTableForm {
        book_id: Id,
        source_note_id: Option<Id>,
        target_note_id: Id,
        form: note_table::Form,
        row: note_table::Row,
    },
    CheckRoutine {
        id: Id,
        note_id: Option<Id>,
        media_id: Option<String>,
        item_id: Id,
        day: chrono::NaiveDate,
        checked: bool,
    },
    DeleteRoutine {
        id: Id,
    },
    CaptureQuickNote {
        book_id: Id,
        text: String,
        audio: Option<Media>,
    },
    FileQuickNote {
        id: Id,
        revision: Id,
        target_id: Option<Id>,
        target_revision: Option<Id>,
        stash_id: Option<String>,
    },
    Upcoming {
        day: chrono::NaiveDate,
    },
    Move {
        id: Id,
        direction: i8,
    },
    SwapNotes {
        id: Id,
        target_id: Id,
    },
    ResolveConflict {
        id: Id,
        revision: Id,
        original_revision: Id,
        keep_variant: bool,
    },
    DeleteNote {
        id: Id,
        revision: Id,
    },
    Unlock {
        book_id: Id,
        password: String,
    },
    Lock {
        book_id: Option<Id>,
    },
    Protect {
        id: Id,
        revision: Id,
        hidden: bool,
    },
    Settings {
        language: String,
        theme: String,
        sleep_days: u8,
        #[serde(default)]
        audio_cleanup_days: u8,
        #[serde(default = "model::default_audio_cleanup_min_mb")]
        audio_cleanup_min_mb: u8,
    },
    Search {
        query: String,
        book_id: Option<Id>,
        link_draft: Option<LinkDraft>,
    },
    Calendar {
        month: String,
    },
    TouchMedia {
        media_id: String,
        note_id: Option<Id>,
    },
    Export,
    Import {
        json: String,
    },
    Addresses,
    Connect {
        book_id: Id,
        address: SocketAddr,
    },
    Invite {
        book_id: Id,
        read_only: bool,
        #[serde(default)]
        address: Option<SocketAddr>,
    },
    Join {
        invite: String,
        #[serde(default)]
        name: Option<String>,
    },
    RevokeDevice {
        book_id: Id,
        device_id: Id,
    },
    Sync {
        book_id: Id,
        #[serde(default)]
        changes_only: bool,
    },
    Disconnect {
        book_id: Id,
    },
    ExtractPdf {
        data: String,
    },
    SetTranscript {
        note_id: Id,
        media_id: String,
        transcript: String,
        #[serde(default)]
        duration_secs: Option<u32>,
        #[serde(default)]
        anchor_date: Option<String>,
    },
    ConvertAudioToText {
        note_id: Id,
        media_id: String,
        #[serde(default)]
        plain: bool,
    },
    SetAudioPolicy {
        note_id: Id,
        media_id: String,
        policy: Option<String>,
    },
    SweepAudioCleanup {
        #[serde(default)]
        now_ms: Option<u64>,
    },
    ParseDates {
        text: String,
        #[serde(default)]
        anchor_date: Option<String>,
        #[serde(default)]
        anchor_ms: Option<u64>,
        #[serde(default)]
        is_long: bool,
    },
    DateSuggestions {
        text: String,
        anchor_date: String,
    },
}

struct Repository {
    storage: Storage,
    library: Arc<Library>,
    generation: u64,
}
impl Repository {
    fn commit(&mut self, mut next: Library) -> Result<()> {
        let remaining: HashSet<_> = next
            .books
            .iter()
            .flat_map(|b| &b.data.notes)
            .filter(|n| n.has_media())
            .map(|n| n.id)
            .collect();
        next.last_played.retain(|id, _| remaining.contains(id));
        next.validate()?;
        self.storage.save(&next)?;
        self.library = Arc::new(next);
        self.generation += 1;
        Ok(())
    }
}

#[derive(PartialEq)]
struct DisplayedNote {
    book: Id,
    revision: Id,
    last_media_use: u64,
    modified: u64,
    hidden: bool,
    inbox: bool,
    conflict: Option<Id>,
}

#[derive(Default)]
struct SnapshotCache {
    token: Option<Id>,
    rows: HashMap<Id, (usize, DisplayedNote)>,
}

#[derive(PartialEq)]
struct VariableSourceStamp {
    id: Id,
    revision: Id,
    modified: u64,
    conflict: bool,
}

struct CachedBookVariables {
    sources: Vec<VariableSourceStamp>,
    view: Option<Value>,
}

pub struct Engine {
    listeners: HashMap<SocketAddr, Listener>,
    repo: Arc<Mutex<Repository>>,
    keys: HashMap<Id, Secret>,
    index: HashMap<Id, Indexed>,
    indexed_library: Weak<Library>,
    displayed_library: Weak<Library>,
    snapshot_cache: SnapshotCache,
    variable_cache: HashMap<Id, CachedBookVariables>,
    join_attempt: Option<(Id, [u8; 32])>,
}

fn variable_clock(book: &Book) -> u64 {
    let last = book
        .data
        .notes
        .iter()
        .map(|note| note.modified)
        .max()
        .unwrap_or(0);
    variables::next_change_time(archive::now(), last)
}

const DAY_MS: u64 = 86_400_000;

fn sweep_expired_audio(
    lib: &mut Library,
    keys: &HashMap<Id, Secret>,
    now_ms: u64,
) -> Result<usize> {
    let default_days = lib.settings.audio_cleanup_days as u64;
    let default_min_bytes = (lib.settings.audio_cleanup_min_mb as usize) * 1024 * 1024;
    let mut converted = 0usize;
    for book in &mut lib.books {
        if book.read_only() {
            continue;
        }
        let key = keys.get(&book.id);
        for entry in &mut book.data.notes {
            if entry.inbox {
                continue;
            }
            let private = entry.hidden();
            if private && key.is_none() {
                continue;
            }
            let Some(current) = entry.read(key)? else {
                continue;
            };
            let mut changed = false;
            let mut updated_media = current.media.clone();
            for m in &mut updated_media {
                if m.kind != "audio" {
                    continue;
                }
                if !m
                    .transcript
                    .as_deref()
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    continue;
                }
                let (days, min_bytes) = match m.audio_policy.as_deref() {
                    Some("keep") => continue,
                    Some("auto7") => (7u64, 0usize),
                    Some("auto14") => (14u64, 0usize),
                    Some("auto30") => (30u64, 0usize),
                    Some("auto90") => (90u64, 0usize),
                    _ => {
                        if default_days == 0 {
                            continue;
                        }
                        (default_days, default_min_bytes)
                    }
                };
                if min_bytes > 0 && m.decoded_bytes() < min_bytes {
                    continue;
                }
                let anchor = m.recorded_at.unwrap_or(entry.modified);
                if now_ms.saturating_sub(anchor) >= days * DAY_MS && m.convert_to_text_block() {
                    changed = true;
                    converted += 1;
                }
            }
            if changed {
                let updated_content = Arc::new(Content {
                    title: current.title.clone(),
                    emoji: current.emoji.clone(),
                    body: current.body.clone(),
                    variable_times: variables::retime(
                        &current.body,
                        &[(&current.body, &current.variable_times, entry.modified)],
                        entry.modified,
                    ),
                    media: updated_media,
                });
                let mut updated = Entry::write(entry.id, updated_content, key.filter(|_| private))?;
                updated.conflict_of = entry.conflict_of;
                updated.inbox = entry.inbox;
                *entry = updated;
            }
        }
    }
    Ok(converted)
}

impl Engine {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let (storage, mut library) = Storage::open(dir.as_ref())?;
        // Opportunistic startup cleanup for expired transcribed voice notes (never fails open).
        if sweep_expired_audio(&mut library, &HashMap::new(), archive::now()).unwrap_or(0) > 0 {
            let _ = storage.save(&library);
        }
        let addresses = library
            .books
            .iter()
            .filter_map(|b| b.connection.as_ref()?.address())
            .collect::<HashSet<_>>();
        let repo = Arc::new(Mutex::new(Repository {
            storage,
            library: Arc::new(library),
            generation: 0,
        }));
        let mut engine = Self {
            repo,
            listeners: HashMap::new(),
            keys: HashMap::new(),
            index: HashMap::new(),
            indexed_library: Weak::new(),
            displayed_library: Weak::new(),
            snapshot_cache: SnapshotCache::default(),
            variable_cache: HashMap::new(),
            join_attempt: None,
        };
        // A missing Wi-Fi interface must not prevent offline startup. `sync`
        // retries the bind and returns the actual error to the UI.
        for addr in addresses {
            let _ = engine.listen(addr);
        }
        Ok(engine)
    }
    /// Connected notebooks to visit on the next desktop background sync pass.
    pub fn connected_books(&self) -> Result<Vec<Id>> {
        Ok(self
            .db()?
            .library
            .books
            .iter()
            .filter(|book| book.connection.is_some())
            .map(|book| book.id)
            .collect())
    }

    /// Sync without creating a UI snapshot or marking incoming changes as displayed.
    pub fn sync_book(&mut self, id: Id) -> Result<()> {
        let (mut library, generation) = {
            let db = self.db()?;
            (db.library.clone(), db.generation)
        };
        let book = library
            .books
            .iter()
            .find(|book| book.id == id)
            .context("Notebook not found")?;
        let pairing = book.connection.as_ref().context("Notebook not paired")?;
        if let Some(address) = pairing.address() {
            let listening = self.listeners.contains_key(&address);
            self.listen(address)?;
            if !listening {
                self.displayed_library = Weak::new();
            }
            return Ok(());
        }
        let book = Arc::make_mut(&mut library).book_mut(id)?;
        let vault = book.data.vault.clone();
        if !sync::exchange(book, self.keys.get(&id))? {
            return Ok(());
        }
        let vault_changed = book.data.vault != vault;
        if vault_changed {
            book.pin_length = None;
        }
        {
            let mut db = self.db()?;
            ensure!(
                generation == db.generation,
                "A peer updated the library. Please retry."
            );
            db.commit(Arc::unwrap_or_clone(library))?;
        }
        if vault_changed {
            self.keys.remove(&id);
            self.index.clear();
            self.indexed_library = Weak::new();
        }
        Ok(())
    }

    /// Drop all state belonging to a disconnected desktop UI session.
    pub fn close_session(&mut self) {
        self.keys.clear();
        self.index.clear();
        self.indexed_library = Weak::new();
        self.displayed_library = Weak::new();
        self.snapshot_cache = SnapshotCache::default();
        self.variable_cache.clear();
        self.join_attempt = None;
    }

    fn listen(&mut self, addr: SocketAddr) -> Result<()> {
        if let std::collections::hash_map::Entry::Vacant(v) = self.listeners.entry(addr) {
            v.insert(Listener::start(addr, &self.repo)?);
        }
        Ok(())
    }
    fn db(&self) -> Result<MutexGuard<'_, Repository>> {
        self.repo.lock().map_err(|_| anyhow!("Storage unavailable"))
    }
    fn refresh(&mut self, library: &Arc<Library>) -> Result<()> {
        if self.indexed_library.as_ptr() == Arc::as_ptr(library) {
            return Ok(());
        }
        let mut visible = HashSet::new();
        for b in &library.books {
            let key = self.keys.get(&b.id);
            for n in &b.data.notes {
                if n.hidden() && key.is_none() {
                    continue;
                }
                visible.insert(n.id);
                if self
                    .index
                    .get(&n.id)
                    .is_some_and(|i| i.revision == n.revision)
                {
                    continue;
                }
                if let Some(c) = n.read(key)? {
                    self.index.insert(n.id, Indexed::new(n.revision, c));
                }
            }
        }
        self.index.retain(|id, _| visible.contains(id));
        self.indexed_library = Arc::downgrade(library);
        Ok(())
    }
    fn calendar_notes<'a>(
        &'a self,
        library: &'a Library,
    ) -> impl Iterator<Item = (Id, &'a Indexed)> {
        library
            .books
            .iter()
            .flat_map(|b| &b.data.notes)
            .filter(|n| !n.inbox)
            .filter_map(|n| Some((n.id, self.index.get(&n.id)?)))
    }

    fn book_variables(
        &self,
        book: &Book,
        draft: Option<(Option<Id>, &str, &str)>,
    ) -> variables::NotebookVariables {
        let indexed_notes: Vec<_> = book
            .data
            .notes
            .iter()
            .filter_map(|n| {
                let i = self.index.get(&n.id)?;
                (!n.inbox && i.has_variables && draft.is_none_or(|(id, _, _)| id != Some(n.id)))
                    .then(|| (n, &i.content, n.id.to_string()))
            })
            .collect();
        let mut sources: Vec<_> = indexed_notes
            .iter()
            .map(|(n, c, id)| variables::NoteSource {
                id,
                title: &c.title,
                body: &c.body,
                modified: n.modified,
                times: &c.variable_times,
                conflict: n.conflict_of.is_some(),
            })
            .collect();
        let draft_id;
        let times;
        if let Some((id, title, body)) = draft {
            let now = variable_clock(book);
            let entry = book.data.notes.iter().find(|n| Some(n.id) == id);
            let old = entry.and_then(|n| {
                self.index.get(&n.id).map(|i| {
                    (
                        i.content.body.as_str(),
                        i.content.variable_times.as_slice(),
                        n.modified,
                    )
                })
            });
            draft_id = id.map(|id| id.to_string()).unwrap_or_default();
            times = variables::retime(body, old.as_slice(), now);
            sources.push(variables::NoteSource {
                id: &draft_id,
                title,
                body,
                modified: now,
                times: &times,
                conflict: entry.is_some_and(|n| n.conflict_of.is_some()),
            });
        }
        variables::evaluate(&sources)
    }

    fn snapshot(
        &mut self,
        library: &Arc<Library>,
        created: Option<Id>,
        base: Option<Option<Id>>,
        inherited: Option<(Id, Id)>,
    ) -> Result<Value> {
        self.refresh(library)?;
        let mut books = Vec::new();
        let mut variables = serde_json::Map::new();
        let mut notes = Vec::new();
        let reuse = base.flatten().is_some() && base.flatten() == self.snapshot_cache.token;
        let mut rows = HashMap::new();
        let mut previous_variables = std::mem::take(&mut self.variable_cache);
        for b in &library.books {
            let sources = b
                .data
                .notes
                .iter()
                .filter_map(|n| {
                    let i = self.index.get(&n.id)?;
                    (!n.inbox && i.has_variables).then_some(VariableSourceStamp {
                        id: n.id,
                        revision: n.revision,
                        modified: n.modified,
                        conflict: n.conflict_of.is_some(),
                    })
                })
                .collect::<Vec<_>>();
            let cached = match previous_variables.remove(&b.id) {
                Some(cached) if cached.sources == sources => cached,
                _ => {
                    let view = self.book_variables(b, None);
                    let view = if view.notes.is_empty() && view.history.is_empty() {
                        None
                    } else {
                        Some(serde_json::to_value(view)?)
                    };
                    CachedBookVariables { sources, view }
                }
            };
            if let Some(view) = &cached.view {
                variables.insert(b.id.to_string(), view.clone());
            }
            self.variable_cache.insert(b.id, cached);
            let address = b.connection.as_ref().and_then(Connection::address);
            let devices = b
                .connection
                .as_ref()
                .map(Connection::devices)
                .unwrap_or_default();
            books.push(json!({"id":b.id,"name":b.data.name,"color":b.data.color,
                "unlocked":self.keys.contains_key(&b.id),"protected":b.data.vault.is_some(),
                "pinLength":b.pin_length,
                "connected":b.connection.is_some(),"readOnly":b.read_only(),"address":address,
                "devices":devices,
                "listening":address.is_some_and(|a|self.listeners.contains_key(&a))}));
            for n in &b.data.notes {
                if let Some(i) = self.index.get(&n.id) {
                    let last_media_use = library.last_played.get(&n.id).copied().unwrap_or(0);
                    let conflict = n.conflict_of.filter(|id| self.index.contains_key(id));
                    if base.is_some() {
                        let stamp = DisplayedNote {
                            book: b.id,
                            revision: n.revision,
                            last_media_use,
                            modified: n.modified,
                            hidden: n.hidden(),
                            inbox: n.inbox,
                            conflict,
                        };
                        let prior = self
                            .snapshot_cache
                            .rows
                            .get(&n.id)
                            .filter(|(_, old)| reuse && old == &stamp);
                        rows.insert(n.id, (notes.len(), stamp));
                        if let Some((pos, _)) = prior {
                            notes.push(json!(pos));
                            continue;
                        }
                    }
                    let c = &i.content;
                    let media = self
                        .snapshot_cache
                        .rows
                        .get(&n.id)
                        .filter(|(_, old)| reuse && inherited == Some((n.id, old.revision)))
                        .map_or_else(|| json!(&c.media), |(pos, _)| json!(pos));
                    let mut row = json!({"id":n.id,"bookId":b.id,"revision":n.revision,"modified":n.modified,
                        "lastMediaUse":last_media_use,"variableTimes":c.variable_times,
                        "conflictOf":conflict,"hidden":n.hidden(),"title":c.title,"emoji":c.emoji,"body":c.body});
                    if n.inbox {
                        row["inbox"] = json!(true);
                    }
                    row["media"] = media;
                    notes.push(row);
                }
            }
        }
        let mut value = json!({"settings":library.settings,"routines":library.routines,"quickBook":library.quick_book});
        if base.is_some() {
            let token = Id::new_v4();
            self.snapshot_cache = SnapshotCache {
                token: Some(token),
                rows,
            };
            value["snapshotToken"] = json!(token);
        }
        value["books"] = Value::Array(books);
        value["variables"] = Value::Object(variables);
        value["notes"] = Value::Array(notes);
        if let Some(id) = created {
            value["createdId"] = json!(id)
        }
        self.displayed_library = Arc::downgrade(library);
        Ok(value)
    }

    pub fn execute(&mut self, command: Value) -> Result<Value> {
        if matches!(command["op"].as_str(), Some("renderInlineMath" | "renderCanvasLatex")) {
            let source = command["source"]
                .as_str()
                .ok_or_else(|| anyhow!("Missing formula"))?;
            let color = command["color"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0);
            let formula = if command["op"] == "renderCanvasLatex" {
                inline_math::render_latex(source, color)
            } else {
                inline_math::render(source, color)
            };
            return Ok(serde_json::to_value(formula)?);
        }
        ensure!(
            command["op"] != "saveNote" || command["subnote"].is_null(),
            "Subnote creation is no longer supported"
        );
        let base = command
            .get("snapshotBase")
            .map(|v| v.as_str().and_then(|v| Id::parse_str(v).ok()));
        let cmd: Command =
            serde_json::from_value(command).map_err(|_| anyhow!("Invalid command or fields"))?;
        // Do not hold a lock across a network operation or Argon2. If another
        // peer commits in the meantime, never write our outdated snapshot.
        let (mut next, generation) = {
            let db = self.db()?;
            (db.library.clone(), db.generation)
        };
        let mut created = None;
        let mut inherited = None;
        let mut key_update = None;
        let mut close_vault = None;
        let mut new_listener = None;
        let mut invitation = None;
        let mut joined = false;
        use Command::*;
        match cmd {
            Snapshot { changes_only } => {
                if changes_only && self.displayed_library.ptr_eq(&Arc::downgrade(&next)) {
                    return Ok(Value::Null);
                }
                return self.snapshot(&next, None, base, None);
            }
            PreviewVariables {
                book_id,
                id,
                title,
                body,
            } => {
                ensure!(
                    body.len() <= 1024 * 1024 && title.len() <= 4096,
                    "Note text is too long"
                );
                self.refresh(&next)?;
                let book = next
                    .books
                    .iter()
                    .find(|b| b.id == book_id)
                    .context("Notebook not found")?;
                if let Some(id) = id {
                    ensure!(
                        book.data.notes.iter().any(|entry| entry.id == id)
                            && self.index.contains_key(&id),
                        "Note unavailable"
                    );
                }
                return Ok(serde_json::to_value(
                    self.book_variables(book, Some((id, &title, &body))),
                )?);
            }
            Addresses => return Ok(json!(transport::addresses()?)),
            TouchMedia { media_id, note_id } => {
                if next.settings.sleep_days == 0 {
                    return Ok(Value::Null);
                }
                self.refresh(&next)?;
                let time = archive::now();
                let mut changed = false;
                for (id, n) in &self.index {
                    if note_id.is_none_or(|target| *id == target)
                        && n.content.media.iter().any(|media| media.id == media_id)
                        && time
                            .saturating_sub(next.last_played.get(id).copied().unwrap_or_default())
                            >= 3_600_000
                    {
                        Arc::make_mut(&mut next).last_played.insert(*id, time);
                        changed = true;
                    }
                }
                if changed {
                    let mut db = self.db()?;
                    ensure!(generation == db.generation, "Retry media activity update");
                    db.commit(Arc::unwrap_or_clone(next))?;
                }
                return Ok(Value::Null);
            }
            Search {
                query,
                book_id,
                link_draft,
            } => {
                ensure!(query.len() <= 2048, "Query too long");
                self.refresh(&next)?;
                let draft = if let Some(draft) = link_draft {
                    let book_id = book_id.context("Link search requires a notebook")?;
                    ensure!(
                        next.books.iter().any(|book| book.id == book_id),
                        "Notebook unavailable"
                    );
                    ensure!(
                        draft.body.len() <= 1024 * 1024 && draft.title.len() <= 4096,
                        "Note text is too long"
                    );
                    Some((
                        draft.id.unwrap_or(Id::nil()),
                        Indexed::new(
                            Id::nil(),
                            Arc::new(Content {
                                title: draft.title,
                                body: draft.body,
                                emoji: String::new(),
                                variable_times: vec![],
                                media: vec![],
                            }),
                        ),
                    ))
                } else {
                    None
                };
                let notes = next
                    .books
                    .iter()
                    .filter(|b| book_id.is_none_or(|id| id == b.id))
                    .flat_map(|b| &b.data.notes)
                    .filter(|n| !n.inbox && draft.as_ref().is_none_or(|(id, _)| n.id != *id))
                    .filter_map(|n| Some((n.id, self.index.get(&n.id)?)))
                    .chain(draft.iter().map(|(id, note)| (*id, note)));
                return queries::search(notes, &query, draft.is_some());
            }
            Calendar { month } => {
                self.refresh(&next)?;
                return queries::calendar(self.calendar_notes(&next), &month);
            }
            Upcoming { day } => {
                self.refresh(&next)?;
                return queries::upcoming(self.calendar_notes(&next), day);
            }
            CaptureQuickNote {
                book_id,
                text,
                audio,
            } => {
                let library = Arc::make_mut(&mut next);
                let english = library.settings.language == "en";
                let b = library.book_mut(book_id)?;
                created = Some(inbox::capture(b, text, audio, english)?);
                library.quick_book = Some(book_id);
            }
            FileQuickNote {
                id,
                revision,
                target_id,
                target_revision,
                stash_id,
            } => {
                ensure!(
                    target_id.is_some() == target_revision.is_some(),
                    "Missing target revision"
                );
                ensure!(
                    stash_id.is_none() || target_id.is_some(),
                    "Missing target note"
                );
                let (book, index) = Arc::make_mut(&mut next).locate(id)?;
                let key = self.keys.get(&book.id);
                created = Some(inbox::file(
                    book,
                    index,
                    revision,
                    target_id.zip(target_revision),
                    stash_id.as_deref(),
                    key,
                )?);
            }
            SaveRoutine {
                id,
                title,
                items,
                day,
            } => {
                routines::edit(
                    &mut Arc::make_mut(&mut next).routines,
                    id,
                    title,
                    items,
                    day,
                )?;
            }
            PreviewRoutine {
                routine,
                title,
                items,
                day,
            } => {
                return Ok(serde_json::to_value(routines::Routine::edited(
                    routine, title, items, day,
                )?)?);
            }
            SubmitTableForm {
                book_id,
                source_note_id,
                target_note_id,
                form,
                row,
            } => {
                let table_id = form.table.as_deref().context("Connect a table first")?;
                let book = Arc::make_mut(&mut next).book_mut(book_id)?;
                book.writable()?;
                let key = self.keys.get(&book_id);
                let source_hidden = if let Some(source) = source_note_id {
                    book.data
                        .notes
                        .iter()
                        .find(|entry| entry.id == source && !entry.inbox)
                        .context("Form note unavailable")?
                        .hidden()
                } else {
                    false
                };
                let entry = book
                    .data
                    .notes
                    .iter_mut()
                    .find(|entry| {
                        entry.id == target_note_id && !entry.inbox && entry.conflict_of.is_none()
                    })
                    .context("Table note unavailable")?;
                ensure!(
                    source_hidden == entry.hidden(),
                    "Form and table must have the same privacy"
                );
                let mut content = entry.read(key)?.context("Unlock the notebook first")?;
                let content_mut = Arc::make_mut(&mut content);
                ensure!(
                    routines::is_placed(&content_mut.body, table_id),
                    "Table is no longer in the note"
                );
                let media = content_mut
                    .media
                    .iter_mut()
                    .find(|media| media.id == table_id && media.kind == "table")
                    .context("Table widget not found")?;
                let mut table = media
                    .text
                    .as_deref()
                    .and_then(note_table::Table::parse)
                    .context("Table unavailable")?;
                let count = table.rows.len();
                table.append_response(&form, row)?;
                if count != table.rows.len() {
                    media.text = Some(serde_json::to_string(&table)?.into());
                    let edit = (!entry.hidden()).then(|| {
                        (
                            entry.revision,
                            reconcile::EditSpan::between(&content.body, &content.body),
                        )
                    });
                    let mut updated =
                        Entry::write(target_note_id, content, key.filter(|_| entry.hidden()))?;
                    updated.edit = edit;
                    *entry = updated;
                }
            }
            CheckRoutine {
                id,
                note_id,
                media_id,
                item_id,
                day,
                checked,
            } => {
                let library = Arc::make_mut(&mut next);
                match (note_id, media_id) {
                    (None, None) => {
                        routines::set_check(&mut library.routines, id, item_id, day, checked)?
                    }
                    (Some(note_id), Some(media_id)) => {
                        let (book, index) = library.locate(note_id)?;
                        book.writable()?;
                        let entry = &mut book.data.notes[index];
                        ensure!(!entry.inbox, "Routine note unavailable");
                        let key = self.keys.get(&book.id);
                        let mut content = entry.read(key)?.context("Unlock the notebook first")?;
                        let content_mut = Arc::make_mut(&mut content);
                        ensure!(
                            routines::is_placed(&content_mut.body, &media_id),
                            "Routine is no longer in the note"
                        );
                        let media = content_mut
                            .media
                            .iter_mut()
                            .find(|media| media.id == media_id && media.kind == "routine")
                            .context("Routine widget not found")?;
                        let mut routine = media
                            .text
                            .as_deref()
                            .and_then(routines::Routine::parse)
                            .filter(|routine| routine.id == id)
                            .context("Routine changed")?;
                        routine.set_checked(item_id, day, checked)?;
                        media.text = Some(serde_json::to_string(&routine)?.into());
                        let mut updated =
                            Entry::write(note_id, content, key.filter(|_| entry.hidden()))?;
                        updated.conflict_of = entry.conflict_of;
                        *entry = updated;
                    }
                    _ => anyhow::bail!("Incomplete routine location"),
                }
            }
            DeleteRoutine { id } => {
                Arc::make_mut(&mut next).routines.retain(|r| r.id != id);
            }
            CreateBook { name, color } => {
                let book = Book::local(Document::new(name.trim().to_owned(), color));
                created = Some(book.id);
                Arc::make_mut(&mut next).books.push(book);
            }
            RenameBook {
                book_id,
                name,
                color,
            } => {
                let b = Arc::make_mut(&mut next).book_mut(book_id)?;
                b.writable()?;
                b.data.name = name.trim().into();
                b.data.color = color;
            }
            DeleteBook {
                book_id,
                confirmation,
            } => {
                let library = Arc::make_mut(&mut next);
                let index = library
                    .books
                    .iter()
                    .position(|book| book.id == book_id)
                    .context("Notebook not found")?;
                ensure!(
                    library.books[index].data.name == confirmation,
                    "Type the exact notebook name to delete it"
                );
                library.books.remove(index);
                if library.quick_book == Some(book_id) {
                    library.quick_book = None;
                }
                close_vault = Some(book_id);
            }
            SaveNote {
                book_id,
                id,
                revision,
                base,
                was_hidden,
                inherit_media,
                title,
                emoji,
                body,
                media,
            } => {
                let b = Arc::make_mut(&mut next).book_mut(book_id)?;
                b.writable()?;
                let mut media = if inherit_media {
                    let entry = b
                        .data
                        .notes
                        .iter()
                        .find(|n| Some(n.id) == id && !n.inbox)
                        .context("Note not found")?;
                    if Some(entry.revision) != revision {
                        return Ok(json!({"needsMedia":true}));
                    }
                    let current = entry
                        .read(self.keys.get(&book_id))?
                        .context("Unlock the notebook first")?;
                    inherited = Some((entry.id, entry.revision));
                    current.media.clone()
                } else {
                    media
                };
                for m in &mut media {
                    if m.kind == "pdf"
                        && (m.pages.is_none() || m.text.is_none())
                        && let Some(file) = m.files.first()
                        && let Ok(summary) = pdf::extract_pdf_from_base64(&file.data)
                    {
                        if m.pages.is_none() {
                            m.pages = Some(summary.pages);
                            inherited = None;
                        }
                        if m.text.is_none() && !summary.combined_text.is_empty() {
                            m.text = Some(summary.combined_text.into());
                            inherited = None;
                        }
                    }
                }
                let now = variable_clock(b);
                let mut content = Content {
                    title,
                    emoji,
                    body,
                    media,
                    variable_times: Vec::new(),
                };
                if let Some(id) = id {
                    let entry = b
                        .data
                        .notes
                        .iter_mut()
                        .find(|n| n.id == id && !n.inbox)
                        .context("Note not found in this notebook")?;
                    let key = self.keys.get(&book_id);
                    let revision = revision.context("Missing revision")?;
                    let private = entry.hidden() || was_hidden;
                    ensure!(!private || key.is_some(), "Unlock the notebook first");
                    let current = entry.read(key)?.context("Unlock the notebook first")?;
                    content.variable_times = variables::retime(
                        &content.body,
                        &[(&current.body, &current.variable_times, entry.modified)],
                        now,
                    );
                    let content = Arc::new(content);
                    let mut merged = Some(content.clone());
                    if revision != entry.revision {
                        let base =
                            base.context("Note changed on another device. Reopen before saving.")?;
                        merged = reconcile::Ancestor::capture(&base)
                            .merge(
                                &content,
                                &current,
                                Some((
                                    &reconcile::EditSpan::between(&base.body, &content.body),
                                    &reconcile::EditSpan::between(&base.body, &current.body),
                                )),
                                (now, entry.modified),
                            )
                            .map(Arc::new);
                    }
                    if let Some(value) = merged {
                        let edit = entry.read(None)?.filter(|_| !private).map(|prior| {
                            (
                                entry.revision,
                                reconcile::EditSpan::between(&prior.body, &value.body),
                            )
                        });
                        let mut updated = Entry::write(id, value, key.filter(|_| private))?;
                        updated.edit = edit;
                        updated.conflict_of = entry.conflict_of;
                        updated.inbox = entry.inbox;
                        *entry = updated;
                    } else {
                        let mut variant =
                            Entry::write(Id::new_v4(), content, key.filter(|_| private))?;
                        variant.conflict_of = Some(entry.conflict_of.unwrap_or(id));
                        created = Some(variant.id);
                        b.data.notes.push(variant);
                    }
                } else {
                    ensure!(revision.is_none(), "Unexpected revision");
                    let id = Id::new_v4();
                    content.variable_times = variables::retime(&content.body, &[], now);
                    b.data
                        .notes
                        .push(Entry::write(id, Arc::new(content), None)?);
                    created = Some(id);
                }
            }
            Move { id, direction } => {
                ensure!(matches!(direction, -1 | 1), "Invalid direction");
                let (b, pos) = Arc::make_mut(&mut next).locate(id)?;
                b.writable()?;
                let visible = |i: usize| {
                    !b.data.notes[i].inbox
                        && (!b.data.notes[i].hidden() || self.keys.contains_key(&b.id))
                };
                ensure!(visible(pos), "Unlock the notebook first");
                let other = if direction < 0 {
                    (0..pos).rev().find(|&i| visible(i))
                } else {
                    ((pos + 1)..b.data.notes.len()).find(|&i| visible(i))
                };
                if let Some(other) = other {
                    b.data.notes.swap(pos, other)
                }
            }
            SwapNotes { id, target_id } => {
                let (book, source) = Arc::make_mut(&mut next).locate(id)?;
                book.writable()?;
                let target = book
                    .data
                    .notes
                    .iter()
                    .position(|note| note.id == target_id)
                    .context("Target note missing from notebook")?;
                ensure!(
                    self.keys.contains_key(&book.id)
                        || (!book.data.notes[source].hidden() && !book.data.notes[target].hidden()),
                    "Unlock the notebook first"
                );
                book.data.notes.swap(source, target);
            }
            ResolveConflict {
                id,
                revision,
                original_revision,
                keep_variant,
            } => {
                let (book, i) = Arc::make_mut(&mut next).locate(id)?;
                book.writable()?;
                let variant = &book.data.notes[i];
                let key = self.keys.get(&book.id);
                variant.check(revision, key)?;
                let original = variant.conflict_of.context("No competing version")?;
                let pos = book
                    .data
                    .notes
                    .iter()
                    .position(|n| n.id == original && n.id != id)
                    .context("Original note missing")?;
                let current = &book.data.notes[pos];
                current.check(original_revision, key)?;
                if keep_variant {
                    let content = variant.read(key)?.context("Unlock the notebook first")?;
                    let private = current.hidden() || variant.hidden();
                    let mut updated = Entry::write(original, content, key.filter(|_| private))?;
                    updated.inbox = variant.inbox;
                    book.data.notes[pos] = updated;
                }
                book.data.notes.remove(i);
            }
            DeleteNote { id, revision } => {
                let (b, i) = Arc::make_mut(&mut next).locate(id)?;
                b.writable()?;
                b.data.notes[i].check(revision, self.keys.get(&b.id))?;
                b.data.notes.remove(i);
            }
            Unlock { book_id, password } => {
                let password = Zeroizing::new(password);
                let b = Arc::make_mut(&mut next).book_mut(book_id)?;
                let pin_length = Vault::pin_length(&password);
                if let Some(v) = &b.data.vault {
                    let key = v.unlock(&password)?;
                    for entry in b.data.notes.iter().filter(|n| n.hidden()) {
                        entry.read(Some(&key))?;
                    }
                    if b.pin_length == pin_length {
                        self.keys.insert(book_id, key);
                        self.indexed_library = Weak::new();
                        return self.snapshot(&next, None, base, None);
                    }
                    key_update = Some((book_id, key));
                } else {
                    b.writable()?;
                    let shared = b
                        .connection
                        .as_ref()
                        .map(Connection::shared_vault)
                        .transpose()?
                        .flatten();
                    let (vault, key) = if let Some(vault) = shared {
                        let key = vault.unlock(&password)?;
                        (vault, key)
                    } else {
                        Vault::create(&password)?
                    };
                    b.data.vault = Some(vault);
                    key_update = Some((book_id, key));
                }
                b.pin_length = pin_length;
            }
            Lock { book_id } => {
                if let Some(id) = book_id {
                    self.keys.remove(&id);
                } else {
                    self.keys.clear()
                }
                self.index.clear();
                self.indexed_library = Weak::new();
                return self.snapshot(&next, None, base, None);
            }
            Protect {
                id,
                revision,
                hidden,
            } => {
                let (b, i) = Arc::make_mut(&mut next).locate(id)?;
                b.writable()?;
                let key = self.keys.get(&b.id).context("Unlock the notebook first")?;
                let n = &mut b.data.notes[i];
                n.check(revision, Some(key))?;
                let content = n.read(Some(key))?.context("Note locked")?;
                ensure!(
                    n.conflict_of.is_none()
                        && !b.data.notes.iter().any(|v| v.conflict_of == Some(id)),
                    "Resolve competing versions first"
                );
                let modified = b.data.notes[i].modified;
                let mut content = (*content).clone();
                content.variable_times = variables::retime(
                    &content.body,
                    &[(&content.body, &content.variable_times, modified)],
                    modified,
                );
                let mut updated = Entry::write(id, Arc::new(content), hidden.then_some(key))?;
                updated.inbox = b.data.notes[i].inbox;
                b.data.notes[i] = updated;
                if hidden {
                    close_vault = Some(b.id);
                }
            }
            Settings {
                language,
                theme,
                sleep_days,
                audio_cleanup_days,
                audio_cleanup_min_mb,
            } => {
                let lib = Arc::make_mut(&mut next);
                let audio_cleanup_changed = lib.settings.audio_cleanup_days != audio_cleanup_days
                    || lib.settings.audio_cleanup_min_mb != audio_cleanup_min_mb;
                lib.settings = model::Settings {
                    language,
                    theme,
                    sleep_days,
                    audio_cleanup_days,
                    audio_cleanup_min_mb,
                };
                if audio_cleanup_days > 0 && audio_cleanup_changed {
                    let _ = sweep_expired_audio(lib, &self.keys, archive::now());
                }
            }
            Export => {
                let next = Arc::unwrap_or_clone(next);
                let backup = Backup {
                    version: 1,
                    settings: next.settings,
                    routines: next.routines,
                    books: next.books.into_iter().map(|b| b.data).collect(),
                };
                return Ok(json!({"json":serde_json::to_string(&backup)?}));
            }
            Import { json } => {
                let backup: Backup =
                    serde_json::from_str(&json).map_err(|_| anyhow!("Invalid Sputnik backup"))?;
                ensure!(backup.version == 1, "Unsupported backup");
                let library = Arc::make_mut(&mut next);
                library.settings = backup.settings;
                let existing: HashSet<_> =
                    library.routines.iter().map(|routine| routine.id).collect();
                library.routines.extend(
                    backup
                        .routines
                        .into_iter()
                        .filter(|routine| !existing.contains(&routine.id)),
                );
                for mut document in backup.books {
                    document.validate()?;
                    document.detach_ids();
                    Arc::make_mut(&mut next).books.push(Book::local(document));
                }
            }
            Connect { book_id, address } => {
                let book = Arc::make_mut(&mut next).book_mut(book_id)?;
                ensure!(book.connection.is_none(), "Disconnect before pairing again");
                book.connection = Some(Connection::listen(address)?);
                if !self.listeners.contains_key(&address) {
                    new_listener = Some((address, Listener::start(address, &self.repo)?));
                }
            }
            Invite {
                book_id,
                read_only,
                address,
            } => {
                let book = Arc::make_mut(&mut next).book_mut(book_id)?;
                if book.connection.is_none() {
                    book.connection = Some(Connection::listen(
                        address.context("Choose a local address")?,
                    )?);
                }
                let pairing = book.connection.as_mut().context("Enable pairing first")?;
                let address = pairing
                    .address()
                    .context("Only the inviting device can share this notebook")?;
                if !self.listeners.contains_key(&address) {
                    new_listener = Some((address, Listener::start(address, &self.repo)?));
                }
                invitation = Some(pairing.invite(read_only)?);
            }
            Join { invite, name } => {
                let invite = sync::Invite::parse(&invite)?;
                ensure!(
                    !next.books.iter().any(|b| b
                        .connection
                        .as_ref()
                        .is_some_and(|c| c.space() == invite.space())),
                    "This notebook is already paired"
                );
                // Retain the credential until the local commit succeeds so a
                // retry can recover a pairing whose reply was interrupted.
                let claim = if let Some(id) = invite.device() {
                    let previous = self.join_attempt.filter(|(attempt, _)| *attempt == id);
                    let secret = match previous {
                        Some((_, secret)) => secret,
                        None => crypto::random()?,
                    };
                    self.join_attempt = Some((id, secret));
                    Some((secret, previous.is_some()))
                } else {
                    None
                };
                let b = invite.join(claim, name.unwrap_or_else(|| "Device".into()))?;
                created = Some(b.id);
                joined = true;
                Arc::make_mut(&mut next).books.push(b);
            }
            RevokeDevice { book_id, device_id } => {
                Arc::make_mut(&mut next)
                    .book_mut(book_id)?
                    .connection
                    .as_mut()
                    .context("Notebook not paired")?
                    .revoke(device_id)?;
            }
            Sync {
                book_id,
                changes_only,
            } => {
                self.sync_book(book_id)?;
                let current = self.db()?.library.clone();
                if changes_only && self.displayed_library.ptr_eq(&Arc::downgrade(&current)) {
                    return Ok(Value::Null);
                }
                return self.snapshot(&current, None, base, None);
            }
            Disconnect { book_id } => {
                let b = Arc::make_mut(&mut next).book_mut(book_id)?;
                // Detached copies must not collide if the original is paired again.
                if matches!(b.connection.take(), Some(Connection::Paired { .. })) {
                    b.data.detach_ids();
                }
                close_vault = Some(book_id);
            }
            ExtractPdf { data } => {
                let summary = pdf::extract_pdf_from_base64(&data)?;
                return Ok(json!({
                    "pages": summary.pages,
                    "text": summary.combined_text,
                }));
            }
            SetTranscript {
                note_id,
                media_id,
                transcript,
                duration_secs,
                anchor_date,
            } => {
                let (b, idx) = Arc::make_mut(&mut next).locate(note_id)?;
                if b.read_only() {
                    return self.snapshot(&next, None, base, None);
                }
                let key = self.keys.get(&b.id);
                let entry = &b.data.notes[idx];
                let private = entry.hidden();
                let Some(current) = entry.read(key)? else {
                    return self.snapshot(&next, None, base, None);
                };
                let Some(pos) = current.media.iter().position(|m| {
                    m.id == media_id && (m.kind == "audio" || m.kind == "transcript")
                }) else {
                    return self.snapshot(&next, None, base, None);
                };
                let anchor_ms = current.media[pos].recorded_at.or(Some(entry.modified));
                let anchor = dates_nlp::anchor_date(anchor_date.as_deref(), anchor_ms);
                let cleaned = dates_nlp::apply_date_tags(
                    transcript.trim(),
                    anchor,
                    transcript.trim().len() > 500,
                );
                let same_text = current.media[pos].transcript.as_deref() == Some(cleaned.as_str());
                let same_dur =
                    duration_secs.is_none() || current.media[pos].duration_secs == duration_secs;
                if same_text && same_dur {
                    return self.snapshot(&next, None, base, None);
                }
                let mut updated_media = current.media.clone();
                if updated_media[pos].kind == "transcript" && cleaned.is_empty() {
                    return self.snapshot(&next, None, base, None);
                }
                updated_media[pos].transcript = if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned.into())
                };
                if let Some(secs) = duration_secs
                    && secs > 0
                {
                    updated_media[pos].duration_secs = Some(secs);
                }
                let updated_content = Arc::new(Content {
                    title: current.title.clone(),
                    emoji: current.emoji.clone(),
                    body: current.body.clone(),
                    variable_times: variables::retime(
                        &current.body,
                        &[(&current.body, &current.variable_times, entry.modified)],
                        entry.modified,
                    ),
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
                updated_entry.inbox = b.data.notes[idx].inbox;
                b.data.notes[idx] = updated_entry;
            }
            ConvertAudioToText {
                note_id,
                media_id,
                plain,
            } => {
                let (b, idx) = Arc::make_mut(&mut next).locate(note_id)?;
                b.writable()?;
                let key = self.keys.get(&b.id);
                let entry = &b.data.notes[idx];
                let private = entry.hidden();
                let current = entry.read(key)?.context("Unlock the notebook first")?;
                let pos = current
                    .media
                    .iter()
                    .position(|m| m.id == media_id && m.kind == "audio")
                    .context("Audio block not found")?;
                let mut updated_media = current.media.clone();
                let body = if plain {
                    let transcript = updated_media[pos].transcript.as_deref().unwrap_or("");
                    let body = replace_audio_with_transcript(&current.body, &media_id, transcript)
                        .context("Transcribe this recording before inserting it as text")?;
                    updated_media.remove(pos);
                    body
                } else {
                    ensure!(
                        updated_media[pos].convert_to_text_block(),
                        "Transcribe this recording before converting it to a text block"
                    );
                    current.body.clone()
                };
                let variable_times = variables::retime(
                    &body,
                    &[(&current.body, &current.variable_times, entry.modified)],
                    entry.modified,
                );
                let updated_content = Arc::new(Content {
                    title: current.title.clone(),
                    emoji: current.emoji.clone(),
                    body,
                    variable_times,
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
                updated_entry.inbox = b.data.notes[idx].inbox;
                b.data.notes[idx] = updated_entry;
            }
            SetAudioPolicy {
                note_id,
                media_id,
                policy,
            } => {
                if let Some(ref p) = policy {
                    ensure!(
                        matches!(
                            p.as_str(),
                            "keep" | "auto7" | "auto14" | "auto30" | "auto90"
                        ),
                        "Invalid audio retention policy"
                    );
                }
                let (b, idx) = Arc::make_mut(&mut next).locate(note_id)?;
                b.writable()?;
                let key = self.keys.get(&b.id);
                let entry = &b.data.notes[idx];
                let private = entry.hidden();
                let current = entry.read(key)?.context("Unlock the notebook first")?;
                let pos = current
                    .media
                    .iter()
                    .position(|m| m.id == media_id && m.kind == "audio")
                    .context("Audio block not found")?;
                if current.media[pos].audio_policy == policy {
                    return self.snapshot(&next, None, base, None);
                }
                let mut updated_media = current.media.clone();
                updated_media[pos].audio_policy = policy;
                let updated_content = Arc::new(Content {
                    title: current.title.clone(),
                    emoji: current.emoji.clone(),
                    body: current.body.clone(),
                    variable_times: variables::retime(
                        &current.body,
                        &[(&current.body, &current.variable_times, entry.modified)],
                        entry.modified,
                    ),
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
                updated_entry.inbox = b.data.notes[idx].inbox;
                b.data.notes[idx] = updated_entry;
            }
            SweepAudioCleanup { now_ms } => {
                let ts = now_ms.unwrap_or_else(archive::now);
                let count = sweep_expired_audio(Arc::make_mut(&mut next), &self.keys, ts)?;
                if count == 0 {
                    return self.snapshot(&next, None, base, None);
                }
            }
            ParseDates {
                text,
                anchor_date,
                anchor_ms,
                is_long,
            } => {
                let anchor = dates_nlp::anchor_date(anchor_date.as_deref(), anchor_ms);
                let tagged = dates_nlp::apply_date_tags(&text, anchor, is_long);
                return Ok(json!({ "text": tagged }));
            }
            DateSuggestions { text, anchor_date } => {
                let anchor = dates_nlp::anchor_date(Some(&anchor_date), None);
                let mut last_byte = 0;
                let mut last_offset = 0;
                let matches: Vec<_> = dates_nlp::date_suggestions(&text, anchor)
                    .into_iter()
                    .map(|(range, tag)| {
                        // React Native selection offsets are UTF-16 code units.
                        let start =
                            last_offset + text[last_byte..range.start].encode_utf16().count();
                        let end = start + text[range.clone()].encode_utf16().count();
                        last_byte = range.end;
                        last_offset = end;
                        json!({ "start": start, "end": end, "tag": tag })
                    })
                    .collect();
                return Ok(json!({ "matches": matches }));
            }
        }
        let next = {
            let mut next = Arc::unwrap_or_clone(next);
            let mut db = self.db()?;
            ensure!(
                generation == db.generation,
                "A peer updated the library. Please retry."
            );
            for b in &mut next.books {
                if let Some(c @ Connection::Listen { .. }) = &mut b.connection
                    && let Some(old) = db.library.books.iter().find(|x| x.id == b.id)
                    && sync::Manifest::of(&b.data) != sync::Manifest::of(&old.data)
                {
                    c.changed()
                }
            }
            db.commit(next)?;
            Arc::clone(&db.library)
        };
        if let Some((address, listener)) = new_listener {
            self.listeners.insert(address, listener);
        }
        if let Some((id, key)) = key_update {
            self.keys.insert(id, key);
            self.indexed_library = Weak::new();
        }
        if let Some(id) = close_vault {
            self.keys.remove(&id);
            self.index.clear();
            self.indexed_library = Weak::new();
        }
        self.listeners.retain(|addr, _| {
            next.books
                .iter()
                .any(|b| b.connection.as_ref().and_then(Connection::address) == Some(*addr))
        });
        if joined {
            self.join_attempt = None;
        }
        let mut snapshot = self.snapshot(&next, created, base, inherited)?;
        if let Some(invitation) = invitation {
            snapshot["invitation"] = json!(invitation);
        }
        Ok(snapshot)
    }
}
