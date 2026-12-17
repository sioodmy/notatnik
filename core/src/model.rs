use crate::{
    crypto::{self, Secret, Vault},
    sync::Connection,
};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use uuid::Uuid;
use zeroize::Zeroizing;

const MIB: usize = 1024 * 1024;
pub const MAX_DOCUMENT: usize = 60 * MIB;
pub type Id = Uuid;

pub(crate) fn default_audio_cleanup_min_mb() -> u8 {
    5
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub sleep_days: u8,
    #[serde(default)]
    pub audio_cleanup_days: u8,
    #[serde(default = "default_audio_cleanup_min_mb")]
    pub audio_cleanup_min_mb: u8,
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            crate::themes::find(&self.theme).is_some()
                && matches!(self.language.as_str(), "pl" | "en")
                && matches!(self.sleep_days, 0 | 7 | 14 | 30 | 90)
                && matches!(self.audio_cleanup_days, 0 | 7 | 14 | 30 | 90)
                && matches!(self.audio_cleanup_min_mb, 0 | 1 | 2 | 5 | 10),
            "Unknown preferences"
        );
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub version: u8,
    pub books: Vec<Book>,
    pub settings: Settings,
    // Last playback is device-local and does not change a note's revision.
    #[serde(default)]
    pub last_played: HashMap<Id, u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routines: Vec<crate::routines::Routine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_book: Option<Id>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    pub version: u8,
    pub books: Vec<Document>,
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routines: Vec<crate::routines::Routine>,
}

impl Library {
    pub fn new() -> Self {
        Self {
            version: 1,
            last_played: HashMap::new(),
            routines: Vec::new(),
            quick_book: None,
            books: vec![Book::local(Document::new(
                "Osobiste".into(),
                "#5b83cd".into(),
            ))],
            settings: Settings {
                language: "pl".into(),
                theme: "light".into(),
                sleep_days: 30,
                audio_cleanup_days: 0,
                audio_cleanup_min_mb: default_audio_cleanup_min_mb(),
            },
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && !self.books.is_empty() && self.books.len() <= 512,
            "Unsupported library"
        );
        self.settings.validate()?;
        crate::routines::validate(&self.routines)?;
        let mut ids = HashSet::new();
        for b in &self.books {
            ensure!(ids.insert(b.id), "Duplicate notebook");
            for n in &b.data.notes {
                ensure!(ids.insert(n.id), "A note with this ID already exists");
            }
            b.data.validate()?;
        }
        Ok(())
    }
    pub fn book_mut(&mut self, id: Id) -> Result<&mut Book> {
        self.books
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or_else(|| anyhow!("Notebook not found"))
    }
    pub fn locate(&mut self, id: Id) -> Result<(&mut Book, usize)> {
        for book in &mut self.books {
            if let Some(i) = book.data.notes.iter().position(|note| note.id == id) {
                return Ok((book, i));
            }
        }
        anyhow::bail!("Note not found")
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Book {
    pub id: Id,
    pub data: Document,
    pub connection: Option<Connection>,
    // Local keypad preference, learned only after authenticating the vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_length: Option<usize>,
}

impl Book {
    pub fn local(data: Document) -> Self {
        Self {
            id: Id::new_v4(),
            data,
            connection: None,
            pin_length: None,
        }
    }
    pub fn read_only(&self) -> bool {
        self.connection.as_ref().is_some_and(Connection::read_only)
    }
    pub fn writable(&self) -> Result<()> {
        ensure!(!self.read_only(), "This notebook is read-only");
        Ok(())
    }
}

// This is the only type sent to peers and the only book representation
// allowed in backups. It cannot contain service credentials or local paths.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub name: String,
    pub color: String,
    pub vault: Option<Vault>,
    pub notes: Vec<Entry>,
}
impl Document {
    pub fn detach_ids(&mut self) {
        let ids: HashMap<_, _> = self.notes.iter().map(|n| (n.id, Id::new_v4())).collect();
        for n in &mut self.notes {
            n.id = ids[&n.id];
            n.conflict_of = n.conflict_of.and_then(|id| ids.get(&id).copied());
        }
    }

