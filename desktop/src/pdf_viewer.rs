//! Pure-Rust PDF rasterization (via `hayro`) and full-featured Apple Preview-style PDF reader.

use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use directories::UserDirs;
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE,
};
use image::{RgbImage, codecs::jpeg::JpegEncoder};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub doc_id: u64,
    pub page: u32,
    pub width_px: u32,
}

pub struct RenderJob {
    pub key: PageKey,
    pub pdf_bytes: Arc<Vec<u8>>,
}

pub struct RenderedPage {
    pub key: PageKey,
    pub image: Result<Arc<Image>, String>,
}

fn pixmap_to_rgb(pixmap: &hayro::vello_cpu::Pixmap) -> RgbImage {
    let w = u32::from(pixmap.width());
    let h = u32::from(pixmap.height());
    let src = pixmap.data_as_u8_slice();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in src.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    RgbImage::from_raw(w, h, rgb).unwrap_or_else(|| RgbImage::new(1, 1))
}

/// Render a single 1-based PDF page into a GPUI Image at the requested target width.
pub fn render_page_image(
    pdf_bytes: &[u8],
    page_1based: u32,
    target_width_px: u32,
) -> Result<Arc<Image>, String> {
    let bytes = Arc::new(pdf_bytes.to_vec());
    let rendered = catch_unwind(AssertUnwindSafe(move || -> Result<Arc<Image>, String> {
        let pdf = Pdf::new(bytes).map_err(|_| "Nie można odczytać pliku PDF.".to_owned())?;
        let idx = page_1based.saturating_sub(1) as usize;
        let page = pdf
            .pages()
            .get(idx)
            .ok_or_else(|| format!("Strona {page_1based} nie istnieje."))?;
        let (pw, ph) = page.render_dimensions();
        let base_w = pw.max(1.0);
        let base_h = ph.max(1.0);
        let scale = (target_width_px as f32 / base_w)
            .clamp(0.15, 3.2)
            .min(2800.0 / base_h);
        let cache = RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let rgb = pixmap_to_rgb(&pixmap);
        let mut encoded = Vec::new();
        JpegEncoder::new_with_quality(&mut encoded, if target_width_px <= 260 { 76 } else { 90 })
            .encode_image(&rgb)
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(Image::from_bytes(ImageFormat::Jpeg, encoded)))
    }));
    match rendered {
        Ok(res) => res,
        Err(_) => Err("Nie udało się wyrenderować tej strony PDF.".to_owned()),
    }
}

/// Render a compact JPEG thumbnail (<= 24 KiB) of page 1 for inline note & chat cards.
pub fn render_cover_thumbnail(pdf_bytes: &[u8]) -> Option<Vec<u8>> {
    let bytes = Arc::new(pdf_bytes.to_vec());
    catch_unwind(AssertUnwindSafe(move || {
        let pdf = Pdf::new(bytes).ok()?;
        let page = pdf.pages().first()?;
        let (pw, _) = page.render_dimensions();
        let scale = (180.0 / pw.max(1.0)).clamp(0.1, 1.5);
        let cache = RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let rgb = pixmap_to_rgb(&pixmap);
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 70)
            .encode_image(&rgb)
            .ok()?;
        if out.len() <= 24576 { Some(out) } else { None }
    }))
    .ok()
    .flatten()
}

