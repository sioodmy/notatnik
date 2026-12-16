//! Native GPUI canvas entity: GPU path/text/image painting, input handling,
//! Magic Pencil lasso OCR, inline math/text editing, and background auto-checkpointing.

use super::export::{pack_sheet, rasterize_strokes_for_ocr};
use super::ink::{
    InkSample, build_ink_outline, compute_sample_pressure, finalize_stroke_pressures,
    is_nearly_straight, snap_endpoint_angle, stabilize_point, straight_samples,
};
use super::markers::{
    MARKER_COLORS, Marker, MarkerTree, ancestor_ids, build_marker_tree, create_marker,
    cycle_marker_color, delete_marker, find_active_marker_id, indent_marker, marker_for_y,
    marker_scope_index, outdent_marker, parse_hex_rgb, sorted_marker_boundaries, update_marker,
};
use super::math_render::{
    MATH_RENDER_VERSION, MathEvalResult, build_formula_card_svg, decode_data_url_to_render_image,
    formula_card_data_url, rasterize_svg_to_render_image, run_math_engine_scoped, supports_ocr_tex,
    svg_data_url_size,
};
use super::model::{
    EraserMode, FontKind, NibKind, PAGE_HEIGHT, PaperStyle, PointF, RectF, SHEET_WIDTH, SceneFile,
    ShapeKind, SheetElement, SheetScene, StabilizerLevel, StrokeStyle, ToolKind, UndoHistory,
    element_bounds, element_scene_points, hit_test_element, lasso_capture_strokes, parse_hex_color,
    resize_element, segment_touches_element, split_freedraw_element,
};
use super::ocr::{
    OcrBackendState, OcrClient, OcrWorkerEvent, dominant_stroke_color,
    estimate_handwritten_font_size,
};
use super::pdf_drawer::{
    NotePdfRef, PdfDrawerState, PdfWorkReq, PdfWorkRes, decode_note_pdf, parse_pdf_bytes,
    start_pdf_worker,
};
use super::tablet::{StylusAction, StylusBindings, TabletMonitor, TabletSample};
use crate::{Colors, pdf_viewer::PagePalette, store};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{prelude::*, *};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const APP_FONT_SANS: &str = "Inter Display";