    pub fn new(name: String, color: String) -> Self {
        Self {
            name,
            color,
            vault: None,
            notes: Vec::new(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.name.chars().count() <= 100,
            "Invalid notebook name"
        );
        ensure!(
            self.color.len() == 7
                && self.color.starts_with('#')
                && self.color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid notebook color"
        );
        ensure!(self.notes.len() <= 20000, "Too many notes");
        if let Some(v) = &self.vault {
            v.validate()?;
        }
        let mut total = 0;
        let mut ids = HashSet::new();
        for note in &self.notes {
            ensure!(
                ids.insert(note.id) && note.modified <= 9_007_199_254_740_991,
                "Invalid record"
            );
            total += match &note.value {
                Payload::Public(content) => content.validate()?,
                Payload::Private {
                    ciphertext,
                    media_bytes,
                } => {
                    ensure!(
                        self.vault.is_some()
                            && ciphertext.len() <= MAX_DOCUMENT
                            && STANDARD.decode(ciphertext.as_bytes())?.len() >= crypto::OVERHEAD,
                        "Malformed private note"
                    );
                    ensure!(*media_bytes <= 24 * MIB, "Invalid private record size");
                    *media_bytes
                }
            };
            ensure!(total <= 24 * MIB, "Maximum 24 MiB of media per notebook");
        }
        // Count escaped JSON bytes without allocating another copy of the book.
        let mut counter = Counter(0);
        serde_json::to_writer(&mut counter, self)?;
        ensure!(counter.0 <= MAX_DOCUMENT, "Notebook exceeds 60 MiB");
        Ok(())
    }
}
struct Counter(usize);
impl std::io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub title: String,
    pub emoji: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variable_times: Vec<u64>,
    pub media: Vec<Media>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    pub id: String,
    pub(crate) title: String,
    pub(crate) kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) peaks: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) transcript: Option<Arc<str>>,
    #[serde(
        rename = "durationSecs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) duration_secs: Option<u32>,
    #[serde(
        rename = "recordedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) recorded_at: Option<u64>,
    #[serde(
        rename = "audioPolicy",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) audio_policy: Option<String>,
    #[serde(
        default,
        rename = "pdfAnnotations",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub(crate) pdf_annotations: Vec<crate::pdf::Annotation>,
    pub(crate) files: Vec<Attachment>,
}

impl Media {
    pub(crate) fn decoded_bytes(&self) -> usize {
        fn b64_len(s: &str) -> usize {
            let pad = s.bytes().rev().take_while(|&b| b == b'=').count();
            (s.len() / 4) * 3 - pad
        }
        self.files
            .iter()
            .map(|f| b64_len(&f.data) + f.preview.as_deref().map_or(0, b64_len))
            .sum()
    }

