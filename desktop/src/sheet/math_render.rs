//! SymPy math runner, RaTeX (KaTeX-grade pure-Rust TeX) SVG formula layout engine,
//! plot SVG generator, and HiDPI resvg/tiny-skia rasterizer.

use crate::{Colors, pdf_viewer::PagePalette};
use anyhow::{Context as _, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{RenderImage, Rgba};
use image::{Frame, RgbaImage};
use ratex_layout::{LayoutOptions, layout as ratex_layout_ast, to_display_list};
use ratex_parser::parse as ratex_parse;
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::color::Color as RatexColor;
use ratex_types::math_style::MathStyle;
use resvg::tiny_skia;
use resvg::usvg;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub const HANDWRITING_FONT_BYTES: &[u8] = include_bytes!("../../assets/fonts/Handwriting.ttf");

/// Current math formula card render version. Bump whenever typography/layout changes so
/// existing saved sheets automatically refresh stale cards on recalc.
pub const MATH_RENDER_VERSION: u32 = 7;

pub const STARTER_EXAMPLES: &[(&str, &str)] = &[
    ("R = 4 kOhm", "R = 4 kOhm"),
    ("12V / 4kOhm", "12V / 4kOhm"),
    ("RLC", "47Ω + j*(2π*1kHz*10mH - 1/(2π*1kHz*1uF))"),
    ("R1 || R2", "1kΩ || 500Ω"),
    ("x² − 5x + 6 = 0", "x^2 - 5x + 6 = 0"),
    ("Układ równań", "2x + y = 5, x - y = 1"),
    ("y' = -2y", "y' = -2y"),
    ("∫₀³ x² dx", "int_0^3 x^2 dx"),
    ("d/dx sin²(x)", "d/dx sin(x)^2"),
    ("lim x→0", "lim x->0 sin(x)/x"),
    ("Macierz⁻¹", "[[2, 1], [1, 2]]^-1"),
    ("Wykres", "plot sin(x), cos(x) from -pi to pi"),
];

pub fn natural_hint(source: &str) -> &'static str {
    let s = source.trim();
    if s.is_empty() {
        return "";
    }
    let lower = s.to_lowercase();
    if lower.starts_with("int")
        || lower.starts_with('∫')
        || lower.starts_with("całka")
        || lower.starts_with("calka")
    {
        return "Całka: int_0^3 x^2 dx · int sin(x) dx · int x^2 from 0 to 3";
    }
    if lower.starts_with("d/")
        || lower.starts_with("d^")
        || lower.starts_with("diff")
        || lower.starts_with("pochodna")
    {
        return "Pochodna: d/dx sin(x)^2 · d^2/dx^2 x^4";
    }
    if lower.starts_with("lim") || lower.starts_with("granica") {
        return "Granica: lim x->0 sin(x)/x · lim x->oo (1+1/x)^x";
    }
    if lower.starts_with("sum")
        || lower.starts_with('Σ')
        || lower.starts_with("suma")
        || lower.starts_with("prod")
    {
        return "Szereg: sum k=1..oo 1/k^2 · prod k=1..5 k";
    }
    if lower.starts_with("plot") || lower.starts_with("wykres") {
        return "Wykres: plot sin(x) · plot sin(x), cos(x) from -pi to pi";
    }
    if lower.starts_with("laplace") || lower.starts_with("ilaplace") {
        return "Laplace: laplace exp(-2t) · ilaplace 1/(s+2)";
    }
    if lower.starts_with("solve") || lower.starts_with("rozwiąż") || lower.starts_with("rozwiaz")
    {
        return "Równanie: x^2 - 4 = 0 · 2x + y = 5, x - y = 1 · solve a*x+b=0 for x";
    }
    if s.contains("||") {
        return "Równoległe: 1kΩ || 500Ω · R1 || R2";
    }
    if s.contains('∠') || s.contains('@') {
        return "Fazor: 230 ∠ 30° · 230 @ 30 · polar(3 + 4j)";
    }
    if s.starts_with("[[") {
        return "Macierz: [[2,1],[1,2]]^-1 · [[1,2],[3,4]]^T · det [[2,1],[1,2]]";
    }
    if lower.ends_with(" in") || lower.ends_with("->") {
        return "Konwersja: … in mA · … in m/s · … in ohm · … in deg";
    }
    if s.contains('\'') && s.contains('=') {
        return "Równanie różniczkowe: y' = -2y · y'' + y = 0";
    }
    if s.contains('=') && !s.contains(":=") {
        return "Zmienna: R = 4 kOhm · Funkcja: f(x) = 2x^2 · Równanie: x^2 - 4 = 0";
    }
    ""
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotSeries {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub points: Vec<Option<[f64; 2]>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotData {
    #[serde(default)]
    pub range: [f64; 4],
    #[serde(default)]
    pub points: Vec<Option<[f64; 2]>>,
    #[serde(default)]
    pub series: Vec<PlotSeries>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MathEvalResult {
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub latex: Option<String>,
    #[serde(default)]
    pub input_latex: Option<String>,
    #[serde(default)]
    pub approx_latex: Option<String>,
    #[serde(default)]
    pub polar_latex: Option<String>,
    #[serde(default)]
    pub is_definition: Option<bool>,
    #[serde(default)]
    pub plot: Option<PlotData>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn shared_fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.load_font_data(HANDWRITING_FONT_BYTES.to_vec());
        Arc::new(db)
    })
    .clone()
}

pub fn pixmap_to_render_image(pixmap: &tiny_skia::Pixmap) -> Arc<RenderImage> {
    let w = pixmap.width();
    let h = pixmap.height();
    let src = pixmap.data();
    let mut bgra = Vec::with_capacity(src.len());
    for px in src.chunks_exact(4) {
        let a = px[3];
        if a == 255 {
            bgra.push(px[2]);
            bgra.push(px[1]);
            bgra.push(px[0]);
            bgra.push(255);
        } else if a == 0 {
            bgra.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = f32::from(a) / 255.0;
            let r = (f32::from(px[0]) / af).round().clamp(0.0, 255.0) as u8;
            let g = (f32::from(px[1]) / af).round().clamp(0.0, 255.0) as u8;
            let b = (f32::from(px[2]) / af).round().clamp(0.0, 255.0) as u8;
            bgra.push(b);
            bgra.push(g);
            bgra.push(r);
            bgra.push(a);
        }
    }
    let img = RgbaImage::from_raw(w, h, bgra).unwrap_or_else(|| RgbaImage::new(1, 1));
    Arc::new(RenderImage::new([Frame::new(img)]))
}

fn parse_svg(svg_bytes: &[u8]) -> Option<usvg::Tree> {
    let opts = usvg::Options {
        fontdb: shared_fontdb(),
        ..Default::default()
    };
    usvg::Tree::from_data(svg_bytes, &opts).ok()
}

pub fn rasterize_svg_to_pixmap(
    svg_bytes: &[u8],
    scale: f32,
) -> Option<(tiny_skia::Pixmap, f32, f32)> {
    let tree = parse_svg(svg_bytes)?;
    let size = tree.size();
    let log_w = size.width().max(1.0);
    let log_h = size.height().max(1.0);
    let eff_scale = scale.clamp(0.5, 4.0);
    let max_dim = 3600.0f32;
    let fit = (max_dim / (log_w * eff_scale))
        .min(max_dim / (log_h * eff_scale))
        .min(1.0);
    let final_scale = eff_scale * fit;
    let px_w = (log_w * final_scale).ceil().max(1.0) as u32;
    let px_h = (log_h * final_scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(px_w, px_h)?;
    let tf = tiny_skia::Transform::from_scale(px_w as f32 / log_w, px_h as f32 / log_h);
    resvg::render(&tree, tf, &mut pixmap.as_mut());
    Some((pixmap, log_w, log_h))
}

pub fn rasterize_svg_to_render_image(
    svg_bytes: &[u8],
    scale: f32,
) -> Option<(Arc<RenderImage>, f32, f32)> {
    let (pixmap, log_w, log_h) = rasterize_svg_to_pixmap(svg_bytes, scale)?;
    Some((pixmap_to_render_image(&pixmap), log_w, log_h))
}

fn decode_data_url(data_url: &str) -> Option<(&str, Vec<u8>)> {
    let (header, payload) = data_url.split_once(',')?;
    let bytes = if header.contains(";base64") {
        STANDARD.decode(payload.as_bytes()).ok()?
    } else {
        payload.as_bytes().to_vec()
    };
    Some((header, bytes))
}

pub fn svg_data_url_size(data_url: &str) -> Option<(f32, f32)> {
    let (header, bytes) = decode_data_url(data_url)?;
    if !header.starts_with("data:image/svg+xml") {
        return None;
    }
    let size = parse_svg(&bytes)?.size();
    Some((size.width(), size.height()))
}

pub fn decode_data_url_to_render_image(
    data_url: &str,
    pdf_palette: Option<PagePalette>,
) -> Option<(Arc<RenderImage>, f32, f32)> {
    let (header, bytes) = decode_data_url(data_url)?;
    if header.starts_with("data:image/svg+xml") {
        // Rasterize SVG cards at 3.5x so formulas remain razor-sharp on HiDPI displays
        // and when scaled up with canvas zoom.
        return rasterize_svg_to_render_image(&bytes, 3.5);
    }
    let decoded = image::load_from_memory(&bytes).ok()?;
    let mut rgba = decoded.into_rgba8();
    let w = rgba.width() as f32;
    let h = rgba.height() as f32;
    for px in rgba.chunks_exact_mut(4) {
        let [r, g, b] = pdf_palette.map_or([px[0], px[1], px[2]], |palette| {
            palette.map_pixel([px[0], px[1], px[2]])
        });
        px[..3].copy_from_slice(&[b, g, r]);
    }
    Some((Arc::new(RenderImage::new([Frame::new(rgba)])), w, h))
}

pub fn python_executable() -> std::ffi::OsString {
    std::env::var_os("NOTATNIK_SHEET_PYTHON").unwrap_or_else(|| {
        #[cfg(target_os = "macos")]
        if let Some(python) = macos_resource("python/bin/python3") {
            return python.into_os_string();
        }
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    })
}

#[cfg(target_os = "macos")]
fn macos_resource(relative_path: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent()?.parent()?;
    let resource = contents.join("Resources").join(relative_path);
    resource.is_file().then_some(resource)
}

pub fn sheet_script_path(name: &str) -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some(script) = macos_resource(&format!("sheet/{name}")) {
        return Ok(script);
    }
    if let Ok(exe) = std::env::current_exe() {
        let packaged = exe.with_file_name("sheet").join(name);
        if packaged.is_file() {
            return Ok(packaged);
        }
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("sheet")
        .join(name);
    ensure!(
        dev.is_file(),
        "Brak skryptu silnika kartki: {}",
        dev.display()
    );
    Ok(dev)
}

fn run_math_engine_raw(payload_bytes: &[u8]) -> Result<Vec<u8>> {
    let script = sheet_script_path("math_engine.py")?;
    let mut cmd = Command::new(python_executable());
    cmd.arg("-B")
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    let mut child = cmd
        .spawn()
        .context("Nie udało się uruchomić silnika matematycznego Python/SymPy.")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(payload_bytes)?;
    }

    let mut stdout = child
        .stdout
        .take()
        .context("Brak wyjścia silnika obliczeń.")?;
    let mut stderr = child
        .stderr
        .take()
        .context("Brak wyjścia diagnostycznego silnika obliczeń.")?;
    std::thread::scope(|scope| {
        // Drain both pipes while SymPy runs, including large plots and formula batches.
        let stdout = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        let stderr = scope.spawn(move || {
            let mut bytes = Vec::new();
            stderr.read_to_end(&mut bytes).map(|_| bytes)
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                outcome => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return match outcome {
                        Err(error) => Err(error.into()),
                        _ => Err(anyhow!("Obliczenie przekroczyło limit czasu (15 s).")),
                    };
                }
            }
        };
        let output = stdout
            .join()
            .expect("reading the child pipe cannot panic")?;
        let errors = stderr
            .join()
            .expect("reading the child pipe cannot panic")?;
        if !status.success() {
            let errors = String::from_utf8_lossy(&errors);
            let msg = errors.lines().last().unwrap_or("Błąd silnika obliczeń.");
            return Err(anyhow!("{msg}"));
        }
        Ok(output)
    })
}

