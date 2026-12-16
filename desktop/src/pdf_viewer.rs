//! The desktop PDF reader and its background rasterizer.

mod export;
mod text;
mod view;

use self::text::{TextPage, query_key};
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use directories::UserDirs;
use gpui_component::VirtualListScrollHandle;
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE,
};
use image::{RgbImage, codecs::jpeg::JpegEncoder};
use notatnik_core::pdf::{Annotation, MAX_ANNOTATION_GEOMETRY, MAX_ANNOTATIONS, Mark};
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub doc_id: u64,
    pub page: u32,
    pub width_px: u32,
    palette: Option<PagePalette>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PagePalette {
    ink: [u8; 3],
    paper: [u8; 3],
}

impl PagePalette {
    pub(crate) fn new(colors: Colors) -> Self {
        let channels = |c: Rgba| [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
        Self {
            ink: channels(colors.ink),
            paper: channels(colors.paper),
        }
    }

    fn recolor(self, image: &mut RgbImage) {
        for pixel in image.pixels_mut() {
            pixel.0 = self.map_pixel(pixel.0);
        }
    }

    pub(crate) fn map_pixel(self, pixel: [u8; 3]) -> [u8; 3] {
        let [r, g, b] = pixel.map(|v| f32::from(v) / 255.0);
        let low = r.min(g).min(b);
        let high = r.max(g).max(b);
        let tone = r * 0.2126 + g * 0.7152 + b * 0.0722;
        // Keep saturated graphics recognizable while mapping neutral ink and paper.
        let keep = (high - low).sqrt();
        std::array::from_fn(|i| {
            let grayscale = f32::from(self.ink[i]) * (1.0 - tone) + f32::from(self.paper[i]) * tone;
            (grayscale * (1.0 - keep) + f32::from(pixel[i]) * keep).round() as u8
        })
    }
}

pub struct RenderJob {
    pub key: PageKey,
    pub pdf_bytes: Arc<Vec<u8>>,
    cancelled: Arc<AtomicBool>,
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

fn render_page_image(pdf: &Pdf, key: PageKey) -> Result<Arc<Image>, String> {
    let PageKey {
        page: page_1based,
        width_px: target_width_px,
        palette,
        ..
    } = key;
    let rendered = catch_unwind(AssertUnwindSafe(|| -> Result<Arc<Image>, String> {
        let idx = (page_1based - 1) as usize;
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
        let mut rgb = pixmap_to_rgb(&pixmap);
        if let Some(palette) = palette {
            palette.recolor(&mut rgb);
        }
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

/// Render a compact JPEG thumbnail (<= 24 KiB) of page 1 for inline note cards.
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
                if job.cancelled.load(Ordering::Relaxed) {
                    continue;
                }
                let image = catch_unwind(AssertUnwindSafe(|| Pdf::new(job.pdf_bytes)))
                    .ok()
                    .and_then(Result::ok)
                    .ok_or_else(|| "Nie można odczytać pliku PDF.".to_owned())
                    .and_then(|pdf| render_page_image(&pdf, job.key));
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Read,
    Ink,
    Highlight,
}

enum Gesture {
    Ink(Vec<[f32; 2]>),
    Highlight { start: usize, end: usize },
}

enum PdfJump {
    Page,
    Match([f32; 4]),
}

const PAGE_GAP: Pixels = px(16.);
const SIDE_PADDING: Pixels = px(24.);

struct PdfLayout {
    width: Pixels,
    rows: Rc<Vec<Size<Pixels>>>,
    starts: Vec<Pixels>,
}

impl PdfLayout {
    fn new(width: Pixels, content_width: Pixels, aspects: &[f32]) -> Self {
        let rows: Vec<_> = aspects
            .iter()
            .enumerate()
            .map(|(i, aspect)| {
                let bottom = if i + 1 == aspects.len() {
                    PAGE_GAP
                } else {
                    px(0.)
                };
                size(content_width, PAGE_GAP + width * *aspect + bottom)
            })
            .collect();
        let mut starts = Vec::with_capacity(rows.len());
        let mut end = px(0.);
        for row in &rows {
            starts.push(end);
            end += row.height;
        }
        Self {
            width,
            rows: Rc::new(rows),
            starts,
        }
    }

    fn row_at(&self, y: Pixels) -> usize {
        self.starts
            .partition_point(|start| *start <= y)
            .saturating_sub(1)
            .min(self.rows.len() - 1)
    }
}

struct SearchHit {
    page: u32,
    bytes: Range<usize>,
}

pub struct PdfViewer {
    doc_id: u64,
    note_id: String,
    media_id: String,
    title: String,
    bytes: Arc<Vec<u8>>,
    aspects: Vec<f32>,
    page: u32,
    zoom: f32,
    recolor: bool,
    show_thumbs: bool,
    show_text: bool,
    pub search_open: bool,
    pub search_input: Field,
    search_hits: Vec<SearchHit>,
    search_cursor: usize,
    suggestions: Vec<String>,
    search_scroll: UniformListScrollHandle,
    index: Option<Vec<TextPage>>,
    annotations: Vec<Annotation>,
    writable: bool,
    tool: Tool,
    gesture: Option<(u32, Gesture)>,
    cache: HashMap<PageKey, Arc<Image>>,
    pending: HashSet<PageKey>,
    errors: HashMap<PageKey, String>,
    cancelled: Arc<AtomicBool>,
    scroll: VirtualListScrollHandle,
    layout: Option<PdfLayout>,
    painted_scroll_y: Rc<Cell<Pixels>>,
    thumbs_scroll: UniformListScrollHandle,
    jump: Option<PdfJump>,
}

impl Drop for PdfViewer {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl PdfViewer {
    fn total_pages(&self) -> u32 {
        self.aspects.len() as u32
    }

    fn text_page(&self, page: u32) -> Option<&TextPage> {
        self.index.as_ref()?.get((page - 1) as usize)
    }

    fn key(&self, page: u32, thumbnail: bool, colors: Colors) -> PageKey {
        PageKey {
            doc_id: self.doc_id,
            page,
            width_px: if thumbnail {
                180
            } else {
                (900.0 * self.zoom).round() as u32
            },
            palette: self.recolor.then(|| PagePalette::new(colors)),
        }
    }

    fn queue(&mut self, key: PageKey, renderer: &mpsc::Sender<RenderJob>) {
        let thumbnail = key.width_px == 180;
        // Keep old scroll positions from filling the renderer's queue during a fast scroll.
        let limit = if thumbnail { 4 } else { 3 };
        if self.cache.contains_key(&key)
            || self.errors.contains_key(&key)
            || self
                .pending
                .iter()
                .filter(|k| (k.width_px == 180) == thumbnail)
                .count()
                >= limit
            || !self.pending.insert(key)
        {
            return;
        }
        if renderer
            .send(RenderJob {
                key,
                pdf_bytes: self.bytes.clone(),
                cancelled: self.cancelled.clone(),
            })
            .is_err()
        {
            self.pending.remove(&key);
            self.errors
                .insert(key, "Nie działa proces renderowania PDF.".into());
        }
    }

    fn document_width(&self, viewport_width: Pixels) -> Pixels {
        let sidebar = if self.search_open {
            search_rail_width(viewport_width)
        } else if self.show_thumbs {
            px(142.)
        } else {
            px(0.)
        };
        let text = if self.show_text {
            text_rail_width(viewport_width)
        } else {
            px(0.)
        };
        (viewport_width - sidebar - text).max(px(0.))
    }

    fn set_active_page(&mut self, page: u32) {
        if self.page != page {
            self.page = page;
            self.thumbs_scroll
                .scroll_to_item((page - 1) as usize, ScrollStrategy::Nearest);
        }
    }

    fn prepare_layout(&mut self, viewport: Size<Pixels>) {
        let pane_width = self.document_width(viewport.width);
        let width = (pane_width - SIDE_PADDING * 2.).clamp(px(140.), px(900.)) * self.zoom;
        let content_width = pane_width.max(width + SIDE_PADDING * 2.);
        let mut offset = self.scroll.offset();
        let max_top = self.scroll.max_offset().y;
        let top = (-offset.y).clamp(px(0.), max_top);
        let jump = self.jump.take();
        if let Some(layout) = &self.layout
            && jump.is_none()
            && top != -self.painted_scroll_y.get()
        {
            let page = if top == px(0.) {
                1
            } else if top == max_top {
                self.total_pages()
            } else {
                // Ignore the sliver of the previous page just above the reading area.
                let reading_line = top + px(48.).min(self.scroll.bounds().size.height / 4.);
                layout.row_at(reading_line) as u32 + 1
            };
            self.gesture = None;
            self.set_active_page(page);
        }

        if self
            .layout
            .as_ref()
            .is_none_or(|layout| layout.width != width || layout.rows[0].width != content_width)
        {
            let layout = PdfLayout::new(width, content_width, &self.aspects);
            if let Some(old) = &self.layout {
                if self.page == self.total_pages() && top > px(0.) && max_top - top < px(1.) {
                    let last = layout.rows.len() - 1;
                    offset.y = -(layout.starts[last] + layout.rows[last].height);
                } else {
                    let row = old.row_at(top);
                    let progress = (top - old.starts[row]) / old.rows[row].height;
                    offset.y = -(layout.starts[row] + layout.rows[row].height * progress);
                }
            }
            self.layout = Some(layout);
        }

        let layout = self.layout.as_ref().unwrap();
        let row = (self.page - 1) as usize;
        match jump {
            Some(PdfJump::Page) => offset = point(px(0.), -layout.starts[row]),
            Some(PdfJump::Match([x0, y0, x1, y1])) => {
                let pane_height = self.scroll.bounds().size.height;
                let x = (content_width - width) / 2. + width * ((x0 + x1) / 2.);
                let y =
                    layout.starts[row] + PAGE_GAP + width * self.aspects[row] * ((y0 + y1) / 2.);
                if x < -offset.x || x > -offset.x + pane_width {
                    offset.x = pane_width / 2. - x;
                }
                if y < -offset.y || y > -offset.y + pane_height {
                    offset.y = pane_height / 2. - y;
                }
            }
            None => {}
        }
        self.scroll.set_offset(offset);
    }
}

fn search_rail_width(width: Pixels) -> Pixels {
    (width * 0.33).clamp(px(185.), px(308.))
}

fn text_rail_width(width: Pixels) -> Pixels {
    (width * 0.28).clamp(px(150.), px(305.))
}

impl Notebook {
    pub fn open_pdf(
        &mut self,
        block: &Media,
        note_id: &str,
        book_id: &str,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let parsed = (|| {
            let raw = STANDARD.decode(block.files.first()?.data.as_bytes()).ok()?;
            let bytes = Arc::new(raw);
            let pdf = catch_unwind(AssertUnwindSafe(|| Pdf::new(bytes.clone())))
                .ok()?
                .ok()?;
            let aspects: Vec<_> = pdf
                .pages()
                .iter()
                .map(|p| {
                    let (width, height) = p.render_dimensions();
                    let aspect = height / width;
                    if aspect.is_finite() && aspect > 0.0 {
                        aspect
                    } else {
                        1.0
                    }
                })
                .collect();
            (!aspects.is_empty()).then_some((bytes, aspects))
        })();
        let Some((bytes, aspects)) = parsed else {
            self.message = Some(
                self.t("Nie można odczytać pliku PDF.", "Could not read the PDF.")
                    .into(),
            );
            cx.notify();
            return;
        };

        self.pdf_seq = self.pdf_seq.wrapping_add(1);
        let doc_id = self.pdf_seq;
        let search_input = input("", self.t("Szukaj w PDF…", "Find in PDF…"), false, w, cx);
        cx.subscribe_in(&search_input, w, move |s, _, ev: &InputEvent, _, cx| {
            if s.pdf_viewer
                .as_ref()
                .is_some_and(|viewer| viewer.doc_id == doc_id)
                && matches!(ev, InputEvent::Change)
            {
                s.update_pdf_search(cx);
            }
        })
        .detach();

        let cancelled = Arc::new(AtomicBool::new(false));
        let fallback = block.text.as_deref().map_or_else(Vec::new, |text| {
            notatnik_core::pdf::split_pages(text)
                .into_iter()
                .map(|(_, t)| t.to_owned())
                .collect()
        });
        let index_bytes = bytes.clone();
        let index_cancelled = cancelled.clone();
        let indexing = cx
            .background_executor()
            .spawn(async move { text::index_pages(index_bytes, fallback, &index_cancelled) });
        cx.spawn_in(w, async move |this, cx| {
            let pages = indexing.await;
            let _ = this.update_in(cx, |s, _, cx| {
                if let Some(viewer) = &mut s.pdf_viewer
                    && viewer.doc_id == doc_id
                {
                    viewer.index = Some(pages);
                    s.update_pdf_search(cx);
                }
            });
        })
        .detach();

        self.pdf_viewer = Some(PdfViewer {
            doc_id,
            note_id: note_id.to_owned(),
            media_id: block.id.clone(),
            title: if block.title.is_empty() {
                self.t("Dokument PDF", "PDF document").into()
            } else {
                block.title.clone()
            },
            bytes,
            show_thumbs: aspects.len() > 1,
            aspects,
            page: 1,
            zoom: 1.0,
            recolor: true,
            show_text: false,
            search_open: false,
            search_input,
            search_hits: Vec::new(),
            search_cursor: 0,
            suggestions: Vec::new(),
            search_scroll: UniformListScrollHandle::new(),
            index: None,
            annotations: block.pdf_annotations.clone(),
            writable: self.writable(book_id),
            tool: Tool::Read,
            gesture: None,
            cache: HashMap::new(),
            pending: HashSet::new(),
            errors: HashMap::new(),
            cancelled,
            scroll: VirtualListScrollHandle::new(),
            layout: None,
            painted_scroll_y: Rc::new(Cell::new(px(0.))),
            thumbs_scroll: UniformListScrollHandle::new(),
            jump: None,
        });
        self.panel = Panel::PdfViewer;
        self.message = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn receive_pdf_page(&mut self, rendered: RenderedPage, cx: &mut Cx) {
        let Some(viewer) = &mut self.pdf_viewer else {
            return;
        };
        let key = rendered.key;
        if viewer.doc_id != key.doc_id {
            return;
        }
        viewer.pending.remove(&key);
        match rendered.image {
            Ok(image) => {
                let thumbnail = key.width_px == 180;
                let limit = if thumbnail {
                    72
                } else if let Some(layout) = &viewer.layout {
                    // Landscape pages can fit many rows at once. Keep them all cached.
                    let top = -viewer.scroll.offset().y;
                    let bottom = top + viewer.scroll.bounds().size.height;
                    16.max(layout.row_at(bottom) - layout.row_at(top) + 3)
                } else {
                    16
                };
                if viewer
                    .cache
                    .keys()
                    .filter(|k| (k.width_px == 180) == thumbnail)
                    .count()
                    >= limit
                    && let Some(old) = viewer
                        .cache
                        .keys()
                        .copied()
                        .filter(|k| (k.width_px == 180) == thumbnail)
                        .max_by_key(|k| {
                            (
                                k.palette != key.palette,
                                k.width_px.abs_diff(key.width_px),
                                k.page.abs_diff(viewer.page),
                            )
                        })
                {
                    viewer.cache.remove(&old);
                }
                viewer.cache.insert(key, image);
            }
            Err(error) => {
                viewer.errors.insert(key, error);
            }
        }
        cx.notify();
    }

    fn go_to_pdf_page(&mut self, page: u32) {
        if let Some(viewer) = &mut self.pdf_viewer {
            viewer.set_active_page(page.clamp(1, viewer.total_pages()));
            viewer.gesture = None;
            viewer.jump = Some(PdfJump::Page);
        }
    }

    pub fn step_pdf_page(&mut self, delta: i32) {
        if let Some(viewer) = &self.pdf_viewer
            && let page = viewer.page.saturating_add_signed(delta)
            && (1..=viewer.total_pages()).contains(&page)
        {
            self.go_to_pdf_page(page);
        }
    }

    pub fn zoom_pdf(&mut self, delta: f32) {
        if let Some(viewer) = &mut self.pdf_viewer {
            viewer.zoom = if delta == 0.0 {
                1.0
            } else {
                (viewer.zoom + delta).clamp(0.6, 2.4)
            };
            viewer.gesture = None;
        }
    }

    pub fn pdf_search_focused(&self, w: &Window, cx: &Cx) -> bool {
        self.pdf_viewer.as_ref().is_some_and(|viewer| {
            viewer.search_open && viewer.search_input.read(cx).focus_handle(cx).is_focused(w)
        })
    }

    pub fn open_pdf_search(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(viewer) = &mut self.pdf_viewer {
            viewer.search_open = true;
            viewer.gesture = None;
            viewer
                .search_input
                .update(cx, |input, cx| input.focus(w, cx));
        }
    }

    pub fn close_pdf_search(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(viewer) = &mut self.pdf_viewer {
            viewer.search_open = false;
        }
        self.focus.focus(w, cx);
    }

    fn update_pdf_search(&mut self, cx: &mut Cx) {
        let Some(viewer) = &mut self.pdf_viewer else {
            return;
        };
        viewer.search_hits.clear();
        viewer.suggestions.clear();
        viewer.search_cursor = 0;
        let query = query_key(viewer.search_input.read(cx).value().trim());
        if let Some(pages) = &viewer.index
            && !query.is_empty()
        {
            let mut suggestions = HashSet::new();
            for (i, page) in pages.iter().enumerate() {
                for bytes in page.matches(&query) {
                    if query.chars().count() >= 2 && suggestions.len() < 3 {
                        let after = &page.text[bytes.end..];
                        let extra = after
                            .chars()
                            .take_while(|c| c.is_alphanumeric())
                            .take(32)
                            .map(char::len_utf8)
                            .sum::<usize>();
                        if extra > 0 && !page.text[..bytes.start].ends_with(char::is_alphanumeric) {
                            let suggestion = page.text[bytes.start..bytes.end + extra]
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ");
                            if suggestions.insert(query_key(&suggestion)) {
                                viewer.suggestions.push(suggestion);
                            }
                        }
                    }
                    viewer.search_hits.push(SearchHit {
                        page: i as u32 + 1,
                        bytes,
                    });
                }
            }
            if viewer.search_open {
                let cursor = viewer
                    .search_hits
                    .partition_point(|hit| hit.page < viewer.page);
                let cursor = if cursor == viewer.search_hits.len() {
                    0
                } else {
                    cursor
                };
                self.select_pdf_hit(cursor);
            }
        }
        cx.notify();
    }

    fn select_pdf_hit(&mut self, cursor: usize) {
        let Some(viewer) = &mut self.pdf_viewer else {
            return;
        };
        if let Some(hit) = viewer.search_hits.get(cursor) {
            let page = hit.page;
            let rect = viewer
                .text_page(page)
                .and_then(|text| text.match_rects(hit.bytes.clone()).first().copied());
            viewer.search_cursor = cursor;
            viewer.set_active_page(page);
            viewer.gesture = None;
            viewer
                .search_scroll
                .scroll_to_item(cursor, ScrollStrategy::Nearest);
            viewer.jump = Some(rect.map_or(PdfJump::Page, PdfJump::Match));
        }
    }

    pub fn step_pdf_search(&mut self, forward: bool) {
        if let Some(viewer) = &self.pdf_viewer
            && !viewer.search_hits.is_empty()
        {
            let len = viewer.search_hits.len();
            let offset = if forward { 1 } else { len - 1 };
            self.select_pdf_hit((viewer.search_cursor + offset) % len);
        }
    }

    pub fn accept_pdf_suggestion(&mut self, index: usize, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(viewer) = &self.pdf_viewer else {
            return false;
        };
        let Some(suggestion) = viewer.suggestions.get(index).cloned() else {
            return false;
        };
        viewer.search_input.update(cx, |input, cx| {
            input.set_value(suggestion, w, cx);
            input.focus(w, cx);
        });
        true
    }

    fn finish_pdf_gesture(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(viewer) = &mut self.pdf_viewer else {
            return;
        };
        let Some((page, gesture)) = viewer.gesture.take() else {
            return;
        };
        let mark = match gesture {
            Gesture::Ink(points) => Mark::Ink { points },
            Gesture::Highlight { start, end } => {
                let Some(text) = viewer.text_page(page) else {
                    return;
                };
                Mark::Highlight {
                    rects: text.selection_rects(start, end),
                }
            }
        };
        let mut annotations = viewer.annotations.clone();
        annotations.push(Annotation { page, mark });
        if annotations.len() > MAX_ANNOTATIONS
            || annotations
                .iter()
                .map(Annotation::geometry_len)
                .sum::<usize>()
                > MAX_ANNOTATION_GEOMETRY
        {
            self.message = Some(
                self.t(
                    "Osiągnięto limit adnotacji PDF.",
                    "PDF annotation limit reached.",
                )
                .into(),
            );
        } else {
            self.edit_pdf_annotations(annotations, w, cx);
        }
        cx.notify();
    }

    pub fn undo_pdf_annotation(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(viewer) = &self.pdf_viewer else {
            return;
        };
        if !viewer.writable {
            return;
        }
        if let Some(index) = viewer
            .annotations
            .iter()
            .rposition(|mark| mark.page == viewer.page)
        {
            let mut annotations = viewer.annotations.clone();
            annotations.remove(index);
            self.edit_pdf_annotations(annotations, w, cx);
        }
    }

    fn edit_pdf_annotations(&mut self, annotations: Vec<Annotation>, w: &mut Window, cx: &mut Cx) {
        let Some(viewer) = &self.pdf_viewer else {
            return;
        };
        if !viewer.writable {
            return;
        }
        let note_id = viewer.note_id.clone();
        let media_id = viewer.media_id.clone();
        // Editing from a compact attachment card uses the same draft, save and vault
        // flow as editing the attachment from the open note.
        if self.draft.is_none() {
            let Some(note) = self
                .note(&note_id)
                .cloned()
                .filter(|n| self.writable(&n.book_id))
            else {
                return;
            };
            self.edit(note, None, w, cx);
        }
        let viewer = self.pdf_viewer.as_mut().unwrap();
        let media = self
            .draft
            .as_mut()
            .filter(|draft| !draft.read_only && draft.original.id == note_id)
            .and_then(|draft| {
                let media = draft.media.iter_mut().find(|media| media.id == media_id)?;
                if media.pdf_annotations != viewer.annotations {
                    return None;
                }
                draft.media_changed = true;
                Some(media)
            });
        if let Some(media) = media {
            media.pdf_annotations.clone_from(&annotations);
            viewer.annotations = annotations;
        } else {
            self.message = Some(
                self.t(
                    "Załącznik zmienił się. Otwórz PDF ponownie, aby dodać adnotację.",
                    "The attachment changed. Reopen the PDF to add an annotation.",
                )
                .into(),
            );
        }
        cx.notify();
    }

    fn save_pdf_copy(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(viewer) = &self.pdf_viewer else {
            return;
        };
        let bytes = viewer.bytes.clone();
        let marks = viewer.annotations.clone();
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
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(path))) = save.await {
                let result = executor
                    .spawn(async move {
                        use std::io::Write;
                        let output = if marks.is_empty() {
                            bytes
                        } else {
                            Arc::new(export::annotated_copy(bytes, &marks)?)
                        };
                        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
                        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                        temp.write_all(&output)?;
                        temp.persist(&path)?;
                        Ok::<_, anyhow::Error>(())
                    })
                    .await;
                let _ = this.update_in(cx, |s, _, cx| {
                    s.message = Some(match result {
                        Ok(()) => s
                            .t("Zapisano kopię dokumentu PDF.", "Saved PDF copy.")
                            .into(),
                        Err(error) => format!("PDF · {error}"),
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{PageKey, PagePalette, export, render_page_image, text};
    use hayro::hayro_syntax::Pdf;
    use image::RgbImage;
    use lopdf::{Document, Stream, dictionary};
    use notatnik_core::pdf::{Annotation, Mark};
    use std::sync::{Arc, atomic::AtomicBool};

    fn sample_pdf() -> Arc<Vec<u8>> {
        let mut document = Document::with_version("1.7");
        let parent = document.new_object_id();
        let font = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let content = document.add_object(Stream::new(
            dictionary! {},
            b"BT /F1 14 Tf 2 Tr 30 180 Td (needle needle) Tj 0 Tr 0 -24 Td (second line) Tj ET"
                .to_vec(),
        ));
        let page = document.add_object(dictionary! {
            "Type" => "Page", "Parent" => parent, "Rotate" => 90,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 240.into()],
            "CropBox" => vec![10.into(), 10.into(), 290.into(), 230.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            "Contents" => content,
        });
        document.objects.insert(
            parent,
            dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
        );
        let root = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => parent });
        document.trailer.set("Root", root);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        Arc::new(bytes)
    }

    #[test]
    fn search_and_export_use_the_same_geometry_on_a_rotated_cropped_page() {
        let bytes = sample_pdf();
        let pages = text::index_pages(bytes.clone(), Vec::new(), &AtomicBool::new(false));
        let page = &pages[0];
        let rects: Vec<_> = page
            .matches("needle")
            .map(|range| page.match_rects(range))
            .collect();
        assert_eq!(rects.len(), 2, "{}", page.text);
        assert_eq!(page.matches("needle second").count(), 1);
        assert_eq!(rects[0].len(), 1);
        assert_eq!(rects[1].len(), 1);
        let first = rects[0][0];
        assert!((first[0] - 0.76).abs() < 0.03, "{first:?}");
        assert!((first[1] - 20.0 / 280.0).abs() < 0.01, "{first:?}");
        assert!(rects[1][0][1] > first[3]);

        let marks = [
            Annotation {
                page: 1,
                mark: Mark::Highlight {
                    rects: rects[0].clone(),
                },
            },
            Annotation {
                page: 1,
                mark: Mark::Ink {
                    points: vec![[0.25, 0.40], [0.45, 0.40]],
                },
            },
        ];
        let copy = Arc::new(export::annotated_copy(bytes, &marks).unwrap());
        let document = Document::load_mem(&copy).unwrap();
        let page_id = document.get_pages()[&1];
        assert_eq!(document.get_page_annotations(page_id).unwrap().len(), 2);

        let pdf = Pdf::new(copy).unwrap();
        let image = render_page_image(
            &pdf,
            PageKey {
                doc_id: 1,
                page: 1,
                width_px: 440,
                palette: None,
            },
        )
        .unwrap();
        let pixels = image::load_from_memory(&image.bytes).unwrap().into_rgb8();
        let sample = |x: f32, y: f32| {
            pixels
                .get_pixel(
                    (x * pixels.width() as f32) as u32,
                    (y * pixels.height() as f32) as u32,
                )
                .0
        };
        let [r, g, b] = sample(0.35, 0.40);
        assert!(b > r && b > g, "ink {r} {g} {b}");
        let mut highlighted = false;
        for i in 1..10 {
            let [r, g, b] = sample(
                first[0] + (first[2] - first[0]) * i as f32 / 10.0,
                first[1] + 0.003,
            );
            highlighted |= r > 200 && r > g && g > b;
        }
        assert!(highlighted);
    }

    #[test]
    fn recolor_maps_neutrals_to_the_theme_and_preserves_saturated_colors() {
        let palette = PagePalette {
            ink: [246, 239, 255],
            paper: [23, 18, 34],
        };
        let mut pixels =
            RgbImage::from_raw(3, 1, vec![0, 0, 0, 255, 255, 255, 255, 50, 0]).unwrap();
        palette.recolor(&mut pixels);
        assert_eq!(pixels.into_raw(), [246, 239, 255, 23, 18, 34, 255, 50, 0]);
    }
}
