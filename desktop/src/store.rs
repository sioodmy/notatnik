//! File preparation and database requests for the desktop UI.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{Image, ImageFormat, RenderImage};
use image::ImageDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sputnik_desktop::sync_service::Client;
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
    #[serde(default)]
    pub variables: HashMap<String, notatnik_core::variables::NotebookVariables>,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub inbox: Vec<Note>,
    #[serde(default)]
    pub routines: Vec<notatnik_core::routines::Routine>,
    pub quick_book: Option<String>,
    pub settings: Settings,
    pub created_id: Option<String>,
    #[serde(default)]
    pub invitation: Option<Invitation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: String,
    pub code: String,
    pub qr: String,
    pub expires_at: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: Option<String>,
    pub expires_at: Option<u64>,
    pub read_only: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub name: String,
    pub color: String,
    pub protected: bool,
    pub pin_length: Option<usize>,
    pub unlocked: bool,
    pub connected: bool,
    pub address: Option<String>,
    #[serde(default)]
    pub listening: bool,
    #[serde(default)]
    pub devices: Vec<Device>,
    pub read_only: bool,
}

fn default_audio_cleanup_min_mb() -> i64 {
    5
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub sleep_days: i64,
    #[serde(default)]
    pub audio_cleanup_days: i64,
    #[serde(default = "default_audio_cleanup_min_mb")]
    pub audio_cleanup_min_mb: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "pl".into(),
            theme: "light".into(),
            sleep_days: 30,
            audio_cleanup_days: 0,
            audio_cleanup_min_mb: default_audio_cleanup_min_mb(),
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
    pub body: Arc<str>,
    pub modified: i64,
    #[serde(default)]
    pub variable_times: Vec<u64>,
    #[serde(default)]
    pub last_media_use: i64,
    pub hidden: bool,
    pub conflict_of: Option<String>,
    pub media: Vec<Media>,
}

impl Note {
    fn save_fields(&self) -> Value {
        let mut cmd = json!({"op":"saveNote", "bookId":self.book_id, "title":self.title,
            "emoji":self.emoji,"body":self.body});
        if !self.id.is_empty() {
            cmd["id"] = json!(self.id);
            cmd["revision"] = json!(self.revision);
        }
        cmd
    }

    fn save(&self) -> Value {
        let mut cmd = self.save_fields();
        cmd["media"] = json!(self.media);
        cmd
    }

    fn save_draft(&self, base: &Note) -> Value {
        let mut cmd = self.save();
        cmd["base"] =
            json!({"title":base.title,"emoji":base.emoji,"body":base.body,"media":base.media});
        cmd["wasHidden"] = json!(base.hidden);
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<Arc<str>>,
    #[serde(
        rename = "durationSecs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub duration_secs: Option<u32>,
    #[serde(
        rename = "recordedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub recorded_at: Option<u64>,
    #[serde(
        rename = "audioPolicy",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_policy: Option<String>,
    #[serde(
        default,
        rename = "pdfAnnotations",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub pdf_annotations: Vec<notatnik_core::pdf::Annotation>,
    pub files: Vec<Attachment>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Attachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    pub mime: String,
    pub data: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview: Option<Arc<str>>,
    #[serde(skip)]
    pub image: Option<Arc<Image>>,
    #[serde(skip)]
    pub preview_image: Option<Arc<Image>>,
}

impl PartialEq for Attachment {
    fn eq(&self, other: &Self) -> bool {
        self.page == other.page
            && self.mime == other.mime
            && self.data == other.data
            && self.preview == other.preview
    }
}

impl Attachment {
    pub fn byte_size(&self) -> usize {
        fn base64_bytes(s: &str) -> usize {
            s.len() / 4 * 3 - s.bytes().rev().take_while(|&b| b == b'=').count()
        }
        base64_bytes(&self.data) + self.preview.as_deref().map_or(0, base64_bytes)
    }

