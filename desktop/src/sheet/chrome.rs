//! Apple-class minimalist GPUI chrome for the native sheet canvas:
//! icon-first top bar, floating dock, rich animated tooltips, selection micro-bar,
//! inline math & text editors, nested TOC sidebar, PDF exercise drawer, and Spotlight jump.

use super::canvas_view::{
    APP_FONT_SANS, CanvasEditor, DockMenu, DragInteraction, measure_text_block,
};
use super::ink::{ERASER_SIZES, FILL_COLORS, HIGHLIGHT_COLORS, PEN_COLORS, PEN_WIDTHS};
use super::markers::{flatten_visible_tree, fold_text, parse_hex_rgb};
use super::math_render::{STARTER_EXAMPLES, natural_hint};
use super::model::{
    EraserMode, FontKind, NibKind, PaperStyle, PointF, RectF, ShapeKind, StabilizerLevel,
    StrokeStyle, ToolKind,
};
use super::tablet::StylusAction;
use crate::{Colors, themes};
use gpui::prelude::FluentBuilder as _;
use gpui::{prelude::*, *};
use gpui_component::Icon;
use gpui_component::input::{Input, Textarea};
use gpui_component::tooltip::Tooltip;
use gpui_kit_assets::IconName as I;
use std::time::Duration;

fn h_row() -> Div {
    div().flex().flex_row().items_center()
}

fn v_col() -> Div {
    div().flex().flex_col().min_w_0()
}

fn ic(name: I, sz: f32) -> Icon {
    Icon::new(name).flex_none().size(px(sz))
}

fn hex_to_rgba(hex: &str, alpha: u8) -> Rgba {
    let v = parse_hex_rgb(hex);
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: f32::from(alpha) / 255.0,
    }
}

/// Rich Apple-style dark warm-graphite tooltip with title, keycap shortcut pill, and secondary hint.
pub fn sheet_tooltip(
    title: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    hint: Option<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let title: SharedString = title.into();
    move |w, cx| {
        let t = title.clone();
        let h = hint.clone();
        Tooltip::element(move |_, _| {
            v_col()
                .gap(px(3.))
                .max_w(px(236.))
                .child(
                    h_row()
                        .gap(px(8.))
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xfaf8f5))
                                .child(t.clone()),
                        )
                        .when_some(shortcut, |el, sc| {
                            el.child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgba(0xffffff1a))
                                    .border_1()
                                    .border_color(rgba(0xffffff22))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(0xe8e0d5))
                                    .child(sc),
                            )
                        }),
                )
                .when_some(h.clone(), |el, hint_text| {
                    el.child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(0xb2a89d))
                            .child(hint_text),
                    )
                })
        })
        .bg(rgb(0x1f1c1a))
        .border_1()
        .border_color(rgba(0xffffff18))
        .text_color(rgb(0xfaf8f5))
        .rounded(px(10.))
        .px(px(10.))
        .py(px(6.))
        .shadow_lg()
        .build(w, cx)
    }
}

fn icon_btn(
    cx: &mut Context<CanvasEditor>,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    active: bool,
    disabled: bool,
    w_px: f32,
    h_px: f32,
    action: impl Fn(&mut CanvasEditor, &mut Window, &mut Context<CanvasEditor>) + 'static,
) -> Stateful<Div> {
    icon_btn_toned(cx, id, content, active, disabled, false, w_px, h_px, action)
}

fn danger_icon_btn(
    cx: &mut Context<CanvasEditor>,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    disabled: bool,
    w_px: f32,
    h_px: f32,
    action: impl Fn(&mut CanvasEditor, &mut Window, &mut Context<CanvasEditor>) + 'static,
) -> Stateful<Div> {
    icon_btn_toned(cx, id, content, false, disabled, true, w_px, h_px, action)
}

#[allow(clippy::too_many_arguments)]
fn icon_btn_toned(
    cx: &mut Context<CanvasEditor>,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    active: bool,
    disabled: bool,
    danger: bool,
    w_px: f32,
    h_px: f32,
    action: impl Fn(&mut CanvasEditor, &mut Window, &mut Context<CanvasEditor>) + 'static,
) -> Stateful<Div> {
    let c = themes::active(cx);
    let base = div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(w_px))
        .h(px(h_px))
        .rounded(px(9.))
        .child(content);

    if disabled {
        return base.opacity(0.32).text_color(c.dim);
    }

    let styled = if danger {
        base.text_color(c.ink)
            .hover(|b| b.bg(c.peach).text_color(c.red))
    } else if active {
        base.bg(c.peach)
            .text_color(c.red)
            .hover(|b| b.bg(c.peach.blend(c.red.opacity(0.10))))
    } else {
        base.text_color(c.ink)
            .hover(|b| b.bg(c.wash).text_color(c.ink))
    };

    styled
        .cursor_pointer()
        .active(|b| b.opacity(0.75))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |s, _, w, cx| {
            cx.stop_propagation();
            action(s, w, cx);
        }))
}

fn divider_v(c: Colors, h_px: f32) -> Div {
    div()
        .flex_none()
        .w(px(1.))
        .h(px(h_px))
        .mx(px(3.))
        .bg(c.line)
}

fn divider_h(c: Colors) -> Div {
    div().w_full().h(px(1.)).my(px(4.)).bg(c.line)
}

enum JumpTarget {
    Marker(String),
    Element { id: String, y: f32 },
}

struct JumpItem {
    dot_hex: Option<String>,
    kind_icon: I,
    title: String,
    subtitle: String,
    target: JumpTarget,
}

impl Render for CanvasEditor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = themes::active(cx);
        v_col()
            .id("sheet-editor-root")
            .text_color(c.ink)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(c.wash)
            .font_family(APP_FONT_SANS)
            .on_key_up(cx.listener(|s, e: &KeyUpEvent, _, cx| {
                if e.keystroke.key == "space" && s.space_held {
                    s.space_held = false;
                    cx.notify();
                }
            }))
            .when(self.pdf.resizing, |el| {
                el.on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    if s.pdf.resizing {
                        let delta = s.pdf.resize_start_x - f32::from(e.position.x);
                        s.pdf.width = (s.pdf.resize_start_w + delta).clamp(280.0, 680.0);
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| {
                        if s.pdf.resizing {
                            s.pdf.resizing = false;
                            s.request_pdf_visible_pages(w);
                            cx.notify();
                        }
                    }),
                )
            })
            .child(self.render_top_bar(cx))
            .child(
                h_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .when(self.toc_open, |el| el.child(self.render_toc_sidebar(cx)))
                    .child(self.render_canvas_stage(w, cx))
                    .when(self.pdf.open, |el| el.child(self.render_pdf_drawer(cx))),
            )
            .when(self.quick_jump.open, |el| {
                el.child(self.render_quick_jump_modal(cx))
            })
    }
}

impl CanvasEditor {
    // -----------------------------------------------------------------------
    // Top Chrome Bar (Minimalist icon-first + borderless editable title)
    // -----------------------------------------------------------------------

