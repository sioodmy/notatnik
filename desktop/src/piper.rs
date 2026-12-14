//! Built-in local Piper TTS worker with effortless background provisioning.
//! Automatically provisions `piper` (via Nix on NixOS or official release archive on Linux/Windows)
//! and downloads Polish (`pl_PL-gosia-medium`) / English (`en_US-lessac-medium`) ONNX voices.

use anyhow::{Context, Result, anyhow, ensure};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const PIPER_RELEASE: &str = "2023.11.14-2";
const PIPER_RELEASE_BASE: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/";

struct VoiceSpec {
    id: &'static str,
    onnx_name: &'static str,
    json_name: &'static str,
    onnx_url: &'static str,
    json_url: &'static str,
    min_bytes: u64,
}

const VOICE_PL: VoiceSpec = VoiceSpec {
    id: "pl_PL-gosia-medium",
    onnx_name: "pl_PL-gosia-medium.onnx",
    json_name: "pl_PL-gosia-medium.onnx.json",
    onnx_url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/pl/pl_PL/gosia/medium/pl_PL-gosia-medium.onnx",
    json_url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/pl/pl_PL/gosia/medium/pl_PL-gosia-medium.onnx.json",
    min_bytes: 20 * 1024 * 1024,
};

const VOICE_EN: VoiceSpec = VoiceSpec {
    id: "en_US-lessac-medium",
    onnx_name: "en_US-lessac-medium.onnx",
    json_name: "en_US-lessac-medium.onnx.json",
    onnx_url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/lessac/medium/en_US-lessac-medium.onnx",
    json_url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/lessac/medium/en_US-lessac-medium.onnx.json",
    min_bytes: 20 * 1024 * 1024,
};

fn voice_for_lang(lang: &str) -> &'static VoiceSpec {
    if lang == "en" { &VOICE_EN } else { &VOICE_PL }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PiperState {
    Idle,
    Downloading { progress: u8, detail: String },
    Synthesizing,
    Error(String),
}

#[derive(Clone, Debug)]
pub enum PiperEvent {
    State(PiperState),
    Audio {
        utterance_id: u64,
        wav_bytes: Vec<u8>,
        envelope: Vec<f32>,
        duration_secs: f32,
    },
    Error {
        utterance_id: u64,
        error: String,
    },
}

pub fn cache_root() -> PathBuf {
    if let Ok(env) = std::env::var("NOTATNIK_PIPER_DIR")
        && !env.trim().is_empty()
    {
        return PathBuf::from(env);
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Notatnik").join("models").join("piper")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        base.join("notatnik").join("models").join("piper")
    }
}

fn runtime_dir() -> PathBuf {
    cache_root()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("piper-runtime")
}

fn exe_names() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &["piper.exe"]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &["piper", "piper-tts"]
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

