//! The only thread that opens the database, runs the sync protocol or reads files.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use directories::ProjectDirs;
use gpui::{Image, ImageFormat};
use notatnik_core::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Cursor, Write},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub books: Vec<Book>,
    pub notes: Vec<Note>,
    pub settings: Settings,
    pub created_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub name: String,
    pub color: String,
    pub protected: bool,
    pub unlocked: bool,
    pub connected: bool,
    pub address: Option<String>,
    #[serde(default)]
    pub listening: bool,
    pub read_only: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub sleep_days: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "pl".into(),
            theme: "light".into(),
            sleep_days: 30,
        }
    }
}

#[derive(Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub book_id: String,
    pub revision: String,
    pub title: String,
    pub emoji: String,
    pub body: String,
    pub modified: i64,
    #[serde(default)]
    pub last_media_use: i64,
    pub hidden: bool,
    pub conflict_of: Option<String>,
    pub media: Vec<Media>,
}

impl Note {
    fn save(&self) -> Value {
        let mut cmd = json!({"op":"saveNote", "bookId":self.book_id, "title":self.title,
            "emoji":self.emoji,"body":self.body,"media":self.media});
        if !self.id.is_empty() {
            cmd["id"] = json!(self.id);
            cmd["revision"] = json!(self.revision);
        }
        cmd
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub title: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peaks: Vec<u8>,
    pub files: Vec<Attachment>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub mime: String,
    pub data: Arc<str>,
    #[serde(skip)]
    pub image: Option<Arc<Image>>,
    #[serde(skip)]
    pub sleeping_preview: Option<Arc<Image>>,
}

impl PartialEq for Attachment {
    fn eq(&self, other: &Self) -> bool {
        self.mime == other.mime && self.data == other.data
    }
}

impl Attachment {
    pub fn from_bytes(mime: &str, bytes: Vec<u8>) -> Self {
        let mut file = Self {
            mime: mime.into(),
            data: STANDARD.encode(&bytes).into(),
            image: None,
            sleeping_preview: None,
        };
        file.prepare_image(Some(bytes));
        file
    }

    fn prepare_image(&mut self, bytes: Option<Vec<u8>>) {
        let format = match self.mime.as_str() {
            "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
            "image/png" => ImageFormat::Png,
            "image/gif" => ImageFormat::Gif,
            "image/webp" => ImageFormat::Webp,
            _ => return,
        };
        if let Some(bytes) = bytes.or_else(|| STANDARD.decode(self.data.as_bytes()).ok()) {
            self.image = Some(Arc::new(Image::from_bytes(format, bytes)));
        }
    }
}

fn sleeping_thumbnail(original: &Image) -> Option<Arc<Image>> {
    use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
    let mut reader = ImageReader::new(Cursor::new(&original.bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut small = DynamicImage::from_decoder(decoder)
        .ok()?
        .thumbnail(48, 48)
        .blur(0.9);
    small.apply_orientation(orientation);
    let mut bytes = Cursor::new(Vec::new());
    small.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        bytes.into_inner(),
    )))
}