/// Evaluate multiple independent marker-to-marker scope groups in a single Python/SymPy run.
pub fn run_math_engine_scoped(groups: &[Vec<String>]) -> Result<Vec<Vec<MathEvalResult>>> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let scopes: Vec<Vec<_>> = groups
        .iter()
        .map(|scope| {
            scope
                .iter()
                .map(|source| super::wolfram::WorksheetFormula::new(source))
                .collect()
        })
        .collect();
    let payload = serde_json::to_vec(&serde_json::json!({ "scopes": scopes }))?;
    let stdout = run_math_engine_raw(&payload)?;
    let parsed: Vec<Vec<MathEvalResult>> =
        serde_json::from_slice(&stdout).context("Nieprawidłowa odpowiedź silnika obliczeń.")?;
    Ok(parsed)
}

// ---------------------------------------------------------------------------
// RaTeX (KaTeX-compatible TeX layout & embedded KaTeX outline SVG) + Plot SVG
// ---------------------------------------------------------------------------

const SANS_FONT: &str = "Inter, -apple-system, 'Segoe UI', 'DejaVu Sans', sans-serif";
const MONO_FONT: &str = "'DejaVu Sans Mono', 'JetBrainsMono NF', monospace";

pub fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn parse_hex_color(hex: &str) -> RatexColor {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6
        && let Ok(v) = u32::from_str_radix(s, 16)
    {
        let r = ((v >> 16) & 0xff) as f32 / 255.0;
        let g = ((v >> 8) & 0xff) as f32 / 255.0;
        let b = (v & 0xff) as f32 / 255.0;
        return RatexColor::new(r, g, b, 1.0);
    }
    RatexColor::new(0.14, 0.13, 0.12, 1.0)
}