pub enum SheetEvent {
    Activity,
    Checkpoint {
        title: String,
        files: Vec<store::Attachment>,
        preview: Option<Arc<Image>>,
    },
    Close {
        title: String,
        files: Option<Vec<store::Attachment>>,
        preview: Option<Arc<Image>>,
        lock: bool,
    },
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DockMenu {
    Pen,
    Eraser,
    Shapes,
    Add,
    Stylus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HandlePos {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

#[derive(Clone, Copy)]
pub struct ViewportTransform {
    pub stage_bounds: Bounds<Pixels>,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub zoom: f32,
}

impl ViewportTransform {
    pub fn paper_origin_x(&self) -> f32 {
        let stage_w = f32::from(self.stage_bounds.size.width).max(320.0);
        let paper_w = SHEET_WIDTH * self.zoom;
        let base_left = f32::from(self.stage_bounds.origin.x);
        if paper_w <= stage_w {
            base_left + (stage_w - paper_w) * 0.5
        } else {
            base_left + self.scroll_x * self.zoom
        }
    }

    pub fn paper_origin_y(&self) -> f32 {
        f32::from(self.stage_bounds.origin.y) + 14.0 + self.scroll_y * self.zoom
    }

    pub fn scene_to_window(&self, pt: PointF) -> Point<Pixels> {
        point(
            px(self.paper_origin_x() + pt.x * self.zoom),
            px(self.paper_origin_y() + pt.y * self.zoom),
        )
    }

    pub fn window_to_scene(&self, pt: Point<Pixels>) -> PointF {
        PointF::new(
            (f32::from(pt.x) - self.paper_origin_x()) / self.zoom.max(0.1),
            (f32::from(pt.y) - self.paper_origin_y()) / self.zoom.max(0.1),
        )
    }

    pub fn scene_rect_to_stage(&self, r: RectF) -> Bounds<Pixels> {
        let ox = self.paper_origin_x() - f32::from(self.stage_bounds.origin.x);
        let oy = self.paper_origin_y() - f32::from(self.stage_bounds.origin.y);
        Bounds::new(
            point(px(ox + r.left * self.zoom), px(oy + r.top * self.zoom)),
            size(px(r.width() * self.zoom), px(r.height() * self.zoom)),
        )
    }

    fn paper_clip(&self) -> Bounds<Pixels> {
        let paper_x = px(self.paper_origin_x());
        self.stage_bounds.intersect(&Bounds::new(
            point(paper_x, self.stage_bounds.top()),
            size(px(SHEET_WIDTH * self.zoom), self.stage_bounds.size.height),
        ))
    }
}

pub enum DragInteraction {
    Pan {
        start_win: Point<Pixels>,
        start_sx: f32,
        start_sy: f32,
    },
    DrawStroke {
        samples: Vec<InkSample>,
        raw_last: InkSample,
        nib: NibKind,
        color: String,
        width: f32,
        opacity: f32,
        snapped: bool,
        has_hw_pressure: bool,
        hold_seq: u64,
        last_move: Instant,
        last_hold_arm: Instant,
    },
    Lasso {
        points: Vec<PointF>,
        captured: Vec<String>,
    },
    Erase {
        scene_pts: Vec<PointF>,
        hit_ids: HashSet<String>,
        mode: EraserMode,
        radius_px: f32,
    },
    DrawShape {
        kind: ShapeKind,
        start: PointF,
        current: PointF,
        shift: bool,
    },
    Marquee {
        start: PointF,
        current: PointF,
        additive: bool,
    },
    MoveSelected {
        start_scene: PointF,
        originals: Vec<(String, f32, f32)>,
        snap_x: Option<f32>,
        snap_y: Option<f32>,
    },
    ResizeSelected {
        handle: HandlePos,
        orig_bounds: RectF,
        cur_bounds: RectF,
        originals: Vec<(String, SheetElement)>,
    },
    DragMarkerPin {
        id: String,
        start_y_win: f32,
        start_marker_y: f64,
        moved: bool,
    },
}

pub struct InlineMathDraft {
    pub element_id: Option<String>,
    pub x: f32,
    pub y: f32,
    pub input: Entity<InputState>,
    pub error: Option<String>,
    pub show_tips: bool,
    pub busy: bool,
    pub defs: Vec<String>,
}

pub struct InlineTextDraft {
    pub element_id: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub font_size: f32,
    pub font_family: u8,
    pub color: String,
    pub input: Entity<TextareaState>,
}

pub struct QuickJumpState {
    pub open: bool,
    pub input: Entity<InputState>,
    pub cursor: usize,
}

pub struct OcrToast {
    pub label: String,
    pub summary: String,
    pub is_error: bool,
    pub created: Instant,
}

pub struct ActiveOcrScan {
    pub job_id: String,
    pub stroke_ids: Vec<String>,
    pub bounds: RectF,
    pub started: Instant,
    pub color: String,
    pub pending: Option<(String, Vec<String>)>,
}

const OCR_REVEAL_DURATION: Duration = Duration::from_millis(340);

struct OcrReveal {
    started: Option<Instant>,
    bounds: RectF,
    strokes: Vec<SheetElement>,
    result_ids: HashSet<String>,
}

pub struct CanvasEditor {
    colors: Colors,
    pub focus_handle: FocusHandle,
    pub read_only: bool,
    pub byte_limit: usize,
    pub scene: SheetScene,
    pub title_input: Entity<InputState>,
    pub history: UndoHistory,
    pub dirty: bool,
    pub saving: bool,

    // Viewport
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub zoom: f32,
    pub user_zoomed: bool,
    pub last_stage_bounds: Bounds<Pixels>,
    pub space_held: bool,

    // Tools & Ink options
    pub tool: ToolKind,
    pub last_shape: ShapeKind,
    pub dock_menu: Option<DockMenu>,
    pub stylus_bindings: StylusBindings,
    pub stylus_detected: Option<bool>,
    stylus_drag_button: Option<MouseButton>,
    pub nib: NibKind,
    pub pen_color: String,
    pub pen_width: f32,
    pub highlight_color: String,
    pub shape_fill: String,
    pub shape_style: StrokeStyle,
    pub stabilizer: StabilizerLevel,
    pub hold_snap: bool,
    pub eraser_mode: EraserMode,
    pub eraser_size: f32,
    pub eraser_ink_only: bool,

    // Pointer & Selection
    pub interaction: Option<DragInteraction>,
    pub hover_scene: Option<PointF>,
    hover_tablet: TabletSample,
    pub selected_ids: HashSet<String>,
    pub clipboard_elements: Vec<(SheetElement, Option<SceneFile>)>,

    // Inline editors
    pub inline_math: Option<InlineMathDraft>,
    pub inline_text: Option<InlineTextDraft>,

    // TOC Markers
    pub marker_tree: MarkerTree,
    pub toc_open: bool,
    pub collapsed_markers: HashSet<String>,
    pub toc_filter: Entity<InputState>,
    pub editing_marker_id: Option<String>,
    pub marker_rename_input: Entity<InputState>,
    pub flash_marker: Option<(String, Instant)>,
    pub quick_jump: QuickJumpState,

    // PDF Drawer
    pub pdf: PdfDrawerState,
    pub pdf_tx: mpsc::Sender<PdfWorkReq>,
    pub pdf_page_input: Entity<InputState>,

    // OCR
    pub ocr: OcrClient,
    pub ocr_state: OcrBackendState,
    pub ocr_seq: u64,
    pub active_scan: Option<ActiveOcrScan>,
    ocr_reveal: Option<OcrReveal>,
    pub ocr_toast: Option<OcrToast>,

    // Caches & Async
    image_cache: SheetImages,
    pub page_jpeg_cache: HashMap<u32, (u64, Vec<u8>)>,
    pub math_debounce_seq: u64,
    pub last_saved_sig: u64,
    pub status_banner: Option<(String, Instant)>,
    pub hold_snap_seq: u64,
    pub stroke_epoch: Instant,
}

impl EventEmitter<SheetEvent> for CanvasEditor {}

impl Focusable for CanvasEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[derive(Default)]
struct SheetImages(HashMap<String, Option<Arc<RenderImage>>>);

fn stored_math(el: &SheetElement) -> Option<(&str, MathEvalResult)> {
    let custom = el.custom_data.as_ref()?;
    let source = custom
        .get("renderedSource")
        .and_then(|v| v.as_str())
        .or_else(|| el.formula());
    if let Some(source) = source
        && let Some(signature) = custom.get("signature").and_then(|v| v.as_str())
        && let Ok(value) = serde_json::from_str(signature)
    {
        return Some((source, value));
    }
    let latex = custom.get("ocr")?.get("sourceLatex")?.as_str()?;
    el.formula().is_none().then_some((
        latex,
        MathEvalResult {
            input_latex: Some(latex.to_owned()),
            is_definition: Some(true),
            ..Default::default()
        },
    ))
}

impl SheetImages {
    fn prepare(&mut self, scene: &SheetScene, colors: Colors) {
        let palette = PagePalette::new(colors);
        for element in scene.elements.iter().filter(|el| !el.is_deleted) {
            let Some(id) = &element.file_id else { continue };
            if !self.0.contains_key(id)
                && let Some(file) = scene.files.get(id)
            {
                let math = stored_math(element).and_then(|(source, value)| {
                    let (svg, _, _) = build_formula_card_svg(source, &value, colors);
                    rasterize_svg_to_render_image(svg.as_bytes(), 3.5)
                });
                let pdf = element
                    .custom_data
                    .as_ref()
                    .and_then(|data| data.get("pdfCrop"))
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                let image = math.or_else(|| {
                    decode_data_url_to_render_image(&file.data_url, pdf.then_some(palette))
                });
                self.0.insert(id.clone(), image.map(|(image, _, _)| image));
            }
        }
    }
}

pub(super) struct PreparedSheet {
    scene: SheetScene,
    marker_tree: MarkerTree,
    image_cache: SheetImages,
    signature: u64,
    colors: Colors,
}

impl PreparedSheet {
    pub fn from_attachment(title: &str, data: Option<&str>, colors: Colors) -> Self {
        let mut scene: SheetScene = data
            .and_then(|data| STANDARD.decode(data.as_bytes()).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        scene.elements.retain(|element| !element.is_deleted);
        let marker_tree = build_marker_tree(&scene.markers);
        let signature = scene_signature(title, &scene);
        for el in &mut scene.elements {
            if el
                .custom_data
                .as_ref()
                .and_then(|c| c.get("renderVersion"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                >= u64::from(MATH_RENDER_VERSION)
            {
                continue;
            }
            if let Some((source, value)) = stored_math(el) {
                let (data_url, width, height) = formula_card_data_url(source, &value);
                let custom = el.custom_data.as_mut().expect("stored math has metadata");
                let scale = custom
                    .get("cardScale")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                let (scale_x, scale_y) = el
                    .file_id
                    .as_ref()
                    .and_then(|id| scene.files.get(id))
                    .and_then(|file| svg_data_url_size(&file.data_url))
                    .map_or((scale, scale), |(old_width, old_height)| {
                        (el.width / old_width, el.height / old_height)
                    });
                custom["renderVersion"] = json!(MATH_RENDER_VERSION);
                el.width = (width * scale_x).round().max(1.0);
                el.height = (height * scale_y).round().max(1.0);
                let file_id = Uuid::new_v4().simple().to_string();
                scene.files.insert(
                    file_id.clone(),
                    SceneFile {
                        id: file_id.clone(),
                        data_url,
                        mime_type: "image/svg+xml".into(),
                        created: now_millis(),
                    },
                );
                el.file_id = Some(file_id);
                el.version += 1;
            }
        }
        let mut image_cache = SheetImages::default();
        image_cache.prepare(&scene, colors);
        Self {
            scene,
            marker_tree,
            image_cache,
            signature,
            colors,
        }
    }
}

fn scene_signature(title: &str, scene: &SheetScene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    title.hash(&mut h);
    format!("{:?}", scene.paper).hash(&mut h);
    scene.markers.len().hash(&mut h);
    for m in &scene.markers {
        m.id.hash(&mut h);
        m.title.hash(&mut h);
        m.parent_id.hash(&mut h);
        m.order.hash(&mut h);
        m.y.to_bits().hash(&mut h);
        m.color.hash(&mut h);
        m.done.hash(&mut h);
    }
    for el in &scene.elements {
        if el.is_deleted {
            continue;
        }
        el.id.hash(&mut h);
        el.version.hash(&mut h);
        el.x.to_bits().hash(&mut h);
        el.y.to_bits().hash(&mut h);
        el.width.to_bits().hash(&mut h);
        el.height.to_bits().hash(&mut h);
        el.text.hash(&mut h);
        el.stroke_color.hash(&mut h);
        el.background_color.hash(&mut h);
        el.font_family.hash(&mut h);
        el.file_id.hash(&mut h);
    }
    h.finish()
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl CanvasEditor {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        title: String,
        prepared: PreparedSheet,
        byte_limit: usize,
        read_only: bool,
        note_pdfs: Vec<NotePdfRef>,
        focus_marker_id: Option<String>,
        focus_y: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let PreparedSheet {
            scene,
            marker_tree,
            image_cache,
            signature,
            colors,
        } = prepared;
        let start_y = focus_marker_id
            .as_deref()
            .and_then(|id| marker_tree.by_id.get(id))
            .map(|n| n.marker.y)
            .or(focus_y)
            .unwrap_or(0.0);
        let initial_scroll_y = if start_y > 0.0 {
            -((start_y as f32 - 52.0).max(0.0))
        } else {
            0.0
        };
        let toc_open = !scene.markers.is_empty() || focus_marker_id.is_some();

        let title_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Nazwa kartki")
                .default_value(title.clone())
        });
        cx.subscribe_in(&title_input, window, |s, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                s.dirty = true;
                cx.emit(SheetEvent::Activity);
                cx.notify();
            }
        })
        .detach();

        let toc_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filtruj…"));
        cx.subscribe_in(&toc_filter, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let marker_rename_input = cx.new(|cx| InputState::new(window, cx));
        let quick_jump_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Szukaj znacznika, wzoru lub tekstu…")
        });
        cx.subscribe_in(&quick_jump_input, window, |s, _, ev: &InputEvent, _, cx| {
            if s.quick_jump.open && matches!(ev, InputEvent::Change) {
                s.quick_jump.cursor = 0;
                cx.notify();
            }
        })
        .detach();

        let pdf_page_input = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let (pdf_tx, pdf_rx) = start_pdf_worker();

        cx.spawn_in(window, async move |this, cx| {
            while let Ok(res) = pdf_rx.recv().await {
                if this
                    .update_in(cx, |s, _, cx| s.handle_pdf_result(res, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        // 5-second background auto-checkpoint timer
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let keep = this
                    .update_in(cx, |s, _, cx| {
                        s.maybe_checkpoint(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let flash_marker = focus_marker_id.map(|id| (id, Instant::now()));

        let mut this = Self {
            colors,
            focus_handle,
            read_only,
            byte_limit: byte_limit.max(64 * 1024),
            scene,
            title_input,
            history: UndoHistory::default(),
            dirty: false,
            saving: false,
            scroll_x: 0.0,
            scroll_y: initial_scroll_y,
            zoom: 1.0,
            user_zoomed: false,
            last_stage_bounds: Bounds::new(point(px(0.0), px(46.0)), size(px(1100.0), px(730.0))),
            space_held: false,
            tool: if read_only {
                ToolKind::Hand
            } else {
                ToolKind::Pen
            },
            last_shape: ShapeKind::Rectangle,
            dock_menu: None,
            stylus_bindings: StylusBindings::load(),
            stylus_detected: None,
            stylus_drag_button: None,
            nib: NibKind::Pen,
            pen_color: "#262423".into(),
            pen_width: 2.0,
            highlight_color: "#b4bff5".into(),
            shape_fill: "transparent".into(),
            shape_style: StrokeStyle::Solid,
            stabilizer: StabilizerLevel::Light,
            hold_snap: true,
            eraser_mode: EraserMode::WholeStroke,
            eraser_size: 18.0,
            eraser_ink_only: true,
            interaction: None,
            hover_scene: None,
            hover_tablet: TabletSample::default(),
            selected_ids: HashSet::new(),
            clipboard_elements: Vec::new(),
            inline_math: None,
            inline_text: None,
            marker_tree,
            toc_open,
            collapsed_markers: HashSet::new(),
            toc_filter,
            editing_marker_id: None,
            marker_rename_input,
            flash_marker,
            quick_jump: QuickJumpState {
                open: false,
                input: quick_jump_input,
                cursor: 0,
            },
            pdf: PdfDrawerState::new(note_pdfs, PagePalette::new(colors)),
            pdf_tx,
            pdf_page_input,
            ocr: OcrClient::new(),
            ocr_state: OcrBackendState::default(),
            ocr_seq: 0,
            active_scan: None,
            ocr_reveal: None,
            ocr_toast: None,
            image_cache,
            page_jpeg_cache: HashMap::new(),
            math_debounce_seq: 0,
            last_saved_sig: signature,
            status_banner: None,
            hold_snap_seq: 0,
            stroke_epoch: Instant::now(),
        };
        let _ = TabletMonitor::global();
        cx.observe_global::<Colors>(|_, cx| cx.notify()).detach();
        if !this.read_only
            && this.scene.elements.iter().any(|el| {
                !el.is_deleted
                    && el.formula().is_some()
                    && el
                        .custom_data
                        .as_ref()
                        .and_then(|c| c.get("renderVersion"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        < u64::from(MATH_RENDER_VERSION)
            })
        {
            this.schedule_math_recalc(cx);
        }
        this
    }

    pub fn bind_stylus_button(
        &mut self,
        secondary: bool,
        action: StylusAction,
        cx: &mut Context<Self>,
    ) {
        let mut bindings = self.stylus_bindings;
        if secondary {
            bindings.secondary = action;
        } else {
            bindings.primary = action;
        }
        match bindings.save() {
            Ok(()) => self.stylus_bindings = bindings,
            Err(error) => self.set_notice(format!("Nie zapisano ustawień rysika. {error}"), cx),
        }
        cx.notify();
    }

    fn stylus_tool(&self, sample: TabletSample) -> Option<ToolKind> {
        if sample.is_eraser {
            Some(ToolKind::Eraser)
        } else {
            self.stylus_bindings
                .action(sample)
                .and_then(StylusAction::tool)
        }
    }

    fn stroke_time_ms(&self) -> f64 {
        self.stroke_epoch.elapsed().as_secs_f64() * 1000.0
    }

    pub fn viewport(&self) -> ViewportTransform {
        ViewportTransform {
            stage_bounds: self.last_stage_bounds,
            scroll_x: self.scroll_x,
            scroll_y: self.scroll_y,
            zoom: self.zoom,
        }
    }

    pub fn active_title(&self, cx: &App) -> String {
        let raw = self.title_input.read(cx).value();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            "Kartka".into()
        } else {
            trimmed.to_owned()
        }
    }

    pub fn active_marker_id(&self) -> Option<String> {
        find_active_marker_id(&self.scene.markers, self.scroll_y)
    }

    pub fn rebuild_marker_tree(&mut self) {
        self.marker_tree = build_marker_tree(&self.scene.markers);
    }

    pub fn push_history(&mut self) {
        self.history
            .push(&self.scene.elements, &self.scene.markers, self.scene.paper);
        self.dirty = true;
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(snap) =
            self.history
                .undo(&self.scene.elements, &self.scene.markers, self.scene.paper)
        {
            self.ocr_reveal = None;
            self.scene.elements = snap.elements;
            self.scene.markers = snap.markers;
            self.scene.paper = snap.paper;
            self.selected_ids.clear();
            self.rebuild_marker_tree();
            self.dirty = true;
            self.schedule_math_recalc(cx);
            cx.notify();
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(snap) =
            self.history
                .redo(&self.scene.elements, &self.scene.markers, self.scene.paper)
        {
            self.scene.elements = snap.elements;
            self.scene.markers = snap.markers;
            self.scene.paper = snap.paper;
            self.selected_ids.clear();
            self.rebuild_marker_tree();
            self.dirty = true;
            self.schedule_math_recalc(cx);
            cx.notify();
        }
    }

    pub fn set_notice(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.status_banner = Some((msg.into(), Instant::now()));
        cx.notify();
    }

    pub fn clamp_viewport(&mut self) {
        let stage_w = f32::from(self.last_stage_bounds.size.width).max(320.0);
        let min_zoom = (stage_w / SHEET_WIDTH).min(1.0).max(0.25);
        if !self.user_zoomed {
            self.zoom = min_zoom;
        } else {
            self.zoom = self.zoom.clamp(min_zoom, 3.0);
        }
        let max_left = (SHEET_WIDTH - stage_w / self.zoom).max(0.0);
        self.scroll_x = self.scroll_x.clamp(-max_left, 0.0);
        self.scroll_y = self.scroll_y.min(0.0);
    }

    pub fn zoom_around(
        &mut self,
        next_zoom: f32,
        anchor_window: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        self.user_zoomed = true;
        let stage_w = f32::from(self.last_stage_bounds.size.width).max(320.0);
        let min_zoom = (stage_w / SHEET_WIDTH).min(1.0).max(0.25);
        let clamped_z = next_zoom.clamp(min_zoom, 3.0);

        if let Some(win_pt) = anchor_window {
            let before_scene = self.viewport().window_to_scene(win_pt);
            self.zoom = clamped_z;
            self.clamp_viewport();
            let after_win = self.viewport().scene_to_window(before_scene);
            let dx = (f32::from(win_pt.x) - f32::from(after_win.x)) / self.zoom;
            let dy = (f32::from(win_pt.y) - f32::from(after_win.y)) / self.zoom;
            self.scroll_x += dx;
            self.scroll_y += dy;
        } else {
            self.zoom = clamped_z;
        }
        self.clamp_viewport();
        cx.notify();
    }

    pub fn reset_fit_zoom(&mut self, cx: &mut Context<Self>) {
        self.user_zoomed = false;
        self.scroll_x = 0.0;
        self.clamp_viewport();
        cx.notify();
    }

    pub fn scroll_to_scene_y(&mut self, scene_y: f64, cx: &mut Context<Self>) {
        self.scroll_y = -((scene_y as f32 - 52.0).max(0.0));
        self.clamp_viewport();
        cx.notify();
    }

    pub fn selection_bounds(&self) -> Option<RectF> {
        let mut acc: Option<RectF> = None;
        for el in &self.scene.elements {
            if !el.is_deleted && self.selected_ids.contains(&el.id) {
                let b = element_bounds(el);
                acc = Some(match acc {
                    Some(a) => a.union(b),
                    None => b,
                });
            }
        }
        acc
    }

    pub fn active_ink_color(&self) -> &str {
        if self.nib == NibKind::Highlighter {
            &self.highlight_color
        } else {
            &self.pen_color
        }
    }

    pub fn active_ink_width(&self) -> f32 {
        if self.nib == NibKind::Highlighter {
            11.0
        } else {
            self.pen_width
        }
    }

    pub fn active_ink_opacity(&self) -> f32 {
        if self.nib == NibKind::Highlighter {
            34.0
        } else {
            100.0
        }
    }

    pub fn select_tool(&mut self, tool: ToolKind, w: &mut Window, cx: &mut Context<Self>) {
        self.commit_inline_math(false, w, cx);
        self.commit_inline_text(w, cx);
        self.dock_menu = None;
        if let ToolKind::Shape(sk) = tool {
            self.last_shape = sk;
        }
        if tool == ToolKind::MagicLasso && !self.read_only {
            self.ensure_ocr_ready(w, cx);
        }
        self.tool = tool;
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Markers / TOC actions
    // -----------------------------------------------------------------------

    pub fn jump_to_marker(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(m) = self.scene.markers.iter().find(|m| m.id == id).cloned() else {
            return;
        };
        for anc in ancestor_ids(&self.scene.markers, id) {
            self.collapsed_markers.remove(&anc);
        }
        self.scroll_to_scene_y(m.y, cx);
        self.flash_marker = Some((id.to_owned(), Instant::now()));
        cx.notify();
    }

    pub fn add_marker_at(
        &mut self,
        parent_id: Option<&str>,
        suggested_title: &str,
        coords: Option<PointF>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Marker> {
        if self.read_only {
            return None;
        }
        self.push_history();
        let y = coords
            .map(|c| f64::from(c.y.max(0.0)))
            .unwrap_or_else(|| f64::from((-self.scroll_y + 64.0).max(24.0)));
        let x = coords.map_or(24.0, |c| f64::from(c.x.max(12.0)));
        let title = if suggested_title.trim().is_empty() {
            if let Some(pid) = parent_id {
                let count = self
                    .scene
                    .markers
                    .iter()
                    .filter(|m| m.parent_id.as_deref() == Some(pid))
                    .count();
                format!("Zadanie {}", count + 1)
            } else {
                let count = self
                    .scene
                    .markers
                    .iter()
                    .filter(|m| m.parent_id.is_none())
                    .count();
                format!("Dział {}", count + 1)
            }
        } else {
            suggested_title.trim().to_owned()
        };
        let color = if parent_id.is_some() {
            None
        } else {
            Some(MARKER_COLORS[self.scene.markers.len() % MARKER_COLORS.len()].0)
        };
        let (marker, next) = create_marker(&self.scene.markers, &title, parent_id, y, x, color);
        self.scene.markers = next;
        self.rebuild_marker_tree();
        self.toc_open = true;
        if let Some(pid) = parent_id {
            self.collapsed_markers.remove(pid);
        }
        self.begin_rename_marker(&marker.id, w, cx);
        self.flash_marker = Some((marker.id.clone(), Instant::now()));
        if self.tool == ToolKind::Pin {
            self.tool = ToolKind::Pen;
        }
        self.schedule_math_recalc(cx);
        cx.notify();
        Some(marker)
    }

    pub fn begin_rename_marker(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let Some(m) = self.scene.markers.iter().find(|m| m.id == id) else {
            return;
        };
        let cur = m.title.clone();
        self.editing_marker_id = Some(id.to_owned());
        self.marker_rename_input.update(cx, |inp, cx| {
            inp.set_value(cur.clone(), w, cx);
            inp.focus(w, cx);
            inp.set_selected_range(0..cur.len(), cx);
        });
        cx.notify();
    }

    pub fn commit_rename_marker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_marker_id.take() else {
            return;
        };
        let next_title = self.marker_rename_input.read(cx).value().trim().to_owned();
        if !next_title.is_empty() {
            self.scene.markers = update_marker(&self.scene.markers, &id, |m| {
                m.title = next_title;
            });
            self.dirty = true;
            self.rebuild_marker_tree();
        }
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    pub fn toggle_marker_done(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_history();
        self.scene.markers = update_marker(&self.scene.markers, id, |m| m.done = !m.done);
        self.rebuild_marker_tree();
        cx.notify();
    }

    pub fn cycle_marker_col(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_history();
        self.scene.markers = cycle_marker_color(&self.scene.markers, id);
        self.rebuild_marker_tree();
        cx.notify();
    }

    pub fn indent_marker_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_history();
        self.scene.markers = indent_marker(&self.scene.markers, id);
        self.rebuild_marker_tree();
        cx.notify();
    }

    pub fn outdent_marker_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_history();
        self.scene.markers = outdent_marker(&self.scene.markers, id);
        self.rebuild_marker_tree();
        cx.notify();
    }

    pub fn remove_marker_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_history();
        self.scene.markers = delete_marker(&self.scene.markers, id, true);
        if self.editing_marker_id.as_deref() == Some(id) {
            self.editing_marker_id = None;
        }
        self.rebuild_marker_tree();
        self.schedule_math_recalc(cx);
        cx.notify();
    }
    // -----------------------------------------------------------------------
    // Inline Text Editor on Canvas
    // -----------------------------------------------------------------------

    pub fn open_inline_text(
        &mut self,
        target_id: Option<String>,
        pos: PointF,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.commit_inline_math(false, w, cx);
        self.commit_inline_text(w, cx);

        let existing = target_id
            .as_deref()
            .and_then(|id| {
                self.scene
                    .elements
                    .iter()
                    .find(|e| !e.is_deleted && e.id == id)
            })
            .cloned();

        let x = existing
            .as_ref()
            .map_or(pos.x, |e| e.x)
            .clamp(20.0, SHEET_WIDTH - 120.0);
        let y = existing.as_ref().map_or(pos.y, |e| e.y).max(16.0);
        let font_size = existing.as_ref().map_or(21.0, |e| e.font_size);
        let font_family = existing.as_ref().map_or(2, |e| e.font_family);
        let color = existing
            .as_ref()
            .map_or_else(|| self.pen_color.clone(), |e| e.stroke_color.clone());
        let width = existing
            .as_ref()
            .map_or(300.0, |e| e.width.max(200.0))
            .min(SHEET_WIDTH - x - 20.0);
        let initial = existing
            .as_ref()
            .map_or_else(String::new, |e| e.text.clone());

        let inp = cx.new(|cx| {
            TextareaState::new(w, cx)
                .auto_grow(1, 14)
                .placeholder("Wpisz tekst…")
                .default_value(initial.clone())
        });
        inp.update(cx, |s, cx| {
            s.focus(w, cx);
        });

        self.inline_text = Some(InlineTextDraft {
            element_id: existing.map(|e| e.id),
            x,
            y,
            width: width.max(180.0),
            font_size,
            font_family,
            color,
            input: inp,
        });
        self.selected_ids.clear();
        cx.notify();
    }

    pub fn commit_inline_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.inline_text.take() else {
            return;
        };
        let raw = draft.input.read(cx).value().to_string();
        let trimmed = raw.trim_end();
        if trimmed.trim().is_empty() {
            if let Some(id) = draft.element_id {
                self.push_history();
                self.scene.elements.retain(|e| e.id != id);
            }
            self.focus_handle.focus(w, cx);
            cx.notify();
            return;
        }
        let (est_w, est_h) = measure_text_block(trimmed, draft.font_size, draft.font_family);
        self.push_history();
        if let Some(id) = draft.element_id
            && let Some(el) = self.scene.elements.iter_mut().find(|e| e.id == id)
        {
            el.text = trimmed.to_owned();
            el.width = est_w;
            el.height = est_h;
            el.version += 1;
            self.selected_ids = HashSet::from([id]);
        } else {
            let mut el = SheetElement::base("text", draft.x, draft.y);
            el.text = trimmed.to_owned();
            el.font_size = draft.font_size;
            el.font_family = draft.font_family;
            el.stroke_color = draft.color;
            el.width = est_w;
            el.height = est_h;
            self.selected_ids = HashSet::from([el.id.clone()]);
            self.scene.elements.push(el);
        }
        self.tool = ToolKind::Select;
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    pub fn cancel_inline_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.inline_text = None;
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Inline Math Editor & Reactive SymPy Recalculation
    // -----------------------------------------------------------------------

    fn next_natural_math_spot(&self) -> PointF {
        let view_top = (-self.scroll_y).max(0.0);
        let stage_h = f32::from(self.last_stage_bounds.size.height).max(400.0) / self.zoom;
        let view_bot = view_top + stage_h;
        let mut lowest: Option<RectF> = None;
        for el in &self.scene.elements {
            if !el.is_deleted && el.formula().is_some() {
                let b = element_bounds(el);
                if b.bottom >= view_top && b.top <= view_bot {
                    if lowest.is_none_or(|l| b.bottom > l.bottom) {
                        lowest = Some(b);
                    }
                }
            }
        }
        if let Some(b) = lowest {
            PointF::new(b.left, b.bottom + 14.0)
        } else {
            PointF::new(52.0, (view_top + 64.0).max(40.0))
        }
    }

    pub fn scope_marker_for_y(&self, y: f32) -> Option<(String, String)> {
        let m = marker_for_y(&self.scene.markers, y)?;
        let color = self
            .marker_tree
            .by_id
            .get(&m.id)
            .map(|n| n.effective_color.clone())
            .or_else(|| m.color.clone())
            .unwrap_or_else(|| MARKER_COLORS[0].0.to_owned());
        Some((m.title.clone(), color))
    }

    pub fn extract_definitions_above(&self, exclude_id: Option<&str>, above_y: f32) -> Vec<String> {
        extract_definitions_in_scope(
            &self.scene.elements,
            &self.scene.markers,
            exclude_id,
            above_y,
        )
    }

    pub fn open_inline_math(
        &mut self,
        target: Option<SheetElement>,
        coords: Option<PointF>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.commit_inline_text(w, cx);
        let mut el = target.filter(|e| e.formula().is_some());
        if el.is_none() && coords.is_none() && self.selected_ids.len() == 1 {
            let sid = self.selected_ids.iter().next().unwrap();
            el = self
                .scene
                .elements
                .iter()
                .find(|e| !e.is_deleted && &e.id == sid && e.formula().is_some())
                .cloned();
        }
        let pos = el
            .as_ref()
            .map(|e| PointF::new(e.x, e.y))
            .or(coords)
            .unwrap_or_else(|| self.next_natural_math_spot());
        let x = pos.x.clamp(20.0, SHEET_WIDTH - 140.0);
        let y = pos.y.max(20.0);
        let initial_src = el
            .as_ref()
            .and_then(|e| e.formula())
            .unwrap_or("")
            .to_owned();
        let defs = self.extract_definitions_above(el.as_ref().map(|e| e.id.as_str()), y);
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("R = 4 kOhm  ·  x^2 - 4 = 0  ·  12V / 4kOhm  ·  int_0^3 x^2 dx")
                .default_value(initial_src.clone())
        });
        input.update(cx, |s, cx| {
            s.focus(w, cx);
            s.set_selected_range(initial_src.len()..initial_src.len(), cx);
        });
        self.inline_math = Some(InlineMathDraft {
            element_id: el.map(|e| e.id),
            x,
            y,
            input,
            error: None,
            show_tips: false,
            busy: false,
            defs,
        });
        self.tool = ToolKind::Math;
        cx.notify();
    }

    pub fn close_inline_math(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.inline_math = None;
        if self.tool == ToolKind::Math {
            self.tool = ToolKind::Pen;
        }
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    pub fn commit_inline_math(
        &mut self,
        continue_below: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.inline_math.as_mut() else {
            return;
        };
        if draft.busy {
            return;
        }
        let source = draft.input.read(cx).value().trim().to_owned();
        if source.is_empty() {
            if let Some(id) = draft.element_id.clone() {
                self.push_history();
                self.scene.elements.retain(|e| e.id != id);
                self.schedule_math_recalc(cx);
            }
            self.close_inline_math(w, cx);
            return;
        }
        draft.busy = true;
        draft.error = None;
        let edit_id = draft.element_id.clone();
        let x = draft.x;
        let y = draft.y;

        let (formulas, target_idx) = scope_filtered_formulas_at(
            &self.scene.elements,
            &self.scene.markers,
            edit_id.as_deref(),
            x,
            y,
            &source,
        );
        cx.notify();

        cx.spawn_in(w, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { run_math_engine_scoped(&[formulas]) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if let Some(d) = s.inline_math.as_mut() {
                    d.busy = false;
                }
                match res {
                    Err(e) => {
                        if let Some(d) = s.inline_math.as_mut() {
                            d.error = Some(e.to_string());
                            d.input.update(cx, |inp, cx| inp.focus(w, cx));
                        }
                    }
                    Ok(mut scopes) => {
                        let values = scopes.pop().unwrap_or_default();
                        if let Some(val) = values.get(target_idx) {
                            if let Some(err) = val.error.as_deref().filter(|m| !m.is_empty()) {
                                if let Some(d) = s.inline_math.as_mut() {
                                    d.error = Some(err.to_owned());
                                    d.input.update(cx, |inp, cx| inp.focus(w, cx));
                                }
                                cx.notify();
                                return;
                            }
                            let placed_rect =
                                s.upsert_math_element(edit_id, x, y, &source, val, 1.0);
                            s.schedule_math_recalc(cx);
                            if continue_below {
                                let next_y = placed_rect.bottom + 14.0;
                                let defs = s.extract_definitions_above(None, next_y);
                                let next_inp = cx.new(|cx| {
                                    InputState::new(w, cx).placeholder("Kolejne obliczenie…")
                                });
                                next_inp.update(cx, |inp, cx| inp.focus(w, cx));
                                s.inline_math = Some(InlineMathDraft {
                                    element_id: None,
                                    x: placed_rect.left,
                                    y: next_y,
                                    input: next_inp,
                                    error: None,
                                    show_tips: false,
                                    busy: false,
                                    defs,
                                });
                            } else {
                                s.inline_math = None;
                                s.tool = ToolKind::Select;
                                s.focus_handle.focus(w, cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn upsert_math_element(
        &mut self,
        edit_id: Option<String>,
        x: f32,
        y: f32,
        source: &str,
        val: &MathEvalResult,
        scale_factor: f32,
    ) -> RectF {
        self.push_history();
        let existing_scale = edit_id
            .as_deref()
            .and_then(|eid| self.scene.elements.iter().find(|e| e.id == eid))
            .and_then(|el| el.custom_data.as_ref())
            .and_then(|c| c.get("cardScale"))
            .and_then(|v| v.as_f64())
            .map(|v| (v as f32).clamp(0.75, 2.5));
        let eff_scale = existing_scale.unwrap_or(scale_factor).clamp(0.75, 2.5);
        let (data_url, raw_w, raw_h) = formula_card_data_url(source, val);
        let w = (raw_w * eff_scale).round();
        let h = (raw_h * eff_scale).round();
        let file_id = Uuid::new_v4().simple().to_string();
        self.scene.files.insert(
            file_id.clone(),
            SceneFile {
                id: file_id.clone(),
                data_url: data_url.clone(),
                mime_type: "image/svg+xml".into(),
                created: now_millis(),
            },
        );
        self.image_cache.0.remove(&file_id);
        let sig = serde_json::to_string(val).unwrap_or_default();
        let mut custom = json!({
            "formula": source,
            "renderedSource": source,
            "renderVersion": MATH_RENDER_VERSION,
            "signature": sig,
        });
        if (eff_scale - 1.0).abs() > 0.01 {
            custom["cardScale"] = json!(eff_scale);
        }

        let target_id = if let Some(eid) = edit_id
            && let Some(el) = self.scene.elements.iter_mut().find(|e| e.id == eid)
        {
            if let Some(ocr_meta) = el.custom_data.as_ref().and_then(|c| c.get("ocr")).cloned() {
                custom["ocr"] = ocr_meta;
            }
            el.width = w;
            el.height = h;
            el.file_id = Some(file_id);
            el.custom_data = Some(custom);
            el.version += 1;
            eid
        } else {
            let mut el = SheetElement::base("image", x, y);
            el.width = w;
            el.height = h;
            el.file_id = Some(file_id);
            el.custom_data = Some(custom);
            let id = el.id.clone();
            self.scene.elements.push(el);
            id
        };
        self.selected_ids = HashSet::from([target_id]);
        RectF::from_xywh(x, y, w, h)
    }

    pub fn schedule_math_recalc(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.math_debounce_seq = self.math_debounce_seq.wrapping_add(1);
        let seq = self.math_debounce_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            let req = this
                .update(cx, |s, _| {
                    if s.math_debounce_seq != seq || s.saving {
                        return None;
                    }
                    let batches = scoped_formula_batches(&s.scene.elements, &s.scene.markers);
                    if batches.is_empty() {
                        return None;
                    }
                    Some(batches)
                })
                .ok()
                .flatten();

            let Some(batches) = req else {
                return;
            };
            let formula_groups: Vec<Vec<String>> =
                batches.iter().map(|(_, fs)| fs.clone()).collect();
            let res = cx
                .background_executor()
                .spawn(async move {
                    run_math_engine_scoped(&formula_groups).map(|vals| (batches, vals))
                })
                .await;

            if let Ok((batches, val_groups)) = res {
                let _ = this.update(cx, |s, cx| {
                    if s.math_debounce_seq != seq || s.saving {
                        return;
                    }
                    let mut changed = false;
                    for ((ids, formulas), vals) in batches.into_iter().zip(val_groups) {
                        for ((id, src), mut val) in ids.into_iter().zip(formulas).zip(vals) {
                            let Some(el) = s.scene.elements.iter_mut().find(|e| {
                                !e.is_deleted && e.id == id && e.formula() == Some(src.as_str())
                            }) else {
                                continue;
                            };
                            if let Some(ocr) = el.custom_data.as_ref().and_then(|c| c.get("ocr"))
                                && ocr.get("sourceFormula").and_then(|v| v.as_str())
                                    == Some(src.as_str())
                                && let Some(latex) = ocr.get("sourceLatex").and_then(|v| v.as_str())
                            {
                                val.input_latex = Some(latex.to_owned());
                            }
                            let sig = serde_json::to_string(&val).unwrap_or_default();
                            let cur_sig = el
                                .custom_data
                                .as_ref()
                                .and_then(|c| c.get("signature"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let cur_ver = el
                                .custom_data
                                .as_ref()
                                .and_then(|c| c.get("renderVersion"))
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            if cur_sig == sig && cur_ver == u64::from(MATH_RENDER_VERSION) {
                                continue;
                            }
                            let card_scale = el
                                .custom_data
                                .as_ref()
                                .and_then(|c| c.get("cardScale"))
                                .and_then(|v| v.as_f64())
                                .map(|v| (v as f32).clamp(0.75, 2.5))
                                .unwrap_or(1.0);
                            let (data_url, raw_w, raw_h) = formula_card_data_url(&src, &val);
                            let w = (raw_w * card_scale).round();
                            let h = (raw_h * card_scale).round();
                            let file_id = Uuid::new_v4().simple().to_string();
                            s.scene.files.insert(
                                file_id.clone(),
                                SceneFile {
                                    id: file_id.clone(),
                                    data_url,
                                    mime_type: "image/svg+xml".into(),
                                    created: now_millis(),
                                },
                            );
                            el.width = w;
                            el.height = h;
                            el.file_id = Some(file_id);
                            let mut next_custom = json!({
                                "formula": src,
                                "renderedSource": src,
                                "renderVersion": MATH_RENDER_VERSION,
                                "signature": sig,
                            });
                            if (card_scale - 1.0).abs() > 0.01 {
                                next_custom["cardScale"] = json!(card_scale);
                            }
                            if let Some(ocr_meta) =
                                el.custom_data.as_ref().and_then(|c| c.get("ocr")).cloned()
                            {
                                next_custom["ocr"] = ocr_meta;
                            }
                            el.custom_data = Some(next_custom);
                            el.version += 1;
                            changed = true;
                        }
                    }
                    if changed {
                        s.dirty = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    // -----------------------------------------------------------------------
    // Magic Pencil Lasso OCR
    // -----------------------------------------------------------------------

    pub fn ensure_ocr_ready(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.ocr.rx.is_some() {
            if !self.ocr_state.enabled {
                let _ = self.ocr.enable();
            }
            return;
        }
        if let Err(err) = self.ocr.enable() {
            self.ocr_state.status = "error".into();
            self.ocr_state.error = err;
            cx.notify();
            return;
        }
        if let Some(rx) = self.ocr.rx.take() {
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(ev) = rx.recv().await {
                    if this
                        .update_in(cx, |s, _, cx| s.handle_ocr_event(ev, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn trigger_lasso_ocr(
        &mut self,
        stroke_ids: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if stroke_ids.is_empty() || self.read_only {
            return;
        }
        self.ensure_ocr_ready(w, cx);

        let ids: HashSet<&str> = stroke_ids.iter().map(String::as_str).collect();
        let strokes: Vec<SheetElement> = self
            .scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted && ids.contains(e.id.as_str()))
            .cloned()
            .collect();
        if strokes.is_empty() {
            return;
        }
        let mut bounds: Option<RectF> = None;
        for s in &strokes {
            let b = element_bounds(s);
            bounds = Some(match bounds {
                Some(acc) => acc.union(b),
                None => b,
            });
        }
        let Some(cluster_bounds) = bounds else { return };
        let existing_formulas = existing_formulas_above_in_scope(
            &self.scene.elements,
            &self.scene.markers,
            cluster_bounds.top,
        );

        if let Some(prev) = self.active_scan.take() {
            self.ocr.cancel(&prev.job_id);
        }

        self.ocr_seq = self.ocr_seq.wrapping_add(1);
        let job_id = format!("ocr-{}", self.ocr_seq);
        self.ocr_toast = None;
        self.active_scan = Some(ActiveOcrScan {
            job_id: job_id.clone(),
            stroke_ids,
            bounds: cluster_bounds,
            started: Instant::now(),
            color: String::new(),
            pending: None,
        });
        cx.spawn(async move |this, cx| {
            let (png, color) = cx
                .background_executor()
                .spawn(async move {
                    let strokes: Vec<&SheetElement> = strokes.iter().collect();
                    (
                        rasterize_strokes_for_ocr(&strokes),
                        dominant_stroke_color(&strokes),
                    )
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(scan) = s.active_scan.as_mut().filter(|scan| scan.job_id == job_id) else {
                    return;
                };
                if let Some(png) = png {
                    scan.color = color;
                    scan.pending = Some((png, existing_formulas));
                    s.submit_ocr_crop(cx);
                } else {
                    s.active_scan = None;
                    s.show_ocr_toast("Błąd OCR", "Nie udało się przygotować pisma", true, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn submit_ocr_crop(&mut self, cx: &mut Context<Self>) {
        let Some(scan) = self.active_scan.as_mut() else {
            return;
        };
        let error = match self.ocr_state.status.as_str() {
            "ready" | "standby" => {
                let Some((png, formulas)) = scan.pending.take() else {
                    return;
                };
                self.ocr.recognize(&scan.job_id, &png, &formulas).err()
            }
            "error" => Some(self.ocr_state.error.clone()),
            _ => None,
        };
        if let Some(error) = error {
            self.active_scan = None;
            self.show_ocr_toast("Błąd OCR", error, true, cx);
        }
    }

    fn show_ocr_toast(
        &mut self,
        label: impl Into<String>,
        summary: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        self.ocr_toast = Some(OcrToast {
            label: label.into(),
            summary: summary.into(),
            is_error,
            created: now,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |s, cx| {
                if s.ocr_toast.as_ref().is_some_and(|t| t.created == now) {
                    s.ocr_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_ocr_event(&mut self, ev: OcrWorkerEvent, cx: &mut Context<Self>) {
        match ev {
            OcrWorkerEvent::State(st) => {
                self.ocr_state = st;
                self.submit_ocr_crop(cx);
                cx.notify();
            }
            OcrWorkerEvent::Result(res) => {
                if self
                    .active_scan
                    .as_ref()
                    .is_none_or(|scan| scan.job_id != res.job_id)
                {
                    return;
                }
                let scan = self.active_scan.take().unwrap();
                if res.cancelled {
                    cx.notify();
                    return;
                }
                if !res.ok {
                    let msg = if res.error.is_empty() {
                        "Nie udało się rozpoznać pisma".into()
                    } else {
                        res.error
                    };
                    self.show_ocr_toast("Nie rozpoznano", msg, true, cx);
                    cx.notify();
                    return;
                }
                if res.items.is_empty()
                    || res
                        .items
                        .iter()
                        .any(|item| item.kind == "latex" && !supports_ocr_tex(&item.source_latex))
                {
                    let label = if matches!(res.decision.as_str(), "math" | "unrecognized_math") {
                        "Nie udało się odczytać wzoru"
                    } else {
                        "Nie rozpoznano tekstu"
                    };
                    self.show_ocr_toast(label, "", true, cx);
                    cx.notify();
                    return;
                }

                // Collect surviving source strokes to measure exact handwritten height
                let source_strokes: Vec<&SheetElement> = self
                    .scene
                    .elements
                    .iter()
                    .filter(|e| !e.is_deleted && scan.stroke_ids.contains(&e.id))
                    .collect();
                if source_strokes.is_empty() {
                    cx.notify();
                    return;
                }

                let text_lines_total: usize = res
                    .items
                    .iter()
                    .filter(|it| it.kind == "text")
                    .map(|it| it.text.lines().count().max(1))
                    .sum();
                let est_font_size = estimate_handwritten_font_size(
                    &source_strokes,
                    scan.bounds,
                    text_lines_total.max(res.items.len()),
                );

                let previous_strokes = if cx.reduce_motion() {
                    Vec::new()
                } else {
                    source_strokes.into_iter().cloned().collect()
                };
                // Commit atomically so one Ctrl+Z restores every circled stroke.
                self.push_history();
                let id_set: HashSet<&str> = scan.stroke_ids.iter().map(String::as_str).collect();
                self.scene
                    .elements
                    .retain(|e| !id_set.contains(e.id.as_str()));

                let mut cursor_y = scan.bounds.top;
                let mut created_ids = Vec::new();
                let mut math_count = 0usize;
                let mut transcribed = false;
                let mut first_summary = String::new();

                for item in res.items {
                    if (item.kind == "math" && !item.formula.is_empty()) || item.kind == "latex" {
                        let latex_only = item.kind == "latex";
                        let mut val = item.computed.unwrap_or_default();
                        let source_latex =
                            supports_ocr_tex(&item.source_latex).then_some(item.source_latex);
                        if let Some(latex) = &source_latex {
                            val.input_latex = Some(latex.clone());
                        }
                        if latex_only {
                            // Typeset the recognized expression even if it cannot be evaluated.
                            val.is_definition = Some(true);
                        }
                        let (data_url, raw_w, raw_h) = formula_card_data_url(&item.formula, &val);
                        let card_scale = (est_font_size / 24.0).clamp(0.88, 1.75);
                        let w = (raw_w * card_scale).round();
                        let h = (raw_h * card_scale).round();
                        let file_id = Uuid::new_v4().simple().to_string();
                        self.scene.files.insert(
                            file_id.clone(),
                            SceneFile {
                                id: file_id.clone(),
                                data_url,
                                mime_type: "image/svg+xml".into(),
                                created: now_millis(),
                            },
                        );
                        let sig = serde_json::to_string(&val).unwrap_or_default();
                        let mut el = SheetElement::base("image", scan.bounds.left, cursor_y);
                        el.width = w;
                        el.height = h;
                        el.file_id = Some(file_id);
                        let mut meta = json!({"kind": item.kind, "rawText": res.raw_text});
                        if let Some(latex) = source_latex {
                            meta["sourceLatex"] = json!(latex);
                            meta["sourceFormula"] = json!(item.formula);
                        }
                        if latex_only {
                            el.custom_data = Some(json!({
                                "ocr": meta,
                                "renderedSource": item.formula,
                                "renderVersion": MATH_RENDER_VERSION,
                                "signature": sig,
                                "cardScale": card_scale,
                            }));
                            transcribed = true;
                        } else {
                            el.custom_data = Some(json!({
                                "formula": item.formula,
                                "renderedSource": item.formula,
                                "renderVersion": MATH_RENDER_VERSION,
                                "signature": sig,
                                "cardScale": card_scale,
                                "ocr": meta,
                            }));
                            math_count += 1;
                        }
                        created_ids.push(el.id.clone());
                        self.scene.elements.push(el);
                        cursor_y += h + 10.0;
                    } else if item.kind == "text" && !item.text.trim().is_empty() {
                        let text = item.text.trim().to_owned();
                        if first_summary.is_empty() {
                            first_summary =
                                text.lines().next().unwrap_or("").chars().take(36).collect();
                        }
                        let font_family = FontKind::Handwritten.code();
                        let (w, h) = measure_text_block(&text, est_font_size, font_family);
                        let mut el = SheetElement::base("text", scan.bounds.left, cursor_y);
                        el.text = text;
                        el.font_size = est_font_size;
                        el.font_family = font_family;
                        el.stroke_color = scan.color.clone();
                        el.width = w;
                        el.height = h;
                        el.custom_data =
                            Some(json!({"ocr": {"kind": "text", "rawText": res.raw_text}}));
                        created_ids.push(el.id.clone());
                        self.scene.elements.push(el);
                        cursor_y += h + 8.0;
                    }
                }

                self.selected_ids = created_ids.into_iter().collect();
                self.ocr_reveal = (!previous_strokes.is_empty() && !self.selected_ids.is_empty())
                    .then(|| OcrReveal {
                        started: None,
                        bounds: scan.bounds,
                        strokes: previous_strokes,
                        result_ids: self.selected_ids.clone(),
                    });
                if math_count > 0 {
                    self.schedule_math_recalc(cx);
                    let lbl = if math_count > 1 {
                        format!("Obliczono {math_count} wzory")
                    } else {
                        "Obliczono wzór".into()
                    };
                    self.show_ocr_toast(lbl, first_summary, false, cx);
                } else if transcribed {
                    self.show_ocr_toast("Przepisano wzór", first_summary, false, cx);
                } else {
                    self.show_ocr_toast("Zamieniono na tekst", first_summary, false, cx);
                }
                self.dirty = true;
                cx.notify();
            }
        }
    }

    // -----------------------------------------------------------------------
    // PDF Exercise Drawer Actions
    // -----------------------------------------------------------------------

    pub fn open_pdf_file_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let open = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Wybierz plik PDF z zadaniami".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = open.await
                && let Some(path) = paths.into_iter().next()
            {
                let title = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Lista zadań.pdf")
                    .to_owned();
                let bytes_res = std::fs::read(&path).map_err(|e| e.to_string());
                let _ = this.update_in(cx, |s, w, cx| match bytes_res {
                    Ok(bytes) => s.load_pdf_bytes(title, bytes, w, cx),
                    Err(e) => s.pdf.error = Some(e),
                });
            }
        })
        .detach();
    }

    pub fn load_pdf_bytes(
        &mut self,
        title: String,
        bytes: Vec<u8>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_id = self.pdf.doc_id.wrapping_add(1);
        match parse_pdf_bytes(next_id, title, bytes) {
            Ok(info) => {
                self.pdf.load_loaded(info);
                self.pdf_page_input
                    .update(cx, |inp, cx| inp.set_value("1", w, cx));
                self.request_pdf_visible_pages(w);
            }
            Err(err) => {
                self.pdf.error = Some(err);
            }
        }
        cx.notify();
    }

    pub fn load_note_pdf(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ref_item) = self.pdf.note_pdfs.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let next_id = self.pdf.doc_id.wrapping_add(1);
        match decode_note_pdf(next_id, &ref_item) {
            Ok(info) => {
                self.pdf.load_loaded(info);
                self.pdf_page_input
                    .update(cx, |inp, cx| inp.set_value("1", w, cx));
                self.request_pdf_visible_pages(w);
            }
            Err(err) => {
                self.pdf.error = Some(err);
            }
        }
        cx.notify();
    }

    pub fn request_pdf_visible_pages(&mut self, w: &Window) {
        let Some(bytes) = self.pdf.bytes.clone() else {
            return;
        };
        let target_w = self.pdf.target_width_bucket(w.scale_factor());
        let p0 = self.pdf.page_index;
        let mut to_req = vec![(p0, target_w)];
        if p0 + 1 < self.pdf.page_count {
            to_req.push((p0 + 1, target_w.min(900)));
        }
        for (page_index, tw) in to_req {
            if !self.pdf.page_cache.contains_key(&(page_index, tw))
                && self.pdf.pending.insert((page_index, tw))
            {
                let _ = self.pdf_tx.send(PdfWorkReq::RenderPage {
                    doc_id: self.pdf.doc_id,
                    bytes: bytes.clone(),
                    page_index,
                    target_w: tw,
                    palette: self.pdf.palette,
                });
            }
        }
    }

    pub fn step_pdf_page(&mut self, delta: i32, w: &mut Window, cx: &mut Context<Self>) {
        if self.pdf.page_count == 0 {
            return;
        }
        let next =
            (self.pdf.page_index as i32 + delta).clamp(0, self.pdf.page_count as i32 - 1) as u32;
        if next != self.pdf.page_index {
            self.pdf.page_index = next;
            self.pdf.selection = None;
            self.pdf_page_input
                .update(cx, |inp, cx| inp.set_value(format!("{}", next + 1), w, cx));
            self.request_pdf_visible_pages(w);
            cx.notify();
        }
    }

    pub fn trigger_pdf_crop(&mut self, with_marker: bool, cx: &mut Context<Self>) {
        if self.read_only || self.pdf.cropping {
            return;
        }
        let (Some(sel), Some(bytes)) = (self.pdf.selection, self.pdf.bytes.clone()) else {
            return;
        };
        if sel.width() < 0.015 || sel.height() < 0.015 {
            return;
        }
        self.pdf.cropping = true;
        let _ = self.pdf_tx.send(PdfWorkReq::CropRegion {
            doc_id: self.pdf.doc_id,
            bytes,
            page_index: self.pdf.page_index,
            norm_rect: sel,
            with_marker,
        });
        cx.notify();
    }

    fn handle_pdf_result(&mut self, res: PdfWorkRes, cx: &mut Context<Self>) {
        match res {
            PdfWorkRes::Page {
                doc_id,
                page_index,
                target_w,
                palette,
                result,
            } => {
                if doc_id != self.pdf.doc_id || palette != self.pdf.palette {
                    return;
                }
                self.pdf.pending.remove(&(page_index, target_w));
                match result {
                    Ok(img) => {
                        if self.pdf.page_cache.len() > 14 {
                            let cur = self.pdf.page_index;
                            self.pdf
                                .page_cache
                                .retain(|&(p, _), _| p.abs_diff(cur) <= 3);
                        }
                        self.pdf.page_cache.insert((page_index, target_w), img);
                    }
                    Err(err) => {
                        self.pdf.error = Some(err);
                    }
                }
            }
            PdfWorkRes::Crop {
                doc_id,
                with_marker,
                result,
            } => {
                if doc_id != self.pdf.doc_id {
                    return;
                }
                self.pdf.cropping = false;
                match result {
                    Ok((bytes, mime, px_w, px_h)) => {
                        let natural_w = (px_w as f32 / 2.2).max(40.0);
                        let natural_h = (px_h as f32 / 2.2).max(24.0);
                        let (placed_y, element) =
                            self.insert_raster_image_bytes(&bytes, mime, natural_w, natural_h);
                        element.custom_data = Some(json!({"pdfCrop": true}));
                        self.pdf.selection = None;
                        if self.pdf.auto_collapse {
                            self.pdf.open = false;
                        }
                        if with_marker {
                            let active_m = self
                                .active_marker_id()
                                .and_then(|id| self.scene.markers.iter().find(|m| m.id == id))
                                .cloned();
                            let target_parent = active_m
                                .as_ref()
                                .and_then(|m| m.parent_id.clone().or_else(|| Some(m.id.clone())));
                            let sib_count = self
                                .scene
                                .markers
                                .iter()
                                .filter(|m| m.parent_id == target_parent)
                                .count();
                            self.push_history();
                            let (marker, next) = create_marker(
                                &self.scene.markers,
                                &format!("Zadanie {}", sib_count + 1),
                                target_parent.as_deref(),
                                f64::from((placed_y - 10.0).max(0.0)),
                                24.0,
                                if target_parent.is_some() {
                                    None
                                } else {
                                    Some(
                                        MARKER_COLORS
                                            [self.scene.markers.len() % MARKER_COLORS.len()]
                                        .0,
                                    )
                                },
                            );
                            self.scene.markers = next;
                            self.rebuild_marker_tree();
                            self.toc_open = true;
                            self.flash_marker = Some((marker.id, Instant::now()));
                            self.schedule_math_recalc(cx);
                        }
                    }
                    Err(err) => {
                        self.pdf.error = Some(err);
                    }
                }
            }
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Image Insert / Clipboard / Selection Actions
    // -----------------------------------------------------------------------

    pub fn open_image_file_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let open = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Wybierz obrazy".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = open.await {
                let mut loaded = Vec::new();
                for path in paths {
                    let ext = path
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    let mime = match ext.as_str() {
                        "png" => "image/png",
                        "jpg" | "jpeg" => "image/jpeg",
                        "webp" => "image/webp",
                        "gif" => "image/gif",
                        _ => continue,
                    };
                    if let Ok(bytes) = std::fs::read(&path) {
                        loaded.push((bytes, mime));
                    }
                }
                if !loaded.is_empty() {
                    let _ = this.update_in(cx, |s, _, cx| {
                        for (bytes, mime) in loaded {
                            if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                                s.insert_raster_image_bytes(
                                    &bytes,
                                    mime,
                                    dyn_img.width() as f32,
                                    dyn_img.height() as f32,
                                );
                            }
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn insert_raster_image_bytes(
        &mut self,
        bytes: &[u8],
        mime: &str,
        natural_w: f32,
        natural_h: f32,
    ) -> (f32, &mut SheetElement) {
        let view_top = (-self.scroll_y).max(0.0);
        let stage_h = f32::from(self.last_stage_bounds.size.height).max(400.0) / self.zoom;
        let view_bot = view_top + stage_h;
        let mut place_y = (view_top + 48.0).max(36.0);
        for el in &self.scene.elements {
            if !el.is_deleted {
                let b = element_bounds(el);
                if b.bottom >= view_top && b.top <= view_bot {
                    place_y = place_y
                        .max(b.bottom + 18.0)
                        .min(view_bot - 120.0)
                        .max(view_top + 28.0);
                }
            }
        }
        let fit = (1.0f32)
            .min((SHEET_WIDTH - 72.0) / natural_w.max(1.0))
            .min(560.0 / natural_h.max(1.0));
        let w = (natural_w * fit).round().max(24.0);
        let h = (natural_h * fit).round().max(24.0);
        let file_id = Uuid::new_v4().simple().to_string();
        let data_url = format!("data:{mime};base64,{}", STANDARD.encode(bytes));

        self.push_history();
        self.scene.files.insert(
            file_id.clone(),
            SceneFile {
                id: file_id.clone(),
                data_url,
                mime_type: mime.to_owned(),
                created: now_millis(),
            },
        );
        let mut el = SheetElement::base("image", 36.0, place_y.round());
        el.width = w;
        el.height = h;
        el.file_id = Some(file_id);
        let id = el.id.clone();
        self.scene.elements.push(el);
        self.selected_ids = HashSet::from([id]);
        self.tool = ToolKind::Select;
        (
            place_y,
            self.scene.elements.last_mut().expect("inserted image"),
        )
    }

    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        let had_math = self
            .scene
            .elements
            .iter()
            .any(|e| self.selected_ids.contains(&e.id) && e.formula().is_some());
        self.scene
            .elements
            .retain(|e| !self.selected_ids.contains(&e.id));
        self.selected_ids.clear();
        if had_math {
            self.schedule_math_recalc(cx);
        }
        cx.notify();
    }

    pub fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        let mut copies = Vec::new();
        let mut new_ids = HashSet::new();
        let mut copied_math = false;
        for el in &self.scene.elements {
            if !el.is_deleted && self.selected_ids.contains(&el.id) {
                if el.formula().is_some() {
                    copied_math = true;
                }
                let mut copy = el.clone();
                copy.id = Uuid::new_v4().simple().to_string();
                copy.x += 18.0;
                copy.y += 18.0;
                copy.version += 1;
                new_ids.insert(copy.id.clone());
                copies.push(copy);
            }
        }
        self.scene.elements.extend(copies);
        self.selected_ids = new_ids;
        if copied_math {
            self.schedule_math_recalc(cx);
        }
        cx.notify();
    }

    pub fn apply_color_to_selected(&mut self, hex: &str, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        for el in &mut self.scene.elements {
            if !el.is_deleted && self.selected_ids.contains(&el.id) && el.kind != "image" {
                el.stroke_color = hex.to_owned();
                el.version += 1;
            }
        }
        cx.notify();
    }

    pub fn apply_font_to_selected(&mut self, font_code: u8, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        for el in &mut self.scene.elements {
            if !el.is_deleted && self.selected_ids.contains(&el.id) && el.kind == "text" {
                el.font_family = font_code;
                let (w, h) = measure_text_block(&el.text, el.font_size, font_code);
                el.width = w;
                el.height = h;
                el.version += 1;
            }
        }
        cx.notify();
    }

    pub fn nudge_z_order_selected(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        if forward {
            let mut moved = Vec::new();
            let mut rest = Vec::new();
            for el in self.scene.elements.drain(..) {
                if self.selected_ids.contains(&el.id) {
                    moved.push(el);
                } else {
                    rest.push(el);
                }
            }
            rest.extend(moved);
            self.scene.elements = rest;
        } else {
            let mut moved = Vec::new();
            let mut rest = Vec::new();
            for el in self.scene.elements.drain(..) {
                if self.selected_ids.contains(&el.id) {
                    moved.push(el);
                } else {
                    rest.push(el);
                }
            }
            moved.extend(rest);
            self.scene.elements = moved;
        }
        cx.notify();
    }

    pub fn clear_canvas(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.scene.elements.is_empty() {
            return;
        }
        self.push_history();
        self.scene.elements.clear();
        self.selected_ids.clear();
        self.ocr_reveal = None;
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Save / Checkpoint / Close
    // -----------------------------------------------------------------------

    fn maybe_checkpoint(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.saving || !self.dirty {
            return;
        }
        let title = self.active_title(cx);
        let sig = scene_signature(&title, &self.scene);
        if sig == self.last_saved_sig {
            self.dirty = false;
            return;
        }
        let scene = self.scene.clone();
        let budget = self.byte_limit;
        let mut cache = std::mem::take(&mut self.page_jpeg_cache);
        match pack_sheet(&scene, budget, &mut cache) {
            Ok((files, preview)) => {
                self.page_jpeg_cache = cache;
                self.last_saved_sig = sig;
                self.dirty = false;
                cx.emit(SheetEvent::Checkpoint {
                    title,
                    files,
                    preview: Some(preview),
                });
            }
            Err(err) => {
                self.page_jpeg_cache = cache;
                self.set_notice(err.to_string(), cx);
            }
        }
    }

    pub fn finish_and_close(&mut self, lock: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if let Some(scan) = self.active_scan.take() {
            self.ocr.cancel(&scan.job_id);
        }
        self.ocr.shutdown();
        self.commit_inline_text(w, cx);
        if let Some(d) = self.inline_math.as_ref()
            && !d.input.read(cx).value().trim().is_empty()
        {
            let src = d.input.read(cx).value().trim().to_owned();
            let edit_id = d.element_id.clone();
            let x = d.x;
            let y = d.y;
            let (scoped_formulas, target_idx) = scope_filtered_formulas_at(
                &self.scene.elements,
                &self.scene.markers,
                edit_id.as_deref(),
                x,
                y,
                &src,
            );
            if let Ok(mut groups) = run_math_engine_scoped(&[scoped_formulas])
                && let Some(values) = groups.pop()
                && let Some(val) = values.get(target_idx)
                && val.error.is_none()
            {
                self.upsert_math_element(edit_id, x, y, &src, val, 1.0);
            }
            self.inline_math = None;
        }

        let title = self.active_title(cx);
        if self.read_only {
            self.saving = true;
            cx.emit(SheetEvent::Close {
                title,
                files: None,
                preview: None,
                lock,
            });
            return;
        }

        let sig = scene_signature(&title, &self.scene);
        if !self.dirty && sig == self.last_saved_sig {
            // Note: if brand new empty sheet and unchanged, only save if elements exist or checkpoint ran;
            // if already persisted and unchanged, closing with files: None preserves existing media cleanly.
            self.saving = true;
            cx.emit(SheetEvent::Close {
                title,
                files: None,
                preview: None,
                lock,
            });
            return;
        }

        self.saving = true;
        let mut cache = std::mem::take(&mut self.page_jpeg_cache);
        match pack_sheet(&self.scene, self.byte_limit, &mut cache) {
            Ok((files, preview)) => {
                self.page_jpeg_cache = cache;
                cx.emit(SheetEvent::Close {
                    title,
                    files: Some(files),
                    preview: Some(preview),
                    lock,
                });
            }
            Err(err) => {
                self.page_jpeg_cache = cache;
                self.saving = false;
                if lock {
                    cx.emit(SheetEvent::Error(err.to_string()));
                } else {
                    self.set_notice(err.to_string(), cx);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Pointer & Scroll Input Handling
    // -----------------------------------------------------------------------

    pub fn handle_stage_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SheetEvent::Activity);
        let tablet = TabletMonitor::global().sample();
        let barrel_action = self.stylus_bindings.action(tablet);
        if self.dock_menu == Some(DockMenu::Stylus) && barrel_action.is_some() {
            self.stylus_detected = Some(tablet.barrel_secondary);
            cx.notify();
            return;
        }
        self.dock_menu = None;
        if self.editing_marker_id.is_some() {
            self.commit_rename_marker(w, cx);
        }

        // If inline math is open and user clicked outside it:
        if let Some(d) = &self.inline_math {
            let txt = d.input.read(cx).value().trim().to_owned();
            if !txt.is_empty() {
                self.commit_inline_math(false, w, cx);
                return;
            } else if self.tool == ToolKind::Math && e.button == MouseButton::Left {
                let p = self.viewport().window_to_scene(e.position);
                self.open_inline_math(None, Some(PointF::new(p.x, p.y - 16.0)), w, cx);
                return;
            } else {
                self.close_inline_math(w, cx);
            }
        }

        if self.inline_text.is_some() {
            self.commit_inline_text(w, cx);
            return;
        }

        let stylus_tool = self.stylus_tool(tablet);
        if self.stylus_drag_button.is_some() {
            return;
        }
        if stylus_tool.is_some() && self.interaction.is_some() {
            self.handle_stage_mouse_up(w, cx);
        }
        self.hover_tablet = tablet;
        let tool = if self.space_held && e.button == MouseButton::Left {
            ToolKind::Hand
        } else if let Some(tool) = stylus_tool {
            tool
        } else if barrel_action.is_some() && e.button != MouseButton::Left {
            return;
        } else {
            match e.button {
                MouseButton::Middle => ToolKind::Hand,
                MouseButton::Right if matches!(self.tool, ToolKind::Pen | ToolKind::Eraser) => {
                    ToolKind::Eraser
                }
                MouseButton::Navigate(direction) if !self.read_only => {
                    match direction {
                        NavigationDirection::Back => self.undo(cx),
                        NavigationDirection::Forward => self.redo(cx),
                    }
                    return;
                }
                MouseButton::Left => self.tool,
                _ => return,
            }
        };

        if self.read_only && tool != ToolKind::Hand {
            return;
        }
        self.stylus_drag_button = stylus_tool.map(|_| e.button);
        if tool == ToolKind::Hand {
            self.interaction = Some(DragInteraction::Pan {
                start_win: e.position,
                start_sx: self.scroll_x,
                start_sy: self.scroll_y,
            });
            cx.notify();
            return;
        }
        let scene_pt = self.viewport().window_to_scene(e.position);
        self.focus_handle.focus(w, cx);

        // Double click in Select edits existing Math card or Text element.
        // Intentionally disabled in Pen tool so rapid handwriting taps (dotting i, crossing t)
        // with a Wacom stylus never accidentally hijack the pen into an inline editor!
        if e.button == MouseButton::Left && e.click_count >= 2 && tool == ToolKind::Select {
            if let Some(hit) = self
                .scene
                .elements
                .iter()
                .rev()
                .find(|el| !el.is_deleted && hit_test_element(el, scene_pt, 6.0))
                .cloned()
            {
                if hit.formula().is_some() {
                    self.open_inline_math(Some(hit), None, w, cx);
                    return;
                }
                if hit.kind == "text" {
                    self.open_inline_text(Some(hit.id), PointF::new(hit.x, hit.y), w, cx);
                    return;
                }
            }
        }

        match tool {
            ToolKind::Pin => {
                self.add_marker_at(
                    None,
                    "",
                    Some(PointF::new(scene_pt.x.max(12.0), scene_pt.y.max(0.0))),
                    w,
                    cx,
                );
            }
            ToolKind::Math => {
                let hit = self
                    .scene
                    .elements
                    .iter()
                    .rev()
                    .find(|el| {
                        !el.is_deleted
                            && el.formula().is_some()
                            && hit_test_element(el, scene_pt, 6.0)
                    })
                    .cloned();
                if let Some(card) = hit {
                    self.open_inline_math(Some(card), None, w, cx);
                } else {
                    self.open_inline_math(
                        None,
                        Some(PointF::new(scene_pt.x, scene_pt.y - 16.0)),
                        w,
                        cx,
                    );
                }
            }
            ToolKind::Text => {
                let hit = self
                    .scene
                    .elements
                    .iter()
                    .rev()
                    .find(|el| {
                        !el.is_deleted && el.kind == "text" && hit_test_element(el, scene_pt, 6.0)
                    })
                    .cloned();
                if let Some(t) = hit {
                    self.open_inline_text(Some(t.id), PointF::new(t.x, t.y), w, cx);
                } else {
                    self.open_inline_text(None, PointF::new(scene_pt.x, scene_pt.y - 12.0), w, cx);
                }
            }
            ToolKind::Pen => {
                let nib = self.nib;
                let color = self.active_ink_color().to_owned();
                let width = self.active_ink_width();
                let opacity = self.active_ink_opacity();
                let t = self.stroke_time_ms();
                let hw_pressure = tablet.pressure;
                let p = compute_sample_pressure(
                    nib,
                    None,
                    scene_pt.x,
                    scene_pt.y,
                    t,
                    hw_pressure,
                    (tablet.tilt_x, tablet.tilt_y),
                );
                let sample = InkSample {
                    x: scene_pt.x,
                    y: scene_pt.y,
                    pressure: p,
                    time_ms: t,
                };
                self.hold_snap_seq = self.hold_snap_seq.wrapping_add(1);
                let now = Instant::now();
                self.interaction = Some(DragInteraction::DrawStroke {
                    samples: vec![sample],
                    raw_last: sample,
                    nib,
                    color,
                    width,
                    opacity,
                    snapped: e.modifiers.shift,
                    has_hw_pressure: hw_pressure.is_some(),
                    hold_seq: self.hold_snap_seq,
                    last_move: now,
                    last_hold_arm: now,
                });
                cx.notify();
            }
            ToolKind::MagicLasso => {
                self.ensure_ocr_ready(w, cx);
                self.interaction = Some(DragInteraction::Lasso {
                    points: vec![scene_pt],
                    captured: Vec::new(),
                });
                cx.notify();
            }
            ToolKind::Eraser => {
                self.start_erase(scene_pt, w, cx);
            }
            ToolKind::Shape(sk) => {
                self.interaction = Some(DragInteraction::DrawShape {
                    kind: sk,
                    start: scene_pt,
                    current: scene_pt,
                    shift: e.modifiers.shift,
                });
                cx.notify();
            }
            ToolKind::Select => {
                // First check resize handles on existing selection
                if let Some(sb) = self.selection_bounds() {
                    if let Some(handle) = hit_test_resize_handle(sb, scene_pt, 10.0 / self.zoom) {
                        let originals: Vec<(String, SheetElement)> = self
                            .scene
                            .elements
                            .iter()
                            .filter(|el| !el.is_deleted && self.selected_ids.contains(&el.id))
                            .map(|el| (el.id.clone(), el.clone()))
                            .collect();
                        self.push_history();
                        self.interaction = Some(DragInteraction::ResizeSelected {
                            handle,
                            orig_bounds: sb,
                            cur_bounds: sb,
                            originals,
                        });
                        cx.notify();
                        return;
                    }
                }

                // Check element hit
                let hit = self
                    .scene
                    .elements
                    .iter()
                    .rev()
                    .find(|el| !el.is_deleted && hit_test_element(el, scene_pt, 6.0 / self.zoom))
                    .map(|el| el.id.clone());

                if let Some(hid) = hit {
                    if e.modifiers.shift {
                        if !self.selected_ids.remove(&hid) {
                            self.selected_ids.insert(hid);
                        }
                        cx.notify();
                        return;
                    }
                    if !self.selected_ids.contains(&hid) {
                        self.selected_ids.clear();
                        self.selected_ids.insert(hid);
                    }
                    let originals: Vec<(String, f32, f32)> = self
                        .scene
                        .elements
                        .iter()
                        .filter(|el| !el.is_deleted && self.selected_ids.contains(&el.id))
                        .map(|el| (el.id.clone(), el.x, el.y))
                        .collect();
                    self.push_history();
                    self.interaction = Some(DragInteraction::MoveSelected {
                        start_scene: scene_pt,
                        originals,
                        snap_x: None,
                        snap_y: None,
                    });
                } else {
                    if !e.modifiers.shift {
                        self.selected_ids.clear();
                    }
                    self.interaction = Some(DragInteraction::Marquee {
                        start: scene_pt,
                        current: scene_pt,
                        additive: e.modifiers.shift,
                    });
                }
                cx.notify();
            }
            ToolKind::Hand => {}
        }
    }

    fn start_erase(&mut self, scene_pt: PointF, _w: &mut Window, cx: &mut Context<Self>) {
        let mut hits = HashSet::new();
        let r = self.eraser_size / self.zoom;
        if self.eraser_mode == EraserMode::WholeStroke {
            for el in &self.scene.elements {
                if el.is_deleted || el.locked {
                    continue;
                }
                if self.eraser_ink_only && el.kind != "freedraw" {
                    continue;
                }
                if segment_touches_element(el, scene_pt, scene_pt, r) {
                    hits.insert(el.id.clone());
                }
            }
        }
        self.interaction = Some(DragInteraction::Erase {
            scene_pts: vec![scene_pt],
            hit_ids: hits,
            mode: self.eraser_mode,
            radius_px: self.eraser_size,
        });
        cx.notify();
    }

    pub fn handle_stage_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SheetEvent::Activity);
        let scene_pt = self.viewport().window_to_scene(e.position);
        let tablet = TabletMonitor::global().sample();
        let previous_tool = self.stylus_tool(self.hover_tablet);
        self.hover_scene = Some(scene_pt);
        self.hover_tablet = tablet;

        let Some(mut inter) = self.interaction.take() else {
            let tool = self.stylus_tool(tablet);
            if previous_tool != tool
                || matches!(
                    tool.unwrap_or(self.tool),
                    ToolKind::Eraser | ToolKind::MagicLasso | ToolKind::Pen
                )
            {
                cx.notify();
            }
            return;
        };

        // Wacom / Wayland proximity safety net: if a stylus lifted out of hover range and
        // the compositor dropped the button-release event, commit the stroke cleanly instead
        // of leaving a stuck ink ribbon following the hovering cursor.
        if e.pressed_button.is_none()
            && (self.stylus_drag_button.is_some()
                || matches!(
                    inter,
                    DragInteraction::DrawStroke { .. }
                        | DragInteraction::Erase { .. }
                        | DragInteraction::Lasso { .. }
                        | DragInteraction::DrawShape { .. }
                        | DragInteraction::Pan { .. }
                ))
        {
            self.interaction = Some(inter);
            self.handle_stage_mouse_up(w, cx);
            return;
        }

        match &mut inter {
            DragInteraction::Pan {
                start_win,
                start_sx,
                start_sy,
            } => {
                let dx = (f32::from(e.position.x) - f32::from(start_win.x)) / self.zoom;
                let dy = (f32::from(e.position.y) - f32::from(start_win.y)) / self.zoom;
                self.scroll_x = *start_sx + dx;
                self.scroll_y = *start_sy + dy;
                self.clamp_viewport();
            }
            DragInteraction::DrawStroke {
                samples,
                raw_last,
                nib,
                snapped,
                has_hw_pressure,
                hold_seq,
                last_move,
                last_hold_arm,
                ..
            } => {
                let t = self.stroke_time_ms();
                let hw_pressure = tablet.pressure;
                if hw_pressure.is_some() {
                    *has_hw_pressure = true;
                }
                let prev = samples.last().copied();
                let (sx, sy) = if *snapped {
                    (scene_pt.x, scene_pt.y)
                } else {
                    stabilize_point(self.stabilizer, prev, scene_pt.x, scene_pt.y, t)
                };
                let p = compute_sample_pressure(
                    *nib,
                    prev,
                    sx,
                    sy,
                    t,
                    hw_pressure,
                    (tablet.tilt_x, tablet.tilt_y),
                );
                *raw_last = InkSample {
                    x: scene_pt.x,
                    y: scene_pt.y,
                    pressure: p,
                    time_ms: t,
                };
                // Zoom-aware high-resolution sampling for crisp small handwriting & subscripts
                let min_step = (0.35 / self.zoom).clamp(0.14, 0.65);
                if prev.is_none_or(|pr| (sx - pr.x).hypot(sy - pr.y) >= min_step) {
                    samples.push(InkSample {
                        x: sx,
                        y: sy,
                        pressure: p,
                        time_ms: t,
                    });
                }
                if e.modifiers.shift {
                    *snapped = true;
                }
                let moved_dist = prev.map_or(99.0, |pr| (sx - pr.x).hypot(sy - pr.y));
                if moved_dist > 1.8 {
                    *last_move = Instant::now();
                    // Throttle hold-to-snap timer spawning so 200Hz Wacom tablets don't flood tasks
                    if self.hold_snap
                        && !*snapped
                        && samples.len() >= 8
                        && last_hold_arm.elapsed() >= Duration::from_millis(90)
                        && is_nearly_straight(samples)
                    {
                        *last_hold_arm = Instant::now();
                        self.hold_snap_seq = self.hold_snap_seq.wrapping_add(1);
                        let seq = self.hold_snap_seq;
                        *hold_seq = seq;
                        let anchor = *samples.last().unwrap();
                        cx.spawn_in(w, async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(420))
                                .await;
                            let _ = this.update_in(cx, |s, _, cx| {
                                if let Some(DragInteraction::DrawStroke {
                                    samples,
                                    snapped,
                                    hold_seq,
                                    last_move,
                                    ..
                                }) = s.interaction.as_mut()
                                    && *hold_seq == seq
                                    && !*snapped
                                    && last_move.elapsed() >= Duration::from_millis(370)
                                    && let Some(cur) = samples.last()
                                    && (cur.x - anchor.x).hypot(cur.y - anchor.y) <= 3.5
                                    && is_nearly_straight(samples)
                                {
                                    *snapped = true;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                }
            }
            DragInteraction::Lasso { points, captured } => {
                if points
                    .last()
                    .is_none_or(|p| (p.x - scene_pt.x).hypot(p.y - scene_pt.y) >= 4.0)
                {
                    points.push(scene_pt);
                    *captured = lasso_capture_strokes(&self.scene.elements, points);
                }
            }
            DragInteraction::Erase {
                scene_pts,
                hit_ids,
                mode,
                radius_px,
            } => {
                let prev = *scene_pts.last().unwrap_or(&scene_pt);
                scene_pts.push(scene_pt);
                if *mode == EraserMode::WholeStroke {
                    let r = *radius_px / self.zoom;
                    for el in &self.scene.elements {
                        if el.is_deleted || el.locked || hit_ids.contains(&el.id) {
                            continue;
                        }
                        if self.eraser_ink_only && el.kind != "freedraw" {
                            continue;
                        }
                        if segment_touches_element(el, prev, scene_pt, r) {
                            hit_ids.insert(el.id.clone());
                        }
                    }
                }
            }
            DragInteraction::DrawShape { current, shift, .. } => {
                *current = scene_pt;
                *shift = e.modifiers.shift;
            }
            DragInteraction::Marquee { current, .. } => {
                *current = scene_pt;
            }
            DragInteraction::MoveSelected {
                start_scene,
                originals,
                snap_x,
                snap_y,
            } => {
                let mut dx = scene_pt.x - start_scene.x;
                let mut dy = scene_pt.y - start_scene.y;
                if e.modifiers.shift {
                    if dx.abs() >= dy.abs() {
                        dy = 0.0;
                    } else {
                        dx = 0.0;
                    }
                }
                // Gentle snap to sheet horizontal center (SHEET_WIDTH / 2)
                *snap_x = None;
                *snap_y = None;
                if originals.len() == 1 {
                    let (_, ox, _) = &originals[0];
                    if let Some(el) = self.scene.elements.iter().find(|e| e.id == originals[0].0) {
                        let b = element_bounds(el);
                        let moved_cx = (ox + dx) + (b.cx() - el.x);
                        let sheet_cx = SHEET_WIDTH * 0.5;
                        if (moved_cx - sheet_cx).abs() < 6.0 {
                            dx += sheet_cx - moved_cx;
                            *snap_x = Some(sheet_cx);
                        }
                    }
                }
                for (id, ox, oy) in originals {
                    if let Some(el) = self.scene.elements.iter_mut().find(|e| &e.id == id) {
                        el.x = *ox + dx;
                        el.y = *oy + dy;
                        el.version += 1;
                    }
                }
                self.dirty = true;
            }
            DragInteraction::ResizeSelected {
                handle,
                orig_bounds,
                cur_bounds,
                originals,
            } => {
                let mut b = *orig_bounds;
                match handle {
                    HandlePos::Nw => {
                        b.left = scene_pt.x.min(b.right - 8.0);
                        b.top = scene_pt.y.min(b.bottom - 8.0);
                    }
                    HandlePos::N => b.top = scene_pt.y.min(b.bottom - 8.0),
                    HandlePos::Ne => {
                        b.right = scene_pt.x.max(b.left + 8.0);
                        b.top = scene_pt.y.min(b.bottom - 8.0);
                    }
                    HandlePos::E => b.right = scene_pt.x.max(b.left + 8.0),
                    HandlePos::Se => {
                        b.right = scene_pt.x.max(b.left + 8.0);
                        b.bottom = scene_pt.y.max(b.top + 8.0);
                    }
                    HandlePos::S => b.bottom = scene_pt.y.max(b.top + 8.0),
                    HandlePos::Sw => {
                        b.left = scene_pt.x.min(b.right - 8.0);
                        b.bottom = scene_pt.y.max(b.top + 8.0);
                    }
                    HandlePos::W => b.left = scene_pt.x.min(b.right - 8.0),
                }
                if e.modifiers.shift
                    && matches!(
                        handle,
                        HandlePos::Nw | HandlePos::Ne | HandlePos::Sw | HandlePos::Se
                    )
                {
                    let ratio = orig_bounds.width() / orig_bounds.height().max(1.0);
                    let target_h = b.width() / ratio.max(0.05);
                    if matches!(handle, HandlePos::Nw | HandlePos::Ne) {
                        b.top = b.bottom - target_h;
                    } else {
                        b.bottom = b.top + target_h;
                    }
                }
                *cur_bounds = b;
                for (id, orig) in originals {
                    if let Some(el) = self.scene.elements.iter_mut().find(|e| &e.id == id) {
                        *el = orig.clone();
                        resize_element(el, *orig_bounds, b);
                    }
                }
                self.dirty = true;
            }
            DragInteraction::DragMarkerPin {
                id,
                start_y_win,
                start_marker_y,
                moved,
            } => {
                let dy = (f32::from(e.position.y) - *start_y_win) / self.zoom;
                if dy.abs() > 3.0 {
                    *moved = true;
                }
                let next_y = (*start_marker_y + f64::from(dy)).max(0.0).round();
                self.scene.markers = update_marker(&self.scene.markers, id, |m| m.y = next_y);
                self.rebuild_marker_tree();
                self.dirty = true;
            }
        }

        self.interaction = Some(inter);
        cx.notify();
    }

    fn handle_stage_button_up(
        &mut self,
        event: &MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hover_tablet = TabletMonitor::global().sample();
        if self.stylus_drag_button.map_or(
            !matches!(event.button, MouseButton::Navigate(_)),
            |button| button == event.button,
        ) {
            self.handle_stage_mouse_up(w, cx);
        }
        cx.notify();
    }

    pub fn handle_stage_mouse_up(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.stylus_drag_button = None;
        let Some(inter) = self.interaction.take() else {
            return;
        };
        match inter {
            DragInteraction::Pan { .. } => {}
            DragInteraction::DrawStroke {
                mut samples,
                raw_last,
                nib,
                color,
                width,
                opacity,
                snapped,
                has_hw_pressure,
                ..
            } => {
                if snapped && samples.len() >= 2 {
                    samples = straight_samples(samples[0], raw_last);
                } else if let Some(last) = samples.last()
                    && (raw_last.x - last.x).hypot(raw_last.y - last.y) > 0.35
                {
                    samples.push(raw_last);
                }
                if !samples.is_empty() {
                    let x0 = samples[0].x;
                    let y0 = samples[0].y;
                    let mut points: Vec<[f32; 2]> =
                        samples.iter().map(|s| [s.x - x0, s.y - y0]).collect();
                    let mut pressures: Vec<f32> = samples.iter().map(|s| s.pressure).collect();
                    finalize_stroke_pressures(&mut pressures, has_hw_pressure, nib);
                    if points.len() == 1 {
                        points.push([0.01, 0.01]);
                        pressures.push(pressures[0]);
                    }
                    let (min_x, max_x) = points
                        .iter()
                        .fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
                    let (min_y, max_y) = points
                        .iter()
                        .fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
                    let mut el = SheetElement::base("freedraw", x0, y0);
                    el.points = points;
                    el.pressures = pressures;
                    el.width = (max_x - min_x).max(0.01);
                    el.height = (max_y - min_y).max(0.01);
                    el.stroke_color = color;
                    el.stroke_width = width;
                    el.opacity = opacity;
                    el.custom_data = Some(json!({
                        "nib": nib.as_str(),
                        "snapped": snapped,
                        "createdAt": now_millis(),
                    }));
                    self.push_history();
                    self.scene.elements.push(el);
                }
            }
            DragInteraction::Lasso {
                points, captured, ..
            } => {
                let ids = if captured.is_empty() {
                    lasso_capture_strokes(&self.scene.elements, &points)
                } else {
                    captured
                };
                if !ids.is_empty() {
                    self.trigger_lasso_ocr(ids, w, cx);
                } else {
                    self.show_ocr_toast("Zakreśl pismo odręczne", "Pętla była pusta", false, cx);
                }
            }
            DragInteraction::Erase {
                scene_pts,
                hit_ids,
                mode,
                radius_px,
            } => {
                if mode == EraserMode::WholeStroke {
                    if !hit_ids.is_empty() {
                        self.push_history();
                        let had_math = self
                            .scene
                            .elements
                            .iter()
                            .any(|e| hit_ids.contains(&e.id) && e.formula().is_some());
                        self.scene.elements.retain(|e| !hit_ids.contains(&e.id));
                        self.selected_ids.retain(|id| !hit_ids.contains(id));
                        if had_math {
                            self.schedule_math_recalc(cx);
                        }
                    }
                } else {
                    let r = radius_px / self.zoom;
                    let mut any_change = false;
                    let mut next_elements = Vec::with_capacity(self.scene.elements.len());
                    for el in &self.scene.elements {
                        if el.is_deleted || el.locked {
                            next_elements.push(el.clone());
                            continue;
                        }
                        if self.eraser_ink_only && el.kind != "freedraw" {
                            next_elements.push(el.clone());
                            continue;
                        }
                        if el.kind == "freedraw" {
                            if let Some(pieces) = split_freedraw_element(el, &scene_pts, r) {
                                any_change = true;
                                next_elements.extend(pieces);
                            } else {
                                next_elements.push(el.clone());
                            }
                        } else if scene_pts
                            .windows(2)
                            .any(|w| segment_touches_element(el, w[0], w[1], r))
                        {
                            any_change = true;
                        } else {
                            next_elements.push(el.clone());
                        }
                    }
                    if any_change {
                        self.push_history();
                        self.scene.elements = next_elements;
                        self.schedule_math_recalc(cx);
                    }
                }
            }
            DragInteraction::DrawShape {
                kind,
                start,
                current,
                shift,
            } => {
                let end = if shift && matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
                    snap_endpoint_angle(start, current)
                } else if shift {
                    let dx = current.x - start.x;
                    let dy = current.y - start.y;
                    let side = dx.abs().max(dy.abs());
                    PointF::new(
                        start.x + side * if dx < 0.0 { -1.0 } else { 1.0 },
                        start.y + side * if dy < 0.0 { -1.0 } else { 1.0 },
                    )
                } else {
                    current
                };
                if (end.x - start.x).hypot(end.y - start.y) >= 6.0 {
                    self.push_history();
                    let type_str = match kind {
                        ShapeKind::Rectangle => "rectangle",
                        ShapeKind::Ellipse => "ellipse",
                        ShapeKind::Diamond => "diamond",
                        ShapeKind::Arrow => "arrow",
                        ShapeKind::Line => "line",
                    };
                    let mut el = if matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
                        let mut e = SheetElement::base(type_str, start.x, start.y);
                        e.points = vec![[0.0, 0.0], [end.x - start.x, end.y - start.y]];
                        e.width = (end.x - start.x).abs().max(1.0);
                        e.height = (end.y - start.y).abs().max(1.0);
                        e
                    } else {
                        let r = RectF::from_points(start, end);
                        let mut e = SheetElement::base(type_str, r.left, r.top);
                        e.width = r.width();
                        e.height = r.height();
                        e.background_color = self.shape_fill.clone();
                        e
                    };
                    el.stroke_color = self.pen_color.clone();
                    el.stroke_width = self.pen_width;
                    el.stroke_style = self.shape_style;
                    let id = el.id.clone();
                    self.scene.elements.push(el);
                    self.selected_ids = HashSet::from([id]);
                    self.tool = ToolKind::Select;
                    self.dock_menu = None;
                }
            }
            DragInteraction::Marquee {
                start,
                current,
                additive,
            } => {
                let rect = RectF::from_points(start, current);
                if rect.width() > 3.0 || rect.height() > 3.0 {
                    if !additive {
                        self.selected_ids.clear();
                    }
                    for el in &self.scene.elements {
                        if !el.is_deleted && element_bounds(el).intersects(rect) {
                            self.selected_ids.insert(el.id.clone());
                        }
                    }
                }
            }
            DragInteraction::MoveSelected { .. } => {
                let has_math = self
                    .scene
                    .elements
                    .iter()
                    .any(|e| self.selected_ids.contains(&e.id) && e.formula().is_some());
                if has_math {
                    self.schedule_math_recalc(cx);
                }
            }
            DragInteraction::ResizeSelected { .. } => {}
            DragInteraction::DragMarkerPin { id, moved, .. } => {
                if !moved {
                    self.toc_open = true;
                    self.jump_to_marker(&id, cx);
                } else {
                    self.schedule_math_recalc(cx);
                }
            }
        }
        cx.notify();
    }

    pub fn handle_stage_scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        // Palm / accidental trackpad scroll rejection while writing or erasing with stylus
        if matches!(
            self.interaction,
            Some(
                DragInteraction::DrawStroke { .. }
                    | DragInteraction::Erase { .. }
                    | DragInteraction::Lasso { .. }
            )
        ) || TabletMonitor::global().sample().tip_down
        {
            return;
        }
        cx.emit(SheetEvent::Activity);
        let delta_px = e.delta.pixel_delta(px(36.0));
        let dx = f32::from(delta_px.x);
        let dy = f32::from(delta_px.y);

        if e.modifiers.control || e.modifiers.platform {
            let factor: f32 = if dy > 0.0 {
                1.08
            } else if dy < 0.0 {
                0.92
            } else {
                1.0
            };
            if (factor - 1.0).abs() > 0.001 {
                self.zoom_around(self.zoom * factor, Some(e.position), cx);
            }
            return;
        }
        if e.modifiers.shift {
            self.scroll_x += (dy + dx) / self.zoom;
        } else {
            self.scroll_x += dx / self.zoom;
            self.scroll_y += dy / self.zoom;
        }
        self.clamp_viewport();
        cx.notify();
    }

    pub fn handle_stage_pinch(&mut self, e: &PinchEvent, cx: &mut Context<Self>) {
        if matches!(
            self.interaction,
            Some(
                DragInteraction::DrawStroke { .. }
                    | DragInteraction::Erase { .. }
                    | DragInteraction::Lasso { .. }
            )
        ) || TabletMonitor::global().sample().tip_down
        {
            return;
        }
        cx.emit(SheetEvent::Activity);
        self.zoom_around(self.zoom * (1.0 + e.delta), Some(e.position), cx);
    }

    // -----------------------------------------------------------------------
    // Keyboard Routing (Returns true ONLY when consumed!)
    // -----------------------------------------------------------------------

    fn any_input_focused(&self, w: &Window, cx: &App) -> bool {
        if self.title_input.read(cx).focus_handle(cx).is_focused(w) {
            return true;
        }
        if self.toc_filter.read(cx).focus_handle(cx).is_focused(w) {
            return true;
        }
        if self.editing_marker_id.is_some()
            && self
                .marker_rename_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        {
            return true;
        }
        if self.pdf.open && self.pdf_page_input.read(cx).focus_handle(cx).is_focused(w) {
            return true;
        }
        if self.quick_jump.open {
            return true;
        }
        if self.inline_math.is_some() || self.inline_text.is_some() {
            return true;
        }
        false
    }

    pub fn handle_keystroke(
        &mut self,
        e: &KeystrokeEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        cx.emit(SheetEvent::Activity);
        let key = e.keystroke.key.as_str();
        let lower = key.to_lowercase();
        let mod_cmd = (e.keystroke.modifiers.control || e.keystroke.modifiers.platform)
            && !e.keystroke.modifiers.alt;
        let shift = e.keystroke.modifiers.shift;

        // Global sheet shortcuts that work even when title/sidebar is focused
        if mod_cmd && lower == "s" {
            self.finish_and_close(false, w, cx);
            return true;
        }
        if mod_cmd && lower == "k" {
            self.quick_jump.open = !self.quick_jump.open;
            if self.quick_jump.open {
                self.quick_jump.cursor = 0;
                self.quick_jump.input.update(cx, |inp, cx| {
                    inp.set_value("", w, cx);
                    inp.focus(w, cx);
                });
            } else {
                self.focus_handle.focus(w, cx);
            }
            cx.notify();
            return true;
        }
        if mod_cmd && (lower == "b" || key == "\\") {
            self.toc_open = !self.toc_open;
            cx.notify();
            return true;
        }
        if mod_cmd && shift && lower == "p" {
            self.pdf.open = !self.pdf.open;
            if self.pdf.open {
                self.request_pdf_visible_pages(w);
            }
            cx.notify();
            return true;
        }

        // Quick Jump modal keys
        if self.quick_jump.open {
            match key {
                "escape" => {
                    self.quick_jump.open = false;
                    self.focus_handle.focus(w, cx);
                    cx.notify();
                    return true;
                }
                "up" => {
                    self.quick_jump.cursor = self.quick_jump.cursor.saturating_sub(1);
                    cx.notify();
                    return true;
                }
                "down" => {
                    self.quick_jump.cursor += 1;
                    cx.notify();
                    return true;
                }
                "enter" => {
                    self.activate_quick_jump_cursor(w, cx);
                    return true;
                }
                _ => return false,
            }
        }

        // Marker inline rename
        if self.editing_marker_id.is_some() {
            match key {
                "enter" => {
                    self.commit_rename_marker(w, cx);
                    return true;
                }
                "escape" => {
                    self.editing_marker_id = None;
                    self.focus_handle.focus(w, cx);
                    cx.notify();
                    return true;
                }
                _ => return false,
            }
        }

        // Inline Math editor keys
        if let Some(d) = &mut self.inline_math {
            match key {
                "enter" => {
                    self.commit_inline_math(shift, w, cx);
                    return true;
                }
                "escape" => {
                    self.close_inline_math(w, cx);
                    return true;
                }
                _ => {
                    d.error = None;
                    return false;
                }
            }
        }

        // Inline Canvas Text editor keys
        if self.inline_text.is_some() {
            match key {
                "escape" => {
                    self.cancel_inline_text(w, cx);
                    return true;
                }
                "enter" if !shift => {
                    self.commit_inline_text(w, cx);
                    return true;
                }
                _ => return false,
            }
        }

        // Let title / filter / PDF page inputs handle typing normally
        if self.any_input_focused(w, cx) {
            if key == "escape" {
                self.focus_handle.focus(w, cx);
                cx.notify();
                return true;
            }
            if key == "enter"
                && self.pdf.open
                && self.pdf_page_input.read(cx).focus_handle(cx).is_focused(w)
            {
                if let Ok(num) = self.pdf_page_input.read(cx).value().trim().parse::<u32>() {
                    self.pdf.page_index = num
                        .saturating_sub(1)
                        .min(self.pdf.page_count.saturating_sub(1));
                    self.request_pdf_visible_pages(w);
                    self.focus_handle.focus(w, cx);
                    cx.notify();
                }
                return true;
            }
            return false;
        }

        // PDF selection confirm/cancel
        if self.pdf.open && self.pdf.selection.is_some() {
            if key == "escape" {
                self.pdf.selection = None;
                cx.notify();
                return true;
            }
            if key == "enter" && !self.read_only {
                self.trigger_pdf_crop(shift, cx);
                return true;
            }
        }

        // Canvas-level Escape hierarchy
        if key == "escape" {
            if self.dock_menu.is_some() {
                self.dock_menu = None;
                cx.notify();
                return true;
            }
            if let Some(scan) = self.active_scan.take() {
                self.ocr.cancel(&scan.job_id);
                cx.notify();
                return true;
            }
            if self.tool == ToolKind::Pin || self.tool == ToolKind::Math {
                self.tool = ToolKind::Pen;
                cx.notify();
                return true;
            }
            if !self.selected_ids.is_empty() {
                self.selected_ids.clear();
                cx.notify();
                return true;
            }
            self.finish_and_close(false, w, cx);
            return true;
        }

        if self.read_only {
            return false;
        }

        if mod_cmd {
            match lower.as_str() {
                "z" if shift => {
                    self.redo(cx);
                    return true;
                }
                "z" => {
                    self.undo(cx);
                    return true;
                }
                "y" => {
                    self.redo(cx);
                    return true;
                }
                "a" => {
                    self.selected_ids = self
                        .scene
                        .elements
                        .iter()
                        .filter(|e| !e.is_deleted)
                        .map(|e| e.id.clone())
                        .collect();
                    self.tool = ToolKind::Select;
                    cx.notify();
                    return true;
                }
                "d" => {
                    self.duplicate_selected(cx);
                    return true;
                }
                "c" => {
                    self.copy_selection_to_clipboard(cx);
                    return true;
                }
                "x" => {
                    self.copy_selection_to_clipboard(cx);
                    self.delete_selected(cx);
                    return true;
                }
                "v" => {
                    self.paste_from_clipboard(w, cx);
                    return true;
                }
                "m" => {
                    self.open_inline_math(None, None, w, cx);
                    return true;
                }
                "o" if shift => {
                    let next = if self.tool == ToolKind::MagicLasso {
                        ToolKind::Pen
                    } else {
                        ToolKind::MagicLasso
                    };
                    self.select_tool(next, w, cx);
                    return true;
                }
                "=" | "+" => {
                    self.zoom_around(self.zoom + 0.15, None, cx);
                    return true;
                }
                "-" => {
                    self.zoom_around(self.zoom - 0.15, None, cx);
                    return true;
                }
                "0" => {
                    self.reset_fit_zoom(cx);
                    return true;
                }
                _ => return false,
            }
        }

        // Single-key tools & canvas manipulation
        if !e.keystroke.modifiers.alt {
            match lower.as_str() {
                "v" => {
                    self.select_tool(ToolKind::Select, w, cx);
                    return true;
                }
                "h" => {
                    self.select_tool(ToolKind::Hand, w, cx);
                    return true;
                }
                "p" => {
                    self.select_tool(ToolKind::Pen, w, cx);
                    return true;
                }
                "k" => {
                    self.select_tool(ToolKind::MagicLasso, w, cx);
                    return true;
                }
                "e" => {
                    self.select_tool(ToolKind::Eraser, w, cx);
                    return true;
                }
                "r" => {
                    self.select_tool(ToolKind::Shape(ShapeKind::Rectangle), w, cx);
                    return true;
                }
                "o" => {
                    self.select_tool(ToolKind::Shape(ShapeKind::Ellipse), w, cx);
                    return true;
                }
                "d" => {
                    self.select_tool(ToolKind::Shape(ShapeKind::Diamond), w, cx);
                    return true;
                }
                "a" => {
                    self.select_tool(ToolKind::Shape(ShapeKind::Arrow), w, cx);
                    return true;
                }
                "l" => {
                    self.select_tool(ToolKind::Shape(ShapeKind::Line), w, cx);
                    return true;
                }
                "t" => {
                    self.select_tool(ToolKind::Text, w, cx);
                    return true;
                }
                "b" => {
                    let next = if self.tool == ToolKind::Pin {
                        ToolKind::Pen
                    } else {
                        ToolKind::Pin
                    };
                    self.select_tool(next, w, cx);
                    return true;
                }
                "m" | "=" => {
                    self.open_inline_math(None, None, w, cx);
                    return true;
                }
                "backspace" | "delete" if !self.selected_ids.is_empty() => {
                    self.delete_selected(cx);
                    return true;
                }
                "enter" if self.selected_ids.len() == 1 => {
                    let sid = self.selected_ids.iter().next().unwrap().clone();
                    if let Some(el) = self.scene.elements.iter().find(|e| e.id == sid).cloned() {
                        if el.formula().is_some() {
                            self.open_inline_math(Some(el), None, w, cx);
                            return true;
                        }
                        if el.kind == "text" {
                            self.open_inline_text(Some(el.id), PointF::new(el.x, el.y), w, cx);
                            return true;
                        }
                    }
                    return false;
                }
                "up" | "down" | "left" | "right" if !self.selected_ids.is_empty() => {
                    let step = if shift { 10.0 } else { 2.0 };
                    let (dx, dy) = match lower.as_str() {
                        "up" => (0.0, -step),
                        "down" => (0.0, step),
                        "left" => (-step, 0.0),
                        _ => (step, 0.0),
                    };
                    self.push_history();
                    let mut nudged_math = false;
                    for el in &mut self.scene.elements {
                        if self.selected_ids.contains(&el.id) {
                            if el.formula().is_some() {
                                nudged_math = true;
                            }
                            el.x += dx;
                            el.y += dy;
                            el.version += 1;
                        }
                    }
                    if nudged_math {
                        self.schedule_math_recalc(cx);
                    }
                    cx.notify();
                    return true;
                }
                "space" => {
                    self.space_held = true;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn copy_selection_to_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.selected_ids.is_empty() {
            return;
        }
        self.clipboard_elements = self
            .scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted && self.selected_ids.contains(&e.id))
            .map(|e| {
                let file = e
                    .file_id
                    .as_ref()
                    .and_then(|fid| self.scene.files.get(fid))
                    .cloned();
                (e.clone(), file)
            })
            .collect();
        let text_joined: String = self
            .clipboard_elements
            .iter()
            .filter_map(|(e, _)| {
                if e.kind == "text" {
                    Some(e.text.as_str())
                } else {
                    e.formula()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !text_joined.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text_joined));
        }
    }

    fn paste_from_clipboard(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            for entry in item.entries() {
                if let ClipboardEntry::Image(img) = entry {
                    let mime = match img.format {
                        ImageFormat::Jpeg => "image/jpeg",
                        ImageFormat::Webp => "image/webp",
                        ImageFormat::Gif => "image/gif",
                        _ => "image/png",
                    };
                    if let Ok(dyn_img) = image::load_from_memory(&img.bytes) {
                        self.insert_raster_image_bytes(
                            &img.bytes,
                            mime,
                            dyn_img.width() as f32,
                            dyn_img.height() as f32,
                        );
                        cx.notify();
                        return;
                    }
                }
            }
            if !self.clipboard_elements.is_empty() {
                self.push_history();
                let mut new_ids = HashSet::new();
                let mut pasted_math = false;
                for (orig, file_opt) in self.clipboard_elements.clone() {
                    if orig.formula().is_some() {
                        pasted_math = true;
                    }
                    let mut el = orig;
                    el.id = Uuid::new_v4().simple().to_string();
                    el.x += 24.0;
                    el.y += 24.0;
                    if let Some(mut file) = file_opt {
                        let new_fid = Uuid::new_v4().simple().to_string();
                        file.id = new_fid.clone();
                        self.scene.files.insert(new_fid.clone(), file);
                        el.file_id = Some(new_fid);
                    }
                    new_ids.insert(el.id.clone());
                    self.scene.elements.push(el);
                }
                self.selected_ids = new_ids;
                self.tool = ToolKind::Select;
                if pasted_math {
                    self.schedule_math_recalc(cx);
                }
                cx.notify();
                return;
            }
            if let Some(text) = item.text()
                && !text.trim().is_empty()
            {
                let trimmed = text.trim();
                let y = (-self.scroll_y + 72.0).max(40.0);
                let (w, h) = measure_text_block(trimmed, 21.0, FontKind::Sans.code());
                self.push_history();
                let mut el = SheetElement::base("text", 48.0, y);
                el.text = trimmed.to_owned();
                el.font_size = 21.0;
                el.font_family = FontKind::Sans.code();
                el.width = w;
                el.height = h;
                self.selected_ids = HashSet::from([el.id.clone()]);
                self.scene.elements.push(el);
                self.tool = ToolKind::Select;
                cx.notify();
            }
        }
    }

    // -----------------------------------------------------------------------
    // GPU Canvas Element
    // -----------------------------------------------------------------------

    pub fn render_canvas_stage(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let entity = cx.entity().clone();

        let colors = crate::themes::active(cx);
        if self.colors != colors {
            self.colors = colors;
            self.image_cache.0.clear();
            let palette = PagePalette::new(colors);
            if self.pdf.palette != palette {
                self.pdf.palette = palette;
                self.pdf.page_cache.clear();
                self.pdf.pending.clear();
                self.pdf.error = None;
                self.request_pdf_visible_pages(w);
            }
        }
        self.image_cache.prepare(&self.scene, self.colors);

        if self.ocr_reveal.as_ref().is_some_and(|reveal| {
            cx.reduce_motion()
                || reveal
                    .started
                    .is_some_and(|start| start.elapsed() >= OCR_REVEAL_DURATION)
        }) {
            self.ocr_reveal = None;
        }
        let fade = self.ocr_reveal.as_mut().map(|reveal| {
            w.request_animation_frame();
            let started = reveal.started.get_or_insert_with(Instant::now);
            let t = (started.elapsed().as_secs_f32() / OCR_REVEAL_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });

        let view_state = entity.clone();
        let canvas_el = canvas(
            move |bounds, _w, cx| {
                view_state.update(cx, |s, _| {
                    if s.last_stage_bounds != bounds {
                        s.last_stage_bounds = bounds;
                        s.clamp_viewport();
                    }
                });
            },
            move |bounds, _, window, cx| {
                entity.update(cx, |s, cx| {
                    s.paint_canvas(bounds, window, cx);
                });
            },
        )
        .size_full();

        let cursor = if self.space_held
            || matches!(self.interaction, Some(DragInteraction::Pan { .. }))
        {
            CursorStyle::ClosedHand
        } else {
            match self.stylus_tool(self.hover_tablet).unwrap_or(self.tool) {
                ToolKind::Hand => CursorStyle::OpenHand,
                ToolKind::Text | ToolKind::Math => CursorStyle::IBeam,
                ToolKind::Pin | ToolKind::Shape(_) => CursorStyle::Crosshair,
                ToolKind::Select => CursorStyle::Arrow,
                ToolKind::Pen | ToolKind::MagicLasso | ToolKind::Eraser => CursorStyle::Crosshair,
            }
        };

        let mut stage = div()
            .id("sheet-stage-canvas")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(self.colors.wash)
            .cursor(cursor);
        for button in [
            MouseButton::Left,
            MouseButton::Right,
            MouseButton::Middle,
            MouseButton::Navigate(NavigationDirection::Back),
            MouseButton::Navigate(NavigationDirection::Forward),
        ] {
            stage = stage
                .on_mouse_down(button, cx.listener(Self::handle_stage_mouse_down))
                .on_mouse_up(button, cx.listener(Self::handle_stage_button_up))
                .on_mouse_up_out(button, cx.listener(Self::handle_stage_button_up));
        }
        stage
            .on_mouse_move(cx.listener(Self::handle_stage_mouse_move))
            .on_mouse_exit(cx.listener(|s, _, _, cx| {
                s.hover_scene = None;
                s.hover_tablet = TabletSample::default();
                cx.notify();
            }))
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| s.handle_stage_scroll(e, cx)))
            .on_pinch(cx.listener(|s, e: &PinchEvent, _, cx| s.handle_stage_pinch(e, cx)))
            .child(canvas_el)
            .when_some(fade, |stage, opacity| {
                stage
                    .child(Self::render_ocr_layer(cx, true, 1.0 - opacity))
                    .child(Self::render_ocr_layer(cx, false, opacity))
            })
            .children(self.render_canvas_overlays(cx))
    }

    fn render_ocr_layer(cx: &Context<Self>, outgoing: bool, opacity: f32) -> Div {
        let view = cx.entity().clone();
        div().absolute().inset_0().opacity(opacity).child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    view.update(cx, |s, cx| {
                        let Some(reveal) = &s.ocr_reveal else { return };
                        let vp = ViewportTransform {
                            stage_bounds: bounds,
                            ..s.viewport()
                        };
                        window.with_content_mask(
                            Some(ContentMask {
                                bounds: vp.paper_clip(),
                            }),
                            |window| {
                                let elements = if outgoing {
                                    &reveal.strokes
                                } else {
                                    &s.scene.elements
                                };
                                for el in elements {
                                    if outgoing
                                        || (!el.is_deleted && reveal.result_ids.contains(&el.id))
                                    {
                                        s.paint_element(el, &vp, false, false, window, cx);
                                    }
                                }
                            },
                        );
                    });
                },
            )
            .size_full(),
        )
    }

    fn paint_canvas(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let vp = ViewportTransform {
            stage_bounds: bounds,
            scroll_x: self.scroll_x,
            scroll_y: self.scroll_y,
            zoom: self.zoom,
        };
        let paper_x = vp.paper_origin_x();
        let paper_y = vp.paper_origin_y();
        let paper_w = SHEET_WIDTH * vp.zoom;
        let stage_bot = f32::from(bounds.bottom());
        let paper_vis_top = paper_y.max(f32::from(bounds.top()));
        let paper_vis_h = (stage_bot - paper_vis_top + 12.0).max(0.0);

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Subtle desk drop shadow + crisp A4 paper sheet
            let paper_rect = Bounds::new(
                point(px(paper_x), paper_vis_top.into()),
                size(px(paper_w), px(paper_vis_h)),
            );
            window.paint_quad(PaintQuad {
                bounds: Bounds::new(
                    point(px(paper_x - 1.0), px(paper_vis_top - 1.0)),
                    size(px(paper_w + 2.0), px(paper_vis_h + 2.0)),
                ),
                corner_radii: Corners::all(px(2.0)),
                background: self.colors.line.into(),
                border_widths: Edges::default(),
                border_color: transparent_black(),
                border_style: BorderStyle::Solid,
            });
            window.paint_quad(fill(paper_rect, self.colors.paper));

            let clip_paper = vp.paper_clip();
            window.with_content_mask(Some(ContentMask { bounds: clip_paper }), |window| {
                self.paint_paper_pattern(&vp, bounds, window, cx);

                if let Some(scan) = &self.active_scan {
                    let t = (scan.started.elapsed().as_secs_f32() / 0.46).min(1.0);
                    let intensity = if cx.reduce_motion() {
                        0.70
                    } else {
                        if t < 1.0 {
                            window.request_animation_frame();
                        }
                        0.70 * (1.0 - (1.0 - t).powi(3)) + 0.30 * (std::f32::consts::PI * t).sin()
                    };
                    Self::paint_ocr_glow(scan.bounds, &vp, intensity, window);
                } else if let Some(reveal) = &self.ocr_reveal
                    && let Some(started) = reveal.started
                {
                    let t = (started.elapsed().as_secs_f32() / OCR_REVEAL_DURATION.as_secs_f32())
                        .min(1.0);
                    Self::paint_ocr_glow(reveal.bounds, &vp, (1.0 - t).powi(2), window);
                }

                let view_top = vp.window_to_scene(bounds.origin).y - 80.0;
                let view_bot = vp.window_to_scene(bounds.bottom_left()).y + 80.0;

                // Subtle marker-to-marker math scope dividers across the paper
                let left_x = paper_x;
                let right_x = paper_x + paper_w;
                for m in &self.scene.markers {
                    let my = m.y as f32;
                    if my < view_top || my > view_bot {
                        continue;
                    }
                    let hex = self
                        .marker_tree
                        .by_id
                        .get(&m.id)
                        .map(|n| n.effective_color.as_str())
                        .or(m.color.as_deref())
                        .unwrap_or(MARKER_COLORS[0].0);
                    let rgb_u32 = parse_hex_rgb(hex);
                    let r = ((rgb_u32 >> 16) & 0xff) as f32 / 255.0;
                    let g = ((rgb_u32 >> 8) & 0xff) as f32 / 255.0;
                    let b = (rgb_u32 & 0xff) as f32 / 255.0;
                    let flashed = self.flash_marker.as_ref().is_some_and(|(id, t)| {
                        id == &m.id && t.elapsed() < Duration::from_millis(1600)
                    });
                    let alpha = if flashed { 0.42 } else { 0.16 };
                    let py = vp.paper_origin_y() + my * vp.zoom;
                    let mut pb = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(5.0)]);
                    pb.move_to(point(px(left_x + 14.0), px(py)));
                    pb.line_to(point(px(right_x - 14.0), px(py)));
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, Rgba { r, g, b, a: alpha });
                    }
                }

                let erase_hits: Option<&HashSet<String>> = match &self.interaction {
                    Some(DragInteraction::Erase {
                        hit_ids,
                        mode: EraserMode::WholeStroke,
                        ..
                    }) => Some(hit_ids),
                    _ => None,
                };
                let lasso_hits: Option<HashSet<&str>> = match &self.interaction {
                    Some(DragInteraction::Lasso { captured, .. }) => {
                        Some(captured.iter().map(String::as_str).collect())
                    }
                    _ => None,
                };

                for el in &self.scene.elements {
                    if el.is_deleted
                        || self
                            .ocr_reveal
                            .as_ref()
                            .is_some_and(|reveal| reveal.result_ids.contains(&el.id))
                    {
                        continue;
                    }
                    let b = element_bounds(el);
                    if b.bottom < view_top || b.top > view_bot {
                        continue;
                    }
                    let dimmed = erase_hits.is_some_and(|set| set.contains(&el.id));
                    let lassoed = lasso_hits
                        .as_ref()
                        .is_some_and(|ids| ids.contains(el.id.as_str()));
                    self.paint_element(el, &vp, dimmed, lassoed, window, cx);
                }

                // Live interaction previews
                self.paint_live_interaction(&vp, window);

                // Selection box + 8 resize handles
                if !self.selected_ids.is_empty()
                    && self.ocr_reveal.is_none()
                    && !matches!(self.interaction, Some(DragInteraction::Marquee { .. }))
                {
                    self.paint_selection_overlay(&vp, window);
                }
            });

            // Custom Eraser / Pen Nib / Lasso hover cursor (with Wacom eraser-end auto feedback)
            if let Some(hp) = self.hover_scene {
                let win_p = vp.scene_to_window(hp);
                let tablet = self.hover_tablet;
                let stylus_tool = self.stylus_tool(tablet);
                let hover_tool = stylus_tool.unwrap_or(self.tool);
                if (hover_tool == ToolKind::Eraser && self.interaction.is_none())
                    || matches!(self.interaction, Some(DragInteraction::Erase { .. }))
                {
                    let r = self.eraser_size;
                    let mut pb = PathBuilder::stroke(px(1.5));
                    add_circle_path(&mut pb, win_p, r);
                    if let Ok(path) = pb.build() {
                        let ring_col = if stylus_tool == Some(ToolKind::Eraser) {
                            self.colors.red.opacity(0.784)
                        } else {
                            self.colors.ink.opacity(0.69)
                        };
                        window.paint_path(path, ring_col);
                    }
                } else if hover_tool == ToolKind::Pen && self.interaction.is_none() {
                    let nib_r = (self.active_ink_width() * vp.zoom * 0.5).clamp(2.2, 22.0);
                    let col = self.canvas_ink(self.active_ink_color(), 4.5).opacity(0.66);
                    let mut pb = PathBuilder::stroke(px(1.15));
                    add_circle_path(&mut pb, win_p, nib_r);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, col);
                    }
                    if tablet.stylus_active {
                        window.paint_quad(PaintQuad {
                            bounds: Bounds::centered_at(win_p, size(px(2.4), px(2.4))),
                            corner_radii: Corners::all(px(1.2)),
                            background: col.into(),
                            border_widths: Edges::default(),
                            border_color: transparent_black(),
                            border_style: BorderStyle::Solid,
                        });
                    }
                } else if hover_tool == ToolKind::MagicLasso && self.interaction.is_none() {
                    window.paint_quad(PaintQuad {
                        bounds: Bounds::centered_at(win_p, size(px(7.0), px(7.0))),
                        corner_radii: Corners::all(px(3.5)),
                        background: self.colors.red.opacity(0.816).into(),
                        border_widths: Edges::all(px(1.2)),
                        border_color: self.colors.paper.into(),
                        border_style: BorderStyle::Solid,
                    });
                }
            }
        });
    }

    fn paint_ocr_glow(bounds: RectF, vp: &ViewportTransform, intensity: f32, w: &mut Window) {
        let region = bounds.expand(9.0 / vp.zoom);
        let glow = Bounds::from_corners(
            vp.scene_to_window(PointF::new(region.left, region.top)),
            vp.scene_to_window(PointF::new(region.right, region.bottom)),
        );
        if !glow.dilate(px(16.0)).intersects(&vp.stage_bounds) {
            return;
        }
        let corners = Corners::all(px(11.0));
        w.paint_drop_shadows(
            glow,
            corners,
            &[BoxShadow::new(
                px(0.0),
                px(0.0),
                rgb(0x8e9ae9).opacity(0.28 * intensity).into(),
            )
            .blur_radius(px(15.0))],
        );
        w.paint_quad(
            fill(
                glow,
                linear_gradient(
                    125.0,
                    linear_color_stop(rgb(0x96a6f1).opacity(0.26 * intensity), 0.0),
                    linear_color_stop(rgb(0xc0adf0).opacity(0.13 * intensity), 1.0),
                ),
            )
            .corner_radii(corners),
        );
    }

    fn paint_paper_pattern(
        &self,
        vp: &ViewportTransform,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view_top = vp.window_to_scene(bounds.origin).y.max(0.0);
        let view_bot = vp
            .window_to_scene(bounds.bottom_left())
            .y
            .max(view_top + 100.0);
        let left_x = vp.paper_origin_x();
        let right_x = left_x + SHEET_WIDTH * vp.zoom;

        match self.scene.paper {
            PaperStyle::Blank => {}
            PaperStyle::Dots => {
                let step = 20.0f32;
                let dot_r = (0.95 * vp.zoom).clamp(0.75, 1.5);
                let mut sy = (view_top / step).floor() * step;
                while sy <= view_bot {
                    if sy >= 0.0 {
                        let py = vp.paper_origin_y() + sy * vp.zoom;
                        let mut sx = 20.0f32;
                        while sx <= SHEET_WIDTH - 6.0 {
                            let px_x = left_x + sx * vp.zoom;
                            window.paint_quad(fill(
                                Bounds::centered_at(
                                    point(px(px_x), px(py)),
                                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                                ),
                                self.colors.dim.opacity(0.52),
                            ));
                            sx += step;
                        }
                    }
                    sy += step;
                }
            }
            PaperStyle::Grid => {
                let step = 20.0f32;
                let mut sx = 0.0f32;
                let top_y = vp.paper_origin_y().max(f32::from(bounds.top()));
                let vis_h = (f32::from(bounds.bottom()) - top_y).max(0.0);
                while sx <= SHEET_WIDTH {
                    let px_x = left_x + sx * vp.zoom;
                    let col = if (sx as i32) % 100 == 0 {
                        self.colors.line
                    } else {
                        self.colors.line.opacity(0.55)
                    };
                    window.paint_quad(fill(
                        Bounds::new(point(px(px_x), px(top_y)), size(px(1.0), px(vis_h))),
                        col,
                    ));
                    sx += step;
                }
                let mut sy = (view_top / step).floor() * step;
                while sy <= view_bot {
                    if sy >= 0.0 {
                        let py = vp.paper_origin_y() + sy * vp.zoom;
                        let col = if (sy.round() as i32) % 100 == 0 {
                            self.colors.line
                        } else {
                            self.colors.line.opacity(0.55)
                        };
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left_x), px(py)),
                                size(px(right_x - left_x), px(1.0)),
                            ),
                            col,
                        ));
                    }
                    sy += step;
                }
            }
            PaperStyle::Ruled => {
                let step = 28.0f32;
                let mut sy = ((view_top / step).floor() * step).max(step);
                while sy <= view_bot {
                    let py = vp.paper_origin_y() + sy * vp.zoom;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(left_x), px(py)),
                            size(px(right_x - left_x), px(1.0)),
                        ),
                        self.colors.line,
                    ));
                    sy += step;
                }
                let margin_x = left_x + 64.0 * vp.zoom;
                let top_y = vp.paper_origin_y().max(f32::from(bounds.top()));
                let vis_h = (f32::from(bounds.bottom()) - top_y).max(0.0);
                window.paint_quad(fill(
                    Bounds::new(point(px(margin_x), px(top_y)), size(px(1.0), px(vis_h))),
                    self.colors.red.opacity(0.30),
                ));
            }
        }

        // Subtle A4 page-break dashed lines & "Strona N" whisper labels
        let first_p = (view_top / PAGE_HEIGHT).floor().max(1.0) as u32;
        let last_p = ((view_bot / PAGE_HEIGHT).ceil().max(1.0) as u32).min(200);
        for p in first_p..=last_p {
            let py = vp.paper_origin_y() + (p as f32 * PAGE_HEIGHT) * vp.zoom;
            let mut pb = PathBuilder::stroke(px(1.0)).dash_array(&[px(5.0), px(6.0)]);
            pb.move_to(point(px(left_x + 14.0), px(py)));
            pb.line_to(point(px(right_x - 14.0), px(py)));
            if let Ok(path) = pb.build() {
                window.paint_path(path, self.colors.line);
            }
            let lbl: SharedString = format!("Strona {}", p + 1).into();
            let font = Font {
                family: APP_FONT_SANS.into(),
                weight: FontWeight::MEDIUM,
                ..Default::default()
            };
            let shaped = window.text_system().shape_line(
                lbl.clone(),
                px(11.0),
                &[TextRun {
                    len: lbl.len(),
                    font,
                    color: self.colors.dim.into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            let tx = px(right_x - 14.0) - shaped.width;
            let _ = shaped.paint(
                point(tx, px(py + 4.0)),
                px(15.0),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }

    pub(super) fn canvas_ink(&self, hex: &str, minimum: f32) -> Rgba {
        if hex == "#262423" {
            return self.colors.ink;
        }
        let color = rgb(parse_hex_rgb(hex));
        super::contrasting_ink(color, self.colors, minimum)
    }

    fn paint_element(
        &self,
        el: &SheetElement,
        vp: &ViewportTransform,
        dimmed: bool,
        lassoed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let opacity = if dimmed {
            0.22
        } else {
            (el.opacity / 100.0).clamp(0.05, 1.0)
        };
        let contrast = if el.is_highlighter() { 1.8 } else { 4.5 };
        let stroke_col: Hsla = self
            .canvas_ink(&el.stroke_color, contrast)
            .opacity(opacity)
            .into();

        let fill = parse_hex_color(&el.background_color).map(|(r, g, b)| {
            let alpha = if Hsla::from(self.colors.paper).l < 0.5 {
                opacity * 0.24
            } else {
                opacity
            };
            Rgba {
                r: f32::from(r) / 255.0,
                g: f32::from(g) / 255.0,
                b: f32::from(b) / 255.0,
                a: alpha,
            }
        });

        match el.kind.as_str() {
            "freedraw" => {
                let pts = element_scene_points(el);
                let local: Vec<[f32; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
                let outline = build_ink_outline(&local, &el.pressures, el.stroke_width, el.nib());
                if outline.len() < 3 {
                    return;
                }
                let win_pts: Vec<Point<Pixels>> = outline
                    .into_iter()
                    .map(|p| vp.scene_to_window(PointF::new(p[0], p[1])))
                    .collect();

                if lassoed {
                    let mut glow = PathBuilder::stroke(px(5.0 * vp.zoom));
                    glow.add_polygon(&win_pts, true);
                    if let Ok(path) = glow.build() {
                        window.paint_path(path, self.colors.red.opacity(0.227));
                    }
                }

                let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }));
                pb.add_polygon(&win_pts, true);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, stroke_col);
                }
            }
            "rectangle" => {
                let b = vp.scene_rect_to_stage(element_bounds(el));
                let wb = Bounds::new(
                    point(
                        b.origin.x + self.last_stage_bounds.origin.x,
                        b.origin.y + self.last_stage_bounds.origin.y,
                    ),
                    b.size,
                );
                let r = (f32::from(wb.size.width)
                    .min(f32::from(wb.size.height))
                    .min(16.0 * vp.zoom))
                    * 0.14;
                if let Some(fill_col) = fill {
                    window.paint_quad(PaintQuad {
                        bounds: wb,
                        corner_radii: Corners::all(px(r)),
                        background: fill_col.into(),
                        border_widths: Edges::default(),
                        border_color: transparent_black(),
                        border_style: BorderStyle::Solid,
                    });
                }
                let mut pb = stroked_path_builder(el.stroke_width * vp.zoom, el.stroke_style);
                add_rounded_rect_path(&mut pb, wb, r);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, stroke_col);
                }
            }
            "ellipse" => {
                let b = element_bounds(el);
                let tl = vp.scene_to_window(PointF::new(b.left, b.top));
                let br = vp.scene_to_window(PointF::new(b.right, b.bottom));
                let wb = Bounds::from_corners(tl, br);
                if let Some(fill_col) = fill {
                    let mut fp = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                        fill_rule: FillRule::NonZero,
                    }));
                    add_ellipse_path(&mut fp, wb);
                    if let Ok(path) = fp.build() {
                        window.paint_path(path, fill_col);
                    }
                }
                let mut pb = stroked_path_builder(el.stroke_width * vp.zoom, el.stroke_style);
                add_ellipse_path(&mut pb, wb);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, stroke_col);
                }
            }
            "diamond" => {
                let b = element_bounds(el);
                let pts = [
                    vp.scene_to_window(PointF::new(b.cx(), b.top)),
                    vp.scene_to_window(PointF::new(b.right, b.cy())),
                    vp.scene_to_window(PointF::new(b.cx(), b.bottom)),
                    vp.scene_to_window(PointF::new(b.left, b.cy())),
                ];
                if let Some(fill_col) = fill {
                    let mut fp = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                        fill_rule: FillRule::NonZero,
                    }));
                    fp.add_polygon(&pts, true);
                    if let Ok(path) = fp.build() {
                        window.paint_path(path, fill_col);
                    }
                }
                let mut pb = stroked_path_builder(el.stroke_width * vp.zoom, el.stroke_style);
                pb.add_polygon(&pts, true);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, stroke_col);
                }
            }
            "line" | "arrow" => {
                let pts = element_scene_points(el);
                if pts.len() < 2 {
                    return;
                }
                let win_pts: Vec<Point<Pixels>> =
                    pts.iter().map(|&p| vp.scene_to_window(p)).collect();
                let mut pb = stroked_path_builder(el.stroke_width * vp.zoom, el.stroke_style);
                pb.move_to(win_pts[0]);
                for &p in &win_pts[1..] {
                    pb.line_to(p);
                }
                if let Ok(path) = pb.build() {
                    window.paint_path(path, stroke_col);
                }
                if el.kind == "arrow" {
                    let prev = pts[pts.len() - 2];
                    let tip = pts[pts.len() - 1];
                    let angle = (tip.y - prev.y).atan2(tip.x - prev.x);
                    let head_len = (el.stroke_width * 3.5 + 8.0).clamp(10.0, 22.0);
                    let spread = 0.48f32;
                    let a_l = vp.scene_to_window(PointF::new(
                        tip.x - head_len * (angle - spread).cos(),
                        tip.y - head_len * (angle - spread).sin(),
                    ));
                    let a_tip = vp.scene_to_window(tip);
                    let a_r = vp.scene_to_window(PointF::new(
                        tip.x - head_len * (angle + spread).cos(),
                        tip.y - head_len * (angle + spread).sin(),
                    ));
                    let mut apb =
                        stroked_path_builder(el.stroke_width * vp.zoom, StrokeStyle::Solid);
                    apb.move_to(a_l);
                    apb.line_to(a_tip);
                    apb.line_to(a_r);
                    if let Ok(path) = apb.build() {
                        window.paint_path(path, stroke_col);
                    }
                }
            }
            "text" => {
                // Skip painting the underlying text if it's currently open inside the inline text editor
                if self
                    .inline_text
                    .as_ref()
                    .and_then(|d| d.element_id.as_deref())
                    == Some(&el.id)
                {
                    return;
                }
                let fk = FontKind::from_code(el.font_family);
                let font = Font {
                    family: fk.gpui_family().into(),
                    ..Default::default()
                };
                let scaled_fs = px((el.font_size * vp.zoom).max(8.0));
                let line_h = px(el.font_size * 1.28 * vp.zoom);
                let mut cur_y = el.y;
                for raw_line in el.text.split('\n') {
                    let clean: SharedString = raw_line.trim_end_matches('\r').to_owned().into();
                    let origin = vp.scene_to_window(PointF::new(el.x, cur_y));
                    if !clean.is_empty() {
                        let shaped = window.text_system().shape_line(
                            clean.clone(),
                            scaled_fs,
                            &[TextRun {
                                len: clean.len(),
                                font: font.clone(),
                                color: stroke_col,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }],
                            None,
                        );
                        let _ = shaped.paint(origin, line_h, TextAlign::Left, None, window, cx);
                    }
                    cur_y += el.font_size * 1.28;
                }
            }
            "image" => {
                if let Some(fid) = &el.file_id
                    && let Some(Some(render_img)) = self.image_cache.0.get(fid)
                {
                    let tl = vp.scene_to_window(PointF::new(el.x, el.y));
                    let br = vp.scene_to_window(PointF::new(el.x + el.width, el.y + el.height));
                    let ib = Bounds::from_corners(tl, br);
                    let _ = window.paint_image(
                        ib,
                        ib,
                        Corners::all(px(if el.formula().is_some() {
                            10.0 * vp.zoom
                        } else {
                            4.0
                        })),
                        render_img.clone(),
                        0,
                        false,
                    );
                }
            }
            _ => {}
        }
    }

    fn paint_live_interaction(&self, vp: &ViewportTransform, window: &mut Window) {
        let Some(inter) = &self.interaction else {
            return;
        };
        match inter {
            DragInteraction::DrawStroke {
                samples,
                raw_last,
                nib,
                color,
                width,
                opacity,
                snapped,
                ..
            } => {
                let preview = if *snapped && samples.len() >= 2 {
                    straight_samples(samples[0], *raw_last)
                } else {
                    samples.clone()
                };
                if preview.is_empty() {
                    return;
                }
                let pts: Vec<[f32; 2]> = preview.iter().map(|s| [s.x, s.y]).collect();
                let pres: Vec<f32> = preview.iter().map(|s| s.pressure).collect();
                let outline = build_ink_outline(&pts, &pres, *width, *nib);
                if outline.len() < 3 {
                    return;
                }
                let win_pts: Vec<Point<Pixels>> = outline
                    .into_iter()
                    .map(|p| vp.scene_to_window(PointF::new(p[0], p[1])))
                    .collect();
                let contrast = if *nib == NibKind::Highlighter {
                    1.8
                } else {
                    4.5
                };
                let col: Hsla = self
                    .canvas_ink(color, contrast)
                    .opacity((*opacity / 100.0).clamp(0.05, 1.0))
                    .into();
                let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }));
                pb.add_polygon(&win_pts, true);
                if let Ok(path) = pb.build() {
                    window.paint_path(path, col);
                }
            }
            DragInteraction::Lasso { points, .. } => {
                if points.len() >= 2 {
                    let win_pts: Vec<Point<Pixels>> =
                        points.iter().map(|&p| vp.scene_to_window(p)).collect();
                    if win_pts.len() >= 3 {
                        let mut fill_pb =
                            PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                                fill_rule: FillRule::NonZero,
                            }));
                        fill_pb.add_polygon(&win_pts, true);
                        if let Ok(path) = fill_pb.build() {
                            window.paint_path(path, self.colors.red.opacity(0.078));
                        }
                    }
                    let mut pb = PathBuilder::stroke(px(1.5));
                    pb.move_to(win_pts[0]);
                    for &p in &win_pts[1..] {
                        pb.line_to(p);
                    }
                    if win_pts.len() >= 3 {
                        pb.line_to(win_pts[0]);
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, self.colors.red.opacity(0.847));
                    }
                    if let Some(&tip) = win_pts.last() {
                        window.paint_quad(PaintQuad {
                            bounds: Bounds::centered_at(tip, size(px(8.0), px(8.0))),
                            corner_radii: Corners::all(px(4.0)),
                            background: self.colors.red.into(),
                            border_widths: Edges::all(px(1.5)),
                            border_color: self.colors.paper.into(),
                            border_style: BorderStyle::Solid,
                        });
                    }
                }
            }
            DragInteraction::Erase {
                scene_pts,
                mode: EraserMode::SplitPath,
                radius_px,
                ..
            } => {
                if !scene_pts.is_empty() {
                    let win_pts: Vec<Point<Pixels>> =
                        scene_pts.iter().map(|&p| vp.scene_to_window(p)).collect();
                    let mut pb = PathBuilder::stroke(px(radius_px * 2.0)).with_style(
                        PathStyle::Stroke(StrokeOptions {
                            line_width: radius_px * 2.0,
                            line_cap: LineCap::Round,
                            line_join: LineJoin::Round,
                            miter_limit: 4.0,
                        }),
                    );
                    pb.move_to(win_pts[0]);
                    for &p in &win_pts[1..] {
                        pb.line_to(p);
                    }
                    if win_pts.len() == 1 {
                        pb.line_to(point(win_pts[0].x + px(0.2), win_pts[0].y));
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, self.colors.paper.opacity(0.85));
                    }
                }
            }
            DragInteraction::DrawShape {
                kind,
                start,
                current,
                shift,
            } => {
                let end = if *shift && matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
                    snap_endpoint_angle(*start, *current)
                } else if *shift {
                    let dx = current.x - start.x;
                    let dy = current.y - start.y;
                    let side = dx.abs().max(dy.abs());
                    PointF::new(
                        start.x + side * if dx < 0.0 { -1.0 } else { 1.0 },
                        start.y + side * if dy < 0.0 { -1.0 } else { 1.0 },
                    )
                } else {
                    *current
                };
                let mut preview = SheetElement::base(
                    match kind {
                        ShapeKind::Rectangle => "rectangle",
                        ShapeKind::Ellipse => "ellipse",
                        ShapeKind::Diamond => "diamond",
                        ShapeKind::Arrow => "arrow",
                        ShapeKind::Line => "line",
                    },
                    start.x,
                    start.y,
                );
                if matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
                    preview.points = vec![[0.0, 0.0], [end.x - start.x, end.y - start.y]];
                } else {
                    let r = RectF::from_points(*start, end);
                    preview.x = r.left;
                    preview.y = r.top;
                    preview.width = r.width();
                    preview.height = r.height();
                    preview.background_color = self.shape_fill.clone();
                }
                preview.stroke_color = self.pen_color.clone();
                preview.stroke_width = self.pen_width;
                preview.stroke_style = self.shape_style;
                // Render preview cleanly
                let col: Hsla = self
                    .canvas_ink(&preview.stroke_color, 4.5)
                    .opacity(0.78)
                    .into();
                match kind {
                    ShapeKind::Line | ShapeKind::Arrow => {
                        let a = vp.scene_to_window(*start);
                        let b = vp.scene_to_window(end);
                        let mut pb = stroked_path_builder(
                            preview.stroke_width * vp.zoom,
                            preview.stroke_style,
                        );
                        pb.move_to(a);
                        pb.line_to(b);
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, col);
                        }
                    }
                    _ => {
                        let r = RectF::from_points(*start, end);
                        let wb = Bounds::from_corners(
                            vp.scene_to_window(PointF::new(r.left, r.top)),
                            vp.scene_to_window(PointF::new(r.right, r.bottom)),
                        );
                        let mut pb = stroked_path_builder(
                            preview.stroke_width * vp.zoom,
                            preview.stroke_style,
                        );
                        match kind {
                            ShapeKind::Rectangle => {
                                add_rounded_rect_path(&mut pb, wb, 8.0 * vp.zoom)
                            }
                            ShapeKind::Ellipse => add_ellipse_path(&mut pb, wb),
                            ShapeKind::Diamond => {
                                let pts = [
                                    vp.scene_to_window(PointF::new(r.cx(), r.top)),
                                    vp.scene_to_window(PointF::new(r.right, r.cy())),
                                    vp.scene_to_window(PointF::new(r.cx(), r.bottom)),
                                    vp.scene_to_window(PointF::new(r.left, r.cy())),
                                ];
                                pb.add_polygon(&pts, true);
                            }
                            _ => {}
                        }
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, col);
                        }
                    }
                }
            }
            DragInteraction::Marquee { start, current, .. } => {
                let r = RectF::from_points(*start, *current);
                let mb = Bounds::from_corners(
                    vp.scene_to_window(PointF::new(r.left, r.top)),
                    vp.scene_to_window(PointF::new(r.right, r.bottom)),
                );
                window.paint_quad(PaintQuad {
                    bounds: mb,
                    corner_radii: Corners::all(px(3.0)),
                    background: self.colors.red.opacity(0.078).into(),
                    border_widths: Edges::all(px(1.2)),
                    border_color: self.colors.red.opacity(0.667).into(),
                    border_style: BorderStyle::Solid,
                });
            }
            DragInteraction::MoveSelected { snap_x, snap_y, .. } => {
                if let Some(sx) = snap_x {
                    let x = vp.scene_to_window(PointF::new(*sx, 0.0)).x;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(x, vp.stage_bounds.top()),
                            size(px(1.0), vp.stage_bounds.size.height),
                        ),
                        self.colors.red.opacity(0.4),
                    ));
                }
                if let Some(sy) = snap_y {
                    let y = vp.scene_to_window(PointF::new(0.0, *sy)).y;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(vp.stage_bounds.left(), y),
                            size(vp.stage_bounds.size.width, px(1.0)),
                        ),
                        self.colors.red.opacity(0.4),
                    ));
                }
            }
            _ => {}
        }
    }

    fn paint_selection_overlay(&self, vp: &ViewportTransform, window: &mut Window) {
        let Some(b) = self.selection_bounds() else {
            return;
        };
        let tl = vp.scene_to_window(PointF::new(b.left, b.top));
        let br = vp.scene_to_window(PointF::new(b.right, b.bottom));
        let sb = Bounds::from_corners(
            point(tl.x - px(4.0), tl.y - px(4.0)),
            point(br.x + px(4.0), br.y + px(4.0)),
        );
        window.paint_quad(PaintQuad {
            bounds: sb,
            corner_radii: Corners::all(px(4.0)),
            background: transparent_black().into(),
            border_widths: Edges::all(px(1.5)),
            border_color: self.colors.red.opacity(0.722).into(),
            border_style: BorderStyle::Solid,
        });
        for hp in handle_points(sb) {
            window.paint_quad(PaintQuad {
                bounds: Bounds::centered_at(hp, size(px(8.0), px(8.0))),
                corner_radii: Corners::all(px(4.0)),
                background: self.colors.paper.into(),
                border_widths: Edges::all(px(1.5)),
                border_color: self.colors.red.into(),
                border_style: BorderStyle::Solid,
            });
        }
    }
}

