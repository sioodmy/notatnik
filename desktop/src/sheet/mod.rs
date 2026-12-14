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

pub use canvas_view::{CanvasEditor, SheetEvent};
pub use math_render::HANDWRITING_FONT_BYTES;

use super::*;
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use model::{SHEET_BUDGET, SheetScene};
use pdf_drawer::NotePdfRef;
use std::sync::Arc;
use store::Attachment;

pub struct Session {
    pub view: Entity<CanvasEditor>,
    pub title: String,
    pub preview: Option<Arc<Image>>,
    pub origin: Option<Bounds<Pixels>>,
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
    } else if checkpoint_only {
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
        });
        draft.media_changed = true;
        let body = draft.body.clone();
        body.update(cx, |ed, cx| ed.insert_media(media_id.to_owned(), w, cx));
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
        if let Err(error) = self.start_sheet(block, focus_marker_id, focus_y, w, cx) {
            self.message = Some(format!("Kartka: {error:#}"));
        }
    }

    pub fn close_sheet_for_lock(&mut self, lock: bool, w: &mut Window, cx: &mut Cx) {
        if let Some(session) = &self.sheet {
            let view = session.view.clone();
            view.update(cx, |ed, cx| ed.finish_and_close(lock, w, cx));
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
        let byte_limit = SHEET_BUDGET.saturating_sub(elsewhere);

        let scene: SheetScene = block
            .as_ref()
            .and_then(|m| m.files.first())
            .and_then(|f| STANDARD.decode(f.data.as_bytes()).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();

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

        let title_init = sheet_title.clone();
        let view = cx.new(|cx| {
            CanvasEditor::new(
                title_init,
                scene,
                byte_limit,
                read_only,
                note_pdfs,
                focus_marker_id,
                focus_y,
                w,
                cx,
            )
        });
        let view_id = view.entity_id();
        let mid_sub = media_id.clone();

        cx.subscribe_in(&view, w, move |s, _, ev: &SheetEvent, w, cx| {
            let matches_active = s
                .sheet
                .as_ref()
                .is_some_and(|sess| sess.view.entity_id() == view_id);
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
                            &mid_sub,
                            title,
                            files.clone(),
                            preview.clone(),
                            true,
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
                    let (closing_title, closing_preview, closing_origin) = s
                        .sheet
                        .as_ref()
                        .map(|sess| (sess.title.clone(), sess.preview.clone(), sess.origin))
                        .unwrap_or_else(|| (title.clone(), preview.clone(), None));
                    let mut final_title = closing_title;
                    let mut final_preview = closing_preview;

                    let save_res = if let Some(files) = files {
                        if read_only {
                            Ok(())
                        } else {
                            persist_sheet_files(
                                s,
                                &mid_sub,
                                title,
                                files.clone(),
                                preview.clone(),
                                false,
                                w,
                                cx,
                            )
                            .map(|(t, p)| {
                                final_title = t;
                                if p.is_some() {
                                    final_preview = p;
                                }
                            })
                        }
                    } else {
                        Ok(())
                    };

                    s.sheet = None;
                    if save_res.is_ok() && !*lock {
                        s.sheet_morph = Some(Morph {
                            opening: false,
                            started: Instant::now(),
                            duration_ms: 170.0,
                            card_bounds: closing_origin
                                .or_else(|| s.sheet_card_bounds.get(&mid_sub).copied()),
                            preview: final_preview,
                            title: final_title,
                        });
                        if let Some(draft) = s.draft.as_ref().filter(|d| !d.read_only) {
                            draft.body.update(cx, |ed, cx| ed.focus(w, cx));
                        } else {
                            s.focus.focus(w, cx);
                        }
                    } else {
                        s.sheet_morph = None;
                    }
                    if *lock || (save_res.is_err() && !w.is_window_active()) {
                        s.lock(w, cx);
                    }
                    if let Err(err) = save_res {
                        s.message = Some(format!("Kartka: {err}"));
                    }
                    cx.notify();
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

        self.sheet_morph = Some(Morph {
            opening: true,
            started: Instant::now(),
            duration_ms: 185.0,
            card_bounds: origin,
            preview: preview.clone(),
            title: sheet_title.clone(),
        });
        self.sheet = Some(Session {
            view,
            title: sheet_title,
            preview,
            origin,
        });
        cx.notify();
        Ok(())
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

        // Matching header silhouette for the 46px minimalist Chrome bar
        surface = surface.child(
            row()
                .w_full()
                .h(px(46.))
                .px_3()
                .gap_3()
                .flex_none()
                .bg(rgba(0xfcfbfaf6))
                .border_b_1()
                .border_color(rgb(0xe8e2da))
                .opacity((k * 1.25).clamp(0.0, 1.0))
                .child(icon(I::PanelLeft).text_color(rgb(0x6c655f)))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0x242120))
                        .child(morph.title.clone()),
                )
                .child(
                    div()
                        .w(px(34.))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(9.))
                        .bg(rgb(0xb44635))
                        .text_color(rgb(0xffffff))
                        .child(icon(I::Check)),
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
                    .opacity((0.68 + 0.32 * (1.0 - k)).clamp(0.5, 1.0)),
            );
        }

        surface = surface.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .justify_center()
                .pt(px(12. * k))
                .child(paper_card),
        );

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
