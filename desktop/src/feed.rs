use crate::rich_doc::hidden_blocks;
use crate::rich_editor::RichEditor;
use crate::*;
use chrono::{Datelike, Local, TimeZone};
use notatnik_core::feed as core_feed;
use notatnik_core::feed::{Article, ArticleBlock, Feed, FeedItem, Span};
use notatnik_core::note_links::NoteLink;
use notatnik_core::social_preview::PreviewSource;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

const FEED_TTL_MS: i64 = 30 * 60 * 1000;
const ARTICLE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const IMAGE_TTL_MS: i64 = 14 * 24 * 60 * 60 * 1000;
const CACHE_MAX_BYTES: u64 = 96 * 1024 * 1024;
const CACHE_MAX_AGE_SECS: u64 = 30 * 24 * 60 * 60;
const MAX_IMAGE_BYTES: u64 = 6 * 1024 * 1024;
const USER_AGENT: &str = "Sputnik/1.0 (local feed reader)";

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn key_for(prefix: &str, value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{prefix}-{}", hex(&hasher.finalize()))
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedFeed {
    fetched_at: i64,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
    feed: Feed,
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedArticle {
    fetched_at: i64,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
    article: Article,
}

#[derive(Clone)]
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    fn new() -> Self {
        let dir = directories::ProjectDirs::from("", "", "Notatnik")
            .map(|dirs| dirs.data_local_dir().join("feed-cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("sputnik-feed-cache"));
        let cache = Self { dir };
        cache.prune();
        cache
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn read<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Option<T> {
        let bytes = std::fs::read(self.path(name)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) {
        let _ = std::fs::create_dir_all(&self.dir);
        let Ok(bytes) = serde_json::to_vec(value) else {
            return;
        };
        use std::io::Write as _;
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(&self.dir)
            && temp.write_all(&bytes).is_ok()
        {
            let _ = temp.persist(self.path(name));
        }
    }

    fn read_feed(&self, url: &str) -> Option<CachedFeed> {
        self.read(&key_for("feed", url))
    }

    fn write_feed(&self, url: &str, value: &CachedFeed) {
        self.write(&key_for("feed", url), value);
    }

    fn read_article(&self, url: &str) -> Option<CachedArticle> {
        self.read(&key_for("article", url))
    }

    fn write_article(&self, url: &str, value: &CachedArticle) {
        self.write(&key_for("article", url), value);
    }

    fn read_image(&self, url: &str) -> Option<Vec<u8>> {
        let name = key_for("img", url);
        let meta: Option<ImageMeta> = self.read(&format!("{name}.meta"));
        let meta = meta?;
        if now_ms().saturating_sub(meta.fetched_at) > IMAGE_TTL_MS {
            return None;
        }
        let extension = meta.extension.unwrap_or_else(|| "bin".into());
        std::fs::read(self.path(&format!("{name}.{extension}"))).ok()
    }

    fn write_image(&self, url: &str, bytes: &[u8], extension: &str) {
        let name = key_for("img", url);
        let _ = std::fs::create_dir_all(&self.dir);
        let path = self.path(&format!("{name}.{extension}"));
        let temp = self.path(&format!("{name}.tmp"));
        if std::fs::write(&temp, bytes).is_ok() {
            let _ = std::fs::rename(temp, path);
        }
        self.write(
            &format!("{name}.meta"),
            &ImageMeta {
                fetched_at: now_ms(),
                extension: Some(extension.to_owned()),
            },
        );
    }

    fn prune(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let now = SystemTime::now();
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            let age = now.duration_since(modified).unwrap_or_default().as_secs();
            if age > CACHE_MAX_AGE_SECS {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            files.push((entry.path(), meta.len(), modified));
        }
        let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
        if total <= CACHE_MAX_BYTES {
            return;
        }
        files.sort_by_key(|(_, _, modified)| *modified);
        for (path, len, _) in files {
            if total <= CACHE_MAX_BYTES {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ImageMeta {
    fetched_at: i64,
    extension: Option<String>,
}

pub fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Cache::new)
}

struct HttpResult {
    status: u16,
    body: Vec<u8>,
    content_type: Option<String>,
    etag: Option<String>,
    last_modified: Option<String>,
    final_url: String,
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::WebPki)
                    .build(),
            )
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(12)))
            .build()
            .into()
    })
}

fn ensure_public_resolution(url: &Url) -> Result<(), &'static str> {
    let host = url.host_str().ok_or("blocked")?;
    let port = url.port_or_known_default().unwrap_or(443);
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return if core_feed::is_public_ip(ip) {
            Ok(())
        } else {
            Err("blocked")
        };
    }
    let addrs = (host, port).to_socket_addrs().map_err(|_| "network")?;
    let mut found = false;
    for addr in addrs {
        found = true;
        if !core_feed::is_public_ip(addr.ip()) {
            return Err("blocked");
        }
    }
    if !found {
        return Err("network");
    }
    Ok(())
}

fn header_string(response: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn http_get(
    url: &str,
    accept: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
    max_bytes: u64,
) -> Result<HttpResult, &'static str> {
    let mut current = core_feed::validate_public_url(url).ok_or("blocked")?;
    for _ in 0..=5 {
        ensure_public_resolution(&current)?;
        let mut request = http_agent()
            .get(current.as_str())
            .header("User-Agent", USER_AGENT)
            .header("Accept", accept);
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(last_modified) = last_modified {
            request = request.header("If-Modified-Since", last_modified);
        }
        let mut response = request.call().map_err(|error| match error {
            ureq::Error::Timeout(_) => "timeout",
            _ => "network",
        })?;
        let status = response.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = header_string(&response, "location").ok_or("http")?;
            current = current.join(&location).map_err(|_| "http")?;
            current = core_feed::validate_public_url(current.as_str()).ok_or("blocked")?;
            continue;
        }
        let content_type = header_string(&response, "content-type");
        let etag = header_string(&response, "etag");
        let last_modified = header_string(&response, "last-modified");
        let body = if status == 304 {
            Vec::new()
        } else {
            response
                .body_mut()
                .with_config()
                .limit(max_bytes)
                .read_to_vec()
                .map_err(|_| "too-large")?
        };
        if body.len() as u64 > max_bytes {
            return Err("too-large");
        }
        return Ok(HttpResult {
            status,
            body,
            content_type,
            etag,
            last_modified,
            final_url: current.to_string(),
        });
    }
    Err("redirects")
}

fn fetch_feed_task(
    url: &str,
    cached: Option<(Option<String>, Option<String>, Feed)>,
    allow_cache: bool,
) -> Result<(Feed, i64, Option<String>, Option<String>), String> {
    let (etag, last_modified, cached_feed) = match cached {
        Some((etag, last_modified, feed)) => (etag, last_modified, Some(feed)),
        None => (None, None, None),
    };
    let response = http_get(
        url,
        "application/rss+xml, application/atom+xml, application/feed+json, application/json, application/xml, text/xml;q=0.9, */*;q=0.2",
        etag.as_deref(),
        last_modified.as_deref(),
        core_feed::MAX_FEED_BYTES as u64,
    )
    .map_err(str::to_owned)?;
    let fetched_at = now_ms();
    if response.status == 304 {
        if let Some(feed) = cached_feed {
            let value = CachedFeed {
                fetched_at,
                etag: response.etag.or(etag),
                last_modified: response.last_modified.or(last_modified),
                feed: feed.clone(),
            };
            if allow_cache {
                cache().write_feed(url, &value);
            }
            return Ok((feed, fetched_at, value.etag, value.last_modified));
        }
        return Err("http".into());
    }
    if !(200..300).contains(&response.status) {
        return Err("http".into());
    }
    let feed = core_feed::parse_feed(
        &response.body,
        &response.final_url,
        response.content_type.as_deref(),
    )
    .map_err(|_| "invalid".to_owned())?;
    if allow_cache {
        cache().write_feed(
            url,
            &CachedFeed {
                fetched_at,
                etag: response.etag.clone(),
                last_modified: response.last_modified.clone(),
                feed: feed.clone(),
            },
        );
    }
    Ok((feed, fetched_at, response.etag, response.last_modified))
}

