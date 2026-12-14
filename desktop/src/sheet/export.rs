//! Native Rust page JPEG rasterizer (`pack_sheet`) and high-contrast OCR crop rasterizer.

use super::ink::build_ink_outline;
use super::math_render::{escape_xml, shared_fontdb};
use super::model::{
    FontKind, PAGE_HEIGHT, PaperStyle, RectF, SHEET_WIDTH, SheetElement, SheetScene, StrokeStyle,
    element_bounds, element_scene_points, parse_hex_color,
};
use crate::store;
use anyhow::{Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{Image, ImageFormat};
use image::{ImageEncoder as _, RgbImage, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder};
use resvg::tiny_skia;
use resvg::usvg;
use std::collections::{BTreeMap, HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::sync::Arc;

fn make_paint(hex: &str, opacity_pct: f32) -> Option<tiny_skia::Paint<'static>> {
    let (r, g, b) = parse_hex_color(hex)?;
    let a = ((opacity_pct / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    Some(paint)
}

fn build_stroke(width: f32, style: StrokeStyle) -> tiny_skia::Stroke {
    let mut st = tiny_skia::Stroke {
        width: width.max(0.6),
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Default::default()
    };
    match style {
        StrokeStyle::Solid => {}
        StrokeStyle::Dashed => {
            st.dash = tiny_skia::StrokeDash::new(vec![width * 3.2 + 4.0, width * 2.0 + 3.5], 0.0);
        }
        StrokeStyle::Dotted => {
            st.dash = tiny_skia::StrokeDash::new(vec![0.1, width * 2.2 + 3.0], 0.0);
        }
    }
    st
}

fn draw_paper_background(pixmap: &mut tiny_skia::Pixmap, page: u32, paper: PaperStyle, scale: f32) {
    pixmap.fill(tiny_skia::Color::from_rgba8(255, 254, 250, 255));
    let tf = tiny_skia::Transform::from_scale(scale, scale);
    let page_top = page as f32 * PAGE_HEIGHT;

    match paper {
        PaperStyle::Blank => {}
        PaperStyle::Dots => {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(207, 199, 188, 255);
            paint.anti_alias = true;
            let step = 20.0f32;
            let start_y = ((page_top / step).floor() * step).max(0.0);
            let mut pb = tiny_skia::PathBuilder::new();
            let mut sy = start_y;
            while sy <= page_top + PAGE_HEIGHT + 1.0 {
                let ly = sy - page_top;
                if ly >= -1.0 && ly <= PAGE_HEIGHT + 1.0 {
                    let mut sx = 20.0f32;
                    while sx <= SHEET_WIDTH - 6.0 {
                        pb.push_circle(sx, ly, 1.0);
                        sx += step;
                    }
                }
                sy += step;
            }
            if let Some(path) = pb.finish() {
                pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tf, None);
            }
        }
        PaperStyle::Grid => {
            let step = 20.0f32;
            let mut minor = tiny_skia::PathBuilder::new();
            let mut major = tiny_skia::PathBuilder::new();
            let mut sx = 0.0f32;
            while sx <= SHEET_WIDTH {
                let target = if (sx as i32) % 100 == 0 {
                    &mut major
                } else {
                    &mut minor
                };
                target.move_to(sx, 0.0);
                target.line_to(sx, PAGE_HEIGHT);
                sx += step;
            }
            let start_y = (page_top / step).floor() * step;
            let mut sy = start_y;
            while sy <= page_top + PAGE_HEIGHT + 1.0 {
                let ly = sy - page_top;
                let target = if (sy.round() as i32) % 100 == 0 {
                    &mut major
                } else {
                    &mut minor
                };
                target.move_to(0.0, ly);
                target.line_to(SHEET_WIDTH, ly);
                sy += step;
            }
            let st = tiny_skia::Stroke {
                width: 1.0,
                ..Default::default()
            };
            if let Some(p) = minor.finish() {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(241, 236, 229, 255);
                pixmap.stroke_path(&p, &paint, &st, tf, None);
            }
            if let Some(p) = major.finish() {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(227, 220, 211, 255);
                pixmap.stroke_path(&p, &paint, &st, tf, None);
            }
        }
        PaperStyle::Ruled => {
            let step = 28.0f32;
            let start_y = ((page_top / step).floor() * step).max(step);
            let mut pb = tiny_skia::PathBuilder::new();
            let mut sy = start_y;
            while sy <= page_top + PAGE_HEIGHT + 1.0 {
                let ly = sy - page_top;
                pb.move_to(0.0, ly);
                pb.line_to(SHEET_WIDTH, ly);
                sy += step;
            }
            let st = tiny_skia::Stroke {
                width: 1.0,
                ..Default::default()
            };
            if let Some(p) = pb.finish() {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(236, 230, 222, 255);
                pixmap.stroke_path(&p, &paint, &st, tf, None);
            }
            let mut margin = tiny_skia::PathBuilder::new();
            margin.move_to(64.0, 0.0);
            margin.line_to(64.0, PAGE_HEIGHT);
            if let Some(p) = margin.finish() {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(235, 215, 209, 255);
                pixmap.stroke_path(&p, &paint, &st, tf, None);
            }
        }
    }
}

fn draw_element_to_pixmap(
    pixmap: &mut tiny_skia::Pixmap,
    el: &SheetElement,
    files: &HashMap<String, super::model::SceneFile>,
    offset_x: f32,
    offset_y: f32,
    scale: f32,
    force_hex: Option<&str>,
) {
    let tf = tiny_skia::Transform::from_scale(scale, scale).pre_translate(-offset_x, -offset_y);
    let color_hex = force_hex.unwrap_or(el.stroke_color.as_str());
    let opacity = if force_hex.is_some() {
        100.0
    } else {
        el.opacity
    };

    match el.kind.as_str() {
        "freedraw" => {
            let pts = element_scene_points(el);
            let local: Vec<[f32; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
            let outline = build_ink_outline(&local, &el.pressures, el.stroke_width, el.nib());
            if outline.len() < 3 {
                return;
            }
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(outline[0][0], outline[0][1]);
            for p in &outline[1..] {
                pb.line_to(p[0], p[1]);
            }
            pb.close();
            if let (Some(path), Some(paint)) = (pb.finish(), make_paint(color_hex, opacity)) {
                pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tf, None);
            }
        }
        "rectangle" => {
            let b = element_bounds(el);
            let r = b.width().min(b.height()).min(16.0) * 0.14;
            let Some(path) = rounded_rect_skia_path(b.left, b.top, b.width(), b.height(), r) else {
                return;
            };
            if let Some(fill) = make_paint(&el.background_color, opacity) {
                pixmap.fill_path(&path, &fill, tiny_skia::FillRule::Winding, tf, None);
            }
            if let Some(stroke_p) = make_paint(color_hex, opacity) {
                pixmap.stroke_path(
                    &path,
                    &stroke_p,
                    &build_stroke(el.stroke_width, el.stroke_style),
                    tf,
                    None,
                );
            }
        }
        "ellipse" => {
            let b = element_bounds(el);
            let Some(rect) =
                tiny_skia::Rect::from_xywh(b.left, b.top, b.width().max(1.0), b.height().max(1.0))
            else {
                return;
            };
            let Some(path) = tiny_skia::PathBuilder::from_oval(rect) else {
                return;
            };
            if let Some(fill) = make_paint(&el.background_color, opacity) {
                pixmap.fill_path(&path, &fill, tiny_skia::FillRule::Winding, tf, None);
            }
            if let Some(stroke_p) = make_paint(color_hex, opacity) {
                pixmap.stroke_path(
                    &path,
                    &stroke_p,
                    &build_stroke(el.stroke_width, el.stroke_style),
                    tf,
                    None,
                );
            }
        }
        "diamond" => {
            let b = element_bounds(el);
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(b.cx(), b.top);
            pb.line_to(b.right, b.cy());
            pb.line_to(b.cx(), b.bottom);
            pb.line_to(b.left, b.cy());
            pb.close();
            if let Some(path) = pb.finish() {
                if let Some(fill) = make_paint(&el.background_color, opacity) {
                    pixmap.fill_path(&path, &fill, tiny_skia::FillRule::Winding, tf, None);
                }
                if let Some(stroke_p) = make_paint(color_hex, opacity) {
                    pixmap.stroke_path(
                        &path,
                        &stroke_p,
                        &build_stroke(el.stroke_width, el.stroke_style),
                        tf,
                        None,
                    );
                }
            }
        }
        "line" | "arrow" => {
            let pts = element_scene_points(el);
            if pts.len() < 2 {
                return;
            }
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(pts[0].x, pts[0].y);
            for p in &pts[1..] {
                pb.line_to(p.x, p.y);
            }
            if let (Some(path), Some(paint)) = (pb.finish(), make_paint(color_hex, opacity)) {
                pixmap.stroke_path(
                    &path,
                    &paint,
                    &build_stroke(el.stroke_width, el.stroke_style),
                    tf,
                    None,
                );
                if el.kind == "arrow" {
                    let prev = pts[pts.len() - 2];
                    let tip = pts[pts.len() - 1];
                    let angle = (tip.y - prev.y).atan2(tip.x - prev.x);
                    let head_len = (el.stroke_width * 3.5 + 8.0).clamp(10.0, 22.0);
                    let spread = 0.48f32;
                    let mut apb = tiny_skia::PathBuilder::new();
                    apb.move_to(
                        tip.x - head_len * (angle - spread).cos(),
                        tip.y - head_len * (angle - spread).sin(),
                    );
                    apb.line_to(tip.x, tip.y);
                    apb.line_to(
                        tip.x - head_len * (angle + spread).cos(),
                        tip.y - head_len * (angle + spread).sin(),
                    );
                    if let Some(apath) = apb.finish() {
                        pixmap.stroke_path(
                            &apath,
                            &paint,
                            &build_stroke(el.stroke_width, StrokeStyle::Solid),
                            tf,
                            None,
                        );
                    }
                }
            }
        }
        "text" => {
            let family = match FontKind::from_code(el.font_family) {
                FontKind::Handwritten => "Kalam, 'Comic Neue', serif",
                FontKind::Sans => "Inter, 'DejaVu Sans', sans-serif",
                FontKind::Mono => "'DejaVu Sans Mono', monospace",
            };
            let line_h = el.font_size * 1.28;
            let lines: Vec<&str> = el
                .text
                .split('\n')
                .map(|l| l.trim_end_matches('\r'))
                .collect();
            let svg_w = el.width.max(480.0) + 40.0;
            let svg_h = (lines.len() as f32 * line_h + el.font_size).max(el.height + 20.0);
            let mut spans = String::new();
            for (i, line) in lines.iter().enumerate() {
                let ty = el.font_size * 0.95 + i as f32 * line_h;
                spans.push_str(&format!(
                    "<text x=\"0\" y=\"{ty:.1}\" font-family=\"{family}\" font-size=\"{:.1}\" fill=\"{color_hex}\">{}</text>",
                    el.font_size,
                    escape_xml(line)
                ));
            }
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{svg_w:.1}\" height=\"{svg_h:.1}\" viewBox=\"0 0 {svg_w:.1} {svg_h:.1}\">{spans}</svg>"
            );
            let mut opts = usvg::Options::default();
            opts.fontdb = shared_fontdb();
            if let Ok(tree) = usvg::Tree::from_data(svg.as_bytes(), &opts) {
                let img_tf = tiny_skia::Transform::from_scale(scale, scale)
                    .pre_translate(el.x - offset_x, el.y - offset_y);
                resvg::render(&tree, img_tf, &mut pixmap.as_mut());
            }
        }
        "image" => {
            let Some(fid) = &el.file_id else { return };
            let Some(file) = files.get(fid) else { return };
            let Some((header, payload)) = file.data_url.split_once(',') else {
                return;
            };
            let Ok(bytes) = STANDARD.decode(payload.as_bytes()) else {
                return;
            };
            if header.starts_with("data:image/svg+xml") {
                let mut opts = usvg::Options::default();
                opts.fontdb = shared_fontdb();
                if let Ok(tree) = usvg::Tree::from_data(&bytes, &opts) {
                    let s = tree.size();
                    let sx = el.width.max(1.0) / s.width().max(1.0);
                    let sy = el.height.max(1.0) / s.height().max(1.0);
                    let img_tf = tiny_skia::Transform::from_scale(scale * sx, scale * sy)
                        .post_translate((el.x - offset_x) * scale, (el.y - offset_y) * scale);
                    resvg::render(&tree, img_tf, &mut pixmap.as_mut());
                }
            } else if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                let rgba = dyn_img.into_rgba8();
                let (iw, ih) = rgba.dimensions();
                if let Some(mut src_pix) = tiny_skia::Pixmap::new(iw, ih) {
                    for (dst, px) in src_pix
                        .data_mut()
                        .chunks_exact_mut(4)
                        .zip(rgba.chunks_exact(4))
                    {
                        let a = f32::from(px[3]) / 255.0;
                        dst[0] = (f32::from(px[0]) * a).round() as u8;
                        dst[1] = (f32::from(px[1]) * a).round() as u8;
                        dst[2] = (f32::from(px[2]) * a).round() as u8;
                        dst[3] = px[3];
                    }
                    let sx = el.width.max(1.0) / iw.max(1) as f32;
                    let sy = el.height.max(1.0) / ih.max(1) as f32;
                    let paint = tiny_skia::PixmapPaint {
                        opacity: (opacity / 100.0).clamp(0.0, 1.0),
                        blend_mode: tiny_skia::BlendMode::SourceOver,
                        quality: tiny_skia::FilterQuality::Bilinear,
                    };
                    let img_tf = tiny_skia::Transform::from_scale(scale * sx, scale * sy)
                        .post_translate((el.x - offset_x) * scale, (el.y - offset_y) * scale);
                    pixmap.draw_pixmap(0, 0, src_pix.as_ref(), &paint, img_tf, None);
                }
            }
        }
        _ => {}
    }
}

