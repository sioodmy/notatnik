//! Variable-width calligraphic ink engine, speed-adaptive stabilizer, Wacom hardware
//! pressure/tilt response curves, nib profiles, and straight-line snapping.

use super::model::{NibKind, PointF, StabilizerLevel};

pub const PEN_COLORS: &[(&str, &str)] = &[
    ("#262423", "Grafit"),
    ("#484f86", "Indygo"),
    ("#285d8f", "Kobalt"),
    ("#356e4d", "Las"),
    ("#754c91", "Śliwka"),
    ("#7a726a", "Szary"),
];

pub const HIGHLIGHT_COLORS: &[(&str, &str)] = &[
    ("#b4bff5", "Barwinkowy"),
    ("#d5aee4", "Liliowy"),
    ("#8cc5e8", "Błękitny"),
    ("#96d1a4", "Miętowy"),
];

pub const FILL_COLORS: &[(&str, &str)] = &[
    ("transparent", "Brak wypełnienia"),
    ("#edf0fb", "Indygo delikatne"),
    ("#eaf1f8", "Błękitny delikatny"),
    ("#eaf4ee", "Miętowy delikatny"),
    ("#f3edf7", "Lawendowy delikatny"),
    ("#f0f3f6", "Popielaty delikatny"),
];

pub const PEN_WIDTHS: &[(f32, &str)] = &[
    (1.0, "Cienkie"),
    (2.0, "Średnie"),
    (4.0, "Grube"),
    (6.0, "Bardzo grube"),
];

pub const ERASER_SIZES: &[(f32, &str)] = &[(10.0, "Mała"), (18.0, "Średnia"), (30.0, "Duża")];

#[derive(Clone, Copy, Debug)]
pub struct InkSample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub time_ms: f64,
}

/// Velocity-adaptive stabilizer (One-Euro inspired):
/// filters micro-jitter during slow precise strokes while dropping lag near zero
/// during fast Wacom handwriting loops.
pub fn stabilize_point(
    level: StabilizerLevel,
    prev: Option<InkSample>,
    raw_x: f32,
    raw_y: f32,
    time_ms: f64,
) -> (f32, f32) {
    let Some(pr) = prev else {
        return (raw_x, raw_y);
    };
    let (base_alpha, min_alpha, speed_scale) = match level {
        StabilizerLevel::Off => return (raw_x, raw_y),
        StabilizerLevel::Light => (0.34f32, 0.06f32, 0.28f32),
        StabilizerLevel::Strong => (0.64f32, 0.16f32, 0.20f32),
    };
    let dt = (time_ms - pr.time_ms).max(1.0) as f32;
    let speed = (raw_x - pr.x).hypot(raw_y - pr.y) / dt; // scene px / ms
    // Faster hand movement -> smaller alpha -> tighter tracking of tight letters
    let alpha = (base_alpha / (1.0 + speed * speed_scale * 4.0)).clamp(min_alpha, base_alpha);
    let sx = pr.x + (1.0 - alpha) * (raw_x - pr.x);
    let sy = pr.y + (1.0 - alpha) * (raw_y - pr.y);
    (sx, sy)
}