/// Normalize SymPy / user Unicode math symbols into clean KaTeX LaTeX commands so
/// RaTeX always typesets them using the embedded KaTeX fonts (zero missing-glyph boxes).
fn preprocess_tex(src: &str) -> String {
    let mut out = String::with_capacity(src.len() + 16);
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '−' => out.push('-'),
            '×' => out.push_str(r"\times "),
            '÷' => out.push_str(r"\div "),
            '±' => out.push_str(r"\pm "),
            '∓' => out.push_str(r"\mp "),
            '≤' => out.push_str(r"\le "),
            '≥' => out.push_str(r"\ge "),
            '≠' => out.push_str(r"\ne "),
            '≈' => out.push_str(r"\approx "),
            '≡' => out.push_str(r"\equiv "),
            '∞' => out.push_str(r"\infty "),
            'π' => out.push_str(r"\pi "),
            'Ω' => out.push_str(r"\Omega "),
            'μ' | 'µ' => out.push_str(r"\mu "),
            'α' => out.push_str(r"\alpha "),
            'β' => out.push_str(r"\beta "),
            'γ' => out.push_str(r"\gamma "),
            'δ' => out.push_str(r"\delta "),
            'ε' => out.push_str(r"\varepsilon "),
            'θ' => out.push_str(r"\theta "),
            'λ' => out.push_str(r"\lambda "),
            'σ' => out.push_str(r"\sigma "),
            'φ' => out.push_str(r"\varphi "),
            'ω' => out.push_str(r"\omega "),
            'Δ' => out.push_str(r"\Delta "),
            'Σ' => out.push_str(r"\Sigma "),
            'Π' => out.push_str(r"\Pi "),
            '∠' => out.push_str(r"\angle "),
            '∥' => out.push_str(r"\parallel "),
            '°' => out.push_str(r"^{\circ}"),
            '→' => out.push_str(r"\to "),
            '⇒' => out.push_str(r"\Rightarrow "),
            '⇔' => out.push_str(r"\Leftrightarrow "),
            '∫' => out.push_str(r"\int "),
            '∂' => out.push_str(r"\partial "),
            '∇' => out.push_str(r"\nabla "),
            '·' => out.push_str(r"\cdot "),
            '²' => out.push_str("^{2}"),
            '³' => out.push_str("^{3}"),
            _ => out.push(ch),
        }
        i += 1;
    }
    out
}

