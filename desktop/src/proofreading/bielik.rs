use super::{Hint, Kind, Slice, prose_token, words};
use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    mpsc::{self, RecvTimeoutError, SyncSender},
};
use std::time::{Duration, Instant};

const HIDDEN: u8 = 255;
const MODEL: Asset = Asset {
    name: "Bielik-1.5B-v3.0-Instruct-Q4_K_M.gguf",
    bytes: 972_797_408,
    sha256: "ea9cc250a6c65718c290fd963d8e3237b924ccfc7632f20a6127bba5904a50d9",
};
const MODEL_BASE: &str = "https://huggingface.co/second-state/Bielik-1.5B-v3.0-Instruct-GGUF/resolve/6c316d2be07dee472901150c3f3e9d4f725a4706/";
const RUNTIME_BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b13171/";
const IDLE: Duration = Duration::from_secs(90);
const MLX_BASE: &str = "https://huggingface.co/speakleash/Bielik-1.5B-v3.0-Instruct-MLX-4bit/resolve/0dd6f53f351de3bee0c1714242980bd2f0002a07/";
const MLX_FILES: [Asset; 6] = [
    Asset {
        name: "config.json",
        bytes: 885,
        sha256: "dee1d1477a66d8a4c5acbd83ff341aab9abb4aec9bb75365bba958fa50161ac8",
    },
    Asset {
        name: "tokenizer.json",
        bytes: 1_976_682,
        sha256: "04d51130a7b0d9413e7f12a4ebcaa56d687c0e09fdea2d9cd5bffa50375e4187",
    },
    Asset {
        name: "tokenizer_config.json",
        bytes: 2010,
        sha256: "f5379a9a7d1eb9ea16f1d2bca96ce84c1eda13676c096835546f4105dc22f04f",
    },
    Asset {
        name: "special_tokens_map.json",
        bytes: 671,
        sha256: "6651158389d4e507d71d4b4eb2f8aa2e53a619f26fe10a490aaf347dfd956adb",
    },
    Asset {
        name: "chat_template.jinja",
        bytes: 209,
        sha256: "a805e50fed68938a076b07e2e602639611b50b1ced0e50f11eb92f1ba25be4dc",
    },
    Asset {
        name: "model.safetensors",
        bytes: 1_134_244_120,
        sha256: "18203254b983eb43ea46a8950b2ac43d782fd64c724446475f4f5387b8b16c2a",
    },
];
const RETRY: Duration = Duration::from_secs(120);
const DICTATION_PROMPT: &str = "Popraw zapis wypowiedzi po polsku. Usuń tylko zająknięcie (np. przypadkowo powtórzone słowo) lub oczywisty przekręcony przez rozpoznawanie mowy wyraz, jeśli znaczenie wynika ze zdania. Zachowaj dokładnie treść, kolejność, imiona, liczby i naturalny styl wypowiedzi. W razie wątpliwości przepisz bez zmian. Zwróć wyłącznie poprawione zdanie.";
const PROMPT: &str = "Popraw błędy gramatyczne i interpunkcyjne w zdaniu. Jeśli zdanie jest poprawne, przepisz je bez zmian. Zachowaj słownictwo i sens. Zwróć tylko zdanie, bez komentarza.";