// Pure Marker-to-Marker Math Scope Helpers

pub fn extract_definitions_in_scope(
    elements: &[SheetElement],
    markers: &[Marker],
    exclude_id: Option<&str>,
    above_y: f32,
) -> Vec<String> {
    let boundaries = sorted_marker_boundaries(markers);
    let target_scope = marker_scope_index(&boundaries, above_y);
    let mut cells: Vec<&SheetElement> = elements
        .iter()
        .filter(|e| {
            !e.is_deleted
                && e.formula().is_some()
                && marker_scope_index(&boundaries, e.y) == target_scope
        })
        .collect();
    cells.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)));
    let mut defs = Vec::new();
    for el in cells {
        if exclude_id == Some(el.id.as_str()) || el.y > above_y + 2.0 {
            continue;
        }
        let Some(f) = el.formula().map(str::trim) else {
            continue;
        };
        if let Some(eq_pos) = f.find(":=").or_else(|| f.find('=')) {
            let lhs = f[..eq_pos].trim();
            let valid = !lhs.is_empty()
                && lhs
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && lhs
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '(' | ')' | ',' | ' '));
            if valid && !defs.iter().any(|d| d == lhs) {
                defs.push(lhs.to_owned());
            }
        }
    }
    defs
}

pub fn scope_filtered_formulas_at(
    elements: &[SheetElement],
    markers: &[Marker],
    edit_id: Option<&str>,
    x: f32,
    y: f32,
    source: &str,
) -> (Vec<String>, usize) {
    let boundaries = sorted_marker_boundaries(markers);
    let target_scope = marker_scope_index(&boundaries, y);
    let mut lines: Vec<(Option<String>, f32, f32, String)> = elements
        .iter()
        .filter(|e| {
            !e.is_deleted
                && e.formula().is_some()
                && edit_id != Some(e.id.as_str())
                && marker_scope_index(&boundaries, e.y) == target_scope
        })
        .map(|e| {
            (
                Some(e.id.clone()),
                e.x,
                e.y,
                e.formula().unwrap_or("").to_owned(),
            )
        })
        .collect();
    let owned_edit = edit_id.map(str::to_owned);
    lines.push((owned_edit.clone(), x, y, source.to_owned()));
    lines.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.1.total_cmp(&b.1)));
    let target_idx = lines
        .iter()
        .position(|(id, _, _, src)| id == &owned_edit && src == source)
        .unwrap_or(lines.len() - 1);
    let formulas = lines.into_iter().map(|(_, _, _, s)| s).collect();
    (formulas, target_idx)
}

