//! Built-in local Gemma 3 1B (abliterated) runtime: prefers `mlx-omarchy` (Apple Silicon GPU via MLX)
//! when installed on the host, with seamless automatic fallback to `llama-server` (GGUF).
//! Includes resumable downloads, SSE streaming with thinking/tool parsing, 5-minute idle
//! standby, and a multi-step agent loop.

use anyhow::{Context, Result, anyhow, ensure};
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const MODEL_FILENAME: &str = "huihui-ai_gemma-3-1b-it-abliterated-Q4_K_M.gguf";
const MODEL_URL: &str = "https://huggingface.co/bartowski/huihui-ai_gemma-3-1b-it-abliterated-GGUF/resolve/main/huihui-ai_gemma-3-1b-it-abliterated-Q4_K_M.gguf";
const MIN_MODEL_BYTES: u64 = 350 * 1024 * 1024;
const MLX_DEFAULT_REPO: &str = "mlx-community/gemma-3-1b-it-abliterated-4bit";
const LLAMA_RELEASE: &str = "b13171";
const LLAMA_RELEASE_BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b13171/";
const IDLE_STANDBY_SECS: u64 = 300; // 5 min idle -> unload weights cleanly to 0 MB RAM
const MAX_TOOL_STEPS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeStatus {
    Off,
    Downloading { progress: u8, detail: String },
    Loading { detail: String },
    Ready { detail: String },
    Standby,
    Error(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryTurn {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ToolCallUi {
    pub id: String,
    pub name: String,
    pub label: String,
    pub summary: String,
    pub running: bool,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub enum AiEvent {
    Status(RuntimeStatus),
    ThinkingDelta {
        turn_id: u64,
        delta: String,
    },
    TextDelta {
        turn_id: u64,
        delta: String,
    },
    ToolStart {
        turn_id: u64,
        call_id: String,
        name: String,
        label: String,
        detail: String,
    },
    ToolDone {
        turn_id: u64,
        call_id: String,
        summary: String,
        ok: bool,
        widgets: Vec<Value>,
        mutated: bool,
    },
    TurnDone {
        turn_id: u64,
    },
    TurnError {
        turn_id: u64,
        error: String,
    },
}

pub enum AiCommand {
    Warmup,
    SendTurn {
        turn_id: u64,
        history: Vec<HistoryTurn>,
        scope_book_id: Option<String>,
        scope_book_name: Option<String>,
        language: String,
        today: String,
        voice_mode: bool,
    },
    Unload,
    Shutdown,
}

pub type ToolExecutor = Arc<
    dyn Fn(String, Value, String, Option<String>, String) -> Result<Value> + Send + Sync + 'static,
>;

#[derive(Clone)]
pub struct AiHandle {
    tx: mpsc::Sender<AiCommand>,
    cancel: Arc<AtomicBool>,
}

impl AiHandle {
    pub fn send(&self, cmd: AiCommand) {
        if matches!(cmd, AiCommand::SendTurn { .. }) {
            self.cancel.store(false, Ordering::SeqCst);
        }
        let _ = self.tx.send(cmd);
    }

    pub fn stop_generation(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

pub fn model_cache_dir() -> PathBuf {
    if let Ok(env) = std::env::var("NOTATNIK_AI_MODEL_DIR")
        && !env.trim().is_empty()
    {
        return PathBuf::from(env);
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Notatnik").join("models").join("gemma-3")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        base.join("notatnik").join("models").join("gemma-3")
    }
}

fn models_parent_dir() -> PathBuf {
    model_cache_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn runtime_dir() -> PathBuf {
    models_parent_dir().join("ai-runtime")
}

fn ocr_runtime_dir() -> PathBuf {
    models_parent_dir().join("ocr-runtime")
}

fn valid_gguf(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() < MIN_MODEL_BYTES {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"GGUF"
}

pub fn installed_model_path() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_AI_MODEL_PATH") {
        let p = PathBuf::from(env);
        if valid_gguf(&p) {
            return Some(p);
        }
    }
    let dir = model_cache_dir();
    let preferred = dir.join(MODEL_FILENAME);
    if valid_gguf(&preferred) {
        return Some(preferred);
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("gguf") && valid_gguf(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn find_llama_server() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_LLAMA_SERVER") {
        let p = PathBuf::from(env);
        if is_executable(&p) {
            return Some(p);
        }
    }
    let name = exe_name();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for c in [dir.join(name), dir.join("bin").join(name)] {
            if is_executable(&c) {
                return Some(c);
            }
        }
    }
    // Reuse the llama-server provisioned by GLM-OCR if present!
    for base in [ocr_runtime_dir(), runtime_dir()] {
        let nix_bin = base.join("llama-cpp").join("bin").join(name);
        if is_executable(&nix_bin) {
            return Some(nix_bin);
        }
        let marker = base.join("binary.txt");
        if let Ok(recorded) = fs::read_to_string(&marker) {
            let p = PathBuf::from(recorded.trim());
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    find_in_path(name)
}

fn release_asset() -> Option<String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let name = match (os, arch) {
        ("linux", "x86_64") => format!("llama-{LLAMA_RELEASE}-bin-ubuntu-x64.tar.gz"),
        ("linux", "aarch64") => format!("llama-{LLAMA_RELEASE}-bin-ubuntu-arm64.tar.gz"),
        ("macos", "x86_64") => format!("llama-{LLAMA_RELEASE}-bin-macos-x64.tar.gz"),
        ("macos", "aarch64") => format!("llama-{LLAMA_RELEASE}-bin-macos-arm64.tar.gz"),
        ("windows", "x86_64") => format!("llama-{LLAMA_RELEASE}-bin-win-cpu-x64.zip"),
        ("windows", "aarch64") => format!("llama-{LLAMA_RELEASE}-bin-win-cpu-arm64.zip"),
        _ => return None,
    };
    Some(name)
}

fn detect_ram_mb() -> (u64, u64) {
    #[cfg(target_os = "linux")]
    {
        let mut total = 0u64;
        let mut avail = 0u64;
        if let Ok(raw) = fs::read_to_string("/proc/meminfo") {
            for line in raw.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    total = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0)
                        / 1024;
                } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                    avail = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0)
                        / 1024;
                }
            }
        }
        (total, avail)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (16384, 8192)
    }
}

fn optimal_threads() -> usize {
    if let Ok(env) = std::env::var("NOTATNIK_AI_THREADS")
        && let Ok(n) = env.trim().parse::<usize>()
    {
        return n.clamp(1, 16);
    }
    #[cfg(target_os = "linux")]
    {
        let mut freqs = Vec::new();
        if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let s = name.to_string_lossy();
                if s.starts_with("cpu") && s[3..].bytes().all(|b| b.is_ascii_digit()) {
                    let freq_path = entry.path().join("cpufreq/cpuinfo_max_freq");
                    if let Ok(raw) = fs::read_to_string(freq_path)
                        && let Ok(val) = raw.trim().parse::<u64>()
                    {
                        freqs.push(val);
                    }
                }
            }
        }
        if let (Some(&hi), Some(&lo)) = (freqs.iter().max(), freqs.iter().min())
            && hi as f64 > lo as f64 * 1.15
        {
            let p_cores = freqs
                .iter()
                .filter(|&&f| f as f64 >= hi as f64 * 0.92)
                .count();
            if p_cores >= 2 {
                return p_cores.clamp(2, 6);
            }
        }
    }
    let count = thread::available_parallelism().map_or(4, |n| n.get());
    (if count >= 4 { count / 2 } else { count }).clamp(2, 6)
}

fn pick_free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn find_file_recursive(dir: &Path, filename: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, filename) {
                return Some(found);
            }
        } else if p.file_name().and_then(|s| s.to_str()) == Some(filename) {
            return Some(p);
        }
    }
    None
}

pub fn http_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .build()
        .new_agent()
}