    pub(crate) fn convert_to_text_block(&mut self) -> bool {
        if self.kind != "audio" {
            return false;
        }
        if !self
            .transcript
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
        {
            return false;
        }
        self.kind = "transcript".into();
        self.files.clear();
        self.peaks.clear();
        self.audio_policy = None;
        true
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Attachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<u32>,
    pub(crate) mime: String,
    pub(crate) data: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) preview: Option<Arc<str>>,
}
impl Content {
    pub fn validate(&self) -> Result<usize> {
        ensure!(
            self.title.len() <= 4096 && self.emoji.len() <= 128 && self.body.len() <= MIB
                // A zero-initializer such as @x takes two bytes.
                && self.variable_times.len() <= self.body.len() / 2
                && self.variable_times.iter().all(|&t| t <= 9_007_199_254_740_991),
            "Note text is too long"
        );
        let mut bytes = 0;
        let mut ids = HashSet::new();
        for m in &self.media {
            ensure!(
                !m.id.is_empty()
                    && m.id.len() <= 128
                    && m.id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && ids.insert(&m.id)
                    && m.title.len() <= 4096,
                "Invalid attachment ID or title"
            );
            let audio = m.kind == "audio";
            let transcript_block = m.kind == "transcript";
            let sheet = m.kind == "sheet";
            let pdf = m.kind == "pdf";
            let kanban = m.kind == "kanban";
            let stash = m.kind == "stash";
            let table = m.kind == "table";
            let form = m.kind == "form";
            let flashcards = m.kind == "flashcards";
            let routine = m.kind == "routine";
            ensure!(
                m.peaks.len() <= 64 && (audio || m.peaks.is_empty()),
                "Invalid waveform"
            );
            ensure!(
                (pdf || m.pages.is_none())
                    && (pdf
                        || kanban
                        || stash
                        || table
                        || form
                        || flashcards
                        || routine
                        || m.text.is_none()),
                "Unexpected document metadata"
            );
            ensure!(
                audio || transcript_block || m.transcript.is_none(),
                "Unexpected audio transcript"
            );
            ensure!(
                audio || transcript_block || (m.duration_secs.is_none() && m.recorded_at.is_none()),
                "Unexpected audio metadata"
            );
            ensure!(
                audio || m.audio_policy.is_none(),
                "Unexpected audio retention policy"
            );
            if let Some(policy) = &m.audio_policy {
                ensure!(
                    matches!(
                        policy.as_str(),
                        "keep" | "auto7" | "auto14" | "auto30" | "auto90"
                    ),
                    "Invalid audio retention policy"
                );
            }
            ensure!(
                m.pdf_annotations.is_empty()
                    || (pdf
                        && m.pdf_annotations.len() <= crate::pdf::MAX_ANNOTATIONS
                        && m.pdf_annotations.iter().all(crate::pdf::Annotation::valid)
                        && m.pdf_annotations
                            .iter()
                            .map(crate::pdf::Annotation::geometry_len)
                            .sum::<usize>()
                            <= crate::pdf::MAX_ANNOTATION_GEOMETRY),
                "Invalid PDF annotations"
            );
            if let Some(text) = &m.text {
                ensure!(text.len() <= 2 * MIB, "Extracted document text is too long");
            }
            if let Some(transcript) = &m.transcript {
                ensure!(transcript.len() <= 2 * MIB, "Audio transcript is too long");
            }
            ensure!(
                (audio && m.files.len() == 1)
                    || (transcript_block
                        && m.files.is_empty()
                        && m.transcript
                            .as_deref()
                            .is_some_and(|t| !t.trim().is_empty()))
                    || (m.kind == "image" && m.files.len() == 1)
                    || (m.kind == "album" && (1..=100).contains(&m.files.len()))
                    || (sheet && m.files.len() >= 2)
                    || (pdf && m.files.len() == 1)
                    || (kanban
                        && m.files.is_empty()
                        && m.text.as_deref().is_some_and(|text| {
                            serde_json::from_str::<crate::note_widgets::Board>(text).is_ok()
                        }))
                    || (stash
                        && m.files.is_empty()
                        && m.text
                            .as_deref()
                            .and_then(crate::note_widgets::Stash::parse)
                            .is_some())
                    || (table
                        && m.files.is_empty()
                        && m.text
                            .as_deref()
                            .and_then(crate::note_table::Table::parse)
                            .is_some())
                    || (form
                        && m.files.is_empty()
                        && crate::note_table::valid_label(&m.title)
                        && m.text
                            .as_deref()
                            .and_then(crate::note_table::Form::parse)
                            .is_some())
                    || (routine
                        && m.files.is_empty()
                        && m.text
                            .as_deref()
                            .and_then(crate::routines::Routine::parse)
                            .is_some_and(|routine| routine.title == m.title))
                    || (flashcards
                        && m.files.is_empty()
                        && crate::flashcards::valid_title(&m.title)
                        && m.text
                            .as_deref()
                            .and_then(crate::flashcards::Deck::parse)
                            .is_some()),
                "Invalid media block"
            );
            let mut last_page = None;
            for (i, f) in m.files.iter().enumerate() {
                if sheet && i > 0 {
                    let page = f.page.unwrap_or((i - 1) as u32);
                    ensure!(
                        last_page.map_or(page == 0, |previous| page > previous),
                        "Invalid sheet page order"
                    );
                    last_page = Some(page);
                } else {
                    ensure!(f.page.is_none(), "Unexpected sheet page");
                }
                let valid = if sheet {
                    f.preview.is_none()
                        && f.mime
                            == if i == 0 {
                                "application/vnd.notatnik.sheet+json"
                            } else {
                                "image/jpeg"
                            }
                } else if pdf {
                    f.mime == "application/pdf"
                } else if audio {
                    matches!(
                        f.mime.as_str(),
                        "audio/mpeg"
                            | "audio/mp3"
                            | "audio/aac"
                            | "audio/mp4"
                            | "audio/m4a"
                            | "audio/x-m4a"
                            | "audio/wav"
                            | "audio/x-wav"
                            | "audio/webm"
                            | "audio/ogg"
                    )
                } else {
                    matches!(
                        f.mime.as_str(),
                        "image/jpeg"
                            | "image/jpg"
                            | "image/png"
                            | "image/gif"
                            | "image/webp"
                            | "image/heic"
                            | "image/heif"
                    )
                };
                ensure!(
                    valid && !f.data.is_empty() && f.data.len() <= 32 * MIB,
                    "Invalid file type or size"
                );
                if let Some(preview) = &f.preview {
                    ensure!(
                        !audio && !sheet && preview.len() <= 32768,
                        "Invalid thumbnail"
                    );
                    bytes += STANDARD.decode(preview.as_bytes())?.len();
                }
                let decoded = STANDARD.decode(f.data.as_bytes())?;
                if sheet && i == 0 {
                    let scene: serde_json::Value = serde_json::from_slice(&decoded)?;
                    ensure!(
                        scene["version"].as_u64() == Some(1)
                            && scene["elements"].is_array()
                            && scene["files"].is_object(),
                        "Invalid sheet scene"
                    );
                }
                if sheet && i > 0 {
                    ensure!(
                        decoded.starts_with(&[0xff, 0xd8, 0xff]),
                        "Invalid sheet preview"
                    );
                }
                if pdf {
                    ensure!(crate::pdf::is_pdf_header(&decoded), "Invalid PDF document");
                }
                bytes += decoded.len();
                ensure!(bytes <= 24 * MIB, "Media limit exceeded");
            }
        }
        Ok(bytes)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: Id,
    pub revision: Id,
    pub modified: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_of: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<(Id, crate::reconcile::EditSpan)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_revision: Option<Id>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inbox: bool,
    value: Payload,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Payload {
    Public(Arc<Content>),
    Private {
        ciphertext: Arc<str>,
        media_bytes: usize,
    },
}

impl Entry {
    pub fn has_media(&self) -> bool {
        match &self.value {
            Payload::Public(c) => !c.media.is_empty(),
            Payload::Private { media_bytes, .. } => *media_bytes > 0,
        }
    }
    pub fn hidden(&self) -> bool {
        matches!(self.value, Payload::Private { .. })
    }
    pub fn check(&self, revision: Id, key: Option<&Secret>) -> Result<()> {
        ensure!(
            self.revision == revision,
            "Note changed on another device. Reopen before saving."
        );
        ensure!(!self.hidden() || key.is_some(), "Unlock the notebook first");
        Ok(())
    }
    pub fn write(id: Id, content: Arc<Content>, key: Option<&Secret>) -> Result<Self> {
        let revision = Id::new_v4();
        let modified =
            crate::archive::now().max(content.variable_times.iter().copied().max().unwrap_or(0));
        let value = if let Some(key) = key {
            let media_bytes = content.validate()?;
            let json = Zeroizing::new(serde_json::to_vec(&content)?);
            let ciphertext = STANDARD
                .encode(crypto::seal(key, revision.as_bytes(), &json)?)
                .into();
            Payload::Private {
                ciphertext,
                media_bytes,
            }
        } else {
            Payload::Public(content)
        };
        Ok(Self {
            id,
            revision,
            conflict_of: None,
            edit: None,
            merged_revision: None,
            inbox: false,
            modified,
            value,
        })
    }
    pub fn read(&self, key: Option<&Secret>) -> Result<Option<Arc<Content>>> {
        match &self.value {
            Payload::Public(c) => Ok(Some(c.clone())),
            Payload::Private {
                ciphertext,
                media_bytes,
            } => {
                let Some(key) = key else { return Ok(None) };
                let json = crypto::open(
                    key,
                    self.revision.as_bytes(),
                    &STANDARD.decode(ciphertext.as_bytes())?,
                )?;
                let content: Content = serde_json::from_slice(&json)?;
                ensure!(content.validate()? == *media_bytes, "Invalid private media");
                Ok(Some(Arc::new(content)))
            }
        }
    }
}