/// Compute calligraphic pressure from hardware stylus pressure + tilt (when available)
/// or high-precision pointer velocity dynamics (when drawing with mouse / emulated pointer).
pub fn compute_sample_pressure(
    nib: NibKind,
    prev: Option<InkSample>,
    x: f32,
    y: f32,
    time_ms: f64,
    hw_pressure: Option<f32>,
    tilt: (f32, f32),
) -> f32 {
    if nib == NibKind::Highlighter {
        return 0.5;
    }
    if let Some(raw_p) = hw_pressure.filter(|v| v.is_finite() && *v > 0.0) {
        let p = raw_p.clamp(0.01, 1.0);
        let tilt_mag = tilt.0.hypot(tilt.1).clamp(0.0, 1.0);
        let curved = match nib {
            // Soft ergonomic onset so light Wacom touches write cleanly without blobs
            NibKind::Pen => p.powf(0.82).clamp(0.08, 1.0),
            NibKind::Fountain => {
                let base = p.powf(0.72);
                let tilt_boost = 1.0 + tilt_mag * 0.22;
                let dir_mod = prev.map_or(1.0, |pr| {
                    let dx = x - pr.x;
                    let dy = y - pr.y;
                    if dx.hypot(dy) > 0.4 {
                        0.82 + (dy.atan2(dx) - 0.62).cos().abs() * 0.28
                    } else {
                        1.0
                    }
                });
                (base * tilt_boost * dir_mod).clamp(0.10, 1.0)
            }
            NibKind::Brush => {
                let tilt_boost = 1.0 + tilt_mag * 0.35;
                (p.powf(0.88) * 1.12 * tilt_boost).clamp(0.10, 1.0)
            }
            NibKind::Highlighter => 0.5,
        };
        return match prev {
            Some(pr) => (pr.pressure * 0.32 + curved * 0.68).clamp(0.08, 1.0),
            None => curved,
        };
    }

    // High-precision velocity-based fallback (mouse or compositor without raw pressure)
    let Some(prev) = prev else {
        return 0.48;
    };
    let dt = (time_ms - prev.time_ms).max(1.5) as f32;
    let dist = (x - prev.x).hypot(y - prev.y);
    let speed = dist / dt; // px per ms
    let target = (0.70 - speed * 0.22).clamp(0.24, 0.80);
    // Time-constant smoothing independent of 60Hz vs 200Hz Wacom report rate
    let blend = (1.0 - (-dt / 22.0).exp()).clamp(0.12, 0.55);
    let smoothed = prev.pressure + blend * (target - prev.pressure);
    match nib {
        NibKind::Brush => (smoothed * 1.15).clamp(0.18, 0.96),
        NibKind::Fountain => {
            let angle = (y - prev.y).atan2(x - prev.x);
            let nib_mod = 0.74 + (angle - 0.62).cos().abs() * 0.34;
            (smoothed * nib_mod).clamp(0.18, 0.96)
        }
        _ => smoothed.clamp(0.22, 0.86),
    }
}

/// Apply a subtle natural tail taper on stroke completion when using velocity-only input
/// so lifted handwriting finishes cleanly instead of leaving a blunt cap.
pub fn finalize_stroke_pressures(pressures: &mut [f32], has_hw_pressure: bool, nib: NibKind) {
    if nib == NibKind::Highlighter || pressures.len() < 4 || has_hw_pressure {
        return;
    }
    let n = pressures.len();
    pressures[n - 1] = (pressures[n - 1] * 0.72).max(0.16);
    pressures[n - 2] = (pressures[n - 2] * 0.88).max(0.20);
}

fn radius_at(pressure: f32, base_width: f32, nib: NibKind) -> f32 {
    let p = pressure.clamp(0.05, 1.0);
    let scale = match nib {
        NibKind::Highlighter => 1.0,
        NibKind::Pen => 0.32 + p * 0.92,
        NibKind::Fountain => 0.28 + p * 1.04,
        NibKind::Brush => 0.22 + p * 1.32,
    };
    (base_width * 0.52 * scale).max(0.35)
}