    pub fn from_bytes(mime: &str, bytes: Vec<u8>) -> Self {
        let mut file = Self {
            page: None,
            mime: mime.into(),
            data: STANDARD.encode(&bytes).into(),
            preview: None,
            image: None,
            preview_image: None,
        };
        file.prepare_image(Some(bytes));
        file
    }

    pub fn sheet_scene(json_bytes: Vec<u8>) -> Self {
        Self {
            page: None,
            mime: "application/vnd.notatnik.sheet+json".into(),
            data: STANDARD.encode(&json_bytes).into(),
            preview: None,
            image: None,
            preview_image: None,
        }
    }

    pub fn sheet_page(page: u32, jpeg_bytes: Vec<u8>) -> Self {
        let mut file = Self {
            page: Some(page),
            mime: "image/jpeg".into(),
            data: STANDARD.encode(&jpeg_bytes).into(),
            preview: None,
            image: None,
            preview_image: None,
        };
        if page == 0 {
            file.prepare_image(Some(jpeg_bytes));
        }
        file
    }

    pub(crate) fn prepare_image(&mut self, bytes: Option<Vec<u8>>) {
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

pub fn thumbnail(original: &Image, size: u32, blur: bool) -> Option<Arc<RenderImage>> {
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
    let mut small = DynamicImage::from_decoder(decoder).ok()?;
    if small.width().max(small.height()) > size {
        small = small.thumbnail(size, size);
    }
    if blur {
        small = small.blur(0.9);
    }
    small.apply_orientation(orientation);
    let mut pixels = small.into_rgba8();
    // GPUI's image atlas takes BGRA pixels.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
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
    #[serde(default, rename = "startTime")]
    pub start_time: Option<String>,
    #[serde(default, rename = "endTime")]
    pub end_time: Option<String>,
    #[serde(default, rename = "timeLabel")]
    pub time_label: Option<String>,
    #[serde(default, rename = "mediaId")]
    pub media_id: Option<String>,
    #[serde(default, rename = "markerId")]
    pub marker_id: Option<String>,
    #[serde(default, rename = "markerY")]
    pub marker_y: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Effect {
    Refresh,
    MoveNote,
    Poll,
    TouchMedia,
    SetTranscript,
    SubmitForm,
    AudioAction,
    BackgroundSync,
    LiveSave,
    Addresses,
    Finish,
    Save,
    Settings,
    Sync,
    ScanQr,
    Unlock,
    Lock,
    Invite,
    Search(u64),
    Calendar(u64),
    Upcoming(u64),
    CaptureQuick,
    FileQuick,
    HomeEdit,
    RoutineCheck((Option<uuid::Uuid>, uuid::Uuid)),
    Attach,
    AttachPdf,
    AttachToNote,
    Import,
    Export,
}

impl Effect {
    pub fn blocking(self) -> bool {
        !matches!(
            self,
            Self::Search(_)
                | Self::Calendar(_)
                | Self::Upcoming(_)
                | Self::CaptureQuick
                | Self::RoutineCheck(_)
                | Self::Poll
                | Self::TouchMedia
                | Self::SetTranscript
                | Self::AudioAction
                | Self::LiveSave
                | Self::BackgroundSync
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttachKind {
    Album,
    Audio,
    Pdf,
}

pub enum Job {
    Command(Value),
    CaptureQuick {
        book_id: String,
        text: String,
        audio: Option<Media>,
    },
    Save(Note),
    SaveDraft(Note, Box<Note>),
    Lock {
        draft: Option<Note>,
        saving: bool,
    },
    Import(PathBuf),
    Export(PathBuf),
    Attach(Vec<PathBuf>, AttachKind),
    AttachToNote(crate::attachment_clipboard::Files),
    ReadQr(PathBuf),
    DecodeQr(Vec<u8>),
}

pub enum Reply {
    Snapshot(Snapshot, Option<Box<Note>>, bool),
    Addresses(Vec<String>),
    Hits(Vec<Hit>),
    ScannedQr(String),
    Files(Vec<Attachment>),
    AudioClip {
        file: Attachment,
        peaks: Vec<u8>,
        duration_secs: Option<u32>,
        title: String,
    },
    Pdf(Media),
    NoteAttachments(Vec<Media>),
    Exported,
    Touched,
}

pub type Request = (u64, Effect, Job);
pub type Response = (u64, Effect, Result<Reply>);

fn prepare_photo(mime: &str, bytes: Vec<u8>, cover: bool) -> Result<Attachment> {
    use image::{DynamicImage, ImageDecoder, ImageReader, Limits, codecs::jpeg::JpegEncoder};
    if !matches!(mime, "image/jpeg" | "image/png") {
        return Ok(Attachment::from_bytes(mime, bytes));
    }
    let mut reader = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    ensure!(
        u64::from(w) * u64::from(h) <= 40_000_000,
        "Zdjęcie przekracza 40 megapikseli."
    );
    let orientation = decoder.orientation()?;
    let keep_original = w.max(h) <= 2048 && (mime == "image/png" || bytes.len() < 160 * 1024);
    let make_preview =
        cover && w.max(h) > 320 && bytes.len() > 32768 && !decoder.color_type().has_alpha();
    if keep_original && !make_preview {
        drop(decoder);
        return Ok(Attachment::from_bytes(mime, bytes));
    }
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if w.max(h) > 2048 {
        image = image.thumbnail(2048, 2048);
    }
    let mut file = if keep_original {
        Attachment::from_bytes(mime, bytes)
    } else {
        let mut encoded = Vec::new();
        let format = if image.color().has_alpha() {
            image.write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png)?;
            "image/png"
        } else {
            JpegEncoder::new_with_quality(&mut encoded, 82).encode_image(&image)?;
            "image/jpeg"
        };
        if w.max(h) <= 2048 && encoded.len() >= bytes.len() {
            Attachment::from_bytes(mime, bytes)
        } else {
            Attachment::from_bytes(format, encoded)
        }
    };
    for edge in [320, 160].into_iter().filter(|_| make_preview) {
        let mut preview = Vec::new();
        JpegEncoder::new_with_quality(&mut preview, 68)
            .encode_image(&image.thumbnail(edge, edge).to_rgb8())?;
        if preview.len() <= 24576 {
            file.preview = Some(STANDARD.encode(&preview).into());
            file.preview_image = Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, preview)));
            break;
        }
    }
    Ok(file)
}

fn prepare_pdf(path: PathBuf) -> Result<Media> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    ensure!(extension == "pdf", "Wybierz plik w formacie PDF (.pdf).");
    let meta = path.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 24 * 1024 * 1024,
        "Limit plików: 24 MiB na notatnik."
    );
    let data = std::fs::read(&path)?;
    ensure!(
        notatnik_core::pdf::is_pdf_header(&data),
        "Wybrany plik nie jest poprawnym dokumentem PDF."
    );
    let extracted = notatnik_core::pdf::extract_pdf(&data).ok();
    let pages = extracted.as_ref().map(|s| s.pages).or(Some(1));
    let text = extracted
        .as_ref()
        .filter(|s| !s.combined_text.trim().is_empty())
        .map(|s| Arc::<str>::from(s.combined_text.as_str()));
    let mut file = Attachment {
        page: None,
        mime: "application/pdf".into(),
        data: STANDARD.encode(&data).into(),
        preview: None,
        image: None,
        preview_image: None,
    };
    if let Some(thumb) = crate::pdf_viewer::render_cover_thumbnail(&data) {
        file.preview = Some(STANDARD.encode(&thumb).into());
        file.preview_image = Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, thumb)));
    }
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Dokument PDF")
        .chars()
        .take(120)
        .collect();
    Ok(Media {
        id: uuid::Uuid::new_v4().simple().to_string(),
        title,
        kind: "pdf".into(),
        peaks: vec![],
        pages,
        text,
        transcript: None,
        duration_secs: None,
        recorded_at: None,
        audio_policy: None,
        pdf_annotations: vec![],
        files: vec![file],
    })
}