pub fn start_renderer() -> (
    mpsc::Sender<RenderJob>,
    async_channel::Receiver<RenderedPage>,
) {
    let (tx, rx) = mpsc::channel::<RenderJob>();
    let (out_tx, out_rx) = async_channel::unbounded();
    thread::Builder::new()
        .name("notatnik-pdf-render".into())
        .spawn(move || {
            for job in rx {
                let image = render_page_image(&job.pdf_bytes, job.key.page, job.key.width_px);
                if out_tx
                    .send_blocking(RenderedPage {
                        key: job.key,
                        image,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("spawn pdf renderer");
    (tx, out_rx)
}

pub struct PdfViewer {
    pub doc_id: u64,
    pub title: String,
    pub bytes: Arc<Vec<u8>>,
    pub total_pages: u32,
    pub page: u32,
    pub zoom: f32,
    pub show_thumbs: bool,
    pub show_text: bool,
    pub search_open: bool,
    pub search_input: Field,
    pub search_hits: Vec<(u32, String)>,
    pub search_cursor: usize,
    pub extracted_pages: Vec<String>,
    pub page_cache: HashMap<(u32, u32), Arc<Image>>,
    pub thumb_cache: HashMap<u32, Arc<Image>>,
    pub pending: std::collections::HashSet<PageKey>,
    pub page_error: Option<String>,
    pub scroll: ScrollHandle,
    pub thumbs_scroll: ScrollHandle,
}

impl PdfViewer {
    pub fn open(
        doc_id: u64,
        block: &Media,
        initial_page: u32,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Result<Self, String> {
        let file = block
            .files
            .first()
            .ok_or_else(|| "Brak pliku PDF.".to_owned())?;
        let raw_bytes = STANDARD
            .decode(file.data.as_bytes())
            .map_err(|_| "Uszkodzony załącznik PDF.".to_owned())?;
        let extracted_pages: Vec<String> = if let Some(text) = &block.text {
            notatnik_core::pdf::split_pages(text)
                .into_iter()
                .map(|(_, t)| t.to_owned())
                .collect()
        } else if let Ok(summary) = notatnik_core::pdf::extract_pdf(&raw_bytes) {
            summary.page_texts
        } else {
            vec![]
        };
        let total_pages = block
            .pages
            .unwrap_or_else(|| extracted_pages.len().max(1) as u32)
            .max(1);
        let page = initial_page.clamp(1, total_pages);
        let search_input = input("", "Szukaj w dokumencie…", false, w, cx);
        cx.subscribe_in(&search_input, w, |s, _, ev: &InputEvent, _, cx| {
            if s.panel == Panel::PdfViewer && matches!(ev, InputEvent::Change) {
                s.update_pdf_search(cx);
            }
        })
        .detach();
        Ok(Self {
            doc_id,
            title: if block.title.is_empty() {
                "Dokument PDF".into()
            } else {
                block.title.clone()
            },
            bytes: Arc::new(raw_bytes),
            total_pages,
            page,
            zoom: 1.0,
            show_thumbs: total_pages > 1,
            show_text: false,
            search_open: false,
            search_input,
            search_hits: Vec::new(),
            search_cursor: 0,
            extracted_pages,
            page_cache: HashMap::new(),
            thumb_cache: HashMap::new(),
            pending: std::collections::HashSet::new(),
            page_error: None,
            scroll: ScrollHandle::new(),
            thumbs_scroll: ScrollHandle::new(),
        })
    }

    pub fn current_width_px(&self) -> u32 {
        ((860.0 * self.zoom).round() as u32).clamp(480, 2200)
    }
}

impl Notebook {
    pub fn open_pdf(&mut self, block: &Media, initial_page: u32, w: &mut Window, cx: &mut Cx) {
        self.pdf_seq = self.pdf_seq.wrapping_add(1);
        match PdfViewer::open(self.pdf_seq, block, initial_page, w, cx) {
            Ok(viewer) => {
                self.pdf_viewer = Some(viewer);
                self.panel = Panel::PdfViewer;
                self.request_pdf_visible_pages();
                self.focus.focus(w, cx);
                cx.notify();
            }
            Err(err) => {
                self.message = Some(err);
                cx.notify();
            }
        }
    }

    pub fn request_pdf_visible_pages(&mut self) {
        let Some(viewer) = self.pdf_viewer.as_mut() else {
            return;
        };
        let target_w = viewer.current_width_px();
        // Queue current page + immediate neighbors for instantaneous flipping.
        let neighbors = [
            viewer.page,
            viewer.page.saturating_add(1).min(viewer.total_pages),
            viewer.page.saturating_sub(1).max(1),
        ];
        for p in neighbors {
            if !viewer.page_cache.contains_key(&(p, target_w)) {
                let key = PageKey {
                    doc_id: viewer.doc_id,
                    page: p,
                    width_px: target_w,
                };
                if viewer.pending.insert(key) {
                    let _ = self.pdf_render.send(RenderJob {
                        key,
                        pdf_bytes: viewer.bytes.clone(),
                    });
                }
            }
        }
        // Queue sidebar thumbnails (up to 36 pages around current page).
        if viewer.show_thumbs {
            let start = viewer.page.saturating_sub(12).max(1);
            let end = (start + 35).min(viewer.total_pages);
            for p in start..=end {
                if !viewer.thumb_cache.contains_key(&p) {
                    let key = PageKey {
                        doc_id: viewer.doc_id,
                        page: p,
                        width_px: 180,
                    };
                    if viewer.pending.insert(key) {
                        let _ = self.pdf_render.send(RenderJob {
                            key,
                            pdf_bytes: viewer.bytes.clone(),
                        });
                    }
                }
            }
        }
    }

    pub fn receive_pdf_page(&mut self, rendered: RenderedPage, cx: &mut Cx) {
        let Some(viewer) = self.pdf_viewer.as_mut() else {
            return;
        };
        if viewer.doc_id != rendered.key.doc_id {
            return;
        }
        viewer.pending.remove(&rendered.key);
        match rendered.image {
            Ok(img) => {
                if rendered.key.width_px <= 200 {
                    viewer.thumb_cache.insert(rendered.key.page, img);
                } else {
                    if viewer.page_cache.len() > 14 {
                        let cur = viewer.page;
                        viewer.page_cache.retain(|&(p, _), _| p.abs_diff(cur) <= 3);
                    }
                    viewer
                        .page_cache
                        .insert((rendered.key.page, rendered.key.width_px), img);
                    if rendered.key.page == viewer.page {
                        viewer.page_error = None;
                    }
                }
            }
            Err(err) => {
                if rendered.key.page == viewer.page && rendered.key.width_px > 200 {
                    viewer.page_error = Some(err);
                }
            }
        }
        cx.notify();
    }

    pub fn step_pdf_page(&mut self, delta: i32) {
        if let Some(viewer) = self.pdf_viewer.as_mut() {
            let next = (viewer.page as i32 + delta).clamp(1, viewer.total_pages as i32) as u32;
            if next != viewer.page {
                viewer.page = next;
                viewer.page_error = None;
                viewer.scroll.set_offset(point(px(0.), px(0.)));
                self.request_pdf_visible_pages();
            }
        }
    }

    pub fn zoom_pdf(&mut self, delta: f32) {
        if let Some(viewer) = self.pdf_viewer.as_mut() {
            viewer.zoom = (viewer.zoom + delta).clamp(0.6, 2.2);
            self.request_pdf_visible_pages();
        }
    }

    pub fn update_pdf_search(&mut self, cx: &mut Cx) {
        let Some(viewer) = self.pdf_viewer.as_mut() else {
            return;
        };
        let query = viewer.search_input.read(cx).value().trim().to_lowercase();
        viewer.search_hits.clear();
        viewer.search_cursor = 0;
        if query.is_empty() {
            cx.notify();
            return;
        }
        for (idx, text) in viewer.extracted_pages.iter().enumerate() {
            let lower = text.to_lowercase();
            if let Some(pos) = lower.find(&query) {
                let start = pos.saturating_sub(36);
                let mut s = start;
                while s > 0 && !text.is_char_boundary(s) {
                    s -= 1;
                }
                let mut e = (pos + query.len() + 64).min(text.len());
                while e < text.len() && !text.is_char_boundary(e) {
                    e += 1;
                }
                let snippet = text[s..e].replace('\n', " ");
                viewer.search_hits.push(((idx + 1) as u32, snippet));
            }
        }
        if let Some(&(first_page, _)) = viewer.search_hits.first() {
            viewer.page = first_page;
            self.request_pdf_visible_pages();
        }
        cx.notify();
    }

    pub fn step_pdf_search(&mut self, forward: bool) {
        if let Some(viewer) = self.pdf_viewer.as_mut()
            && !viewer.search_hits.is_empty()
        {
            let len = viewer.search_hits.len();
            viewer.search_cursor = if forward {
                (viewer.search_cursor + 1) % len
            } else {
                (viewer.search_cursor + len - 1) % len
            };
            viewer.page = viewer.search_hits[viewer.search_cursor].0;
            self.request_pdf_visible_pages();
        }
    }

    pub fn save_pdf_copy(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(viewer) = self.pdf_viewer.as_ref() else {
            return;
        };
        let bytes = viewer.bytes.clone();
        let suggested = if viewer.title.to_lowercase().ends_with(".pdf") {
            viewer.title.clone()
        } else {
            format!("{}.pdf", viewer.title)
        };
        let Some(dirs) = UserDirs::new() else {
            return;
        };
        let save = cx.prompt_for_new_path(
            dirs.document_dir().unwrap_or(dirs.home_dir()),
            Some(&suggested),
        );
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(path))) = save.await {
                let result = std::fs::write(&path, bytes.as_slice());
                let _ = this.update_in(cx, |s, _, cx| {
                    s.message = Some(match result {
                        Ok(()) => s
                            .t("Zapisano kopię dokumentu PDF.", "Saved PDF copy.")
                            .into(),
                        Err(e) => format!("PDF: {e}"),
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn pdf_viewer_view(&self, w: &Window, cx: &Cx) -> Div {
        let Some(viewer) = self.pdf_viewer.as_ref() else {
            return col();
        };
        let bg = rgb(0x161618);
        let bar_bg = rgb(0x1e1e21);
        let surface = rgb(0x252529);
        let border = rgb(0x323237);
        let ink = rgb(0xf4f4f6);
        let dim = rgb(0x9d9da6);
        let accent = rgb(0xff8b76);

        let target_w = viewer.current_width_px();
        let display_w = (w.viewport_size().width
            - px(if viewer.show_thumbs { 188. } else { 0. })
            - px(if viewer.show_text { 320. } else { 0. })
            - px(64.))
        .min(px(860. * viewer.zoom))
        .max(px(320.));

        let top_bar =
            row()
                .w_full()
                .h(px(52.))
                .px_4()
                .gap_2()
                .bg(bar_bg)
                .border_b_1()
                .border_color(border)
                .child(
                    btn(cx, "pdf-thumbs", icon(I::PanelLeft), |s, _, _| {
                        if let Some(v) = s.pdf_viewer.as_mut() {
                            v.show_thumbs = !v.show_thumbs;
                            s.request_pdf_visible_pages();
                        }
                    })
                    .text_color(if viewer.show_thumbs { accent } else { dim }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(viewer.title.clone()),
                )
                .child(
                    row()
                        .gap_1()
                        .bg(surface)
                        .rounded(px(9.))
                        .px_1()
                        .child(
                            btn(cx, "pdf-prev", icon(I::ChevronLeft), |s, _, _| {
                                s.step_pdf_page(-1)
                            })
                            .size(px(28.))
                            .px_0()
                            .text_color(if viewer.page > 1 { ink } else { dim }),
                        )
                        .child(
                            div()
                                .px_2()
                                .text_size(px(13.))
                                .text_color(ink)
                                .child(format!("{} / {}", viewer.page, viewer.total_pages)),
                        )
                        .child(
                            btn(cx, "pdf-next", icon(I::ChevronRight), |s, _, _| {
                                s.step_pdf_page(1)
                            })
                            .size(px(28.))
                            .px_0()
                            .text_color(
                                if viewer.page < viewer.total_pages {
                                    ink
                                } else {
                                    dim
                                },
                            ),
                        ),
                )
                .child(
                    row()
                        .gap_1()
                        .bg(surface)
                        .rounded(px(9.))
                        .px_1()
                        .child(
                            btn(cx, "pdf-zout", icon(I::ZoomOut), |s, _, _| s.zoom_pdf(-0.2))
                                .size(px(28.))
                                .px_0()
                                .text_color(ink),
                        )
                        .child(
                            btn(
                                cx,
                                "pdf-zreset",
                                format!("{}%", (viewer.zoom * 100.0).round() as i32),
                                |s, _, _| {
                                    if let Some(v) = s.pdf_viewer.as_mut() {
                                        v.zoom = 1.0;
                                        s.request_pdf_visible_pages();
                                    }
                                },
                            )
                            .h(px(28.))
                            .px_2()
                            .text_size(px(12.))
                            .text_color(dim),
                        )
                        .child(
                            btn(cx, "pdf-zin", icon(I::ZoomIn), |s, _, _| s.zoom_pdf(0.2))
                                .size(px(28.))
                                .px_0()
                                .text_color(ink),
                        ),
                )
                .child(
                    btn(cx, "pdf-search-btn", icon(I::Search), |s, w, cx| {
                        if let Some(v) = s.pdf_viewer.as_mut() {
                            v.search_open = !v.search_open;
                            if v.search_open {
                                v.search_input.update(cx, |inp, cx| inp.focus(w, cx));
                            }
                        }
                    })
                    .text_color(if viewer.search_open { accent } else { dim }),
                )
                .child(
                    btn(
                        cx,
                        "pdf-text-btn",
                        label(I::FileText, self.t("Tekst", "Text")),
                        |s, _, _| {
                            if let Some(v) = s.pdf_viewer.as_mut() {
                                v.show_text = !v.show_text;
                            }
                        },
                    )
                    .text_color(if viewer.show_text { accent } else { dim }),
                )
                .child(
                    btn(cx, "pdf-export", icon(I::Download), |s, w, cx| {
                        s.save_pdf_copy(w, cx)
                    })
                    .text_color(dim),
                )
                .child(
                    btn(cx, "pdf-close", icon(I::X), |s, w, cx| {
                        s.pdf_viewer = None;
                        s.dismiss(w, cx);
                    })
                    .text_color(ink),
                );

        let search_strip = if viewer.search_open {
            let count_label = if viewer.search_hits.is_empty() {
                if viewer.search_input.read(cx).value().trim().is_empty() {
                    String::new()
                } else {
                    self.t("Brak wyników", "No matches").to_owned()
                }
            } else {
                format!(
                    "{} / {} {}",
                    viewer.search_cursor + 1,
                    viewer.search_hits.len(),
                    self.t("stron", "pages")
                )
            };
            Some(
                row()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .bg(bar_bg)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .w(px(280.))
                            .child(Input::new(&viewer.search_input).cleanable(true)),
                    )
                    .child(div().text_size(px(12.)).text_color(dim).child(count_label))
                    .when(!viewer.search_hits.is_empty(), |r| {
                        r.child(
                            btn(cx, "pdf-hit-prev", icon(I::ChevronUp), |s, _, _| {
                                s.step_pdf_search(false)
                            })
                            .size(px(28.))
                            .px_0()
                            .text_color(ink),
                        )
                        .child(
                            btn(cx, "pdf-hit-next", icon(I::ChevronDown), |s, _, _| {
                                s.step_pdf_search(true)
                            })
                            .size(px(28.))
                            .px_0()
                            .text_color(ink),
                        )
                    })
                    .child(space()),
            )
        } else {
            None
        };

        let mut body_row = row().flex_1().min_h_0().w_full().items_stretch();

        // Collapsible left thumbnail rail
        if viewer.show_thumbs {
            let mut rail = col()
                .id("pdf-thumb-rail")
                .w(px(164.))
                .h_full()
                .flex_none()
                .bg(bar_bg)
                .border_r_1()
                .border_color(border)
                .p_3()
                .gap_3()
                .overflow_y_scroll()
                .track_scroll(&viewer.thumbs_scroll);
            let start = viewer.page.saturating_sub(12).max(1);
            let end = (start + 35).min(viewer.total_pages);
            for p in start..=end {
                let active = p == viewer.page;
                let has_hit = viewer.search_hits.iter().any(|(hp, _)| *hp == p);
                let thumb_box = div()
                    .w(px(116.))
                    .h(px(154.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .bg(rgb(0xfffefa))
                    .border_2()
                    .border_color(if active {
                        accent
                    } else if has_hit {
                        rgb(0xe0a958)
                    } else {
                        border
                    })
                    .child(if let Some(image) = viewer.thumb_cache.get(&p).cloned() {
                        img(ImageSource::Image(image))
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .text_color(rgb(0x9a938b))
                            .child(format!("{p}"))
                            .into_any_element()
                    });
                rail = rail.child(
                    btn(
                        cx,
                        ("pdf-thumb", p as usize),
                        col().items_center().gap_1().child(thumb_box).child(
                            div()
                                .text_size(px(11.))
                                .text_color(if active { accent } else { dim })
                                .child(format!("{p}")),
                        ),
                        move |s, _, _| {
                            if let Some(v) = s.pdf_viewer.as_mut() {
                                v.page = p;
                                v.page_error = None;
                                v.scroll.set_offset(point(px(0.), px(0.)));
                                s.request_pdf_visible_pages();
                            }
                        },
                    )
                    .h_auto()
                    .px_0()
                    .py_1(),
                );
            }
            body_row = body_row.child(rail);
        }

        // Center rendered page viewport
        let page_view: AnyElement =
            if let Some(image) = viewer.page_cache.get(&(viewer.page, target_w)).cloned() {
                div()
                    .w(display_w)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .shadow_xl()
                    .bg(rgb(0xffffff))
                    .child(
                        img(ImageSource::Image(image))
                            .w_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element()
            } else if let Some(err) = &viewer.page_error {
                col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_8()
                    .text_color(dim)
                    .child(icon(I::FileText).size(px(32.)))
                    .child(err.clone())
                    .into_any_element()
            } else {
                div()
                    .w(display_w)
                    .h(px(620.))
                    .rounded(px(8.))
                    .bg(surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(dim)
                    .child(self.t("Renderowanie strony…", "Rendering page…"))
                    .into_any_element()
            };

        body_row = body_row.child(
            div()
                .id("pdf-stage")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_scroll()
                .track_scroll(&viewer.scroll)
                .p_6()
                .child(col().w_full().items_center().child(page_view)),
        );

        // Optional extracted text drawer
        if viewer.show_text {
            let page_text = viewer
                .extracted_pages
                .get(viewer.page.saturating_sub(1) as usize)
                .cloned()
                .unwrap_or_default();
            let copy_text = page_text.clone();
            body_row = body_row.child(
                col()
                    .w(px(320.))
                    .h_full()
                    .flex_none()
                    .bg(bar_bg)
                    .border_l_1()
                    .border_color(border)
                    .p_4()
                    .gap_3()
                    .child(
                        row()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(format!(
                                        "{} {}",
                                        self.t("Tekst · str.", "Text · p."),
                                        viewer.page
                                    )),
                            )
                            .when(!page_text.is_empty(), |r| {
                                r.child(
                                    btn(
                                        cx,
                                        "pdf-copy-txt",
                                        label(I::Copy, self.t("Kopiuj", "Copy")),
                                        move |s, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_text.clone(),
                                            ));
                                            s.message = Some(
                                                s.t(
                                                    "Skopiowano tekst strony.",
                                                    "Copied page text.",
                                                )
                                                .into(),
                                            );
                                        },
                                    )
                                    .bg(surface)
                                    .text_color(ink),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("pdf-text-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(if page_text.is_empty() { dim } else { ink })
                            .child(if page_text.is_empty() {
                                self.t(
                                    "Ta strona nie zawiera warstwy tekstowej (np. skan).",
                                    "No selectable text layer found on this page.",
                                )
                                .to_owned()
                            } else {
                                page_text
                            }),
                    ),
            );
        }

        col()
            .size_full()
            .bg(bg)
            .text_color(ink)
            .child(top_bar)
            .when_some(search_strip, |c, strip| c.child(strip))
            .child(body_row)
    }
}