#[derive(Clone, Deserialize)]
pub struct Hit {
    pub id: String,
    pub line: usize,
    pub text: String,
    pub column: Option<usize>,
    pub length: Option<usize>,
    #[serde(default)]
    pub date: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Effect {
    Refresh,
    Poll,
    TouchMedia,
    BackgroundSync,
    LiveSave,
    Addresses,
    Finish,
    Save,
    Settings,
    Sync,
    Unlock,
    Lock,
    Invite,
    Search(u64),
    Calendar(u64),
    Attach,
    Import,
    Export,
}

impl Effect {
    pub fn blocking(self) -> bool {
        !matches!(
            self,
            Self::Search(_)
                | Self::Calendar(_)
                | Self::Poll
                | Self::TouchMedia
                | Self::LiveSave
                | Self::BackgroundSync
        )
    }
}

pub enum Job {
    Command(Value),
    Save(Note),
    SaveDraft(Note, Box<Note>),
    Lock { draft: Option<Note>, saving: bool },
    Import(PathBuf),
    Export(PathBuf),
    Attach(Vec<PathBuf>, bool),
}

pub enum Reply {
    Snapshot(Snapshot, Option<Box<Note>>, bool),
    Addresses(Vec<String>),
    Hits(Vec<Hit>),
    Invite(String),
    Files(Vec<Attachment>),
    Exported,
    Touched,
}

pub type Request = (u64, Effect, Job);
pub type Response = (u64, Effect, Result<Reply>);

fn attachments(paths: Vec<PathBuf>, album: bool) -> Result<Vec<Attachment>> {
    let mut remaining = 24 * 1024 * 1024;
    let mut files = Vec::new();
    for path in paths {
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let mime = match (album, extension.as_str()) {
            (true, "jpg" | "jpeg") => "image/jpeg",
            (true, "png") => "image/png",
            (true, "gif") => "image/gif",
            (true, "webp") => "image/webp",
            (false, "mp3") => "audio/mpeg",
            (false, "ogg" | "oga") => "audio/ogg",
            (false, "wav") => "audio/wav",
            (false, "m4a" | "mp4") => "audio/mp4",
            (false, "aac") => "audio/aac",
            (false, "webm") => "audio/webm",
            _ => bail!("Nieobsługiwany format. Wybierz plik w jednym z wymienionych formatów."),
        };
        let meta = path.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= remaining,
            "Limit plików: 24 MiB na notatnik."
        );
        remaining -= meta.len();
        files.push(Attachment::from_bytes(mime, std::fs::read(path)?));
    }
    Ok(files)
}

struct Store {
    engine: Engine,
    thumbnails: HashMap<u64, Option<Arc<Image>>>,
    // A failed background save must not put the text back on a locked screen.
    recovery: Vec<Note>,
    editor_saved: bool,
}

impl Store {
    fn open() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "Notatnik").context("Brak katalogu danych")?;
        Ok(Self {
            engine: Engine::open(dirs.data_local_dir())?,
            thumbnails: HashMap::new(),
            recovery: Vec::new(),
            editor_saved: false,
        })
    }

    fn run(&mut self, effect: Effect, job: Job) -> Result<Reply> {
        if effect == Effect::Save {
            self.editor_saved = false;
        }
        let command = match job {
            Job::Command(value) => value,
            Job::Save(note) => note.save(),
            Job::SaveDraft(note, base) => {
                let mut cmd = note.save();
                cmd["base"] = json!({"title":base.title,"emoji":base.emoji,"body":base.body,"media":base.media});
                cmd["wasHidden"] = json!(base.hidden);
                cmd
            }
            Job::Lock { draft, saving } => {
                // Focus can be lost while Save/Delete is already in flight. Never replay
                // a committed edit with its old revision or recover a deleted note.
                if let Some(note) = draft
                    && (if saving {
                        !self.editor_saved
                    } else {
                        self.engine.execute(note.save()).is_err()
                    })
                {
                    self.recovery.push(note);
                }
                json!({"op":"lock"})
            }
            Job::Import(path) => {
                let data = std::fs::read_to_string(path)?;
                json!({"op":"import", "json":data})
            }
            Job::Export(path) => {
                let data = self.engine.execute(json!({"op":"export"}))?;
                let content = data["json"].as_str().context("Brak danych kopii")?;
                let mut temp =
                    tempfile::NamedTempFile::new_in(path.parent().context("Brak katalogu")?)?;
                temp.write_all(content.as_bytes())?;
                temp.as_file().sync_all()?;
                temp.persist(path)?;
                return Ok(Reply::Exported);
            }
            Job::Attach(paths, album) => return Ok(Reply::Files(attachments(paths, album)?)),
        };
        let result = self.engine.execute(command)?;
        if effect == Effect::Save {
            self.editor_saved = true;
        }
        match effect {
            Effect::BackgroundSync if result.is_null() => Ok(Reply::Touched),
            Effect::TouchMedia => Ok(Reply::Touched),
            Effect::Addresses => Ok(Reply::Addresses(serde_json::from_value(result)?)),
            Effect::Invite => Ok(Reply::Invite(
                result["invite"]
                    .as_str()
                    .context("Brak zaproszenia")?
                    .to_owned(),
            )),
            Effect::Calendar(_) | Effect::Search(_) => {
                Ok(Reply::Hits(serde_json::from_value(result)?))
            }
            _ => {
                let mut snapshot: Snapshot = serde_json::from_value(result)?;
                let mut visible_thumbnails = HashMap::new();
                let now = chrono::Local::now().timestamp_millis();
                let days = snapshot.settings.sleep_days;
                for note in &mut snapshot.notes {
                    let cold = days > 0
                        && now.saturating_sub(note.modified.max(note.last_media_use))
                            >= days * 86_400_000;
                    for block in &mut note.media {
                        for file in &mut block.files {
                            file.prepare_image(None);
                            if cold && let Some(image) = &file.image {
                                let cached =
                                    visible_thumbnails.entry(image.id).or_insert_with(|| {
                                        self.thumbnails
                                            .remove(&image.id)
                                            .unwrap_or_else(|| sleeping_thumbnail(image))
                                    });
                                file.sleeping_preview = cached.clone();
                            }
                        }
                    }
                }
                self.thumbnails = visible_thumbnails;
                let recovered = if effect == Effect::Unlock {
                    self.recovery
                        .iter()
                        .position(|draft| {
                            snapshot
                                .books
                                .iter()
                                .any(|b| b.id == draft.book_id && b.unlocked)
                        })
                        .map(|i| self.recovery.remove(i))
                } else {
                    None
                };
                Ok(Reply::Snapshot(
                    snapshot,
                    recovered.map(Box::new),
                    !self.recovery.is_empty(),
                ))
            }
        }
    }
}

