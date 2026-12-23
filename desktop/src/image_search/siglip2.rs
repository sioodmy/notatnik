use super::{cache::Embeddings, download};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    ffi::OsStr,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, mpsc},
    time::Duration,
};

pub(super) const DIMENSIONS: usize = 1152;
const MAX_RESULTS: usize = 30;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Location {
    pub note: String,
    pub album: String,
    pub index: usize,
    pub image_id: u64,
}

#[derive(Clone)]
pub(super) struct Photo {
    pub location: Location,
    pub data: Arc<str>,
    pub cache_on_disk: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Preparing,
    Downloading(u8),
    Loading,
    Indexing {
        done: usize,
        total: usize,
    },
    Ready,
    Failed(String),
}

pub(super) struct Job {
    pub locations: Vec<Location>,
    pub query: String,
    pub updates: async_channel::Sender<Vec<Location>>,
}

pub(super) enum Request {
    Library(Arc<[Photo]>),
    Search(Job),
    Retry,
}

pub(super) fn start(status: async_channel::Sender<Status>) -> Result<mpsc::Sender<Request>> {
    let dirs =
        directories::ProjectDirs::from("", "", "Notatnik").context("Missing local model cache")?;
    let (sender, jobs) = mpsc::channel();
    let downloader = dirs.cache_dir().join("models/siglip2-so400m-patch14-384");
    // Bump the vector format directory when the model or image preprocessing changes.
    let cache = dirs.data_local_dir().join("image-search/siglip2-v1");
    std::thread::Builder::new()
        .name("siglip2-search".into())
        .spawn(move || {
            Indexer {
                downloader,
                embeddings: Embeddings::new(cache),
                jobs,
                status,
                library: VecDeque::new(),
                library_ids: HashSet::new(),
                indexed: 0,
                model: None,
                query: None,
                downloaded: false,
                failed: false,
            }
            .run();
        })?;
    Ok(sender)
}

struct Indexer {
    downloader: PathBuf,
    embeddings: Embeddings,
    jobs: mpsc::Receiver<Request>,
    status: async_channel::Sender<Status>,
    library: VecDeque<Photo>,
    library_ids: HashSet<u64>,
    indexed: usize,
    model: Option<Worker>,
    query: Option<Job>,
    downloaded: bool,
    failed: bool,
}