fn download_resumable(
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u8, u64, u64),
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("gguf")
    ));
    let existing = fs::metadata(&part).map_or(0, |m| m.len());
    let agent = http_agent();
    let mut req = agent.get(url).header("User-Agent", "Notatnik-Gemma3/1.0");
    if existing > 0 {
        req = req.header("Range", &format!("bytes={existing}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(416)) if part.is_file() => {
            fs::rename(&part, dest)?;
            return Ok(());
        }
        Err(e) => return Err(anyhow!("Nie udało się pobrać pliku: {e}")),
    };
    let status = resp.status().as_u16();
    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let (mut out, mut done, total) = if status == 206 {
        (
            OpenOptions::new().create(true).append(true).open(&part)?,
            existing,
            existing + content_len,
        )
    } else {
        (File::create(&part)?, 0, content_len)
    };
    let mut reader = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    loop {
        if cancel.load(Ordering::SeqCst) {
            anyhow::bail!("Pobieranie przerwane.");
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        if last_emit.elapsed() >= Duration::from_millis(220) {
            last_emit = Instant::now();
            let pct = done
                .saturating_mul(100)
                .checked_div(total)
                .map_or(50, |v| v.min(99) as u8);
            on_progress(pct, done, total);
        }
    }
    out.flush()?;
    drop(out);
    fs::rename(&part, dest)?;
    Ok(())
}

fn ensure_llama_server(cancel: &AtomicBool, emit: &impl Fn(RuntimeStatus)) -> Result<PathBuf> {
    if let Some(found) = find_llama_server() {
        return Ok(found);
    }
    let rt = runtime_dir();
    fs::create_dir_all(&rt)?;
    if find_in_path("nix").is_some() {
        emit(RuntimeStatus::Loading {
            detail: "Przygotowywanie lokalnego silnika…".into(),
        });
        let link = rt.join("llama-cpp");
        let mut cmd = Command::new("nix");
        cmd.args([
            "build",
            "--impure",
            "--out-link",
            link.to_string_lossy().as_ref(),
            "--expr",
            "with import <nixpkgs> {}; llama-cpp",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if std::env::var_os("NIX_PATH").is_none() {
            cmd.env("NIX_PATH", "nixpkgs=flake:nixpkgs");
        }
        if let Ok(status) = cmd.status()
            && status.success()
            && let Some(found) = find_llama_server()
        {
            return Ok(found);
        }
        if Path::new("/etc/NIXOS").exists() {
            anyhow::bail!("Nie udało się przygotować silnika llama.cpp przez Nix.");
        }
    }

    let asset =
        release_asset().ok_or_else(|| anyhow!("Brak gotowego silnika dla tej architektury."))?;
    let archive_path = rt.join(&asset);
    if !archive_path.is_file() {
        let url = format!("{LLAMA_RELEASE_BASE}{asset}");
        download_resumable(&url, &archive_path, cancel, |pct, _, _| {
            emit(RuntimeStatus::Downloading {
                progress: pct / 8,
                detail: format!("Pobieranie silnika · {pct}%"),
            });
        })?;
    }
    let dest = rt.join("dist");
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::create_dir_all(&dest)?;
    if asset.ends_with(".zip") {
        let file = File::open(&archive_path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(out_path) = entry.enclosed_name().map(|p| dest.join(p)) else {
                continue;
            };
            if entry.is_dir() {
                fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out_file = File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out_file)?;
            }
        }
    } else {
        let file = File::open(&archive_path)?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut archive = tar::Archive::new(gz);
        archive.unpack(&dest)?;
    }
    let binary = find_file_recursive(&dest, exe_name())
        .ok_or_else(|| anyhow!("Nie znaleziono llama-server w archiwum."))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&binary)?.permissions();
        perms.set_mode(perms.mode() | 0o755);
        fs::set_permissions(&binary, perms)?;
    }
    fs::write(rt.join("binary.txt"), binary.to_string_lossy().as_bytes())?;
    Ok(binary)
}

fn ensure_model(cancel: &AtomicBool, emit: &impl Fn(RuntimeStatus)) -> Result<PathBuf> {
    if let Some(existing) = installed_model_path() {
        return Ok(existing);
    }
    let dest = model_cache_dir().join(MODEL_FILENAME);
    download_resumable(MODEL_URL, &dest, cancel, |pct, done, total| {
        let mb_done = done as f64 / (1024.0 * 1024.0);
        let mb_total = if total > 0 {
            total as f64 / (1024.0 * 1024.0)
        } else {
            769.0
        };
        emit(RuntimeStatus::Downloading {
            progress: pct,
            detail: format!("Pobieranie Gemma 3 1B · {mb_done:.0} / {mb_total:.0} MB"),
        });
    })?;
    ensure!(
        valid_gguf(&dest),
        "Pobrany plik modelu Gemma 3 jest niekompletny."
    );
    Ok(dest)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackendKind {
    Mlx,
    Llama,
}

struct ServerProcess {
    child: Child,
    port: u16,
    model_id: String,
    backend: BackendKind,
    label: String,
    last_activity: Instant,
}

impl ServerProcess {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn find_mlx_omarchy() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_MLX_BIN") {
        let p = PathBuf::from(env.trim());
        if is_executable(&p) {
            return Some(p);
        }
    }
    if let Some(found) = find_in_path("mlx-omarchy") {
        return Some(found);
    }
    let nix_sys = PathBuf::from("/run/current-system/sw/bin/mlx-omarchy");
    if is_executable(&nix_sys) {
        return Some(nix_sys);
    }
    None
}

fn mlx_repo_id() -> String {
    std::env::var("NOTATNIK_MLX_MODEL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| MLX_DEFAULT_REPO.to_owned())
}

fn valid_mlx_model_dir(dir: &Path) -> bool {
    if !dir.join("config.json").is_file() || !dir.join("tokenizer.json").is_file() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut total_weight_bytes = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("safetensors")
            && let Ok(meta) = fs::metadata(&p)
        {
            total_weight_bytes += meta.len();
        }
    }
    total_weight_bytes >= MIN_MODEL_BYTES
}