fn prepare_audio_file(path: PathBuf) -> Result<(Attachment, Vec<u8>, Option<u32>, String)> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match extension.as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" | "mp4" => "audio/mp4",
        "aac" => "audio/aac",
        "webm" => "audio/webm",
        _ => bail!("Nieobsługiwany format audio. Wybierz MP3, WAV, M4A, AAC, Ogg lub WebM."),
    };
    let meta = path.metadata()?;
    // Allow importing up to 160 MiB raw WAV/MP3 lecture files because we crush them to speech MP3.
    ensure!(
        meta.is_file() && meta.len() <= 160 * 1024 * 1024,
        "Plik audio jest za duży."
    );
    let data = std::fs::read(&path)?;
    let (final_mime, final_bytes, peaks, duration_secs) =
        crate::audio::compress_imported_audio(mime, data)?;
    ensure!(
        final_bytes.len() <= 24 * 1024 * 1024,
        "Limit plików: 24 MiB na notatnik."
    );
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Głosówka")
        .chars()
        .take(120)
        .collect();
    Ok((
        Attachment::from_bytes(&final_mime, final_bytes),
        peaks,
        duration_secs,
        title,
    ))
}

fn imported_media(kind: &str, title: String, file: Attachment) -> Media {
    Media {
        id: uuid::Uuid::new_v4().simple().to_string(),
        kind: kind.into(),
        title,
        files: vec![file],
        peaks: vec![],
        pages: None,
        text: None,
        transcript: None,
        duration_secs: None,
        recorded_at: None,
        audio_policy: None,
        pdf_annotations: vec![],
    }
}

