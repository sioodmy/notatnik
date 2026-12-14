use super::{Activity, Model};
use crate::{Notebook, ui::row};
use gpui::{prelude::*, *};
use std::f32::consts::TAU;
use std::time::Instant;

const HOVER_TIME: f32 = 0.16;
const THINK_TIME: f32 = 2.0;
const FOUND_TIME: f32 = 0.64;
const SIZE: f32 = 48.;

#[derive(Clone, Copy, Default)]
struct BadgeHover {
    movement: Option<(Instant, f32, bool)>,
}

impl BadgeHover {
    fn value(self, now: Instant) -> (f32, bool) {
        self.movement.map_or((0., false), |(start, from, target)| {
            let time = (now.duration_since(start).as_secs_f32() / HOVER_TIME).min(1.0);
            let value = from + (if target { 1. } else { 0. } - from) * smooth(time);
            (value, time < 1.)
        })
    }

    fn set(&mut self, hovered: bool) {
        let now = Instant::now();
        self.movement = Some((now, self.value(now).0, hovered));
    }
}

pub(crate) struct Badge {
    notebook: WeakEntity<Notebook>,
    model: Model,
    hover: BadgeHover,
}

impl Badge {
    pub fn new(notebook: WeakEntity<Notebook>, model: Model) -> Self {
        Self {
            notebook,
            model,
            hover: BadgeHover::default(),
        }
    }
}

impl Render for Badge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let control = row().id("bielik-off");
        let (Some(notebook), Some(activity)) = (self.notebook.upgrade(), self.model.activity())
        else {
            return control;
        };
        let notebook = notebook.read(cx);
        let colors = notebook.colors();
        let tip = notebook.t(
            "Wyłącz Bielika na tę sesję",
            "Turn off Bielik for this session",
        );
        let hover = self.hover;

        control
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, app| {
                        let center = bounds.center();
                        let now = Instant::now();
                        let reduce_motion = app.reduce_motion();
                        let (mut amount, hovering) = hover.value(now);
                        if reduce_motion {
                            amount = if hover.movement.is_some_and(|(_, _, wanted)| wanted) {
                                1.
                            } else {
                                0.
                            };
                        }
                        let hover = amount;
                        let (mut ring, spin, mut found, active) = match activity {
                            Activity::Ready => (0., 0., 0., false),
                            Activity::Thinking(start) => {
                                let t = now.duration_since(start).as_secs_f32();
                                (ring_shape(t), t * 1.1 * TAU, 0., t < THINK_TIME)
                            }
                            Activity::Found(start, thinking) => {
                                let t = now.duration_since(start).as_secs_f32();
                                let turn = smooth((t / 0.18).min(1.));
                                let shape = turn * smooth(((FOUND_TIME - t) / 0.26).clamp(0., 1.));
                                let previous = thinking
                                    .map_or(0., |when| start.duration_since(when).as_secs_f32());
                                (
                                    ring_shape(previous) * (1. - turn),
                                    (previous + t) * 1.1 * TAU,
                                    shape,
                                    t < FOUND_TIME,
                                )
                            }
                        };
                        if reduce_motion {
                            ring = 0.;
                            found = 0.;
                        } else if active || hovering {
                            window.request_animation_frame();
                        }

                        let dim: Hsla = colors.dim.into();
                        let accent: Hsla = colors.red.into();
                        let color = dim.blend(accent.opacity(found.max(hover * 0.65)));
                        let idle = [
                            [(-7., -7.), (-7., 6.), (-2., 6.)],
                            [(2., -5.), (7., -5.), (7., 8.)],
                        ];
                        let cross = [
                            [(-5.5, -5.5), (0., 0.), (5.5, 5.5)],
                            [(5.5, -5.5), (0., 0.), (-5.5, 5.5)],
                        ];
                        let check = [
                            [(-7., 0.), (-2., 5.), (7., -5.)],
                            [(7., -5.), (7., -5.), (7., -5.)],
                        ];

                        for i in 0..2 {
                            let spinning = ring * (1. - hover);
                            let mut path = PathBuilder::stroke(px(1.55));
                            for j in 0..=20 {
                                let t = j as f32 / 20.;
                                let shape = mix(
                                    mix(segment(idle[i], t), segment(check[i], t), found),
                                    segment(cross[i], t),
                                    hover,
                                );
                                let angle = spin - TAU * 0.25 + t * 1.2 + i as f32 * 1.2;
                                let rim = (angle.cos() * 22.7, angle.sin() * 22.7);
                                let (x, y) = mix(shape, rim, spinning);
                                let point = center + point(px(x), px(y));
                                if j == 0 {
                                    path.move_to(point);
                                } else {
                                    path.line_to(point);
                                }
                            }
                            if let Ok(path) = path.build() {
                                let opacity = if i == 1 {
                                    1. - found * (1. - hover)
                                } else {
                                    1.
                                };
                                window.paint_path(path, color.opacity(opacity));
                            }
                        }
                        // Short comparison strokes merge into the outline or confirmation mark.
                        let detail = (1. - ring) * (1. - found) * (1. - hover);
                        if detail > 0.01 {
                            for (x, y, length) in [(-4., -3., 6.), (-4., 1., 4.), (0., 4., 4.)] {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        center + point(px(x), px(y)),
                                        size(px(length), px(1.4)),
                                    ),
                                    color.opacity(detail),
                                ));
                            }
                        }
                    },
                )
                .size_full(),
            )
            .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip).build(w, cx))
            .cursor_pointer()
            .on_click(cx.listener(|badge, _, _, cx| {
                cx.stop_propagation();
                badge.model.disable();
                badge.hover = BadgeHover::default();
                cx.notify();
            }))
            .size(px(SIZE))
            .p_0()
            .rounded_full()
            .bg(colors.paper)
            .border_1()
            .border_color(colors.line)
            .shadow_lg()
            .hover(|button| button.bg(colors.wash))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|s, hovered, _, cx| {
                s.hover.set(*hovered);
                cx.notify();
            }))
    }
}

fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn mix((x, y): (f32, f32), (a, b): (f32, f32), t: f32) -> (f32, f32) {
    (x + (a - x) * t, y + (b - y) * t)
}

fn segment([a, b, c]: [(f32, f32); 3], t: f32) -> (f32, f32) {
    if t < 0.5 {
        mix(a, b, 2. * t)
    } else {
        mix(b, c, 2. * t - 1.)
    }
}

fn ring_shape(t: f32) -> f32 {
    smooth((t / 0.18).min(1.)) * smooth(((THINK_TIME - t) / 0.24).clamp(0., 1.))
}
