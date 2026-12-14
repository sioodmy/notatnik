//! The native sheet window exchanges document data through anonymous pipes.
//! Holding this session keeps the child alive and the parent window covered.
use super::*;
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use store::Attachment;

pub struct Session {
    child: Option<Child>,
    id: u32,
    pub heartbeat: Instant,
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Default, Deserialize)]
struct Output {
    title: Option<String>,
    files: Option<Vec<Attachment>>,
    error: Option<String>,
    #[serde(default)]
    checkpoint: bool,
    lock: bool,
}

fn host() -> Result<Command> {
    let packaged = std::env::current_exe()?
        .with_file_name("sheet")
        .join(format!("notatnik-sheet{}", std::env::consts::EXE_SUFFIX));
    if packaged.is_file() {
        return Ok(Command::new(packaged));
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("sheet");
    ensure!(
        dir.join("dist/app.js").is_file(),
        "Zbuduj edytor w desktop/sheet: npm ci && npm run build"
    );
    let python = std::env::var_os("NOTATNIK_SHEET_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let mut command = Command::new(python);
    command.arg(dir.join("host.py"));
    Ok(command)
}

const BUDGET: usize = 24 * 1024 * 1024;
fn stored_size(media: &Media) -> usize {
    media.files.iter().map(Attachment::byte_size).sum()
}

impl Notebook {
    pub fn open_sheet(&mut self, block: Option<Media>, w: &mut Window, cx: &mut Cx) {
        if self.sheet.is_some() {
            return;
        }
        if let Err(error) = self.start_sheet(block, w, cx) {
            self.message = Some(format!("Kartka: {error:#}"));
        }
    }

    fn start_sheet(&mut self, block: Option<Media>, w: &mut Window, cx: &mut Cx) -> Result<()> {
        let draft = self.draft.as_ref().context("Najpierw otwórz notatkę")?;
        let read_only = draft.read_only;
        let media_id = block
            .as_ref()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        let elsewhere: usize = self
            .db
            .notes
            .iter()
            .filter(|n| n.book_id == draft.original.book_id && n.id != draft.original.id)
            .flat_map(|n| &n.media)
            .chain(draft.media.iter().filter(|m| m.id != media_id))
            .map(stored_size)
            .sum();
        let payload = json!({
            "title": block.as_ref().map_or(self.t("Kartka","Sheet"), |m| m.title.as_str()),
            "document": block.as_ref().and_then(|m|m.files.first()).map(|f| &f.data),
            "byteLimit": BUDGET.saturating_sub(elsewhere), "language":self.db.settings.language,
            "readOnly": read_only, "guardVault": self.db.books.iter().any(|b| b.unlocked),
        });
        let mut command = host()?;
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("Nie udało się uruchomić okna kartki")?;
        let mut writer = child.stdin.take().unwrap();
        let reader = child.stdout.take().unwrap();
        let session_id = child.id();
        self.sheet = Some(Session {
            child: Some(child),
            id: session_id,
            heartbeat: Instant::now(),
        });
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = (|| -> Result<Output> {
                serde_json::to_writer(&mut writer, &payload)?;
                writer.write_all(b"\n")?;
                writer.flush()?;
                let mut stream = BufReader::new(reader);
                loop {
                    let mut line = Vec::new();
                    let n = (&mut stream)
                        .take(48 * 1024 * 1024)
                        .read_until(b'\n', &mut line)?;
                    ensure!(
                        n > 0 && line.ends_with(b"\n"),
                        "Proces kartki zakończył się bez zapisu. Sprawdź instalację edytora."
                    );
                    if line == b"ready\n" || line == b"ready\r\n" {
                        tx.send_blocking(None)?;
                    } else {
                        let packet: Output = serde_json::from_slice(&line)?;
                        if packet.checkpoint {
                            tx.send_blocking(Some(Ok(packet)))?;
                        } else {
                            return Ok(packet);
                        }
                    }
                }
            })();
            let _ = tx.send_blocking(Some(result));
        });
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(packet) = rx.recv().await {
                let ended = packet
                    .as_ref()
                    .is_some_and(|p| !matches!(p, Ok(out) if out.checkpoint));
                let _ = this.update_in(cx, |s, w, cx| {
                    let Some(session) = &mut s.sheet else { return };
                    if session.id != session_id {
                        return;
                    }
                    session.heartbeat = Instant::now();
                    let Some(result) = packet else { return };
                    if ended {
                        if result.is_ok()
                            && let Some(mut child) = session.child.take()
                        {
                            // Let Qt dispose its renderer and off-the-record profile.
                            std::thread::spawn(move || {
                                for _ in 0..50 {
                                    if child.try_wait().ok().flatten().is_some() {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(100));
                                }
                                let _ = child.kill();
                                let _ = child.wait();
                            });
                        }
                        s.sheet = None;
                    }
                    let mut lock = false;
                    let result = result.and_then(|out| {
                        lock = out.lock;
                        if let Some(error) = out.error {
                            anyhow::bail!("{error}");
                        }
                        if let Some(mut files) = out.files {
                            ensure!(!read_only && files.len() >= 2, "Invalid sheet response");
                            files[1].prepare_image(None);
                            if let Some(draft) = s.draft.as_mut()
                                && let Some(existing) =
                                    draft.media.iter_mut().find(|m| m.id == media_id)
                            {
                                existing.files = files;
                                existing.title = out.title.unwrap_or_else(|| "Kartka".into());
                                draft.media_changed = true;
                                return Ok(());
                            }
                            s.form =
                                input(out.title.as_deref().unwrap_or("Kartka"), "", false, w, cx);
                            s.media = Some(Media {
                                kind: "sheet".into(),
                                id: media_id.clone(),
                                title: String::new(),
                                files,
                                peaks: vec![],
                                pages: None,
                                text: None,
                                transcript: None,
                            });
                            s.commit_media(false, w, cx);
                        }
                        Ok(())
                    });
                    if ended && result.is_ok() && !lock {
                        if let Some(draft) = s.draft.as_ref() {
                            draft.body.update(cx, |ed, cx| ed.focus(w, cx));
                        } else {
                            s.focus.focus(w, cx);
                        }
                        w.activate_window();
                    }
                    if lock || (result.is_err() && !w.is_window_active()) {
                        s.lock(w, cx);
                    }
                    if let Err(error) = result {
                        s.message = Some(format!("Kartka: {error}"));
                    }
                    s.last_input = Instant::now();
                    cx.notify();
                });
                if ended {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
        Ok(())
    }
}