struct Asset {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

fn runtime_asset() -> Result<Asset> {
    let (name, bytes, sha256) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => (
            "llama-b13171-bin-ubuntu-arm64.tar.gz",
            19_460_825,
            "3e4742f96a224d3e28f5eddb9e35dbe69927e63f9abde50fd42231038c4e237d",
        ),
        ("linux", "x86_64") => (
            "llama-b13171-bin-ubuntu-x64.tar.gz",
            23_947_989,
            "9dfd06783e12d2d03db426fa77497f380acea847b8b3ce1c24b9d6b11b401e9b",
        ),
        ("windows", "aarch64") => (
            "llama-b13171-bin-win-cpu-arm64.zip",
            13_681_975,
            "ce9979d10ef19cda45ffcec16fe32ccb390ab25b3316ddf2ccf4246cbbd12c98",
        ),
        ("windows", "x86_64") => (
            "llama-b13171-bin-win-cpu-x64.zip",
            25_741_203,
            "5d91f747a77f5418ba825ec7f6b7a51c31fdbada720a51ad6ba3c3982525fbef",
        ),
        _ => bail!("Platform has no bundled llama.cpp release"),
    };
    Ok(Asset {
        name,
        bytes,
        sha256,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Ready,
    Thinking(Instant),
    Found(Instant, Option<Instant>),
}

struct State {
    progress: AtomicU8,
    paused: AtomicBool,
    shutdown: AtomicBool,
    disabled: AtomicBool,
    mlx: Option<PathBuf>,
    mlx_failed: AtomicBool,
    process: Mutex<Weak<Mutex<Child>>>,
    activity: Mutex<Option<Activity>>,
    changed: async_channel::Sender<()>,
}

impl State {
    fn activity(&self, mut next: Option<Activity>) {
        let mut current = self.activity.lock().unwrap();
        if self.disabled.load(Relaxed) || self.shutdown.load(Relaxed) {
            next = None;
        }
        // Keep the spinner bounded even when several sentences are queued.
        if let (Some(Activity::Thinking(before)), Some(Activity::Thinking(now))) = (*current, next)
            && now.duration_since(before) < Duration::from_secs(3)
        {
            return;
        }
        if let (
            Some(Activity::Found(before, _)),
            Some(Activity::Thinking(now) | Activity::Found(now, _)),
        ) = (*current, next)
            && now.duration_since(before) < Duration::from_millis(640)
        {
            return;
        }
        if let (Some(Activity::Thinking(start)), Some(Activity::Found(at, _))) = (*current, next) {
            next = Some(Activity::Found(at, Some(start)));
        }
        if *current != next {
            *current = next;
            let _ = self.changed.try_send(());
        }
    }

    fn stop_process(&self) {
        if let Some(process) = self.process.lock().unwrap().upgrade() {
            let _ = process.lock().unwrap().kill();
        }
        self.activity(None);
    }

    fn progress(&self, new: u8) {
        if self.progress.swap(new, Relaxed) != new {
            let _ = self.changed.try_send(());
        }
    }

    fn check(&self) -> Result<()> {
        ensure!(
            !self.paused.load(Relaxed)
                && !self.shutdown.load(Relaxed)
                && !self.disabled.load(Relaxed),
            "Download paused"
        );
        Ok(())
    }
}

struct Job {
    input: Slice,
    current: Weak<()>,
    answer: async_channel::Sender<Outcome>,
    deadline: Option<Instant>,
}

pub enum Outcome {
    Checked(Option<Hint>),
    Unavailable,
}

#[derive(Clone)]
pub struct Model {
    jobs: SyncSender<Job>,
    state: Arc<State>,
}

impl Model {
    pub fn start() -> (Self, async_channel::Receiver<()>) {
        let (jobs, queue) = mpsc::sync_channel(1);
        let (changed, events) = async_channel::bounded(1);
        let state = Arc::new(State {
            progress: AtomicU8::new(HIDDEN),
            paused: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            disabled: AtomicBool::new(false),
            mlx: crate::whisper::find_mlx_omarchy(),
            mlx_failed: AtomicBool::new(false),
            process: Mutex::new(Weak::new()),
            activity: Mutex::new(None),
            changed,
        });
        let worker_state = state.clone();
        let _ = std::thread::Builder::new()
            .name("bielik".into())
            .spawn(move || {
                run(queue, &worker_state);
            });
        (Self { jobs, state }, events)
    }

    pub fn download_progress(&self) -> Option<u8> {
        let value = self.state.progress.load(Relaxed);
        (value != HIDDEN && !self.state.paused.load(Relaxed)).then_some(value)
    }

    pub fn pause_download(&self) {
        self.state.paused.store(true, Relaxed);
        self.state.progress(HIDDEN);
    }

    pub fn activity(&self) -> Option<Activity> {
        *self.state.activity.lock().unwrap()
    }

    pub fn disable(&self) {
        self.state.disabled.store(true, Relaxed);
        self.state.progress(HIDDEN);
        self.state.stop_process();
    }

    pub fn dictation_available(&self) -> bool {
        !self.state.shutdown.load(Relaxed)
            && !self.state.disabled.load(Relaxed)
            && (self.activity().is_some()
                || cache().ok().is_some_and(|root| {
                    if self.state.mlx.is_some() && !self.state.mlx_failed.load(Relaxed) {
                        mlx_cached(&root)
                    } else {
                        model_cached(&root)
                    }
                }))
    }

    pub fn polish_dictation(
        &self,
        text: &str,
        current: Weak<()>,
    ) -> Option<async_channel::Receiver<Outcome>> {
        if current.strong_count() == 0 || !self.dictation_available() {
            return None;
        }
        let source = Slice {
            block: 0,
            start: 0,
            text: text.chars().take(900).collect(),
        };
        let input = sentences(&source)
            .filter(|s| s.text.len() <= 245)
            .max_by_key(|s| {
                let tokens: Vec<_> = words(&s.text)
                    .map(|(_, word)| word.to_lowercase())
                    .collect();
                let stutter = tokens.windows(2).any(|w| w[0] == w[1]);
                (stutter, std::cmp::Reverse(s.start))
            })?;
        let (answer, response) = async_channel::bounded(1);
        let deadline = Some(Instant::now() + Duration::from_secs(8));
        self.jobs
            .try_send(Job {
                input,
                current,
                answer,
                deadline,
            })
            .ok()?;
        Some(response)
    }

    pub fn shutdown(&self) {
        self.state.shutdown.store(true, Relaxed);
        self.state.stop_process();
    }

    pub fn check(
        &self,
        input: Slice,
        current: Weak<()>,
    ) -> Option<async_channel::Receiver<Outcome>> {
        self.state.check().ok()?;
        let (answer, response) = async_channel::bounded(1);
        self.jobs
            .try_send(Job {
                input,
                current,
                answer,
                deadline: None,
            })
            .ok()?;
        Some(response)
    }
}

fn run(queue: mpsc::Receiver<Job>, state: &State) {
    let mut server = None;
    let mut mlx = state.mlx.as_deref();
    let mut retry_at = Instant::now();
    loop {
        if state.shutdown.load(Relaxed) || state.disabled.load(Relaxed) {
            break;
        }
        let job = match queue.recv_timeout(if server.is_some() {
            IDLE
        } else {
            Duration::from_secs(2)
        }) {
            Ok(job) => job,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                server = None;
                state.activity(None);
                continue;
            }
        };
        let outcome = if job.current.strong_count() == 0
            || job.expired()
            || state.check().is_err()
            || Instant::now() < retry_at
        {
            Outcome::Unavailable
        } else {
            if server.is_none() {
                server = start_backend(&mut mlx, &job, state).ok();
                state.progress(HIDDEN);
                if server.is_some() {
                    state.activity(Some(Activity::Ready));
                } else if job.deadline.is_none() {
                    retry_at = Instant::now()
                        + if job.current.strong_count() == 0 {
                            Duration::from_secs(2)
                        } else {
                            RETRY
                        };
                }
            }
            if let Some(active) = &server
                && job.current.strong_count() != 0
                && !job.expired()
                && state.check().is_ok()
            {
                if job.deadline.is_none() {
                    state.activity(Some(Activity::Thinking(Instant::now())));
                }
                match active.correct(&job.input, job.deadline) {
                    Ok(result) if state.check().is_ok() => {
                        if result.is_some()
                            && job.deadline.is_none()
                            && job.current.strong_count() != 0
                        {
                            state.activity(Some(Activity::Found(Instant::now(), None)));
                        }
                        Outcome::Checked(result)
                    }
                    _ => {
                        server = None;
                        state.activity(None);
                        if job.deadline.is_none() {
                            retry_at = Instant::now() + RETRY;
                        }
                        Outcome::Unavailable
                    }
                }
            } else {
                Outcome::Unavailable
            }
        };
        let _ = job.answer.try_send(outcome);
    }
    drop(server);
    state.activity(None);
}

impl Job {
    fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }
}