fn import_note_attachments(input: crate::attachment_clipboard::Files) -> Result<Vec<Media>> {
    use crate::attachment_clipboard::Files;
    let mut remaining = 24 * 1024 * 1024_usize;
    let mut blocks = Vec::new();
    let mut add = |block: Media| -> Result<()> {
        let bytes = block.files.iter().map(Attachment::byte_size).sum::<usize>();
        remaining = remaining
            .checked_sub(bytes)
            .context("Limit plików: 24 MiB na notatnik.")?;
        blocks.push(block);
        Ok(())
    };
    match input {
        Files::Image(image) => {
            let file = prepare_standalone_image(image.bytes)?;
            add(imported_media("image", String::new(), file))?;
        }
        Files::Paths(paths) => {
            for path in paths {
                let extension = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                let block = match extension.to_ascii_lowercase().as_str() {
                    "pdf" => prepare_pdf(path)?,
                    "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" => {
                        let meta = path.metadata()?;
                        ensure!(
                            meta.is_file() && meta.len() <= 64 * 1024 * 1024,
                            "Nie można wczytać obrazu."
                        );
                        let file = prepare_standalone_image(std::fs::read(&path)?)?;
                        let title = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or_default()
                            .chars()
                            .take(120)
                            .collect();
                        imported_media("image", title, file)
                    }
                    _ => {
                        let (file, peaks, duration_secs, title) = prepare_audio_file(path)?;
                        let mut block = imported_media("audio", title, file);
                        block.peaks = peaks;
                        block.duration_secs = duration_secs;
                        block.recorded_at =
                            Some(chrono::Local::now().timestamp_millis().max(0) as u64);
                        block
                    }
                };
                add(block)?;
            }
        }
    }
    Ok(blocks)
}