enum WebPreview {
    Feed(Feed),
    Page(Article),
}

fn load_web_preview(
    url: &str,
    detect_feed: bool,
    private: bool,
    force: bool,
) -> (Result<WebPreview, String>, bool) {
    let key = key_for("web-article", url);
    let cached: Option<CachedArticle> = (!private).then(|| cache().read(&key)).flatten();
    if let Some(entry) = &cached
        && !force
        && now_ms().saturating_sub(entry.fetched_at) < ARTICLE_TTL_MS
    {
        return (Ok(WebPreview::Page(entry.article.clone())), false);
    }
    let outcome = fetch_web_preview(url, &key, detect_feed, private, cached.as_ref());
    match (outcome, cached) {
        (Err(_), Some(entry)) => (Ok(WebPreview::Page(entry.article)), true),
        (result, _) => (result, false),
    }
}

fn fetch_web_preview(
    url: &str,
    key: &str,
    detect_feed: bool,
    private: bool,
    cached: Option<&CachedArticle>,
) -> Result<WebPreview, String> {
    let response = http_get(
        url,
        "text/html, application/xhtml+xml, application/rss+xml, application/atom+xml, application/feed+json, application/xml;q=0.9, */*;q=0.5",
        cached.and_then(|entry| entry.etag.as_deref()),
        cached.and_then(|entry| entry.last_modified.as_deref()),
        core_feed::MAX_ARTICLE_BYTES as u64,
    )
    .map_err(str::to_owned)?;
    let fetched_at = now_ms();
    if detect_feed
        && (200..300).contains(&response.status)
        && let Ok(feed) = core_feed::parse_feed(
            &response.body,
            &response.final_url,
            response.content_type.as_deref(),
        )
    {
        if !private {
            cache().write_feed(
                url,
                &CachedFeed {
                    fetched_at,
                    etag: response.etag,
                    last_modified: response.last_modified,
                    feed: feed.clone(),
                },
            );
        }
        return Ok(WebPreview::Feed(feed));
    }
    let entry = if response.status == 304 {
        let cached = cached.ok_or("http")?;
        CachedArticle {
            fetched_at,
            etag: response.etag.or_else(|| cached.etag.clone()),
            last_modified: response
                .last_modified
                .or_else(|| cached.last_modified.clone()),
            article: cached.article.clone(),
        }
    } else {
        CachedArticle {
            fetched_at,
            article: extract_response_article(&response)?,
            etag: response.etag,
            last_modified: response.last_modified,
        }
    };
    if !private {
        cache().write(key, &entry);
    }
    Ok(WebPreview::Page(entry.article))
}

fn extract_response_article(response: &HttpResult) -> Result<Article, String> {
    if !(200..300).contains(&response.status) {
        return Err("http".into());
    }
    core_feed::extract_article(
        &response.body,
        &response.final_url,
        response.content_type.as_deref(),
    )
    .map_err(|_| "invalid".to_owned())
}

fn fetch_article_task(
    url: &str,
    fallback: Article,
    cached: Option<(Option<String>, Option<String>, Article)>,
    allow_cache: bool,
) -> Result<(Article, i64), String> {
    let (etag, last_modified, cached_article) = match cached {
        Some((etag, last_modified, article)) => (etag, last_modified, Some(article)),
        None => (None, None, None),
    };
    let response = http_get(
        url,
        "text/html, application/xhtml+xml;q=0.9, text/plain;q=0.5, */*;q=0.2",
        etag.as_deref(),
        last_modified.as_deref(),
        core_feed::MAX_ARTICLE_BYTES as u64,
    )
    .map_err(str::to_owned)?;
    let fetched_at = now_ms();
    if response.status == 304 {
        if let Some(article) = cached_article {
            if allow_cache {
                cache().write_article(
                    url,
                    &CachedArticle {
                        fetched_at,
                        etag: response.etag.or(etag),
                        last_modified: response.last_modified.or(last_modified),
                        article: article.clone(),
                    },
                );
            }
            return Ok((article, fetched_at));
        }
        return Err("http".into());
    }
    let extracted = extract_response_article(&response)?;
    let article = core_feed::merge_article(fallback, extracted);
    if allow_cache {
        cache().write_article(
            url,
            &CachedArticle {
                fetched_at,
                etag: response.etag,
                last_modified: response.last_modified,
                article: article.clone(),
            },
        );
    }
    Ok((article, fetched_at))
}

fn decode_image_bytes(bytes: &[u8]) -> Option<std::sync::Arc<RenderImage>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let format = reader.format()?;
    let mut pixels = reader.decode().ok()?.thumbnail(1600, 1600).into_rgba8();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let _ = format;
    Some(std::sync::Arc::new(RenderImage::new([image::Frame::new(
        pixels,
    )])))
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FeedImageKey {
    url: String,
    allow_cache: bool,
    generation: u64,
}

impl FeedImageKey {
    fn new(url: &str, private_note: bool, generation: u64) -> Self {
        Self {
            url: url.to_owned(),
            allow_cache: !private_note,
            generation: if private_note { generation } else { 0 },
        }
    }
}

struct FeedImage;

impl Asset for FeedImage {
    type Source = FeedImageKey;
    type Output = Option<std::sync::Arc<RenderImage>>;

    fn load(
        key: FeedImageKey,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.background_executor().spawn(async move {
            let url = key.url;
            if key.allow_cache
                && let Some(bytes) = cache().read_image(&url)
                && let Some(image) = decode_image_bytes(&bytes)
            {
                return Some(image);
            }
            let response = http_get(
                &url,
                "image/avif,image/webp,image/png,image/jpeg,image/gif,image/*;q=0.8",
                None,
                None,
                MAX_IMAGE_BYTES,
            )
            .ok()?;
            if !(200..300).contains(&response.status) {
                return None;
            }
            if let Some(content_type) = response.content_type.as_deref() {
                let content_type = content_type.to_ascii_lowercase();
                if content_type.starts_with("text/")
                    || content_type.contains("html")
                    || content_type.contains("svg")
                {
                    return None;
                }
            }
            let image = decode_image_bytes(&response.body)?;
            if key.allow_cache {
                let extension = response
                    .content_type
                    .as_deref()
                    .and_then(|value| value.split(';').next())
                    .and_then(|value| value.trim().split('/').nth(1))
                    .filter(|value| value.chars().all(|ch| ch.is_ascii_alphanumeric()))
                    .unwrap_or("img");
                cache().write_image(&url, &response.body, extension);
            }
            Some(image)
        })
    }
}

#[derive(Default)]
pub struct FeedUiState {
    pub feed: Option<Feed>,
    pub fetched_at: Option<i64>,
    pub loading: bool,
    pub error: Option<String>,
    pub from_cache: bool,
    pub last_attempt: Option<Instant>,
    pub request: u64,
}

