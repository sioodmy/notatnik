use super::{SpeechState, cache_root, command, find_command};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

fn cache() -> PathBuf {
    cache_root().join("coreml-v3")
}

fn cached() -> bool {
    cache().join("ready").is_file()
}

fn launcher() -> Option<PathBuf> {
    if std::env::var("NOTATNIK_PARAKEET_BACKEND").as_deref() == Ok("cpu") {
        return None;
    }
    let bundled = std::env::current_exe()
        .ok()?
        .with_file_name("sputnik-parakeet");
    if bundled.is_file() {
        Some(bundled)
    } else {
        find_command("sputnik-parakeet")
    }
}

pub(super) fn installed() -> bool {
    cached() && launcher().is_some()
}

pub(super) struct Backend {
    executable: PathBuf,
    worker: Option<Worker>,
}

impl Backend {
    pub(super) fn new(urgent: bool) -> Option<Self> {
        let executable = launcher().filter(|_| urgent || cached())?;
        Some(Self {
            executable,
            worker: None,
        })
    }

    pub(super) fn transcribe(
        &mut self,
        audio: &Path,
        urgent: bool,
        emit: &impl Fn(SpeechState),
        progress: &impl Fn(&str),
    ) -> Result<String> {
        let worker = match &mut self.worker {
            Some(worker) => worker,
            slot => slot.insert(Worker::start(&self.executable, urgent, emit)?),
        };
        progress(worker.device);
        worker.transcribe(audio)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
enum Reply {
    Downloading,
    Ready(Device),
    Result(String),
    Error(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Device {
    Ane,
    Gpu,
}

struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    device: &'static str,
}

impl Worker {
    fn start(path: &Path, urgent: bool, emit: &impl Fn(SpeechState)) -> Result<Self> {
        let mut cmd = command(path);
        cmd.arg(cache())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if urgent {
            cmd.arg("--download");
        }
        let mut child = cmd.spawn().context("Uruchamianie Parakeet Core ML")?;
        let input = child
            .stdin
            .take()
            .context("Brak wejścia Parakeet Core ML")?;
        let output = child
            .stdout
            .take()
            .context("Brak wyjścia Parakeet Core ML")?;
        let mut worker = Self {
            child,
            input,
            output: BufReader::new(output),
            device: "Core ML",
        };
        loop {
            match worker.reply()? {
                Reply::Ready(device) => {
                    worker.device = match device {
                        Device::Ane => "Apple Neural Engine",
                        Device::Gpu => "Core ML GPU",
                    };
                    break;
                }
                Reply::Downloading => emit(SpeechState::Downloading {
                    progress: 0,
                    detail: "Pobieranie modelu Parakeet v3 dla Core ML…".into(),
                }),
                Reply::Result(_) => bail!("Nieoczekiwana odpowiedź Parakeet Core ML"),
                Reply::Error(message) => bail!("{message}"),
            }
        }
        // Only mark the cache ready after Core ML has loaded its model files successfully.
        let _ = std::fs::write(cache().join("ready"), []);
        Ok(worker)
    }

    fn transcribe(&mut self, audio: &Path) -> Result<String> {
        serde_json::to_writer(&mut self.input, audio)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        match self.reply()? {
            Reply::Result(text) => Ok(text.trim().to_owned()),
            Reply::Error(message) => bail!("{message}"),
            _ => bail!("Nieoczekiwana odpowiedź Parakeet Core ML"),
        }
    }

    fn reply(&mut self) -> Result<Reply> {
        let mut response = String::new();
        ensure!(
            self.output.read_line(&mut response)? != 0,
            "Proces Parakeet Core ML zakończył pracę"
        );
        serde_json::from_str(&response).context("Odczyt odpowiedzi Parakeet Core ML")
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
