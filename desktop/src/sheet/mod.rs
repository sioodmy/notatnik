//! Native Rust/GPUI sheet ("Kartka") editor module, integration bridge,
//! backward-compatible v1 scene + JPEG packaging, marker TOC, PDF drawer, and Magic Lasso OCR.

pub mod canvas_view;
pub mod chrome;
pub mod export;
pub mod ink;
pub mod markers;
pub mod math_render;
pub mod model;
pub mod ocr;
pub mod pdf_drawer;
pub mod tablet;
mod wolfram;

pub use canvas_view::{CanvasEditor, SheetEvent};
pub use math_render::HANDWRITING_FONT_BYTES;

use super::*;
use anyhow::{Context as _, Result, ensure};
use canvas_view::{APP_FONT_SANS, PreparedSheet};
use gpui_component::{Sizable, Size, spinner::Spinner};
use model::{SHEET_BUDGET, SHEET_WIDTH};
use pdf_drawer::NotePdfRef;
use std::sync::Arc;
use store::Attachment;

// Preserve the chosen hue where possible, moving toward the theme ink only
// when a foreground color would otherwise be hard to distinguish from paper.
fn contrasting_ink(color: Rgba, colors: Colors, minimum: f32) -> Rgba {
    fn luminance(c: Rgba) -> f32 {
        let [r, g, b] = [c.r, c.g, c.b].map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    let paper = luminance(colors.paper) + 0.05;
    let contrast = |color| {
        let ink = luminance(color) + 0.05;
        ink.max(paper) / ink.min(paper)
    };
    if contrast(color) >= minimum {
        return color;
    }
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..8 {
        let mid = (low + high) * 0.5;
        if contrast(color.blend(colors.ink.opacity(mid))) >= minimum {
            high = mid;
        } else {
            low = mid;
        }
    }
    color.blend(colors.ink.opacity(high))
}

pub struct Session {
    pub state: SessionState,
    pub title: String,
    pub preview: Option<Arc<Image>>,
    pub origin: Option<Bounds<Pixels>>,
}

pub enum SessionState {
    Loading {
        _task: Task<()>,
    },
    Ready {
        view: Entity<CanvasEditor>,
        reveal_started: Option<Instant>,
    },
}

impl Session {
    pub fn view(&self) -> Option<&Entity<CanvasEditor>> {
        match &self.state {
            SessionState::Loading { .. } => None,
            SessionState::Ready { view, .. } => Some(view),
        }
    }
}

pub struct Morph {
    pub opening: bool,
    pub started: Instant,
    pub duration_ms: f32,
    pub card_bounds: Option<Bounds<Pixels>>,
    pub preview: Option<Arc<Image>>,
    pub title: String,
}

impl Morph {
    pub fn progress(&self) -> f32 {
        let raw =
            (self.started.elapsed().as_secs_f32() * 1000.0 / self.duration_ms).clamp(0.0, 1.0);
        1.0 - (1.0 - raw).powi(3)
    }

    pub fn is_done(&self) -> bool {
        self.started.elapsed().as_secs_f32() * 1000.0 >= self.duration_ms
    }
}

fn stored_size(media: &Media) -> usize {
    media.files.iter().map(Attachment::byte_size).sum()
}

fn persist_sheet_files(
    s: &mut Notebook,
    media_id: &str,
    raw_title: &str,
    mut files: Vec<Attachment>,
    preview_hint: Option<Arc<Image>>,
    checkpoint_only: bool,
    card: Option<(&str, &str)>,
    w: &mut Window,
    cx: &mut Cx,
) -> Result<(String, Option<Arc<Image>>)> {
    ensure!(files.len() >= 2, "Nieprawidłowa struktura kartki.");
    files[1].prepare_image(None);
    let resolved_preview = preview_hint.or_else(|| files[1].image.clone());
    let title = if raw_title.trim().is_empty() {
        s.t("Kartka", "Sheet").to_owned()
    } else {
        raw_title.trim().to_owned()
    };

    let Some(draft) = s.draft.as_mut() else {
        anyhow::bail!("Notatka została zamknięta.");
    };
    if let Some(existing) = draft.media.iter_mut().find(|m| m.id == media_id) {
        existing.files = files;
        existing.title = title.clone();
        draft.media_changed = true;
    } else if checkpoint_only || card.is_some() {
        // Insert into draft without calling `dismiss()` so CanvasEditor keeps focus.
        draft.media.push(Media {
            kind: "sheet".into(),
            id: media_id.to_owned(),
            title: title.clone(),
            files,
            peaks: vec![],
            pages: None,
            text: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: vec![],
        });
        draft.media_changed = true;
        let body = draft.body.clone();
        if let Some((board_id, card_id)) = card {
            s.set_card_canvas(board_id, card_id, media_id, cx);
        } else {
            body.update(cx, |ed, cx| ed.insert_media(media_id.to_owned(), w, cx));
        }
    } else {
        s.form = input(&title, "", false, w, cx);
        s.media = Some(Media {
            kind: "sheet".into(),
            id: media_id.to_owned(),
            title: String::new(),
            files,
            peaks: vec![],
            pages: None,
            text: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: vec![],
        });
        s.commit_media(false, w, cx);
    }
    Ok((title, resolved_preview))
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
        if let Err(error) = self.start_sheet(block, focus_marker_id, focus_y, None, w, cx) {
            self.message = Some(format!("Kartka: {error:#}"));
        }
    }

    pub fn open_card_canvas(
        &mut self,
        board_id: String,
        card_id: String,
        block: Option<Media>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.sheet.is_some() {
            return;
        }
        self.close_board(w, cx);
        if let Err(error) = self.start_sheet(block, None, None, Some((board_id, card_id)), w, cx) {
            self.message = Some(format!("Canvas: {error:#}"));
            cx.notify();
        }
    }

    pub fn close_sheet_for_lock(&mut self, lock: bool, w: &mut Window, cx: &mut Cx) {
        if let Some(session) = &self.sheet {
            if let Some(view) = session.view().cloned() {
                view.update(cx, |ed, cx| ed.finish_and_close(lock, w, cx));
            } else {
                self.finish_sheet_close(Ok(()), lock, w, cx);
            }
        }
    }

    fn start_sheet(
        &mut self,
        block: Option<Media>,
        focus_marker_id: Option<String>,
        focus_y: Option<f64>,
        card: Option<(String, String)>,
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
        let byte_limit = SHEET_BUDGET.saturating_sub(elsewhere);

        let note_pdfs: Vec<NotePdfRef> = draft
            .media
            .iter()
            .filter(|m| m.kind == "pdf")
            .filter_map(|m| {
                m.files.first().map(|f| NotePdfRef {
                    id: m.id.clone(),
                    title: if m.title.is_empty() {
                        "Dokument PDF".into()
                    } else {
                        m.title.clone()
                    },
                    pages: m.pages.unwrap_or(1),
                    base64_data: f.data.clone(),
                })
            })
            .collect();

        let colors = self.colors();
        let new_canvas = card.is_some() && block.is_none() && !read_only;
        let title_init = sheet_title.clone();
        let build_view = move |prepared, w: &mut Window, cx: &mut Cx| {
            let view = cx.new(|cx| {
                let mut editor = CanvasEditor::new(
                    title_init,
                    prepared,
                    byte_limit,
                    read_only,
                    note_pdfs,
                    focus_marker_id,
                    focus_y,
                    w,
                    cx,
                );
                if new_canvas {
                    editor.scene.paper = model::PaperStyle::Blank;
                    editor.dirty = true;
                }
                editor
            });
            Self::subscribe_to_sheet(&view, media_id, read_only, card, w, cx);
            view
        };
        let data = block
            .and_then(|m| m.files.into_iter().next())
            .map(|f| f.data);
        let state = match data {
            Some(data) => {
                let title = sheet_title.clone();
                let prepare = cx.background_executor().spawn(async move {
                    PreparedSheet::from_attachment(&title, Some(&data), colors)
                });
                let task = cx.spawn_in(w, async move |this, cx| {
                    let prepared = prepare.await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        let Some(session) = s.sheet.as_mut() else {
                            return;
                        };
                        let reveal_started = (s.sheet_morph.as_ref().is_none_or(Morph::is_done)
                            && !cx.reduce_motion())
                        .then(Instant::now);
                        session.state = SessionState::Ready {
                            view: build_view(prepared, w, cx),
                            reveal_started,
                        };
                        cx.notify();
                    });
                });
                SessionState::Loading { _task: task }
            }
            None => SessionState::Ready {
                view: build_view(
                    PreparedSheet::from_attachment(&sheet_title, None, colors),
                    w,
                    cx,
                ),
                reveal_started: None,
            },
        };

        self.sheet_morph = (!cx.reduce_motion()).then(|| Morph {
            opening: true,
            started: Instant::now(),
            duration_ms: 185.0,
            card_bounds: origin,
            preview: preview.clone(),
            title: sheet_title.clone(),
        });
        self.sheet = Some(Session {
            state,
            title: sheet_title,
            preview,
            origin,
        });
        cx.notify();
        Ok(())
    }

    fn subscribe_to_sheet(
        view: &Entity<CanvasEditor>,
        media_id: String,
        read_only: bool,
        card: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let view_id = view.entity_id();

        cx.subscribe_in(view, w, move |s, _, ev: &SheetEvent, w, cx| {
            let matches_active = s
                .sheet
                .as_ref()
                .and_then(Session::view)
                .is_some_and(|view| view.entity_id() == view_id);
            if !matches_active {
                return;
            }
            s.last_input = Instant::now();
            match ev {
                SheetEvent::Activity => {}
                SheetEvent::Checkpoint {
                    title,
                    files,
                    preview,
                } => {
                    if !read_only
                        && let Ok((saved_title, saved_preview)) = persist_sheet_files(
                            s,
                            &media_id,
                            title,
                            files.clone(),
                            preview.clone(),
                            true,
                            card.as_ref()
                                .map(|(board, card)| (board.as_str(), card.as_str())),
                            w,
                            cx,
                        )
                        && let Some(sess) = &mut s.sheet
                    {
                        sess.title = saved_title;
                        if saved_preview.is_some() {
                            sess.preview = saved_preview;
                        }
                    }
                    cx.notify();
                }
                SheetEvent::Close {
                    title,
                    files,
                    preview,
                    lock,
                } => {
                    if let Some(session) = &mut s.sheet {
                        session.origin = session
                            .origin
                            .or_else(|| s.sheet_card_bounds.get(&media_id).copied());
                    }
                    let save_res = if let Some(files) = files
                        && !read_only
                    {
                        persist_sheet_files(
                            s,
                            &media_id,
                            title,
                            files.clone(),
                            preview.clone(),
                            false,
                            card.as_ref()
                                .map(|(board, card)| (board.as_str(), card.as_str())),
                            w,
                            cx,
                        )
                        .map(|(title, preview)| {
                            if let Some(session) = &mut s.sheet {
                                session.title = title;
                                if preview.is_some() {
                                    session.preview = preview;
                                }
                            }
                        })
                    } else {
                        Ok(())
                    };

                    s.finish_sheet_close(save_res, *lock, w, cx);
                }
                SheetEvent::Error(msg) => {
                    s.message = Some(format!("Kartka: {msg}"));
                    if !w.is_window_active() {
                        s.sheet = None;
                        s.sheet_morph = None;
                        s.lock(w, cx);
                    }
                    cx.notify();
                }
            }
        })
        .detach();
    }

    fn finish_sheet_close(&mut self, result: Result<()>, lock: bool, w: &mut Window, cx: &mut Cx) {
        let session = self.sheet.take();
        self.sheet_morph = None;
        if result.is_ok() && !lock {
            if !cx.reduce_motion()
                && let Some(session) = session
            {
                self.sheet_morph = Some(Morph {
                    opening: false,
                    started: Instant::now(),
                    duration_ms: 170.0,
                    card_bounds: session.origin,
                    preview: session.preview,
                    title: session.title,
                });
            }
            if let Some(draft) = self.draft.as_ref().filter(|d| !d.read_only) {
                draft.body.update(cx, |ed, cx| ed.focus(w, cx));
            } else {
                self.focus.focus(w, cx);
            }
        }
        if lock || (result.is_err() && !w.is_window_active()) {
            self.lock(w, cx);
        }
        if let Err(err) = result {
            self.message = Some(format!("Kartka: {err}"));
        }
        cx.notify();
    }

    pub fn sheet_page(&self, session: &Session, w: &mut Window, cx: &Cx) -> Div {
        let frame = div().relative().size_full();
        let loading = || {
            sheet_placeholder(
                self.colors(),
                &session.title,
                session.preview.clone(),
                1.0,
                Some(self.t("Otwieranie kartki…", "Opening sheet…")),
            )
        };
        match &session.state {
            SessionState::Loading { .. } => frame.child(loading()),
            SessionState::Ready {
                view,
                reveal_started,
            } => {
                if let Some(started) = reveal_started.filter(|_| !cx.reduce_motion()) {
                    let t = (started.elapsed().as_secs_f32() / 0.16).min(1.0);
                    if t < 1.0 {
                        w.request_animation_frame();
                        let opacity = 1.0 - (1.0 - t).powi(3);
                        return frame.child(loading()).child(
                            div()
                                .absolute()
                                .inset_0()
                                .opacity(opacity)
                                .child(view.clone()),
                        );
                    }
                }
                frame.child(view.clone())
            }
        }
    }

    pub fn sheet_morph_overlay(&self, morph: &Morph, w: &Window, _cx: &Cx) -> Div {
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
        let backdrop_alpha = (0.30 * k).clamp(0.0, 0.34);

        let surface = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(self.colors().wash)
            .border_1()
            .border_color(self.colors().line)
            .shadow_xl()
            .child(sheet_placeholder(
                self.colors(),
                &morph.title,
                morph.preview.clone(),
                k,
                None,
            ));

        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(Rgba {
                r: 0.14,
                g: 0.12,
                b: 0.10,
                a: backdrop_alpha,
            })
            .child(surface)
    }
}

