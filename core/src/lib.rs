//! One offline engine per app installation. UI commands are serialized by the
//! caller. Incoming peer changes commit under the same lock as local writes.
mod archive;
mod crypto;
pub mod dates_nlp;
mod model;
pub mod pdf;
pub mod queries;
mod reconcile;
mod storage;
mod sync;
#[cfg(test)]
mod tests;
mod transport;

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

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Command {
    Snapshot {
        #[serde(default)]
        changes_only: bool,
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
    Move {
        id: Id,
        direction: i8,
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
    },
    Join {
        invite: String,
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
    conflict: Option<Id>,
}

#[derive(Default)]
struct SnapshotCache {
    token: Option<Id>,
    rows: HashMap<Id, (usize, DisplayedNote)>,
}

pub struct Engine {
    listeners: HashMap<SocketAddr, Listener>,
    repo: Arc<Mutex<Repository>>,
    keys: HashMap<Id, Secret>,
    index: HashMap<Id, Indexed>,
    indexed_library: Weak<Library>,
    displayed_library: Weak<Library>,
    mobile_cache: SnapshotCache,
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
                    media: updated_media,
                });
                let mut updated = Entry::write(entry.id, updated_content, key.filter(|_| private))?;
                updated.conflict_of = entry.conflict_of;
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
            mobile_cache: SnapshotCache::default(),
        };
        // A missing Wi-Fi interface must not prevent offline startup. `sync`
        // retries the bind and returns the actual error to the UI.
        for addr in addresses {
            let _ = engine.listen(addr);
        }
        Ok(engine)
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
    fn snapshot(
        &mut self,
        library: &Arc<Library>,
        created: Option<Id>,
        base: Option<Option<Id>>,
        inherited: Option<(Id, Id)>,
    ) -> Result<Value> {
        self.refresh(library)?;
        let mut books = Vec::new();
        let mut notes = Vec::new();
        let reuse = base.flatten().is_some() && base.flatten() == self.mobile_cache.token;
        let mut rows = HashMap::new();
        for b in &library.books {
            let address = b.connection.as_ref().and_then(Connection::address);
            books.push(json!({"id":b.id,"name":b.data.name,"color":b.data.color,
                "unlocked":self.keys.contains_key(&b.id),"protected":b.data.vault.is_some(),
                "connected":b.connection.is_some(),"readOnly":b.read_only(),"address":address,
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
                            conflict,
                        };
                        let prior = self
                            .mobile_cache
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
                        .mobile_cache
                        .rows
                        .get(&n.id)
                        .filter(|(_, old)| reuse && inherited == Some((n.id, old.revision)))
                        .map_or_else(|| json!(&c.media), |(pos, _)| json!(pos));
                    let mut row = json!({"id":n.id,"bookId":b.id,"revision":n.revision,"modified":n.modified,
                        "lastMediaUse":last_media_use,
                        "conflictOf":conflict,"hidden":n.hidden(),"title":c.title,"emoji":c.emoji,"body":c.body});
                    row["media"] = media;
                    notes.push(row);
                }
            }
        }
        let mut value = json!({"settings":library.settings});
        if base.is_some() {
            let token = Id::new_v4();
            self.mobile_cache = SnapshotCache {
                token: Some(token),
                rows,
            };
            value["snapshotToken"] = json!(token);
        }
        value["books"] = Value::Array(books);
        value["notes"] = Value::Array(notes);
        if let Some(id) = created {
            value["createdId"] = json!(id)
        }
        self.displayed_library = Arc::downgrade(library);
        Ok(value)
    }

    pub fn execute(&mut self, command: Value) -> Result<Value> {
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
        use Command::*;
        match cmd {
            Snapshot { changes_only } => {
                if changes_only && self.displayed_library.ptr_eq(&Arc::downgrade(&next)) {
                    return Ok(Value::Null);
                }
                return self.snapshot(&next, None, base, None);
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
            Search { query, book_id } => {
                ensure!(query.len() <= 2048, "Query too long");
                self.refresh(&next)?;
                let notes = next
                    .books
                    .iter()
                    .filter(|b| book_id.is_none_or(|id| id == b.id))
                    .flat_map(|b| &b.data.notes)
                    .filter_map(|n| Some((n.id, self.index.get(&n.id)?)));
                return queries::search(notes, &query);
            }
            Calendar { month } => {
                self.refresh(&next)?;
                let notes = next
                    .books
                    .iter()
                    .flat_map(|b| &b.data.notes)
                    .filter_map(|n| Some((n.id, self.index.get(&n.id)?)));
                return queries::calendar(notes, &month);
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
                        .find(|n| Some(n.id) == id)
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
                        }
                        if m.text.is_none() && !summary.combined_text.is_empty() {
                            m.text = Some(summary.combined_text.into());
                        }
                    }
                }
                let content = Arc::new(Content {
                    title,
                    emoji,
                    body,
                    media,
                });
                if let Some(id) = id {
                    let entry = b
                        .data
                        .notes
                        .iter_mut()
                        .find(|n| n.id == id)
                        .context("Note not found in this notebook")?;
                    let key = self.keys.get(&book_id);
                    let revision = revision.context("Missing revision")?;
                    let private = entry.hidden() || was_hidden;
                    ensure!(!private || key.is_some(), "Unlock the notebook first");
                    let mut merged = Some(content.clone());
                    if revision != entry.revision {
                        let base =
                            base.context("Note changed on another device. Reopen before saving.")?;
                        let current = entry.read(key)?.context("Unlock the notebook first")?;
                        merged = reconcile::Ancestor::capture(&base)
                            .merge(
                                &content,
                                &current,
                                Some((
                                    &reconcile::EditSpan::between(&base.body, &content.body),
                                    &reconcile::EditSpan::between(&base.body, &current.body),
                                )),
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
                    b.data.notes.push(Entry::write(id, content, None)?);
                    created = Some(id);
                }
            }
            Move { id, direction } => {
                ensure!(matches!(direction, -1 | 1), "Invalid direction");
                let (b, pos) = Arc::make_mut(&mut next).locate(id)?;
                b.writable()?;
                let visible = |i: usize| !b.data.notes[i].hidden() || self.keys.contains_key(&b.id);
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
                    book.data.notes[pos] =
                        Entry::write(original, content, key.filter(|_| private))?;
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
                if let Some(v) = &b.data.vault {
                    let key = v.unlock(&password)?;
                    for entry in b.data.notes.iter().filter(|n| n.hidden()) {
                        entry.read(Some(&key))?;
                    }
                    self.keys.insert(book_id, key);
                    self.indexed_library = Weak::new();
                    return self.snapshot(&next, None, base, None);
                }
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
                b.data.notes[i] = Entry::write(id, content, hidden.then_some(key))?;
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
                lib.settings = model::Settings {
                    language,
                    theme,
                    sleep_days,
                    audio_cleanup_days,
                    audio_cleanup_min_mb,
                };
                if audio_cleanup_days > 0 {
                    let _ = sweep_expired_audio(lib, &self.keys, archive::now());
                }
            }
            Export => {
                let next = Arc::unwrap_or_clone(next);
                let backup = Backup {
                    version: 1,
                    settings: next.settings,
                    books: next.books.into_iter().map(|b| b.data).collect(),
                };
                return Ok(json!({"json":serde_json::to_string(&backup)?}));
            }
            Import { json } => {
                let backup: Backup =
                    serde_json::from_str(&json).map_err(|_| anyhow!("Invalid Notatnik backup"))?;
                ensure!(
                    backup.version == 1 && !backup.books.is_empty(),
                    "Unsupported backup"
                );
                Arc::make_mut(&mut next).settings = backup.settings;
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
            Invite { book_id, read_only } => {
                let pairing = Arc::make_mut(&mut next)
                    .book_mut(book_id)?
                    .connection
                    .as_ref()
                    .context("Enable pairing first")?;
                if let Some(address) = pairing.address() {
                    self.listen(address)?;
                }
                return Ok(json!({"invite":pairing.invite(read_only)?}));
            }
            Join { invite } => {
                let invite = sync::Invite::parse(&invite)?;
                ensure!(
                    !next.books.iter().any(|b| b
                        .connection
                        .as_ref()
                        .is_some_and(|c| c.space() == invite.space())),
                    "This notebook is already paired"
                );
                let b = invite.join()?;
                created = Some(b.id);
                Arc::make_mut(&mut next).books.push(b);
            }
            Sync {
                book_id,
                changes_only,
            } => {
                let b = next
                    .books
                    .iter()
                    .find(|b| b.id == book_id)
                    .context("Notebook not found")?;
                let pairing = b.connection.as_ref().context("Notebook not paired")?;
                let unchanged = |engine: &mut Self| {
                    let current = engine.db()?.library.clone();
                    if changes_only && engine.displayed_library.ptr_eq(&Arc::downgrade(&current)) {
                        Ok(Value::Null)
                    } else {
                        engine.snapshot(&current, None, base, None)
                    }
                };
                if let Some(address) = pairing.address() {
                    let listening = self.listeners.contains_key(&address);
                    self.listen(address)?;
                    if !listening {
                        self.displayed_library = Weak::new();
                    }
                    return unchanged(self);
                }
                let b = Arc::make_mut(&mut next).book_mut(book_id)?;
                let vault = b.data.vault.clone();
                if !sync::exchange(b, self.keys.get(&book_id))? {
                    return unchanged(self);
                }
                if b.data.vault != vault {
                    close_vault = Some(b.id);
                }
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
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
                b.data.notes[idx] = updated_entry;
            }
            ConvertAudioToText { note_id, media_id } => {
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
                ensure!(
                    updated_media[pos].convert_to_text_block(),
                    "Transcribe this recording before converting it to a text block"
                );
                let updated_content = Arc::new(Content {
                    title: current.title.clone(),
                    emoji: current.emoji.clone(),
                    body: current.body.clone(),
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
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
                    media: updated_media,
                });
                let mut updated_entry =
                    Entry::write(note_id, updated_content, key.filter(|_| private))?;
                updated_entry.conflict_of = b.data.notes[idx].conflict_of;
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
        self.snapshot(&next, created, base, inherited)
    }
}