fn prepare_standalone_image(bytes: Vec<u8>) -> Result<Attachment> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
    ensure!(bytes.len() <= 64 * 1024 * 1024, "Plik obrazu jest za duży.");
    let format = image::guess_format(&bytes)?;
    if matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return prepare_photo(format.to_mime_type(), bytes, false);
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure!(
        u64::from(width) * u64::from(height) <= 40_000_000,
        "Zdjęcie przekracza 40 megapikseli."
    );
    if matches!(format, ImageFormat::Gif | ImageFormat::WebP) {
        drop(decoder);
        return Ok(Attachment::from_bytes(format.to_mime_type(), bytes));
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut encoded = Cursor::new(Vec::new());
    if width.max(height) > 2048 {
        image = image.thumbnail(2048, 2048);
    }
    image.write_to(&mut encoded, ImageFormat::Png)?;
    Ok(Attachment::from_bytes("image/png", encoded.into_inner()))
}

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
            meta.is_file() && meta.len() <= if album { 64 * 1024 * 1024 } else { remaining },
            "Limit plików: 24 MiB na notatnik."
        );
        let data = std::fs::read(path)?;
        let file = if album {
            prepare_photo(mime, data, files.len() < 3)?
        } else {
            Attachment::from_bytes(mime, data)
        };
        let padding = file.data.bytes().rev().take_while(|c| *c == b'=').count();
        let preview_size = file.preview.as_ref().map_or(0, |p| {
            p.len() / 4 * 3 - p.bytes().rev().take_while(|c| *c == b'=').count()
        });
        let size = file.data.len() / 4 * 3 - padding + preview_size;
        remaining = remaining
            .checked_sub(size as u64)
            .context("Limit plików: 24 MiB na notatnik.")?;
        files.push(file);
    }
    Ok(files)
}

enum Backend {
    Service(Client),
    #[cfg(test)]
    Local(notatnik_core::Engine),
}

impl Backend {
    fn execute(&mut self, command: Value) -> Result<Value> {
        match self {
            Self::Service(client) => client.execute(command),
            #[cfg(test)]
            Self::Local(engine) => engine.execute(command),
        }
    }
}

#[derive(Default)]
struct SnapshotRows {
    token: Value,
    notes: Vec<(bool, Note)>,
}

struct Store {
    engine: Backend,
    snapshot_rows: SnapshotRows,
    // A failed background save must not put the text back on a locked screen.
    recovery: Vec<Note>,
    editor_saved: bool,
}

fn decode_invitation(bytes: &[u8]) -> Result<String> {
    ensure!(bytes.len() <= 24 * 1024 * 1024, "QR image exceeds 24 MiB");
    let mut image = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    image.limits(limits);
    let mut decoder = image.into_decoder()?;
    ensure!(
        decoder.total_bytes() <= 128 * 1024 * 1024,
        "QR image is too large"
    );
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut image = rqrr::PreparedImage::prepare(image.into_luma8());
    for grid in image.detect_grids() {
        if let Ok((_, code)) = grid.decode()
            && notatnik_core::is_pairing_invitation(&code)
        {
            return Ok(code);
        }
    }
    bail!("No Sputnik invitation found in the image")
}

impl Store {
    fn open() -> Result<Self> {
        Ok(Self {
            engine: Backend::Service(Client::new()?),
            snapshot_rows: SnapshotRows::default(),
            recovery: Vec::new(),
            editor_saved: false,
        })
    }