fn rounded_rect_skia_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.5 {
        return tiny_skia::Rect::from_xywh(x, y, w.max(1.0), h.max(1.0))
            .map(tiny_skia::PathBuilder::from_rect);
    }
    let mut pb = tiny_skia::PathBuilder::new();
    let k = r * 0.55228;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn encode_pixmap_jpeg(pixmap: &tiny_skia::Pixmap, quality: u8) -> Result<Vec<u8>> {
    let w = pixmap.width();
    let h = pixmap.height();
    let src = pixmap.data();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in src.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let img = RgbImage::from_raw(w, h, rgb).unwrap_or_else(|| RgbImage::new(1, 1));
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(&img)?;
    Ok(out)
}

fn page_hash(paper: PaperStyle, page_elements: &[&SheetElement]) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{paper:?}").hash(&mut h);
    for el in page_elements {
        el.id.hash(&mut h);
        el.version.hash(&mut h);
        el.x.to_bits().hash(&mut h);
        el.y.to_bits().hash(&mut h);
        el.width.to_bits().hash(&mut h);
        el.height.to_bits().hash(&mut h);
        el.stroke_color.hash(&mut h);
        el.background_color.hash(&mut h);
        el.text.hash(&mut h);
        el.font_family.hash(&mut h);
        el.file_id.hash(&mut h);
    }
    h.finish()
}