fn find_piper_binary() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("NOTATNIK_PIPER_BIN") {
        let p = PathBuf::from(env);
        if is_executable(&p) {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in exe_names() {
            for c in [dir.join(name), dir.join("piper").join(name)] {
                if is_executable(&c) {
                    return Some(c);
                }
            }
        }
    }
    let rt = runtime_dir();
    for name in exe_names() {
        let nix_bin = rt.join("piper-tts").join("bin").join(name);
        if is_executable(&nix_bin) {
            return Some(nix_bin);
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
        ("linux", "x86_64") => Some("piper_linux_x86_64.tar.gz"),
        ("linux", "aarch64") => Some("piper_linux_aarch64.tar.gz"),
        ("windows", "x86_64") => Some("piper_windows_amd64.zip"),
        _ => None,
    }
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
        dest.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));
    let existing = fs::metadata(&part).map_or(0, |m| m.len());
    let agent = crate::ai_runtime::http_agent();
    let mut req = agent.get(url).header("User-Agent", "Notatnik-Piper/1.0");
    if existing > 0 {
        req = req.header("Range", &format!("bytes={existing}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(416)) if part.is_file() => {
            fs::rename(&part, dest)?;
            return Ok(());
        }
        Err(e) => return Err(anyhow!("Nie udało się pobrać pliku głosu: {e}")),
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
            anyhow::bail!("Pobieranie głosu przerwane.");
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        if last_emit.elapsed() >= Duration::from_millis(200) {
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

fn ensure_piper_binary(cancel: &AtomicBool, emit: &impl Fn(PiperState)) -> Result<PathBuf> {
    if let Some(found) = find_piper_binary() {
        return Ok(found);
    }
    let rt = runtime_dir();
    fs::create_dir_all(&rt)?;

    if find_in_path("nix").is_some() {
        emit(PiperState::Downloading {
            progress: 12,
            detail: "Przygotowywanie syntezatora Piper…".into(),
        });
        let link = rt.join("piper-tts");
        let mut cmd = Command::new("nix");
        cmd.args([
            "build",
            "--impure",
            "--out-link",
            link.to_string_lossy().as_ref(),
            "--expr",
            "with import <nixpkgs> {}; piper-tts",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if std::env::var_os("NIX_PATH").is_none() {
            cmd.env("NIX_PATH", "nixpkgs=flake:nixpkgs");
        }
        if let Ok(status) = cmd.status()
            && status.success()
            && let Some(found) = find_piper_binary()
        {
            return Ok(found);
        }
        if Path::new("/etc/NIXOS").exists() {
            anyhow::bail!("Nie udało się przygotować silnika Piper TTS przez Nix.");
        }
    }

    let asset = release_asset()
        .ok_or_else(|| anyhow!("Brak gotowego silnika Piper TTS dla tej platformy."))?;
    let archive_path = rt.join(asset);
    if !archive_path.is_file() {
        let url = format!("{PIPER_RELEASE_BASE}{asset}");
        download_resumable(&url, &archive_path, cancel, |pct, _, _| {
            emit(PiperState::Downloading {
                progress: pct / 3,
                detail: format!("Pobieranie silnika Piper ({PIPER_RELEASE}) · {pct}%"),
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
        .ok_or_else(|| anyhow!("Nie znaleziono pliku binarnego piper w archiwum."))?;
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

fn ensure_voice_model(
    lang: &str,
    cancel: &AtomicBool,
    emit: &impl Fn(PiperState),
) -> Result<(PathBuf, PathBuf)> {
    let spec = voice_for_lang(lang);
    let root = cache_root();
    let onnx = root.join(spec.onnx_name);
    let json = root.join(spec.json_name);

    let onnx_ok = fs::metadata(&onnx).is_ok_and(|m| m.is_file() && m.len() >= spec.min_bytes);
    if !onnx_ok {
        download_resumable(spec.onnx_url, &onnx, cancel, |pct, done, total| {
            let mb_done = done as f64 / (1024.0 * 1024.0);
            let mb_total = if total > 0 {
                total as f64 / (1024.0 * 1024.0)
            } else {
                63.0
            };
            emit(PiperState::Downloading {
                progress: pct,
                detail: format!(
                    "Pobieranie głosu Piper ({}) · {mb_done:.0}/{mb_total:.0} MB",
                    spec.id
                ),
            });
        })?;
    }
    let json_ok = fs::metadata(&json).is_ok_and(|m| m.is_file() && m.len() > 32);
    if !json_ok {
        download_resumable(spec.json_url, &json, cancel, |_, _, _| {})?;
    }
    ensure!(
        fs::metadata(&onnx).is_ok_and(|m| m.len() >= spec.min_bytes),
        "Pobrany model głosu Piper jest niekompletny."
    );
    Ok((onnx, json))
}

/// Strip Markdown formatting so Piper speaks clean, natural prose.
pub fn clean_for_speech(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut in_code_fence = false;
    for raw_line in markdown.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || trimmed.is_empty() {
            continue;
        }
        // Strip leading Markdown list / heading / blockquote markers
        let mut s = trimmed
            .trim_start_matches('#')
            .trim_start_matches('>')
            .trim();
        if let Some(rest) = s
            .strip_prefix("- [x] ")
            .or_else(|| s.strip_prefix("- [X] "))
            .or_else(|| s.strip_prefix("- [ ] "))
            .or_else(|| s.strip_prefix("- "))
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("• "))
        {
            s = rest.trim();
        }
        // Clean inline formatting markers (`**`, `__`, `~~`, backticks)
        let mut clean = String::with_capacity(s.len());
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '['
                && let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']')
            {
                let close_idx = i + 1 + close_br;
                if close_idx + 1 < chars.len()
                    && chars[close_idx + 1] == '('
                    && let Some(close_par) = chars[close_idx + 2..].iter().position(|&c| c == ')')
                {
                    for &c in &chars[i + 1..close_idx] {
                        clean.push(c);
                    }
                    i = close_idx + 2 + close_par + 1;
                    continue;
                }
            }
            let c = chars[i];
            if matches!(c, '*' | '_' | '`' | '~') {
                i += 1;
                continue;
            }
            clean.push(c);
            i += 1;
        }
        let clean = clean.trim();
        if !clean.is_empty() {
            if !out.is_empty() {
                if !out.ends_with(['.', '!', '?', ':', ';']) {
                    out.push('.');
                }
                out.push(' ');
            }
            out.push_str(clean);
        }
    }
    out.trim().to_owned()
}

/// Split spoken text into responsive chunks so speech begins quickly.
pub fn split_speech_chunks(text: &str) -> Vec<String> {
    let cleaned = clean_for_speech(text);
    if cleaned.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for ch in cleaned.chars() {
        cur.push(ch);
        let is_sentence_end = matches!(ch, '.' | '!' | '?');
        if (is_sentence_end && cur.len() >= 28)
            || (cur.len() >= 180 && matches!(ch, ',' | ';' | ':'))
        {
            let trimmed = cur.trim().to_owned();
            if !trimmed.is_empty() {
                chunks.push(trimmed);
            }
            cur.clear();
        }
    }
    let rest = cur.trim().to_owned();
    if !rest.is_empty() {
        chunks.push(rest);
    }
    chunks
}

/// Extract a ~30 fps RMS amplitude envelope (0.0..=1.0) and duration from a PCM16 WAV buffer.
pub fn analyze_wav_envelope(wav: &[u8]) -> (Vec<f32>, f32) {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return (vec![0.25; 16], 0.5);
    }
    let channels = u16::from_le_bytes([wav[22], wav[23]]).max(1) as usize;
    let sample_rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]).max(8000) as usize;
    // Locate "data" chunk
    let mut pos = 12usize;
    let mut data_slice: &[u8] = &[];
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size =
            u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        pos += 8;
        if id == b"data" {
            let end = (pos + size).min(wav.len());
            data_slice = &wav[pos..end];
            break;
        }
        pos = pos.saturating_add(size);
    }
    if data_slice.len() < 2 {
        return (vec![0.2; 12], 0.4);
    }
    let total_frames = data_slice.len() / (2 * channels);
    let duration_secs = total_frames as f32 / sample_rate as f32;
    let frame_step = (sample_rate / 30).max(1); // 30 Hz envelope frames
    let bytes_per_step = frame_step * channels * 2;
    let mut env = Vec::with_capacity(total_frames / frame_step + 1);
    for chunk in data_slice.chunks(bytes_per_step.max(2)) {
        let mut sum_sq = 0.0f64;
        let mut count = 0usize;
        for sample_bytes in chunk.as_chunks::<2>().0 {
            let s = i16::from_le_bytes([sample_bytes[0], sample_bytes[1]]) as f64 / 32768.0;
            sum_sq += s * s;
            count += 1;
        }
        let rms = if count > 0 {
            (sum_sq / count as f64).sqrt() as f32
        } else {
            0.0
        };
        // Perceptual boost so speech envelope reads clearly on Sputnik animations
        env.push((rms * 3.4).min(1.0));
    }
    (env, duration_secs)
}

fn mock_wav_bytes() -> Vec<u8> {
    let sample_rate = 22050u32;
    let total = (sample_rate / 2) as usize; // 0.5s soft sine
    let data_bytes = (total * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..total {
        let t = i as f32 / sample_rate as f32;
        let env = (t * 6.0).min(1.0) * ((0.5 - t) * 6.0).clamp(0.0, 1.0);
        let s = ((t * 440.0 * std::f32::consts::TAU).sin() * 6000.0 * env) as i16;
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn synthesize_chunk(
    text: &str,
    lang: &str,
    cancel: &AtomicBool,
    emit: &impl Fn(PiperState),
) -> Result<(Vec<u8>, Vec<f32>, f32)> {
    if std::env::var("NOTATNIK_PIPER_MOCK").as_deref() == Ok("1") {
        let wav = mock_wav_bytes();
        let (env, dur) = analyze_wav_envelope(&wav);
        return Ok((wav, env, dur));
    }
    let binary = ensure_piper_binary(cancel, emit)?;
    let (model, config) = ensure_voice_model(lang, cancel, emit)?;
    if cancel.load(Ordering::SeqCst) {
        anyhow::bail!("Przerwano syntezę mowy.");
    }
    emit(PiperState::Synthesizing);

    let tmp = tempfile::Builder::new().suffix(".wav").tempfile()?;
    let mut cmd = Command::new(&binary);
    cmd.args([
        "--model",
        model.to_string_lossy().as_ref(),
        "--config",
        config.to_string_lossy().as_ref(),
        "--output_file",
        tmp.path().to_string_lossy().as_ref(),
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());

    // Ensure Piper finds its bundled shared libraries (libespeak-ng, libonnxruntime) beside the binary.
    if let Some(dir) = binary.parent() {
        #[cfg(target_os = "linux")]
        {
            let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            let combined = if existing.is_empty() {
                dir.to_string_lossy().into_owned()
            } else {
                format!("{}:{existing}", dir.display())
            };
            cmd.env("LD_LIBRARY_PATH", combined);
        }
        let espeak = dir.join("espeak-ng-data");
        if espeak.is_dir() {
            cmd.args(["--espeak_data", espeak.to_string_lossy().as_ref()]);
        }
    }

    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Nie udało się uruchomić {}", binary.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!(
            "Piper TTS błąd: {}",
            stderr.lines().last().unwrap_or("nieznany błąd")
        );
    }
    let wav = fs::read(tmp.path())?;
    ensure!(wav.len() > 44, "Piper nie wygenerował dźwięku.");
    let (env, dur) = analyze_wav_envelope(&wav);
    Ok((wav, env, dur))
}

struct SpeakJob {
    utterance_id: u64,
    text: String,
    language: String,
    warmup_only: bool,
}

#[derive(Clone)]
pub struct PiperHandle {
    queue: Arc<(Mutex<VecDeque<SpeakJob>>, Condvar)>,
    epoch: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl PiperHandle {
    pub fn warmup(&self, language: String) {
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap();
        if q.is_empty() {
            q.push_back(SpeakJob {
                utterance_id: self.epoch.load(Ordering::SeqCst),
                text: String::new(),
                language,
                warmup_only: true,
            });
            cv.notify_one();
        }
    }

    pub fn speak(&self, text: String, language: String) -> u64 {
        let id = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel.store(false, Ordering::SeqCst);
        let chunks = split_speech_chunks(&text);
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap();
        q.clear();
        for chunk in chunks {
            q.push_back(SpeakJob {
                utterance_id: id,
                text: chunk,
                language: language.clone(),
                warmup_only: false,
            });
        }
        cv.notify_one();
        id
    }

    pub fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.cancel.store(true, Ordering::SeqCst);
        let (lock, _) = &*self.queue;
        lock.lock().unwrap().clear();
    }
}

pub fn start() -> (PiperHandle, async_channel::Receiver<PiperEvent>) {
    let queue = Arc::new((Mutex::new(VecDeque::<SpeakJob>::new()), Condvar::new()));
    let epoch = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = async_channel::unbounded();

    let worker_q = queue.clone();
    let worker_epoch = epoch.clone();
    let worker_cancel = cancel.clone();
    thread::Builder::new()
        .name("notatnik-piper".into())
        .spawn(move || {
            let emit = |st: PiperState| {
                let _ = tx.send_blocking(PiperEvent::State(st));
            };
            loop {
                let job = {
                    let (lock, cv) = &*worker_q;
                    let mut q = lock.lock().unwrap();
                    while q.is_empty() {
                        q = cv.wait(q).unwrap();
                    }
                    q.pop_front().unwrap()
                };
                if job.warmup_only {
                    worker_cancel.store(false, Ordering::SeqCst);
                    let res = ensure_piper_binary(&worker_cancel, &emit)
                        .and_then(|_| ensure_voice_model(&job.language, &worker_cancel, &emit));
                    match res {
                        Ok(_) => emit(PiperState::Idle),
                        Err(e) => emit(PiperState::Error(e.to_string())),
                    }
                    continue;
                }
                if job.utterance_id != worker_epoch.load(Ordering::SeqCst) {
                    continue;
                }
                match synthesize_chunk(&job.text, &job.language, &worker_cancel, &emit) {
                    Ok((wav_bytes, envelope, duration_secs)) => {
                        if job.utterance_id == worker_epoch.load(Ordering::SeqCst) {
                            emit(PiperState::Idle);
                            if tx
                                .send_blocking(PiperEvent::Audio {
                                    utterance_id: job.utterance_id,
                                    wav_bytes,
                                    envelope,
                                    duration_secs,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        if job.utterance_id == worker_epoch.load(Ordering::SeqCst) {
                            emit(PiperState::Error(err.to_string()));
                            let _ = tx.send_blocking(PiperEvent::Error {
                                utterance_id: job.utterance_id,
                                error: err.to_string(),
                            });
                        }
                    }
                }
            }
        })
        .expect("spawn piper worker");

    (
        PiperHandle {
            queue,
            epoch,
            cancel,
        },
        rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_markdown_and_splits_sentences() {
        let md = "### Plan na czwartek\n- [ ] **Dentysta** o 14:00\n- Kupić `mleko` oraz [chleb](https://example.com)!\n```rust\nfn x(){}\n```\nWszystko gotowe.";
        let clean = clean_for_speech(md);
        assert!(clean.contains("Plan na czwartek"));
        assert!(clean.contains("Dentysta o 14:00"));
        assert!(!clean.contains("**"));
        assert!(!clean.contains("fn x"));
        let chunks = split_speech_chunks(md);
        assert!(chunks.len() >= 2);
    }

    #[test]
    fn analyzes_mock_wav_envelope() {
        let wav = mock_wav_bytes();
        let (env, dur) = analyze_wav_envelope(&wav);
        assert!(dur > 0.45 && dur < 0.55);
        assert!(!env.is_empty());
        assert!(env.iter().any(|&v| v > 0.05));
    }
}