    fn run(&mut self, effect: Effect, job: Job) -> Result<Reply> {
        if effect == Effect::Save {
            self.editor_saved = false;
        }
        let mut fallback = None;
        let command = match job {
            Job::Command(value) => value,
            Job::CaptureQuick {
                book_id,
                text,
                audio,
            } => {
                json!({"op":"captureQuickNote", "bookId":book_id, "text":text, "audio":audio})
            }
            Job::Save(note) => note.save(),
            Job::ReadQr(path) => {
                let mut bytes = Vec::new();
                use std::io::Read;
                std::fs::File::open(path)?
                    .take(24 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)?;
                return Ok(Reply::ScannedQr(decode_invitation(&bytes)?));
            }
            Job::DecodeQr(bytes) => return Ok(Reply::ScannedQr(decode_invitation(&bytes)?)),
            Job::SaveDraft(note, base)
                if !self.snapshot_rows.token.is_null()
                    && !note.media.is_empty()
                    && note.media == base.media =>
            {
                let mut cmd = note.save_fields();
                cmd["inheritMedia"] = json!(true);
                cmd["media"] = json!([]);
                cmd["wasHidden"] = json!(base.hidden);
                fallback = Some((note, base));
                cmd
            }
            Job::SaveDraft(note, base) => note.save_draft(&base),
            Job::Lock { draft, saving } => {
                self.snapshot_rows = SnapshotRows::default();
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
            Job::Attach(paths, AttachKind::Pdf) => {
                let path = paths.into_iter().next().context("Nie wybrano pliku PDF.")?;
                return Ok(Reply::Pdf(prepare_pdf(path)?));
            }
            Job::Attach(paths, AttachKind::Audio) => {
                let path = paths
                    .into_iter()
                    .next()
                    .context("Nie wybrano pliku audio.")?;
                let (file, peaks, duration_secs, title) = prepare_audio_file(path)?;
                return Ok(Reply::AudioClip {
                    file,
                    peaks,
                    duration_secs,
                    title,
                });
            }
            Job::Attach(paths, AttachKind::Album) => {
                return Ok(Reply::Files(attachments(paths, true)?));
            }
            Job::AttachToNote(files) => {
                return Ok(Reply::NoteAttachments(import_note_attachments(files)?));
            }
        };
        let mut result = self.execute_with_snapshot_base(command)?;
        if result.get("needsMedia").and_then(Value::as_bool) == Some(true)
            && let Some((note, base)) = fallback
        {
            result = self.execute_with_snapshot_base(note.save_draft(&base))?;
        }
        if effect == Effect::Save {
            self.editor_saved = true;
        }
        match effect {
            Effect::Poll | Effect::BackgroundSync if result.is_null() => Ok(Reply::Touched),
            Effect::TouchMedia => Ok(Reply::Touched),
            Effect::Addresses => Ok(Reply::Addresses(serde_json::from_value(result)?)),
            Effect::Calendar(_) | Effect::Upcoming(_) | Effect::Search(_) => {
                Ok(Reply::Hits(serde_json::from_value(result)?))
            }
            _ => {
                let snapshot = self.read_snapshot(result)?;
                self.recovery
                    .retain(|draft| snapshot.books.iter().any(|book| book.id == draft.book_id));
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

    fn execute_with_snapshot_base(&mut self, mut command: Value) -> Result<Value> {
        if let Some(command) = command.as_object_mut() {
            command.insert("snapshotBase".into(), self.snapshot_rows.token.clone());
        }
        self.engine.execute(command)
    }

    fn read_snapshot(&mut self, mut result: Value) -> Result<Snapshot> {
        // A bad reply must force a full response on the next request.
        let previous = std::mem::take(&mut self.snapshot_rows);
        let fields = result.as_object_mut().context("Invalid snapshot")?;
        let token = fields.remove("snapshotToken").unwrap_or(Value::Null);
        let rows = fields.insert("notes".into(), Value::Array(Vec::new()));
        let mut snapshot: Snapshot = serde_json::from_value(result)?;
        let Some(Value::Array(rows)) = rows else {
            bail!("Invalid snapshot notes");
        };
        let previous_by_id: HashMap<_, _> = previous
            .notes
            .iter()
            .map(|(_, note)| (note.id.as_str(), note))
            .collect();
        let mut next = SnapshotRows {
            token,
            notes: Vec::with_capacity(rows.len()),
        };
        for mut row in rows {
            let (inbox, note) = if let Some(index) = row.as_u64() {
                previous
                    .notes
                    .get(index as usize)
                    .context("Invalid snapshot reference")?
                    .clone()
            } else {
                let inbox = row.get("inbox").and_then(Value::as_bool).unwrap_or(false);
                // The shared protocol can also reference just the previous media.
                let inherited = row.get("media").and_then(Value::as_u64);
                if inherited.is_some() {
                    row["media"] = Value::Array(Vec::new());
                }
                let mut note: Note = serde_json::from_value(row)?;
                if let Some(index) = inherited {
                    note.media.clone_from(
                        &previous
                            .notes
                            .get(index as usize)
                            .context("Invalid snapshot media reference")?
                            .1
                            .media,
                    );
                } else {
                    let old = previous_by_id.get(note.id.as_str()).copied();
                    Self::prepare_snapshot_images(&mut note, old);
                }
                (inbox, note)
            };
            next.notes.push((inbox, note.clone()));
            if inbox {
                snapshot.inbox.push(note);
            } else {
                snapshot.notes.push(note);
            }
        }
        self.snapshot_rows = next;
        Ok(snapshot)
    }

    fn prepare_snapshot_images(note: &mut Note, old: Option<&Note>) {
        let old_media: HashMap<_, _> = old
            .into_iter()
            .flat_map(|note| &note.media)
            .map(|block| (block.id.as_str(), block))
            .collect();
        for block in &mut note.media {
            let old = old_media
                .get(block.id.as_str())
                .filter(|old| old.kind == block.kind);
            let files = match block.kind.as_str() {
                "album" | "image" => 0..block.files.len(),
                "sheet" => 1..2.min(block.files.len()),
                "pdf" => 0..1.min(block.files.len()),
                _ => continue,
            };
            for i in files {
                let file = &mut block.files[i];
                if let Some(old) = old
                    .and_then(|block| block.files.get(i))
                    .filter(|old| *old == file)
                {
                    *file = old.clone();
                    continue;
                }
                if block.kind != "pdf" {
                    file.prepare_image(None);
                }
                file.preview_image = file
                    .preview
                    .as_ref()
                    .and_then(|p| STANDARD.decode(p.as_bytes()).ok())
                    .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)));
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
    fn quick_capture_job_returns_the_saved_inbox_note_without_blocking_input() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store {
            engine: Backend::Local(notatnik_core::Engine::open(dir.path())?),
            snapshot_rows: SnapshotRows::default(),
            recovery: vec![],
            editor_saved: false,
        };
        let initial = snapshot(store.run(Effect::Refresh, Job::Command(json!({"op":"snapshot"})))?);
        assert!(!Effect::CaptureQuick.blocking());
        let saved = snapshot(store.run(
            Effect::CaptureQuick,
            Job::CaptureQuick {
                book_id: initial.books[0].id.clone(),
                text: "  Zapamiętaj  ".into(),
                audio: None,
            },
        )?);
        assert!(saved.notes.is_empty());
        let [note] = saved.inbox.as_slice() else {
            panic!("expected one inbox entry");
        };
        assert_eq!(saved.created_id.as_ref(), Some(&note.id));
        assert_eq!(note.body.as_ref(), "Zapamiętaj");
        assert_eq!(note.book_id, initial.books[0].id);
        Ok(())
    }

    #[test]
    fn desktop_round_trip_through_engine() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store {
            engine: Backend::Local(notatnik_core::Engine::open(dir.path())?),
            snapshot_rows: SnapshotRows::default(),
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
                pages: None,
                text: None,
                transcript: None,
                duration_secs: None,
                recorded_at: None,
                audio_policy: None,
                pdf_annotations: vec![],
                title: "Memo".into(),
                files: vec![Attachment::from_bytes("audio/wav", vec![1, 2, 3])],
            }],
            ..Default::default()
        };
        assert!(note.save().get("revision").is_none());
        let created = snapshot(store.run(Effect::Save, Job::Save(note))?);
        let repeated =
            snapshot(store.run(Effect::Refresh, Job::Command(json!({"op":"snapshot"})))?);
        assert!(Arc::ptr_eq(&created.notes[0].body, &repeated.notes[0].body));
        assert!(Arc::ptr_eq(
            &created.notes[0].media[0].files[0].data,
            &repeated.notes[0].media[0].files[0].data,
        ));
        // Reconnecting to a new service invalidates any cached row positions.
        store.snapshot_rows.token = json!(uuid::Uuid::new_v4());
        let refreshed =
            snapshot(store.run(Effect::Refresh, Job::Command(json!({"op":"snapshot"})))?);
        assert_eq!(created.notes[0].body, refreshed.notes[0].body);
        assert!(!Arc::ptr_eq(
            &created.notes[0].body,
            &refreshed.notes[0].body
        ));
        let mut changed = created.notes[0].clone();
        assert_eq!(Some(&changed.id), created.created_id.as_ref());
        changed.body = changed.body.replace("[ ]", "[x]").into();
        let saved = snapshot(store.run(
            Effect::Save,
            Job::SaveDraft(changed.clone(), Box::new(created.notes[0].clone())),
        )?);
        assert!(Arc::ptr_eq(
            &refreshed.notes[0].media[0].files[0].data,
            &saved.notes[0].media[0].files[0].data
        ));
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

    #[test]
    fn desktop_calendar_hits_deserialize_inline_times() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store {
            engine: Backend::Local(notatnik_core::Engine::open(dir.path())?),
            snapshot_rows: SnapshotRows::default(),
            recovery: vec![],
            editor_saved: false,
        };
        let initial = snapshot(store.run(Effect::Refresh, Job::Command(json!({"op":"snapshot"})))?);
        let note = Note {
            book_id: initial.books[0].id.clone(),
            title: "Plan".into(),
            body: "szkoła od ósmej do 21:37 @{2028-03-03}\nwyniesc smieci o 19 @{2028-03-03}"
                .into(),
            ..Default::default()
        };
        let _ = snapshot(store.run(Effect::Save, Job::Save(note))?);
        let reply = store.run(
            Effect::Calendar(1),
            Job::Command(json!({"op":"calendar","month":"2028-03"})),
        )?;
        let Reply::Hits(hits) = reply else {
            panic!("expected occurrences")
        };
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].start_time.as_deref(), Some("08:00"));
        assert_eq!(hits[0].end_time.as_deref(), Some("21:37"));
        assert_eq!(hits[0].time_label.as_deref(), Some("08:00–21:37"));
        assert_eq!(hits[1].start_time.as_deref(), Some("19:00"));
        assert_eq!(hits[1].end_time, None);
        assert_eq!(hits[1].time_label.as_deref(), Some("19:00"));
        Ok(())
    }
}