fn sheet_placeholder(
    c: Colors,
    title: &str,
    preview: Option<Arc<Image>>,
    progress: f32,
    status: Option<&str>,
) -> Div {
    let toolbar_placeholder = |width| {
        div()
            .w(px(width))
            .h(px(26.0))
            .flex_none()
            .rounded(px(8.0))
            .bg(c.wash)
    };
    let paper = col()
        .w_full()
        .max_w(px(SHEET_WIDTH))
        .h_full()
        .bg(c.paper)
        .shadow_sm()
        .overflow_hidden();
    let paper = match preview.filter(|_| Hsla::from(c.paper).l >= 0.5) {
        Some(preview) => paper.child(
            img(ImageSource::Image(preview))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .opacity(1.0 - 0.32 * progress),
        ),
        None => paper.child(
            col()
                .px_8()
                .pt_10()
                .gap(px(14.0))
                .opacity(progress)
                .children([0.38, 0.72, 0.61, 0.49].map(|width| {
                    div()
                        .w(relative(width))
                        .h(px(7.0))
                        .rounded_full()
                        .bg(c.line)
                })),
        ),
    };

    col()
        .size_full()
        .bg(c.wash)
        .font_family(APP_FONT_SANS)
        .child(
            row()
                .w_full()
                .h(px(46.))
                .px_3()
                .gap_3()
                .flex_none()
                .bg(c.paper)
                .border_b_1()
                .border_color(c.line)
                .opacity((progress * 1.25).min(1.0))
                .child(toolbar_placeholder(26.0))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.ink)
                        .child(title.to_owned()),
                )
                .child(toolbar_placeholder(52.0))
                .child(toolbar_placeholder(32.0)),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .justify_center()
                .pt(px(14.0 * progress))
                .child(paper)
                .when_some(status, |stage, status| {
                    stage.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                row()
                                    .gap_2()
                                    .px_3()
                                    .h(px(36.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(c.line)
                                    .bg(c.paper)
                                    .shadow_sm()
                                    .text_color(c.dim)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(
                                        Spinner::new().with_size(Size::Small).color(c.red.into()),
                                    )
                                    .child(status.to_owned())
                                    .with_animation(
                                        "sheet-loading-status",
                                        Animation::new(Duration::from_millis(140))
                                            .with_easing(ease_out_quint()),
                                        |badge, t| badge.opacity(t),
                                    ),
                            ),
                    )
                }),
        )
}