fn extract_svg_inner(svg: &str) -> &str {
    let start = svg.find('>').map_or(0, |idx| idx + 1);
    let end = svg.rfind("</svg>").unwrap_or(svg.len());
    if start <= end { &svg[start..end] } else { "" }
}

struct TexBox {
    width: f32,
    height: f32,
    svg: String,
}

fn render_tex_box_raw(tex: &str, font_size: f32, color_hex: &str, display_style: bool) -> TexBox {
    let cleaned = preprocess_tex(tex);
    if cleaned.trim().is_empty() {
        return TexBox {
            width: 0.0,
            height: font_size,
            svg: String::new(),
        };
    }

    if let Ok(ast) = ratex_parse(&cleaned) {
        let opts = LayoutOptions::default()
            .with_style(if display_style {
                MathStyle::Display
            } else {
                MathStyle::Text
            })
            .with_color(parse_hex_color(color_hex));
        let lbox = ratex_layout_ast(&ast, &opts);
        let dl = to_display_list(&lbox);
        let pad = 1.5f64;
        let svg_opts = SvgOptions {
            font_size: f64::from(font_size),
            padding: pad,
            stroke_width: (f64::from(font_size) * 0.048).max(0.9),
            embed_glyphs: true,
            font_dir: String::new(),
        };
        let full_svg = render_to_svg_with_color_syntax(&dl, &svg_opts, SvgColorSyntax::Rgb);
        let inner = extract_svg_inner(&full_svg).to_owned();
        let w = (dl.width * f64::from(font_size) + 2.0 * pad).max(1.0) as f32;
        let h = ((dl.height + dl.depth) * f64::from(font_size) + 2.0 * pad).max(font_size as f64)
            as f32;
        return TexBox {
            width: w,
            height: h,
            svg: inner,
        };
    }

    // Graceful fallback if SymPy or custom input ever produces unparseable TeX.
    let w = (tex.chars().count() as f32 * font_size * 0.58).max(24.0);
    let h = font_size * 1.35;
    let baseline = font_size * 1.02;
    TexBox {
        width: w,
        height: h,
        svg: format!(
            "<text x=\"0\" y=\"{baseline:.2}\" font-family=\"{MONO_FONT}\" font-size=\"{:.2}\" fill=\"{color_hex}\">{}</text>",
            font_size * 0.85,
            escape_xml(tex)
        ),
    }
}

fn render_tex_box(tex: &str, max_width: f32, font_size: f32, color_hex: &str) -> TexBox {
    let mut b = render_tex_box_raw(tex, font_size, color_hex, true);
    if b.width > max_width && b.width > 1.0 {
        let scale = (max_width / b.width).clamp(0.58, 1.0);
        b.svg = format!("<g transform=\"scale({scale:.4})\">{}</g>", b.svg);
        b.width *= scale;
        b.height *= scale;
    }
    b
}

