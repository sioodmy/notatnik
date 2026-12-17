use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};
use serde::Serialize;

const PREFIX: &str = "@![";
pub const MAX_SOURCE_BYTES: usize = 512;

pub fn markup(source: &str) -> String {
    let literal = serde_json::to_string(source).expect("a string is always valid JSON");
    let mut result = String::from(PREFIX);
    for ch in literal.chars() {
        match ch {
            '*' | '~' | '@' | '$' | '`' => result.push_str(&format!("\\u{:04x}", ch as u32)),
            _ => result.push(ch),
        }
    }
    result.push(']');
    result
}

pub fn from_prefix(text: &str) -> Option<(String, usize)> {
    let literal = text.strip_prefix(PREFIX)?;
    if !literal.starts_with('"') {
        return None;
    }
    // A JSON string can use six ASCII bytes to encode one character.
    let limit = literal.floor_char_boundary(literal.len().min(MAX_SOURCE_BYTES * 6 + 2));
    let mut parsed = serde_json::Deserializer::from_str(&literal[..limit]).into_iter::<String>();
    let source = parsed.next()?.ok()?;
    let end = parsed.byte_offset();
    if !literal[end..].starts_with(']') || source.is_empty() || source.len() > MAX_SOURCE_BYTES {
        return None;
    }
    Some((source, PREFIX.len() + end + 1))
}

#[derive(Clone, Debug, Serialize)]
pub struct FormulaSvg {
    pub svg: String,
    pub width: f32,
    pub height: f32,
    pub baseline: Option<f32>,
}

pub fn with_formula_stack<T: Send>(
    source: &str,
    work: impl FnOnce() -> Option<T> + Send,
) -> Option<T> {
    if source.len() > MAX_SOURCE_BYTES || source.contains(['\n', '\r']) {
        return None;
    }
    // Deeply nested input can exceed the default stack of a mobile or GPUI worker.
    // Small expressions avoid spawning a thread during ordinary note layout.
    if source.len() <= 48 {
        return work();
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, work)
            .ok()?
            .join()
            .ok()?
    })
}

pub fn render(source: &str, rgb: u32) -> Option<FormulaSvg> {
    with_formula_stack(source, || render_formula(source, rgb))
}

pub fn render_latex(source: &str, rgb: u32) -> Option<FormulaSvg> {
    if source.is_empty() || source.len() > 4096 {
        return None;
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(12 * 1024 * 1024)
            .spawn_scoped(scope, || render_latex_inner(source, rgb))
            .ok()?
            .join()
            .ok()?
    })
}

fn render_latex_inner(tex: &str, rgb: u32) -> Option<FormulaSvg> {
    let color = Color::new(
        ((rgb >> 16) & 255) as f32 / 255.,
        ((rgb >> 8) & 255) as f32 / 255.,
        (rgb & 255) as f32 / 255.,
        1.,
    );
    let ast = ratex_parser::parse(tex).ok()?;
    let options = LayoutOptions::default()
        .with_style(MathStyle::Text)
        .with_color(color);
    let list = to_display_list(&layout(&ast, &options));
    let options = SvgOptions {
        font_size: 17.,
        padding: 2.,
        stroke_width: 0.9,
        embed_glyphs: true,
        ..Default::default()
    };
    let em = options.font_size;
    let padding = 2. * options.padding;
    Some(FormulaSvg {
        svg: render_to_svg_with_color_syntax(&list, &options, SvgColorSyntax::Rgb),
        width: (list.width * em + padding) as f32,
        height: ((list.height + list.depth) * em + padding) as f32,
        baseline: Some((list.height * em + options.padding) as f32),
    })
}

fn render_formula(source: &str, rgb: u32) -> Option<FormulaSvg> {
    let tex = mathtosvg::parse_and_convert(source).ok()?;
    if let Some(svg) = render_latex_inner(&tex, rgb) {
        return Some(svg);
    }

    // Some Wolfram forms have a layout in mathtosvg with no RaTeX equivalent.
    let rgb = format!("#{:06x}", rgb & 0x00ff_ffff);
    let (svg, _) = mathtosvg::process_query(source, None, Some(&rgb), None).ok()?;
    let doc = roxmltree::Document::parse(&svg).ok()?;
    let root = doc.root_element();
    let scale = 17. / 48.;
    let width = root.attribute("width")?.parse::<f32>().ok()? * scale;
    let height = root.attribute("height")?.parse::<f32>().ok()? * scale;
    Some(FormulaSvg {
        svg,
        width,
        height,
        baseline: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_source_round_trips_without_triggering_other_note_markup() {
        let source = r#"x**2 ~ \\[Alpha] + $a + @{2026-12-17} + "😀""#;
        let token = markup(source);
        assert!(token.starts_with("@!["));
        assert!(!token[1..].contains(['@', '*', '~', '$']));
        assert_eq!(
            from_prefix(&format!("{token} następne słowo")),
            Some((source.to_owned(), token.len()))
        );
        assert!(from_prefix(r#"@!["unterminated]"#).is_none());
    }

    #[test]
    fn inline_renderer_handles_deep_groups_on_a_mobile_sized_stack() {
        let source = format!("{}x{}", "(".repeat(200), ")".repeat(200));
        let rendered = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || render(&source, 0).is_some())
            .unwrap()
            .join()
            .unwrap();
        assert!(rendered);
    }

    #[test]
    fn inline_renderer_embeds_outlines_in_the_requested_color() {
        for source in [
            "(x^2 + 1)/sqrt(x)",
            "lim x/|x| as x->0+",
            "Integrate[Sin[x], {x, 0, Pi}]",
            "D[x^3, {x, 2}]",
            "Sum[1/n^2, {n, 1, Infinity}]",
            "det {{2,-1},{1,3}}",
            "Piecewise[{{x^2,x<0},{sqrt(x),x>=0}}]",
        ] {
            let rendered = render(source, 0x123456).unwrap_or_else(|| panic!("{source}"));
            assert!(rendered.width > 0. && rendered.height > 0.);
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            assert!(
                xml.descendants().any(|node| node.has_tag_name("path")),
                "{source}"
            );
            assert!(rendered.svg.contains("rgb(18,52,86)"), "{source}");
        }
        assert!(render("sqrt(", 0).is_none());
    }
}