fn start_backend(mlx: &mut Option<&Path>, job: &Job, state: &State) -> Result<Server> {
    let root = cache()?;
    let local = job.deadline.is_some();
    let start = |backend: Backend| {
        ensure!(
            job.current.strong_count() != 0 && !job.expired(),
            "Editor moved on"
        );
        state.check()?;
        Server::start(backend, state, job.deadline)
    };
    if let Some(binary) = *mlx {
        ensure!(!local || mlx_cached(&root), "MLX model is not cached");
        let backend = prepare_mlx(&root, binary, local, state)?;
        let result = start(backend);
        if result.is_ok() || local || job.current.strong_count() == 0 || state.check().is_err() {
            return result;
        }
        *mlx = None;
        state.mlx_failed.store(true, Relaxed);
    }
    let backend = if local {
        prepare_local(&root)?
    } else {
        prepare(&root, state)?
    };
    start(backend)
}

fn cache() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let path = directories::BaseDirs::new().map(|d| d.cache_dir().join("Notatnik"));
    #[cfg(not(target_os = "windows"))]
    let path = directories::BaseDirs::new().map(|d| d.cache_dir().join("notatnik"));
    Ok(path.context("No user cache")?.join("models"))
}

fn model_cached(root: &Path) -> bool {
    fs::metadata(root.join("bielik").join(MODEL.name))
        .is_ok_and(|m| m.is_file() && m.len() == MODEL.bytes)
}