/// Corner-preserving Chaikin subdivision pass: rounds smooth curves while keeping sharp
/// handwriting cusps (`2`, `7`, `z`, `M`, `W`) crisp instead of mushing them.
fn chaikin_pass(points: &[[f32; 2]], pressures: &[f32]) -> (Vec<[f32; 2]>, Vec<f32>) {
    if points.len() < 3 {
        let mut p = pressures.to_vec();
        p.resize(points.len(), 0.5);
        return (points.to_vec(), p);
    }
    let n = points.len();
    let mut out_pts = Vec::with_capacity(n * 2);
    let mut out_p = Vec::with_capacity(n * 2);
    out_pts.push(points[0]);
    out_p.push(pressures.first().copied().unwrap_or(0.5));

    for i in 1..n - 1 {
        let prev = points[i - 1];
        let curr = points[i];
        let next = points[i + 1];
        let p_prev = pressures.get(i - 1).copied().unwrap_or(0.5);
        let p_curr = pressures.get(i).copied().unwrap_or(0.5);
        let p_next = pressures.get(i + 1).copied().unwrap_or(0.5);

        let v1x = curr[0] - prev[0];
        let v1y = curr[1] - prev[1];
        let v2x = next[0] - curr[0];
        let v2y = next[1] - curr[1];
        let l1 = v1x.hypot(v1y);
        let l2 = v2x.hypot(v2y);
        if l1 < 0.12 && l2 < 0.12 {
            continue;
        }
        let cos_angle = if l1 > 1e-4 && l2 > 1e-4 {
            (v1x * v2x + v1y * v2y) / (l1 * l2)
        } else {
            1.0
        };
        // Preserve genuine sharp corners (turning angle > ~78 deg) cleanly
        if cos_angle < 0.2 {
            out_pts.push(curr);
            out_p.push(p_curr);
        } else {
            out_pts.push([
                prev[0] * 0.25 + curr[0] * 0.75,
                prev[1] * 0.25 + curr[1] * 0.75,
            ]);
            out_p.push(p_prev * 0.25 + p_curr * 0.75);
            out_pts.push([
                curr[0] * 0.75 + next[0] * 0.25,
                curr[1] * 0.75 + next[1] * 0.25,
            ]);
            out_p.push(p_curr * 0.75 + p_next * 0.25);
        }
    }

    out_pts.push(points[n - 1]);
    out_p.push(pressures.last().copied().unwrap_or(0.5));
    (out_pts, out_p)
}

fn smooth_points(points: &[[f32; 2]], pressures: &[f32]) -> (Vec<[f32; 2]>, Vec<f32>) {
    // First remove near-duplicate points that create erratic normals on 200Hz Wacom digitizers
    let mut clean_pts = Vec::with_capacity(points.len());
    let mut clean_p = Vec::with_capacity(points.len());
    for (i, pt) in points.iter().enumerate() {
        let pr = pressures.get(i).copied().unwrap_or(0.5);
        if clean_pts.last().is_none_or(|prev: &[f32; 2]| {
            (pt[0] - prev[0]).hypot(pt[1] - prev[1]) >= 0.25 || i + 1 == points.len()
        }) {
            clean_pts.push(*pt);
            clean_p.push(pr);
        }
    }
    if clean_pts.len() < 3 {
        return (clean_pts, clean_p);
    }
    let (p1, r1) = chaikin_pass(&clean_pts, &clean_p);
    if p1.len() <= 240 {
        chaikin_pass(&p1, &r1)
    } else {
        (p1, r1)
    }
}

