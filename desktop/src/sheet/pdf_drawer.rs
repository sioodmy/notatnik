//! Pure-Rust `hayro` PDF exercise drawer with rectangular snip cropping onto the sheet canvas.

use super::model::{PointF, RectF};
use crate::pdf_viewer::PagePalette;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{Bounds, Pixels, RenderImage};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE,
};
use image::{
    Frame, ImageEncoder as _, RgbaImage, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder,
};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, mpsc};

#[derive(Clone)]
pub struct NotePdfRef {
    pub id: String,
    pub title: String,
    pub pages: u32,
    pub base64_data: Arc<str>,
}

#[derive(Clone)]
pub struct LoadedPdfInfo {
    pub doc_id: u64,
    pub title: String,
    pub bytes: Arc<Vec<u8>>,
    pub page_count: u32,
    pub page_sizes: Vec<(f32, f32)>,
}

pub enum PdfWorkReq {
    RenderPage {
        doc_id: u64,
        bytes: Arc<Vec<u8>>,
        page_index: u32,
        target_w: u32,
        palette: PagePalette,
    },
    CropRegion {
        doc_id: u64,
        bytes: Arc<Vec<u8>>,
        page_index: u32,
        norm_rect: RectF,
        with_marker: bool,
    },
}

pub enum PdfWorkRes {
    Page {
        doc_id: u64,
        page_index: u32,
        target_w: u32,
        palette: PagePalette,
        result: Result<Arc<RenderImage>, String>,
    },
    Crop {
        doc_id: u64,
        with_marker: bool,
        result: Result<(Vec<u8>, &'static str, u32, u32), String>,
    },
}

pub struct PdfDrawerState {
    pub open: bool,
    pub width: f32,
    pub resizing: bool,
    pub resize_start_x: f32,
    pub resize_start_w: f32,
    pub page_bounds: Bounds<Pixels>,
    pub doc_id: u64,
    pub title: String,
    pub bytes: Option<Arc<Vec<u8>>>,
    pub page_count: u32,
    pub page_sizes: Vec<(f32, f32)>,
    pub page_index: u32,
    pub zoom: f32,
    pub auto_collapse: bool,
    pub selection: Option<RectF>,
    pub dragging_sel: bool,
    pub drag_start: PointF,
    pub drag_shift: bool,
    pub cropping: bool,
    pub palette: PagePalette,
    pub page_cache: HashMap<(u32, u32), Arc<RenderImage>>,
    pub pending: HashSet<(u32, u32)>,
    pub error: Option<String>,
    pub note_pdfs: Vec<NotePdfRef>,
}

impl PdfDrawerState {
    pub fn new(note_pdfs: Vec<NotePdfRef>, palette: PagePalette) -> Self {
        Self {
            open: false,
            width: 400.0,
            resizing: false,
            resize_start_x: 0.0,
            resize_start_w: 400.0,
            page_bounds: Bounds::default(),
            doc_id: 0,
            title: String::new(),
            bytes: None,
            page_count: 0,
            page_sizes: Vec::new(),
            page_index: 0,
            zoom: 1.0,
            auto_collapse: false,
            selection: None,
            dragging_sel: false,
            drag_start: PointF::new(0.0, 0.0),
            drag_shift: false,
            cropping: false,
            palette,
            page_cache: HashMap::new(),
            pending: HashSet::new(),
            error: None,
            note_pdfs,
        }
    }

    pub fn load_loaded(&mut self, info: LoadedPdfInfo) {
        self.doc_id = info.doc_id;
        self.title = info.title;
        self.bytes = Some(info.bytes);
        self.page_count = info.page_count;
        self.page_sizes = info.page_sizes;
        self.page_index = 0;
        self.zoom = 1.0;
        self.selection = None;
        self.cropping = false;
        self.page_cache.clear();
        self.pending.clear();
        self.error = None;
    }