    fn render_top_bar(&self, cx: &mut Context<Self>) -> Div {
        let c = themes::active(cx);
        let can_undo = !self.read_only && self.history.can_undo();
        let can_redo = !self.read_only && self.history.can_redo();
        let paper_tip_title = match self.scene.paper {
            PaperStyle::Dots => "Papier: Kropki",
            PaperStyle::Grid => "Papier: Kratka",
            PaperStyle::Ruled => "Papier: Linie",
            PaperStyle::Blank => "Papier: Czysty",
        };
        let has_markers = !self.scene.markers.is_empty();
        let has_pdf = self.pdf.bytes.is_some() || !self.pdf.note_pdfs.is_empty();
        let zoom_pct = (self.zoom * 100.0).round() as i32;

        let toc_btn = icon_btn(
            cx,
            "sheet-toc-toggle",
            ic(I::PanelLeft, 16.),
            self.toc_open,
            false,
            32.,
            30.,
            |s, _, cx| {
                s.toc_open = !s.toc_open;
                cx.notify();
            },
        )
        .when(has_markers && !self.toc_open, |b| {
            b.child(
                div()
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .w(px(5.))
                    .h(px(5.))
                    .rounded_full()
                    .bg(c.red),
            )
        })
        .tooltip(sheet_tooltip(
            "Spis treści i znaczniki",
            Some("Ctrl+B"),
            Some("Sekcje kartki i zakres zmiennych matematycznych".into()),
        ));

        let paper_glyph = match self.scene.paper {
            PaperStyle::Dots => div()
                .w(px(14.))
                .h(px(14.))
                .flex()
                .flex_col()
                .justify_around()
                .items_center()
                .child(
                    h_row()
                        .gap(px(4.))
                        .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink))
                        .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink)),
                )
                .child(
                    h_row()
                        .gap(px(4.))
                        .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink))
                        .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink)),
                ),
            PaperStyle::Grid => div()
                .w(px(14.))
                .h(px(14.))
                .rounded(px(3.))
                .border_1()
                .border_color(c.dim)
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .top_0()
                        .bottom_0()
                        .w(px(1.))
                        .bg(c.dim),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(c.dim),
                ),
            PaperStyle::Ruled => v_col()
                .w(px(14.))
                .h(px(12.))
                .justify_between()
                .child(div().w_full().h(px(1.5)).rounded_full().bg(c.ink))
                .child(div().w_full().h(px(1.5)).rounded_full().bg(c.ink))
                .child(div().w_full().h(px(1.5)).rounded_full().bg(c.ink)),
            PaperStyle::Blank => div()
                .w(px(13.))
                .h(px(14.))
                .rounded(px(3.))
                .border_1()
                .border_color(c.dim),
        };

        let paper_btn = icon_btn(
            cx,
            "sheet-paper-cycle",
            paper_glyph,
            false,
            self.read_only,
            32.,
            30.,
            |s, _, cx| {
                s.push_history();
                s.scene.paper = match s.scene.paper {
                    PaperStyle::Dots => PaperStyle::Grid,
                    PaperStyle::Grid => PaperStyle::Ruled,
                    PaperStyle::Ruled => PaperStyle::Blank,
                    PaperStyle::Blank => PaperStyle::Dots,
                };
                cx.notify();
            },
        )
        .tooltip(sheet_tooltip(
            paper_tip_title,
            None,
            Some("Kliknij, aby przełączyć tło kartki".into()),
        ));

        let pdf_btn = icon_btn(
            cx,
            "sheet-pdf-toggle",
            ic(I::FileText, 16.),
            self.pdf.open,
            false,
            32.,
            30.,
            |s, w, cx| {
                s.pdf.open = !s.pdf.open;
                if s.pdf.open {
                    s.request_pdf_visible_pages(w);
                }
                cx.notify();
            },
        )
        .when(has_pdf && !self.pdf.open, |b| {
            b.child(
                div()
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .w(px(5.))
                    .h(px(5.))
                    .rounded_full()
                    .bg(rgb(0x356e4d)),
            )
        })
        .tooltip(sheet_tooltip(
            "Lista zadań PDF",
            Some("Ctrl+Shift+P"),
            Some("Wytnij zadanie prostokątem wprost na kartkę".into()),
        ));

        let notice = self
            .status_banner
            .as_ref()
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(4))
            .map(|(msg, _)| msg.clone());

        let done_btn = div()
            .id("sheet-done-btn")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.))
            .h(px(30.))
            .rounded(px(9.))
            .bg(if self.saving { c.line } else { c.red })
            .text_color(c.paper)
            .cursor_pointer()
            .hover(|b| b.bg(c.red))
            .active(|b| b.opacity(0.8))
            .child(ic(if self.read_only { I::X } else { I::Check }, 16.))
            .tooltip(sheet_tooltip(
                if self.read_only {
                    "Zamknij podgląd"
                } else {
                    "Gotowe — zapisz i wróć"
                },
                Some("Ctrl+S"),
                Some("Lub naciśnij Esc na pustym obszarze".into()),
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|s, _, w, cx| {
                cx.stop_propagation();
                s.finish_and_close(false, w, cx);
            }));

        h_row()
            .w_full()
            .h(px(46.))
            .flex_none()
            .px(px(12.))
            .gap(px(6.))
            .bg(c.paper)
            .border_b_1()
            .border_color(c.line)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(toc_btn)
            .child(div().w(px(230.)).min_w(px(120.)).child(if self.read_only {
                div()
                    .px(px(6.))
                    .truncate()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(self.active_title(cx))
                    .into_any_element()
            } else {
                Input::new(&self.title_input)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .into_any_element()
            }))
            .when_some(notice, |el, msg| {
                el.child(
                    div()
                        .px(px(9.))
                        .py(px(3.))
                        .rounded(px(999.))
                        .bg(c.peach)
                        .text_size(px(11.5))
                        .text_color(c.red)
                        .truncate()
                        .child(msg),
                )
            })
            .child(div().flex_1())
            .when(!self.read_only, |el| {
                el.child(
                    icon_btn(
                        cx,
                        "sheet-undo",
                        ic(I::Undo2, 15.),
                        false,
                        !can_undo,
                        30.,
                        30.,
                        |s, _, cx| s.undo(cx),
                    )
                    .tooltip(sheet_tooltip("Cofnij", Some("Ctrl+Z"), None)),
                )
                .child(
                    icon_btn(
                        cx,
                        "sheet-redo",
                        ic(I::Redo2, 15.),
                        false,
                        !can_redo,
                        30.,
                        30.,
                        |s, _, cx| s.redo(cx),
                    )
                    .tooltip(sheet_tooltip(
                        "Ponów",
                        Some("Ctrl+Shift+Z"),
                        None,
                    )),
                )
                .child(divider_v(c, 16.))
            })
            .child(
                icon_btn(
                    cx,
                    "sheet-quick-jump",
                    ic(I::Search, 15.),
                    self.quick_jump.open,
                    false,
                    30.,
                    30.,
                    |s, w, cx| {
                        s.quick_jump.open = !s.quick_jump.open;
                        if s.quick_jump.open {
                            s.quick_jump.cursor = 0;
                            s.quick_jump.input.update(cx, |inp, cx| {
                                inp.set_value("", w, cx);
                                inp.focus(w, cx);
                            });
                        }
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip(
                    "Szybki skok",
                    Some("Ctrl+K"),
                    Some("Przeszukaj znaczniki, obliczenia i tekst".into()),
                )),
            )
            .child(paper_btn)
            .child(pdf_btn)
            .child(
                h_row()
                    .h(px(30.))
                    .px(px(3.))
                    .gap(px(1.))
                    .rounded(px(9.))
                    .bg(c.wash)
                    .child(
                        icon_btn(
                            cx,
                            "sheet-zoom-out",
                            ic(I::Minus, 13.),
                            false,
                            false,
                            24.,
                            24.,
                            |s, _, cx| s.zoom_around(s.zoom - 0.15, None, cx),
                        )
                        .tooltip(sheet_tooltip(
                            "Pomniejsz",
                            Some("Ctrl+-"),
                            None,
                        )),
                    )
                    .child(
                        div()
                            .id("sheet-zoom-reset")
                            .px(px(6.))
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .hover(|b| b.bg(c.wash).text_color(c.ink))
                            .cursor_pointer()
                            .child(format!("{zoom_pct}%"))
                            .tooltip(sheet_tooltip("Dopasuj szerokość A4", Some("Ctrl+0"), None))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|s, _, _, cx| s.reset_fit_zoom(cx))),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "sheet-zoom-in",
                            ic(I::Plus, 13.),
                            false,
                            false,
                            24.,
                            24.,
                            |s, _, cx| s.zoom_around(s.zoom + 0.15, None, cx),
                        )
                        .tooltip(sheet_tooltip(
                            "Powiększ",
                            Some("Ctrl++"),
                            None,
                        )),
                    ),
            )
            .child(divider_v(c, 16.))
            .child(done_btn)
    }

    // -----------------------------------------------------------------------
    // Stage Overlays (Pins, Selection Micro-Bar, Inline Editors, Dock, Toast)
    // -----------------------------------------------------------------------

    pub fn render_canvas_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = themes::active(cx);
        let mut out = Vec::new();
        let vp = self.viewport();
        let stage_w = f32::from(self.last_stage_bounds.size.width).max(320.0);
        let stage_h = f32::from(self.last_stage_bounds.size.height).max(240.0);
        let paper_left_stage = vp.paper_origin_x() - f32::from(vp.stage_bounds.origin.x);
        let paper_top_stage = vp.paper_origin_y() - f32::from(vp.stage_bounds.origin.y);

        // 1. Canvas margin marker pins
        for (idx, m) in self.scene.markers.iter().enumerate() {
            let py = paper_top_stage + (m.y as f32) * vp.zoom;
            if py < -28.0 || py > stage_h + 24.0 {
                continue;
            }
            let hex = self
                .marker_tree
                .by_id
                .get(&m.id)
                .map(|n| n.effective_color.clone())
                .or_else(|| m.color.clone())
                .unwrap_or_else(|| "#484f86".into());
            let pin_x = (paper_left_stage - 20.0).max(4.0);
            let m_id = m.id.clone();
            let m_y = m.y;
            let crumb = self
                .marker_tree
                .by_id
                .get(&m.id)
                .map(|n| n.breadcrumb.clone())
                .unwrap_or_else(|| m.title.clone());
            let pin = div()
                .id(("sheet-margin-pin", idx))
                .absolute()
                .left(px(pin_x))
                .top(px(py - 9.))
                .w(px(14.))
                .h(px(18.))
                .rounded(px(5.))
                .bg(hex_to_rgba(&hex, 232))
                .border_1()
                .border_color(c.wash)
                .shadow_sm()
                .flex()
                .items_center()
                .justify_center()
                .cursor(if self.read_only {
                    CursorStyle::PointingHand
                } else {
                    CursorStyle::ResizeUpDown
                })
                .child(div().w(px(4.)).h(px(4.)).rounded_full().bg(c.paper))
                .tooltip(sheet_tooltip(
                    crumb,
                    None,
                    Some(if self.read_only {
                        "Kliknij, aby otworzyć spis".into()
                    } else {
                        "Przeciągnij góra/dół, aby zmienić granicę zakresu".into()
                    }),
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if s.read_only {
                            s.toc_open = true;
                            s.jump_to_marker(&m_id, cx);
                            return;
                        }
                        s.push_history();
                        s.interaction = Some(DragInteraction::DragMarkerPin {
                            id: m_id.clone(),
                            start_y_win: f32::from(e.position.y),
                            start_marker_y: m_y,
                            moved: false,
                        });
                        cx.notify();
                    }),
                );
            out.push(pin.into_any_element());
        }

        // 2. Selection micro-bar
        if !self.read_only
            && !self.selected_ids.is_empty()
            && self.interaction.is_none()
            && self.inline_math.is_none()
            && self.inline_text.is_none()
            && let Some(sb) = self.selection_bounds()
        {
            let rect = vp.scene_rect_to_stage(sb);
            let selected_els: Vec<_> = self
                .scene
                .elements
                .iter()
                .filter(|e| !e.is_deleted && self.selected_ids.contains(&e.id))
                .collect();
            let has_text = selected_els.iter().any(|e| e.kind == "text");
            let single_math = selected_els
                .len()
                .eq(&1)
                .then(|| selected_els[0])
                .filter(|e| e.formula().is_some())
                .cloned();
            let has_recolorable = selected_els.iter().any(|e| e.kind != "image");
            let first_text_font = selected_els
                .iter()
                .find(|e| e.kind == "text")
                .map(|e| e.font_family);
            let first_color = selected_els
                .first()
                .map(|e| e.stroke_color.clone())
                .unwrap_or_default();

            let bar_x = (f32::from(rect.origin.x) + f32::from(rect.size.width) * 0.5 - 150.0)
                .clamp(12.0, (stage_w - 312.0).max(12.0));
            let bar_y = (f32::from(rect.origin.y) - 44.0).clamp(10.0, (stage_h - 110.0).max(10.0));

            let mut bar = h_row()
                .id("sheet-selection-microbar")
                .occlude()
                .absolute()
                .left(px(bar_x))
                .top(px(bar_y))
                .px(px(6.))
                .py(px(4.))
                .gap(px(2.))
                .rounded(px(12.))
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

            if has_text {
                bar = bar
                    .child(font_switch_pill(
                        cx,
                        "sel-font-hand",
                        FontKind::Handwritten,
                        first_text_font == Some(FontKind::Handwritten.code()),
                        None,
                    ))
                    .child(font_switch_pill(
                        cx,
                        "sel-font-sans",
                        FontKind::Sans,
                        first_text_font == Some(FontKind::Sans.code()),
                        None,
                    ))
                    .child(font_switch_pill(
                        cx,
                        "sel-font-mono",
                        FontKind::Mono,
                        first_text_font == Some(FontKind::Mono.code()),
                        None,
                    ))
                    .child(
                        icon_btn(
                            cx,
                            "sel-fs-dec",
                            ic(I::Minus, 13.),
                            false,
                            false,
                            24.,
                            26.,
                            |s, _, cx| {
                                s.adjust_selected_font_size(-3.0, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Mniejszy tekst",
                            None,
                            None,
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "sel-fs-inc",
                            ic(I::Plus, 13.),
                            false,
                            false,
                            24.,
                            26.,
                            |s, _, cx| {
                                s.adjust_selected_font_size(3.0, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Większy tekst",
                            None,
                            None,
                        )),
                    )
                    .child(divider_v(c, 16.));
            }

            if let Some(math_el) = single_math {
                bar = bar
                    .child(
                        icon_btn(
                            cx,
                            "sel-edit-math",
                            ic(I::Pen, 14.),
                            true,
                            false,
                            28.,
                            26.,
                            move |s, w, cx| {
                                s.open_inline_math(Some(math_el.clone()), None, w, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Edytuj wzór",
                            Some("Enter"),
                            None,
                        )),
                    )
                    .child(divider_v(c, 16.));
            }

            if has_recolorable {
                for (i, (hex, name)) in PEN_COLORS.iter().enumerate() {
                    let active = first_color.eq_ignore_ascii_case(hex);
                    let hex_s = (*hex).to_owned();
                    bar = bar.child(swatch_dot(
                        c,
                        ("sel-col", i),
                        hex,
                        name,
                        active,
                        16.,
                        cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.apply_color_to_selected(&hex_s, cx);
                        }),
                    ));
                }
                bar = bar.child(divider_v(c, 16.));
            }

            bar = bar
                .child(
                    icon_btn(
                        cx,
                        "sel-dup",
                        ic(I::Copy, 14.),
                        false,
                        false,
                        26.,
                        26.,
                        |s, _, cx| {
                            s.duplicate_selected(cx);
                        },
                    )
                    .tooltip(sheet_tooltip("Duplikuj", Some("Ctrl+D"), None)),
                )
                .child(
                    icon_btn(
                        cx,
                        "sel-fwd",
                        ic(I::ArrowUp, 14.),
                        false,
                        false,
                        26.,
                        26.,
                        |s, _, cx| {
                            s.nudge_z_order_selected(true, cx);
                        },
                    )
                    .tooltip(sheet_tooltip("Przesuń na wierzch", None, None)),
                )
                .child(
                    icon_btn(
                        cx,
                        "sel-back",
                        ic(I::ArrowDown, 14.),
                        false,
                        false,
                        26.,
                        26.,
                        |s, _, cx| {
                            s.nudge_z_order_selected(false, cx);
                        },
                    )
                    .tooltip(sheet_tooltip("Przesuń pod spód", None, None)),
                )
                .child(
                    danger_icon_btn(
                        cx,
                        "sel-del",
                        ic(I::Trash, 14.),
                        false,
                        26.,
                        26.,
                        |s, _, cx| {
                            s.delete_selected(cx);
                        },
                    )
                    .tooltip(sheet_tooltip(
                        "Usuń zaznaczone",
                        Some("Del"),
                        None,
                    )),
                );

            out.push(bar.into_any_element());
        }

        // 3. Inline Canvas Text Editor
        if let Some(d) = &self.inline_text {
            let box_rect =
                vp.scene_rect_to_stage(RectF::from_xywh(d.x, d.y, d.width.max(220.0), 48.0));
            let bx = f32::from(box_rect.origin.x).clamp(8.0, (stage_w - 220.0).max(8.0));
            let by = f32::from(box_rect.origin.y).clamp(44.0, (stage_h - 80.0).max(44.0));
            let bw = f32::from(box_rect.size.width).clamp(180.0, (stage_w - bx - 12.0).max(180.0));
            let fk = FontKind::from_code(d.font_family);
            let fs = (d.font_size * vp.zoom).clamp(11.0, 72.0);
            let text_col = self.canvas_ink(&d.color, 4.5);

            let toolbar = h_row()
                .id("sheet-inline-text-tools")
                .occlude()
                .absolute()
                .left(px(bx))
                .top(px((by - 36.0).max(6.0)))
                .px(px(5.))
                .py(px(3.))
                .gap(px(2.))
                .rounded(px(10.))
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(font_switch_pill(
                    cx,
                    "it-hand",
                    FontKind::Handwritten,
                    fk == FontKind::Handwritten,
                    Some(FontKind::Handwritten.code()),
                ))
                .child(font_switch_pill(
                    cx,
                    "it-sans",
                    FontKind::Sans,
                    fk == FontKind::Sans,
                    Some(FontKind::Sans.code()),
                ))
                .child(font_switch_pill(
                    cx,
                    "it-mono",
                    FontKind::Mono,
                    fk == FontKind::Mono,
                    Some(FontKind::Mono.code()),
                ))
                .child(divider_v(c, 14.))
                .child(
                    icon_btn(
                        cx,
                        "it-smaller",
                        ic(I::Minus, 13.),
                        false,
                        false,
                        24.,
                        24.,
                        |s, _, cx| {
                            if let Some(it) = s.inline_text.as_mut() {
                                it.font_size = (it.font_size - 2.0).clamp(12.0, 72.0);
                                cx.notify();
                            }
                        },
                    )
                    .tooltip(sheet_tooltip("Mniejsza czcionka", None, None)),
                )
                .child(
                    icon_btn(
                        cx,
                        "it-larger",
                        ic(I::Plus, 13.),
                        false,
                        false,
                        24.,
                        24.,
                        |s, _, cx| {
                            if let Some(it) = s.inline_text.as_mut() {
                                it.font_size = (it.font_size + 2.0).clamp(12.0, 72.0);
                                cx.notify();
                            }
                        },
                    )
                    .tooltip(sheet_tooltip("Większa czcionka", None, None)),
                )
                .child(divider_v(c, 14.))
                .child(
                    icon_btn(
                        cx,
                        "it-commit",
                        ic(I::Check, 13.),
                        true,
                        false,
                        24.,
                        24.,
                        |s, w, cx| {
                            s.commit_inline_text(w, cx);
                        },
                    )
                    .tooltip(sheet_tooltip(
                        "Zatwierdź",
                        Some("Enter"),
                        Some("Shift+Enter nowa linia".into()),
                    )),
                )
                .child(
                    icon_btn(
                        cx,
                        "it-cancel",
                        ic(I::X, 13.),
                        false,
                        false,
                        24.,
                        24.,
                        |s, w, cx| {
                            s.cancel_inline_text(w, cx);
                        },
                    )
                    .tooltip(sheet_tooltip("Anuluj", Some("Esc"), None)),
                );

            let editor_box = div()
                .id("sheet-inline-text-box")
                .occlude()
                .absolute()
                .left(px(bx))
                .top(px(by))
                .w(px(bw))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(8.))
                .bg(c.paper)
                .border_1()
                .border_color(c.red.opacity(0.40))
                .shadow_sm()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Textarea::new(&d.input)
                        .appearance(false)
                        .bordered(false)
                        .font_family(fk.gpui_family())
                        .text_size(px(fs))
                        .line_height(px(fs * 1.28))
                        .text_color(text_col),
                );

            out.push(toolbar.into_any_element());
            out.push(editor_box.into_any_element());
        }

        // 4. Inline Math Card Editor
        if let Some(d) = &self.inline_math {
            let anchor = vp.scene_to_window(PointF::new(d.x, d.y));
            let ax = f32::from(anchor.x) - f32::from(vp.stage_bounds.origin.x);
            let ay = f32::from(anchor.y) - f32::from(vp.stage_bounds.origin.y);
            let card_w = (stage_w - 28.0).min(470.0).max(260.0);
            let cx_pos = ax.clamp(14.0, (stage_w - card_w - 14.0).max(14.0));
            let cy_pos = ay.clamp(12.0, (stage_h - 210.0).max(12.0));

            let cur_val = d.input.read(cx).value().to_string();
            let hint_str = natural_hint(&cur_val);
            let scope_badge = self.scope_marker_for_y(d.y);
            let input_ent = d.input.clone();

            let mut card = v_col()
                .id("sheet-inline-math")
                .occlude()
                .absolute()
                .left(px(cx_pos))
                .top(px(cy_pos))
                .w(px(card_w))
                .p(px(10.))
                .gap(px(7.))
                .rounded(px(14.))
                .bg(c.paper)
                .border_1()
                .border_color(if d.error.is_some() { c.red } else { c.line })
                .shadow_xl()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

            card = card.child(
                h_row()
                    .gap(px(6.))
                    .when_some(scope_badge, |el, (m_title, m_hex)| {
                        el.child(
                            div()
                                .id("math-scope-dot")
                                .w(px(9.))
                                .h(px(9.))
                                .flex_none()
                                .rounded_full()
                                .bg(hex_to_rgba(&m_hex, 240))
                                .tooltip(sheet_tooltip(
                                    format!("Zakres: {m_title}"),
                                    None,
                                    Some("Zmienne działają w obrębie tego znacznika".into()),
                                )),
                        )
                    })
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&d.input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .text_size(px(14.))
                                .font_family("DejaVu Sans Mono"),
                        ),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "math-tips-toggle",
                            ic(I::Sparkles, 14.),
                            d.show_tips,
                            false,
                            26.,
                            26.,
                            |s, w, cx| {
                                if let Some(m) = s.inline_math.as_mut() {
                                    m.show_tips = !m.show_tips;
                                    m.input.update(cx, |inp, cx| inp.focus(w, cx));
                                    cx.notify();
                                }
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Przykłady obliczeń",
                            None,
                            None,
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "math-commit-btn",
                            ic(I::CornerDownLeft, 14.),
                            true,
                            d.busy,
                            28.,
                            26.,
                            |s, w, cx| {
                                s.commit_inline_math(false, w, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Oblicz i wstaw",
                            Some("Enter"),
                            Some("Shift+Enter tworzy kolejne obliczenie poniżej".into()),
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "math-close-btn",
                            ic(I::X, 14.),
                            false,
                            false,
                            26.,
                            26.,
                            |s, w, cx| {
                                s.close_inline_math(w, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Zamknij",
                            Some("Esc"),
                            None,
                        )),
                    ),
            );

            if !d.defs.is_empty() {
                let mut chips = h_row().flex_wrap().gap(px(4.));
                for (i, def) in d.defs.iter().take(10).enumerate() {
                    let sym = def.clone();
                    let inp_e = input_ent.clone();
                    chips = chips.child(
                        div()
                            .id(("math-def-chip", i))
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .bg(c.wash)
                            .hover(|b| b.bg(c.peach).text_color(c.red))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_family("DejaVu Sans Mono")
                            .text_color(c.ink)
                            .child(sym.clone())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |_, _, w, cx| {
                                cx.stop_propagation();
                                inp_e.update(cx, |inp, cx| {
                                    inp.insert(sym.clone(), w, cx);
                                    inp.focus(w, cx);
                                });
                            })),
                    );
                }
                card = card.child(chips);
            }

            if !hint_str.is_empty() {
                card = card.child(div().text_size(px(11.)).text_color(c.dim).child(hint_str));
            }

            if let Some(err) = &d.error {
                card = card.child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .bg(c.peach)
                        .text_size(px(11.5))
                        .text_color(c.red)
                        .child(err.clone()),
                );
            }

            if d.show_tips {
                let mut grid = h_row().flex_wrap().gap(px(5.)).pt(px(2.));
                for (i, (lbl, expr)) in STARTER_EXAMPLES.iter().enumerate() {
                    let expr_s = (*expr).to_owned();
                    let inp_e = input_ent.clone();
                    grid = grid.child(
                        div()
                            .id(("math-ex", i))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .bg(c.wash)
                            .hover(|b| b.bg(c.peach).text_color(c.red))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(c.ink)
                            .child(*lbl)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |_, _, w, cx| {
                                cx.stop_propagation();
                                inp_e.update(cx, |inp, cx| {
                                    inp.set_value(expr_s.clone(), w, cx);
                                    inp.focus(w, cx);
                                });
                            })),
                    );
                }
                card = card.child(grid);
            }

            out.push(card.into_any_element());
        }

        // 5. Active OCR scan pill / Transient OCR toast
        if let Some(scan) = &self.active_scan {
            let job_id = scan.job_id.clone();
            let detail = if !self.ocr_state.detail.is_empty() && self.ocr_state.status != "ready" {
                if self.ocr_state.status == "loading" && self.ocr_state.progress > 0 {
                    format!("{} ({}%)", self.ocr_state.detail, self.ocr_state.progress)
                } else {
                    self.ocr_state.detail.clone()
                }
            } else {
                "Rozpoznawanie pisma…".into()
            };
            let pill = div()
                .absolute()
                .bottom(if self.read_only { px(18.) } else { px(70.) })
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    h_row()
                        .id("ocr-scan-pill")
                        .occlude()
                        .px(px(12.))
                        .py(px(6.))
                        .gap(px(8.))
                        .rounded(px(999.))
                        .bg(c.paper)
                        .border_1()
                        .border_color(c.line)
                        .text_color(c.ink)
                        .shadow_md()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(ic(I::WandSparkles, 14.).text_color(c.red))
                        .child(div().text_size(px(12.)).child(detail))
                        .child(
                            div()
                                .id("ocr-cancel-btn")
                                .cursor_pointer()
                                .text_color(c.dim)
                                .hover(|b| b.text_color(c.ink))
                                .child(ic(I::X, 13.))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.ocr.cancel(&job_id);
                                    s.active_scan = None;
                                    cx.notify();
                                })),
                        ),
                );
            out.push(pill.into_any_element());
        } else if let Some(toast) = &self.ocr_toast {
            let toast_el = div()
                .absolute()
                .bottom(if self.read_only { px(18.) } else { px(70.) })
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    h_row()
                        .id("ocr-toast-pill")
                        .occlude()
                        .max_w(px(360.))
                        .px(px(12.))
                        .py(px(6.))
                        .gap(px(8.))
                        .rounded(px(999.))
                        .bg(if toast.is_error { c.wash } else { c.paper })
                        .border_1()
                        .border_color(if toast.is_error { c.line } else { c.line })
                        .text_color(if toast.is_error { c.red } else { c.ink })
                        .shadow_md()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_none()
                                .child(toast.label.clone()),
                        )
                        .when(!toast.summary.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(c.dim)
                                    .truncate()
                                    .child(toast.summary.clone()),
                            )
                        }),
                );
            out.push(toast_el.into_any_element());
        }

        // 6. Floating Bottom Dock Popover (when open) + Icon-only Dock
        if !self.read_only {
            if let Some(menu) = self.dock_menu {
                out.push(self.render_dock_popover(menu, cx).into_any_element());
            }
            out.push(self.render_bottom_dock(cx).into_any_element());
        }

        out
    }

    // -----------------------------------------------------------------------
    // Minimalist Floating Bottom Dock & Clean Icon/Swatch Popovers
    // -----------------------------------------------------------------------

    fn render_bottom_dock(&self, cx: &mut Context<Self>) -> Div {
        let c = themes::active(cx);
        let shape_icon = match self.last_shape {
            ShapeKind::Rectangle => I::Square,
            ShapeKind::Ellipse => I::Circle,
            ShapeKind::Diamond => I::Diamond,
            ShapeKind::Arrow => I::ArrowUpRight,
            ShapeKind::Line => I::Minus,
        };
        let ocr_dot_col = if self.active_scan.is_some() || self.ocr_state.status == "loading" {
            Some(rgb(0xb4bff5))
        } else if self.ocr_state.status == "ready" {
            Some(rgb(0x356e4d))
        } else if self.ocr_state.status == "error" {
            Some(c.red)
        } else {
            None
        };

        let dock = h_row()
            .id("sheet-floating-dock")
            .occlude()
            .px(px(6.))
            .py(px(5.))
            .gap(px(2.))
            .rounded(px(16.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                icon_btn(
                    cx,
                    "dock-select",
                    ic(I::MousePointer2, 16.),
                    self.tool == ToolKind::Select,
                    false,
                    36.,
                    34.,
                    |s, w, cx| s.select_tool(ToolKind::Select, w, cx),
                )
                .tooltip(sheet_tooltip(
                    "Zaznacz",
                    Some("V"),
                    Some("Kliknij obiekt lub edytuj podwójnym kliknięciem".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-hand",
                    ic(I::Hand, 16.),
                    self.tool == ToolKind::Hand,
                    false,
                    36.,
                    34.,
                    |s, w, cx| s.select_tool(ToolKind::Hand, w, cx),
                )
                .tooltip(sheet_tooltip(
                    "Rączka",
                    Some("H"),
                    Some("Przesuwaj kartkę · lub przytrzymaj Spację".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-pen",
                    ic(I::PenTool, 16.),
                    self.tool == ToolKind::Pen,
                    false,
                    36.,
                    34.,
                    |s, w, cx| {
                        if s.tool == ToolKind::Pen {
                            s.dock_menu = if s.dock_menu == Some(DockMenu::Pen) {
                                None
                            } else {
                                Some(DockMenu::Pen)
                            };
                            cx.notify();
                        } else {
                            s.select_tool(ToolKind::Pen, w, cx);
                        }
                    },
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(5.))
                        .right(px(5.))
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(c.paper)
                        .bg(self.canvas_ink(self.active_ink_color(), 4.5)),
                )
                .tooltip(sheet_tooltip(
                    "Pióro",
                    Some("P"),
                    Some("Kliknij ponownie, aby zmienić stalówkę, kolor i grubość".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-magic-lasso",
                    ic(I::WandSparkles, 16.),
                    self.tool == ToolKind::MagicLasso,
                    false,
                    36.,
                    34.,
                    |s, w, cx| s.select_tool(ToolKind::MagicLasso, w, cx),
                )
                .when_some(ocr_dot_col, |el, col| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(5.))
                            .w(px(5.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(col),
                    )
                })
                .tooltip(sheet_tooltip(
                    "Magiczne lasso OCR",
                    Some("K"),
                    Some("Zakreśl odręczny tekst lub obliczenie, aby zamienić je na wynik".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-eraser",
                    ic(I::Eraser, 16.),
                    self.tool == ToolKind::Eraser,
                    false,
                    36.,
                    34.,
                    |s, w, cx| {
                        if s.tool == ToolKind::Eraser {
                            s.dock_menu = if s.dock_menu == Some(DockMenu::Eraser) {
                                None
                            } else {
                                Some(DockMenu::Eraser)
                            };
                            cx.notify();
                        } else {
                            s.select_tool(ToolKind::Eraser, w, cx);
                        }
                    },
                )
                .tooltip(sheet_tooltip(
                    "Gumka",
                    Some("E"),
                    Some("Prawy przycisk myszy też maże · kliknij ponownie dla trybu".into()),
                )),
            )
            .child(divider_v(c, 20.))
            .child(
                icon_btn(
                    cx,
                    "dock-shapes",
                    ic(shape_icon, 16.),
                    matches!(self.tool, ToolKind::Shape(_)),
                    false,
                    36.,
                    34.,
                    |s, w, cx| {
                        if matches!(s.tool, ToolKind::Shape(_)) {
                            s.dock_menu = if s.dock_menu == Some(DockMenu::Shapes) {
                                None
                            } else {
                                Some(DockMenu::Shapes)
                            };
                            cx.notify();
                        } else {
                            s.select_tool(ToolKind::Shape(s.last_shape), w, cx);
                        }
                    },
                )
                .tooltip(sheet_tooltip(
                    "Kształty",
                    Some("R / O / D / A / L"),
                    Some("Przytrzymaj Shift dla równych proporcji · kliknij dla menu".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-text",
                    ic(I::Type, 16.),
                    self.tool == ToolKind::Text,
                    false,
                    36.,
                    34.,
                    |s, w, cx| s.select_tool(ToolKind::Text, w, cx),
                )
                .tooltip(sheet_tooltip(
                    "Tekst",
                    Some("T"),
                    Some("Kliknij na kartce, aby pisać na klawiaturze".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-math",
                    div()
                        .font_family("Georgia")
                        .italic()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(15.))
                        .child("fx"),
                    self.tool == ToolKind::Math || self.inline_math.is_some(),
                    false,
                    36.,
                    34.,
                    |s, w, cx| s.open_inline_math(None, None, w, cx),
                )
                .tooltip(sheet_tooltip(
                    "Obliczenie matematyczne",
                    Some("M"),
                    Some("Zmienne w obrębie znacznika, równania, całki, wykresy".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "dock-add",
                    ic(I::Plus, 16.),
                    self.dock_menu == Some(DockMenu::Add) || self.tool == ToolKind::Pin,
                    false,
                    34.,
                    34.,
                    |s, _, cx| {
                        s.dock_menu = if s.dock_menu == Some(DockMenu::Add) {
                            None
                        } else {
                            Some(DockMenu::Add)
                        };
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip(
                    "Wstaw",
                    None,
                    Some("Obraz z pliku, znacznik na kartce lub zadania PDF".into()),
                )),
            )
            .child(divider_v(c, 20.))
            .child(
                icon_btn(
                    cx,
                    "dock-stylus",
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("Rysik"),
                    self.dock_menu == Some(DockMenu::Stylus),
                    false,
                    54.,
                    34.,
                    |s, _, cx| {
                        s.stylus_detected = None;
                        s.dock_menu =
                            (s.dock_menu != Some(DockMenu::Stylus)).then_some(DockMenu::Stylus);
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip("Przyciski rysika", None, None)),
            );

        div()
            .absolute()
            .bottom(px(16.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(dock)
    }

    fn render_dock_popover(&self, menu: DockMenu, cx: &mut Context<Self>) -> Div {
        let c = themes::active(cx);
        let mut pop = v_col()
            .id("sheet-dock-popover")
            .occlude()
            .p(px(8.))
            .gap(px(5.))
            .rounded(px(14.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        match menu {
            DockMenu::Stylus => {
                let options = [
                    (StylusAction::Erase, "Gumka"),
                    (StylusAction::Pan, "Przesuwanie kartki"),
                    (StylusAction::Pen, "Pióro"),
                    (StylusAction::Select, "Zaznaczanie i ruch"),
                    (StylusAction::Lasso, "Magiczne lasso"),
                    (StylusAction::None, "Bez skrótu"),
                ];
                let mut columns = h_row().items_start().gap(px(8.));
                for (secondary, title, active) in [
                    (false, "Przycisk 1", self.stylus_bindings.primary),
                    (true, "Przycisk 2", self.stylus_bindings.secondary),
                ] {
                    let mut column = v_col()
                        .gap(px(2.))
                        .p(px(4.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(if self.stylus_detected == Some(secondary) {
                            c.red
                        } else {
                            c.line
                        })
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .text_size(px(12.))
                                .text_color(c.dim)
                                .child(title),
                        );
                    for (index, (action, label)) in options.into_iter().enumerate() {
                        column = column.child(icon_btn(
                            cx,
                            (title, index),
                            h_row()
                                .w_full()
                                .px_2()
                                .gap_1()
                                .text_size(px(12.))
                                .child(
                                    div()
                                        .w(px(14.))
                                        .when(active == action, |el| el.child(ic(I::Check, 12.))),
                                )
                                .child(label),
                            active == action,
                            false,
                            136.,
                            27.,
                            move |s, _, cx| s.bind_stylus_button(secondary, action, cx),
                        ));
                    }
                    columns = columns.child(column);
                }
                pop = pop
                    .child(div().px_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Przyciski rysika"))
                    .child(columns)
                    .child(
                        div().px_1().max_w(px(310.)).text_size(px(11.)).text_color(c.dim)
                            .child("Naciśnij przycisk nad kartką, aby go rozpoznać. Przytrzymaj go podczas pracy, aby użyć przypisanego narzędzia."),
                    );
            }
            DockMenu::Pen => {
                let nibs = [
                    (
                        NibKind::Pen,
                        I::Pen,
                        "Długopis",
                        "Równa, czytelna linia do notatek i wzorów",
                    ),
                    (
                        NibKind::Fountain,
                        I::PenLine,
                        "Pióro wieczne",
                        "Zmienna grubość zależna od prędkości",
                    ),
                    (
                        NibKind::Brush,
                        I::Brush,
                        "Pędzel",
                        "Miękka kaligraficzna kreska",
                    ),
                    (
                        NibKind::Highlighter,
                        I::Highlighter,
                        "Zakreślacz",
                        "Półprzezroczyste podkreślenie",
                    ),
                ];
                let mut nib_row = h_row().gap(px(3.)).justify_center();
                for (i, (nk, icon_name, title, hint)) in nibs.into_iter().enumerate() {
                    nib_row = nib_row.child(
                        icon_btn(
                            cx,
                            ("pop-nib", i),
                            ic(icon_name, 15.),
                            self.nib == nk,
                            false,
                            32.,
                            30.,
                            move |s, _, cx| {
                                s.nib = nk;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            title,
                            None,
                            Some(hint.into()),
                        )),
                    );
                }
                pop = pop.child(nib_row).child(divider_h(c));

                let mut col_row = h_row().gap(px(6.)).justify_center().px(px(4.));
                if self.nib == NibKind::Highlighter {
                    for (i, (hex, name)) in HIGHLIGHT_COLORS.iter().enumerate() {
                        let active = self.highlight_color.eq_ignore_ascii_case(hex);
                        let hex_s = (*hex).to_owned();
                        col_row = col_row.child(swatch_dot(
                            c,
                            ("hl-col", i),
                            hex,
                            name,
                            active,
                            20.,
                            cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.highlight_color = hex_s.clone();
                                cx.notify();
                            }),
                        ));
                    }
                } else {
                    for (i, (hex, name)) in PEN_COLORS.iter().enumerate() {
                        let active = self.pen_color.eq_ignore_ascii_case(hex);
                        let hex_s = (*hex).to_owned();
                        col_row = col_row.child(swatch_dot(
                            c,
                            ("pen-col", i),
                            hex,
                            name,
                            active,
                            20.,
                            cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.pen_color = hex_s.clone();
                                cx.notify();
                            }),
                        ));
                    }
                }
                pop = pop.child(col_row);

                if self.nib != NibKind::Highlighter {
                    pop = pop.child(divider_h(c));
                    let mut opts_row = h_row().gap(px(3.)).justify_center().items_center();
                    for (i, (w_val, label)) in PEN_WIDTHS.iter().enumerate() {
                        let dot_sz = (*w_val * 2.2 + 2.5).clamp(4.0, 14.0);
                        let active = (self.pen_width - *w_val).abs() < 0.25;
                        let val = *w_val;
                        opts_row = opts_row.child(
                            icon_btn(
                                cx,
                                ("pen-w", i),
                                div()
                                    .w(px(dot_sz))
                                    .h(px(dot_sz))
                                    .rounded_full()
                                    .bg(if active { c.red } else { c.ink }),
                                active,
                                false,
                                28.,
                                28.,
                                move |s, _, cx| {
                                    s.pen_width = val;
                                    cx.notify();
                                },
                            )
                            .tooltip(sheet_tooltip(*label, None, None)),
                        );
                    }
                    opts_row = opts_row.child(divider_v(c, 16.));
                    let stabs = [
                        (StabilizerLevel::Off, "Stabilizacja: Wył.", 3.5),
                        (StabilizerLevel::Light, "Stabilizacja: Lekka", 6.5),
                        (StabilizerLevel::Strong, "Stabilizacja: Mocna", 9.5),
                    ];
                    for (i, (lvl, title, bar_h)) in stabs.into_iter().enumerate() {
                        let active = self.stabilizer == lvl;
                        opts_row = opts_row.child(
                            icon_btn(
                                cx,
                                ("stab", i),
                                h_row()
                                    .gap(px(1.5))
                                    .items_end()
                                    .child(div().w(px(2.5)).h(px(3.5)).rounded_full().bg(c.ink))
                                    .child(div().w(px(2.5)).h(px(bar_h)).rounded_full().bg(c.ink)),
                                active,
                                false,
                                26.,
                                28.,
                                move |s, _, cx| {
                                    s.stabilizer = lvl;
                                    cx.notify();
                                },
                            )
                            .tooltip(sheet_tooltip(
                                title,
                                None,
                                Some("Wygładzanie drgań dłoni".into()),
                            )),
                        );
                    }
                    opts_row = opts_row.child(
                        icon_btn(
                            cx,
                            "pen-hold-snap",
                            ic(I::Ruler, 14.),
                            self.hold_snap,
                            false,
                            28.,
                            28.,
                            |s, _, cx| {
                                s.hold_snap = !s.hold_snap;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Prostowanie przy przytrzymaniu",
                            None,
                            Some("Przytrzymaj koniec kreski, aby wyprostować linię".into()),
                        )),
                    );
                    pop = pop.child(opts_row);
                }
            }
            DockMenu::Eraser => {
                let mut row1 = h_row().gap(px(4.)).justify_center();
                row1 = row1
                    .child(
                        icon_btn(
                            cx,
                            "er-whole",
                            ic(I::Scissors, 15.),
                            self.eraser_mode == EraserMode::WholeStroke,
                            false,
                            32.,
                            30.,
                            |s, _, cx| {
                                s.eraser_mode = EraserMode::WholeStroke;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Całe pociągnięcie",
                            None,
                            Some("Dotknięcie usuwa cały obiekt".into()),
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "er-split",
                            ic(I::Eraser, 15.),
                            self.eraser_mode == EraserMode::SplitPath,
                            false,
                            32.,
                            30.,
                            |s, _, cx| {
                                s.eraser_mode = EraserMode::SplitPath;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Gumka precyzyjna",
                            None,
                            Some("Przecina rysunek dokładnie pod kursorem".into()),
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "er-ink-only",
                            ic(I::Lock, 14.),
                            self.eraser_ink_only,
                            false,
                            32.,
                            30.,
                            |s, _, cx| {
                                s.eraser_ink_only = !s.eraser_ink_only;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            if self.eraser_ink_only {
                                "Chroń wzory i tekst (wł.)"
                            } else {
                                "Maże wszystkie obiekty"
                            },
                            None,
                            Some("Maże tylko odręczne pociągnięcia".into()),
                        )),
                    );
                pop = pop.child(row1).child(divider_h(c));

                let mut row2 = h_row().gap(px(4.)).justify_center();
                for (i, (sz, lbl)) in ERASER_SIZES.iter().enumerate() {
                    let dot = (*sz * 0.48 + 3.0).clamp(6.0, 18.0);
                    let active = (self.eraser_size - *sz).abs() < 1.0;
                    let val = *sz;
                    row2 = row2.child(
                        icon_btn(
                            cx,
                            ("er-sz", i),
                            div()
                                .w(px(dot))
                                .h(px(dot))
                                .rounded_full()
                                .border(px(1.5))
                                .border_color(if active { c.red } else { c.ink }),
                            active,
                            false,
                            28.,
                            28.,
                            move |s, _, cx| {
                                s.eraser_size = val;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(*lbl, None, None)),
                    );
                }
                row2 = row2.child(divider_v(c, 16.)).child(
                    danger_icon_btn(
                        cx,
                        "er-clear-all",
                        ic(I::Trash, 14.),
                        self.scene.elements.is_empty(),
                        28.,
                        28.,
                        |s, _, cx| {
                            s.clear_canvas(cx);
                            s.dock_menu = None;
                        },
                    )
                    .tooltip(sheet_tooltip(
                        "Wyczyść całą kartkę",
                        None,
                        Some("Ctrl+Z przywraca".into()),
                    )),
                );
                pop = pop.child(row2);
            }
            DockMenu::Shapes => {
                let shapes = [
                    (ShapeKind::Rectangle, I::Square, "Prostokąt", Some("R")),
                    (ShapeKind::Ellipse, I::Circle, "Elipsa", Some("O")),
                    (ShapeKind::Diamond, I::Diamond, "Romb", Some("D")),
                    (ShapeKind::Arrow, I::ArrowUpRight, "Strzałka", Some("A")),
                    (ShapeKind::Line, I::Minus, "Linia", Some("L")),
                ];
                let mut r1 = h_row().gap(px(3.)).justify_center();
                for (i, (sk, ic_name, title, sc)) in shapes.into_iter().enumerate() {
                    r1 = r1.child(
                        icon_btn(
                            cx,
                            ("sh-kind", i),
                            ic(ic_name, 15.),
                            self.tool == ToolKind::Shape(sk),
                            false,
                            30.,
                            28.,
                            move |s, w, cx| s.select_tool(ToolKind::Shape(sk), w, cx),
                        )
                        .tooltip(sheet_tooltip(title, sc, None)),
                    );
                }
                pop = pop.child(r1).child(divider_h(c));

                let mut r2 = h_row().gap(px(5.)).justify_center().px(px(2.));
                for (i, (hex, name)) in PEN_COLORS.iter().enumerate() {
                    let active = self.pen_color.eq_ignore_ascii_case(hex);
                    let hex_s = (*hex).to_owned();
                    r2 = r2.child(swatch_dot(
                        c,
                        ("sh-scol", i),
                        hex,
                        name,
                        active,
                        17.,
                        cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.pen_color = hex_s.clone();
                            cx.notify();
                        }),
                    ));
                }
                r2 = r2.child(divider_v(c, 14.));
                for (i, (hex, name)) in FILL_COLORS.iter().take(4).enumerate() {
                    let active = self.shape_fill.eq_ignore_ascii_case(hex);
                    let hex_s = (*hex).to_owned();
                    r2 = r2.child(swatch_dot(
                        c,
                        ("sh-fcol", i),
                        hex,
                        name,
                        active,
                        17.,
                        cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.shape_fill = hex_s.clone();
                            cx.notify();
                        }),
                    ));
                }
                pop = pop.child(r2).child(divider_h(c));

                let styles = [
                    (StrokeStyle::Solid, "Linia ciągła"),
                    (StrokeStyle::Dashed, "Linia przerywana"),
                    (StrokeStyle::Dotted, "Linia kropkowana"),
                ];
                let mut r3 = h_row().gap(px(4.)).justify_center();
                for (i, (st, lbl)) in styles.into_iter().enumerate() {
                    let glyph = match st {
                        StrokeStyle::Solid => div().w(px(16.)).h(px(2.)).rounded_full().bg(c.ink),
                        StrokeStyle::Dashed => h_row()
                            .gap(px(2.))
                            .child(div().w(px(6.)).h(px(2.)).bg(c.ink))
                            .child(div().w(px(6.)).h(px(2.)).bg(c.ink)),
                        StrokeStyle::Dotted => h_row()
                            .gap(px(2.))
                            .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink))
                            .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink))
                            .child(div().w(px(2.5)).h(px(2.5)).rounded_full().bg(c.ink)),
                    };
                    r3 = r3.child(
                        icon_btn(
                            cx,
                            ("sh-st", i),
                            glyph,
                            self.shape_style == st,
                            false,
                            30.,
                            26.,
                            move |s, _, cx| {
                                s.shape_style = st;
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(lbl, None, None)),
                    );
                }
                pop = pop.child(r3);
            }
            DockMenu::Add => {
                let r = h_row()
                    .gap(px(4.))
                    .child(
                        icon_btn(
                            cx,
                            "add-img",
                            ic(I::Image, 16.),
                            false,
                            false,
                            34.,
                            32.,
                            |s, w, cx| {
                                s.dock_menu = None;
                                s.open_image_file_dialog(w, cx);
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Wstaw obraz",
                            None,
                            Some("PNG, JPEG, WebP · lub Ctrl+V ze schowka".into()),
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "add-pin",
                            ic(I::Bookmark, 16.),
                            self.tool == ToolKind::Pin,
                            false,
                            34.,
                            32.,
                            |s, w, cx| s.select_tool(ToolKind::Pin, w, cx),
                        )
                        .tooltip(sheet_tooltip(
                            "Postaw znacznik na kartce",
                            Some("B"),
                            Some("Nowa sekcja w spisie i nowy zakres zmiennych".into()),
                        )),
                    )
                    .child(
                        icon_btn(
                            cx,
                            "add-pdf",
                            ic(I::FileText, 16.),
                            self.pdf.open,
                            false,
                            34.,
                            32.,
                            |s, w, cx| {
                                s.dock_menu = None;
                                s.pdf.open = true;
                                s.request_pdf_visible_pages(w);
                                cx.notify();
                            },
                        )
                        .tooltip(sheet_tooltip(
                            "Otwórz panel PDF",
                            Some("Ctrl+Shift+P"),
                            None,
                        )),
                    );
                pop = pop.child(r);
            }
        }

        div()
            .absolute()
            .bottom(px(64.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(crate::motion::appear(
                pop,
                ("sheet-popover-entrance", menu as usize),
                6.,
            ))
    }

    // -----------------------------------------------------------------------
    // Left TOC Sidebar (Nested Markers, Filter, Inline Rename)
    // -----------------------------------------------------------------------

    fn render_toc_sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = themes::active(cx);
        let query = self.toc_filter.read(cx).value().to_string();
        let active_id = self.active_marker_id();
        let rows = flatten_visible_tree(&self.marker_tree, &self.collapsed_markers, &query);

        let mut list = v_col()
            .id("sheet-toc-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.))
            .gap(px(2.));

        if rows.is_empty() {
            list = list.child(
                v_col()
                    .w_full()
                    .items_center()
                    .py(px(32.))
                    .gap(px(8.))
                    .text_color(c.dim)
                    .child(ic(I::Bookmark, 22.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .child(if self.scene.markers.is_empty() {
                                "Brak znaczników"
                            } else {
                                "Brak wyników"
                            }),
                    ),
            );
        } else {
            for (idx, row_item) in rows.into_iter().enumerate() {
                let m = &row_item.node.marker;
                let id = m.id.clone();
                let is_active = active_id.as_deref() == Some(id.as_str());
                let has_kids = !row_item.node.children.is_empty();
                let collapsed = self.collapsed_markers.contains(&id);
                let editing = self.editing_marker_id.as_deref() == Some(id.as_str());
                let indent_px = (row_item.node.depth.min(5) as f32) * 14.0;
                let col_hex = row_item.node.effective_color.clone();

                let mut item_row = h_row()
                    .id(("toc-row", idx))
                    .w_full()
                    .pl(px(4. + indent_px))
                    .pr(px(4.))
                    .py(px(5.))
                    .gap(px(4.))
                    .rounded(px(8.))
                    .when(!row_item.matched, |el| el.opacity(0.55))
                    .bg(if is_active { c.peach } else { rgba(0x00000000) })
                    .hover(|b| b.bg(if is_active { c.peach } else { c.wash }))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener({
                        let id_jump = id.clone();
                        move |s, e: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if e.click_count() >= 2 && !s.read_only {
                                s.begin_rename_marker(&id_jump, w, cx);
                            } else {
                                s.jump_to_marker(&id_jump, cx);
                            }
                        }
                    }));

                if has_kids {
                    let cid = id.clone();
                    item_row = item_row.child(icon_btn(
                        cx,
                        ("toc-chev", idx),
                        ic(
                            if collapsed {
                                I::ChevronRight
                            } else {
                                I::ChevronDown
                            },
                            12.,
                        ),
                        false,
                        false,
                        18.,
                        18.,
                        move |s, _, cx| {
                            if !s.collapsed_markers.remove(&cid) {
                                s.collapsed_markers.insert(cid.clone());
                            }
                            cx.notify();
                        },
                    ));
                } else {
                    item_row = item_row.child(div().w(px(18.)).flex_none());
                }

                let cid_col = id.clone();
                item_row = item_row.child(
                    div()
                        .id(("toc-dot", idx))
                        .w(px(10.))
                        .h(px(10.))
                        .flex_none()
                        .rounded_full()
                        .bg(hex_to_rgba(&col_hex, 255))
                        .when(!self.read_only, |el| {
                            el.cursor_pointer()
                                .tooltip(sheet_tooltip("Zmień kolor", None, None))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.cycle_marker_col(&cid_col, cx);
                                }))
                        }),
                );

                if editing {
                    item_row = item_row.child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.marker_rename_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .text_size(px(12.5)),
                        ),
                    );
                } else {
                    let title_el = div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(if row_item.node.depth == 0 {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if m.done {
                            c.dim
                        } else if is_active {
                            c.red
                        } else {
                            c.ink
                        })
                        .when(m.done, |d| d.line_through())
                        .child(m.title.clone());
                    item_row = item_row.child(title_el);

                    if !self.read_only {
                        let id_child = id.clone();
                        let id_out = id.clone();
                        let id_in = id.clone();
                        let id_done = id.clone();
                        let id_del = id.clone();
                        let mut acts = h_row()
                            .gap(px(1.))
                            .flex_none()
                            .opacity(0.45)
                            .hover(|b| b.opacity(1.0));
                        acts = acts
                            .child(
                                icon_btn(
                                    cx,
                                    ("toc-sub", idx),
                                    ic(I::Plus, 11.),
                                    false,
                                    false,
                                    18.,
                                    18.,
                                    move |s, w, cx| {
                                        s.add_marker_at(Some(&id_child), "", None, w, cx);
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Dodaj podpunkt",
                                    None,
                                    None,
                                )),
                            )
                            .when(row_item.node.depth > 0, |el| {
                                el.child(
                                    icon_btn(
                                        cx,
                                        ("toc-out", idx),
                                        ic(I::ChevronLeft, 11.),
                                        false,
                                        false,
                                        18.,
                                        18.,
                                        move |s, _, cx| {
                                            s.outdent_marker_item(&id_out, cx);
                                        },
                                    )
                                    .tooltip(sheet_tooltip(
                                        "Wyżej w hierarchii",
                                        None,
                                        None,
                                    )),
                                )
                            })
                            .child(
                                icon_btn(
                                    cx,
                                    ("toc-in", idx),
                                    ic(I::ChevronRight, 11.),
                                    false,
                                    false,
                                    18.,
                                    18.,
                                    move |s, _, cx| {
                                        s.indent_marker_item(&id_in, cx);
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Wcięcie pod poprzedni",
                                    None,
                                    None,
                                )),
                            )
                            .child(
                                icon_btn(
                                    cx,
                                    ("toc-done", idx),
                                    ic(I::Check, 11.),
                                    m.done,
                                    false,
                                    18.,
                                    18.,
                                    move |s, _, cx| {
                                        s.toggle_marker_done(&id_done, cx);
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Oznacz jako zrobione",
                                    None,
                                    None,
                                )),
                            )
                            .child(
                                danger_icon_btn(
                                    cx,
                                    ("toc-del", idx),
                                    ic(I::Trash, 11.),
                                    false,
                                    18.,
                                    18.,
                                    move |s, _, cx| {
                                        s.remove_marker_item(&id_del, cx);
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Usuń znacznik",
                                    None,
                                    None,
                                )),
                            );
                        item_row = item_row.child(acts);
                    }
                }

                list = list.child(item_row);
            }
        }

        v_col()
            .id("sheet-toc-sidebar")
            .occlude()
            .w(px(238.))
            .h_full()
            .flex_none()
            .bg(c.paper)
            .border_r_1()
            .border_color(c.line)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                h_row()
                    .p(px(8.))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(c.wash)
                    .child(ic(I::Search, 13.).text_color(c.dim))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.toc_filter)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .text_size(px(12.5)),
                        ),
                    )
                    .when(!self.read_only, |el| {
                        el.child(
                            icon_btn(
                                cx,
                                "toc-add-top",
                                ic(I::Plus, 14.),
                                false,
                                false,
                                24.,
                                24.,
                                |s, w, cx| {
                                    s.add_marker_at(None, "", None, w, cx);
                                },
                            )
                            .tooltip(sheet_tooltip(
                                "Dodaj znacznik tutaj",
                                Some("B"),
                                Some("Rozpoczyna nową sekcję i nowy zakres zmiennych".into()),
                            )),
                        )
                    }),
            )
            .child(list)
    }

    // -----------------------------------------------------------------------
    // Right PDF Exercise Drawer (Hayro preview + rectangular snip cropper)
    // -----------------------------------------------------------------------

    fn render_pdf_drawer(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = themes::active(cx);
        let hdr = h_row()
            .px(px(8.))
            .py(px(6.))
            .gap(px(4.))
            .border_b_1()
            .border_color(c.wash)
            .child(
                icon_btn(
                    cx,
                    "pdf-open-file",
                    ic(I::Plus, 14.),
                    false,
                    false,
                    26.,
                    26.,
                    |s, w, cx| {
                        s.open_pdf_file_dialog(w, cx);
                    },
                )
                .tooltip(sheet_tooltip("Otwórz plik PDF z dysku", None, None)),
            )
            .when(self.pdf.page_count > 0, |el| {
                el.child(
                    icon_btn(
                        cx,
                        "pdf-prev-page",
                        ic(I::ChevronLeft, 14.),
                        false,
                        self.pdf.page_index == 0,
                        24.,
                        26.,
                        |s, w, cx| s.step_pdf_page(-1, w, cx),
                    )
                    .tooltip(sheet_tooltip("Poprzednia strona", None, None)),
                )
                .child(
                    div().w(px(36.)).child(
                        Input::new(&self.pdf_page_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .text_size(px(12.)),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(c.dim)
                        .child(format!("/{}", self.pdf.page_count)),
                )
                .child(
                    icon_btn(
                        cx,
                        "pdf-next-page",
                        ic(I::ChevronRight, 14.),
                        false,
                        self.pdf.page_index + 1 >= self.pdf.page_count,
                        24.,
                        26.,
                        |s, w, cx| s.step_pdf_page(1, w, cx),
                    )
                    .tooltip(sheet_tooltip("Następna strona", None, None)),
                )
            })
            .child(div().flex_1())
            .child(
                icon_btn(
                    cx,
                    "pdf-z-out",
                    ic(I::ZoomOut, 13.),
                    false,
                    false,
                    24.,
                    26.,
                    |s, w, cx| {
                        s.pdf.zoom = (s.pdf.zoom - 0.2).clamp(0.6, 2.2);
                        s.request_pdf_visible_pages(w);
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip("Pomniejsz PDF", None, None)),
            )
            .child(
                icon_btn(
                    cx,
                    "pdf-z-in",
                    ic(I::ZoomIn, 13.),
                    false,
                    false,
                    24.,
                    26.,
                    |s, w, cx| {
                        s.pdf.zoom = (s.pdf.zoom + 0.2).clamp(0.6, 2.2);
                        s.request_pdf_visible_pages(w);
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip("Powiększ PDF", None, None)),
            )
            .child(
                icon_btn(
                    cx,
                    "pdf-autohide",
                    ic(I::Pin, 13.),
                    self.pdf.auto_collapse,
                    false,
                    24.,
                    26.,
                    |s, _, cx| {
                        s.pdf.auto_collapse = !s.pdf.auto_collapse;
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip(
                    "Schowaj po wycięciu",
                    None,
                    Some("Automatycznie zamyka panel po wstawieniu wycinka".into()),
                )),
            )
            .child(
                icon_btn(
                    cx,
                    "pdf-close",
                    ic(I::X, 14.),
                    false,
                    false,
                    24.,
                    26.,
                    |s, _, cx| {
                        s.pdf.open = false;
                        cx.notify();
                    },
                )
                .tooltip(sheet_tooltip("Zamknij panel PDF", None, None)),
            );

        let mut note_pdfs_bar = None;
        if !self.pdf.note_pdfs.is_empty() {
            let mut pills = h_row()
                .flex_wrap()
                .px(px(8.))
                .py(px(5.))
                .gap(px(4.))
                .border_b_1()
                .border_color(c.wash);
            for (i, npdf) in self.pdf.note_pdfs.iter().enumerate() {
                let id = npdf.id.clone();
                let active = self.pdf.bytes.is_some() && self.pdf.title == npdf.title;
                pills = pills.child(
                    div()
                        .id(("note-pdf-pill", i))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(7.))
                        .bg(if active { c.peach } else { c.wash })
                        .text_color(if active { c.red } else { c.ink })
                        .hover(|b| b.bg(c.peach))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .max_w(px(150.))
                        .truncate()
                        .child(npdf.title.clone())
                        .tooltip(sheet_tooltip(
                            npdf.title.clone(),
                            None,
                            Some(format!("Załącznik PDF · {} str.", npdf.pages).into()),
                        ))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.load_note_pdf(&id, w, cx);
                        })),
                );
            }
            note_pdfs_bar = Some(pills);
        }

        let entity_bounds = cx.entity().clone();
        let viewport: AnyElement = if let Some(err) = &self.pdf.error {
            v_col()
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(16.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(c.red)
                        .child(err.clone()),
                )
                .into_any_element()
        } else if self.pdf.bytes.is_none() {
            v_col()
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(16.))
                .gap(px(10.))
                .text_color(c.dim)
                .child(ic(I::FileText, 26.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .child("Otwórz plik PDF lub wybierz załącznik notatki"),
                )
                .into_any_element()
        } else {
            let (pw, ph) = self
                .pdf
                .page_sizes
                .get(self.pdf.page_index as usize)
                .copied()
                .unwrap_or((595.0, 842.0));
            let disp_w = ((self.pdf.width - 28.0) * self.pdf.zoom).max(200.0);
            let disp_h = disp_w * (ph / pw.max(1.0));
            let page_img = self
                .pdf
                .page_cache
                .iter()
                .filter(|(k, _)| k.0 == self.pdf.page_index)
                .max_by_key(|(k, _)| k.1)
                .map(|(_, im)| im.clone());

            let bounds_tracker = canvas(
                move |bounds, _, cx| {
                    entity_bounds.update(cx, |s, _| {
                        s.pdf.page_bounds = bounds;
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0();

            let mut page_box = div()
                .id("pdf-page-box")
                .relative()
                .w(px(disp_w))
                .h(px(disp_h))
                .flex_none()
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .shadow_md()
                .cursor(if self.read_only {
                    CursorStyle::Arrow
                } else {
                    CursorStyle::Crosshair
                })
                .child(bounds_tracker)
                .when_some(page_img, |el, im| {
                    el.child(img(ImageSource::Render(im)).size_full())
                })
                .when(!self.read_only, |el| {
                    el.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let b = s.pdf.page_bounds;
                            let w_px = f32::from(b.size.width).max(1.0);
                            let h_px = f32::from(b.size.height).max(1.0);
                            let nx = (f32::from(e.position.x - b.origin.x) / w_px).clamp(0.0, 1.0);
                            let ny = (f32::from(e.position.y - b.origin.y) / h_px).clamp(0.0, 1.0);
                            let pt = PointF::new(nx, ny);
                            s.pdf.dragging_sel = true;
                            s.pdf.drag_start = pt;
                            s.pdf.drag_shift = e.modifiers.shift;
                            s.pdf.selection = Some(RectF::from_points(pt, pt));
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                        if !s.pdf.dragging_sel {
                            return;
                        }
                        let b = s.pdf.page_bounds;
                        let w_px = f32::from(b.size.width).max(1.0);
                        let h_px = f32::from(b.size.height).max(1.0);
                        let nx = (f32::from(e.position.x - b.origin.x) / w_px).clamp(0.0, 1.0);
                        let ny = (f32::from(e.position.y - b.origin.y) / h_px).clamp(0.0, 1.0);
                        s.pdf.drag_shift = e.modifiers.shift;
                        s.pdf.selection =
                            Some(RectF::from_points(s.pdf.drag_start, PointF::new(nx, ny)));
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            if s.pdf.dragging_sel {
                                s.pdf.dragging_sel = false;
                                if s.pdf
                                    .selection
                                    .is_some_and(|r| r.width() < 0.02 || r.height() < 0.02)
                                {
                                    s.pdf.selection = None;
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            if s.pdf.dragging_sel {
                                s.pdf.dragging_sel = false;
                                if s.pdf
                                    .selection
                                    .is_some_and(|r| r.width() < 0.02 || r.height() < 0.02)
                                {
                                    s.pdf.selection = None;
                                }
                                cx.notify();
                            }
                        }),
                    )
                });

            if let Some(sel) = self.pdf.selection {
                let sx = sel.left * disp_w;
                let sy = sel.top * disp_h;
                let sw = sel.width() * disp_w;
                let sh = sel.height() * disp_h;
                page_box = page_box.child(
                    div()
                        .absolute()
                        .left(px(sx))
                        .top(px(sy))
                        .w(px(sw))
                        .h(px(sh))
                        .rounded(px(3.))
                        .bg(c.red.opacity(0.11))
                        .border_1()
                        .border_color(c.red),
                );
                if !self.pdf.dragging_sel && sw > 16.0 && sh > 12.0 {
                    let bx = (sx + sw - 92.0).clamp(4.0, (disp_w - 96.0).max(4.0));
                    let by = if sy + sh + 34.0 < disp_h {
                        sy + sh + 6.0
                    } else {
                        (sy - 34.0).max(4.0)
                    };
                    page_box = page_box.child(
                        h_row()
                            .id("pdf-crop-actions")
                            .occlude()
                            .absolute()
                            .left(px(bx))
                            .top(px(by))
                            .p(px(3.))
                            .gap(px(2.))
                            .rounded(px(9.))
                            .bg(c.paper)
                            .shadow_lg()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                icon_btn(
                                    cx,
                                    "pdf-snip-only",
                                    ic(I::Scissors, 13.),
                                    false,
                                    self.pdf.cropping,
                                    26.,
                                    24.,
                                    |s, _, cx| s.trigger_pdf_crop(false, cx),
                                )
                                .tooltip(sheet_tooltip(
                                    "Wklej na kartkę",
                                    Some("Enter"),
                                    None,
                                )),
                            )
                            .child(
                                icon_btn(
                                    cx,
                                    "pdf-snip-pin",
                                    ic(I::Bookmark, 13.).text_color(c.red),
                                    false,
                                    self.pdf.cropping,
                                    26.,
                                    24.,
                                    |s, _, cx| s.trigger_pdf_crop(true, cx),
                                )
                                .tooltip(sheet_tooltip(
                                    "Wklej + utwórz znacznik",
                                    Some("Shift+Enter"),
                                    Some("Dodaje też nowy zakres w spisie treści".into()),
                                )),
                            )
                            .child(
                                icon_btn(
                                    cx,
                                    "pdf-snip-cancel",
                                    ic(I::X, 13.),
                                    false,
                                    false,
                                    24.,
                                    24.,
                                    |s, _, cx| {
                                        s.pdf.selection = None;
                                        cx.notify();
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Anuluj",
                                    Some("Esc"),
                                    None,
                                )),
                            ),
                    );
                }
            }

            div()
                .id("pdf-scroll-area")
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .p(px(12.))
                .bg(c.wash)
                .child(div().w_full().flex().justify_center().child(page_box))
                .into_any_element()
        };

        let resize_strip = div()
            .id("pdf-resize-strip")
            .w(px(5.))
            .h_full()
            .flex_none()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|b| b.bg(c.red.opacity(0.20)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.pdf.resizing = true;
                    s.pdf.resize_start_x = f32::from(e.position.x);
                    s.pdf.resize_start_w = s.pdf.width;
                    cx.notify();
                }),
            );

        h_row()
            .id("sheet-pdf-drawer")
            .occlude()
            .w(px(self.pdf.width))
            .h_full()
            .flex_none()
            .bg(c.paper)
            .border_l_1()
            .border_color(c.line)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(resize_strip)
            .child(
                v_col()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(hdr)
                    .when_some(note_pdfs_bar, |el, bar| el.child(bar))
                    .child(viewport),
            )
    }

    // -----------------------------------------------------------------------
    // Spotlight Quick Jump (Ctrl+K)
    // -----------------------------------------------------------------------

    fn quick_jump_results(&self, cx: &App) -> Vec<JumpItem> {
        let q = fold_text(&self.quick_jump.input.read(cx).value())
            .trim()
            .to_owned();
        let mut items = Vec::new();
        for node in &self.marker_tree.ordered_flat {
            let matches = q.is_empty()
                || fold_text(&node.breadcrumb).contains(&q)
                || fold_text(&node.marker.title).contains(&q);
            if matches {
                items.push(JumpItem {
                    dot_hex: Some(node.effective_color.clone()),
                    kind_icon: I::Bookmark,
                    title: node.marker.title.clone(),
                    subtitle: node.breadcrumb.clone(),
                    target: JumpTarget::Marker(node.marker.id.clone()),
                });
            }
        }
        for el in &self.scene.elements {
            if el.is_deleted {
                continue;
            }
            if let Some(f) = el.formula() {
                if q.is_empty() || fold_text(f).contains(&q) {
                    items.push(JumpItem {
                        dot_hex: None,
                        kind_icon: I::Sparkles,
                        title: f.to_owned(),
                        subtitle: format!("Strona {}", (el.y / 1123.0).floor() as u32 + 1),
                        target: JumpTarget::Element {
                            id: el.id.clone(),
                            y: el.y,
                        },
                    });
                }
            } else if el.kind == "text" && !el.text.trim().is_empty() {
                let first_line = el.text.lines().next().unwrap_or("").trim();
                if q.is_empty() || fold_text(&el.text).contains(&q) {
                    items.push(JumpItem {
                        dot_hex: None,
                        kind_icon: I::Type,
                        title: first_line.chars().take(60).collect(),
                        subtitle: format!("Strona {}", (el.y / 1123.0).floor() as u32 + 1),
                        target: JumpTarget::Element {
                            id: el.id.clone(),
                            y: el.y,
                        },
                    });
                }
            }
        }
        items.truncate(16);
        items
    }

    pub fn activate_quick_jump_cursor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let items = self.quick_jump_results(cx);
        if items.is_empty() {
            self.quick_jump.open = false;
            self.focus_handle.focus(w, cx);
            cx.notify();
            return;
        }
        let idx = self.quick_jump.cursor.min(items.len() - 1);
        match &items[idx].target {
            JumpTarget::Marker(id) => {
                self.toc_open = true;
                self.jump_to_marker(id, cx);
            }
            JumpTarget::Element { id, y } => {
                self.selected_ids = std::collections::HashSet::from([id.clone()]);
                self.scroll_to_scene_y(f64::from(*y), cx);
                self.flash_marker = None;
            }
        }
        self.quick_jump.open = false;
        self.focus_handle.focus(w, cx);
        cx.notify();
    }

    fn render_quick_jump_modal(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = themes::active(cx);
        let items = self.quick_jump_results(cx);
        let cur = if items.is_empty() {
            0
        } else {
            self.quick_jump.cursor.min(items.len() - 1)
        };

        let mut list = v_col()
            .id("qj-list")
            .max_h(px(320.))
            .overflow_y_scroll()
            .p(px(6.))
            .gap(px(2.));

        if items.is_empty() {
            list = list.child(
                div()
                    .p(px(18.))
                    .text_center()
                    .text_size(px(12.5))
                    .text_color(c.dim)
                    .child("Brak pasujących znaczników ani treści"),
            );
        } else {
            for (i, item) in items.into_iter().enumerate() {
                let selected = i == cur;
                list = list.child(
                    h_row()
                        .id(("qj-item", i))
                        .px(px(10.))
                        .py(px(7.))
                        .gap(px(8.))
                        .rounded(px(9.))
                        .bg(if selected { c.peach } else { rgba(0x00000000) })
                        .hover(|b| b.bg(c.wash))
                        .cursor_pointer()
                        .child(if let Some(hex) = item.dot_hex {
                            div()
                                .w(px(8.))
                                .h(px(8.))
                                .flex_none()
                                .rounded_full()
                                .bg(hex_to_rgba(&hex, 255))
                                .into_any_element()
                        } else {
                            ic(item.kind_icon, 13.).text_color(c.dim).into_any_element()
                        })
                        .child(
                            v_col()
                                .flex_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if selected { c.red } else { c.ink })
                                        .child(item.title),
                                )
                                .when(!item.subtitle.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(c.dim)
                                            .child(item.subtitle),
                                    )
                                }),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.quick_jump.cursor = i;
                            s.activate_quick_jump_cursor(w, cx);
                        })),
                );
            }
        }

        div()
            .id("qj-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x1f1c1a2e))
            .flex()
            .justify_center()
            .items_start()
            .pt(px(74.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| {
                    cx.stop_propagation();
                    s.quick_jump.open = false;
                    s.focus_handle.focus(w, cx);
                    cx.notify();
                }),
            )
            .child(
                v_col()
                    .id("qj-card")
                    .w(px(450.))
                    .max_w(px(450.))
                    .rounded(px(16.))
                    .bg(c.paper)
                    .border_1()
                    .border_color(c.line)
                    .shadow_xl()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_row()
                            .px(px(12.))
                            .py(px(9.))
                            .gap(px(8.))
                            .border_b_1()
                            .border_color(c.wash)
                            .child(ic(I::Search, 15.).text_color(c.dim))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.quick_jump.input)
                                        .appearance(false)
                                        .bordered(false)
                                        .focus_bordered(false)
                                        .text_size(px(13.5)),
                                ),
                            )
                            .child(
                                icon_btn(
                                    cx,
                                    "qj-close",
                                    ic(I::X, 14.),
                                    false,
                                    false,
                                    24.,
                                    24.,
                                    |s, w, cx| {
                                        s.quick_jump.open = false;
                                        s.focus_handle.focus(w, cx);
                                        cx.notify();
                                    },
                                )
                                .tooltip(sheet_tooltip(
                                    "Zamknij",
                                    Some("Esc"),
                                    None,
                                )),
                            ),
                    )
                    .child(list),
            )
    }

    fn adjust_selected_font_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        if self.read_only || self.selected_ids.is_empty() {
            return;
        }
        self.push_history();
        for el in &mut self.scene.elements {
            if !el.is_deleted && self.selected_ids.contains(&el.id) && el.kind == "text" {
                el.font_size = (el.font_size + delta).clamp(12.0, 96.0);
                let (w, h) = measure_text_block(&el.text, el.font_size, el.font_family);
                el.width = w;
                el.height = h;
                el.version += 1;
            }
        }
        cx.notify();
    }
}