pub fn start() -> (mpsc::Sender<Request>, async_channel::Receiver<Response>) {
    let (tx, jobs) = mpsc::channel::<Request>();
    let (results, rx) = async_channel::unbounded();
    thread::spawn(move || {
        let mut store = None;
        for (epoch, effect, job) in jobs {
            let result = (|| {
                if store.is_none() {
                    store = Some(Store::open()?);
                }
                store.as_mut().unwrap().run(effect, job)
            })();
            if results.send_blocking((epoch, effect, result)).is_err() {
                break;
            }
        }
    });
    (tx, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(reply: Reply) -> Snapshot {
        let Reply::Snapshot(db, _, _) = reply else {
            panic!("expected snapshot");
        };
        db
    }

    #[test]
    fn desktop_round_trip_through_engine() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store {
            engine: Engine::open(dir.path())?,
            thumbnails: HashMap::new(),
            recovery: vec![],
            editor_saved: false,
        };
        let initial = snapshot(store.run(Effect::Refresh, Job::Command(json!({"op":"snapshot"})))?);
        let note = Note {
            book_id: initial.books[0].id.clone(),
            title: "Ogród".into(),
            body: "- [ ] Podlewanie @{2028-03-03|3d}\n!{voice}".into(),
            media: vec![Media {
                id: "voice".into(),
                kind: "audio".into(),
                peaks: vec![12, 210],
                title: "Memo".into(),
                files: vec![Attachment::from_bytes("audio/wav", vec![1, 2, 3])],
            }],
            ..Default::default()
        };
        assert!(note.save().get("revision").is_none());
        let created = snapshot(store.run(Effect::Save, Job::Save(note))?);
        let mut changed = created.notes[0].clone();
        assert_eq!(Some(&changed.id), created.created_id.as_ref());
        changed.body = changed.body.replace("[ ]", "[x]");
        let saved = snapshot(store.run(Effect::Save, Job::Save(changed.clone()))?);
        assert_eq!(saved.notes[0].media[0].files[0].data.as_ref(), "AQID");
        assert_ne!(saved.notes[0].revision, changed.revision);
        assert!(store.run(Effect::Save, Job::Save(changed)).is_err());
        let reply = store.run(
            Effect::TouchMedia,
            Job::Command(json!({"op":"touchMedia","mediaId":"voice"})),
        )?;
        assert!(matches!(reply, Reply::Touched));
        let reply = store.run(
            Effect::Calendar(1),
            Job::Command(json!({"op":"calendar","month":"2028-03"})),
        )?;
        let Reply::Hits(hits) = reply else {
            panic!("expected occurrences")
        };
        assert!(
            hits.iter()
                .any(|hit| hit.line == 1 && hit.date == "2028-03-06")
        );
        Ok(())
    }
}