#[cfg(test)]
mod photo_tests {
    use super::*;
    #[test]
    fn large_opaque_photo_is_resized_before_storage() -> Result<()> {
        let mut source = Cursor::new(Vec::new());
        image::RgbImage::from_fn(3072, 1024, |x, y| {
            image::Rgb([x as u8, y as u8, (x ^ y) as u8])
        })
        .write_to(&mut source, image::ImageFormat::Png)?;
        let file = prepare_photo("image/png", source.into_inner(), true)?;
        let encoded = STANDARD.decode(file.data.as_bytes())?;
        assert_eq!(file.mime, "image/jpeg");
        assert_eq!(
            image::ImageReader::new(Cursor::new(&encoded))
                .with_guessed_format()?
                .into_dimensions()?,
            (2048, 683)
        );
        Ok(())
    }

    #[test]
    fn a_cover_gets_a_small_preview_even_when_the_original_is_kept() -> Result<()> {
        let mut source = Cursor::new(Vec::new());
        image::RgbImage::from_fn(900, 600, |x, y| {
            let pattern = (x.wrapping_mul(47) ^ y.wrapping_mul(113)) as u8;
            image::Rgb([pattern, pattern.wrapping_mul(7), pattern.wrapping_mul(11)])
        })
        .write_to(&mut source, image::ImageFormat::Png)?;
        let original = source.into_inner();
        let file = prepare_photo("image/png", original.clone(), true)?;
        assert_eq!(STANDARD.decode(file.data.as_bytes())?, original);
        let preview = file.preview.as_ref().expect("cover thumbnail");
        assert!(preview.len() <= 32768);
        let decoded = STANDARD.decode(preview.as_bytes())?;
        let image = file
            .preview_image
            .as_ref()
            .expect("ready to use before saving");
        assert_eq!(image.bytes.as_slice(), decoded.as_slice());
        let (width, height) = image::ImageReader::new(Cursor::new(decoded))
            .with_guessed_format()?
            .into_dimensions()?;
        assert!(width <= 320 && height <= 320);
        Ok(())
    }
}