fn nice_ticks(min: f64, max: f64, count: usize) -> Vec<f64> {
    let span = max - min;
    if !span.is_finite() || span <= 0.0 {
        return vec![min];
    }
    let raw_step = span / count as f64;
    let mag = 10f64.powf(raw_step.log10().floor());
    let norm = raw_step / mag;
    let step = (if norm <= 1.5 {
        1.0
    } else if norm <= 3.0 {
        2.0
    } else if norm <= 7.0 {
        5.0
    } else {
        10.0
    }) * mag;
    let start = (min / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut v = start;
    while v <= max + step * 1e-6 && ticks.len() < 32 {
        ticks.push(if v.abs() < step * 1e-9 { 0.0 } else { v });
        v += step;
    }
    ticks
}

fn fmt_tick(t: f64) -> String {
    if t.abs() < 1e-10 {
        return "0".into();
    }
    if t.abs() >= 1000.0 || t.abs() < 0.01 {
        return format!("{t:.1e}");
    }
    let rounded = (t * 1000.0).round() / 1000.0;
    let s = format!("{rounded}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

fn build_plot_svg(plot: &PlotData, colors: Colors) -> (f32, f32, String) {
    let series_colors = [
        colors.red,
        gpui::rgb(0x2c6693),
        gpui::rgb(0x3b7a54),
        gpui::rgb(0x7a4e96),
        gpui::rgb(0x366879),
        gpui::rgb(0xa65229),
    ]
    .map(|color| {
        let color = super::contrasting_ink(color, colors, 3.0);
        color_hex(color)
    });
    let dim = color_hex(colors.dim);
    let line = color_hex(colors.line);
    let fallback_series;
    let series: &[PlotSeries] = if !plot.series.is_empty() {
        &plot.series
    } else {
        fallback_series = [PlotSeries {
            label: String::new(),
            points: plot.points.clone(),
        }];
        &fallback_series
    };

    let w = 446.0f64;
    let h = 196.0f64;
    let x0 = 52.0f64;
    let y0 = 14.0f64;
    let [xmin, xmax, ymin, ymax] = plot.range;
    let dx = (xmax - xmin).max(1e-9);
    let dy = (ymax - ymin).max(1e-9);
    let map_x = |t: f64| x0 + ((t - xmin) / dx) * w;
    let map_y = |t: f64| y0 + ((ymax - t) / dy) * h;

    let mut grid = String::new();
    for t in nice_ticks(xmin, xmax, 4) {
        let px = map_x(t);
        grid.push_str(&format!(
            "<line x1=\"{px:.1}\" y1=\"{y0}\" x2=\"{px:.1}\" y2=\"{:.1}\" stroke=\"{line}\" stroke-width=\"1\"/>\
             <text x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{}</text>",
            y0 + h,
            y0 + h + 17.0,
            escape_xml(&fmt_tick(t))
        ));
    }
    for t in nice_ticks(ymin, ymax, 4) {
        let py = map_y(t);
        grid.push_str(&format!(
            "<line x1=\"{x0}\" y1=\"{py:.1}\" x2=\"{:.1}\" y2=\"{py:.1}\" stroke=\"{line}\" stroke-width=\"1\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\">{}</text>",
            x0 + w,
            x0 - 8.0,
            py + 4.0,
            escape_xml(&fmt_tick(t))
        ));
    }

    let mut axes = String::new();
    if ymin <= 0.0 && ymax >= 0.0 {
        let ay = map_y(0.0);
        axes.push_str(&format!(
            "<line x1=\"{x0}\" y1=\"{ay:.1}\" x2=\"{:.1}\" y2=\"{ay:.1}\" stroke=\"{dim}\" stroke-width=\"1.25\"/>",
            x0 + w
        ));
    }
    if xmin <= 0.0 && xmax >= 0.0 {
        let ax = map_x(0.0);
        axes.push_str(&format!(
            "<line x1=\"{ax:.1}\" y1=\"{y0}\" x2=\"{ax:.1}\" y2=\"{:.1}\" stroke=\"{dim}\" stroke-width=\"1.25\"/>",
            y0 + h
        ));
    }

    let mut paths = String::new();
    for (idx, s) in series.iter().enumerate() {
        let mut prev: Option<[f64; 2]> = None;
        let mut d = String::new();
        for pt in &s.points {
            let Some(p) = pt else {
                prev = None;
                continue;
            };
            let px = map_x(p[0]);
            let py = map_y(p[1]);
            let jump = prev.is_none_or(|pr| (py - map_y(pr[1])).abs() > h * 0.72);
            d.push_str(&format!("{}{px:.2} {py:.2}", if jump { "M" } else { "L" }));
            prev = Some(*p);
        }
        let col = &series_colors[idx % series_colors.len()];
        paths.push_str(&format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{col}\" stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
        ));
    }

    let mut legend_h = 0.0f32;
    let mut legend = String::new();
    if series.len() > 1 {
        legend_h = 24.0;
        let mut lx = x0;
        let ly = y0 + h + 38.0;
        for (idx, s) in series.iter().enumerate() {
            let col = &series_colors[idx % series_colors.len()];
            let lbl: String = s.label.chars().take(18).collect();
            legend.push_str(&format!(
                "<g transform=\"translate({lx:.1},{ly:.1})\"><rect y=\"-4\" width=\"14\" height=\"3\" rx=\"1.5\" fill=\"{col}\"/><text x=\"20\" y=\"1\" font-size=\"11.5\" fill=\"{dim}\">{}</text></g>",
                escape_xml(&lbl)
            ));
            lx += (lbl.chars().count() as f64 * 7.2 + 34.0).max(76.0);
        }
    }

    let total_w = (x0 + w + 16.0) as f32;
    let total_h = (y0 + h + 28.0) as f32 + legend_h;
    let clip_id = "plot-clip";
    let markup = format!(
        "<defs><clipPath id=\"{clip_id}\"><rect x=\"{x0}\" y=\"{y0}\" width=\"{w}\" height=\"{h}\"/></clipPath></defs>\
         <g font-family=\"{SANS_FONT}\" font-size=\"11\" fill=\"{dim}\">\
           <rect x=\"{x0}\" y=\"{y0}\" width=\"{w}\" height=\"{h}\" rx=\"4\" fill=\"none\" stroke=\"{line}\"/>\
           {grid}{axes}\
           <g clip-path=\"url(#{clip_id})\">{paths}</g>\
           {legend}\
         </g>"
    );
    (total_w, total_h, markup)
}

fn wrap_formula_svg(width: f32, height: f32, content: &str) -> (String, f32, f32) {
    let display_width = width * 0.82;
    let display_height = height * 0.82;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{display_width:.1}\" height=\"{display_height:.1}\" viewBox=\"0 0 {width:.1} {height:.1}\">{content}</svg>"
    );
    (svg, display_width, display_height)
}

fn color_hex(color: Rgba) -> String {
    format!("#{:06x}", u32::from(color) >> 8)
}

pub fn build_formula_card_svg(
    source: &str,
    value: &MathEvalResult,
    colors: Colors,
) -> (String, f32, f32) {
    let pad_x = 6.0f32;
    let pad_y = 4.0f32;
    let ink = color_hex(colors.ink);
    let dim = color_hex(super::contrasting_ink(colors.dim, colors, 4.5));
    let accent = color_hex(super::contrasting_ink(colors.red, colors, 4.5));
    let line = color_hex(colors.line);
    let max_content_w = 640.0f32;

    if let Some(err) = value.error.as_deref().filter(|s| !s.is_empty()) {
        let src_lines: Vec<String> = source
            .chars()
            .collect::<Vec<_>>()
            .chunks(62)
            .map(|c| c.iter().collect())
            .collect();
        let src_lines = if src_lines.is_empty() {
            vec![String::new()]
        } else {
            src_lines
        };
        let err_lines: Vec<String> = err
            .chars()
            .collect::<Vec<_>>()
            .chunks(62)
            .map(|c| c.iter().collect())
            .collect();
        let mut body = String::new();
        for (i, line) in src_lines.iter().enumerate() {
            let y = pad_y + 14.0 + i as f32 * 18.0;
            body.push_str(&format!(
                "<text x=\"{pad_x}\" y=\"{y:.1}\" font-family=\"{MONO_FONT}\" font-size=\"13\" fill=\"{dim}\">{}</text>",
                escape_xml(line)
            ));
        }
        let err_top = pad_y + src_lines.len() as f32 * 18.0 + 10.0;
        for (i, line) in err_lines.iter().enumerate() {
            let y = err_top + 14.0 + i as f32 * 18.0;
            body.push_str(&format!(
                "<text x=\"{pad_x}\" y=\"{y:.1}\" font-family=\"{SANS_FONT}\" font-size=\"13.5\" font-weight=\"500\" fill=\"{accent}\">{}</text>",
                escape_xml(line)
            ));
        }
        let max_chars = src_lines
            .iter()
            .chain(err_lines.iter())
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(16);
        let width = (max_chars as f32 * 8.2 + pad_x * 2.0)
            .clamp(52.0, 676.0)
            .ceil();
        let height = (err_top + err_lines.len() as f32 * 18.0 + pad_y).ceil();
        return wrap_formula_svg(width, height, &body);
    }

    if let Some(plot) = &value.plot {
        let header = value
            .input_latex
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|tex| render_tex_box(tex, max_content_w, 16.0, &dim));
        let (gw, gh, graph_markup) = build_plot_svg(plot, colors);
        let header_h = header.as_ref().map_or(0.0, |h| h.height + 10.0);
        let width = (gw.max(header.as_ref().map_or(0.0, |h| h.width)) + pad_x * 2.0).ceil();
        let height = (pad_y + header_h + gh + pad_y).ceil();
        let mut body = String::new();
        if let Some(h) = header {
            body.push_str(&format!(
                "<g transform=\"translate({pad_x},{pad_y:.1})\">{}</g>",
                h.svg
            ));
        }
        body.push_str(&format!(
            "<g transform=\"translate({:.1},{:.1})\">{graph_markup}</g>",
            pad_x,
            pad_y + header_h
        ));
        return wrap_formula_svg(width, height, &body);
    }

    let input_tex = value.input_latex.as_deref().unwrap_or("");
    let result_tex = value.latex.as_deref().unwrap_or("");
    let approx_tex = value.approx_latex.as_deref().unwrap_or("");
    let polar_tex = value.polar_latex.as_deref().unwrap_or("");

    let main_font = 18.5f32;
    let secondary_font = 15.5f32;

    if value.is_definition.unwrap_or(false) && !input_tex.is_empty() {
        let def = render_tex_box(input_tex, max_content_w, main_font, &ink);
        let width = (def.width + pad_x * 2.0).max(24.0).ceil();
        let height = (def.height + pad_y * 2.0).ceil();
        let body = format!(
            "<g transform=\"translate({pad_x},{pad_y:.1})\">{}</g>",
            def.svg
        );
        return wrap_formula_svg(width, height, &body);
    }

    let rel_op = if result_tex.contains('=')
        && !result_tex.contains(":=")
        && !result_tex.contains("\\neq")
    {
        r"\Rightarrow"
    } else {
        "="
    };
    let colored_op = format!(r"\textcolor{{{accent}}}{{{rel_op}}}");
    let approx_suffix = if approx_tex.is_empty() {
        String::new()
    } else {
        format!(r"\;\textcolor{{{dim}}}{{\approx}}\;\textcolor{{{dim}}}{{{approx_tex}}}")
    };
    let inline_full = if input_tex.is_empty() {
        format!("{result_tex}{approx_suffix}")
    } else {
        format!(r"{input_tex}\;{colored_op}\;{result_tex}{approx_suffix}")
    };

    struct RowLayout {
        b: TexBox,
        secondary: bool,
        divider_after: bool,
    }

    let mut rows = Vec::new();
    let mut extra_secondary = if polar_tex.is_empty() {
        String::new()
    } else {
        format!(r"\textcolor{{{dim}}}{{\equiv}}\;\textcolor{{{dim}}}{{{polar_tex}}}")
    };

    let try_full_raw = render_tex_box_raw(&inline_full, main_font, &ink, true);
    if try_full_raw.width <= max_content_w {
        rows.push(RowLayout {
            b: try_full_raw,
            secondary: false,
            divider_after: false,
        });
    } else {
        let inline_core = if input_tex.is_empty() {
            result_tex.to_owned()
        } else {
            format!(r"{input_tex}\;{colored_op}\;{result_tex}")
        };
        let try_core = render_tex_box_raw(&inline_core, main_font, &ink, true);
        if try_core.width <= max_content_w {
            rows.push(RowLayout {
                b: try_core,
                secondary: false,
                divider_after: false,
            });
        } else {
            if !input_tex.is_empty() {
                rows.push(RowLayout {
                    b: render_tex_box(input_tex, max_content_w, secondary_font, &dim),
                    secondary: false,
                    divider_after: true,
                });
            }
            rows.push(RowLayout {
                b: render_tex_box(
                    &format!(r"{colored_op}\;{result_tex}"),
                    max_content_w,
                    main_font,
                    &ink,
                ),
                secondary: false,
                divider_after: false,
            });
        }
        let mut parts = Vec::new();
        if !approx_tex.is_empty() {
            parts.push(format!(
                r"\textcolor{{{dim}}}{{\approx}}\;\textcolor{{{dim}}}{{{approx_tex}}}"
            ));
        }
        if !polar_tex.is_empty() {
            parts.push(format!(
                r"\textcolor{{{dim}}}{{\equiv}}\;\textcolor{{{dim}}}{{{polar_tex}}}"
            ));
        }
        extra_secondary = parts.join(r"\qquad ");
    }

    if !extra_secondary.is_empty() {
        rows.push(RowLayout {
            b: render_tex_box(&extra_secondary, max_content_w, secondary_font, &dim),
            secondary: true,
            divider_after: false,
        });
    }

    let content_w = rows.iter().map(|r| r.b.width).fold(24.0f32, f32::max);
    let width = (content_w + pad_x * 2.0)
        .min(max_content_w + pad_x * 2.0)
        .ceil();
    let mut cursor_y = pad_y;
    let mut fragments = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            cursor_y += if row.secondary { 7.0 } else { 9.0 };
        }
        fragments.push_str(&format!(
            "<g transform=\"translate({pad_x},{cursor_y:.2})\">{}</g>",
            row.b.svg
        ));
        cursor_y += row.b.height;
        if row.divider_after {
            cursor_y += 7.0;
            fragments.push_str(&format!(
                "<line x1=\"{pad_x}\" y1=\"{cursor_y:.1}\" x2=\"{:.1}\" y2=\"{cursor_y:.1}\" stroke=\"{line}\" stroke-width=\"1\"/>",
                width - pad_x
            ));
            cursor_y += 2.0;
        }
    }
    let height = (cursor_y + pad_y).ceil();
    wrap_formula_svg(width, height, &fragments)
}