/// Build a single closed calligraphic ribbon outline around `points` (in local coordinates).
/// Always fill using NonZero winding so self-intersecting loops remain solid!
pub fn build_ink_outline(
    points: &[[f32; 2]],
    pressures: &[f32],
    base_width: f32,
    nib: NibKind,
) -> Vec<[f32; 2]> {
    if points.is_empty() {
        return Vec::new();
    }
    let total_span = points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum::<f32>();

    // Single tap / dot -> clean circle polygon
    if points.len() == 1 || total_span < 0.6 {
        let c = points[0];
        let r = radius_at(pressures.first().copied().unwrap_or(0.5), base_width, nib);
        let segs = 14usize;
        return (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
                [c[0] + a.cos() * r, c[1] + a.sin() * r]
            })
            .collect();
    }

    let (pts, pres) = smooth_points(points, pressures);
    if pts.len() < 2 {
        return Vec::new();
    }

    let n = pts.len();
    let mut left_side = Vec::with_capacity(n + 8);
    let mut right_side = Vec::with_capacity(n + 8);
    let mut first_dir = [1.0f32, 0.0f32];
    let mut last_dir = [1.0f32, 0.0f32];

    for i in 0..n {
        let mut dx_in = 0.0f32;
        let mut dy_in = 0.0f32;
        let mut dx_out = 0.0f32;
        let mut dy_out = 0.0f32;
        let mut has_in = false;
        let mut has_out = false;

        if i > 0 {
            let vx = pts[i][0] - pts[i - 1][0];
            let vy = pts[i][1] - pts[i - 1][1];
            let l = vx.hypot(vy);
            if l > 1e-4 {
                dx_in = vx / l;
                dy_in = vy / l;
                has_in = true;
            }
        }
        if i + 1 < n {
            let vx = pts[i + 1][0] - pts[i][0];
            let vy = pts[i + 1][1] - pts[i][1];
            let l = vx.hypot(vy);
            if l > 1e-4 {
                dx_out = vx / l;
                dy_out = vy / l;
                has_out = true;
            }
        }

        let (dx, dy) = match (has_in, has_out) {
            (true, true) => {
                let dot = dx_in * dx_out + dy_in * dy_out;
                if dot < -0.55 {
                    // Sharp reversal cusp: emit a clean round bevel instead of folding normals
                    let r = radius_at(pres[i], base_width, nib);
                    left_side.push([pts[i][0] - dy_in * r, pts[i][1] + dx_in * r]);
                    right_side.push([pts[i][0] + dy_in * r, pts[i][1] - dx_in * r]);
                    let mid_a = dy_in.atan2(dx_in);
                    left_side.push([pts[i][0] + mid_a.cos() * r, pts[i][1] + mid_a.sin() * r]);
                    right_side.push([pts[i][0] + mid_a.cos() * r, pts[i][1] + mid_a.sin() * r]);
                    (dx_out, dy_out)
                } else {
                    let sx = dx_in + dx_out;
                    let sy = dy_in + dy_out;
                    let sl = sx.hypot(sy);
                    if sl > 1e-4 {
                        (sx / sl, sy / sl)
                    } else {
                        (dx_out, dy_out)
                    }
                }
            }
            (true, false) => (dx_in, dy_in),
            (false, true) => (dx_out, dy_out),
            (false, false) => (1.0, 0.0),
        };

        if i == 0 {
            first_dir = [dx, dy];
        }
        if i + 1 == n {
            last_dir = [dx, dy];
        }
        let nx = -dy;
        let ny = dx;
        let r = radius_at(pres[i], base_width, nib);
        left_side.push([pts[i][0] + nx * r, pts[i][1] + ny * r]);
        right_side.push([pts[i][0] - nx * r, pts[i][1] - ny * r]);
    }

    let r_start = radius_at(pres[0], base_width, nib);
    let r_end = radius_at(pres[n - 1], base_width, nib);
    let start_angle = (-first_dir[1]).atan2(-first_dir[0]);
    let end_angle = last_dir[1].atan2(last_dir[0]);

    let mut poly = Vec::with_capacity(left_side.len() + right_side.len() + 16);
    poly.extend_from_slice(&left_side);

    // End round cap (from +normal to -normal around end point)
    let end_center = pts[n - 1];
    let cap_steps = 6usize;
    for k in 1..cap_steps {
        let frac = k as f32 / cap_steps as f32;
        let a = end_angle + std::f32::consts::FRAC_PI_2 - frac * std::f32::consts::PI;
        poly.push([
            end_center[0] + a.cos() * r_end,
            end_center[1] + a.sin() * r_end,
        ]);
    }

    for pt in right_side.iter().rev() {
        poly.push(*pt);
    }

    // Start round cap
    let start_center = pts[0];
    let back_base = start_angle;
    for k in 1..cap_steps {
        let frac = k as f32 / cap_steps as f32;
        let a = back_base - std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::PI;
        poly.push([
            start_center[0] + a.cos() * r_start,
            start_center[1] + a.sin() * r_start,
        ]);
    }

    poly
}

pub fn is_nearly_straight(samples: &[InkSample]) -> bool {
    if samples.len() < 5 {
        return false;
    }
    let first = samples[0];
    let last = *samples.last().unwrap();
    let len = (last.x - first.x).hypot(last.y - first.y);
    if len < 40.0 {
        return false;
    }
    let mut max_dev = 0.0f32;
    for s in samples {
        let d =
            super::model::dist_point_to_seg_sq(s.x, s.y, first.x, first.y, last.x, last.y).sqrt();
        if d > max_dev {
            max_dev = d;
        }
    }
    max_dev <= (len * 0.13).max(11.0)
}