pub fn existing_formulas_above_in_scope(
    elements: &[SheetElement],
    markers: &[Marker],
    y_limit: f32,
) -> Vec<String> {
    let boundaries = sorted_marker_boundaries(markers);
    let target_scope = marker_scope_index(&boundaries, y_limit);
    let mut above: Vec<(f32, f32, String)> = elements
        .iter()
        .filter(|e| {
            !e.is_deleted
                && e.formula().is_some()
                && marker_scope_index(&boundaries, e.y) == target_scope
                && e.y <= y_limit + 8.0
        })
        .map(|e| (e.y, e.x, e.formula().unwrap_or("").to_owned()))
        .collect();
    above.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    above.into_iter().map(|(_, _, f)| f).collect()
}

pub fn scoped_formula_batches(
    elements: &[SheetElement],
    markers: &[Marker],
) -> Vec<(Vec<String>, Vec<String>)> {
    let boundaries = sorted_marker_boundaries(markers);
    let mut groups: BTreeMap<usize, Vec<(String, f32, f32, String)>> = BTreeMap::new();
    for el in elements {
        if !el.is_deleted
            && let Some(src) = el.formula()
        {
            let scope = marker_scope_index(&boundaries, el.y);
            groups
                .entry(scope)
                .or_default()
                .push((el.id.clone(), el.x, el.y, src.to_owned()));
        }
    }
    groups
        .into_values()
        .map(|mut cells| {
            cells.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.1.total_cmp(&b.1)));
            let ids = cells.iter().map(|c| c.0.clone()).collect();
            let formulas = cells.into_iter().map(|c| c.3).collect();
            (ids, formulas)
        })
        .collect()
}