/// Package the sheet into `[scene_json, page_0_jpeg, ...]` matching `core/src/model.rs` v1 rules.
pub fn pack_sheet(
    scene: &SheetScene,
    byte_limit: usize,
    page_cache: &mut HashMap<u32, (u64, Vec<u8>)>,
) -> Result<(Vec<store::Attachment>, Arc<Image>)> {
    let active_elements: Vec<SheetElement> = scene
        .elements
        .iter()
        .filter(|e| !e.is_deleted)
        .cloned()
        .collect();
    let used_file_ids: HashSet<&str> = active_elements
        .iter()
        .filter_map(|e| e.file_id.as_deref())
        .collect();
    let clean_files: HashMap<String, super::model::SceneFile> = scene
        .files
        .iter()
        .filter(|(k, _)| used_file_ids.contains(k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    let clean_scene = SheetScene {
        version: 1,
        paper: scene.paper,
        markers: scene.markers.clone(),
        elements: active_elements,
        files: clean_files,
    };

    let scene_json = serde_json::to_vec(&clean_scene)?;
    ensure!(
        scene_json.len() < byte_limit,
        "Kartka przekracza limit miejsca w notatniku."
    );
    let mut remaining = byte_limit - scene_json.len();

    let mut pages_map: BTreeMap<u32, Vec<&SheetElement>> = BTreeMap::new();
    pages_map.insert(0, Vec::new());
    for el in &clean_scene.elements {
        let b = element_bounds(el);
        ensure!(
            b.top.is_finite() && b.bottom.is_finite(),
            "Nieprawidłowe współrzędne obiektu."
        );
        let first = ((b.top - 2.0).max(0.0) / PAGE_HEIGHT).floor() as u32;
        let last = ((b.bottom + 2.0).max(0.0) / PAGE_HEIGHT).floor() as u32;
        ensure!(
            (last - first) as usize <= byte_limit / 512,
            "Kartka przekracza limit miejsca w notatniku."
        );
        for p in first..=last {
            pages_map.entry(p).or_default().push(el);
        }
    }

    let valid_pages: HashSet<u32> = pages_map.keys().copied().collect();
    page_cache.retain(|k, _| valid_pages.contains(k));

    let mut attachments = Vec::with_capacity(1 + pages_map.len());
    attachments.push(store::Attachment::sheet_scene(scene_json));
    let mut first_preview: Option<Arc<Image>> = None;

    for (page, els) in pages_map {
        let stamp = page_hash(clean_scene.paper, &els);
        let jpeg_bytes = if let Some((cached_stamp, cached_bytes)) = page_cache.get(&page)
            && *cached_stamp == stamp
        {
            cached_bytes.clone()
        } else {
            let scale = 1.4f32;
            let pw = (SHEET_WIDTH * scale).round() as u32;
            let ph = (PAGE_HEIGHT * scale).round() as u32;
            let mut pixmap = tiny_skia::Pixmap::new(pw, ph)
                .ok_or_else(|| anyhow::anyhow!("Brak pamięci do zapisu strony"))?;
            draw_paper_background(&mut pixmap, page, clean_scene.paper, scale);
            let page_top = page as f32 * PAGE_HEIGHT;
            for el in els {
                draw_element_to_pixmap(
                    &mut pixmap,
                    el,
                    &clean_scene.files,
                    0.0,
                    page_top,
                    scale,
                    None,
                );
            }
            let encoded = encode_pixmap_jpeg(&pixmap, 88)?;
            page_cache.insert(page, (stamp, encoded.clone()));
            encoded
        };

        if jpeg_bytes.len() > remaining {
            bail!("Kartka przekracza limit miejsca w notatniku.");
        }
        remaining -= jpeg_bytes.len();
        if page == 0 {
            first_preview = Some(Arc::new(Image::from_bytes(
                ImageFormat::Jpeg,
                jpeg_bytes.clone(),
            )));
        }
        attachments.push(store::Attachment::sheet_page(page, jpeg_bytes));
    }

    let preview =
        first_preview.unwrap_or_else(|| Arc::new(Image::from_bytes(ImageFormat::Jpeg, Vec::new())));
    Ok((attachments, preview))
}

/// Rasterize only the lasso-captured handwriting strokes into a crisp high-contrast white-bg PNG
/// (base64) suitable for GLM-OCR.
pub fn rasterize_strokes_for_ocr(strokes: &[&SheetElement]) -> Option<String> {
    if strokes.is_empty() {
        return None;
    }
    let mut bounds: Option<RectF> = None;
    for el in strokes {
        let b = element_bounds(el);
        bounds = Some(match bounds {
            Some(acc) => acc.union(b),
            None => b,
        });
    }
    let b = bounds?;
    let w = b.width().max(8.0);
    let h = b.height().max(8.0);
    // Upscale tiny lines so GLM-OCR sees sharp strokes (at least ~56px height)
    let scale = (64.0 / h).clamp(1.6, 3.0).min(1400.0 / w);
    let pad = 16.0f32;
    let out_w = ((w + pad * 2.0) * scale).ceil().clamp(32.0, 1600.0) as u32;
    let out_h = ((h + pad * 2.0) * scale).ceil().clamp(32.0, 1600.0) as u32;

    let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let empty_files = HashMap::new();
    for el in strokes {
        draw_element_to_pixmap(
            &mut pixmap,
            el,
            &empty_files,
            b.left - pad,
            b.top - pad,
            scale,
            Some("#161413"),
        );
    }
    let mut rgba = pixmap.take();
    // tiny_skia already filled opaque white with dark opaque ink, so alpha == 255 everywhere
    let img = image::RgbaImage::from_raw(out_w, out_h, std::mem::take(&mut rgba))?;
    let mut png = Vec::new();
    PngEncoder::new(Cursor::new(&mut png))
        .write_image(img.as_raw(), out_w, out_h, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(STANDARD.encode(png))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notatnik_core::Engine;
    use serde_json::{Value, json};
    use std::collections::HashMap;

    #[test]
    fn pack_sheet_passes_core_content_validate() {
        let mut scene = SheetScene::default();
        let mut s = SheetElement::base("freedraw", 40.0, 60.0);
        s.points = vec![[0.0, 0.0], [30.0, 15.0], [60.0, 10.0]];
        s.pressures = vec![0.4, 0.7, 0.5];
        scene.elements.push(s);

        let mut t = SheetElement::base("text", 40.0, 120.0);
        t.text = "Zażółć gęślą jaźń".into();
        t.font_size = 24.0;
        t.font_family = 1;
        t.width = 240.0;
        t.height = 36.0;
        scene.elements.push(t);

        let mut cache = HashMap::new();
        let (attachments, _) = pack_sheet(&scene, 10 * 1024 * 1024, &mut cache).unwrap();
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[0].mime, "application/vnd.notatnik.sheet+json");
        assert!(attachments[0].page.is_none());
        assert_eq!(attachments[1].mime, "image/jpeg");
        assert_eq!(attachments[1].page, Some(0));

        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open(dir.path()).unwrap();
        let snap: Value = engine.execute(json!({"op": "snapshot"})).unwrap();
        let book_id = snap["books"][0]["id"].as_str().unwrap().to_owned();
        let save_cmd = json!({
            "op": "saveNote",
            "bookId": book_id,
            "title": "Test",
            "emoji": "",
            "body": "!{sheet1}",
            "media": [{
                "id": "sheet1",
                "title": "Kartka",
                "kind": "sheet",
                "files": attachments,
            }]
        });
        let saved: Value = engine.execute(save_cmd).unwrap();
        assert_eq!(
            saved["notes"][0]["media"][0]["files"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn ocr_crop_produces_valid_png_base64() {
        let mut s = SheetElement::base("freedraw", 20.0, 20.0);
        s.points = vec![[0.0, 0.0], [25.0, 18.0]];
        s.pressures = vec![0.5, 0.6];
        let b64 = rasterize_strokes_for_ocr(&[&s]).unwrap();
        let raw = STANDARD.decode(b64).unwrap();
        assert!(raw.starts_with(b"\x89PNG"));
    }
}