enum Backend {
    Mlx { binary: PathBuf, model: PathBuf },
    Gguf { binary: PathBuf, model: PathBuf },
}

fn mlx_cached(root: &Path) -> bool {
    MLX_FILES.iter().all(|asset| {
        fs::metadata(root.join("bielik-mlx-4bit").join(asset.name))
            .is_ok_and(|m| m.is_file() && m.len() == asset.bytes)
    })
}

fn download_lock(directory: &Path) -> Result<File> {
    fs::create_dir_all(directory)?;
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("download.lock"))?;
    guard.try_lock()?;
    Ok(guard)
}

fn prepare_mlx(root: &Path, binary: &Path, local: bool, state: &State) -> Result<Backend> {
    let model = root.join("bielik-mlx-4bit");
    if !local && !mlx_cached(root) {
        let _guard = download_lock(&model)?;
        for (i, asset) in MLX_FILES.iter().enumerate() {
            let from = u8::try_from(i).unwrap_or_default();
            let to = if i + 1 == MLX_FILES.len() {
                99
            } else {
                from + 1
            };
            install_asset(state, &model, MLX_BASE, asset, from, to)?;
        }
    }
    ensure!(mlx_cached(root), "MLX model is not cached");
    Ok(Backend::Mlx {
        binary: binary.to_owned(),
        model,
    })
}

fn prepare_local(root: &Path) -> Result<Backend> {
    ensure!(model_cached(root), "Bielik is not cached");
    let model_dir = root.join("bielik");
    let binary = binary_inside(&model_dir.join("llama-cpp-b13171"))
        .or_else(|| find_runtime(root))
        .context("No local llama-server")?;
    Ok(Backend::Gguf {
        binary,
        model: model_dir.join(MODEL.name),
    })
}

fn prepare(root: &Path, state: &State) -> Result<Backend> {
    let directory = root.join("bielik");
    let _guard = download_lock(&directory)?;
    let model = install_asset(state, &directory, MODEL_BASE, &MODEL, 0, 97)?;
    let binary = find_runtime(root).map_or_else(|| install_runtime(state, &directory), Ok)?;
    Ok(Backend::Gguf { binary, model })
}

fn network_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(Duration::from_secs(8)))
        .timeout_recv_body(Some(Duration::from_secs(60 * 45)))
        .build()
        .new_agent()
}

fn install_asset(
    state: &State,
    directory: &Path,
    base: &str,
    asset: &Asset,
    from: u8,
    to: u8,
) -> Result<PathBuf> {
    let dest = directory.join(asset.name);
    if fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == asset.bytes) {
        return Ok(dest);
    }
    let part = directory.join(format!("{}.part", asset.name));
    let mut done = fs::metadata(&part).map_or(0, |m| m.len());
    state.check()?;
    if done != asset.bytes {
        let agent = network_agent();
        let url = format!("{base}{}", asset.name);
        let mut req = agent.get(&url).header("Accept-Encoding", "identity");
        if done > 0 && done < asset.bytes {
            req = req.header("Range", &format!("bytes={done}-"));
        }
        let progress =
            |n: u64| from + (n.min(asset.bytes) * u64::from(to - from) / asset.bytes) as u8;
        state.progress(progress(done));
        let resp = req.call()?;
        state.check()?;
        let mut file = if resp.status() == 206 {
            let range = format!("bytes {done}-{}/{}", asset.bytes - 1, asset.bytes);
            ensure!(
                resp.headers()
                    .get("content-range")
                    .and_then(|value| value.to_str().ok())
                    == Some(&range),
                "Unexpected download range"
            );
            OpenOptions::new().append(true).open(&part)?
        } else {
            done = 0;
            File::create(&part)?
        };
        let mut reader = resp.into_body().into_reader();
        let mut buffer = vec![0; 128 * 1024];
        let mut last_update = Instant::now();
        while done < asset.bytes {
            state.check()?;
            let n = reader.read(&mut buffer)?;
            ensure!(
                n > 0 && done + n as u64 <= asset.bytes,
                "Incomplete download"
            );
            file.write_all(&buffer[..n])?;
            done += n as u64;
            if last_update.elapsed() >= Duration::from_millis(240) || done == asset.bytes {
                state.progress(progress(done));
                last_update = Instant::now();
            }
        }
        file.sync_all()?;
    }

    let mut reader = File::open(&part)?;
    let mut checksum = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        state.check()?;
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        checksum.update(&buffer[..n]);
    }
    drop(reader);
    if format!("{:x}", checksum.finalize()) != asset.sha256 {
        fs::remove_file(&part)?;
        bail!("Download checksum mismatch");
    }
    state.check()?;
    fs::rename(&part, &dest)?;
    Ok(dest)
}