// Helpers

pub fn measure_text_block(text: &str, font_size: f32, font_family: u8) -> (f32, f32) {
    let char_factor = match FontKind::from_code(font_family) {
        FontKind::Mono => 0.61,
        FontKind::Handwritten => 0.54,
        FontKind::Sans => 0.56,
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(4);
    let w = (max_chars as f32 * font_size * char_factor + 12.0).clamp(48.0, SHEET_WIDTH - 48.0);
    let h = (lines.len().max(1) as f32 * font_size * 1.28 + 4.0).max(font_size * 1.3);
    (w.round(), h.round())
}

fn handle_points(sb: Bounds<Pixels>) -> [Point<Pixels>; 8] {
    let cx = sb.origin.x + sb.size.width * 0.5;
    let cy = sb.origin.y + sb.size.height * 0.5;
    [
        point(sb.left(), sb.top()),
        point(cx, sb.top()),
        point(sb.right(), sb.top()),
        point(sb.right(), cy),
        point(sb.right(), sb.bottom()),
        point(cx, sb.bottom()),
        point(sb.left(), sb.bottom()),
        point(sb.left(), cy),
    ]
}

fn hit_test_resize_handle(b: RectF, pt: PointF, tol: f32) -> Option<HandlePos> {
    let pad = 4.0;
    let l = b.left - pad;
    let r = b.right + pad;
    let t = b.top - pad;
    let bot = b.bottom + pad;
    let cx = (l + r) * 0.5;
    let cy = (t + bot) * 0.5;
    let candidates = [
        (HandlePos::Nw, PointF::new(l, t)),
        (HandlePos::N, PointF::new(cx, t)),
        (HandlePos::Ne, PointF::new(r, t)),
        (HandlePos::E, PointF::new(r, cy)),
        (HandlePos::Se, PointF::new(r, bot)),
        (HandlePos::S, PointF::new(cx, bot)),
        (HandlePos::Sw, PointF::new(l, bot)),
        (HandlePos::W, PointF::new(l, cy)),
    ];
    for (kind, hp) in candidates {
        if (pt.x - hp.x).hypot(pt.y - hp.y) <= tol {
            return Some(kind);
        }
    }
    None
}

fn stroked_path_builder(width: f32, style: StrokeStyle) -> PathBuilder {
    let pb = PathBuilder::stroke(px(width.max(0.7))).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width.max(0.7),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
    }));
    match style {
        StrokeStyle::Solid => pb,
        StrokeStyle::Dashed => pb.dash_array(&[px(width * 3.0 + 4.0), px(width * 2.0 + 3.5)]),
        StrokeStyle::Dotted => pb.dash_array(&[px(0.5), px(width * 2.2 + 3.0)]),
    }
}

