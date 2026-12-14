//! Built-in lazy Whisper-Small transcription worker for voice notes.
//! Prefers `mlx-omarchy` (Apple Silicon GPU via MLX, `mlx-community/whisper-small-mlx-8bit`, ~282 MB)
//! when installed on the host, with automatic fallback to `whisper-cli` (`ggml-small-q5_1.bin`, ~181 MB).

use anyhow::{Context, Result, anyhow, ensure};
use rodio::{Decoder, Source};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Cursor, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

const MODEL_FILENAME: &str = "ggml-small-q5_1.bin";
const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const MIN_MODEL_BYTES: u64 = 80 * 1024 * 1024;
const WHISPER_RELEASE: &str = "b5907";
const WHISPER_RELEASE_BASE: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/";

const MLX_WHISPER_DEFAULT_REPO: &str = "mlx-community/whisper-small-mlx-8bit";
const MLX_WHISPER_TOKENIZER_URL: &str =
    "https://huggingface.co/openai/whisper-small/resolve/main/tokenizer.json";
const MLX_WHISPER_MIN_BYTES: u64 = 120 * 1024 * 1024;
const MLX_WHISPER_IDLE_SECS: u64 = 180;
const MLX_WHISPER_SCRIPT: &str = include_str!("whisper_mlx.py");

#[derive(Clone, Debug, PartialEq)]
pub enum WhisperState {
    Idle,
    Downloading { progress: u8, detail: String },
    Transcribing { label: String, progress: Option<u8> },
    Error(String),
}

#[derive(Clone, Debug)]
pub enum WhisperEvent {
    State(WhisperState),
    NoteProgress {
        note_id: String,
        media_id: String,
        progress: u8,
        partial_transcript: String,
    },
    NoteTranscript {
        note_id: String,
        media_id: String,
        transcript: String,
        duration_secs: u32,
    },
    NoteError {
        note_id: String,
        media_id: String,
        error: String,
    },
    DictationResult {
        id: u64,
        text: String,
    },
    DictationError {
        id: u64,
        error: String,
    },
}

type DictationToken = std::sync::Weak<()>;

pub enum WhisperRequest {
    Preview {
        id: u64,
        pcm: Vec<i16>,
        current: DictationToken,
    },
    Note {
        note_id: String,
        media_id: String,
        audio_bytes: Vec<u8>,
        language: String,
        urgent: bool,
    },
    Dictate {
        id: u64,
        pcm: Vec<i16>,
        language: String,
        current: DictationToken,
    },
}

pub fn cache_root() -> PathBuf {
    if let Ok(env) = std::env::var("NOTATNIK_WHISPER_DIR")
        && !env.trim().is_empty()
    {
        return PathBuf::from(env);
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Notatnik").join("models").join("whisper")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        base.join("notatnik").join("models").join("whisper")
    }
}

fn runtime_dir() -> PathBuf {
    cache_root()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("whisper-runtime")
}

pub fn model_path() -> PathBuf {
    cache_root().join(MODEL_FILENAME)
}

pub fn model_installed() -> bool {
    let p = model_path();
    fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() >= MIN_MODEL_BYTES)
}

fn exe_names() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &["whisper-cli.exe", "main.exe"]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &["whisper-cli", "whisper-cpp", "main"]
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

fn find_whisper_cli() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_WHISPER_CLI") {
        let p = PathBuf::from(env);
        if is_executable(&p) {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in exe_names() {
            for candidate in [dir.join(name), dir.join("bin").join(name)] {
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    let rt = runtime_dir();
    for name in exe_names() {
        let nix_link = rt.join("whisper-cpp").join("bin").join(name);
        if is_executable(&nix_link) {
            return Some(nix_link);
        }
    }
    let marker = rt.join("binary.txt");
    if let Ok(recorded) = fs::read_to_string(&marker) {
        let p = PathBuf::from(recorded.trim());
        if is_executable(&p) {
            return Some(p);
        }
    }
    for name in exe_names() {
        if let Some(found) = find_in_path(name) {
            return Some(found);
        }
    }
    None
}

fn release_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("whisper-bin-ubuntu-x64.tar.gz"),
        ("linux", "aarch64") => Some("whisper-bin-ubuntu-arm64.tar.gz"),
        ("windows", "x86_64") => Some("whisper-bin-x64.zip"),
        ("windows", "aarch64") => Some("whisper-bin-win-cpu-arm64.zip"),
        _ => None,
    }
}

fn optimal_threads() -> usize {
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

fn find_binary_recursive(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_binary_recursive(&p) {
                return Some(found);
            }
        } else if let Some(name) = p.file_name().and_then(|s| s.to_str())
            && exe_names().contains(&name)
        {
            return Some(p);
        }
    }
    None
}

