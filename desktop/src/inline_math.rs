use super::*;
use notatnik_core::inline_math;
use std::sync::Arc;

pub struct FormulaImage {
    pub image: Arc<RenderImage>,
    size: Size<Pixels>,
    baseline: Option<Pixels>,
}

impl FormulaImage {
    pub fn new(source: &str, color: Rgba, scale: f32) -> Option<Self> {
        let formula = inline_math::render(source, u32::from(color) >> 8)?;
        let (image, _, _) =
            sheet::math_render::rasterize_svg_to_render_image(formula.svg.as_bytes(), scale * 2.)?;
        Some(Self {
            image,
            size: size(px(formula.width), px(formula.height)),
            baseline: formula.baseline.map(px),
        })
    }

    pub fn fit(&self, width: Pixels) -> Size<Pixels> {
        let scale = (width / self.size.width).min(1.);
        size(self.size.width * scale, self.size.height * scale)
    }

    pub fn baseline(&self, fitted: Size<Pixels>) -> Pixels {
        self.baseline.map_or(fitted.height / 2., |baseline| {
            baseline * (fitted.height / self.size.height)
        })
    }

    fn element(self, width: Pixels, scale: f32) -> Img {
        let fitted = self.fit(width / scale);
        img(self.image)
            .w(fitted.width * scale)
            .h(fitted.height * scale)
            .object_fit(ObjectFit::Fill)
    }
}

pub fn formula_element(source: &str, color: Rgba, width: Pixels, scale: f32) -> AnyElement {
    FormulaImage::new(source, color, scale).map_or_else(
        || div().child(source.to_owned()).into_any_element(),
        |formula| formula.element(width, 1.).into_any_element(),
    )
}

impl Notebook {
    pub fn open_formula(
        &mut self,
        target: Option<(usize, usize, String)>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.draft.as_ref().is_none_or(|draft| draft.read_only) {
            return;
        }
        let source = target.as_ref().map_or("", |(_, _, source)| source.as_str());
        self.form = input(source, "(x^2 + 1)/sqrt(x)", false, w, cx);
        cx.subscribe_in(&self.form, w, |s, _, event: &InputEvent, w, cx| {
            if s.panel == Panel::Formula {
                match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => s.confirm_formula(w, cx),
                    _ => {}
                }
            }
        })
        .detach();
        self.formula_target = target;
        self.panel = Panel::Formula;
        self.form.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn confirm_formula(&mut self, w: &mut Window, cx: &mut Cx) {
        let source = self.form.read(cx).value();
        if inline_math::render(&source, 0).is_none() {
            return;
        }
        let target = self.formula_target.take();
        self.dismiss(w, cx);
        if let Some(draft) = &self.draft {
            draft
                .body
                .update(cx, |ed, cx| ed.apply_formula(target, &source, w, cx));
        }
    }

    pub fn formula_dialog(&self, w: &Window, cx: &Cx) -> AnyElement {
        let c = self.colors();
        let source = self.form.read(cx).value();
        let width = px(440.).min(w.viewport_size().width - px(32.));
        let preview = FormulaImage::new(&source, c.ink, w.scale_factor());
        let valid = preview.is_some();
        let label = if self.formula_target.is_some() {
            self.t("Zapisz", "Save")
        } else {
            self.t("Wstaw", "Insert")
        };
        col()
            .id("formula-dialog")
            .w(width)
            .p_5()
            .gap_3()
            .bg(c.paper)
            .rounded(px(20.))
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.t("Wzór", "Formula")),
                    )
                    .child(btn(cx, "close-formula", icon(I::X), |s, w, cx| {
                        s.dismiss(w, cx)
                    })),
            )
            .child(Input::new(&self.form))
            .child(
                row()
                    .min_h(px(52.))
                    .p_2()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(c.wash)
                    .when_some(preview, |row, formula| {
                        row.child(formula.element((width - px(60.)).max(px(1.)), 1.4))
                    })
                    .when(!valid && !source.trim().is_empty(), |row| {
                        row.text_color(c.red).child(
                            self.t("Sprawdź zapis wyrażenia.", "Check the expression syntax."),
                        )
                    }),
            )
            .child(
                row().justify_end().child(
                    btn(cx, "confirm-formula", label, |s, w, cx| {
                        s.confirm_formula(w, cx)
                    })
                    .bg(c.peach)
                    .text_color(c.red)
                    .when(!valid, |button| button.opacity(0.5)),
                ),
            )
            .into_any_element()
    }
}