fn find_existing_mlx_model(repo: &str) -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_MLX_MODEL_PATH") {
        let p = PathBuf::from(env.trim());
        if valid_mlx_model_dir(&p) {
            return Some(p);
        }
    }
    let slug = repo.replace('/', "--");
    let local = models_parent_dir().join("gemma-3-mlx").join(&slug);
    if valid_mlx_model_dir(&local) {
        return Some(local);
    }
    // Reuse existing Hugging Face hub snapshot if user already pulled it via mlx-omarchy.
    if let Some(home) = std::env::var_os("HOME") {
        let snapshots = PathBuf::from(home)
            .join(".cache")
            .join("huggingface")
            .join("hub")
            .join(format!("models--{slug}"))
            .join("snapshots");
        if let Ok(entries) = fs::read_dir(snapshots) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && valid_mlx_model_dir(&p) {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn parse_safetensors_index_files(index_json: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<Value>(index_json) else {
        return Vec::new();
    };
    let Some(map) = val.get("weight_map").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut files = BTreeSet::new();
    for v in map.values() {
        if let Some(name) = v.as_str()
            && name.ends_with(".safetensors")
            && !name.contains('/')
            && !name.contains("..")
        {
            files.insert(name.to_owned());
        }
    }
    files.into_iter().collect()
}

fn ensure_mlx_model(cancel: &AtomicBool, emit: &impl Fn(RuntimeStatus)) -> Result<PathBuf> {
    let repo = mlx_repo_id();
    if let Some(existing) = find_existing_mlx_model(&repo) {
        return Ok(existing);
    }
    let slug = repo.replace('/', "--");
    let dir = models_parent_dir().join("gemma-3-mlx").join(&slug);
    fs::create_dir_all(&dir)?;
    let base_url = format!("https://huggingface.co/{repo}/resolve/main");

    emit(RuntimeStatus::Downloading {
        progress: 1,
        detail: "Pobieranie konfiguracji Gemma 3 1B MLX…".into(),
    });

    // Small required & optional metadata files
    for (name, required) in [
        ("config.json", true),
        ("tokenizer.json", true),
        ("tokenizer_config.json", true),
        ("tokenizer.model", false),
        ("special_tokens_map.json", false),
        ("added_tokens.json", false),
        ("generation_config.json", false),
        ("chat_template.jinja", false),
    ] {
        let dest = dir.join(name);
        if !dest.is_file() {
            let res =
                download_resumable(&format!("{base_url}/{name}"), &dest, cancel, |_, _, _| {});
            if required {
                res?;
            }
        }
    }

    // Discover weight shards from model.safetensors.index.json (or fall back to single file)
    let index_dest = dir.join("model.safetensors.index.json");
    if !index_dest.is_file() {
        let _ = download_resumable(
            &format!("{base_url}/model.safetensors.index.json"),
            &index_dest,
            cancel,
            |_, _, _| {},
        );
    }
    let mut weight_files = fs::read_to_string(&index_dest)
        .ok()
        .map(|s| parse_safetensors_index_files(&s))
        .unwrap_or_default();
    if weight_files.is_empty() {
        weight_files.push("model.safetensors".into());
    }

    let total_shards = weight_files.len().max(1);
    for (idx, shard) in weight_files.iter().enumerate() {
        let dest = dir.join(shard);
        if fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() > 1024 * 1024) {
            continue;
        }
        let url = format!("{base_url}/{shard}");
        download_resumable(&url, &dest, cancel, |pct, done, total| {
            let overall =
                (((idx as u64) * 100 + u64::from(pct)) / total_shards as u64).min(99) as u8;
            let mb_done = done as f64 / (1024.0 * 1024.0);
            let mb_total = if total > 0 {
                total as f64 / (1024.0 * 1024.0)
            } else {
                700.0
            };
            emit(RuntimeStatus::Downloading {
                progress: overall,
                detail: format!("Pobieranie Gemma 3 1B MLX · {mb_done:.0} / {mb_total:.0} MB"),
            });
        })?;
    }

    ensure!(
        valid_mlx_model_dir(&dir),
        "Pobrany model Gemma 3 MLX jest niekompletny."
    );
    Ok(dir)
}

fn spawn_mlx_server(
    mlx_bin: &Path,
    model_dir: &Path,
    cancel: &AtomicBool,
) -> Result<ServerProcess> {
    let port = pick_free_port()?;
    let log_dir = runtime_dir();
    fs::create_dir_all(&log_dir)?;
    let log_path = log_dir.join("gemma3-mlx.log");
    let log_file = File::create(&log_path)?;
    let log_err = log_file.try_clone()?;

    let model_str = model_dir.to_string_lossy().into_owned();
    let mut cmd = Command::new(mlx_bin);
    cmd.args([
        "-m",
        "mlx_lm",
        "server",
        "--model",
        &model_str,
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--prefill-step-size",
        "512",
        "--prompt-cache-size",
        "1",
        "--max-tokens",
        "1024",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::from(log_file))
    .stderr(Stdio::from(log_err));

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                let _ = fs::write("/proc/self/oom_score_adj", b"800");
                Ok(())
            });
        }
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Nie udało się uruchomić {}", mlx_bin.display()))?;

    let deadline = Instant::now() + Duration::from_secs(120);
    let agent = http_agent();
    let health_url = format!("http://127.0.0.1:{port}/health");
    while Instant::now() < deadline {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Przerwano uruchamianie.");
        }
        if let Ok(Some(_)) = child.try_wait() {
            let log_tail = fs::read_to_string(&log_path).unwrap_or_default();
            let snippet = log_tail
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("Nie udało się uruchomić silnika MLX.")
                .chars()
                .take(200)
                .collect::<String>();
            anyhow::bail!("{snippet}");
        }
        if let Ok(resp) = agent.get(&health_url).call()
            && resp.status().as_u16() == 200
        {
            return Ok(ServerProcess {
                child,
                port,
                model_id: model_str,
                backend: BackendKind::Mlx,
                label: "Gemma 3 1B · MLX GPU".into(),
                last_activity: Instant::now(),
            });
        }
        thread::sleep(Duration::from_millis(160));
    }
    let _ = child.kill();
    let _ = child.wait();
    anyhow::bail!("Ładowanie modelu Gemma 3 MLX trwało zbyt długo.");
}

fn spawn_llama_server(
    binary: &Path,
    model: &Path,
    use_gpu: bool,
    cancel: &AtomicBool,
) -> Result<ServerProcess> {
    let port = pick_free_port()?;
    let threads = optimal_threads();
    let log_dir = runtime_dir();
    fs::create_dir_all(&log_dir)?;
    let log_path = log_dir.join("gemma3.log");
    let log_file = File::create(&log_path)?;
    let log_err = log_file.try_clone()?;

    let mut cmd = Command::new(binary);
    cmd.args([
        "-m",
        model.to_string_lossy().as_ref(),
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "-c",
        "8192",
        "-np",
        "1",
        "-t",
        &threads.to_string(),
        "--cache-type-k",
        "q8_0",
        "--cache-type-v",
        "q8_0",
        "--jinja",
        "--verbosity",
        "1",
    ]);
    if use_gpu {
        cmd.args(["-ngl", "99"]);
    } else {
        cmd.args(["-ngl", "0"]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));

    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                // Keep OOM score high so the desktop stays responsive on 8 GB laptops.
                let _ = fs::write("/proc/self/oom_score_adj", b"800");
                Ok(())
            });
        }
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Nie udało się uruchomić {}", binary.display()))?;

    let deadline = Instant::now() + Duration::from_secs(90);
    let agent = http_agent();
    let health_url = format!("http://127.0.0.1:{port}/health");
    while Instant::now() < deadline {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Przerwano uruchamianie.");
        }
        if let Ok(Some(_)) = child.try_wait() {
            let log_tail = fs::read_to_string(&log_path).unwrap_or_default();
            let snippet = log_tail
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("Nie udało się uruchomić silnika Gemma 3.")
                .chars()
                .take(200)
                .collect::<String>();
            anyhow::bail!("{snippet}");
        }
        if let Ok(resp) = agent.get(&health_url).call()
            && resp.status().as_u16() == 200
        {
            let label = if use_gpu {
                "Gemma 3 1B · GPU".into()
            } else {
                format!("Gemma 3 1B · CPU ({threads} rdzeni)")
            };
            return Ok(ServerProcess {
                child,
                port,
                model_id: "gemma-3".into(),
                backend: BackendKind::Llama,
                label,
                last_activity: Instant::now(),
            });
        }
        thread::sleep(Duration::from_millis(160));
    }
    let _ = child.kill();
    let _ = child.wait();
    anyhow::bail!("Ładowanie modelu Gemma 3 trwało zbyt długo.");
}

fn weekday_pl(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "poniedziałek",
        Weekday::Tue => "wtorek",
        Weekday::Wed => "środa",
        Weekday::Thu => "czwartek",
        Weekday::Fri => "piątek",
        Weekday::Sat => "sobota",
        Weekday::Sun => "niedziela",
    }
}