pub fn formula_card_data_url(source: &str, value: &MathEvalResult) -> (String, f32, f32) {
    let (svg, w, h) =
        build_formula_card_svg(source, value, crate::themes::selected("light").1.into());
    let data_url = format!(
        "data:image/svg+xml;base64,{}",
        STANDARD.encode(svg.as_bytes())
    );
    (data_url, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_ratex_math_cards_and_plot_to_render_image() {
        let colors = crate::themes::selected("dark").1.into();
        let samples = [
            (
                "y^2 + 4 - y = 0",
                MathEvalResult {
                    value: Some("1/2 - sqrt(15)*I/2, 1/2 + sqrt(15)*I/2".into()),
                    input_latex: Some(r"y^{2} + 4 - y = 0".into()),
                    latex: Some(
                        r"y = \frac{1}{2} - \frac{\sqrt{15} i}{2},\;\; \frac{1}{2} + \frac{\sqrt{15} i}{2}"
                            .into(),
                    ),
                    ..Default::default()
                },
            ),
            (
                "2x^2 + 4x + 5 = 0",
                MathEvalResult {
                    value: Some("-1 - sqrt(6)*I/2, -1 + sqrt(6)*I/2".into()),
                    input_latex: Some(r"2x^{2} + 4x + 5 = 0".into()),
                    latex: Some(
                        r"x = -1 - \frac{\sqrt{6} i}{2},\;\; -1 + \frac{\sqrt{6} i}{2}".into(),
                    ),
                    ..Default::default()
                },
            ),
            (
                "int_0^3 x^2 dx",
                MathEvalResult {
                    value: Some("9".into()),
                    input_latex: Some(r"\int_{0}^{3} x^{2}\,dx".into()),
                    latex: Some("9".into()),
                    ..Default::default()
                },
            ),
            (
                "[[2,1],[1,2]]^-1",
                MathEvalResult {
                    value: Some("Matrix([[2/3, -1/3], [-1/3, 2/3]])".into()),
                    input_latex: Some(r"\begin{bmatrix}2 & 1 \\ 1 & 2\end{bmatrix}^{-1}".into()),
                    latex: Some(
                        r"\left[\begin{matrix}\frac{2}{3} & - \frac{1}{3}\\- \frac{1}{3} & \frac{2}{3}\end{matrix}\right]"
                            .into(),
                    ),
                    ..Default::default()
                },
            ),
            (
                "lim x->0 sin(x)/x",
                MathEvalResult {
                    value: Some("1".into()),
                    input_latex: Some(r"\lim_{x \to 0} \frac{\sin\!\left(x\right)}{x}".into()),
                    latex: Some("1".into()),
                    ..Default::default()
                },
            ),
        ];

        for (src, res) in &samples {
            let (svg, w, h) = build_formula_card_svg(src, res, colors);
            // Must contain embedded KaTeX vector paths, not fallback <text>
            assert!(
                svg.contains("<path"),
                "expected RaTeX vector glyph paths for `{src}`"
            );
            assert!(
                w > 20.0 && h > 12.0,
                "unexpected size ({w}x{h}) for `{src}`"
            );
            let (pixmap, iw, ih) = rasterize_svg_to_pixmap(svg.as_bytes(), 3.0).unwrap();
            assert!(iw >= w - 1.0 && ih >= h - 1.0);
            assert_eq!(pixmap.pixel(0, 0).unwrap().alpha(), 0);
            assert!(
                pixmap
                    .pixels()
                    .iter()
                    .any(|pixel| pixel.red() > 200 && pixel.alpha() == 255)
            );
        }

        if let Ok(dump_path) = std::env::var("NOTATNIK_DUMP_MATH_PREVIEW") {
            let mut inner = String::new();
            let mut y = 16.0f32;
            let mut max_w = 0.0f32;
            for (src, res) in &samples {
                let (svg, w, h) = build_formula_card_svg(src, res, colors);
                let body = extract_svg_inner(&svg);
                inner.push_str(&format!("<g transform=\"translate(16,{y:.1})\">{body}</g>"));
                y += h + 16.0;
                max_w = max_w.max(w);
            }
            let sheet_w = max_w + 32.0;
            let sheet_h = y;
            let sheet_svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{sheet_w:.1}\" height=\"{sheet_h:.1}\" viewBox=\"0 0 {sheet_w:.1} {sheet_h:.1}\">\
                 <rect width=\"{sheet_w:.1}\" height=\"{sheet_h:.1}\" fill=\"#fffefa\"/>{inner}</svg>"
            );
            let (pixmap, _, _) = rasterize_svg_to_pixmap(sheet_svg.as_bytes(), 2.5).unwrap();
            let path = std::path::PathBuf::from(dump_path);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            pixmap.save_png(&path).unwrap();
        }

        let plot_res = MathEvalResult {
            input_latex: Some(r"\sin(x)".into()),
            plot: Some(PlotData {
                range: [-3.14, 3.14, -1.2, 1.2],
                points: vec![Some([-3.0, -0.14]), Some([0.0, 0.0]), Some([3.0, 0.14])],
                series: vec![],
            }),
            ..Default::default()
        };
        let (psvg, pw, ph) = build_formula_card_svg("plot sin(x)", &plot_res, colors);
        assert!(pw > 350.0 && ph > 180.0);
        assert!(rasterize_svg_to_render_image(psvg.as_bytes(), 2.0).is_some());
    }
}