pub fn straight_samples(first: InkSample, last: InkSample) -> Vec<InkSample> {
    let dist = (last.x - first.x).hypot(last.y - first.y);
    let steps = (dist / 14.0).ceil().clamp(8.0, 32.0) as usize;
    (0..=steps)
        .map(|i| {
            let f = i as f32 / steps as f32;
            InkSample {
                x: first.x + (last.x - first.x) * f,
                y: first.y + (last.y - first.y) * f,
                pressure: first.pressure + (last.pressure - first.pressure) * f,
                time_ms: first.time_ms + (last.time_ms - first.time_ms) * f64::from(f),
            }
        })
        .collect()
}

pub fn snap_endpoint_angle(start: PointF, end: PointF) -> PointF {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.hypot(dy);
    if len < 1.0 {
        return end;
    }
    let step = std::f32::consts::PI / 12.0; // 15° increments
    let angle = (dy.atan2(dx) / step).round() * step;
    PointF::new(start.x + len * angle.cos(), start.y + len * angle.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_handles_dot_stroke_and_sharp_reversal() {
        let dot = build_ink_outline(&[[0.0, 0.0]], &[0.6], 2.0, NibKind::Pen);
        assert!(dot.len() >= 8);
        assert!(dot.iter().all(|p| p[0].is_finite() && p[1].is_finite()));

        let stroke = build_ink_outline(
            &[[0.0, 0.0], [12.0, 4.0], [28.0, 10.0], [45.0, 12.0]],
            &[0.4, 0.7, 0.8, 0.5],
            3.0,
            NibKind::Fountain,
        );
        assert!(stroke.len() > 14);
        assert!(stroke.iter().all(|p| p[0].is_finite() && p[1].is_finite()));

        // Sharp reversal like writing "z" or "7"
        let cusp = build_ink_outline(
            &[[0.0, 0.0], [30.0, 0.0], [2.0, 26.0], [32.0, 26.0]],
            &[0.5, 0.65, 0.55, 0.45],
            2.5,
            NibKind::Pen,
        );
        assert!(cusp.len() > 16);
        assert!(cusp.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
    }

    #[test]
    fn hardware_pressure_and_tilt_drive_nib_dynamics() {
        let light =
            compute_sample_pressure(NibKind::Pen, None, 0.0, 0.0, 0.0, Some(0.15), (0.0, 0.0));
        let heavy =
            compute_sample_pressure(NibKind::Pen, None, 0.0, 0.0, 0.0, Some(0.95), (0.0, 0.0));
        assert!(heavy > light + 0.4);

        let upright =
            compute_sample_pressure(NibKind::Brush, None, 0.0, 0.0, 0.0, Some(0.5), (0.0, 0.0));
        let tilted =
            compute_sample_pressure(NibKind::Brush, None, 0.0, 0.0, 0.0, Some(0.5), (0.8, 0.6));
        assert!(tilted > upright);
    }

    #[test]
    fn straight_line_detection_works() {
        let line: Vec<InkSample> = (0..10)
            .map(|i| InkSample {
                x: i as f32 * 10.0,
                y: i as f32 * 2.0 + if i % 2 == 0 { 1.5 } else { -1.5 },
                pressure: 0.5,
                time_ms: i as f64 * 16.0,
            })
            .collect();
        assert!(is_nearly_straight(&line));

        let circle: Vec<InkSample> = (0..20)
            .map(|i| {
                let a = i as f32 * 0.32;
                InkSample {
                    x: 100.0 + a.cos() * 40.0,
                    y: 100.0 + a.sin() * 40.0,
                    pressure: 0.5,
                    time_ms: i as f64 * 16.0,
                }
            })
            .collect();
        assert!(!is_nearly_straight(&circle));
    }
}
