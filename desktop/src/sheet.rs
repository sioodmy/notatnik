//! Integrated sheet editor bridge. Document bytes travel through anonymous pipes,
//! with native parent-window embedding on X11/Windows and smooth GPUI morph transitions.
use super::*;
use anyhow::{Context as _, Result, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc as std_mpsc;
use store::Attachment;

pub struct Session {
    child: Option<Child>,
    cmd_tx: Option<std_mpsc::Sender<String>>,
    id: u32,
    pub heartbeat: Instant,
    pub ready: bool,
    pub embedded: bool,
    pub revealed: bool,
    pub last_viewport: (u32, u32),
    pub title: String,
    pub preview: Option<std::sync::Arc<Image>>,
    pub origin: Option<Bounds<Pixels>>,
}

impl Session {
    pub fn send_command(&self, value: Value) {
        if let Some(tx) = &self.cmd_tx
            && let Ok(line) = serde_json::to_string(&value)
        {
            let _ = tx.send(line);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cmd_tx = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub struct Morph {
    pub opening: bool,
    pub started: Instant,
    pub duration_ms: f32,
    pub card_bounds: Option<Bounds<Pixels>>,
    pub preview: Option<std::sync::Arc<Image>>,
    pub title: String,
}

impl Morph {
    pub fn progress(&self) -> f32 {
        let raw =
            (self.started.elapsed().as_secs_f32() * 1000.0 / self.duration_ms).clamp(0.0, 1.0);
        // Smooth cubic ease-out for crisp spring-like morphing
        1.0 - (1.0 - raw).powi(3)
    }

    pub fn is_done(&self) -> bool {
        self.started.elapsed().as_secs_f32() * 1000.0 >= self.duration_ms
    }
}

#[derive(Default, Deserialize)]
struct Output {
    title: Option<String>,
    files: Option<Vec<Attachment>>,
    error: Option<String>,
    #[serde(default)]
    checkpoint: bool,
    #[serde(default)]
    lock: bool,
    #[serde(default, rename = "requestNotePdf")]
    request_note_pdf: Option<String>,
    #[serde(default)]
    embedded: Option<bool>,
}

fn parent_window_info(w: &Window) -> (Option<u64>, &'static str) {
    match HasWindowHandle::window_handle(w).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xcb(h)) => (Some(u64::from(h.window.get())), "xcb"),
        Ok(RawWindowHandle::Xlib(h)) => (Some(h.window as u64), "xcb"),
        Ok(RawWindowHandle::Win32(h)) => (Some(h.hwnd.get() as u64), "windows"),
        Ok(RawWindowHandle::Wayland(_)) => (None, "wayland"),
        Ok(RawWindowHandle::AppKit(_)) => (None, "macos"),
        _ => (None, "unknown"),
    }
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
        self.open_sheet_at(block, None, None, w, cx);
    }

    pub fn open_sheet_at(
        &mut self,
        block: Option<Media>,
        focus_marker_id: Option<String>,
        focus_y: Option<f64>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.sheet.is_some() {
            return;
        }
        if let Err(error) = self.start_sheet(block, focus_marker_id, focus_y, w, cx) {
            self.message = Some(format!("Kartka: {error:#}"));
        }
    }

    pub fn sync_sheet_viewport(&mut self, w: &Window) {
        let Some(session) = self.sheet.as_mut() else {
            return;
        };
        let vp = w.viewport_size();
        let vw = f32::from(vp.width).round().max(320.0) as u32;
        let vh = f32::from(vp.height).round().max(240.0) as u32;
        if session.last_viewport != (vw, vh) {
            session.last_viewport = (vw, vh);
            session.send_command(json!({
                "type": "resize",
                "width": vw,
                "height": vh,
                "scaleFactor": w.scale_factor(),
            }));
        }
        if session.ready
            && !session.revealed
            && self
                .sheet_morph
                .as_ref()
                .is_none_or(|m| !m.opening || m.is_done())
        {
            session.revealed = true;
            session.send_command(json!({"type": "reveal"}));
        }
    }

    fn start_sheet(
        &mut self,
        block: Option<Media>,
        focus_marker_id: Option<String>,
        focus_y: Option<f64>,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Result<()> {
        let draft = self.draft.as_ref().context("Najpierw otwórz notatkę")?;
        let read_only = draft.read_only;
        let media_id = block
            .as_ref()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        let sheet_title = block
            .as_ref()
            .filter(|m| !m.title.trim().is_empty())
            .map_or_else(|| self.t("Kartka", "Sheet").to_owned(), |m| m.title.clone());
        let preview = block
            .as_ref()
            .and_then(|m| m.files.get(1))
            .and_then(|f| f.image.clone());
        let origin = self.sheet_card_bounds.get(&media_id).copied();

        let elsewhere: usize = self
            .db
            .notes
            .iter()
            .filter(|n| n.book_id == draft.original.book_id && n.id != draft.original.id)
            .flat_map(|n| &n.media)
            .chain(draft.media.iter().filter(|m| m.id != media_id))
            .map(stored_size)
            .sum();

        let note_pdfs: Vec<Value> = draft
            .media
            .iter()
            .filter(|m| m.kind == "pdf")
            .map(|m| {
                json!({
                    "id": m.id,
                    "title": if m.title.is_empty() { "Dokument PDF" } else { m.title.as_str() },
                    "pages": m.pages.unwrap_or(1),
                })
            })
            .collect();

        let (parent_win_id, platform) = parent_window_info(w);
        let vp = w.viewport_size();
        let vw = f32::from(vp.width).round().max(320.0) as u32;
        let vh = f32::from(vp.height).round().max(240.0) as u32;
        let scale_factor = w.scale_factor();

        let mut payload = json!({
            "title": sheet_title,
            "document": block.as_ref().and_then(|m| m.files.first()).map(|f| &f.data),
            "byteLimit": BUDGET.saturating_sub(elsewhere),
            "language": self.db.settings.language,
            "readOnly": read_only,
            "guardVault": self.db.books.iter().any(|b| b.unlocked),
            "notePdfs": note_pdfs,
            "windowWidth": vw,
            "windowHeight": vh,
            "scaleFactor": scale_factor,
            "platform": platform,
            "isFullscreen": w.is_fullscreen(),
            "isMaximized": w.is_maximized(),
            "waitReveal": true,
        });
        if let Some(wid) = parent_win_id {
            payload["parentWinId"] = json!(wid);
        }
        if let Some(mid) = focus_marker_id {
            payload["focusMarkerId"] = json!(mid);
        }
        if let Some(y) = focus_y {
            payload["focusY"] = json!(y);
        }

        let mut command = host()?;
        if platform == "xcb" {
            command.env("QT_QPA_PLATFORM", "xcb");
        }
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

        let (cmd_tx, cmd_rx) = std_mpsc::channel::<String>();
        let initial_line = serde_json::to_string(&payload)?;
        std::thread::spawn(move || {
            if writer.write_all(initial_line.as_bytes()).is_err()
                || writer.write_all(b"\n").is_err()
                || writer.flush().is_err()
            {
                return;
            }
            for line in cmd_rx {
                if writer.write_all(line.as_bytes()).is_err()
                    || writer.write_all(b"\n").is_err()
                    || writer.flush().is_err()
                {
                    break;
                }
            }
        });

        self.sheet_morph = Some(Morph {
            opening: true,
            started: Instant::now(),
            duration_ms: 230.0,
            card_bounds: origin,
            preview: preview.clone(),
            title: sheet_title.clone(),
        });
        self.sheet = Some(Session {
            child: Some(child),
            cmd_tx: Some(cmd_tx),
            id: session_id,
            heartbeat: Instant::now(),
            ready: false,
            embedded: parent_win_id.is_some(),
            revealed: false,
            last_viewport: (vw, vh),
            title: sheet_title,
            preview,
            origin,
        });

        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = (|| -> Result<Output> {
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
                        if packet.checkpoint
                            || packet.request_note_pdf.is_some()
                            || packet.embedded.is_some()
                        {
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
                let is_ephemeral = matches!(
                    &packet,
                    Some(Ok(out)) if out.checkpoint || out.request_note_pdf.is_some() || out.embedded.is_some()
                );
                let ended = packet.is_some() && !is_ephemeral;
                let _ = this.update_in(cx, |s, w, cx| {
                    let Some(session) = &mut s.sheet else { return };
                    if session.id != session_id {
                        return;
                    }
                    session.heartbeat = Instant::now();
                    let Some(result) = packet else {
                        if !session.ready {
                            session.ready = true;
                            if s.sheet_morph.as_ref().is_none_or(|m| m.is_done()) {
                                session.revealed = true;
                                session.send_command(json!({"type": "reveal"}));
                            }
                            cx.notify();
                        }
                        return;
                    };
                    if let Ok(out) = &result {
                        if let Some(emb) = out.embedded {
                            session.embedded = emb;
                            cx.notify();
                            return;
                        }
                        if let Some(pdf_id) = &out.request_note_pdf {
                            let found = s.draft.as_ref().and_then(|d| {
                                d.media
                                    .iter()
                                    .find(|m| m.kind == "pdf" && m.id == *pdf_id)
                                    .and_then(|m| {
                                        m.files.first().map(|f| (m.title.clone(), f.data.to_string()))
                                    })
                            });
                            if let Some((title, data)) = found {
                                session.send_command(json!({
                                    "type": "notePdfData",
                                    "id": pdf_id,
                                    "title": title,
                                    "data": data,
                                }));
                            } else {
                                session.send_command(json!({
                                    "type": "notePdfData",
                                    "id": pdf_id,
                                    "error": "Nie znaleziono załącznika PDF w notatce.",
                                }));
                            }
                            return;
                        }
                    }

                    let closing_title = session.title.clone();
                    let closing_preview = session.preview.clone();
                    let closing_origin = session.origin;

                    if ended {
                        session.cmd_tx = None;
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
                    let mut final_preview = closing_preview;
                    let mut final_title = closing_title;
                    let result = result.and_then(|out| {
                        lock = out.lock;
                        if let Some(error) = out.error {
                            anyhow::bail!("{error}");
                        }
                        if let Some(mut files) = out.files {
                            ensure!(!read_only && files.len() >= 2, "Invalid sheet response");
                            files[1].prepare_image(None);
                            if let Some(img) = files[1].image.clone() {
                                final_preview = Some(img);
                            }
                            if let Some(t) = out.title.as_ref().filter(|s| !s.trim().is_empty()) {
                                final_title = t.clone();
                            }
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
                                duration_secs: None,
                                recorded_at: None,
                                audio_policy: None,
                            });
                            s.commit_media(false, w, cx);
                        }
                        Ok(())
                    });
                    if ended && result.is_ok() && !lock {
                        s.sheet_morph = Some(Morph {
                            opening: false,
                            started: Instant::now(),
                            duration_ms: 190.0,
                            card_bounds: closing_origin
                                .or_else(|| s.sheet_card_bounds.get(&media_id).copied()),
                            preview: final_preview,
                            title: final_title,
                        });
                        if let Some(draft) = s.draft.as_ref() {
                            draft.body.update(cx, |ed, cx| ed.focus(w, cx));
                        } else {
                            s.focus.focus(w, cx);
                        }
                        w.activate_window();
                    } else if ended {
                        s.sheet_morph = None;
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
        w.request_animation_frame();
        cx.notify();
        Ok(())
    }

    pub fn sheet_morph_overlay(&self, morph: &Morph, w: &Window, cx: &Cx) -> Div {
        let vp = w.viewport_size();
        let vw = f32::from(vp.width).max(320.0);
        let vh = f32::from(vp.height).max(240.0);
        let t = morph.progress();
        let k = if morph.opening { t } else { 1.0 - t };

        let (x0, y0, w0, h0) = if let Some(b) = morph.card_bounds {
            (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width).max(160.0),
                f32::from(b.size.height).max(88.0),
            )
        } else {
            (vw * 0.18, vh * 0.18, vw * 0.64, vh * 0.54)
        };

        let left = x0 + (0.0 - x0) * k;
        let top = y0 + (0.0 - y0) * k;
        let width = w0 + (vw - w0) * k;
        let height = h0 + (vh - h0) * k;
        let radius = 14.0 * (1.0 - k);
        let backdrop_alpha = (0.32 * k).clamp(0.0, 0.35);

        let paper_w = width.min(794.0).max(240.0);

        let mut surface = col()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(rgb(0xeeece9))
            .border_1()
            .border_color(rgba(0x3a32271f))
            .shadow_xl();

        // Matching header silhouette
        surface = surface.child(
            row()
                .w_full()
                .h(px(52.))
                .px_4()
                .gap_3()
                .flex_none()
                .bg(rgb(0xfcfbfa))
                .border_b_1()
                .border_color(rgb(0xe5dfd8))
                .opacity((k * 1.25).clamp(0.0, 1.0))
                .child(icon(I::PanelLeft).text_color(rgb(0x6c655f)))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0x242120))
                        .child(morph.title.clone()),
                )
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded(px(8.))
                        .bg(rgb(0xf9eae5))
                        .text_color(rgb(0xb44635))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("Gotowe", "Done")),
                ),
        );

        let mut paper_card = col()
            .w(px(paper_w))
            .flex_1()
            .min_h_0()
            .bg(rgb(0xfffefa))
            .shadow_md()
            .items_center()
            .justify_center()
            .overflow_hidden();

        if let Some(preview) = morph.preview.clone() {
            paper_card = paper_card.child(
                img(ImageSource::Image(preview))
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain)
                    .opacity((0.65 + 0.35 * (1.0 - k)).clamp(0.5, 1.0)),
            );
        }

        surface = surface.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .justify_center()
                .child(paper_card),
        );

        let _ = cx;
        div()
            .absolute()
            .inset_0()
            .bg(Hsla::black().opacity(backdrop_alpha))
            .child(surface)
    }
}
