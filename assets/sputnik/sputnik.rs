//! Real-time 3D minimalist ceramic-white Sputnik satellite canvas renderer for GPUI.
//! Pure studio lighting, depth-sorted swept antennas, architectural equatorial seam,
//! voice-reactive acoustic aura, and floating soft ground shadow.

use gpui::{prelude::*, *};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SputnikPhase {
    Idle,
    Listening,
    Thinking,
    Speaking,
    Downloading,
}

#[derive(Clone, Copy)]
struct Vec3(f32, f32, f32);

impl Vec3 {
    fn rotate_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self(self.0, self.1 * c - self.2 * s, self.1 * s + self.2 * c)
    }
    fn rotate_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self(self.0 * c + self.2 * s, self.1, -self.0 * s + self.2 * c)
    }
    fn rotate_z(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self(self.0 * c - self.1 * s, self.0 * s + self.1 * c, self.2)
    }
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    fn scale(self, k: f32) -> Self {
        Self(self.0 * k, self.1 * k, self.2 * k)
    }
}

fn fill_ellipse(w: &mut Window, cx: f32, cy: f32, rx: f32, ry: f32, steps: usize, color: Hsla) {
    if rx <= 0.2 || ry <= 0.2 {
        return;
    }
    let mut pb = PathBuilder::fill();
    for i in 0..steps {
        let ang = (i as f32 / steps as f32) * TAU;
        let pt = point(px(cx + ang.cos() * rx), px(cy + ang.sin() * ry));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    pb.close();
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_ellipse(
    w: &mut Window,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    steps: usize,
    width: f32,
    color: Hsla,
) {
    if rx <= 0.5 || ry <= 0.5 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(width));
    for i in 0..=steps {
        let ang = (i as f32 / steps as f32) * TAU;
        let pt = point(px(cx + ang.cos() * rx), px(cy + ang.sin() * ry));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

/// Paint a tapered 3D cylindrical rod between two projected 2D endpoints.
fn paint_tapered_rod(
    w: &mut Window,
    p0: (f32, f32),
    p1: (f32, f32),
    r0: f32,
    r1: f32,
    color: Hsla,
) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let mut pb = PathBuilder::fill();
    pb.move_to(point(px(p0.0 + nx * r0), px(p0.1 + ny * r0)));
    pb.line_to(point(px(p1.0 + nx * r1), px(p1.1 + ny * r1)));
    pb.line_to(point(px(p1.0 - nx * r1), px(p1.1 - ny * r1)));
    pb.line_to(point(px(p0.0 - nx * r0), px(p0.1 - ny * r0)));
    pb.close();
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

fn hsla_rgb(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha.clamp(0.0, 1.0);
    c
}

/// Minimalist ceramic Sputnik satellite miniature icon for buttons (replaces plain mic icon).
pub fn sputnik_icon(size: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let s = f32::from(bounds.size.width)
                .min(f32::from(bounds.size.height))
                .min(size);
            let col: Hsla = color.into();
            let r = s * 0.23;
            let sx = cx + s * 0.12;
            let sy = cy - s * 0.12;

            // 4 iconic swept-back Sputnik antennas
            let dirs: [(f32, f32, f32); 4] = [
                (-0.44, 0.24, 1.05),
                (-0.34, 0.42, 1.00),
                (-0.18, 0.46, 0.92),
                (-0.46, 0.04, 0.90),
            ];
            for (dx, dy, len) in dirs {
                let mut pb = PathBuilder::stroke(px((s * 0.075).max(1.15)));
                pb.move_to(point(px(sx + dx * r * 1.4), px(sy + dy * r * 1.4)));
                pb.line_to(point(px(sx + dx * s * len), px(sy + dy * s * len)));
                if let Ok(path) = pb.build() {
                    w.paint_path(path, col);
                }
            }
            // Crisp sphere head + hollow ring
            fill_ellipse(w, sx, sy, r, r, 24, col);
            let mut inner = col;
            inner.a *= 0.35;
            stroke_ellipse(
                w,
                sx,
                sy,
                r * 1.38,
                r * 1.38,
                24,
                (s * 0.055).max(0.9),
                inner,
            );
        },
    )
    .size(px(size))
    .flex_none()
}

/// Interactive, 60fps-ready real-time 3D matte ceramic white Sputnik hero sculpture.
pub fn sputnik_3d_stage(
    time_secs: f32,
    phase: SputnikPhase,
    level: f32,
    dark_mode: bool,
    download_progress: Option<u8>,
    accent: Rgba,
) -> impl IntoElement + Styled {
    let ceramic = move |hex, alpha| {
        let base = rgb(hex);
        let tint = 0.36;
        Hsla::from(Rgba {
            r: base.r * (1. - tint) + accent.r * tint,
            g: base.g * (1. - tint) + accent.g * tint,
            b: base.b * (1. - tint) + accent.b * tint,
            a: alpha,
        })
    };
    let clamped_level = level.clamp(0.0, 1.0);
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            let cx = f32::from(bounds.origin.x) + bw * 0.5;
            let cy = f32::from(bounds.origin.y) + bh * 0.44;
            let base_r = (bw.min(bh) * 0.21).clamp(19.0, 68.0);

            // Organic zero-gravity floating choreography
            let speed = match phase {
                SputnikPhase::Idle => 0.42,
                SputnikPhase::Listening => 0.65,
                SputnikPhase::Thinking => 1.55,
                SputnikPhase::Speaking => 0.78,
                SputnikPhase::Downloading => 0.55,
            };
            let bob = (time_secs * 1.35).sin() * 6.5
                + if phase == SputnikPhase::Speaking {
                    (time_secs * 5.2).sin() * clamped_level * 3.0
                } else {
                    0.0
                };
            let sphere_y = cy + bob;
            let breathe = match phase {
                SputnikPhase::Speaking => 1.0 + clamped_level * 0.048,
                SputnikPhase::Listening => 1.0 + clamped_level * 0.032,
                _ => 1.0 + (time_secs * 1.4).sin() * 0.008,
            };
            let r = base_r * breathe;

            // 3D orientation (classic angled Sputnik silhouette, gently orbiting)
            let yaw = -0.58
                + match phase {
                    SputnikPhase::Thinking => time_secs * speed,
                    _ => (time_secs * speed).sin() * 0.34 + time_secs * 0.14,
                };
            let pitch = 0.24
                + match phase {
                    SputnikPhase::Listening => -0.10 - clamped_level * 0.08,
                    SputnikPhase::Speaking => {
                        (time_secs * 3.1).sin() * 0.06 * (0.4 + clamped_level)
                    }
                    _ => (time_secs * 0.72).cos() * 0.09,
                };
            let roll = -0.44 + (time_secs * 0.51).sin() * 0.06;

            let transform = |v: Vec3| -> Vec3 { v.rotate_x(pitch).rotate_y(yaw).rotate_z(roll) };
            let focal = r * 5.4;
            let project = |v: Vec3| -> (f32, f32, f32) {
                let persp = focal / (focal - v.2);
                (cx + v.0 * persp, sphere_y + v.1 * persp, persp)
            };

            // 1. Soft multi-layered floating studio contact shadow directly below Sputnik
            let shadow_y = cy + base_r * 1.62;
            let altitude_factor = 1.0 - (bob / 48.0).clamp(-0.18, 0.18);
            let shadow_rx = base_r * 0.92 * altitude_factor;
            let shadow_ry = base_r * 0.21 * altitude_factor;
            let shadow_hex = if dark_mode { 0x000000 } else { 0x1a1a22 };
            let shadow_peak = if dark_mode { 0.42 } else { 0.11 };
            for layer in (0..7).rev() {
                let t = (layer as f32 + 1.0) / 7.0;
                let k = 0.45 + t * 0.85;
                let alpha = shadow_peak * (1.0 - t * 0.78) * altitude_factor * 0.32;
                fill_ellipse(
                    w,
                    cx + 3.0,
                    shadow_y,
                    shadow_rx * k,
                    shadow_ry * k,
                    40,
                    hsla_rgb(shadow_hex, alpha),
                );
            }

            // 2. Subtle voice-reactive concentric studio aura rings (minimalist monochrome)
            if matches!(phase, SputnikPhase::Listening | SputnikPhase::Speaking) {
                let ring_hex = if dark_mode { 0xffffff } else { 0x202024 };
                for i in 0..3 {
                    let frac = (time_secs
                        * (if phase == SputnikPhase::Listening {
                            0.65
                        } else {
                            0.85
                        })
                        + i as f32 / 3.0)
                        % 1.0;
                    let expand = r * (1.22 + frac * (0.85 + clamped_level * 0.55));
                    let fade = (1.0 - frac).powf(1.7)
                        * (0.07 + clamped_level * 0.18)
                        * if dark_mode { 1.2 } else { 0.95 };
                    stroke_ellipse(
                        w,
                        cx,
                        sphere_y,
                        expand,
                        expand * 0.92,
                        56,
                        1.1,
                        hsla_rgb(ring_hex, fade),
                    );
                }
            } else if phase == SputnikPhase::Thinking {
                // Sleek inclined precision orbital hairline while searching/thinking
                let orbit_hex = if dark_mode { 0xffffff } else { 0x242428 };
                let mut pb = PathBuilder::stroke(px(1.2));
                let steps = 64;
                for i in 0..=steps {
                    let a = (i as f32 / steps as f32) * TAU;
                    let p = Vec3(a.cos() * r * 1.56, 0.0, a.sin() * r * 1.56)
                        .rotate_x(1.18)
                        .rotate_y(time_secs * 0.7)
                        .rotate_z(-0.28);
                    let (px2, py2, _) = project(p);
                    if i == 0 {
                        pb.move_to(point(px(px2), px(py2)));
                    } else {
                        pb.line_to(point(px(px2), px(py2)));
                    }
                }
                if let Ok(path) = pb.build() {
                    w.paint_path(
                        path,
                        hsla_rgb(orbit_hex, if dark_mode { 0.18 } else { 0.12 }),
                    );
                }
                // Tiny orbiting ceramic beacon dot
                let ba = time_secs * 2.3;
                let bp = Vec3(ba.cos() * r * 1.56, 0.0, ba.sin() * r * 1.56)
                    .rotate_x(1.18)
                    .rotate_y(time_secs * 0.7)
                    .rotate_z(-0.28);
                let (bx, by, _) = project(bp);
                fill_ellipse(
                    w,
                    bx,
                    by,
                    3.2,
                    3.2,
                    16,
                    hsla_rgb(if dark_mode { 0xffffff } else { 0x202024 }, 0.65),
                );
            } else if phase == SputnikPhase::Downloading
                && let Some(pct) = download_progress
            {
                let track = hsla_rgb(if dark_mode { 0xffffff } else { 0x202024 }, 0.10);
                stroke_ellipse(w, cx, sphere_y, r * 1.48, r * 1.48, 56, 1.5, track);
                let sweep = (f32::from(pct.clamp(2, 100)) / 100.0) * TAU;
                let mut pb = PathBuilder::stroke(px(2.0));
                let segs = 48;
                for i in 0..=segs {
                    let a = -PI * 0.5 + sweep * (i as f32 / segs as f32);
                    let pt = point(
                        px(cx + a.cos() * r * 1.48),
                        px(sphere_y + a.sin() * r * 1.48),
                    );
                    if i == 0 {
                        pb.move_to(pt);
                    } else {
                        pb.line_to(pt);
                    }
                }
                if let Ok(path) = pb.build() {
                    w.paint_path(
                        path,
                        hsla_rgb(if dark_mode { 0xffffff } else { 0x202024 }, 0.68),
                    );
                }
            }

            // 3. Build 4 iconic 3D Sputnik antennas (swept back 35° around aft -X axis)
            struct Antenna {
                base: Vec3,
                tip: Vec3,
                avg_z: f32,
                base_z: f32,
                tip_z: f32,
            }
            let sweep_angle = 35.0_f32.to_radians();
            let antenna_len = r * 2.28;
            let vibe = if matches!(phase, SputnikPhase::Listening | SputnikPhase::Speaking) {
                clamped_level * 0.045
            } else {
                0.0
            };
            let mut antennas = Vec::with_capacity(4);
            for idx in 0..4 {
                let phi = (idx as f32) * (PI * 0.5) + PI * 0.25;
                let micro = (time_secs * 16.0 + idx as f32 * 1.7).sin() * vibe;
                // Mount point on rear hemisphere collar
                let mount_dir = Vec3(-0.42, phi.cos() * 0.907, phi.sin() * 0.907);
                let base_local = mount_dir.scale(r * 0.96);
                let sweep_dir = Vec3(
                    -sweep_angle.cos(),
                    phi.cos() * (sweep_angle.sin() + micro),
                    phi.sin() * (sweep_angle.sin() + micro),
                );
                let tip_local = base_local.add(sweep_dir.scale(antenna_len));
                let base = transform(base_local);
                let tip = transform(tip_local);
                antennas.push(Antenna {
                    base,
                    tip,
                    avg_z: (base.2 + tip.2) * 0.5,
                    base_z: base.2,
                    tip_z: tip.2,
                });
            }
            antennas.sort_by(|a, b| a.avg_z.total_cmp(&b.avg_z));

            let paint_antenna = |w: &mut Window, a: &Antenna| {
                let (bx, by, bp) = project(a.base);
                let (tx, ty, tp) = project(a.tip);
                // Depth-cued porcelain silver tone: rear antennas slightly darker, front bright white
                let depth_t = ((a.avg_z / (r * 2.0)) + 0.5).clamp(0.0, 1.0);
                let shade = if dark_mode {
                    (0xb8 as f32 + depth_t * 62.0) as u32
                } else {
                    (0xc4 as f32 + depth_t * 48.0) as u32
                };
                let rod_hex = (shade << 16) | (shade << 8) | (shade.saturating_add(4).min(255));
                // Subtle shadow edge underneath the white rod so it stays sculptural on white paper
                let outline_alpha = if dark_mode { 0.28 } else { 0.22 };
                paint_tapered_rod(
                    w,
                    (bx, by + 1.2),
                    (tx, ty + 1.0),
                    (2.85 * bp).max(1.8),
                    (0.95 * tp).max(0.65),
                    hsla_rgb(if dark_mode { 0x050508 } else { 0x6c6c78 }, outline_alpha),
                );
                paint_tapered_rod(
                    w,
                    (bx, by),
                    (tx, ty),
                    (2.3 * bp).max(1.5),
                    (0.68 * tp).max(0.5),
                    ceramic(rod_hex, 0.98),
                );
                // Subtle porcelain mounting collar cap if facing camera
                if a.base_z > -r * 0.15 {
                    fill_ellipse(
                        w,
                        bx,
                        by,
                        4.2 * bp,
                        4.2 * bp,
                        16,
                        hsla_rgb(if dark_mode { 0xd0d0d6 } else { 0xd8d8df }, 0.95),
                    );
                    fill_ellipse(
                        w,
                        bx - 0.8,
                        by - 0.8,
                        2.5 * bp,
                        2.5 * bp,
                        14,
                        hsla_rgb(0xffffff, 0.92),
                    );
                }
                // Delicate bright tip cap
                fill_ellipse(
                    w,
                    tx,
                    ty,
                    (1.15 * tp).max(0.8),
                    (1.15 * tp).max(0.8),
                    10,
                    hsla_rgb(0xffffff, 0.95),
                );
            };

            // Paint antennas BEHIND the sphere
            for a in antennas.iter().filter(|a| a.base_z < 0.0 && a.tip_z <= 0.0) {
                paint_antenna(w, a);
            }

            // 4. Pure Ceramic White 3D Sphere with studio key + bounce + rim lighting
            // Soft outer halo shadow on light backgrounds so pure white sphere reads like ceramic sculpture
            if !dark_mode {
                for step in (0..4).rev() {
                    let expand = 1.0 + (step as f32 + 1.0) * 0.032;
                    fill_ellipse(
                        w,
                        cx + 2.0,
                        sphere_y + 3.5,
                        r * expand,
                        r * expand,
                        48,
                        hsla_rgb(0x1f2029, 0.028 * (4 - step) as f32),
                    );
                }
            } else {
                // Soft subtle ambient bloom in dark mode
                for step in (0..4).rev() {
                    let expand = 1.0 + (step as f32 + 1.0) * 0.055;
                    fill_ellipse(
                        w,
                        cx,
                        sphere_y,
                        r * expand,
                        r * expand,
                        48,
                        hsla_rgb(0xffffff, 0.022 * (4 - step) as f32),
                    );
                }
            }

            // Base ceramic shadow hemisphere (cool porcelain grey underside)
            fill_ellipse(
                w,
                cx,
                sphere_y,
                r,
                r,
                64,
                ceramic(if dark_mode { 0xbcc0c8 } else { 0xd0d3da }, 1.0),
            );

            // Progressive 14-step Lambertian ceramic shading shifted smoothly toward upper-left key light
            let light_dx = -r * 0.28;
            let light_dy = -r * 0.30;
            let layers = 14usize;
            for i in 1..=layers {
                let t = i as f32 / layers as f32; // 0 -> full sphere shadow, 1 -> specular highlight core
                let radius = r * (1.0 - t * 0.68);
                let ox = cx + light_dx * t.powf(0.88);
                let oy = sphere_y + light_dy * t.powf(0.88);
                let luma = if dark_mode {
                    (194.0 + t.powf(0.62) * 61.0).min(255.0) as u32
                } else {
                    (214.0 + t.powf(0.55) * 41.0).min(255.0) as u32
                };
                let hex = (luma << 16) | (luma << 8) | (luma.saturating_add(2).min(255));
                fill_ellipse(
                    w,
                    ox,
                    oy,
                    radius,
                    radius,
                    52,
                    ceramic(hex, 0.42 + t * 0.34),
                );
            }

            // Soft studio bounce reflection along bottom-right rim (gives unmistakable 3D ceramic weight)
            fill_ellipse(
                w,
                cx + r * 0.24,
                sphere_y + r * 0.36,
                r * 0.56,
                r * 0.34,
                36,
                hsla_rgb(0xffffff, if dark_mode { 0.14 } else { 0.28 }),
            );

            // Satin specular key highlight
            fill_ellipse(
                w,
                cx - r * 0.30,
                sphere_y - r * 0.32,
                r * 0.24,
                r * 0.17,
                28,
                hsla_rgb(0xffffff, 0.85),
            );

            // 5. Genuine 3D Equatorial Structural Seam (front hemisphere z > 0 only!)
            let seam_steps = 72usize;
            let mut prev_front: Option<(f32, f32)> = None;
            let mut pb_seam_shadow = PathBuilder::stroke(px(1.35));
            let mut pb_seam_light = PathBuilder::stroke(px(0.9));
            let mut has_seam = false;
            for i in 0..=seam_steps {
                let a = (i as f32 / seam_steps as f32) * TAU;
                // Sputnik's iconic vertical joining flange lies in the YZ plane (x = 0)
                let p = transform(Vec3(0.0, a.cos() * r * 1.002, a.sin() * r * 1.002));
                if p.2 >= -r * 0.03 {
                    let (px2, py2, _) = project(p);
                    if let Some((lx, ly)) = prev_front {
                        pb_seam_shadow.move_to(point(px(lx), px(ly)));
                        pb_seam_shadow.line_to(point(px(px2), px(py2)));
                        pb_seam_light.move_to(point(px(lx - 0.9), px(ly - 0.9)));
                        pb_seam_light.line_to(point(px(px2 - 0.9), px(py2 - 0.9)));
                        has_seam = true;
                    }
                    prev_front = Some((px2, py2));
                } else {
                    prev_front = None;
                }
            }
            if has_seam {
                if let Ok(path) = pb_seam_shadow.build() {
                    w.paint_path(
                        path,
                        hsla_rgb(if dark_mode { 0x6b6f7a } else { 0x9c9fa8 }, 0.38),
                    );
                }
                if let Ok(path) = pb_seam_light.build() {
                    w.paint_path(path, hsla_rgb(0xffffff, 0.72));
                }
            }

            // Ultra-fine outer hairline contour so ceramic white never dissolves into white paper
            stroke_ellipse(
                w,
                cx,
                sphere_y,
                r,
                r,
                64,
                1.0,
                hsla_rgb(
                    if dark_mode { 0xffffff } else { 0x8e929c },
                    if dark_mode { 0.22 } else { 0.26 },
                ),
            );

            // 6. Paint antennas IN FRONT of (or partially sweeping past) the sphere
            for a in antennas
                .iter()
                .filter(|a| !(a.base_z < 0.0 && a.tip_z <= 0.0))
            {
                paint_antenna(w, a);
            }
        },
    )
    .w_full()
    .h(px(236.))
}
