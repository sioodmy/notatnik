use super::{SpeechState, write_wav_16k_mono};
use anyhow::{Context, Result, anyhow, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;

const MODEL_REVISION: &str = "47ae16ffe8296c615b38407145d645adf5f9e8c0";
const MODEL_REPO: &str = "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const SHERPA_VERSION: &str = "v1.13.8";
const MODEL_FILES: [(&str, u64, &str); 4] = [
    (
        "encoder.int8.onnx",
        653_312_901,
        "269c3819b33395c9a85b68afa6378d76cb52ccb2f38cb9e657285c23e0a1ebe8",
    ),
    (
        "decoder.int8.onnx",
        11_845_274,
        "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
    ),
    (
        "joiner.int8.onnx",
        6_355_277,
        "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
    ),
    (
        "tokens.txt",
        93_939,
        "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
    ),
];
const MOCK: &str = "NOTATNIK_PARAKEET_MOCK";

fn cache_root() -> PathBuf {
    env::var_os("NOTATNIK_PARAKEET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let base = directories::BaseDirs::new()
                .map(|dirs| dirs.cache_dir().to_owned())
                .unwrap_or_else(env::temp_dir);
            base.join("notatnik").join("models").join("parakeet")
        })
}

fn model_dir() -> PathBuf {
    cache_root().join(MODEL_REVISION)
}

fn file_has_size(path: &Path, size: u64) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size)
}

fn cpu_model_installed() -> bool {
    let dir = model_dir();
    MODEL_FILES
        .iter()
        .all(|(name, size, _)| file_has_size(&dir.join(name), *size))
}

pub fn model_installed() -> bool {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if macos::installed() {
        return true;
    }
    env::var(MOCK).as_deref() == Ok("1")
        || (cpu_model_installed() && cached_sherpa().is_some())
        || (ane_launcher().is_some() && cache_root().join("ane-ready").is_file())
}

fn find_command(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn ane_launcher() -> Option<PathBuf> {
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::FileTypeExt;
        let device = env::var_os("MLX_OMARCHY_ACCEL_DEV")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/dev/accel/accel0"));
        if env::var("NOTATNIK_PARAKEET_BACKEND").as_deref() == Ok("cpu")
            || env::var("MLX_OMARCHY_ANE_DEVICE").as_deref() == Ok("off")
            || !fs::metadata(device).is_ok_and(|m| m.file_type().is_char_device())
        {
            return None;
        }
        let name = "mlx-omarchy-parakeet";
        find_command(name).or_else(|| {
            let path = directories::BaseDirs::new()?
                .home_dir()
                .join(".local/bin")
                .join(name);
            path.is_file().then_some(path)
        })
    }
    #[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
    None
}

fn runtime_release() -> Option<(&'static str, u64, &'static str)> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Some((
            "linux-x64-shared-no-tts",
            24_802_494,
            "d0f96c8b65c6cd0974fada22737e337de81bc8cd2abbec2e39caf358b1eec5fc",
        )),
        ("linux", "aarch64") => Some((
            "linux-aarch64-shared-cpu",
            28_091_778,
            "4e3734f82bc1379fd91f219f5869c7e9d03b7a4f7561907d8abca4849c51a789",
        )),
        ("windows", "x86_64") => Some((
            "win-x64-shared-MT-Release-no-tts",
            23_271_851,
            "4b0a94f7b5c606b1b64a19a831c2127559e4b3d34e195465ebc7be73d9ed4783",
        )),
        ("windows", "aarch64") => Some((
            "win-arm64-shared-MT-Release-no-tts",
            21_872_501,
            "29a864324e658bef2a8b83bd3e12adae8b415a5a232d83902030e8c6efa37dbc",
        )),
        ("macos", "aarch64") => Some((
            "osx-arm64-shared-no-tts",
            18_252_168,
            "91b96512c4fa1960f8a9ed5360a6c8dda53a4b5015d0590244f14086a234557a",
        )),
        ("macos", "x86_64") => Some((
            "osx-x64-shared-no-tts",
            20_646_120,
            "03fd4cffd98b239d74b9253c270ff637661adb4d51a5a6c9e1f7486e48306db3",
        )),
        _ => None,
    }
}

fn sherpa_exe() -> String {
    format!("sherpa-onnx-offline{}", env::consts::EXE_SUFFIX)
}

fn cached_sherpa() -> Option<PathBuf> {
    let exe = sherpa_exe();
    find_command(&exe).or_else(|| {
        let (platform, _, _) = runtime_release()?;
        let path = cache_root()
            .join(format!("sherpa-onnx-{SHERPA_VERSION}-{platform}"))
            .join("bin")
            .join(exe);
        path.is_file().then_some(path)
    })
}