fn swatch_dot(
    c: Colors,
    id: impl Into<ElementId>,
    hex: &str,
    name: &'static str,
    active: bool,
    sz: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let is_transparent = hex == "transparent";
    div()
        .id(id)
        .w(px(sz))
        .h(px(sz))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(if is_transparent {
            c.paper
        } else {
            hex_to_rgba(hex, 255)
        })
        .border(px(if active { 2.0 } else { 1.0 }))
        .border_color(if active { c.red } else { c.dim })
        .when(is_transparent, |d| {
            d.child(ic(I::Slash, sz * 0.56).text_color(c.dim))
        })
        .cursor_pointer()
        .hover(|b| b.opacity(0.86))
        .tooltip(sheet_tooltip(name, None, None))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
}

fn font_switch_pill(
    cx: &mut Context<CanvasEditor>,
    id: impl Into<ElementId>,
    kind: FontKind,
    active: bool,
    inline_text_only: Option<u8>,
) -> Stateful<Div> {
    let (sample, tip_title, tip_hint) = match kind {
        FontKind::Handwritten => (
            "Aa",
            "Pismo odręczne",
            "Czcionka Kalam jak odręczna notatka",
        ),
        FontKind::Sans => ("Aa", "Czcionka prosta", "Nowoczesny krój bezszeryfowy"),
        FontKind::Mono => (
            "01",
            "Stałoszerokościowa",
            "Krój maszynowy do kodu i wzorów",
        ),
    };
    let code = kind.code();
    icon_btn(
        cx,
        id,
        div()
            .font_family(kind.gpui_family())
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .child(sample),
        active,
        false,
        28.,
        26.,
        move |s, w, cx| {
            if inline_text_only.is_some() {
                if let Some(it) = s.inline_text.as_mut() {
                    it.font_family = code;
                    it.input.update(cx, |inp, cx| inp.focus(w, cx));
                    cx.notify();
                }
            } else {
                s.apply_font_to_selected(code, cx);
            }
        },
    )
    .tooltip(sheet_tooltip(tip_title, None, Some(tip_hint.into())))
}