fn weekday_en(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

pub fn build_system_prompt(
    today_str: &str,
    scope_book_name: Option<&str>,
    en: bool,
    voice_mode: bool,
) -> String {
    let today = NaiveDate::parse_from_str(today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| chrono::Local::now().date_naive());
    let mut cal_lines = Vec::new();
    for offset in 0..14i64 {
        let d = today + ChronoDuration::days(offset);
        let wd = if en {
            weekday_en(d.weekday())
        } else {
            weekday_pl(d.weekday())
        };
        let tag = match (offset, en) {
            (0, false) => " (dziś)",
            (1, false) => " (jutro)",
            (0, true) => " (today)",
            (1, true) => " (tomorrow)",
            _ => "",
        };
        cal_lines.push(format!("- {d}: {wd}{tag}"));
    }
    let cal_block = cal_lines.join("\n");

    let voice_rule = match (voice_mode, en) {
        (true, false) => {
            "\n- TRYB GŁOSOWY (Sputnik): Twoja odpowiedź zostanie przeczytana na głos przez syntezator mowy. Odpowiadaj naturalnym, ciepłym, zwięzłym językiem mówionym (1–4 krótkie zdania), bez list punktowanych, nagłówków Markdown, gwiazdek ani linków."
        }
        (true, true) => {
            "\n- VOICE MODE (Sputnik): Your answer will be spoken aloud by TTS. Respond in natural, warm, concise spoken sentences (1-4 short sentences), without Markdown lists, headings, asterisks, or raw links."
        }
        (false, _) => "",
    };

    let tools_guide = if en {
        "\n\nTools — to look up or edit notes, emit ONLY one or more tags in this exact format:\n\
         <tool_call>{\"name\":\"tool_name\",\"arguments\":{...}}</tool_call>\n\
         Available tools:\n\
         - get_calendar_events({from_date, to_date}): check plans/events in YYYY-MM-DD range\n\
         - get_recent_notes({limit?}): list latest notes\n\
         - search_notes({query, limit?}): search notes, voice transcripts, sheets, PDFs\n\
         - read_note({note_id}): read full note text & todos\n\
         - search_pdf({query, note_id?, page?}): search/read PDF pages\n\
         - find_media({query?, kind?}): find 'album'|'pdf'|'audio'|'sheet'\n\
         - list_notebooks({}): list unlocked notebooks\n\
         - present_items({items:[{kind,note_id,media_id?,page?,caption?}]}): attach interactive cards\n\
         - toggle_todo({note_id, item_text, done?}): check/uncheck a todo\n\
         - edit_note({note_id, action:'append'|'replace_text'|'replace_all', text, find?}): edit note\n\
         - create_note({title, content, book_id?, emoji?}): create note\n\
         Example:\n\
         <tool_call>{\"name\":\"get_calendar_events\",\"arguments\":{\"from_date\":\"2026-12-17\",\"to_date\":\"2026-12-17\"}}</tool_call>\n\
         Wait for <tool_response> before answering."
    } else {
        "\n\nNarzędzia — aby sprawdzić lub zmienić notatki, wypisz WYŁĄCZNIE tag(i) w tym formacie:\n\
         <tool_call>{\"name\":\"nazwa_narzedzia\",\"arguments\":{...}}</tool_call>\n\
         Dostępne narzędzia:\n\
         - get_calendar_events({from_date, to_date}): sprawdź kalendarz w zakresie YYYY-MM-DD\n\
         - get_recent_notes({limit?}): ostatnie notatki\n\
         - search_notes({query, limit?}): szukaj w notatkach, głosówkach, kartkach i PDF\n\
         - read_note({note_id}): odczytaj pełną treść notatki i zadania\n\
         - search_pdf({query, note_id?, page?}): szukaj/czytaj strony PDF\n\
         - find_media({query?, kind?}): znajdź 'album'|'pdf'|'audio'|'sheet'\n\
         - list_notebooks({}): lista odblokowanych notatników\n\
         - present_items({items:[{kind,note_id,media_id?,page?,caption?}]}): pokaż interaktywne karty\n\
         - toggle_todo({note_id, item_text, done?}): odznacz/zaznacz zadanie\n\
         - edit_note({note_id, action:'append'|'replace_text'|'replace_all', text, find?}): edytuj notatkę\n\
         - create_note({title, content, book_id?, emoji?}): utwórz notatkę\n\
         Przykład:\n\
         <tool_call>{\"name\":\"get_calendar_events\",\"arguments\":{\"from_date\":\"2026-12-17\",\"to_date\":\"2026-12-17\"}}</tool_call>\n\
         Po wywołaniu poczekaj na <tool_response>."
    };

    if en {
        let scope = scope_book_name.map_or_else(
            || "Scope: all unlocked notebooks.".into(),
            |name| format!("Scope: notebook \"{name}\" only."),
        );
        format!(
            "You are Notatnik's private on-device assistant. Be concise, natural, helpful, and grounded ONLY in tool results.\n\
             {scope}\n\
             Upcoming dates reference:\n{cal_block}\n\n\
             Guidelines:\n\
             - Always call tools to look up notes, calendar dates, PDFs, voice note transcripts, or photo albums before answering. Never invent facts.\n\
             - For schedules/days (e.g. 'Thursday', 'tomorrow'), use `get_calendar_events` with exact YYYY-MM-DD dates from the table above.\n\
             - For recent notes/lectures, use `get_recent_notes` or `search_notes`, then `read_note` if you need full details.\n\
             - For photos, PDFs, recordings, or sheets, use `find_media` or `search_pdf`, then call `present_items` so the user gets interactive cards they can open immediately.\n\
             - When the user asks to check off a todo, edit a note, append items, or create a note, use `toggle_todo`, `edit_note`, or `create_note` and briefly confirm what changed.\n\
             - Format answers cleanly in Markdown (short paragraphs, bullet points, bold highlights). Never expose raw UUIDs or JSON.{voice_rule}{tools_guide}"
        )
    } else {
        let scope = scope_book_name.map_or_else(
            || "Zakres: wszystkie odblokowane notatniki.".into(),
            |name| format!("Zakres: tylko notatnik „{name}”."),
        );
        format!(
            "Jesteś lokalnym, prywatnym asystentem w aplikacji Notatnik. Odpowiadaj po polsku: zwięźle, konkretnie, naturalnie i WYŁĄCZNIE na podstawie wyników narzędzi.\n\
             {scope}\n\
             Kalendarz na najbliższe 14 dni (używaj dokładnych dat YYYY-MM-DD):\n{cal_block}\n\n\
             Zasady pracy:\n\
             - Zawsze najpierw użyj narzędzi, aby sprawdzić notatki, kalendarz, dokumenty PDF, transkrypcje głosówek lub albumy zdjęć. Nigdy nie zmyślaj treści notatek.\n\
             - Pytania o plany i dni tygodnia (np. „czwartek”, „jutro”, „ten tydzień”) sprawdzaj przez `get_calendar_events`.\n\
             - Pytania o ostatnie notatki lub wykłady sprawdzaj przez `get_recent_notes` i `search_notes`, a szczegóły czytaj przez `read_note`.\n\
             - Gdy użytkownik pyta o zdjęcia, albumy, PDF-y, głosówki lub kartki, użyj `find_media` lub `search_pdf`, a znalezione pozycje dołącz narzędziem `present_items`, aby pokazały się jako interaktywne karty do otwarcia.\n\
             - Gdy użytkownik prosi o odznaczenie zadania, dopisanie czegoś, zmianę treści lub utworzenie nowej notatki, użyj `toggle_todo`, `edit_note` albo `create_note` i krótko potwierdź zmianę.\n\
             - Formatuj odpowiedzi czystym Markdownem (krótkie akapity, wypunktowania, pogrubienia). Nie wklejaj surowych UUID ani JSON-a.{voice_rule}{tools_guide}"
        )
    }
}

pub fn human_tool_label(name: &str, args: &Value, en: bool) -> (String, String) {
    let q = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let detail = serde_json::to_string_pretty(args).unwrap_or_default();
    let label = match name {
        "search_notes" => match (q, en) {
            (Some(q), false) => format!("Szukam w notatkach · „{q}”"),
            (Some(q), true) => format!("Searching notes · “{q}”"),
            (None, false) => "Przeszukuję notatki…".into(),
            (None, true) => "Searching notes…".into(),
        },
        "get_calendar_events" => {
            let from = args.get("from_date").and_then(Value::as_str).unwrap_or("");
            if en {
                format!("Checking calendar · {from}")
            } else {
                format!("Sprawdzam kalendarz · {from}")
            }
        }
        "get_recent_notes" => {
            if en {
                "Checking recent notes…".into()
            } else {
                "Przeglądam ostatnie notatki…".into()
            }
        }
        "read_note" => {
            if en {
                "Reading note…".into()
            } else {
                "Czytam treść notatki…".into()
            }
        }
        "search_pdf" => match (q, args.get("page").and_then(Value::as_u64), en) {
            (Some(q), _, false) => format!("Szukam w PDF · „{q}”"),
            (Some(q), _, true) => format!("Searching PDFs · “{q}”"),
            (None, Some(p), false) => format!("Czytam stronę {p} z PDF…"),
            (None, Some(p), true) => format!("Reading PDF page {p}…"),
            _ if en => "Searching PDF documents…".into(),
            _ => "Przeszukuję dokumenty PDF…".into(),
        },
        "find_media" => {
            let kind = args.get("kind").and_then(Value::as_str);
            match (kind, q, en) {
                (Some("album"), Some(q), false) => format!("Szukam zdjęć · „{q}”"),
                (Some("album"), Some(q), true) => format!("Finding photos · “{q}”"),
                (Some("pdf"), Some(q), false) => format!("Szukam dokumentu PDF · „{q}”"),
                (Some("audio"), Some(q), false) => format!("Szukam głosówki · „{q}”"),
                (_, Some(q), false) => format!("Szukam załączników · „{q}”"),
                (_, Some(q), true) => format!("Finding attachments · “{q}”"),
                _ if en => "Finding media…".into(),
                _ => "Szukam multimediów…".into(),
            }
        }
        "list_notebooks" => {
            if en {
                "Listing notebooks…".into()
            } else {
                "Sprawdzam listę notatników…".into()
            }
        }
        "present_items" => {
            if en {
                "Preparing interactive cards…".into()
            } else {
                "Przygotowuję podgląd…".into()
            }
        }
        "toggle_todo" => {
            if en {
                "Updating task…".into()
            } else {
                "Aktualizuję zadanie…".into()
            }
        }
        "edit_note" => {
            if en {
                "Updating note…".into()
            } else {
                "Zapisuję zmiany w notatce…".into()
            }
        }
        "create_note" => {
            if en {
                "Creating note…".into()
            } else {
                "Tworzę nową notatkę…".into()
            }
        }
        other => other.to_owned(),
    };
    (label, detail)
}

#[derive(Default, Debug)]
struct ParsedStep {
    content: String,
    reasoning: String,
    tool_calls: Vec<StreamedToolCall>,
}

#[derive(Clone, Debug)]
struct StreamedToolCall {
    id: String,
    name: String,
    arguments: String,
}

const KNOWN_TOOL_NAMES: &[&str] = &[
    "get_calendar_events",
    "get_recent_notes",
    "search_notes",
    "read_note",
    "search_pdf",
    "find_media",
    "list_notebooks",
    "present_items",
    "toggle_todo",
    "edit_note",
    "create_note",
];

fn parse_tool_call_body(body: &str) -> Option<(String, Value)> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Format 1: JSON `{"name":"...","arguments":{...}}` (or `parameters`)
    if trimmed.starts_with('{') {
        let parsed = serde_json::from_str::<Value>(trimmed)
            .unwrap_or_else(|_| parse_gemma_unquoted_object(trimmed));
        if let Some(name) = parsed
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            let args = parsed
                .get("arguments")
                .or_else(|| parsed.get("parameters"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let args = match args {
                Value::String(s) => serde_json::from_str::<Value>(&s)
                    .unwrap_or_else(|_| parse_gemma_unquoted_object(&s)),
                other => other,
            };
            return Some((name.to_owned(), args));
        }
    }
    // Format 2: `call:fn_name{...}` or `fn_name{...}`
    let rest = trimmed.strip_prefix("call:").unwrap_or(trimmed).trim();
    if let Some(brace) = rest.find('{') {
        let fn_name = rest[..brace].trim().to_owned();
        let raw_args = rest[brace..].trim();
        let json_str = raw_args.replace("<|\"|>", "\"");
        let args = serde_json::from_str::<Value>(&json_str)
            .unwrap_or_else(|_| parse_gemma_unquoted_object(&json_str));
        if !fn_name.is_empty() {
            return Some((fn_name, args));
        }
    }
    None
}

/// Parses `<thought>...</thought>`, `<tool_call>...</tool_call>`, fenced tool JSON,
/// and legacy `<|tool_call>call:name{...}<tool_call|>` blocks emitted by Gemma 3 / Gemma 4.
pub fn parse_gemma_output(raw: &str) -> (String, String, Vec<(String, Value)>) {
    let mut reasoning = String::new();
    let mut text = raw.to_owned();
    let mut calls = Vec::new();

    // Extract thought blocks.
    for (open, close) in [
        ("<|thought|>", "<|/thought|>"),
        ("<|thought>", "<thought|>"),
        ("<thought>", "</thought>"),
    ] {
        while let Some(start) = text.find(open) {
            let after_open = start + open.len();
            if let Some(end_rel) = text[after_open..].find(close) {
                let end = after_open + end_rel;
                if !reasoning.is_empty() {
                    reasoning.push('\n');
                }
                reasoning.push_str(text[after_open..end].trim());
                text.replace_range(start..end + close.len(), "");
            } else {
                break;
            }
        }
    }

    // Extract `<tool_call>...</tool_call>` and `<|tool_call>...<tool_call|>` blocks.
    for (open, close) in [
        ("<tool_call>", "</tool_call>"),
        ("<|tool_call>", "<tool_call|>"),
    ] {
        while let Some(start) = text.find(open) {
            let after = start + open.len();
            let Some(end_rel) = text[after..].find(close) else {
                break;
            };
            let body = text[after..after + end_rel].trim().to_owned();
            text.replace_range(start..after + end_rel + close.len(), "");
            if let Some(parsed) = parse_tool_call_body(&body) {
                calls.push(parsed);
            }
        }
    }

    // Extract fenced ```tool_call ... ``` or ```json {"name":...} ``` if the 1B model used Markdown fences.
    if calls.is_empty() {
        let fence_re =
            regex::Regex::new(r"(?s)```(?:tool_call|json)?\s*\n?(\{[\s\S]*?\})\s*```").unwrap();
        let mut to_strip = Vec::new();
        for caps in fence_re.captures_iter(&text) {
            if let (Some(full), Some(inner)) = (caps.get(0), caps.get(1))
                && let Some((name, args)) = parse_tool_call_body(inner.as_str())
                && KNOWN_TOOL_NAMES.contains(&name.as_str())
            {
                calls.push((name, args));
                to_strip.push(full.range());
            }
        }
        for range in to_strip.into_iter().rev() {
            text.replace_range(range, "");
        }
    }

    // Last resort: bare JSON object `{"name":"...","arguments":{...}}` when the entire reply is a tool call.
    if calls.is_empty() {
        let trimmed = text.trim();
        if trimmed.starts_with('{')
            && trimmed.ends_with('}')
            && let Some((name, args)) = parse_tool_call_body(trimmed)
            && KNOWN_TOOL_NAMES.contains(&name.as_str())
        {
            calls.push((name, args));
            text.clear();
        }
    }

    (text.trim().to_owned(), reasoning.trim().to_owned(), calls)
}

/// Ensures strict `[optional system, user, assistant, user, ...]` alternation required
/// by Gemma 3's Jinja chat template (no `role: "tool"`, no consecutive same-role turns).
pub fn normalize_gemma3_messages(raw: &[Value]) -> Vec<Value> {
    let mut system_parts: Vec<String> = Vec::new();
    let mut turns: Vec<(String, String)> = Vec::new();

    for msg in raw {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = msg
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if role == "system" {
            if !content.is_empty() {
                system_parts.push(content);
            }
            continue;
        }
        let mapped_role = if role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        let mapped_content = if role == "tool" {
            let name = msg.get("name").and_then(Value::as_str).unwrap_or("tool");
            format!("<tool_response name=\"{name}\">{content}</tool_response>")
        } else {
            content
        };
        if mapped_content.is_empty() {
            continue;
        }
        if let Some((prev_role, prev_text)) = turns.last_mut()
            && prev_role == mapped_role
        {
            prev_text.push_str("\n\n");
            prev_text.push_str(&mapped_content);
        } else {
            turns.push((mapped_role.to_owned(), mapped_content));
        }
    }

    // Gemma 3 requires the first non-system turn to be `user`.
    while turns.first().is_some_and(|(r, _)| r != "user") {
        turns.remove(0);
    }

    let mut out = Vec::with_capacity(turns.len() + 1);
    if !system_parts.is_empty() {
        out.push(json!({
            "role": "system",
            "content": system_parts.join("\n\n"),
        }));
    }
    for (role, content) in turns {
        out.push(json!({
            "role": role,
            "content": content,
        }));
    }
    out
}

fn parse_gemma_unquoted_object(raw: &str) -> Value {
    // Convert `{query:"Kraków",limit:5}` -> `{"query":"Kraków","limit":5}` cleanly.
    let re = regex::Regex::new(r#"([{,]\s*)([A-Za-z_][A-Za-z0-9_]*)\s*:"#).unwrap();
    let fixed = re.replace_all(raw, r#"$1"$2":"#);
    serde_json::from_str::<Value>(&fixed).unwrap_or_else(|_| json!({}))
}

fn stream_chat_step(
    port: u16,
    model_id: &str,
    messages: &[Value],
    turn_id: u64,
    cancel: &AtomicBool,
    tx: &async_channel::Sender<AiEvent>,
) -> Result<ParsedStep> {
    let normalized = normalize_gemma3_messages(messages);
    let body = json!({
        "model": model_id,
        "messages": normalized,
        "stream": true,
        "temperature": 0.3,
        "top_p": 0.9,
        "max_tokens": 1024,
    });
    let agent = http_agent();
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
    let payload = serde_json::to_vec(&body)?;
    let resp = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send(&payload)
        .map_err(|e| anyhow!("Błąd komunikacji z lokalnym modelem: {e}"))?;

    let mut reader = BufReader::new(resp.into_body().into_reader());
    let mut line = String::new();
    let mut step = ParsedStep::default();
    let mut partial_calls: HashMap<usize, StreamedToolCall> = HashMap::new();
    let mut raw_content_buf = String::new();
    let mut suppressed_raw_tags = false;

    loop {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        let Some(data) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let payload = data.trim();
        if payload == "[DONE]" {
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(payload) else {
            continue;
        };
        let Some(delta) = chunk
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("delta"))
        else {
            continue;
        };

        if let Some(rc) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str)
            && !rc.is_empty()
        {
            step.reasoning.push_str(rc);
            let _ = tx.send_blocking(AiEvent::ThinkingDelta {
                turn_id,
                delta: rc.to_owned(),
            });
        }

        if let Some(text) = delta.get("content").and_then(Value::as_str)
            && !text.is_empty()
        {
            raw_content_buf.push_str(text);
            let trimmed_start = raw_content_buf.trim_start();
            if raw_content_buf.contains("<tool_call")
                || raw_content_buf.contains("<|tool_call")
                || raw_content_buf.contains("<|thought")
                || raw_content_buf.contains("<thought")
                || trimmed_start.starts_with("```tool_call")
                || trimmed_start.starts_with("```json")
                || trimmed_start.starts_with("{\"name\"")
                || (trimmed_start.starts_with('<') && raw_content_buf.len() < 16)
            {
                suppressed_raw_tags = true;
            }
            if !suppressed_raw_tags {
                step.content.push_str(text);
                let _ = tx.send_blocking(AiEvent::TextDelta {
                    turn_id,
                    delta: text.to_owned(),
                });
            }
        }

        if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
            for (pos, tc) in tcs.iter().enumerate() {
                let idx = tc
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|i| i as usize)
                    .unwrap_or(pos);
                let entry = partial_calls
                    .entry(idx)
                    .or_insert_with(|| StreamedToolCall {
                        id: format!("call_{turn_id}_{idx}"),
                        name: String::new(),
                        arguments: String::new(),
                    });
                if let Some(id) = tc.get("id").and_then(Value::as_str)
                    && !id.is_empty()
                {
                    entry.id = id.to_owned();
                }
                if let Some(func) = tc.get("function") {
                    if let Some(name) = func.get("name").and_then(Value::as_str) {
                        entry.name.push_str(name);
                    }
                    if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                        entry.arguments.push_str(args);
                    }
                }
            }
        }
    }

    let mut ordered: Vec<(usize, StreamedToolCall)> = partial_calls.into_iter().collect();
    ordered.sort_by_key(|(idx, _)| *idx);
    step.tool_calls = ordered
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| !c.name.is_empty())
        .collect();

    if suppressed_raw_tags || step.tool_calls.is_empty() {
        let (clean_text, extra_reasoning, raw_calls) = parse_gemma_output(&raw_content_buf);
        if !extra_reasoning.is_empty() && step.reasoning.is_empty() {
            step.reasoning = extra_reasoning.clone();
            let _ = tx.send_blocking(AiEvent::ThinkingDelta {
                turn_id,
                delta: extra_reasoning,
            });
        }
        if step.tool_calls.is_empty() && !raw_calls.is_empty() {
            for (i, (name, args)) in raw_calls.into_iter().enumerate() {
                step.tool_calls.push(StreamedToolCall {
                    id: format!("call_{turn_id}_raw_{i}"),
                    name,
                    arguments: args.to_string(),
                });
            }
        }
        if suppressed_raw_tags && !clean_text.is_empty() && step.tool_calls.is_empty() {
            let unsent = clean_text
                .strip_prefix(&step.content)
                .unwrap_or(&clean_text)
                .to_owned();
            step.content = clean_text;
            if !unsent.is_empty() {
                let _ = tx.send_blocking(AiEvent::TextDelta {
                    turn_id,
                    delta: unsent,
                });
            }
        }
    }

    Ok(step)
}