fn download(
    url: &str,
    parent: &Path,
    size: u64,
    checksum: &str,
    mut progress: impl FnMut(u64),
) -> Result<tempfile::NamedTempFile> {
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
        .build()
        .new_agent();
    let response = agent
        .get(url)
        .call()
        .with_context(|| format!("Pobieranie {url}"))?;
    let mut reader = response.into_body().into_reader().take(size + 1);
    let mut hasher = Sha256::new();
    let mut done = 0;
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    ensure!(
        done == size && format!("{:x}", hasher.finalize()) == checksum,
        "Nieprawidłowy rozmiar lub suma kontrolna pliku {url}"
    );
    file.flush()?;
    Ok(file)
}

fn download_state(emit: &impl Fn(SpeechState), label: &str, total: u64) -> impl FnMut(u64) {
    let mut last_pct = None;
    move |done| {
        let progress = (done * 100 / total).min(99) as u8;
        if last_pct != Some(progress) {
            last_pct = Some(progress);
            emit(SpeechState::Downloading {
                progress,
                detail: format!("{label} · {progress}%"),
            });
        }
    }
}

fn ensure_model(emit: &impl Fn(SpeechState)) -> Result<()> {
    let dir = model_dir();
    let mut progress = download_state(
        emit,
        "Pobieranie modelu Parakeet v3",
        MODEL_FILES.iter().map(|(_, size, _)| size).sum(),
    );
    let mut done = 0;
    for (name, size, checksum) in MODEL_FILES {
        let path = dir.join(name);
        if !file_has_size(&path, size) {
            progress(done);
            let url =
                format!("https://huggingface.co/{MODEL_REPO}/resolve/{MODEL_REVISION}/{name}");
            let file = download(&url, &dir, size, checksum, |bytes| progress(done + bytes))?;
            file.persist(path)?;
        }
        done += size;
    }
    Ok(())
}

fn ensure_sherpa(emit: &impl Fn(SpeechState)) -> Result<PathBuf> {
    if let Some(path) = cached_sherpa() {
        return Ok(path);
    }
    let (platform, size, checksum) =
        runtime_release().ok_or_else(|| anyhow!("Brak silnika Parakeet dla tej platformy."))?;
    let release = format!("sherpa-onnx-{SHERPA_VERSION}-{platform}");
    let url = format!(
        "https://github.com/k2-fsa/sherpa-onnx/releases/download/{SHERPA_VERSION}/{release}.tar.bz2"
    );
    let root = cache_root();
    let mut progress = download_state(emit, "Pobieranie silnika sherpa-onnx", size);
    progress(0);
    let archive = download(&url, &root, size, checksum, progress)?;
    let staging = tempfile::tempdir_in(&root)?;
    let decoder = bzip2::read::BzDecoder::new(archive.reopen()?);
    tar::Archive::new(decoder).unpack(staging.path())?;
    let extracted = staging.path().join(&release);
    let staged_exe = extracted.join("bin").join(sherpa_exe());
    ensure!(staged_exe.is_file(), "Brak sherpa-onnx-offline w archiwum.");
    let installed = root.join(release);
    if let Err(err) = fs::rename(extracted, &installed)
        && !installed.join("bin").join(sherpa_exe()).is_file()
    {
        return Err(err.into());
    }
    Ok(installed.join("bin").join(sherpa_exe()))
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.stdin(std::process::Stdio::null());
    command
}

fn command_error(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| output.status.to_string(), str::to_owned)
}

#[derive(serde::Deserialize)]
struct SherpaTranscript {
    text: String,
}

fn transcribe_cpu(exe: &Path, wav: &Path) -> Result<String> {
    let mut cmd = command(exe);
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
    let dir = model_dir();
    cmd.arg("--provider=cpu")
        .arg("--feat-dim=128")
        .arg("--model-type=nemo_transducer")
        .arg(format!("--num-threads={threads}"));
    for (flag, filename) in ["encoder", "decoder", "joiner", "tokens"]
        .into_iter()
        .zip(MODEL_FILES.map(|(name, _, _)| name))
    {
        let mut option = std::ffi::OsString::from(format!("--{flag}="));
        option.push(dir.join(filename));
        cmd.arg(option);
    }
    let output = cmd.arg(wav).output().context("Uruchamianie sherpa-onnx")?;
    ensure!(
        output.status.success(),
        "sherpa-onnx: {}",
        command_error(&output)
    );
    let transcript: SherpaTranscript =
        serde_json::from_slice(&output.stdout).context("Odczyt transkrypcji sherpa-onnx")?;
    Ok(transcript.text.trim().to_owned())
}