pub struct ReaderState {
    site_url: String,
    source_url: Option<String>,
    web_page: bool,
    pub fallback: Article,
    pub feed_title: String,
    pub feed_icon: Option<String>,
    pub article: Option<Article>,
    pub loading: bool,
    pub error: Option<String>,
    pub scroll: ScrollHandle,
    pub seq: u64,
}

#[derive(Default)]
struct WebPageState {
    article: Option<Article>,
    loading: bool,
    error: Option<String>,
}

pub struct FeedStore {
    pub states: HashMap<String, FeedUiState>,
    pages: HashMap<String, WebPageState>,
    skip_probe: HashSet<String>,
    pub reader: Option<ReaderState>,
    pub reader_seq: u64,
    pub scope: u64,
    pub generation: u64,
}

impl FeedStore {
    pub fn new() -> Self {
        Self {
            states: HashMap::new(),
            pages: HashMap::new(),
            skip_probe: HashSet::new(),
            reader: None,
            reader_seq: 0,
            scope: 0,
            generation: 0,
        }
    }

    pub fn clear_memory(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.states.clear();
        self.pages.clear();
        self.skip_probe.clear();
        self.reader = None;
        self.reader_seq = self.reader_seq.wrapping_add(1);
        self.scope = self.scope.wrapping_add(1);
    }
}

fn domain_of(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_default()
}

fn icon_for(site: Option<&str>, fallback_url: &str) -> Option<String> {
    if let Some(site) = site
        && let Some(url) = core_feed::validate_public_url(site)
    {
        return Some(format!(
            "{}/favicon.ico",
            url.origin().ascii_serialization()
        ));
    }
    if let Some(url) = core_feed::validate_public_url(fallback_url) {
        return Some(format!(
            "{}/favicon.ico",
            url.origin().ascii_serialization()
        ));
    }
    None
}