fn run_mock_turn(
    turn_id: u64,
    history: &[HistoryTurn],
    scope_book_id: Option<String>,
    language: &str,
    today: &str,
    execute_tool: &ToolExecutor,
    tx: &async_channel::Sender<AiEvent>,
) -> Result<()> {
    let en = language == "en";
    let last_user = history
        .iter()
        .rev()
        .find(|h| h.role == "user")
        .map(|h| h.content.as_str())
        .unwrap_or("");
    let lower = last_user.to_lowercase();
    let _ = tx.send_blocking(AiEvent::ThinkingDelta {
        turn_id,
        delta: if en {
            "Checking your notes and attachments…".into()
        } else {
            "Sprawdzam notatki i załączniki, żeby odpowiedzieć precyzyjnie…".into()
        },
    });
    thread::sleep(Duration::from_millis(120));

    let (tool_name, args) =
        if lower.contains("zdję") || lower.contains("album") || lower.contains("photo") {
            ("find_media", json!({"query": last_user, "kind": "album"}))
        } else if lower.contains("pdf") || lower.contains("dokument") {
            ("search_pdf", json!({"query": last_user}))
        } else if lower.contains("czwartek")
            || lower.contains("kalendarz")
            || lower.contains("thursday")
        {
            (
                "get_calendar_events",
                json!({"from_date": today, "to_date": today}),
            )
        } else {
            ("search_notes", json!({"query": last_user}))
        };

    let (label, detail) = human_tool_label(tool_name, &args, en);
    let call_id = format!("mock_{turn_id}");
    let _ = tx.send_blocking(AiEvent::ToolStart {
        turn_id,
        call_id: call_id.clone(),
        name: tool_name.into(),
        label,
        detail,
    });
    let res = execute_tool(
        tool_name.into(),
        args,
        today.into(),
        scope_book_id,
        language.into(),
    )?;
    let summary = res["summary"].as_str().unwrap_or("Gotowe").to_owned();
    let widgets = res["widgets"].as_array().cloned().unwrap_or_default();
    let mutated = res["mutated"].as_bool().unwrap_or(false);
    let _ = tx.send_blocking(AiEvent::ToolDone {
        turn_id,
        call_id,
        summary,
        ok: true,
        widgets,
        mutated,
    });
    let reply = if en {
        format!("Here is what I found in your notes for **{last_user}**.")
    } else {
        format!("Sprawdziłem Twoje notatki dla zapytania **{last_user}**.")
    };
    let _ = tx.send_blocking(AiEvent::TextDelta {
        turn_id,
        delta: reply,
    });
    let _ = tx.send_blocking(AiEvent::TurnDone { turn_id });
    Ok(())
}