fn http_agent() -> ureq::Agent {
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
    mut on_progress: impl FnMut(u8, u64, u64),
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));
    let existing = fs::metadata(&part).map_or(0, |m| m.len());
    let agent = http_agent();
    let mut req = agent.get(url).header("User-Agent", "Sputnik-Whisper/1.0");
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
    let mut last_pct = 255u8;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        let pct = done
            .saturating_mul(100)
            .checked_div(total)
            .map_or(50, |v| v.min(99) as u8);
        if pct != last_pct {
            last_pct = pct;
            on_progress(pct, done, total);
        }
    }
    out.flush()?;
    drop(out);
    fs::rename(&part, dest)?;
    Ok(())
}

fn ensure_whisper_cli(emit: &impl Fn(WhisperState)) -> Result<PathBuf> {
    if let Some(found) = find_whisper_cli() {
        return Ok(found);
    }
    let rt = runtime_dir();
    fs::create_dir_all(&rt)?;

    // On NixOS / Nix systems, provision cleanly from nixpkgs (same pattern as GLM-OCR).
    if find_in_path("nix").is_some() {
        emit(WhisperState::Downloading {
            progress: 5,
            detail: "Przygotowywanie silnika transkrypcji…".into(),
        });
        let link = rt.join("whisper-cpp");
        let mut cmd = Command::new("nix");
        cmd.args([
            "build",
            "--impure",
            "--out-link",
            link.to_string_lossy().as_ref(),
            "--expr",
            "with import <nixpkgs> {}; whisper-cpp",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if std::env::var_os("NIX_PATH").is_none() {
            cmd.env("NIX_PATH", "nixpkgs=flake:nixpkgs");
        }
        if let Ok(status) = cmd.status()
            && status.success()
            && let Some(found) = find_whisper_cli()
        {
            return Ok(found);
        }
        if Path::new("/etc/NIXOS").exists() {
            anyhow::bail!("Nie udało się przygotować silnika Whisper przez Nix.");
        }
    }

    let asset = release_asset()
        .ok_or_else(|| anyhow!("Brak gotowego silnika Whisper dla tej platformy."))?;
    let archive_path = rt.join(asset);
    if !archive_path.is_file() {
        let url = format!("{WHISPER_RELEASE_BASE}{asset}");
        download_resumable(&url, &archive_path, |pct, _, _| {
            emit(WhisperState::Downloading {
                progress: pct / 4,
                detail: format!("Pobieranie silnika Whisper ({WHISPER_RELEASE}) · {pct}%"),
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

    let binary = find_binary_recursive(&dest)
        .ok_or_else(|| anyhow!("Nie znaleziono pliku binarnego whisper-cli w archiwum."))?;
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

fn ensure_whisper_model(emit: &impl Fn(WhisperState)) -> Result<PathBuf> {
    let dest = model_path();
    if model_installed() {
        return Ok(dest);
    }
    download_resumable(MODEL_URL, &dest, |pct, done, total| {
        let mb_done = done as f64 / (1024.0 * 1024.0);
        let mb_total = if total > 0 {
            total as f64 / (1024.0 * 1024.0)
        } else {
            181.0
        };
        emit(WhisperState::Downloading {
            progress: pct,
            detail: format!("Pobieranie Whisper Small · {mb_done:.0}/{mb_total:.0} MB"),
        });
    })?;
    ensure!(
        model_installed(),
        "Pobrany model Whisper jest niekompletny."
    );
    Ok(dest)
}

/// Convert any rodio-supported audio container (MP3, WAV, M4A, AAC, Ogg, WebM) to 16 kHz mono PCM16
/// using streaming online resampling (avoids allocating a giant intermediate f32 buffer on long lectures).
pub fn decode_audio_to_16k_mono(bytes: Vec<u8>) -> Result<Vec<i16>> {
    let decoder = Decoder::try_from(Cursor::new(bytes))
        .map_err(|e| anyhow!("Nie udało się zdekodować dźwięku: {e}"))?;
    let channels = decoder.channels().max(1) as usize;
    let src_rate = decoder.sample_rate().max(8000);
    let dst_rate = 16_000u32;

    let mut out = Vec::new();
    let mut acc = 0.0f32;
    let mut ch = 0usize;

    if src_rate == dst_rate {
        for sample in decoder {
            acc += sample;
            ch += 1;
            if ch == channels {
                let v = (acc / channels as f32).clamp(-1.0, 1.0);
                out.push((v * 32767.0) as i16);
                acc = 0.0;
                ch = 0;
            }
        }
        ensure!(!out.is_empty(), "Nagranie nie zawiera dźwięku.");
        return Ok(out);
    }

    let step = src_rate as f64 / dst_rate as f64;
    let mut next_pos = 0.0f64;
    let mut frame_idx = 0u64;
    let mut prev = 0.0f32;
    let mut has_prev = false;

    for sample in decoder {
        acc += sample;
        ch += 1;
        if ch < channels {
            continue;
        }
        let cur = acc / channels as f32;
        acc = 0.0;
        ch = 0;

        if !has_prev {
            prev = cur;
            has_prev = true;
            if next_pos == 0.0 {
                out.push((cur.clamp(-1.0, 1.0) * 32767.0) as i16);
                next_pos += step;
            }
            frame_idx = 1;
            continue;
        }
        let cur_pos = frame_idx as f64;
        while next_pos <= cur_pos {
            let frac = (next_pos - (cur_pos - 1.0)) as f32;
            let v = (prev + (cur - prev) * frac).clamp(-1.0, 1.0);
            out.push((v * 32767.0) as i16);
            next_pos += step;
        }
        prev = cur;
        frame_idx += 1;
    }
    ensure!(!out.is_empty(), "Nagranie nie zawiera dźwięku.");
    Ok(out)
}

#[cfg_attr(not(test), allow(dead_code))]
fn resample_to_16k_i16(mono: &[f32], src_rate: u32) -> Vec<i16> {
    if mono.is_empty() {
        return Vec::new();
    }
    let dst_rate = 16000u32;
    if src_rate == dst_rate {
        return mono
            .iter()
            .map(|&v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((mono.len() as f64) / ratio).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(mono.len() - 1);
        let next = (idx + 1).min(mono.len() - 1);
        let frac = (pos - idx as f64) as f32;
        let sample = mono[idx] + (mono[next] - mono[idx]) * frac;
        out.push((sample.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

/// Split long 16 kHz PCM into ~60-second chunks, cutting at the quietest 250ms RMS valley
/// within ±6 seconds of each boundary so words are never sliced in half.
pub fn split_speech_chunks(pcm: &[i16]) -> Vec<(usize, usize)> {
    const RATE: usize = 16_000;
    const SHORT_LIMIT: usize = 45 * RATE;
    const TARGET_CHUNK: usize = 60 * RATE;
    const SEARCH_RADIUS: usize = 6 * RATE;
    const WIN: usize = RATE / 4; // 250ms RMS window

    if pcm.is_empty() {
        return Vec::new();
    }
    if pcm.len() <= SHORT_LIMIT {
        return vec![(0, pcm.len())];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < pcm.len() {
        let remaining = pcm.len() - start;
        if remaining <= TARGET_CHUNK + SEARCH_RADIUS {
            chunks.push((start, pcm.len()));
            break;
        }
        let target = start + TARGET_CHUNK;
        let lo = target.saturating_sub(SEARCH_RADIUS).max(start + 15 * RATE);
        let hi = (target + SEARCH_RADIUS).min(pcm.len().saturating_sub(WIN));
        let mut best_pos = target;
        let mut best_energy = f64::INFINITY;
        let mut probe = lo;
        while probe + WIN <= hi {
            let energy: f64 = pcm[probe..probe + WIN]
                .iter()
                .map(|&s| {
                    let v = f64::from(s);
                    v * v
                })
                .sum();
            if energy < best_energy {
                best_energy = energy;
                best_pos = probe + WIN / 2;
            }
            probe += WIN / 2;
        }
        chunks.push((start, best_pos));
        start = best_pos;
    }
    chunks
}

fn write_wav_16k_mono(path: &Path, samples: &[i16]) -> Result<()> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&1u16.to_le_bytes())?; // Mono
    f.write_all(&16000u32.to_le_bytes())?; // 16 kHz
    f.write_all(&(16000u32 * 2).to_le_bytes())?; // Byte rate
    f.write_all(&2u16.to_le_bytes())?; // Block align
    f.write_all(&16u16.to_le_bytes())?; // Bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    f.write_all(&bytes)?;
    f.flush()?;
    Ok(())
}

fn clean_whisper_output(raw: &str) -> String {
    let mut parts = Vec::new();
    for line in raw.lines() {
        let mut s = line.trim();
        // Strip optional `[00:00:00.000 --> 00:00:05.000]` timestamp prefixes if present.
        if s.starts_with('[')
            && let Some(end) = s.find(']')
            && s[..end].contains("-->")
        {
            s = s[end + 1..].trim();
        }
        if s.is_empty()
            || s.eq_ignore_ascii_case("[BLANK_AUDIO]")
            || s.eq_ignore_ascii_case("(BLANK_AUDIO)")
            || s.eq_ignore_ascii_case("[SILENCE]")
        {
            continue;
        }
        parts.push(s);
    }
    parts.join(" ").trim().to_owned()
}

fn mlx_whisper_repo() -> String {
    std::env::var("NOTATNIK_WHISPER_MLX_MODEL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| MLX_WHISPER_DEFAULT_REPO.to_owned())
}

fn valid_mlx_whisper_dir(dir: &Path) -> bool {
    if !dir.join("config.json").is_file() || !dir.join("tokenizer.json").is_file() {
        return false;
    }
    for name in ["weights.npz", "weights.safetensors"] {
        if fs::metadata(dir.join(name))
            .is_ok_and(|m| m.is_file() && m.len() >= MLX_WHISPER_MIN_BYTES)
        {
            return true;
        }
    }
    false
}

fn ensure_mlx_whisper_model(emit: &impl Fn(WhisperState)) -> Result<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_WHISPER_MLX_MODEL_PATH") {
        let p = PathBuf::from(env.trim());
        if valid_mlx_whisper_dir(&p) {
            return Ok(p);
        }
    }
    let repo = mlx_whisper_repo();
    let slug = repo.replace('/', "--");
    let dir = cache_root()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("whisper-mlx")
        .join(&slug);
    if valid_mlx_whisper_dir(&dir) {
        return Ok(dir);
    }
    fs::create_dir_all(&dir)?;

    let base_url = format!("https://huggingface.co/{repo}/resolve/main");
    let cfg_path = dir.join("config.json");
    if !cfg_path.is_file() {
        emit(WhisperState::Downloading {
            progress: 1,
            detail: "Pobieranie konfiguracji Whisper Small MLX…".into(),
        });
        download_resumable(&format!("{base_url}/config.json"), &cfg_path, |_, _, _| {})?;
    }
    let tok_path = dir.join("tokenizer.json");
    if !tok_path.is_file() {
        download_resumable(MLX_WHISPER_TOKENIZER_URL, &tok_path, |_, _, _| {})?;
    }
    let weights_path = dir.join("weights.npz");
    if !fs::metadata(&weights_path).is_ok_and(|m| m.is_file() && m.len() >= MLX_WHISPER_MIN_BYTES) {
        download_resumable(
            &format!("{base_url}/weights.npz"),
            &weights_path,
            |pct, done, total| {
                let mb_done = done as f64 / (1024.0 * 1024.0);
                let mb_total = if total > 0 {
                    total as f64 / (1024.0 * 1024.0)
                } else {
                    282.0
                };
                emit(WhisperState::Downloading {
                    progress: pct,
                    detail: format!("Pobieranie Whisper Small MLX · {mb_done:.0}/{mb_total:.0} MB"),
                });
            },
        )?;
    }
    ensure!(
        valid_mlx_whisper_dir(&dir),
        "Pobrany model Whisper Small MLX jest niekompletny."
    );
    Ok(dir)
}

fn ensure_mlx_whisper_script() -> Result<PathBuf> {
    let rt = runtime_dir();
    fs::create_dir_all(&rt)?;
    let path = rt.join("whisper_mlx.py");
    let needs_write = fs::read_to_string(&path).map_or(true, |cur| cur != MLX_WHISPER_SCRIPT);
    if needs_write {
        fs::write(&path, MLX_WHISPER_SCRIPT)?;
    }
    Ok(path)
}

struct MlxWhisperWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    last_used: Instant,
}

impl MlxWhisperWorker {
    fn spawn(mlx_bin: &Path, model_dir: &Path) -> Result<Self> {
        let script = ensure_mlx_whisper_script()?;
        let log_path = runtime_dir().join("whisper-mlx.log");
        let log_file = File::create(&log_path)?;
        let mut cmd = Command::new(mlx_bin);
        cmd.arg(&script)
            .arg(model_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log_file));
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
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("Brak stdin dla Whisper MLX"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("Brak stdout dla Whisper MLX"))?;
        let mut reader = BufReader::new(stdout);
        let mut ready_line = String::new();
        let n = reader.read_line(&mut ready_line)?;
        if n == 0 {
            let err_tail = fs::read_to_string(&log_path).unwrap_or_default();
            let snippet = err_tail
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("Worker Whisper MLX zakończył się przed uruchomieniem.");
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("{snippet}");
        }
        let val: Value = serde_json::from_str(ready_line.trim()).with_context(|| {
            format!("Nieprawidłowy komunikat startowy Whisper MLX: {ready_line}")
        })?;
        ensure!(
            val.get("ready").and_then(Value::as_bool) == Some(true),
            "Whisper MLX nie zgłosił gotowości."
        );
        Ok(Self {
            child,
            stdin,
            stdout: reader,
            last_used: Instant::now(),
        })
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn transcribe_wav(&mut self, wav_path: &Path, lang: &str) -> Result<String> {
        let req = json!({
            "wav": wav_path.to_string_lossy(),
            "language": lang,
        });
        writeln!(self.stdin, "{req}")?;
        self.stdin.flush()?;
        let mut line = String::new();
        let n = self.stdout.read_line(&mut line)?;
        ensure!(n > 0, "Worker Whisper MLX zamknął połączenie.");
        self.last_used = Instant::now();
        let resp: Value = serde_json::from_str(line.trim())?;
        if resp.get("ok").and_then(Value::as_bool) == Some(true) {
            let text = resp.get("text").and_then(Value::as_str).unwrap_or("");
            Ok(clean_whisper_output(text))
        } else {
            let err = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Błąd transkrypcji Whisper MLX");
            anyhow::bail!("{err}");
        }
    }

    fn stop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"cmd\":\"quit\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for MlxWhisperWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn transcribe_pcm16_mlx(
    samples: &[i16],
    lang: &str,
    mlx_bin: &Path,
    worker: &mut Option<MlxWhisperWorker>,
    emit: &impl Fn(WhisperState),
) -> Result<String> {
    if let Some(w) = worker.as_mut()
        && !w.is_alive()
    {
        *worker = None;
    }
    if worker.is_none() {
        let model_dir = ensure_mlx_whisper_model(emit)?;
        emit(WhisperState::Transcribing {
            label: "Uruchamianie Whisper MLX GPU…".into(),
            progress: None,
        });
        *worker = Some(MlxWhisperWorker::spawn(mlx_bin, &model_dir)?);
    }
    let tmp = tempfile::Builder::new().suffix(".wav").tempfile()?;
    write_wav_16k_mono(tmp.path(), samples)?;
    let res = worker
        .as_mut()
        .expect("mlx worker initialized")
        .transcribe_wav(tmp.path(), lang);
    if res.is_err()
        && let Some(mut w) = worker.take()
    {
        w.stop();
    }
    res
}

fn transcribe_pcm16_cli(
    samples: &[i16],
    lang: &str,
    emit: &impl Fn(WhisperState),
) -> Result<String> {
    let binary = ensure_whisper_cli(emit)?;
    let model = ensure_whisper_model(emit)?;
    let tmp = tempfile::Builder::new().suffix(".wav").tempfile()?;
    write_wav_16k_mono(tmp.path(), samples)?;

    let threads = optimal_threads();
    let mut cmd = Command::new(&binary);
    cmd.args([
        "-m",
        model.to_string_lossy().as_ref(),
        "-f",
        tmp.path().to_string_lossy().as_ref(),
        "-l",
        lang,
        "-t",
        &threads.to_string(),
        "-nt",
        "--no-prints",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);

    let out = cmd
        .output()
        .with_context(|| format!("Nie udało się uruchomić {}", binary.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!(
            "Whisper zakończył się błędem: {}",
            stderr.lines().last().unwrap_or("nieznany błąd")
        );
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    Ok(clean_whisper_output(&raw))
}

fn transcribe_pcm16(
    samples: &[i16],
    language: &str,
    mlx_worker: &mut Option<MlxWhisperWorker>,
    mlx_disabled: &mut bool,
    force_mlx: bool,
    emit: &impl Fn(WhisperState),
) -> Result<String> {
    if std::env::var("NOTATNIK_WHISPER_MOCK").as_deref() == Ok("1") {
        thread::sleep(std::time::Duration::from_millis(120));
        return Ok(std::env::var("NOTATNIK_WHISPER_MOCK_TEXT")
            .unwrap_or_else(|_| "Przykładowa transkrypcja nagrania głosowego.".into()));
    }
    ensure!(!samples.is_empty(), "Puste nagranie.");
    let lang = if language == "en" { "en" } else { "pl" };

    if !*mlx_disabled && let Some(mlx_bin) = find_mlx_omarchy() {
        match transcribe_pcm16_mlx(samples, lang, &mlx_bin, mlx_worker, emit) {
            Ok(text) => return Ok(text),
            Err(err) if force_mlx => return Err(err),
            Err(_) => {
                *mlx_disabled = true;
            }
        }
    } else if force_mlx {
        anyhow::bail!("Nie znaleziono mlx-omarchy w systemie.");
    }

    transcribe_pcm16_cli(samples, lang, emit)
}

struct QueueState {
    dictate: VecDeque<WorkerJob>,
    preview: Option<WorkerJob>,
    urgent: VecDeque<(String, String, Vec<u8>, String)>,
    lazy: VecDeque<(String, String, Vec<u8>, String)>,
    queued_notes: HashSet<(String, String)>,
}

#[derive(Clone)]
pub struct WhisperHandle {
    state: Arc<(Mutex<QueueState>, Condvar)>,
}

impl WhisperHandle {
    pub fn enqueue(&self, req: WhisperRequest) {
        let (lock, cv) = &*self.state;
        let mut q = lock.lock().unwrap();
        match req {
            WhisperRequest::Preview { id, pcm, current } => {
                q.preview = Some(WorkerJob::Preview { id, pcm, current });
            }
            WhisperRequest::Dictate {
                id,
                pcm,
                language,
                current,
            } => {
                q.preview = None;
                q.dictate.push_back(WorkerJob::Dictate {
                    id,
                    pcm,
                    language,
                    current,
                });
            }
            WhisperRequest::Note {
                note_id,
                media_id,
                audio_bytes,
                language,
                urgent,
            } => {
                let key = (note_id.clone(), media_id.clone());
                if urgent {
                    // Promote from lazy queue if already queued there.
                    q.lazy
                        .retain(|(n, m, _, _)| n != &note_id || m != &media_id);
                    if !q
                        .urgent
                        .iter()
                        .any(|(n, m, _, _)| n == &note_id && m == &media_id)
                    {
                        q.queued_notes.insert(key);
                        q.urgent
                            .push_back((note_id, media_id, audio_bytes, language));
                    }
                } else if q.queued_notes.insert(key) {
                    q.lazy.push_back((note_id, media_id, audio_bytes, language));
                }
            }
        }
        cv.notify_one();
    }
}

enum WorkerJob {
    Preview {
        id: u64,
        pcm: Vec<i16>,
        current: DictationToken,
    },
    Dictate {
        id: u64,
        pcm: Vec<i16>,
        language: String,
        current: DictationToken,
    },
    Note {
        note_id: String,
        media_id: String,
        audio_bytes: Vec<u8>,
        language: String,
        urgent: bool,
    },
}

fn transcribe_long_pcm16(
    pcm: &[i16],
    lang: &str,
    mlx_worker: &mut Option<MlxWhisperWorker>,
    mlx_disabled: &mut bool,
    force_mlx: bool,
    emit: &impl Fn(WhisperState),
    mut on_chunk_progress: impl FnMut(u8, &str),
) -> Result<String> {
    let chunks = split_speech_chunks(pcm);
    if chunks.len() <= 1 {
        return transcribe_pcm16(pcm, lang, mlx_worker, mlx_disabled, force_mlx, emit);
    }
    let total_secs = pcm.len() / 16_000;
    let use_hours = total_secs >= 3600;
    let total = chunks.len();
    let mut lines: Vec<String> = Vec::with_capacity(total);
    for (idx, &(start, end)) in chunks.iter().enumerate() {
        let pct = ((idx * 100) / total).min(99) as u8;
        emit(WhisperState::Transcribing {
            label: format!("Transkrypcja {}% ({}/{})…", pct, idx + 1, total),
            progress: Some(pct),
        });
        let text = transcribe_pcm16(
            &pcm[start..end],
            lang,
            mlx_worker,
            mlx_disabled,
            force_mlx,
            emit,
        )?;
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            let secs = (start / 16_000) as u32;
            let tag = crate::transcript::format_timestamp_tag(secs, use_hours);
            lines.push(format!("{tag} {trimmed}"));
        }
        let done_pct = (((idx + 1) * 100) / total).min(99) as u8;
        on_chunk_progress(done_pct, &lines.join("\n"));
    }
    Ok(lines.join("\n"))
}

struct DictatedPart {
    raw: String,
    correction: Option<async_channel::Receiver<crate::proofreading::Outcome>>,
}

impl DictatedPart {
    fn new(raw: String, model: &crate::proofreading::Model, current: DictationToken) -> Self {
        let correction = model.polish_dictation(&raw, current);
        Self { raw, correction }
    }

    fn finish(self) -> String {
        let mut text = self.raw;
        if let Some(receiver) = self.correction
            && let Ok(crate::proofreading::Outcome::Checked(Some(hint))) = receiver.try_recv()
            && text.get(hint.range.clone()) == Some(hint.original.as_str())
            && let Some(replacement) = hint.choices.first()
        {
            text.replace_range(hint.range, replacement);
        }
        text
    }
}

pub fn start(
    proofreading: crate::proofreading::Model,
) -> (WhisperHandle, async_channel::Receiver<WhisperEvent>) {
    let state = Arc::new((
        Mutex::new(QueueState {
            dictate: VecDeque::new(),
            preview: None,
            urgent: VecDeque::new(),
            lazy: VecDeque::new(),
            queued_notes: HashSet::new(),
        }),
        Condvar::new(),
    ));
    let (tx, rx) = async_channel::unbounded();
    let worker_state = state.clone();
    thread::Builder::new()
        .name("notatnik-whisper".into())
        .spawn(move || {
            let emit = |st: WhisperState| {
                let _ = tx.send_blocking(WhisperEvent::State(st));
            };
            let backend_pref = std::env::var("NOTATNIK_WHISPER_BACKEND")
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let mut mlx_disabled = backend_pref == "whisper-cpp" || backend_pref == "cli";
            let force_mlx = backend_pref == "mlx";
            let mut mlx_worker: Option<MlxWhisperWorker> = None;
            let mut prefix = None;

            loop {
                let job = {
                    let (lock, cv) = &*worker_state;
                    let mut q = lock.lock().unwrap();
                    loop {
                        if let Some(job) = q.dictate.pop_front() {
                            break job;
                        }
                        if let Some((note_id, media_id, audio_bytes, language)) =
                            q.urgent.pop_front()
                        {
                            break WorkerJob::Note {
                                note_id,
                                media_id,
                                audio_bytes,
                                language,
                                urgent: true,
                            };
                        }
                        if let Some(job) = q.preview.take() {
                            break job;
                        }
                        if let Some((note_id, media_id, audio_bytes, language)) = q.lazy.pop_front()
                        {
                            break WorkerJob::Note {
                                note_id,
                                media_id,
                                audio_bytes,
                                language,
                                urgent: false,
                            };
                        }
                        if mlx_worker.is_some() {
                            let (guard, _) = cv.wait_timeout(q, Duration::from_secs(20)).unwrap();
                            q = guard;
                            if q.dictate.is_empty()
                                && q.urgent.is_empty()
                                && q.lazy.is_empty()
                                && mlx_worker.as_ref().is_some_and(|w| {
                                    w.last_used.elapsed().as_secs() >= MLX_WHISPER_IDLE_SECS
                                })
                                && let Some(mut w) = mlx_worker.take()
                            {
                                w.stop();
                            }
                        } else {
                            q = cv.wait(q).unwrap();
                        }
                    }
                };

                match job {
                    WorkerJob::Preview { id, pcm, current } => {
                        prefix = None;
                        if current.strong_count() == 0 {
                            continue;
                        }
                        let mut memory = sysinfo::System::new();
                        memory.refresh_memory();
                        if memory.available_memory() < 640 * 1024 * 1024 {
                            continue;
                        }
                        // Start no Whisper installation for speculative work.
                        let result = if let Some(worker) = mlx_worker.as_mut()
                            && !mlx_disabled
                            && worker.is_alive()
                        {
                            tempfile::Builder::new()
                                .suffix(".wav")
                                .tempfile()
                                .ok()
                                .and_then(|wav| {
                                    write_wav_16k_mono(wav.path(), &pcm).ok()?;
                                    worker.transcribe_wav(wav.path(), "pl").ok()
                                })
                        } else if !force_mlx && model_installed() && find_whisper_cli().is_some() {
                            transcribe_pcm16_cli(&pcm, "pl", &|_| {}).ok()
                        } else {
                            None
                        };
                        if let Some(text) = result.filter(|s| !s.trim().is_empty())
                            && current.strong_count() != 0
                        {
                            prefix = Some((
                                id,
                                pcm.len(),
                                DictatedPart::new(text, &proofreading, current),
                            ));
                        }
                    }
                    WorkerJob::Dictate {
                        id,
                        pcm,
                        language,
                        current,
                    } => {
                        emit(WhisperState::Transcribing {
                            label: if language == "en" {
                                "Transcribing dictation…".into()
                            } else {
                                "Transkrypcja dyktowania…".into()
                            },
                            progress: None,
                        });
                        // Chunk long dictation too, joining as plain flowing text (no timestamps).
                        let cached = prefix.take().filter(|(session, length, _)| {
                            *session == id && *length <= pcm.len() && language != "en"
                        });
                        let start = cached.as_ref().map_or(0, |(_, length, _)| *length);
                        let chunks = split_speech_chunks(&pcm[start..]);
                        let res = (|| -> Result<String> {
                            let mut parts = Vec::new();
                            if let Some((_, _, part)) = cached {
                                parts.push(part);
                            }
                            for (i, &(left, right)) in chunks.iter().enumerate() {
                                let seg = transcribe_pcm16(
                                    &pcm[start + left..start + right],
                                    &language,
                                    &mut mlx_worker,
                                    &mut mlx_disabled,
                                    force_mlx,
                                    &emit,
                                )?;
                                let raw = seg.trim().to_owned();
                                if !raw.is_empty() {
                                    let part = if language != "en" && i + 1 < chunks.len() {
                                        DictatedPart::new(raw, &proofreading, current.clone())
                                    } else {
                                        DictatedPart {
                                            raw,
                                            correction: None,
                                        }
                                    };
                                    parts.push(part);
                                }
                            }
                            Ok(parts
                                .into_iter()
                                .map(DictatedPart::finish)
                                .collect::<Vec<_>>()
                                .join(" "))
                        })();
                        match res {
                            Ok(text) => {
                                emit(WhisperState::Idle);
                                let _ =
                                    tx.send_blocking(WhisperEvent::DictationResult { id, text });
                            }
                            Err(err) => {
                                emit(WhisperState::Error(err.to_string()));
                                let _ = tx.send_blocking(WhisperEvent::DictationError {
                                    id,
                                    error: err.to_string(),
                                });
                            }
                        }
                    }
                    WorkerJob::Note {
                        note_id,
                        media_id,
                        audio_bytes,
                        language,
                        urgent,
                    } => {
                        if urgent {
                            emit(WhisperState::Transcribing {
                                label: if language == "en" {
                                    "Transcribing voice note…".into()
                                } else {
                                    "Transkrypcja głosówki…".into()
                                },
                                progress: Some(0),
                            });
                        }
                        let mut duration_secs = 0u32;
                        let res = decode_audio_to_16k_mono(audio_bytes).and_then(|pcm| {
                            duration_secs = ((pcm.len() as f64 / 16_000.0).round() as u32).max(1);
                            transcribe_long_pcm16(
                                &pcm,
                                &language,
                                &mut mlx_worker,
                                &mut mlx_disabled,
                                force_mlx,
                                &emit,
                                |progress, partial| {
                                    let _ = tx.send_blocking(WhisperEvent::NoteProgress {
                                        note_id: note_id.clone(),
                                        media_id: media_id.clone(),
                                        progress,
                                        partial_transcript: partial.to_owned(),
                                    });
                                },
                            )
                        });
                        {
                            let (lock, _) = &*worker_state;
                            lock.lock()
                                .unwrap()
                                .queued_notes
                                .remove(&(note_id.clone(), media_id.clone()));
                        }
                        match res {
                            Ok(transcript) => {
                                emit(WhisperState::Idle);
                                let _ = tx.send_blocking(WhisperEvent::NoteTranscript {
                                    note_id,
                                    media_id,
                                    transcript,
                                    duration_secs,
                                });
                            }
                            Err(err) => {
                                if urgent {
                                    emit(WhisperState::Error(err.to_string()));
                                } else {
                                    emit(WhisperState::Idle);
                                }
                                let _ = tx.send_blocking(WhisperEvent::NoteError {
                                    note_id,
                                    media_id,
                                    error: err.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        })
        .expect("spawn whisper worker");
    (WhisperHandle { state }, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictation_uses_ready_corrections_and_keeps_raw_text_on_deadline() {
        use crate::proofreading::{Hint, Kind, Outcome};
        let raw = "Wiem, że że wrócisz.".to_owned();
        let (sender, receiver) = async_channel::bounded(1);
        assert_eq!(
            DictatedPart {
                raw: raw.clone(),
                correction: Some(receiver.clone())
            }
            .finish(),
            raw
        );
        sender
            .try_send(Outcome::Checked(Some(Hint {
                block: 0,
                range: "Wiem, ".len().."Wiem, że że".len(),
                original: "że że".into(),
                choices: vec!["że".into()],
                kind: Kind::Grammar,
            })))
            .unwrap();
        assert_eq!(
            DictatedPart {
                raw,
                correction: Some(receiver)
            }
            .finish(),
            "Wiem, że wrócisz."
        );
    }

    #[test]
    fn cleans_whisper_timestamps_and_blank_markers() {
        let raw = "[00:00:00.000 --> 00:00:02.000]  Kup mleko i chleb.\n[BLANK_AUDIO]\n[00:00:02.000 --> 00:00:04.000] I odbierz paczkę.";
        assert_eq!(
            clean_whisper_output(raw),
            "Kup mleko i chleb. I odbierz paczkę."
        );
    }

    #[test]
    fn resamples_48k_to_16k_cleanly() {
        let input: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.6).collect();
        let out = resample_to_16k_i16(&input, 48000);
        assert_eq!(out.len(), 1600);
    }

    #[test]
    fn splits_long_audio_at_silence_valleys() {
        // 130 seconds of loud tone with a deliberate 1-second silence at 58s.
        let mut pcm = vec![9000i16; 130 * 16_000];
        for s in &mut pcm[58 * 16_000..59 * 16_000] {
            *s = 0;
        }
        let chunks = split_speech_chunks(&pcm);
        assert!(chunks.len() >= 2);
        // First boundary should land inside the quiet 58..59s window.
        let boundary = chunks[0].1;
        assert!(
            (58 * 16_000..=59 * 16_000).contains(&boundary),
            "expected cut in silence window, got sample {boundary} ({:.2}s)",
            boundary as f64 / 16_000.0
        );
    }
}