const EXE: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

fn find_runtime(cache: &Path) -> Option<PathBuf> {
    let ocr = cache.join("ocr-runtime");
    std::env::var_os("NOTATNIK_LLAMA_SERVER")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            [
                ocr.join("llama-cpp").join("bin").join(EXE),
                ocr.join("binary.txt"),
            ]
            .into_iter()
            .filter_map(|path| {
                if path.ends_with("binary.txt") {
                    fs::read_to_string(path)
                        .ok()
                        .map(|s| PathBuf::from(s.trim()))
                } else {
                    Some(path)
                }
            }),
        )
        .chain(std::env::var_os("PATH").into_iter().flat_map(|paths| {
            std::env::split_paths(&paths)
                .map(|p| p.join(EXE))
                .collect::<Vec<_>>()
        }))
        .find(|path| path.is_absolute() && path.is_file())
}

fn install_runtime(state: &State, root: &Path) -> Result<PathBuf> {
    let asset = runtime_asset()?;
    let dir = root.join("llama-cpp-b13171");
    if let Some(binary) = binary_inside(&dir) {
        return Ok(binary);
    }
    let archive = install_asset(state, root, RUNTIME_BASE, &asset, 97, 99)?;
    let unpack = tempfile::tempdir_in(root)?;
    if cfg!(windows) {
        zip::ZipArchive::new(File::open(&archive)?)?.extract(unpack.path())?;
    } else {
        tar::Archive::new(GzDecoder::new(File::open(&archive)?)).unpack(unpack.path())?;
    }
    state.check()?;
    let relative = binary_inside(unpack.path())
        .context("llama-server not in release")?
        .strip_prefix(unpack.path())?
        .to_owned();
    fs::rename(unpack.path(), &dir)?;
    let _ = fs::remove_file(archive);
    Ok(dir.join(relative))
}

fn binary_inside(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join(EXE);
    if direct.is_file() {
        return Some(direct);
    }
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(EXE))
        .find(|path| path.is_file())
}

struct Server {
    process: Arc<Mutex<Child>>,
    url: String,
    key: String,
    http: ureq::Agent,
    #[cfg(windows)]
    _job: windows_job::Job,
}