impl Notebook {
    fn draft_private(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.original.hidden)
    }

    pub fn prepare_note_feeds(&mut self, cx: &mut Cx) {
        self.feed.scope = self.feed.scope.wrapping_add(1);
        self.feed.pages.clear();
        self.feed.skip_probe.clear();
        self.feed.reader = None;
        if let Some(draft) = self.draft.as_ref() {
            for (_, _, link) in draft.body.read(cx).links() {
                if let NoteLink::Web { url, .. } = link {
                    self.feed.skip_probe.insert(url.to_string());
                }
            }
        }
        self.sync_note_feeds(cx);
    }

    pub fn sync_note_feeds(&mut self, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let editor = draft.body.read(cx);
        let hidden = hidden_blocks(&editor.doc.blocks);
        let private = draft.original.hidden;
        let mut feeds = HashSet::new();
        let mut pages = Vec::new();
        for (block, run, link) in editor.links() {
            match &link {
                NoteLink::Feed { url, .. } => {
                    feeds.insert(url.to_string());
                }
                NoteLink::Web { url, .. } if PreviewSource::for_url(url).is_none() => {
                    if hidden[block].is_some() || editor.link_is_compact(block, run, &link) {
                        continue;
                    }
                    if let Some(canonical) = core_feed::normalize_feed_url(url.as_str()) {
                        let detect_feed =
                            !draft.read_only && !self.feed.skip_probe.contains(url.as_str());
                        pages.push((canonical, detect_feed));
                    }
                }
                _ => {}
            }
        }
        for url in feeds {
            self.ensure_feed_loaded(&url, private, cx);
        }
        for (url, detect_feed) in pages {
            self.load_web_page(&url, detect_feed, false, cx);
        }
    }

    fn load_web_page(&mut self, url: &str, detect_feed: bool, force: bool, cx: &mut Cx) {
        if self
            .feed
            .pages
            .get(url)
            .is_some_and(|page| page.loading || !force)
        {
            return;
        }
        let private = self.draft_private();
        let page = self.feed.pages.entry(url.to_owned()).or_default();
        page.loading = true;
        page.error = None;
        self.sync_web_reader(url);

        let scope = self.feed.scope;
        let url = url.to_owned();
        cx.spawn(async move |entity, cx| {
            let request = url.clone();
            let (outcome, stale) = cx
                .background_executor()
                .spawn(async move { load_web_preview(&request, detect_feed, private, force) })
                .await;
            let _ = entity.update(cx, |s, cx| {
                if scope != s.feed.scope {
                    return;
                }
                let Some(page) = s.feed.pages.get_mut(&url) else {
                    return;
                };
                page.loading = false;
                match outcome {
                    Ok(WebPreview::Page(article)) => {
                        page.article = Some(article);
                        page.error = stale.then(|| "stale".into());
                    }
                    Ok(WebPreview::Feed(feed)) => {
                        if !s.upgrade_web_links(&url, feed, cx)
                            && let Some(page) = s.feed.pages.get_mut(&url)
                        {
                            page.error = Some("invalid".into());
                        }
                    }
                    Err(error) => page.error = Some(error),
                }
                s.sync_web_reader(&url);
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_web_reader(&mut self, url: &str) {
        if let Some(reader) = self.feed.reader.as_mut()
            && reader.web_page
            && reader.site_url == url
            && let Some(page) = self.feed.pages.get(url)
        {
            reader.article.clone_from(&page.article);
            reader.error.clone_from(&page.error);
            reader.loading = page.loading;
        }
    }

    fn ensure_feed_loaded(&mut self, url: &str, private: bool, cx: &mut Cx) {
        self.load_feed(url, private, false, cx);
    }

    pub fn refresh_feed(&mut self, url: &str, cx: &mut Cx) {
        let private = self.draft_private();
        self.load_feed(url, private, true, cx);
    }

    fn load_feed(&mut self, url: &str, private: bool, force: bool, cx: &mut Cx) {
        let Some(canonical) = core_feed::normalize_feed_url(url) else {
            let state = self.feed.states.entry(url.to_owned()).or_default();
            state.error = Some("blocked".into());
            return;
        };
        let now = now_ms();
        if let Some(state) = self.feed.states.get(&canonical) {
            if state.loading {
                return;
            }
            if !force {
                if state.feed.is_some()
                    && state
                        .fetched_at
                        .is_some_and(|fetched| now.saturating_sub(fetched) < FEED_TTL_MS)
                {
                    return;
                }
                if state.feed.is_none()
                    && state.error.is_some()
                    && state
                        .last_attempt
                        .is_some_and(|attempt| attempt.elapsed() < Duration::from_secs(20))
                {
                    return;
                }
            }
        }
        let cached = if private {
            None
        } else {
            cache().read_feed(&canonical)
        };
        if let Some(entry) = &cached
            && !force
            && now.saturating_sub(entry.fetched_at) < FEED_TTL_MS
        {
            self.feed.states.insert(
                canonical.clone(),
                FeedUiState {
                    feed: Some(entry.feed.clone()),
                    fetched_at: Some(entry.fetched_at),
                    loading: false,
                    error: None,
                    from_cache: true,
                    last_attempt: None,
                    request: 0,
                },
            );
            return;
        }
        let cached_meta = cached.as_ref().map(|entry| {
            (
                entry.etag.clone(),
                entry.last_modified.clone(),
                entry.feed.clone(),
            )
        });
        let (request, generation) = {
            let state = self.feed.states.entry(canonical.clone()).or_default();
            if state.feed.is_none()
                && let Some(entry) = &cached
            {
                state.feed = Some(entry.feed.clone());
                state.fetched_at = Some(entry.fetched_at);
                state.from_cache = true;
            }
            state.loading = true;
            state.error = None;
            state.last_attempt = Some(Instant::now());
            state.request = state.request.wrapping_add(1);
            (state.request, self.feed.generation)
        };
        let request_url = canonical.clone();
        cx.spawn(async move |entity, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { fetch_feed_task(&request_url, cached_meta, !private) })
                .await;
            let _ = entity.update(cx, |s, cx| {
                s.finish_feed_load(&canonical, request, generation, outcome, cx);
            });
        })
        .detach();
    }

    fn finish_feed_load(
        &mut self,
        url: &str,
        request: u64,
        generation: u64,
        outcome: Result<(Feed, i64, Option<String>, Option<String>), String>,
        cx: &mut Cx,
    ) {
        if generation != self.feed.generation {
            return;
        }
        let Some(state) = self.feed.states.get_mut(url) else {
            return;
        };
        if state.request != request {
            return;
        }
        state.loading = false;
        match outcome {
            Ok((feed, fetched_at, _, _)) => {
                state.feed = Some(feed);
                state.fetched_at = Some(fetched_at);
                state.error = None;
                state.from_cache = false;
            }
            Err(error) => {
                state.error = Some(error);
            }
        }
        cx.notify();
    }

    fn upgrade_web_links(&mut self, canonical: &str, feed: Feed, cx: &mut Cx) -> bool {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return false;
        };
        let editor = draft.body.clone();
        let links = editor.read(cx).links();
        self.feed.states.insert(
            canonical.to_owned(),
            FeedUiState {
                feed: Some(feed),
                fetched_at: Some(now_ms()),
                ..Default::default()
            },
        );
        let mut upgraded = false;
        for (block, run, link) in links {
            if let NoteLink::Web { url, .. } = link
                && core_feed::normalize_feed_url(url.as_str()).as_deref() == Some(canonical)
            {
                upgraded = true;
                editor.update(cx, |editor, cx| {
                    editor.upgrade_link_to_feed(block, run, url.as_str(), canonical, cx);
                });
            }
        }
        upgraded
    }

    fn open_web_reader(&mut self, url: &str, cx: &mut Cx) {
        let Some(canonical) = core_feed::normalize_feed_url(url) else {
            return;
        };
        self.feed.reader_seq = self.feed.reader_seq.wrapping_add(1);
        self.feed.reader = Some(ReaderState {
            site_url: canonical.clone(),
            source_url: Some(url.to_owned()),
            web_page: true,
            fallback: Article::default(),
            feed_title: domain_of(url),
            feed_icon: None,
            article: None,
            loading: false,
            error: None,
            scroll: ScrollHandle::new(),
            seq: self.feed.reader_seq,
        });
        self.sync_web_reader(&canonical);
        cx.notify();
    }

    pub fn open_feed_item(&mut self, feed_url: &str, item_id: &str, cx: &mut Cx) {
        let Some(feed) = self
            .feed
            .states
            .get(feed_url)
            .and_then(|state| state.feed.clone())
        else {
            return;
        };
        let Some(item) = feed.items.iter().find(|item| item.id == item_id).cloned() else {
            return;
        };
        let fallback = core_feed::feed_article(&feed, item_id).unwrap_or_default();
        let feed_icon = feed
            .icon_url
            .clone()
            .or_else(|| icon_for(feed.site_url.as_deref(), feed_url));
        self.feed.reader_seq = self.feed.reader_seq.wrapping_add(1);
        let seq = self.feed.reader_seq;
        self.feed.reader = Some(ReaderState {
            site_url: feed_url.to_owned(),
            source_url: item.url.clone(),
            web_page: false,
            fallback: fallback.clone(),
            feed_title: feed.title.clone(),
            feed_icon,
            article: None,
            loading: true,
            error: None,
            scroll: ScrollHandle::new(),
            seq,
        });
        cx.notify();
        if item.full_content && !fallback.blocks.is_empty() {
            if let Some(reader) = self.feed.reader.as_mut() {
                reader.article = Some(fallback);
                reader.loading = false;
            }
            cx.notify();
            return;
        }
        let private = self.draft_private();
        self.load_reader_article(item.url.clone(), fallback, private, false, seq, cx);
    }

    fn load_reader_article(
        &mut self,
        url: Option<String>,
        fallback: Article,
        private: bool,
        force: bool,
        seq: u64,
        cx: &mut Cx,
    ) {
        let Some(url) = url else {
            if let Some(reader) = self.feed.reader.as_mut() {
                reader.loading = false;
                if fallback.blocks.is_empty() {
                    reader.error = Some("empty".into());
                } else {
                    reader.article = Some(fallback);
                }
            }
            return;
        };
        let cached = if private {
            None
        } else {
            cache().read_article(&url)
        };
        if let Some(entry) = &cached
            && !force
            && now_ms().saturating_sub(entry.fetched_at) < ARTICLE_TTL_MS
        {
            if let Some(reader) = self.feed.reader.as_mut()
                && reader.seq == seq
            {
                reader.loading = false;
                reader.error = None;
                reader.article = Some(entry.article.clone());
            }
            return;
        }
        let cached_meta = cached.as_ref().map(|entry| {
            (
                entry.etag.clone(),
                entry.last_modified.clone(),
                entry.article.clone(),
            )
        });
        if let Some(reader) = self.feed.reader.as_mut()
            && reader.seq == seq
        {
            reader.loading = true;
            reader.error = None;
        }
        let generation = self.feed.generation;
        let fallback_for_task = fallback.clone();
        cx.spawn(async move |entity, cx| {
            let outcome =
                cx.background_executor()
                    .spawn(async move {
                        fetch_article_task(&url, fallback_for_task, cached_meta, !private)
                    })
                    .await;
            let _ = entity.update(cx, |s, cx| {
                s.finish_reader_article(seq, generation, fallback, outcome, cx);
            });
        })
        .detach();
    }

    fn finish_reader_article(
        &mut self,
        seq: u64,
        generation: u64,
        fallback: Article,
        outcome: Result<(Article, i64), String>,
        cx: &mut Cx,
    ) {
        if generation != self.feed.generation {
            return;
        }
        let Some(reader) = self.feed.reader.as_mut() else {
            return;
        };
        if reader.web_page || reader.seq != seq {
            return;
        }
        reader.loading = false;
        match outcome {
            Ok((article, _)) => {
                reader.article = Some(article);
                reader.error = None;
            }
            Err(error) => {
                if !fallback.blocks.is_empty() {
                    reader.article = Some(fallback);
                    reader.error = Some(error);
                } else {
                    reader.error = Some(error);
                }
            }
        }
        cx.notify();
    }

    pub fn close_feed_reader(&mut self, w: &mut Window, cx: &mut Cx) {
        self.feed.reader = None;
        self.feed.reader_seq = self.feed.reader_seq.wrapping_add(1);
        if let Some(draft) = self.draft.as_ref() {
            draft.body.update(cx, |editor, cx| editor.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub fn scroll_feed_reader(&mut self, key: &str) {
        let Some(reader) = &self.feed.reader else {
            return;
        };
        let scroll = &reader.scroll;
        let offset = scroll.offset();
        let max = scroll.max_offset().y.max(px(0.));
        let viewport = scroll.bounds().size.height;
        let step = if matches!(key, "pageup" | "pagedown" | " ") {
            (viewport * 0.85).max(px(120.))
        } else {
            px(120.)
        };
        let y = match key {
            "up" => offset.y - step,
            "down" => offset.y + step,
            "pageup" => offset.y - step,
            "pagedown" | " " => offset.y + step,
            "home" => px(0.),
            "end" => max,
            _ => return,
        }
        .clamp(px(0.), max);
        scroll.set_offset(point(px(0.), y));
    }
}

// ---------------------------------------------------------------------------
// Desktop rendering

fn relative_time(ms: i64, lang: &str) -> String {
    let now = now_ms();
    let seconds = ((now - ms) / 1000).max(0);
    if seconds < 60 {
        return if lang == "en" { "just now" } else { "teraz" }.into();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return if lang == "en" {
            format!("{minutes} min ago")
        } else {
            format!("{minutes} min temu")
        };
    }
    let hours = minutes / 60;
    if hours < 24 {
        return if lang == "en" {
            format!("{hours} h ago")
        } else {
            format!("{hours} godz. temu")
        };
    }
    let days = hours / 24;
    if days < 7 {
        return if lang == "en" {
            format!("{days} d ago")
        } else if days == 1 {
            "wczoraj".into()
        } else {
            format!("{days} dni temu")
        };
    }
    format_date(ms, lang)
}

fn format_date(ms: i64, lang: &str) -> String {
    let Some(date) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    let pl = [
        "stycznia",
        "lutego",
        "marca",
        "kwietnia",
        "maja",
        "czerwca",
        "lipca",
        "sierpnia",
        "września",
        "października",
        "listopada",
        "grudnia",
    ];
    let en = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = date.month0() as usize;
    if lang == "en" {
        format!("{} {}, {}", en[month], date.day(), date.year())
    } else {
        format!("{} {} {}", date.day(), pl[month], date.year())
    }
}

fn feed_image(
    url: &str,
    height: Pixels,
    radius: Pixels,
    fit: ObjectFit,
    private_note: bool,
    generation: u64,
    w: &mut Window,
    cx: &mut Cx,
    c: Colors,
) -> Div {
    let source = FeedImageKey::new(url, private_note, generation);
    let image = w.use_asset::<FeedImage>(&source, cx).flatten();
    div()
        .w_full()
        .h(height)
        .flex_none()
        .overflow_hidden()
        .rounded(radius)
        .bg(c.wash)
        .when_some(image, |frame, image| {
            frame.child(img(image).size_full().object_fit(fit))
        })
}

fn feed_icon_view(
    icon_url: Option<&str>,
    fallback_url: &str,
    fallback_icon: I,
    size: f32,
    w: &mut Window,
    cx: &mut Cx,
    c: Colors,
) -> Div {
    let source = icon_url
        .map(str::to_owned)
        .or_else(|| icon_for(None, fallback_url));
    let loaded = source
        .as_ref()
        .and_then(|url| w.use_asset::<crate::note_links::Favicon>(url, cx).flatten());
    let has_image = loaded.is_some();
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(size * 0.28))
        .bg(c.peach)
        .when_some(loaded, |frame, image| {
            frame.child(img(image).size_full().object_fit(ObjectFit::Cover))
        })
        .when(!has_image, |frame| {
            frame.child(
                crate::ui::icon(fallback_icon)
                    .size(px(size * 0.5))
                    .text_color(c.red),
            )
        })
}

fn feed_item_meta(item: &FeedItem, lang: &str, c: Colors) -> Div {
    let author = item
        .author
        .as_deref()
        .map(str::trim)
        .filter(|author| !author.is_empty())
        .map(str::to_owned);
    let date = item
        .published
        .map(|published| relative_time(published, lang));
    let mut meta = row()
        .gap(px(5.))
        .min_w_0()
        .text_size(px(11.5))
        .text_color(c.dim);
    if let Some(author) = &author {
        meta = meta.child(div().truncate().child(author.clone()));
    }
    if let Some(date) = date {
        if author.is_some() {
            meta = meta.child("·");
        }
        meta = meta.child(div().flex_none().child(date));
    }
    meta
}

fn styled_spans(spans: &[Span], c: Colors) -> StyledText {
    let mut plain = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = plain.len();
        plain.push_str(&span.text);
        let end = plain.len();
        if start == end {
            continue;
        }
        let mut style = HighlightStyle::default();
        if span.bold {
            style.font_weight = Some(FontWeight::BOLD);
        }
        if span.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if span.code {
            style.background_color = Some(c.wash.into());
            style.color = Some(c.red.into());
        }
        if span.href.is_some() {
            style.color = Some(c.red.into());
            style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(c.red.into()),
                wavy: false,
            });
        }
        if style != HighlightStyle::default() {
            highlights.push((start..end, style));
        }
    }
    StyledText::new(plain).with_highlights(highlights)
}