fn add_rounded_rect_path(pb: &mut PathBuilder, wb: Bounds<Pixels>, r: f32) {
    let x = f32::from(wb.origin.x);
    let y = f32::from(wb.origin.y);
    let w = f32::from(wb.size.width).max(1.0);
    let h = f32::from(wb.size.height).max(1.0);
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.5 {
        pb.move_to(point(px(x), px(y)));
        pb.line_to(point(px(x + w), px(y)));
        pb.line_to(point(px(x + w), px(y + h)));
        pb.line_to(point(px(x), px(y + h)));
        pb.close();
        return;
    }
    let k = r * 0.55228;
    pb.move_to(point(px(x + r), px(y)));
    pb.line_to(point(px(x + w - r), px(y)));
    pb.cubic_bezier_to(
        point(px(x + w), px(y + r)),
        point(px(x + w - r + k), px(y)),
        point(px(x + w), px(y + r - k)),
    );
    pb.line_to(point(px(x + w), px(y + h - r)));
    pb.cubic_bezier_to(
        point(px(x + w - r), px(y + h)),
        point(px(x + w), px(y + h - r + k)),
        point(px(x + w - r + k), px(y + h)),
    );
    pb.line_to(point(px(x + r), px(y + h)));
    pb.cubic_bezier_to(
        point(px(x), px(y + h - r)),
        point(px(x + r - k), px(y + h)),
        point(px(x), px(y + h - r + k)),
    );
    pb.line_to(point(px(x), px(y + r)));
    pb.cubic_bezier_to(
        point(px(x + r), px(y)),
        point(px(x), px(y + r - k)),
        point(px(x + r - k), px(y)),
    );
    pb.close();
}

