//! Canvas scene model (Excalidraw v1 JSON compatible), geometry helpers, lasso capture,
//! precision split-path eraser, and atomic undo/redo history.

use super::markers::Marker;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

pub const SHEET_WIDTH: f32 = 794.0;
pub const PAGE_HEIGHT: f32 = 1123.0;
pub const SHEET_BUDGET: usize = 24 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        let left = x.min(x + w);
        let right = x.max(x + w);
        let top = y.min(y + h);
        let bottom = y.max(y + h);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn from_points(a: PointF, b: PointF) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }

    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn cx(self) -> f32 {
        (self.left + self.right) * 0.5
    }

    pub fn cy(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    pub fn expand(self, pad: f32) -> Self {
        Self {
            left: self.left - pad,
            top: self.top - pad,
            right: self.right + pad,
            bottom: self.bottom + pad,
        }
    }

    pub fn contains(self, p: PointF) -> bool {
        p.x >= self.left && p.x <= self.right && p.y >= self.top && p.y <= self.bottom
    }

    pub fn intersects(self, other: Self) -> bool {
        self.left <= other.right
            && self.right >= other.left
            && self.top <= other.bottom
            && self.bottom >= other.top
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperStyle {
    #[default]
    Dots,
    Grid,
    Ruled,
    Blank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Diamond,
    Arrow,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Select,
    Hand,
    Pen,
    MagicLasso,
    Eraser,
    Shape(ShapeKind),
    Text,
    Math,
    Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NibKind {
    #[default]
    Pen,
    Fountain,
    Brush,
    Highlighter,
}

impl NibKind {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s {
            Some("fountain") => Self::Fountain,
            Some("brush") => Self::Brush,
            Some("highlighter") => Self::Highlighter,
            _ => Self::Pen,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pen => "pen",
            Self::Fountain => "fountain",
            Self::Brush => "brush",
            Self::Highlighter => "highlighter",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EraserMode {
    #[default]
    WholeStroke,
    SplitPath,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StabilizerLevel {
    Off,
    #[default]
    Light,
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontKind {
    Handwritten = 1,
    Sans = 2,
    Mono = 3,
}

impl FontKind {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 | 5 => Self::Handwritten,
            3 => Self::Mono,
            _ => Self::Sans,
        }
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn gpui_family(self) -> &'static str {
        match self {
            Self::Handwritten => "Kalam",
            Self::Sans => "Inter",
            Self::Mono => "DejaVu Sans Mono",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneFile {
    pub id: String,
    #[serde(rename = "dataURL")]
    pub data_url: String,
    #[serde(rename = "mimeType", default = "default_mime")]
    pub mime_type: String,
    #[serde(default)]
    pub created: u64,
}

fn default_mime() -> String {
    "image/png".into()
}

fn default_version() -> u32 {
    1
}
fn default_stroke_color() -> String {
    "#262423".into()
}
fn default_bg_color() -> String {
    "transparent".into()
}
fn default_stroke_width() -> f32 {
    2.0
}
fn default_opacity() -> f32 {
    100.0
}
fn default_font_size() -> f32 {
    20.0
}
fn default_font_family() -> u8 {
    2
}
fn default_el_version() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetElement {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub angle: f32,
    #[serde(default = "default_stroke_color")]
    pub stroke_color: String,
    #[serde(default = "default_bg_color")]
    pub background_color: String,
    #[serde(default = "default_stroke_width")]
    pub stroke_width: f32,
    #[serde(default)]
    pub stroke_style: StrokeStyle,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub roughness: f32,
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
    #[serde(default)]
    pub pressures: Vec<f32>,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_font_family")]
    pub font_family: u8,
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "default_el_version")]
    pub version: u32,
    #[serde(default)]
    pub custom_data: Option<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl SheetElement {
    pub fn base(kind: impl Into<String>, x: f32, y: f32) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            kind: kind.into(),
            x,
            y,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
            stroke_color: default_stroke_color(),
            background_color: default_bg_color(),
            stroke_width: default_stroke_width(),
            stroke_style: StrokeStyle::Solid,
            opacity: 100.0,
            roughness: 0.0,
            points: Vec::new(),
            pressures: Vec::new(),
            text: String::new(),
            font_size: 20.0,
            font_family: 2,
            file_id: None,
            is_deleted: false,
            locked: false,
            version: 1,
            custom_data: None,
            extra: BTreeMap::new(),
        }
    }

    pub fn formula(&self) -> Option<&str> {
        self.custom_data
            .as_ref()?
            .get("formula")?
            .as_str()
            .filter(|s| !s.trim().is_empty())
    }

    pub fn nib(&self) -> NibKind {
        let from_custom = self
            .custom_data
            .as_ref()
            .and_then(|c| c.get("nib"))
            .and_then(Value::as_str);
        if from_custom == Some("highlighter")
            || self.opacity < 60.0
            || (self.kind == "freedraw" && self.stroke_width >= 8.0)
        {
            return NibKind::Highlighter;
        }
        NibKind::from_str_opt(from_custom)
    }

    pub fn is_highlighter(&self) -> bool {
        self.kind == "freedraw" && self.nib() == NibKind::Highlighter
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetScene {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub paper: PaperStyle,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub elements: Vec<SheetElement>,
    #[serde(default)]
    pub files: HashMap<String, SceneFile>,
}

impl Default for SheetScene {
    fn default() -> Self {
        Self {
            version: 1,
            paper: PaperStyle::Dots,
            markers: Vec::new(),
            elements: Vec::new(),
            files: HashMap::new(),
        }
    }
}

#[derive(Clone)]
pub struct HistorySnap {
    pub elements: Vec<SheetElement>,
    pub markers: Vec<Marker>,
    pub paper: PaperStyle,
}

#[derive(Default)]
pub struct UndoHistory {
    undo: Vec<HistorySnap>,
    redo: Vec<HistorySnap>,
}

impl UndoHistory {
    pub fn push(&mut self, elements: &[SheetElement], markers: &[Marker], paper: PaperStyle) {
        self.undo.push(HistorySnap {
            elements: elements.to_vec(),
            markers: markers.to_vec(),
            paper,
        });
        if self.undo.len() > 120 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(
        &mut self,
        cur_elements: &[SheetElement],
        cur_markers: &[Marker],
        cur_paper: PaperStyle,
    ) -> Option<HistorySnap> {
        let prev = self.undo.pop()?;
        self.redo.push(HistorySnap {
            elements: cur_elements.to_vec(),
            markers: cur_markers.to_vec(),
            paper: cur_paper,
        });
        Some(prev)
    }

    pub fn redo(
        &mut self,
        cur_elements: &[SheetElement],
        cur_markers: &[Marker],
        cur_paper: PaperStyle,
    ) -> Option<HistorySnap> {
        let next = self.redo.pop()?;
        self.undo.push(HistorySnap {
            elements: cur_elements.to_vec(),
            markers: cur_markers.to_vec(),
            paper: cur_paper,
        });
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

pub fn parse_hex_color(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#')?;
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else if s.len() == 3 {
        let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
        Some((r, g, b))
    } else {
        None
    }
}

pub fn element_scene_points(el: &SheetElement) -> Vec<PointF> {
    scene_points(el).collect()
}

fn scene_points(el: &SheetElement) -> impl Iterator<Item = PointF> + '_ {
    let rotated = el.angle.abs() > 1e-4;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let (cx, cy, sin_a, cos_a) = if rotated {
        for p in &el.points {
            let wx = el.x + p[0];
            let wy = el.y + p[1];
            min_x = min_x.min(wx);
            min_y = min_y.min(wy);
            max_x = max_x.max(wx);
            max_y = max_y.max(wy);
        }
        let (sin_a, cos_a) = el.angle.sin_cos();
        ((min_x + max_x) * 0.5, (min_y + max_y) * 0.5, sin_a, cos_a)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };
    el.points.iter().map(move |p| {
        let wx = el.x + p[0];
        let wy = el.y + p[1];
        if rotated {
            let dx = wx - cx;
            let dy = wy - cy;
            PointF::new(cx + dx * cos_a - dy * sin_a, cy + dx * sin_a + dy * cos_a)
        } else {
            PointF::new(wx, wy)
        }
    })
}

pub fn element_bounds(el: &SheetElement) -> RectF {
    if matches!(el.kind.as_str(), "freedraw" | "line" | "arrow") && !el.points.is_empty() {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in scene_points(el) {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let pad = (el.stroke_width * 0.55).max(1.0);
        return RectF {
            left: min_x - pad,
            top: min_y - pad,
            right: max_x + pad,
            bottom: max_y + pad,
        };
    }
    RectF::from_xywh(el.x, el.y, el.width.max(4.0), el.height.max(4.0))
}

pub fn dist_point_to_seg_sq(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-6 {
        let dx = px - ax;
        let dy = py - ay;
        return dx * dx + dy * dy;
    }
    let t = (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0);
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    dx * dx + dy * dy
}

fn orient(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn segments_intersect(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
) -> bool {
    let o1 = orient(ax, ay, bx, by, cx, cy);
    let o2 = orient(ax, ay, bx, by, dx, dy);
    let o3 = orient(cx, cy, dx, dy, ax, ay);
    let o4 = orient(cx, cy, dx, dy, bx, by);
    ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0))
        && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
}

pub fn dist_seg_to_seg_sq(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
) -> f32 {
    if segments_intersect(ax, ay, bx, by, cx, cy, dx, dy) {
        return 0.0;
    }
    dist_point_to_seg_sq(ax, ay, cx, cy, dx, dy)
        .min(dist_point_to_seg_sq(bx, by, cx, cy, dx, dy))
        .min(dist_point_to_seg_sq(cx, cy, ax, ay, bx, by))
        .min(dist_point_to_seg_sq(dx, dy, ax, ay, bx, by))
}

pub fn hit_test_element(el: &SheetElement, pt: PointF, tol: f32) -> bool {
    let b = element_bounds(el);
    if !b.expand(tol + 4.0).contains(pt) {
        return false;
    }
    match el.kind.as_str() {
        "freedraw" | "line" | "arrow" => {
            let pts = element_scene_points(el);
            if pts.is_empty() {
                return false;
            }
            let r = tol + (el.stroke_width * 0.6).max(2.0);
            let r_sq = r * r;
            if pts.len() == 1 {
                let d_sq = (pt.x - pts[0].x).powi(2) + (pt.y - pts[0].y).powi(2);
                return d_sq <= r_sq;
            }
            pts.windows(2)
                .any(|w| dist_point_to_seg_sq(pt.x, pt.y, w[0].x, w[0].y, w[1].x, w[1].y) <= r_sq)
        }
        "rectangle" => {
            let has_fill = el.background_color != "transparent" && !el.background_color.is_empty();
            if has_fill && b.contains(pt) {
                return true;
            }
            let r = tol + el.stroke_width * 0.5;
            let corners = [
                PointF::new(b.left, b.top),
                PointF::new(b.right, b.top),
                PointF::new(b.right, b.bottom),
                PointF::new(b.left, b.bottom),
            ];
            (0..4).any(|i| {
                let c0 = corners[i];
                let c1 = corners[(i + 1) % 4];
                dist_point_to_seg_sq(pt.x, pt.y, c0.x, c0.y, c1.x, c1.y) <= r * r
            })
        }
        "ellipse" => {
            let rx = (b.width() * 0.5).max(1.0);
            let ry = (b.height() * 0.5).max(1.0);
            let norm = ((pt.x - b.cx()) / rx).powi(2) + ((pt.y - b.cy()) / ry).powi(2);
            let has_fill = el.background_color != "transparent" && !el.background_color.is_empty();
            if has_fill {
                norm <= 1.15
            } else {
                let margin = (tol + el.stroke_width * 0.6) / rx.min(ry);
                (norm.sqrt() - 1.0).abs() <= margin.max(0.18)
            }
        }
        "diamond" => {
            let verts = [
                PointF::new(b.cx(), b.top),
                PointF::new(b.right, b.cy()),
                PointF::new(b.cx(), b.bottom),
                PointF::new(b.left, b.cy()),
            ];
            let has_fill = el.background_color != "transparent" && !el.background_color.is_empty();
            if has_fill && point_in_polygon(pt, &verts) {
                return true;
            }
            let r = tol + el.stroke_width * 0.5;
            (0..4).any(|i| {
                let c0 = verts[i];
                let c1 = verts[(i + 1) % 4];
                dist_point_to_seg_sq(pt.x, pt.y, c0.x, c0.y, c1.x, c1.y) <= r * r
            })
        }
        _ => b.expand(tol).contains(pt),
    }
}

pub fn segment_touches_element(el: &SheetElement, p0: PointF, p1: PointF, radius: f32) -> bool {
    let b = element_bounds(el);
    let seg_box = RectF::from_points(p0, p1).expand(radius);
    if !b.intersects(seg_box) {
        return false;
    }
    if matches!(el.kind.as_str(), "freedraw" | "line" | "arrow") {
        let pts = element_scene_points(el);
        if pts.is_empty() {
            return false;
        }
        let r = radius + (el.stroke_width * 0.75).max(1.5);
        let r_sq = r * r;
        if pts.len() == 1 {
            return dist_point_to_seg_sq(pts[0].x, pts[0].y, p0.x, p0.y, p1.x, p1.y) <= r_sq;
        }
        return pts.windows(2).any(|w| {
            dist_seg_to_seg_sq(w[0].x, w[0].y, w[1].x, w[1].y, p0.x, p0.y, p1.x, p1.y) <= r_sq
        });
    }
    true
}

/// Rnote-grade precision split-path eraser: cuts freedraw strokes cleanly along `eraser_pts`
/// while preserving pressure samples on surviving pieces.
pub fn split_freedraw_element(
    el: &SheetElement,
    eraser_pts: &[PointF],
    radius: f32,
) -> Option<Vec<SheetElement>> {
    if el.kind != "freedraw" || eraser_pts.is_empty() {
        return None;
    }
    let b = element_bounds(el);
    let mut e_min_x = f32::INFINITY;
    let mut e_min_y = f32::INFINITY;
    let mut e_max_x = f32::NEG_INFINITY;
    let mut e_max_y = f32::NEG_INFINITY;
    for pt in eraser_pts {
        e_min_x = e_min_x.min(pt.x);
        e_min_y = e_min_y.min(pt.y);
        e_max_x = e_max_x.max(pt.x);
        e_max_y = e_max_y.max(pt.y);
    }
    let thresh = radius + (el.stroke_width * 0.65).max(1.5);
    if e_max_x + thresh < b.left
        || e_min_x - thresh > b.right
        || e_max_y + thresh < b.top
        || e_min_y - thresh > b.bottom
    {
        return None;
    }

    let scene_pts = element_scene_points(el);
    let max_step = (radius * 0.38).max(2.0);

    #[derive(Clone, Copy)]
    struct DenseSample {
        x: f32,
        y: f32,
        p: f32,
    }

    let mut dense = Vec::with_capacity(scene_pts.len() * 2);
    for (i, cur) in scene_pts.iter().enumerate() {
        let p_cur = el.pressures.get(i).copied().unwrap_or(0.5);
        if i > 0 {
            let prev = scene_pts[i - 1];
            let p_prev = el.pressures.get(i - 1).copied().unwrap_or(0.5);
            let dist = (cur.x - prev.x).hypot(cur.y - prev.y);
            if dist > max_step {
                let steps = (dist / max_step).ceil() as usize;
                for k in 1..steps {
                    let f = k as f32 / steps as f32;
                    dense.push(DenseSample {
                        x: prev.x + (cur.x - prev.x) * f,
                        y: prev.y + (cur.y - prev.y) * f,
                        p: p_prev + (p_cur - p_prev) * f,
                    });
                }
            }
        }
        dense.push(DenseSample {
            x: cur.x,
            y: cur.y,
            p: p_cur,
        });
    }

    let thresh_sq = thresh * thresh;
    let mut any_erased = false;
    let keep: Vec<bool> = dense
        .iter()
        .map(|v| {
            let hit = if eraser_pts.len() == 1 {
                let ep = eraser_pts[0];
                (v.x - ep.x).powi(2) + (v.y - ep.y).powi(2) <= thresh_sq
            } else {
                eraser_pts.windows(2).any(|w| {
                    dist_point_to_seg_sq(v.x, v.y, w[0].x, w[0].y, w[1].x, w[1].y) <= thresh_sq
                })
            };
            if hit {
                any_erased = true;
                false
            } else {
                true
            }
        })
        .collect();

    if !any_erased {
        return None;
    }

    let mut runs: Vec<Vec<DenseSample>> = Vec::new();
    let mut current: Vec<DenseSample> = Vec::new();
    for (i, kept) in keep.into_iter().enumerate() {
        if kept {
            current.push(dense[i]);
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }

    let mut pieces = Vec::new();
    for run in runs {
        if run.len() < 2 {
            continue;
        }
        let x0 = run[0].x;
        let y0 = run[0].y;
        let pts: Vec<[f32; 2]> = run.iter().map(|v| [v.x - x0, v.y - y0]).collect();
        let (min_x, max_x) = pts
            .iter()
            .fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
        let (min_y, max_y) = pts
            .iter()
            .fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
        let w = (max_x - min_x).max(0.01);
        let h = (max_y - min_y).max(0.01);
        if w.hypot(h) < 0.75 {
            continue;
        }
        let mut piece = el.clone();
        piece.id = Uuid::new_v4().simple().to_string();
        piece.x = x0;
        piece.y = y0;
        piece.width = w;
        piece.height = h;
        piece.angle = 0.0;
        piece.points = pts;
        piece.pressures = run.iter().map(|v| v.p).collect();
        piece.version += 1;
        pieces.push(piece);
    }
    Some(pieces)
}

pub fn point_in_polygon(pt: PointF, poly: &[PointF]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[j];
        let crosses = (a.y > pt.y) != (b.y > pt.y);
        if crosses {
            let intersect_x = (b.x - a.x) * (pt.y - a.y) / (b.y - a.y + 1e-6) + a.x;
            if pt.x < intersect_x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Capture non-deleted, non-highlighter handwriting strokes enclosed by the Magic Pencil lasso.
/// Also includes tiny nearby accents/dots (Polish diacritics, `i` dots, decimal points) attached
/// to captured strokes.
pub fn lasso_capture_strokes(elements: &[SheetElement], lasso_pts: &[PointF]) -> Vec<String> {
    if lasso_pts.len() < 3 {
        return Vec::new();
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in lasso_pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let lasso_box = RectF {
        left: min_x,
        top: min_y,
        right: max_x,
        bottom: max_y,
    };
    if lasso_box.width().hypot(lasso_box.height()) < 12.0 {
        return Vec::new();
    }

    let mut captured: Vec<String> = Vec::new();
    let mut captured_set: HashSet<String> = HashSet::new();
    let mut captured_bounds: Option<RectF> = None;

    for el in elements {
        if el.is_deleted || el.locked || el.kind != "freedraw" || el.is_highlighter() {
            continue;
        }
        let b = element_bounds(el);
        if !b.intersects(lasso_box) {
            continue;
        }
        let count = el.points.len();
        if count == 0 {
            continue;
        }
        let centroid_inside = point_in_polygon(PointF::new(b.cx(), b.cy()), lasso_pts);
        let mut inside = 0;
        let mut enough_points = || {
            scene_points(el).any(|point| {
                if point_in_polygon(point, lasso_pts) {
                    inside += 1;
                }
                inside as f32 / count as f32 >= 0.35
            })
        };
        if centroid_inside || enough_points() {
            captured.push(el.id.clone());
            captured_set.insert(el.id.clone());
            captured_bounds = Some(match captured_bounds {
                Some(acc) => acc.union(b),
                None => b,
            });
        }
    }

    // Second pass: capture tiny diacritic dots / punctuation within 16px of captured text bounds.
    if let Some(group_box) = captured_bounds {
        let search_box = group_box.expand(16.0);
        for el in elements {
            if el.is_deleted
                || el.locked
                || el.kind != "freedraw"
                || el.is_highlighter()
                || captured_set.contains(&el.id)
            {
                continue;
            }
            let b = element_bounds(el);
            if b.width() <= 14.0 && b.height() <= 14.0 && b.intersects(search_box) {
                captured.push(el.id.clone());
                captured_set.insert(el.id.clone());
            }
        }
    }

    // Preserve z-order
    elements
        .iter()
        .filter(|el| captured_set.contains(&el.id))
        .map(|el| el.id.clone())
        .collect()
}

pub fn resize_element(el: &mut SheetElement, old_group: RectF, new_group: RectF) {
    let old_w = old_group.width().max(1.0);
    let old_h = old_group.height().max(1.0);
    let sx = new_group.width().max(6.0) / old_w;
    let sy = new_group.height().max(6.0) / old_h;

    el.x = new_group.left + (el.x - old_group.left) * sx;
    el.y = new_group.top + (el.y - old_group.top) * sy;
    el.width = (el.width * sx).max(1.0);
    el.height = (el.height * sy).max(1.0);
    if matches!(el.kind.as_str(), "freedraw" | "line" | "arrow") {
        for pt in &mut el.points {
            pt[0] *= sx;
            pt[1] *= sy;
        }
    }
    if el.kind == "text" {
        let scale = (sx + sy) * 0.5;
        el.font_size = (el.font_size * scale).clamp(10.0, 96.0);
    }
    el.version += 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_excalidraw_scene_round_trips() {
        let raw = json!({
            "version": 1,
            "paper": "grid",
            "markers": [{"id": "m1", "title": "Zadanie 1", "y": 120.0}],
            "elements": [
                {
                    "id": "s1",
                    "type": "freedraw",
                    "x": 50.0,
                    "y": 60.0,
                    "width": 20.0,
                    "height": 10.0,
                    "points": [[0.0, 0.0], [20.0, 10.0]],
                    "pressures": [0.4, 0.7],
                    "strokeColor": "#262423",
                    "strokeWidth": 2.0,
                    "roundness": null
                },
                {
                    "id": "f1",
                    "type": "image",
                    "x": 50.0,
                    "y": 140.0,
                    "width": 160.0,
                    "height": 42.0,
                    "fileId": "file-1",
                    "customData": {"formula": "2x + 1 = 5"}
                }
            ],
            "files": {
                "file-1": {
                    "id": "file-1",
                    "dataURL": "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
                    "mimeType": "image/svg+xml",
                    "created": 12345
                }
            }
        });
        let scene: SheetScene = serde_json::from_value(raw).unwrap();
        assert_eq!(scene.version, 1);
        assert_eq!(scene.paper, PaperStyle::Grid);
        assert_eq!(scene.elements.len(), 2);
        assert_eq!(scene.elements[1].formula(), Some("2x + 1 = 5"));

        let out = serde_json::to_value(&scene).unwrap();
        assert_eq!(out["version"], 1);
        assert!(out["elements"].is_array());
        assert!(out["files"].is_object());
    }

    #[test]
    fn lasso_captures_enclosed_strokes_and_ignores_highlighters() {
        let mut s1 = SheetElement::base("freedraw", 100.0, 100.0);
        s1.points = vec![[0.0, 0.0], [20.0, 12.0], [35.0, 5.0]];
        let mut s2 = SheetElement::base("freedraw", 400.0, 400.0);
        s2.points = vec![[0.0, 0.0], [18.0, 12.0]];
        let mut hl = SheetElement::base("freedraw", 105.0, 105.0);
        hl.points = vec![[0.0, 0.0], [30.0, 0.0]];
        hl.stroke_width = 9.0;
        hl.opacity = 36.0;

        let lasso = vec![
            PointF::new(80.0, 80.0),
            PointF::new(160.0, 80.0),
            PointF::new(160.0, 140.0),
            PointF::new(80.0, 140.0),
        ];
        let captured = lasso_capture_strokes(&[s1.clone(), s2, hl], &lasso);
        assert_eq!(captured, vec![s1.id]);
    }

    #[test]
    fn split_path_eraser_splits_stroke_cleanly() {
        let mut s = SheetElement::base("freedraw", 10.0, 50.0);
        s.points = vec![[0.0, 0.0], [40.0, 0.0], [80.0, 0.0], [120.0, 0.0]];
        s.pressures = vec![0.5, 0.6, 0.6, 0.5];

        let eraser = vec![PointF::new(70.0, 30.0), PointF::new(70.0, 70.0)];
        let pieces = split_freedraw_element(&s, &eraser, 12.0).unwrap();
        assert_eq!(pieces.len(), 2);
        assert!(pieces[0].x < 20.0);
        assert!(pieces[1].x > 80.0);
    }
}