impl Indexer {
    fn run(&mut self) {
        loop {
            let request = match self.jobs.try_recv() {
                Ok(request) => request,
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty)
                    if !self.failed
                        && (!self.downloaded
                            || self.query.is_some()
                            || !self.library.is_empty()) =>
                {
                    if let Err(error) = self.step() {
                        self.model = None;
                        self.query = None;
                        self.failed = true;
                        eprintln!("SigLIP2: {error:#}");
                        let detail = error
                            .chain()
                            .last()
                            .map_or_else(String::new, ToString::to_string);
                        let detail = detail
                            .lines()
                            .find_map(|line| line.trim().strip_prefix("Original error was: "))
                            .or_else(|| detail.lines().find(|line| !line.trim().is_empty()))
                            .unwrap_or_default();
                        self.report(Status::Failed(detail.chars().take(200).collect()));
                    }
                    continue;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    match self.jobs.recv_timeout(Duration::from_secs(90)) {
                        Ok(request) => request,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            self.model = None;
                            continue;
                        }
                    }
                }
            };
            match request {
                Request::Library(photos) => {
                    self.embeddings.set_library(&photos);
                    let mut seen = HashSet::new();
                    self.library = photos
                        .iter()
                        .filter(|photo| {
                            let id = photo.location.image_id;
                            seen.insert(id) && !self.embeddings.contains(id)
                        })
                        .cloned()
                        .collect();
                    self.indexed = seen.len() - self.library.len();
                    self.library_ids = seen;
                    if self.downloaded && !self.failed {
                        self.report_index();
                    }
                }
                Request::Search(job) if !self.failed && !job.updates.is_closed() => {
                    self.query = Some(job);
                }
                Request::Search(_) => {}
                Request::Retry => {
                    self.failed = false;
                    if self.downloaded {
                        self.report_index();
                    } else {
                        self.report(Status::Preparing);
                    }
                }
            }
        }
    }

    fn step(&mut self) -> Result<()> {
        if !self.downloaded {
            download::prepare(&self.downloader, |percent| {
                self.report(Status::Downloading(percent))
            })?;
            self.downloaded = true;
            self.report_index();
            return Ok(());
        }
        if let Some(job) = self.query.take()
            && !job.updates.is_closed()
        {
            self.search_cached(job)?;
            return Ok(());
        }
        if let Some(photo) = self.library.front().cloned() {
            self.index(&photo)?;
            self.library.pop_front();
        }
        Ok(())
    }

    fn search_cached(&mut self, job: Job) -> Result<()> {
        // Only the background library queue feeds images to the vision encoder.
        if !job
            .locations
            .iter()
            .any(|location| self.embeddings.get(location.image_id).is_some())
        {
            let _ = job.updates.send_blocking(Vec::new());
            return Ok(());
        }
        let query = self
            .model()?
            .encode("text", &job.query)?
            .context("Missing SigLIP2 text embedding")?;
        if job.updates.is_closed() {
            return Ok(());
        }
        let mut ranked: Vec<_> = job
            .locations
            .into_iter()
            .filter_map(|location| {
                let vector = self.embeddings.get(location.image_id)?;
                let score: f32 = query.iter().zip(vector).map(|(a, b)| a * b).sum();
                Some((location, score))
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let hits = ranked
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(location, _)| location)
            .collect();
        let _ = job.updates.send_blocking(hits);
        Ok(())
    }

    fn index(&mut self, photo: &Photo) -> Result<()> {
        let id = photo.location.image_id;
        if !self.embeddings.contains(id) {
            let vector = self.model()?.encode("image", &photo.data)?;
            self.embeddings.insert(id, vector);
            if self.library_ids.contains(&id) {
                self.indexed += 1;
                self.report_index();
            }
        }
        Ok(())
    }

    fn model(&mut self) -> Result<&mut Worker> {
        if self.model.is_none() {
            self.report(Status::Loading);
            self.model = Some(Worker::start(&self.downloader)?);
            self.report_index();
        }
        Ok(self.model.as_mut().unwrap())
    }

    fn report_index(&self) {
        let total = self.library_ids.len();
        if self.indexed == total {
            self.report(Status::Ready);
        } else {
            self.report(Status::Indexing {
                done: self.indexed,
                total,
            });
        }
    }

    fn report(&self, status: Status) {
        let _ = self.status.send_blocking(status);
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Packet {
    Ready,
    Interpreter { path: PathBuf },
    Embedding { values: Vec<f32> },
    InvalidImage,
    Error { message: String },
}

#[derive(Serialize)]
struct Payload<'a> {
    kind: &'a str,
    value: &'a str,
}

struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Worker {
    fn start(cache: &Path) -> Result<Self> {
        let python = std::env::var_os("NOTATNIK_IMAGE_SEARCH_PYTHON")
            .unwrap_or_else(crate::sheet::math_render::python_executable);
        let mut bootstrap = Self::spawn(&python, cache, "bootstrap")?;
        let interpreter = match bootstrap.read()? {
            Packet::Ready => python,
            Packet::Interpreter { path } => path.into_os_string(),
            _ => bail!("Invalid SigLIP2 runtime response"),
        };
        drop(bootstrap);
        let mut worker = Self::spawn(&interpreter, cache, "serve")?;
        ensure!(
            matches!(worker.read()?, Packet::Ready),
            "Invalid SigLIP2 startup response"
        );
        Ok(worker)
    }

    fn spawn(python: &OsStr, cache: &Path, mode: &str) -> Result<Self> {
        let mut command = Command::new(python);
        command
            .args(["-u", "-c", include_str!("../../image_search/siglip2.py")])
            .arg(cache)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(target_os = "macos")]
        command.env("PYTHONDONTWRITEBYTECODE", "1");
        #[cfg(target_os = "linux")]
        {
            // nix-ld applies these paths to foreign executables, not to wheel extensions
            // loaded by Nix's own Python. Pass them to the child loader explicitly.
            let mut paths: Vec<_> = std::env::var_os("LD_LIBRARY_PATH")
                .iter()
                .flat_map(std::env::split_paths)
                .collect();
            let nix_paths = std::env::var_os("NIX_LD_LIBRARY_PATH")
                .unwrap_or_else(|| "/run/current-system/sw/share/nix-ld/lib".into());
            paths.extend(std::env::split_paths(&nix_paths).filter(|path| path.is_dir()));
            if !paths.is_empty() {
                command.env("LD_LIBRARY_PATH", std::env::join_paths(paths)?);
            }
        }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_4000);
        let mut child = command
            .spawn()
            .context("Nie udało się uruchomić Pythona / Could not start Python")?;
        #[cfg(target_os = "linux")]
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, child.id(), 5);
        }
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            input,
            output,
        })
    }

    fn encode(&mut self, kind: &str, value: &str) -> Result<Option<Vec<f32>>> {
        serde_json::to_writer(&mut self.input, &Payload { kind, value })?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        match self.read()? {
            Packet::Embedding { values } => {
                ensure!(
                    values.len() == DIMENSIONS && values.iter().all(|v| v.is_finite()),
                    "Invalid SigLIP2 embedding"
                );
                Ok(Some(values))
            }
            Packet::InvalidImage => Ok(None),
            _ => bail!("Unexpected SigLIP2 response"),
        }
    }

    fn read(&mut self) -> Result<Packet> {
        let mut response = String::new();
        ensure!(
            self.output.read_line(&mut response)? > 0,
            "SigLIP2 process exited"
        );
        match serde_json::from_str(&response).context("Invalid SigLIP2 response")? {
            Packet::Error { message } => bail!("{message}"),
            packet => Ok(packet),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