fn transcribe_ane(
    exe: &Path,
    wav: &Path,
    out: &Path,
    may_download: bool,
    emit: &impl Fn(SpeechState),
    progress: &impl Fn(&str),
) -> Result<String> {
    let run = || {
        command(exe)
            .env(
                "MLX_OMARCHY_PK_TRUST_CACHE",
                env::var_os("MLX_OMARCHY_PK_TRUST_CACHE").unwrap_or_else(|| "1".into()),
            )
            .arg("transcribe")
            .arg(wav)
            .arg("-o")
            .arg(out)
            .output()
    };
    let mut output = run()?;
    if may_download
        && !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("reference cache does not verify")
    {
        emit(SpeechState::Downloading {
            progress: 0,
            detail: "Pobieranie modelu Parakeet v3 dla Apple Neural Engine…".into(),
        });
        let download = command(exe).arg("download").output()?;
        ensure!(
            download.status.success(),
            "mlx-omarchy-parakeet download: {}",
            command_error(&download)
        );
        progress("Apple Neural Engine");
        output = run()?;
    }
    ensure!(
        output.status.success(),
        "mlx-omarchy-parakeet: {}",
        command_error(&output)
    );
    let text = fs::read_to_string(out.join("transcript.txt"))?;
    let cache = cache_root();
    let _ = fs::create_dir_all(&cache).and_then(|_| fs::write(cache.join("ane-ready"), []));
    Ok(text.trim().to_owned())
}

pub(super) struct Parakeet {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    macos: Option<macos::Backend>,
    ane: Option<PathBuf>,
    cpu: Option<PathBuf>,
    urgent: bool,
}

impl Parakeet {
    pub(super) fn new(urgent: bool) -> Self {
        Self {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            macos: macos::Backend::new(urgent),
            ane: ane_launcher().filter(|_| urgent || cache_root().join("ane-ready").is_file()),
            cpu: None,
            urgent,
        }
    }

    pub(super) fn transcribe(
        &mut self,
        pcm: &[i16],
        chunk: usize,
        total: usize,
        emit: &impl Fn(SpeechState),
    ) -> Result<String> {
        if env::var(MOCK).as_deref() == Ok("1") {
            return Ok(env::var("NOTATNIK_PARAKEET_MOCK_TEXT")
                .unwrap_or_else(|_| "Testowa transkrypcja.".into()));
        }
        let report_progress = |backend: &str| {
            let label = if total > 1 {
                format!("Parakeet v3 ({backend}) · {}/{total}", chunk + 1)
            } else {
                format!("Parakeet v3 ({backend})…")
            };
            emit(SpeechState::Transcribing {
                label,
                progress: (total > 1).then_some((chunk * 100 / total) as u8),
            });
        };

        let temp = tempfile::tempdir()?;
        let wav = temp.path().join("audio.wav");
        write_wav_16k_mono(&wav, pcm)?;
        let mut ane_error = None;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if let Some(backend) = &mut self.macos {
            report_progress("Core ML");
            match backend.transcribe(&wav, self.urgent, emit, &report_progress) {
                Ok(text) => return Ok(text),
                Err(err) => {
                    eprintln!("Parakeet Core ML: {err:#}");
                    self.macos = None;
                    ane_error = Some(err);
                }
            }
        }
        if let Some(exe) = &self.ane {
            report_progress("Apple Neural Engine");
            match transcribe_ane(
                exe,
                &wav,
                &temp.path().join("result"),
                self.urgent,
                emit,
                &report_progress,
            ) {
                Ok(text) => return Ok(text),
                Err(err) => {
                    eprintln!("Parakeet ANE: {err:#}");
                    self.ane = None;
                    ane_error = Some(err);
                }
            }
        }

        let cpu_result = (|| {
            if self.cpu.is_none() {
                ensure!(
                    self.urgent || (cpu_model_installed() && cached_sherpa().is_some()),
                    "Parakeet CPU wymaga pobrania modelu. Uruchom transkrypcję ręcznie."
                );
                let exe = ensure_sherpa(emit)?;
                ensure_model(emit)?;
                self.cpu = Some(exe);
            }
            report_progress("CPU");
            transcribe_cpu(self.cpu.as_deref().expect("ready sherpa-onnx"), &wav)
        })();
        match (cpu_result, ane_error) {
            (Err(cpu), Some(ane)) => Err(anyhow!("Apple Neural Engine: {ane:#}; CPU: {cpu:#}")),
            (result, _) => result,
        }
    }
}
