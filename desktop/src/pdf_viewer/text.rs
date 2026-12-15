use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, TransformExt,
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    interpret_page,
    kurbo::{Affine, BezPath, Point, Rect},
};
use hayro::hayro_syntax::Pdf;
use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Default)]
pub(super) struct TextPage {
    pub text: String,
    folded: String,
    offsets: Vec<(usize, usize)>,
    glyphs: Vec<TextGlyph>,
}

struct TextGlyph {
    bytes: Range<usize>,
    rect: [f32; 4],
    line: usize,
}

impl TextPage {
    pub fn from_text(text: String) -> Self {
        let (folded, offsets) = fold(&text);
        Self {
            text,
            folded,
            offsets,
            glyphs: Vec::new(),
        }
    }

    pub fn has_geometry(&self) -> bool {
        !self.glyphs.is_empty()
    }

    pub fn matches<'a>(&'a self, query: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.folded
            .match_indices(query)
            .map(|(start, _)| self.offsets[start].0..self.offsets[start + query.len() - 1].1)
    }

    pub fn match_rects(&self, bytes: Range<usize>) -> Vec<[f32; 4]> {
        let start = self.glyphs.partition_point(|g| g.bytes.end <= bytes.start);
        let end = self.glyphs.partition_point(|g| g.bytes.start < bytes.end);
        self.rects(start..end)
    }

    pub fn selection_rects(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        self.rects(start.min(end)..start.max(end) + 1)
    }

    fn rects(&self, glyphs: Range<usize>) -> Vec<[f32; 4]> {
        let mut rects = Vec::<[f32; 4]>::new();
        let mut line = None;
        for glyph in &self.glyphs[glyphs] {
            let [x0, y0, x1, y1] = glyph.rect;
            if let Some(last) = rects.last_mut().filter(|_| line == Some(glyph.line)) {
                *last = [
                    last[0].min(x0),
                    last[1].min(y0),
                    last[2].max(x1),
                    last[3].max(y1),
                ];
            } else {
                rects.push(glyph.rect);
                line = Some(glyph.line);
            }
        }
        rects
    }

    pub fn glyph_at(&self, [x, y]: [f32; 2], near_only: bool, aspect: f32) -> Option<usize> {
        self.glyphs
            .iter()
            .enumerate()
            .map(|(i, glyph)| {
                let [x0, y0, x1, y1] = glyph.rect;
                let dx = x - x.clamp(x0, x1);
                let dy = (y - y.clamp(y0, y1)) * aspect;
                let distance = dx.hypot(dy);
                (i, distance)
            })
            .filter(|&(_, distance)| !near_only || distance <= 0.012)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

pub(super) fn query_key(text: &str) -> String {
    fold(text.trim()).0
}

fn fold(text: &str) -> (String, Vec<(usize, usize)>) {
    let mut folded = String::new();
    let mut offsets: Vec<(usize, usize)> = Vec::new();
    for (start, original) in text.char_indices() {
        let end = start + original.len_utf8();
        let folded_start = folded.len();
        if original.is_whitespace() {
            if !folded.is_empty() && !folded.ends_with(' ') {
                folded.push(' ');
            }
        } else {
            folded.extend(
                original
                    .to_lowercase()
                    .nfkd()
                    .filter(|&c| !is_combining_mark(c) && c != '\u{ad}')
                    .map(|c| if c == 'ł' { 'l' } else { c }),
            );
        }
        let new_bytes = folded.len() - folded_start;
        if new_bytes == 0 {
            if let Some((_, last_end)) = offsets.last_mut() {
                *last_end = end;
            }
        } else {
            offsets.extend(std::iter::repeat_n((start, end), new_bytes));
        }
    }
    (folded, offsets)
}

pub(super) fn index_pages(
    bytes: std::sync::Arc<Vec<u8>>,
    fallback: Vec<String>,
    cancelled: &AtomicBool,
) -> Vec<TextPage> {
    let Ok(pdf) = Pdf::new(bytes) else {
        return Vec::new();
    };
    let cache = InterpreterCache::new();
    let mut fallback = fallback.into_iter();
    let mut pages = Vec::with_capacity(pdf.pages().len());
    for page in pdf.pages().iter() {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let (w, h) = page.render_dimensions();
        let bbox = Rect::new(0.0, 0.0, w.into(), h.into());
        let index = catch_unwind(AssertUnwindSafe(|| {
            let mut context = Context::new(
                page.initial_transform(true).to_kurbo(),
                bbox,
                &cache,
                page.xref(),
                InterpreterSettings {
                    render_content: RenderContent::PAGE,
                    ..Default::default()
                },
            );
            let mut device = TextDevice {
                bbox,
                text: String::new(),
                glyphs: Vec::new(),
                previous: None,
                last_fill: None,
                line: 0,
            };
            interpret_page(page, &mut context, &mut device);
            let mut index = TextPage::from_text(device.text);
            index.glyphs = device.glyphs;
            index
        }))
        .ok();
        let fallback_page = fallback.next().unwrap_or_default();
        pages.push(
            index
                .filter(|page| !page.text.trim().is_empty())
                .unwrap_or_else(|| TextPage::from_text(fallback_page)),
        );
    }
    pages
}

struct TextDevice {
    bbox: Rect,
    text: String,
    glyphs: Vec<TextGlyph>,
    previous: Option<(Affine, f64)>,
    last_fill: Option<(Affine, usize, u32)>,
    line: usize,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let Some(first) = run.glyphs().first() else {
            return;
        };
        let run_key = (
            props.transform * first.transform(),
            run.glyphs().len(),
            first.char_code(),
        );
        // Hayro emits the same glyph run twice for PDF's fill-and-stroke text mode.
        let previous_fill = self.last_fill.take();
        if matches!(mode, DrawMode::Stroke(_)) && previous_fill == Some(run_key) {
            return;
        }
        if matches!(mode, DrawMode::Fill(_)) {
            self.last_fill = Some(run_key);
        }
        for glyph in run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let mut buffer = [0; 4];
            let contents = match &unicode {
                BfString::Char(ch) => ch.encode_utf8(&mut buffer),
                BfString::String(s) => s.as_str(),
            };
            if contents.chars().all(char::is_control) {
                continue;
            }

            // Hayro's glyph transforms take 1000 units per em.
            let transform = props.transform * glyph.transform();
            let width = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            }
            .filter(|&w| w.is_finite() && w > 0.0)
            .unwrap_or(500.0) as f64;
            let bounds = transform
                .transform_rect_bbox(Rect::new(0.0, -180.0, width, 820.0))
                .intersect(self.bbox);
            if bounds.is_zero_area() || !bounds.is_finite() {
                continue;
            }
            if let Some((previous, advance)) = self.previous {
                let offset = previous.inverse() * (transform * Point::ORIGIN);
                if offset.y.abs() > 350.0 || offset.x < -500.0 || offset.x > advance + 2400.0 {
                    self.line += 1;
                    self.text.push('\n');
                } else if offset.x > advance + 180.0
                    && !self.text.ends_with(char::is_whitespace)
                    && !contents.starts_with(char::is_whitespace)
                {
                    self.text.push(' ');
                }
            }
            let start = self.text.len();
            self.text.push_str(contents);
            self.glyphs.push(TextGlyph {
                bytes: start..self.text.len(),
                rect: [
                    (bounds.x0 / self.bbox.width()) as f32,
                    (bounds.y0 / self.bbox.height()) as f32,
                    (bounds.x1 / self.bbox.width()) as f32,
                    (bounds.y1 / self.bbox.height()) as f32,
                ],
                line: self.line,
            });
            self.previous = Some((transform, width));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_maps_folded_matches_to_original_utf8() {
        let page = TextPage::from_text("ŁÓDŹ\n  i łódź. ﬁgura".into());
        let key = query_key("lodz");
        let matches: Vec<_> = page.matches(&key).map(|r| &page.text[r]).collect();
        assert_eq!(matches, ["ŁÓDŹ", "łódź"]);
        assert_eq!(page.matches(&query_key("łódź i")).count(), 1);
        assert_eq!(
            page.matches("figura").map(|r| &page.text[r]).next(),
            Some("ﬁgura")
        );
    }
}