fn add_ellipse_path(pb: &mut PathBuilder, wb: Bounds<Pixels>) {
    let cx = f32::from(wb.origin.x + wb.size.width * 0.5);
    let cy = f32::from(wb.origin.y + wb.size.height * 0.5);
    let rx = f32::from(wb.size.width * 0.5).max(0.5);
    let ry = f32::from(wb.size.height * 0.5).max(0.5);
    let kx = rx * 0.55228;
    let ky = ry * 0.55228;
    pb.move_to(point(px(cx), px(cy - ry)));
    pb.cubic_bezier_to(
        point(px(cx + rx), px(cy)),
        point(px(cx + kx), px(cy - ry)),
        point(px(cx + rx), px(cy - ky)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy + ry)),
        point(px(cx + rx), px(cy + ky)),
        point(px(cx + kx), px(cy + ry)),
    );
    pb.cubic_bezier_to(
        point(px(cx - rx), px(cy)),
        point(px(cx - kx), px(cy + ry)),
        point(px(cx - rx), px(cy + ky)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy - ry)),
        point(px(cx - rx), px(cy - ky)),
        point(px(cx - kx), px(cy - ry)),
    );
    pb.close();
}

fn add_circle_path(pb: &mut PathBuilder, center: Point<Pixels>, r: f32) {
    let b = Bounds::centered_at(center, size(px(r * 2.0), px(r * 2.0)));
    add_ellipse_path(pb, b);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formula_el(id: &str, x: f32, y: f32, expr: &str) -> SheetElement {
        let mut el = SheetElement::base("image", x, y);
        el.id = id.into();
        el.custom_data = Some(json!({ "formula": expr }));
        el
    }

    #[::core::prelude::v1::test]
    fn upgrades_saved_math_without_evaluating_it_again() {
        let value = MathEvalResult {
            input_latex: Some("2 + 2".into()),
            latex: Some("4".into()),
            ..Default::default()
        };
        let mut el = formula_el("math", 50.0, 100.0, "2 + 2");
        el.width = 180.0;
        el.height = 75.0;
        el.file_id = Some("old".into());
        el.custom_data = Some(json!({
            "formula": "2 + 2",
            "renderVersion": 5,
            "signature": serde_json::to_string(&value).unwrap(),
        }));
        let old_file = SceneFile {
            id: "old".into(),
            data_url: "data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"50\"/>".into(),
            mime_type: "image/svg+xml".into(),
            created: 0,
        };
        let scene = SheetScene {
            elements: vec![el],
            files: HashMap::from([(old_file.id.clone(), old_file)]),
            ..Default::default()
        };
        let encoded = STANDARD.encode(serde_json::to_vec(&scene).unwrap());
        let colors = crate::themes::selected("violet").1.into();
        let upgraded = PreparedSheet::from_attachment("Test", Some(&encoded), colors);
        let el = &upgraded.scene.elements[0];
        let (_, width, height) = formula_card_data_url("2 + 2", &value);
        assert_eq!((el.x, el.y), (50.0, 100.0));
        assert_eq!(
            (el.width, el.height),
            ((width * 1.5).round(), (height * 1.5).round())
        );
        assert_eq!(
            el.custom_data.as_ref().unwrap()["renderVersion"],
            MATH_RENDER_VERSION
        );
        assert!(upgraded.image_cache.0[el.file_id.as_ref().unwrap()].is_some());
    }

    #[::core::prelude::v1::test]
    fn marker_to_marker_math_scope_isolates_sections_and_falls_back_when_empty() {
        let elements = vec![
            formula_el("pre", 40.0, 50.0, "a = 1"),
            formula_el("z1_x", 40.0, 140.0, "x = 10"),
            formula_el("z1_r", 40.0, 190.0, "R = 4 kOhm"),
            formula_el("z1_k", 40.0, 230.0, "k = 7"),
            formula_el("z2_y", 40.0, 420.0, "x = 99"),
            formula_el("z2_q", 40.0, 460.0, "x + 1"),
        ];

        // 1. Without markers -> global top-to-bottom scope (deduplicating repeated symbol names)
        assert_eq!(
            extract_definitions_in_scope(&elements, &[], None, 480.0),
            vec!["a", "x", "R", "k"]
        );
        let global_batches = scoped_formula_batches(&elements, &[]);
        assert_eq!(global_batches.len(), 1);
        assert_eq!(global_batches[0].0.len(), 6);

        // 2. With markers at y=100 and y=380 -> 3 isolated sections: preamble, [100, 380), [380, +inf)
        let (m1, markers) = create_marker(&[], "Zadanie 1", None, 100.0, 24.0, Some("#484f86"));
        let (_m2, markers) = create_marker(&markers, "Zadanie 2", Some(&m1.id), 380.0, 24.0, None);

        assert_eq!(
            extract_definitions_in_scope(&elements, &markers, None, 250.0),
            vec!["x", "R", "k"]
        );
        assert_eq!(
            extract_definitions_in_scope(&elements, &markers, None, 450.0),
            vec!["x"]
        );
        assert_eq!(
            existing_formulas_above_in_scope(&elements, &markers, 460.0),
            vec!["x = 99", "x + 1"]
        );
        let (target_formulas, idx) =
            scope_filtered_formulas_at(&elements, &markers, Some("z2_q"), 40.0, 460.0, "x + 2");
        assert_eq!(target_formulas, vec!["x = 99", "x + 2"]);
        assert_eq!(idx, 1);

        let batches = scoped_formula_batches(&elements, &markers);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].0, vec!["pre"]);
        assert_eq!(batches[1].0, vec!["z1_x", "z1_r", "z1_k"]);
        assert_eq!(batches[2].0, vec!["z2_y", "z2_q"]);
    }
}