    pub fn target_width_bucket(&self, dpr: f32) -> u32 {
        let raw = ((self.width - 36.0) * self.zoom * dpr.clamp(1.0, 2.0)).round() as i32;
        let clamped = raw.clamp(420, 1600) as u32;
        ((clamped + 60) / 120 * 120).clamp(420, 1600)
    }
}

pub fn parse_pdf_bytes(
    doc_id: u64,
    title: String,
    bytes: Vec<u8>,
) -> Result<LoadedPdfInfo, String> {
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("Plik PDF przekracza limit 64 MiB.".into());
    }
    if !notatnik_core::pdf::is_pdf_header(&bytes) {
        return Err("Wybrany plik nie jest poprawnym dokumentem PDF.".into());
    }
    let arc = Arc::new(bytes);
    let parsed = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<(f32, f32)>, String> {
        let pdf =
            Pdf::new(arc.clone()).map_err(|_| "Nie udało się wczytać pliku PDF.".to_owned())?;
        let sizes = pdf
            .pages()
            .iter()
            .map(|p| {
                let (w, h) = p.render_dimensions();
                (w.max(1.0), h.max(1.0))
            })
            .collect::<Vec<_>>();
        if sizes.is_empty() {
            return Err("Dokument PDF nie ma żadnych stron.".into());
        }
        Ok(sizes)
    }));
    match parsed {
        Ok(Ok(page_sizes)) => Ok(LoadedPdfInfo {
            doc_id,
            title,
            bytes: arc,
            page_count: page_sizes.len() as u32,
            page_sizes,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("Nie udało się odczytać struktury pliku PDF.".into()),
    }
}

pub fn decode_note_pdf(doc_id: u64, r: &NotePdfRef) -> Result<LoadedPdfInfo, String> {
    let bytes = STANDARD
        .decode(r.base64_data.as_bytes())
        .map_err(|_| "Uszkodzony załącznik PDF.".to_owned())?;
    parse_pdf_bytes(doc_id, r.title.clone(), bytes)
}

fn hayro_render_page_bgra(
    pdf_bytes: Arc<Vec<u8>>,
    page_index: u32,
    target_w: u32,
    palette: PagePalette,
) -> Result<Arc<RenderImage>, String> {
    let res = catch_unwind(AssertUnwindSafe(
        move || -> Result<Arc<RenderImage>, String> {
            let pdf =
                Pdf::new(pdf_bytes).map_err(|_| "Nie można otworzyć pliku PDF.".to_owned())?;
            let page = pdf
                .pages()
                .get(page_index as usize)
                .ok_or_else(|| "Nieprawidłowy numer strony PDF.".to_owned())?;
            let (pw, ph) = page.render_dimensions();
            let scale = (target_w as f32 / pw.max(1.0))
                .clamp(0.2, 3.0)
                .min(2600.0 / ph.max(1.0));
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
            let w = u32::from(pixmap.width());
            let h = u32::from(pixmap.height());
            let src = pixmap.data_as_u8_slice();
            let mut bgra = Vec::with_capacity(src.len());
            for px in src.chunks_exact(4) {
                let [r, g, b] = palette.map_pixel([px[0], px[1], px[2]]);
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
            let img = RgbaImage::from_raw(w, h, bgra).unwrap_or_else(|| RgbaImage::new(1, 1));
            Ok(Arc::new(RenderImage::new([Frame::new(img)])))
        },
    ));
    match res {
        Ok(r) => r,
        Err(_) => Err("Nie udało się wyrenderować strony PDF.".into()),
    }
}

fn hayro_crop_region(
    pdf_bytes: Arc<Vec<u8>>,
    page_index: u32,
    norm: RectF,
) -> Result<(Vec<u8>, &'static str, u32, u32), String> {
    let res = catch_unwind(AssertUnwindSafe(
        move || -> Result<(Vec<u8>, &'static str, u32, u32), String> {
            let pdf =
                Pdf::new(pdf_bytes).map_err(|_| "Nie można otworzyć pliku PDF.".to_owned())?;
            let page = pdf
                .pages()
                .get(page_index as usize)
                .ok_or_else(|| "Nieprawidłowy numer strony PDF.".to_owned())?;
            let (pt_w, pt_h) = page.render_dimensions();
            let nx = norm.left.clamp(0.0, 0.995);
            let ny = norm.top.clamp(0.0, 0.995);
            let nw = norm.width().clamp(0.01, 1.0 - nx);
            let nh = norm.height().clamp(0.01, 1.0 - ny);

            let mut scale = (1450.0 / (pt_w * nw).max(180.0)).clamp(2.0, 3.0);
            if pt_w * scale > 4200.0 || pt_h * scale > 5800.0 {
                scale = (4200.0 / pt_w.max(1.0)).min(5800.0 / pt_h.max(1.0));
            }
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
            let full_w = u32::from(pixmap.width());
            let full_h = u32::from(pixmap.height());
            let cx = (nx * full_w as f32)
                .round()
                .clamp(0.0, (full_w.saturating_sub(2)) as f32) as u32;
            let cy = (ny * full_h as f32)
                .round()
                .clamp(0.0, (full_h.saturating_sub(2)) as f32) as u32;
            let cw = (nw * full_w as f32)
                .round()
                .clamp(8.0, (full_w - cx) as f32) as u32;
            let ch = (nh * full_h as f32)
                .round()
                .clamp(8.0, (full_h - cy) as f32) as u32;

            let src = pixmap.data_as_u8_slice();
            let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
            for row in cy..(cy + ch) {
                let row_start = (row as usize * full_w as usize + cx as usize) * 4;
                let row_end = row_start + cw as usize * 4;
                for px in src[row_start..row_end].chunks_exact(4) {
                    rgb.push(px[0]);
                    rgb.push(px[1]);
                    rgb.push(px[2]);
                }
            }
            let mut crop_img = image::DynamicImage::ImageRgb8(
                image::RgbImage::from_raw(cw, ch, rgb).ok_or_else(|| "Błąd wycinka.".to_owned())?,
            );
            if cw > 1800 || ch > 1800 {
                crop_img = crop_img.thumbnail(1800, 1800);
            }
            let out_w = crop_img.width();
            let out_h = crop_img.height();

            let mut png = Vec::new();
            let rgb_out = crop_img.to_rgb8();
            if PngEncoder::new(Cursor::new(&mut png))
                .write_image(
                    rgb_out.as_raw(),
                    out_w,
                    out_h,
                    image::ExtendedColorType::Rgb8,
                )
                .is_ok()
                && png.len() <= 380_000
            {
                return Ok((png, "image/png", out_w, out_h));
            }

            let mut jpg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpg, 92)
                .encode_image(&rgb_out)
                .map_err(|e| e.to_string())?;
            Ok((jpg, "image/jpeg", out_w, out_h))
        },
    ));
    match res {
        Ok(r) => r,
        Err(_) => Err("Nie udało się wyciąć fragmentu PDF.".into()),
    }
}

pub fn start_pdf_worker() -> (
    mpsc::Sender<PdfWorkReq>,
    async_channel::Receiver<PdfWorkRes>,
) {
    let (tx, rx) = mpsc::channel::<PdfWorkReq>();
    let (out_tx, out_rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("notatnik-sheet-pdf".into())
        .spawn(move || {
            for req in rx {
                let res = match req {
                    PdfWorkReq::RenderPage {
                        doc_id,
                        bytes,
                        page_index,
                        target_w,
                        palette,
                    } => PdfWorkRes::Page {
                        doc_id,
                        page_index,
                        target_w,
                        palette,
                        result: hayro_render_page_bgra(bytes, page_index, target_w, palette),
                    },
                    PdfWorkReq::CropRegion {
                        doc_id,
                        bytes,
                        page_index,
                        norm_rect,
                        with_marker,
                    } => PdfWorkRes::Crop {
                        doc_id,
                        with_marker,
                        result: hayro_crop_region(bytes, page_index, norm_rect),
                    },
                };
                if out_tx.send_blocking(res).is_err() {
                    break;
                }
            }
        })
        .expect("spawn sheet pdf worker");
    (tx, out_rx)
}