impl Server {
    fn start(backend: Backend, state: &State, deadline: Option<Instant>) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let key = uuid::Uuid::new_v4().simple().to_string();
        let _script;
        let mut command = match backend {
            Backend::Mlx { binary, model } => {
                let mut file = tempfile::Builder::new().suffix(".py").tempfile()?;
                file.write_all(include_bytes!("bielik_mlx.py"))?;
                file.flush()?;
                let mut command = Command::new(binary);
                command
                    .arg(file.path())
                    .arg(model)
                    .arg(port.to_string())
                    .arg(&key);
                _script = file;
                command
            }
            Backend::Gguf { binary, model } => {
                let mut command = Command::new(binary);
                for (name, _) in std::env::vars_os() {
                    if name.to_string_lossy().starts_with("LLAMA_ARG_") {
                        command.env_remove(name);
                    }
                }
                command.arg("-m").arg(model).args([
                    "--host",
                    "127.0.0.1",
                    "--port",
                    &port.to_string(),
                    "--api-key",
                    &key,
                    "--no-webui",
                    "-c",
                    "1024",
                    "-np",
                    "1",
                    "-t",
                    "2",
                    "-tb",
                    "2",
                    "-ngl",
                    "0",
                ]);
                command
            }
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id();
            // The child must exit even if the UI process is terminated during inference.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() as u32 != parent {
                        return Err(io::Error::other("Sputnik already exited"));
                    }
                    libc::nice(8);
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        let job = windows_job::Job::new(&mut command)?;
        let process = command.spawn()?;
        #[cfg(windows)]
        let process = {
            let mut process = process;
            if let Err(error) = job.assign(&process) {
                let _ = process.kill();
                let _ = process.wait();
                return Err(error.into());
            }
            process
        };
        #[cfg(target_os = "linux")]
        let _ = fs::write(format!("/proc/{}/oom_score_adj", process.id()), "650");
        let server = Self {
            process: Arc::new(Mutex::new(process)),
            url: format!("http://127.0.0.1:{port}"),
            key,
            http: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_connect(Some(Duration::from_millis(500)))
                .timeout_global(Some(Duration::from_secs(25)))
                .build()
                .new_agent(),
            #[cfg(windows)]
            _job: job,
        };
        {
            let mut active = state.process.lock().unwrap();
            state.check()?;
            *active = Arc::downgrade(&server.process);
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(40) {
            state.check()?;
            ensure!(
                deadline.is_none_or(|deadline| Instant::now() < deadline),
                "Dictation deadline"
            );
            if server.process.lock().unwrap().try_wait()?.is_some() {
                bail!("Bielik exited during startup");
            }
            if server
                .http
                .get(format!("{}/health", server.url))
                .header("Authorization", &format!("Bearer {}", server.key))
                .config()
                .timeout_global(Some(Duration::from_millis(500)))
                .build()
                .call()
                .is_ok()
            {
                return Ok(server);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        bail!("llama-server startup timed out")
    }

    fn correct(&self, input: &Slice, deadline: Option<Instant>) -> Result<Option<Hint>> {
        let dictation = deadline.is_some();
        let timeout = deadline.map_or(Duration::from_secs(25), |d| {
            d.saturating_duration_since(Instant::now())
        });
        let body = json!({
            "messages": [
                {"role":"system","content":if dictation { DICTATION_PROMPT } else { PROMPT }},
                {"role":"user","content":input.text},
            ],
            "temperature":0, "max_tokens":if dictation { 115 } else { 240 }, "stream":false,
        });
        let mut response = self
            .http
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Authorization", &format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(timeout))
            .build()
            .send(body.to_string().as_bytes())?;
        let mut output = String::new();
        response
            .body_mut()
            .as_reader()
            .take(32 * 1024)
            .read_to_string(&mut output)?;
        let result: Value = serde_json::from_str(&output)?;
        let choice = &result["choices"][0];
        let corrected = choice["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim();
        if choice["finish_reason"] != "stop" {
            return Ok(None);
        }
        let corrected = corrected
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(corrected);
        Ok(if dictation {
            dictation_edit(input, corrected)
        } else {
            valid_edit(input, corrected)
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let mut process = self.process.lock().unwrap();
        let _ = process.kill();
        let _ = process.wait();
    }
}

pub fn sentences(slice: &Slice) -> impl Iterator<Item = Slice> + '_ {
    let mut begin = 0;
    slice
        .text
        .match_indices(['.', '!', '?'])
        .filter_map(move |(i, punctuation)| {
            let end = i + punctuation.len();
            if slice.text[end..].starts_with(|c: char| !c.is_whitespace() && c != '”' && c != '"')
            {
                return None;
            }
            let raw = &slice.text[begin..end];
            let sentence = raw.trim_start();
            let last = sentence
                .trim_end_matches(['.', '!', '?'])
                .split_whitespace()
                .next_back()?;
            if punctuation == "."
                && [
                    "np", "tj", "itd", "itp", "m.in", "dr", "prof", "godz", "r", "św", "ul",
                ]
                .contains(&last)
            {
                return None;
            }
            let start = begin + raw.len() - sentence.len();
            begin = end;
            if !(20..=380).contains(&sentence.len()) || !sentence.starts_with(char::is_uppercase) {
                return None;
            }
            let mut polish = sentence.contains(['ą', 'ć', 'ę', 'ł', 'ń', 'ó', 'ś', 'ź', 'ż']);
            let mut count = 0;
            for (range, token) in words(sentence) {
                if !prose_token(sentence, &range) {
                    return None;
                }
                polish |= matches!(
                    token,
                    "nie"
                        | "jest"
                        | "oraz"
                        | "bez"
                        | "dla"
                        | "do"
                        | "jak"
                        | "czy"
                        | "ten"
                        | "ona"
                        | "jestem"
                        | "przez"
                        | "podczas"
                );
                count += 1;
            }
            (polish && count >= 4).then(|| Slice {
                block: slice.block,
                start: slice.start + start,
                text: sentence.to_owned(),
            })
        })
}

fn valid_edit(input: &Slice, output: &str) -> Option<Hint> {
    let text = &input.text;
    if output == text
        || output.contains(['\n', '\r', '`', '*', '[', ']', '<', '>'])
        || output
            .chars()
            .filter(char::is_ascii_digit)
            .ne(text.chars().filter(char::is_ascii_digit))
        || output.len().abs_diff(text.len()) > 18
        || !output.ends_with(['.', '?', '!'])
    {
        return None;
    }
    let raw_prefix = text
        .chars()
        .zip(output.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let raw_suffix = text[raw_prefix..]
        .chars()
        .rev()
        .zip(output[raw_prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let left = text[..raw_prefix]
        .trim_end_matches(char::is_alphabetic)
        .len();
    let extra = text[text.len() - raw_suffix..]
        .chars()
        .take_while(|c| c.is_alphabetic())
        .map(char::len_utf8)
        .sum::<usize>();
    let right = text.len() - raw_suffix + extra;
    let replacement = &output[left..output.len() - raw_suffix + extra];
    let original = &text[left..right];
    let old: Vec<_> = words(original).map(|(_, w)| w).collect();
    let new: Vec<_> = words(replacement).map(|(_, w)| w).collect();
    if old.is_empty()
        || old.len() > 3
        || new.len() != old.len()
        || !old.iter().zip(&new).all(|(a, b)| related(a, b))
    {
        return None;
    }
    let keep = |c: &char| !c.is_whitespace() && !matches!(c, ',' | ';' | ':' | '.' | '?' | '!');
    let punctuation = old == new
        && original
            .chars()
            .filter(keep)
            .eq(replacement.chars().filter(keep));
    if old == new && !punctuation {
        return None;
    }
    if output.chars().last() != text.chars().last() {
        let question = words(text).next().is_some_and(|(_, word)| {
            [
                "Czy", "Kto", "Co", "Kiedy", "Gdzie", "Dlaczego", "Który", "Ile",
            ]
            .contains(&word)
        });
        if !punctuation || !question || !output.ends_with('?') || !text.ends_with('.') {
            return None;
        }
    }
    Some(Hint {
        block: input.block,
        range: input.start + left..input.start + right,
        original: original.to_owned(),
        choices: vec![replacement.to_owned()],
        kind: if punctuation {
            Kind::Punctuation
        } else {
            Kind::Grammar
        },
    })
}

fn dictation_edit(input: &Slice, output: &str) -> Option<Hint> {
    if let Some(hint) = valid_edit(input, output)
        && hint.kind == Kind::Punctuation
    {
        return Some(hint);
    }
    let text = &input.text;
    if text == output
        || output.contains(['\n', '\r', '`', '*', '[', ']', '<', '>'])
        || output
            .chars()
            .filter(char::is_ascii_digit)
            .ne(text.chars().filter(char::is_ascii_digit))
        || output.chars().last()? != text.chars().last()?
    {
        return None;
    }
    let old: Vec<_> = words(text).collect();
    let new: Vec<_> = words(output).collect();
    let same_word = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let (range, replacement) = if new.len() + 1 == old.len() {
        // Delete only an adjacent duplicate, and only its own intervening space
        // or comma. Keep the original transcript's punctuation everywhere else.
        let i = (1..old.len()).find(|&i| {
            same_word(old[i - 1].1, old[i].1)
                && old
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != i)
                    .map(|(_, (_, word))| *word)
                    .zip(new.iter().map(|(_, word)| *word))
                    .all(|(a, b)| same_word(a, b))
        })?;
        let range = old[i - 1].0.start..old[i].0.end;
        let repeated = old[i].1.to_lowercase();
        let gap = &text[old[i - 1].0.end..old[i].0.start];
        let filler = ["i", "że", "czy", "ale", "to", "ja", "jak"].contains(&repeated.as_str());
        if (!filler && !gap.chars().all(char::is_whitespace))
            || !gap.chars().all(|c| c.is_whitespace() || c == ',')
            || ["bardzo", "coraz", "tak", "nie", "nigdy", "naprawdę"].contains(&repeated.as_str())
        {
            return None;
        }
        (range, old[i - 1].1.to_owned())
    } else {
        if old.len() != new.len() {
            return None;
        }
        let mut changes = old.iter().zip(&new).filter(|((_, a), (_, b))| a != b);
        let ((range, before), (_, after)) = changes.next()?;
        if changes.next().is_some()
            || !before.chars().all(char::is_lowercase)
            || !after.chars().all(char::is_lowercase)
            || before.chars().count() < 4
            || !close_word(before, after)
            || !super::polish::plausible_recognition(before, after)
        {
            return None;
        }
        (range.clone(), (*after).to_owned())
    };
    Some(Hint {
        block: 0,
        range: input.start + range.start..input.start + range.end,
        original: text[range].to_owned(),
        choices: vec![replacement],
        kind: Kind::Grammar,
    })
}

fn close_word(before: &str, after: &str) -> bool {
    let a: Vec<_> = before.chars().collect();
    let b: Vec<_> = after.chars().collect();
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let shared = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[shared..]
        .iter()
        .rev()
        .zip(b[shared..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let changed = a.len().max(b.len()) - shared - tail;
    changed == 1 || (changed == 2 && a.len().min(b.len()) >= 6 && shared >= 2)
}

fn related(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    let shared = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let shortest = a.chars().count().min(b.chars().count());
    shared >= 2 && shortest.saturating_sub(shared) <= 2 && a.len().abs_diff(b.len()) <= 5
}

#[cfg(windows)]
mod windows_job {
    use super::*;
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
    };

    pub struct Job(HANDLE);

    impl Job {
        pub fn new(command: &mut Command) -> io::Result<Self> {
            command.creation_flags(0x0800_4000); // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        pub fn assign(&self, child: &Child) -> io::Result<()> {
            let ok = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sentence(text: &str) -> Slice {
        Slice {
            block: 3,
            start: 12,
            text: text.to_owned(),
        }
    }

    #[test]
    fn grammar_checks_emit_narrow_replacements_in_display_bytes() {
        let input = sentence("Rozmawiałam z moim koleżanką o wynikach.");
        let hint = valid_edit(&input, "Rozmawiałam z moją koleżanką o wynikach.").unwrap();
        assert_eq!(hint.kind, Kind::Grammar);
        assert_eq!(hint.original, "moim");
        assert_eq!(hint.choices, ["moją"]);
        let loc = hint.range.start - input.start..hint.range.end - input.start;
        assert_eq!(&input.text[loc], hint.original);
        let input = sentence("Nie jestem pewien czy zdążę na spotkanie.");
        let hint = valid_edit(&input, "Nie jestem pewien, czy zdążę na spotkanie.").unwrap();
        assert_eq!(hint.kind, Kind::Punctuation);
        assert_eq!(hint.original, "pewien");
        assert_eq!(hint.choices, ["pewien,"]);
        assert!(
            valid_edit(
                &input,
                "Nie jestem przekonany, czy zdołam dotrzeć na zebranie."
            )
            .is_none()
        );
    }

    #[test]
    fn dictation_can_drop_one_stutter_without_rewriting_the_transcript() {
        let input = sentence("Myślę, że że spotkamy się w piątek.");
        let hint = dictation_edit(&input, "Myślę, że spotkamy się w piątek.").unwrap();
        assert_eq!(hint.original, "że że");
        assert_eq!(hint.choices, ["że"]);
        assert!(dictation_edit(&input, "Myślę, że spotkamy się w poniedziałek.").is_none());
        assert!(
            dictation_edit(
                &sentence("To kosztowało 150 złotych."),
                "To kosztowało 50 złotych."
            )
            .is_none()
        );
    }

    #[test]
    fn grammar_batches_only_complete_polish_sentences() {
        let input = sentence(
            "fragment poprzedniego zdania. Nie wiem czy dam radę. To jest np. jedno z wyjść. Reszta",
        );
        let matches: Vec<_> = sentences(&input).map(|s| s.text).collect();
        assert_eq!(
            matches,
            ["Nie wiem czy dam radę.", "To jest np. jedno z wyjść."]
        );
    }
}