impl Notebook {
    pub fn web_article_card(
        &self,
        editor: &Entity<RichEditor>,
        (block, run): (usize, usize),
        link: &NoteLink,
        url: &str,
        can_collapse: bool,
        cx: &mut Cx,
    ) -> Option<Stateful<Div>> {
        let canonical = core_feed::normalize_feed_url(url)?;
        let c = self.colors();
        let page = self.feed.pages.get(&canonical);
        let article = page.and_then(|page| page.article.as_ref());
        let loading = page.is_none_or(|page| page.loading);
        let open = link.clone();
        let mut actions = row().gap_1().flex_none().child(
            tip_btn_plain(
                cx,
                "web-article-original",
                icon(I::ExternalLink).size(px(15.)),
                self.t("Otwórz w przeglądarce", "Open in browser"),
                move |s, w, cx| s.follow_note_link(&open, w, cx),
            )
            .size(px(30.))
            .px_0()
            .text_color(c.dim)
            .hover(|d| d.bg(c.wash)),
        );
        if can_collapse {
            let editor = editor.clone();
            let link = link.clone();
            actions = actions.child(
                tip_btn_plain(
                    cx,
                    "web-article-collapse",
                    icon(I::Minimize2).size(px(15.)),
                    self.t("Zwiń do chipa", "Collapse to chip"),
                    move |_, _, cx| {
                        editor.update(cx, |ed, cx| ed.toggle_link_preview(block, run, &link, cx));
                    },
                )
                .size(px(30.))
                .px_0()
                .text_color(c.dim)
                .hover(|d| d.bg(c.wash)),
            );
        }
        let title = article.map_or_else(|| link.label(), |article| article.title.clone());
        let mut card = col()
            .id(SharedString::from(format!("web-article-{block}-{run}")))
            .w_full()
            .max_w(px(560.))
            .mt(px(7.))
            .mb(px(6.))
            .p(px(12.))
            .gap(px(8.))
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        row()
                            .size(px(32.))
                            .flex_none()
                            .justify_center()
                            .rounded(px(9.))
                            .bg(c.peach)
                            .child(icon(I::Newspaper).size(px(16.)).text_color(c.red)),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(c.dim)
                                    .child(domain_of(url)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            ),
                    )
                    .child(actions),
            );
        if let Some(article) = article {
            let url = url.to_owned();
            card = card
                .when(!article.excerpt.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .line_clamp(3)
                            .child(article.excerpt.clone()),
                    )
                })
                .child(
                    btn_plain(
                        cx,
                        "web-article-read",
                        self.t("Otwórz czytnik", "Open reader"),
                        move |s, _, cx| s.open_web_reader(&url, cx),
                    )
                    .self_start()
                    .text_color(c.red)
                    .hover(|d| d.bg(c.wash)),
                );
        } else {
            card = card.child(
                div()
                    .text_size(px(13.))
                    .text_color(c.dim)
                    .child(if loading {
                        self.t("Wczytywanie podglądu…", "Loading preview…")
                    } else {
                        self.t(
                            "Podgląd czytnika jest niedostępny.",
                            "Reader preview is unavailable.",
                        )
                    }),
            );
            if !loading {
                card = card.child(
                    btn_plain(
                        cx,
                        "web-article-retry",
                        self.t("Spróbuj ponownie", "Try again"),
                        move |s, _, cx| {
                            s.load_web_page(&canonical, false, true, cx);
                            cx.notify();
                        },
                    )
                    .self_start()
                    .text_color(c.dim)
                    .hover(|d| d.bg(c.wash)),
                );
            }
        }
        Some(card)
    }

    pub fn feed_widget(
        &self,
        editor: &Entity<RichEditor>,
        (block, run): (usize, usize),
        link: &NoteLink,
        url: &str,
        can_collapse: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let lang = self.db.settings.language.clone();
        let state = self.feed.states.get(url);
        let feed = state.and_then(|state| state.feed.as_ref());
        let loading = state.is_some_and(|state| state.loading);
        let error = state.and_then(|state| state.error.clone());
        let fetched_at = state.and_then(|state| state.fetched_at);
        let title = feed
            .map(|feed| feed.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| domain_of(url));
        let subtitle_domain = feed
            .and_then(|feed| feed.site_url.as_deref())
            .map(domain_of)
            .filter(|domain| !domain.is_empty())
            .unwrap_or_else(|| domain_of(url));
        let icon_url = feed
            .and_then(|feed| feed.icon_url.clone())
            .or_else(|| feed.and_then(|feed| icon_for(feed.site_url.as_deref(), url)));
        let icon_source = icon_url.clone();
        let private_note = self.draft_private();
        let generation = self.feed.generation;
        let id_prefix = format!("{block}-{run}");

        let open_url = feed
            .and_then(|feed| feed.site_url.clone())
            .unwrap_or_else(|| url.to_owned());
        let refresh_url = url.to_owned();
        let collapse_editor = editor.clone();
        let expected = link.clone();

        let mut actions = row().gap_1().flex_none().child(
            tip_btn_plain(
                cx,
                SharedString::from(format!("feed-refresh-{block}-{run}")),
                icon(I::RefreshCw).size(px(14.)),
                self.t("Odśwież kanał", "Refresh feed"),
                move |s, _, cx| s.refresh_feed(&refresh_url, cx),
            )
            .size(px(28.))
            .px_0()
            .text_color(c.dim)
            .hover(|d| d.bg(c.wash)),
        );
        actions = actions.child(
            tip_btn_plain(
                cx,
                SharedString::from(format!("feed-open-{block}-{run}")),
                icon(I::ExternalLink).size(px(14.)),
                self.t("Otwórz stronę źródła", "Open source page"),
                move |_, _, cx| cx.open_url(&open_url),
            )
            .size(px(28.))
            .px_0()
            .text_color(c.dim)
            .hover(|d| d.bg(c.wash)),
        );
        if can_collapse {
            actions = actions.child(
                tip_btn_plain(
                    cx,
                    SharedString::from(format!("feed-collapse-{block}-{run}")),
                    icon(I::Minimize2).size(px(14.)),
                    self.t("Zwiń do chipa", "Collapse to chip"),
                    move |_, _, cx| {
                        collapse_editor.update(cx, |ed, cx| {
                            ed.toggle_link_preview(block, run, &expected, cx);
                        });
                    },
                )
                .size(px(28.))
                .px_0()
                .text_color(c.dim)
                .hover(|d| d.bg(c.wash)),
            );
        }

        let mut card = col()
            .id(SharedString::from(format!("feed-preview-{block}-{run}")))
            .w_full()
            .max_w(px(460.))
            .mt(px(7.))
            .mb(px(6.))
            .p(px(12.))
            .gap(px(10.))
            .rounded(px(16.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap(px(10.))
                    .items_center()
                    .child(feed_icon_view(
                        icon_source.as_deref(),
                        url,
                        I::Rss,
                        32.,
                        w,
                        cx,
                        c,
                    ))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(c.dim)
                                    .child(subtitle_domain),
                            ),
                    )
                    .child(actions),
            );

        if let Some(feed) = feed {
            let items: Vec<&FeedItem> = feed.items.iter().take(5).collect();
            if let Some((first, rest)) = items.split_first() {
                card = card.child(self.feed_featured_item(
                    &id_prefix,
                    url,
                    first,
                    private_note,
                    generation,
                    w,
                    cx,
                ));
                for (index, item) in rest.iter().enumerate() {
                    card =
                        card.child(div().w_full().h(px(1.)).bg(c.line))
                            .child(self.feed_list_item(
                                &id_prefix,
                                url,
                                index + 1,
                                item,
                                &lang,
                                private_note,
                                generation,
                                w,
                                cx,
                            ));
                }
            }
            if loading || error.is_some() || fetched_at.is_some() {
                let status = if loading {
                    self.t("Odświeżanie…", "Refreshing…").to_owned()
                } else if error.is_some() {
                    format!(
                        "{} · {}",
                        self.t("Offline", "Offline"),
                        fetched_at
                            .map(|fetched| relative_time(fetched, &lang))
                            .unwrap_or_default()
                    )
                } else {
                    fetched_at
                        .map(|fetched| {
                            format!(
                                "{} {}",
                                self.t("Zaktualizowano", "Updated"),
                                relative_time(fetched, &lang)
                            )
                        })
                        .unwrap_or_default()
                };
                if !status.is_empty() {
                    card = card.child(div().text_size(px(11.)).text_color(c.dim).child(status));
                }
            }
        } else if loading {
            card = card
                .child(div().w_full().h(px(128.)).rounded(px(11.)).bg(c.wash))
                .child(div().h(px(12.)).w(px(250.)).rounded(px(6.)).bg(c.wash))
                .child(div().h(px(10.)).w(px(190.)).rounded(px(5.)).bg(c.wash))
                .child(
                    row()
                        .gap(px(10.))
                        .items_center()
                        .child(div().size(px(44.)).rounded(px(9.)).bg(c.wash))
                        .child(
                            col()
                                .flex_1()
                                .gap(px(6.))
                                .child(div().h(px(10.)).w_full().rounded(px(5.)).bg(c.wash))
                                .child(div().h(px(10.)).w(px(150.)).rounded(px(5.)).bg(c.wash)),
                        ),
                );
        } else if let Some(error) = error {
            let retry_url = url.to_owned();
            let message = match error.as_str() {
                "blocked" => self.t(
                    "Ten adres jest niedostępny dla lokalnego czytnika.",
                    "This address is not available to the local reader.",
                ),
                "timeout" => self.t("Kanał nie odpowiedział na czas.", "The feed timed out."),
                "http" => self.t("Kanał zwrócił błąd.", "The feed returned an error."),
                _ => self.t("Nie udało się wczytać kanału.", "Could not load this feed."),
            };
            card = card.child(
                col()
                    .gap(px(8.))
                    .items_start()
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .text_color(c.dim)
                            .child(message),
                    )
                    .child(
                        btn_plain(
                            cx,
                            SharedString::from(format!("feed-retry-{block}-{run}")),
                            self.t("Spróbuj ponownie", "Try again"),
                            move |s, _, cx| s.refresh_feed(&retry_url, cx),
                        )
                        .px_0()
                        .h(px(24.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.red),
                    ),
            );
        }
        card
    }

    fn feed_featured_item(
        &self,
        id_prefix: &str,
        feed_url: &str,
        item: &FeedItem,
        private_note: bool,
        generation: u64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let lang = self.db.settings.language.clone();
        let feed_url = feed_url.to_owned();
        let item_id = item.id.clone();
        let mut card = col()
            .id(SharedString::from(format!("feed-featured-{id_prefix}")))
            .w_full()
            .gap(px(7.))
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, _, cx| {
                s.open_feed_item(&feed_url, &item_id, cx);
            }));
        if let Some(image) = item.image_url.as_deref() {
            card = card.child(feed_image(
                image,
                px(172.),
                px(10.),
                ObjectFit::Cover,
                private_note,
                generation,
                w,
                cx,
                c,
            ));
        }
        card = card
            .child(
                div()
                    .text_size(px(15.5))
                    .line_height(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .child(item.title.clone()),
            )
            .when(!item.summary.is_empty(), |card| {
                card.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(c.dim)
                        .line_clamp(2)
                        .child(item.summary.clone()),
                )
            })
            .child(feed_item_meta(item, &lang, c));
        card
    }

    #[allow(clippy::too_many_arguments)]
    fn feed_list_item(
        &self,
        id_prefix: &str,
        feed_url: &str,
        index: usize,
        item: &FeedItem,
        lang: &str,
        private_note: bool,
        generation: u64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let feed_url = feed_url.to_owned();
        let item_id = item.id.clone();
        let mut row_item = row()
            .id(SharedString::from(format!("feed-row-{id_prefix}-{index}")))
            .w_full()
            .items_start()
            .gap(px(10.))
            .py(px(2.))
            .px(px(2.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|row| row.bg(c.wash))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.open_feed_item(&feed_url, &item_id, cx);
            }))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(item.title.clone()),
                    )
                    .child(feed_item_meta(item, lang, c)),
            );
        if let Some(image) = item.image_url.as_deref() {
            row_item = row_item.child(
                div()
                    .w(px(58.))
                    .h(px(58.))
                    .flex_none()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(c.wash)
                    .child({
                        let source = FeedImageKey::new(image, private_note, generation);
                        let loaded = w.use_asset::<FeedImage>(&source, cx).flatten();
                        match loaded {
                            Some(image) => img(image)
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element(),
                            None => div().size_full().into_any_element(),
                        }
                    }),
            );
        }
        row_item
    }

    pub fn feed_reader_view(&self, w: &mut Window, cx: &mut Cx) -> Div {
        let c = self.colors();
        let lang = self.db.settings.language.clone();
        let private_note = self.draft_private();
        let generation = self.feed.generation;
        let Some(reader) = &self.feed.reader else {
            return div();
        };
        let article = reader.article.as_ref();
        let title = article
            .map(|article| article.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| reader.feed_title.clone());
        let open_source = if reader.web_page {
            reader.source_url.clone()
        } else {
            article
                .and_then(|article| article.url.clone())
                .or_else(|| reader.source_url.clone())
        };
        let site_title = if reader.web_page {
            article
                .and_then(|article| article.site_name.as_deref())
                .unwrap_or(&reader.feed_title)
        } else {
            &reader.feed_title
        };

        let toolbar = row()
            .w_full()
            .h(px(56.))
            .flex_none()
            .px(px(18.))
            .gap(px(10.))
            .border_b_1()
            .border_color(c.line)
            .bg(c.paper)
            .child(
                tip_btn_plain(
                    cx,
                    "feed-reader-back",
                    row()
                        .gap(px(4.))
                        .child(icon(I::ArrowLeft).size(px(17.)))
                        .child(div().text_size(px(14.)).child(self.t("Wróć", "Back"))),
                    self.t("Wróć do notatki", "Back to note"),
                    |s, w, cx| s.close_feed_reader(w, cx),
                )
                .px(px(8.))
                .text_color(c.dim)
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            )
            .child(feed_icon_view(
                reader.feed_icon.as_deref(),
                &reader.site_url,
                if reader.web_page {
                    I::Newspaper
                } else {
                    I::Rss
                },
                26.,
                w,
                cx,
                c,
            ))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(site_title.to_owned()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(c.dim)
                            .child(title),
                    ),
            )
            .when_some(open_source.clone(), |bar, url| {
                bar.child(
                    tip_btn_plain(
                        cx,
                        "feed-reader-open",
                        icon(I::ExternalLink).size(px(16.)),
                        self.t("Otwórz na stronie źródła", "Open original page"),
                        move |_, _, cx| cx.open_url(&url),
                    )
                    .size(px(32.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|b| b.bg(c.wash).text_color(c.ink)),
                )
            })
            .when(open_source.is_some() && !reader.loading, |bar| {
                bar.child(
                    tip_btn_plain(
                        cx,
                        "feed-reader-refresh",
                        icon(I::RefreshCw).size(px(16.)),
                        self.t("Odśwież artykuł", "Refresh article"),
                        |s, _, cx| s.refresh_reader_force(cx),
                    )
                    .size(px(32.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|b| b.bg(c.wash).text_color(c.ink)),
                )
            });

        let mut body = col().w_full().items_center().px(px(28.)).py(px(34.));
        if let Some(article) = article {
            let mut column = col()
                .w_full()
                .max_w(px(682.))
                .gap(px(18.))
                .text_color(c.ink);
            if reader.error.is_some() {
                column = column.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(c.wash)
                        .text_size(px(12.5))
                        .text_color(c.dim)
                        .child(if reader.web_page {
                            self.t(
                                "Nie udało się odświeżyć artykułu. Pokazano zapisaną kopię.",
                                "Could not refresh the article. Showing the saved copy.",
                            )
                        } else {
                            self.t(
                                "Nie udało się odświeżyć artykułu — pokazano treść z kanału.",
                                "Could not refresh the article — showing content from the feed.",
                            )
                        }),
                );
            }
            if let Some(hero) = article.hero_image.as_deref() {
                column = column.child(feed_image(
                    hero,
                    px(340.),
                    px(18.),
                    ObjectFit::Cover,
                    private_note,
                    generation,
                    w,
                    cx,
                    c,
                ));
            }
            if let Some(site) = article.site_name.as_deref().filter(|site| !site.is_empty()) {
                column = column.child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.red)
                        .child(site.to_owned()),
                );
            }
            column = column.child(
                div()
                    .text_size(px(34.))
                    .line_height(px(40.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(c.ink)
                    .child(article.title.clone()),
            );
            let mut details = Vec::new();
            if let Some(byline) = article
                .byline
                .as_deref()
                .filter(|byline| !byline.is_empty())
            {
                details.push(byline.to_owned());
            }
            if let Some(published) = article.published {
                details.push(format_date(published, &lang));
            }
            if !details.is_empty() {
                column = column.child(
                    div()
                        .text_size(px(13.5))
                        .text_color(c.dim)
                        .child(details.join(" · ")),
                );
            }
            column = column.child(div().w_full().h(px(1.)).bg(c.line));
            let hero = article.hero_image.as_deref();
            let mut skipped_hero = false;
            for block in &article.blocks {
                let element = match block {
                    ArticleBlock::Paragraph { spans } => div()
                        .w_full()
                        .text_size(px(17.))
                        .line_height(px(29.))
                        .child(styled_spans(spans, c))
                        .into_any_element(),
                    ArticleBlock::Heading { level, spans } => {
                        let size = match level {
                            1 => px(26.),
                            2 => px(23.),
                            3 => px(20.),
                            _ => px(18.),
                        };
                        div()
                            .w_full()
                            .mt(px(6.))
                            .text_size(size)
                            .line_height(px(34.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(c.ink)
                            .child(styled_spans(spans, c))
                            .into_any_element()
                    }
                    ArticleBlock::Quote { spans } => row()
                        .w_full()
                        .items_start()
                        .gap(px(12.))
                        .child(div().w(px(2.)).self_stretch().rounded_full().bg(c.red))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(16.5))
                                .line_height(px(27.))
                                .text_color(c.dim)
                                .child(styled_spans(spans, c)),
                        )
                        .into_any_element(),
                    ArticleBlock::List { ordered, items } => {
                        let mut list = col().w_full().gap(px(8.));
                        for (index, item) in items.iter().enumerate() {
                            let marker = if *ordered {
                                format!("{}.", index + 1)
                            } else {
                                "•".to_owned()
                            };
                            list = list.child(
                                row()
                                    .w_full()
                                    .items_start()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .w(px(22.))
                                            .flex_none()
                                            .text_size(px(15.5))
                                            .line_height(px(27.))
                                            .text_color(c.dim)
                                            .child(marker),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(16.5))
                                            .line_height(px(27.))
                                            .child(styled_spans(item, c)),
                                    ),
                            );
                        }
                        list.into_any_element()
                    }
                    ArticleBlock::Code { text } => div()
                        .w_full()
                        .p(px(14.))
                        .rounded(px(10.))
                        .bg(c.wash)
                        .font_family("monospace")
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .child(text.clone())
                        .into_any_element(),
                    ArticleBlock::Image {
                        url,
                        alt,
                        caption,
                        width,
                        height,
                    } => {
                        if !skipped_hero && hero == Some(url.as_str()) {
                            skipped_hero = true;
                            continue;
                        }
                        let ratio = match (width, height) {
                            (Some(width), Some(height)) if *width > 0 && *height > 0 => {
                                *width as f32 / *height as f32
                            }
                            _ => 16. / 9.,
                        };
                        let image_height = (660. / ratio).clamp(170., 540.);
                        let mut figure = col().w_full().gap(px(7.)).child(feed_image(
                            url,
                            px(image_height),
                            px(14.),
                            ObjectFit::Contain,
                            private_note,
                            generation,
                            w,
                            cx,
                            c,
                        ));
                        let caption = if caption.is_empty() { alt } else { caption };
                        if !caption.trim().is_empty() {
                            figure = figure.child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(px(18.))
                                    .text_color(c.dim)
                                    .child(caption.clone()),
                            );
                        }
                        figure.into_any_element()
                    }
                    ArticleBlock::Divider => div()
                        .w_full()
                        .h(px(1.))
                        .my(px(4.))
                        .bg(c.line)
                        .into_any_element(),
                };
                column = column.child(element);
            }
            if let Some(url) = article.url.clone() {
                column = column.child(
                    row()
                        .w_full()
                        .pt(px(10.))
                        .border_t_1()
                        .border_color(c.line)
                        .child(
                            tip_btn_plain(
                                cx,
                                "feed-reader-footer-open",
                                row()
                                    .gap(px(6.))
                                    .child(icon(I::ExternalLink).size(px(14.)))
                                    .child(div().text_size(px(13.)).child(
                                        self.t("Otwórz na stronie źródła", "Open original page"),
                                    )),
                                self.t("Otwórz na stronie źródła", "Open original page"),
                                move |_, _, cx| cx.open_url(&url),
                            )
                            .px(px(2.))
                            .text_color(c.red),
                        ),
                );
            }
            body = body.child(column);
        } else if reader.loading {
            body = body.child(
                col()
                    .w_full()
                    .max_w(px(682.))
                    .gap(px(14.))
                    .child(div().h(px(14.)).w(px(110.)).rounded(px(7.)).bg(c.wash))
                    .child(div().h(px(34.)).w_full().rounded(px(9.)).bg(c.wash))
                    .child(div().h(px(34.)).w(px(420.)).rounded(px(9.)).bg(c.wash))
                    .child(div().w_full().h(px(300.)).rounded(px(18.)).bg(c.wash))
                    .child(div().h(px(12.)).w_full().rounded(px(6.)).bg(c.wash))
                    .child(div().h(px(12.)).w_full().rounded(px(6.)).bg(c.wash))
                    .child(div().h(px(12.)).w(px(360.)).rounded(px(6.)).bg(c.wash)),
            );
        } else {
            let source = open_source.clone();
            body = body.child(
                col()
                    .max_w(px(420.))
                    .mt(px(70.))
                    .gap(px(14.))
                    .items_center()
                    .child(icon(I::Newspaper).size(px(30.)).text_color(c.dim))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                self.t("Nie udało się wczytać artykułu", "Could not load article"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(20.))
                            .text_color(c.dim)
                            .text_center()
                            .child(match reader.error.as_deref() {
                                Some("blocked") => self.t(
                                    "Ten adres jest niedostępny dla lokalnego czytnika.",
                                    "This address is not available to the local reader.",
                                ),
                                Some("timeout") => self
                                    .t("Strona nie odpowiedziała na czas.", "The page timed out."),
                                Some("empty") => self.t(
                                    "Kanał nie zawiera treści tego artykułu.",
                                    "The feed does not include this article's content.",
                                ),
                                _ => self.t(
                                    "Spróbuj ponownie albo otwórz artykuł w przeglądarce.",
                                    "Try again or open the article in your browser.",
                                ),
                            }),
                    )
                    .when_some(source.clone(), |col, url| {
                        col.child(
                            btn_plain(
                                cx,
                                "feed-reader-error-open",
                                row()
                                    .gap(px(6.))
                                    .child(icon(I::ExternalLink).size(px(15.)))
                                    .child(self.t("Otwórz w przeglądarce", "Open in browser")),
                                move |_, _, cx| cx.open_url(&url),
                            )
                            .text_color(c.red),
                        )
                    })
                    .child(
                        btn_plain(
                            cx,
                            "feed-reader-error-retry",
                            self.t("Spróbuj ponownie", "Try again"),
                            |s, _, cx| s.refresh_reader_force(cx),
                        )
                        .text_color(c.dim),
                    ),
            );
        }

        let scroll = div()
            .id("feed-reader-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&reader.scroll)
            .pb(px(100.))
            .child(body);

        col()
            .size_full()
            .bg(c.paper)
            .text_color(c.ink)
            .font_family(crate::ui::NOTE_FONT)
            .child(toolbar)
            .child(scroll)
    }

    pub fn refresh_reader_force(&mut self, cx: &mut Cx) {
        let Some(reader) = self.feed.reader.as_ref() else {
            return;
        };
        if reader.web_page {
            let url = reader.site_url.clone();
            self.load_web_page(&url, false, true, cx);
            cx.notify();
            return;
        }
        let fallback = reader.fallback.clone();
        let url = reader
            .article
            .as_ref()
            .and_then(|article| article.url.clone())
            .or_else(|| reader.source_url.clone());
        let Some(reader) = self.feed.reader.as_mut() else {
            return;
        };
        self.feed.reader_seq = self.feed.reader_seq.wrapping_add(1);
        let seq = self.feed.reader_seq;
        reader.seq = seq;
        let private = self.draft_private();
        self.load_reader_article(url, fallback, private, true, seq, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{key_for, now_ms, relative_time};

    #[test]
    fn cache_keys_are_stable_and_distinct() {
        assert_eq!(
            key_for("feed", "https://example.com/rss"),
            key_for("feed", "https://example.com/rss")
        );
        assert_ne!(
            key_for("feed", "https://example.com/rss"),
            key_for("article", "https://example.com/rss")
        );
    }

    #[test]
    fn relative_time_handles_recent_dates() {
        let now = now_ms();
        assert_eq!(relative_time(now, "en"), "just now");
        assert!(relative_time(now - 3 * 60 * 1000, "pl").contains("3 min"));
    }
}