pub fn start(execute_tool: ToolExecutor) -> (AiHandle, async_channel::Receiver<AiEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<AiCommand>();
    let (ev_tx, ev_rx) = async_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();

    thread::Builder::new()
        .name("notatnik-ai-runtime".into())
        .spawn(move || {
            let mock = std::env::var("NOTATNIK_AI_MOCK").as_deref() == Ok("1");
            let backend_pref = std::env::var("NOTATNIK_AI_BACKEND")
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let mut mlx_disabled = backend_pref == "llama";
            let force_mlx = backend_pref == "mlx";
            let mut server: Option<ServerProcess> = None;
            let emit_status = |st: RuntimeStatus| {
                let _ = ev_tx.send_blocking(AiEvent::Status(st));
            };

            let start_llama = |emit_status: &dyn Fn(RuntimeStatus)| -> Result<ServerProcess> {
                let binary = ensure_llama_server(&cancel_worker, &emit_status)?;
                let model = ensure_model(&cancel_worker, &emit_status)?;
                emit_status(RuntimeStatus::Loading {
                    detail: "Uruchamianie Gemma 3 1B (llama.cpp)…".into(),
                });
                let (total_ram, avail_ram) = detect_ram_mb();
                let want_gpu = std::env::var("NOTATNIK_AI_GPU").as_deref() == Ok("1")
                    || (std::env::var("NOTATNIK_AI_GPU").as_deref() != Ok("0")
                        && total_ram > 12288
                        && avail_ram > 5120);
                match spawn_llama_server(&binary, &model, want_gpu, &cancel_worker) {
                    Ok(p) => Ok(p),
                    Err(_) if want_gpu => {
                        spawn_llama_server(&binary, &model, false, &cancel_worker)
                    }
                    Err(e) => Err(e),
                }
            };

            let ensure_ready = |server: &mut Option<ServerProcess>,
                                mlx_disabled: &mut bool|
             -> Result<(u16, String, BackendKind)> {
                if mock {
                    emit_status(RuntimeStatus::Ready {
                        detail: "Gemma 3 1B (mock)".into(),
                    });
                    return Ok((0, "gemma-3".into(), BackendKind::Llama));
                }
                if let Some(proc) = server.as_mut() {
                    if proc.is_alive() {
                        proc.last_activity = Instant::now();
                        return Ok((proc.port, proc.model_id.clone(), proc.backend));
                    }
                    *server = None;
                }

                // Prefer mlx-omarchy (Apple Silicon GPU via MLX) when installed, with automatic fallback to llama.cpp.
                if !*mlx_disabled && let Some(mlx_bin) = find_mlx_omarchy() {
                    let mlx_attempt = (|| -> Result<ServerProcess> {
                        let model_dir = ensure_mlx_model(&cancel_worker, &emit_status)?;
                        emit_status(RuntimeStatus::Loading {
                            detail: "Uruchamianie Gemma 3 1B na MLX GPU…".into(),
                        });
                        spawn_mlx_server(&mlx_bin, &model_dir, &cancel_worker)
                    })();
                    match mlx_attempt {
                        Ok(proc) => {
                            let res = (proc.port, proc.model_id.clone(), proc.backend);
                            let detail = proc.label.clone();
                            *server = Some(proc);
                            emit_status(RuntimeStatus::Ready { detail });
                            return Ok(res);
                        }
                        Err(err) if force_mlx || cancel_worker.load(Ordering::SeqCst) => {
                            return Err(err);
                        }
                        Err(_) => {
                            *mlx_disabled = true;
                            emit_status(RuntimeStatus::Loading {
                                detail: "Przełączanie na fallback llama.cpp…".into(),
                            });
                        }
                    }
                } else if force_mlx {
                    anyhow::bail!("Nie znaleziono mlx-omarchy w systemie.");
                }

                let proc = start_llama(&emit_status)?;
                let res = (proc.port, proc.model_id.clone(), proc.backend);
                let detail = proc.label.clone();
                *server = Some(proc);
                emit_status(RuntimeStatus::Ready { detail });
                Ok(res)
            };

            loop {
                match cmd_rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(AiCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        if let Some(mut s) = server.take() {
                            s.stop();
                        }
                        return;
                    }
                    Ok(AiCommand::Unload) => {
                        if let Some(mut s) = server.take() {
                            s.stop();
                            emit_status(RuntimeStatus::Standby);
                        }
                    }
                    Ok(AiCommand::Warmup) => {
                        cancel_worker.store(false, Ordering::SeqCst);
                        if let Err(err) = ensure_ready(&mut server, &mut mlx_disabled) {
                            emit_status(RuntimeStatus::Error(err.to_string()));
                        }
                    }
                    Ok(AiCommand::SendTurn {
                        turn_id,
                        history,
                        scope_book_id,
                        scope_book_name,
                        language,
                        today,
                        voice_mode,
                    }) => {
                        if mock {
                            if let Err(err) = run_mock_turn(
                                turn_id,
                                &history,
                                scope_book_id,
                                &language,
                                &today,
                                &execute_tool,
                                &ev_tx,
                            ) {
                                let _ = ev_tx.send_blocking(AiEvent::TurnError {
                                    turn_id,
                                    error: err.to_string(),
                                });
                            }
                            continue;
                        }
                        let (mut port, mut model_id, mut active_backend) =
                            match ensure_ready(&mut server, &mut mlx_disabled) {
                                Ok(info) => info,
                                Err(err) => {
                                    let msg = err.to_string();
                                    emit_status(RuntimeStatus::Error(msg.clone()));
                                    let _ = ev_tx.send_blocking(AiEvent::TurnError {
                                        turn_id,
                                        error: msg,
                                    });
                                    continue;
                                }
                            };

                        let en = language == "en";
                        let system =
                            build_system_prompt(&today, scope_book_name.as_deref(), en, voice_mode);
                        let mut messages = vec![json!({ "role": "system", "content": system })];
                        // Keep recent conversation history compact (last 10 turns).
                        let start_idx = history.len().saturating_sub(10);
                        for turn in &history[start_idx..] {
                            messages.push(json!({
                                "role": turn.role,
                                "content": turn.content,
                            }));
                        }
                        let mut seen_widgets: HashSet<String> = HashSet::new();
                        let mut failed: Option<String> = None;

                        for step_idx in 0..MAX_TOOL_STEPS {
                            if cancel_worker.load(Ordering::SeqCst) {
                                break;
                            }
                            let step = match stream_chat_step(
                                port,
                                &model_id,
                                &messages,
                                turn_id,
                                &cancel_worker,
                                &ev_tx,
                            ) {
                                Ok(s) => s,
                                Err(err)
                                    if active_backend == BackendKind::Mlx
                                        && !force_mlx
                                        && !cancel_worker.load(Ordering::SeqCst)
                                        && step_idx == 0 =>
                                {
                                    // Seamless mid-turn fallback from MLX to llama.cpp if MLX crashes/OOMs.
                                    if let Some(mut old) = server.take() {
                                        old.stop();
                                    }
                                    mlx_disabled = true;
                                    emit_status(RuntimeStatus::Loading {
                                        detail: "MLX przerwany — przełączanie na llama.cpp…".into(),
                                    });
                                    match ensure_ready(&mut server, &mut mlx_disabled) {
                                        Ok((new_port, new_model, new_backend)) => {
                                            port = new_port;
                                            model_id = new_model;
                                            active_backend = new_backend;
                                            match stream_chat_step(
                                                port,
                                                &model_id,
                                                &messages,
                                                turn_id,
                                                &cancel_worker,
                                                &ev_tx,
                                            ) {
                                                Ok(s) => s,
                                                Err(e2) => {
                                                    failed = Some(e2.to_string());
                                                    break;
                                                }
                                            }
                                        }
                                        Err(_) => {
                                            failed = Some(err.to_string());
                                            break;
                                        }
                                    }
                                }
                                Err(err) => {
                                    failed = Some(err.to_string());
                                    break;
                                }
                            };
                            if let Some(s) = server.as_mut() {
                                s.last_activity = Instant::now();
                            }
                            if step.tool_calls.is_empty() || cancel_worker.load(Ordering::SeqCst) {
                                break;
                            }

                            // Replay assistant tool call turn as plain text for Gemma 3's strict user/assistant template.
                            let mut assistant_text = String::new();
                            if !step.content.trim().is_empty() {
                                assistant_text.push_str(step.content.trim());
                                assistant_text.push('\n');
                            }
                            for tc in &step.tool_calls {
                                let args_val = serde_json::from_str::<Value>(&tc.arguments)
                                    .unwrap_or_else(|_| parse_gemma_unquoted_object(&tc.arguments));
                                let call_json =
                                    json!({ "name": tc.name, "arguments": args_val }).to_string();
                                assistant_text
                                    .push_str(&format!("<tool_call>{call_json}</tool_call>\n"));
                            }
                            messages.push(json!({
                                "role": "assistant",
                                "content": assistant_text.trim(),
                            }));

                            for tc in &step.tool_calls {
                                if cancel_worker.load(Ordering::SeqCst) {
                                    break;
                                }
                                let parsed_args = serde_json::from_str::<Value>(&tc.arguments)
                                    .unwrap_or_else(|_| parse_gemma_unquoted_object(&tc.arguments));
                                let (label, detail) = human_tool_label(&tc.name, &parsed_args, en);
                                let _ = ev_tx.send_blocking(AiEvent::ToolStart {
                                    turn_id,
                                    call_id: tc.id.clone(),
                                    name: tc.name.clone(),
                                    label,
                                    detail,
                                });
                                let outcome = execute_tool(
                                    tc.name.clone(),
                                    parsed_args,
                                    today.clone(),
                                    scope_book_id.clone(),
                                    language.clone(),
                                );
                                match outcome {
                                    Ok(val) => {
                                        let summary =
                                            val["summary"].as_str().unwrap_or("Gotowe").to_owned();
                                        let mutated = val["mutated"].as_bool().unwrap_or(false);
                                        let mut fresh_widgets = Vec::new();
                                        if let Some(arr) = val["widgets"].as_array() {
                                            for w in arr {
                                                let key = format!(
                                                    "{}:{}:{}:{}",
                                                    w["kind"].as_str().unwrap_or(""),
                                                    w["noteId"].as_str().unwrap_or(""),
                                                    w["mediaId"].as_str().unwrap_or(""),
                                                    w["page"].as_u64().unwrap_or(0),
                                                );
                                                if seen_widgets.insert(key) {
                                                    fresh_widgets.push(w.clone());
                                                }
                                            }
                                        }
                                        let _ = ev_tx.send_blocking(AiEvent::ToolDone {
                                            turn_id,
                                            call_id: tc.id.clone(),
                                            summary,
                                            ok: true,
                                            widgets: fresh_widgets,
                                            mutated,
                                        });
                                        let tool_payload = serde_json::to_string(&val["result"])
                                            .unwrap_or_else(|_| "{}".into());
                                        messages.push(json!({
                                            "role": "tool",
                                            "tool_call_id": tc.id,
                                            "name": tc.name,
                                            "content": tool_payload,
                                        }));
                                    }
                                    Err(err) => {
                                        let err_str = err.to_string();
                                        let _ = ev_tx.send_blocking(AiEvent::ToolDone {
                                            turn_id,
                                            call_id: tc.id.clone(),
                                            summary: err_str.clone(),
                                            ok: false,
                                            widgets: vec![],
                                            mutated: false,
                                        });
                                        messages.push(json!({
                                            "role": "tool",
                                            "tool_call_id": tc.id,
                                            "name": tc.name,
                                            "content": json!({ "error": err_str }).to_string(),
                                        }));
                                    }
                                }
                            }

                            // If we hit the final allowed tool step, nudge Gemma 3 to answer directly.
                            if step_idx + 1 == MAX_TOOL_STEPS {
                                messages.push(json!({
                                    "role": "user",
                                    "content": if en {
                                        "Summarize the answer based on the tool results above."
                                    } else {
                                        "Podsumuj teraz odpowiedź na podstawie powyższych wyników."
                                    }
                                }));
                            }
                        }

                        if let Some(err) = failed {
                            let _ = ev_tx.send_blocking(AiEvent::TurnError {
                                turn_id,
                                error: err,
                            });
                        } else {
                            let _ = ev_tx.send_blocking(AiEvent::TurnDone { turn_id });
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(s) = server.as_ref()
                            && s.last_activity.elapsed().as_secs() >= IDLE_STANDBY_SECS
                        {
                            if let Some(mut s) = server.take() {
                                s.stop();
                            }
                            emit_status(RuntimeStatus::Standby);
                        }
                    }
                }
            }
        })
        .expect("spawn ai runtime");

    (AiHandle { tx: cmd_tx, cancel }, ev_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gemma3_json_and_legacy_tool_calls() {
        let raw = "<thought>Sprawdzam kalendarz.</thought><tool_call>{\"name\":\"get_calendar_events\",\"arguments\":{\"from_date\":\"2026-12-17\",\"to_date\":\"2026-12-17\"}}</tool_call>";
        let (text, reasoning, calls) = parse_gemma_output(raw);
        assert!(text.is_empty());
        assert_eq!(reasoning, "Sprawdzam kalendarz.");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "get_calendar_events");
        assert_eq!(calls[0].1["from_date"], "2026-12-17");

        let legacy = "<|thought|>Szukam zdjęć z Krakowa.<|/thought|><|tool_call>call:find_media{kind:<|\"|>album<|\"|>,query:<|\"|>Kraków<|\"|>}<tool_call|>";
        let (text2, reasoning2, calls2) = parse_gemma_output(legacy);
        assert!(text2.is_empty());
        assert_eq!(reasoning2, "Szukam zdjęć z Krakowa.");
        assert_eq!(calls2.len(), 1);
        assert_eq!(calls2[0].0, "find_media");
        assert_eq!(calls2[0].1["kind"], "album");
        assert_eq!(calls2[0].1["query"], "Kraków");
    }

    #[test]
    fn normalizes_gemma3_message_alternation_and_tool_turns() {
        let msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "co w czwartek?"}),
            json!({"role": "assistant", "content": "<tool_call>{\"name\":\"get_calendar_events\",\"arguments\":{}}</tool_call>"}),
            json!({"role": "tool", "name": "get_calendar_events", "content": "{\"events\":[]}"}),
            json!({"role": "tool", "name": "search_notes", "content": "{\"notes\":[]}"}),
        ];
        let norm = normalize_gemma3_messages(&msgs);
        assert_eq!(norm.len(), 4);
        assert_eq!(norm[0]["role"], "system");
        assert_eq!(norm[1]["role"], "user");
        assert_eq!(norm[2]["role"], "assistant");
        assert_eq!(norm[3]["role"], "user");
        let tool_user = norm[3]["content"].as_str().unwrap();
        assert!(tool_user.contains("<tool_response name=\"get_calendar_events\">"));
        assert!(tool_user.contains("<tool_response name=\"search_notes\">"));
    }

    #[test]
    fn http_agent_uses_native_tls_provider() {
        let agent = http_agent();
        assert_eq!(
            agent.config().tls_config().provider(),
            ureq::tls::TlsProvider::NativeTls
        );
    }

    #[test]
    fn parses_safetensors_index_shards_safely() {
        let idx = r#"{"weight_map":{"a":"model-00001-of-00002.safetensors","b":"model-00002-of-00002.safetensors","bad":"../evil.safetensors"}}"#;
        let files = parse_safetensors_index_files(idx);
        assert_eq!(
            files,
            vec![
                "model-00001-of-00002.safetensors".to_owned(),
                "model-00002-of-00002.safetensors".to_owned(),
            ]
        );
    }
}
