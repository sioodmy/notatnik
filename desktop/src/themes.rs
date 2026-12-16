use super::*;
use notatnik_core::themes::{self, Palette};

pub fn selected(id: &str) -> (&'static themes::ThemeFamily, &'static Palette, bool) {
    themes::find(id).unwrap_or_else(|| {
        let default = &themes::catalog()[0];
        (default, &default.light, false)
    })
}

fn color(hex: &str) -> Rgba {
    rgb(u32::from_str_radix(hex.trim_start_matches('#'), 16).expect("bundled theme color"))
}

impl From<&Palette> for Colors {
    fn from(palette: &Palette) -> Self {
        let mut colors = Self {
            paper: color(palette.paper),
            ink: color(palette.ink),
            dim: color(palette.dim),
            wash: color(palette.wash),
            line: color(palette.line),
            red: color(palette.accent),
            peach: color(palette.tint),
        };
        if colors.dark() {
            // Dark papers sit a few steps from their fills and hairlines, and a
            // black shadow cannot open that gap. Step the chrome toward the ink
            // so chips, fields and dialog edges stay visible.
            colors.line = colors.line.blend(colors.ink.opacity(0.18));
            colors.wash = colors.wash.blend(colors.ink.opacity(0.08));
        }
        colors
    }
}

/// Fill for a selected menu row and for the trigger that opened it.
///
/// Light themes already use the tint. Dark themes mix the accent in, because
/// the bare tint is too close to the popup to read as a selection.
fn selection_fill(colors: Colors) -> Rgba {
    if colors.dark() {
        colors.peach.blend(colors.red.opacity(0.30))
    } else {
        colors.peach
    }
}

fn popover_fill(colors: Colors, sheet: Rgba) -> Rgba {
    if colors.dark() {
        sheet.blend(colors.ink.opacity(0.07))
    } else {
        sheet
    }
}

impl Global for Colors {}

pub fn active(cx: &App) -> Colors {
    cx.try_global::<Colors>()
        .copied()
        .unwrap_or_else(|| selected("light").1.into())
}

pub fn apply(id: &str, window: &mut Window, cx: &mut App) {
    let (_, palette, dark) = selected(id);
    let c = Colors::from(palette);
    cx.set_global(c);
    let font_family = Theme::global(cx).font_family.clone();
    if Theme::global(cx).is_dark() != dark {
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
    }
    let sheet = color(palette.sheet);
    let popover = popover_fill(c, sheet);
    let highlight = selection_fill(c);
    Theme::update(cx, |theme| {
        theme.font_family = font_family;
        let colors = &mut theme.colors;
        colors.background = c.paper.into();
        colors.foreground = c.ink.into();
        colors.popover = popover.into();
        colors.popover_foreground = c.ink.into();
        colors.muted = c.wash.into();
        colors.muted_foreground = c.dim.into();
        colors.border = c.line.into();
        colors.input = c.line.into();
        colors.caret = c.red.into();
        colors.ring = c.red.into();
        colors.selection = c.red.opacity(0.28).into();
        // Menus, ghost triggers and lists otherwise keep the default neutral
        // accent (dark: #262626). On a tinted paper that gray reads as a stain.
        colors.accent = highlight.into();
        colors.accent_foreground = c.ink.into();
        colors.button = c.wash.into();
        colors.button_foreground = c.ink.into();
        colors.button_hover = c.peach.into();
        colors.button_active = highlight.into();
        colors.secondary = c.wash.into();
        colors.secondary_foreground = c.ink.into();
        colors.secondary_hover = c.peach.into();
        colors.secondary_active = highlight.into();
        colors.button_secondary = c.wash.into();
        colors.button_secondary_foreground = c.ink.into();
        colors.button_secondary_hover = c.peach.into();
        colors.button_secondary_active = highlight.into();
        colors.primary = c.red.into();
        colors.primary_foreground = c.paper.into();
        colors.primary_hover = c.red.into();
        colors.primary_active = c.red.into();
        colors.button_primary = c.red.into();
        colors.button_primary_foreground = c.paper.into();
        colors.button_primary_hover = c.red.into();
        colors.button_primary_active = c.red.into();
        colors.link = c.red.into();
        colors.link_hover = c.red.into();
        colors.link_active = c.ink.into();
        colors.list = popover.into();
        colors.list_hover = highlight.into();
        colors.list_active = c.red.opacity(if dark { 0.22 } else { 0.12 }).into();
        colors.list_active_border = c.red.into();
        colors.list_even = c.wash.into();
        colors.list_head = c.wash.into();
        colors.scrollbar_thumb = c.dim.opacity(0.4).into();
        colors.scrollbar_thumb_hover = c.dim.opacity(0.65).into();
    });
}

impl Notebook {
    pub fn theme_id(&self) -> &str {
        self.preview_theme.unwrap_or(&self.db.settings.theme)
    }

    pub fn theme_gallery(&self, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let surface = color(selected(self.theme_id()).1.sheet);
        let columns = 4;
        let mut cards = col().gap_2();
        for families in themes::catalog().chunks(columns) {
            let mut card_row = row().gap_2().items_stretch();
            for family in families {
                let name = self.t(family.pl, family.en);
                let active = [&family.light, &family.dark]
                    .iter()
                    .any(|variant| variant.id == self.theme_id());
                card_row = card_row.child(
                    col()
                        .flex_1()
                        .gap_1()
                        .p_2()
                        .rounded(px(12.))
                        .border_1()
                        .bg(surface)
                        .border_color(if active { c.red } else { c.line })
                        .child(
                            row()
                                .justify_center()
                                .gap_1()
                                .child(self.theme_swatch(&family.light, false, cx))
                                .child(self.theme_swatch(&family.dark, true, cx)),
                        )
                        .child(
                            row()
                                .justify_between()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name)
                                .when(active, |title| {
                                    title.child(icon(I::Check).size(px(13.)).text_color(c.red))
                                }),
                        ),
                );
            }
            for _ in families.len()..columns {
                card_row = card_row.child(space());
            }
            cards = cards.child(card_row);
        }

        col()
            .tab_group()
            .w(px(588.))
            .h((w.viewport_size().height - px(36.)).min(px(456.)))
            .flex_none()
            .rounded(px(18.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .text_color(c.ink)
            .child(
                row()
                    .flex_none()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .child(
                        tip_btn_plain(
                            cx,
                            "theme-back",
                            icon(I::ChevronLeft),
                            self.t("Wróć do ustawień", "Back to settings"),
                            |s, w, cx| s.show(Panel::Settings, w, cx),
                        )
                        .tab_index(0)
                        .focus_visible(|button| button.bg(c.peach)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.t("Motywy", "Themes")),
                    )
                    .when(self.preview_theme.is_some(), |header| {
                        header.child(self.caption(self.t("Zapisywanie…", "Saving…")))
                    })
                    .child(
                        tip_btn_plain(
                            cx,
                            "theme-close",
                            icon(I::X),
                            self.t("Zamknij", "Close"),
                            |s, w, cx| s.dismiss(w, cx),
                        )
                        .tab_index(0)
                        .focus_visible(|button| button.bg(c.peach)),
                    ),
            )
            .child(
                col()
                    .id("theme-gallery-scroll")
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .pb_4()
                    .overflow_y_scroll()
                    .child(cards),
            )
    }

    fn theme_swatch(&self, palette: &Palette, dark: bool, cx: &Cx) -> Button {
        let c = self.colors();
        let preview = Colors::from(palette);
        let id = palette.id;
        let active = self.theme_id() == id;
        let (mode, tip) = if dark {
            (I::Moon, self.t("Ciemny wariant", "Dark variant"))
        } else {
            (I::Sun, self.t("Jasny wariant", "Light variant"))
        };
        let orb = div()
            .size_full()
            .rounded_full()
            .border_1()
            .border_color(preview.ink.opacity(0.18))
            .bg(linear_gradient(
                if dark { 225. } else { 45. },
                linear_color_stop(preview.paper.blend(preview.peach.opacity(0.3)), 0.12),
                linear_color_stop(preview.red, 0.95),
            ));

        tip_btn_plain(cx, id, orb, tip, move |s, w, cx| {
            if s.theme_id() != id {
                s.setting("theme", json!(id), cx);
                if s.busy == Some(Effect::Settings) {
                    s.preview_theme = Some(id);
                    apply(id, w, cx);
                }
            }
        })
        .relative()
        .size(px(50.))
        .p(px(2.))
        .rounded_full()
        .border_2()
        .border_color(if active { c.red } else { rgba(0) })
        .tab_index(0)
        .focus_visible(|button| button.bg(c.peach).border_color(c.red))
        .when(self.busy.is_none(), |button| {
            button.hover(|style| style.border_color(c.red))
        })
        .child(
            row()
                .absolute()
                .right_0()
                .bottom_0()
                .justify_center()
                .size(px(18.))
                .rounded_full()
                .border_1()
                .border_color(c.line)
                .bg(c.paper)
                .text_color(c.ink)
                .child(icon(mode).size(px(10.))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Colors, Rgba, color, selection_fill, themes};

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        fn lin(channel: f32) -> f32 {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        let luminance =
            |color: Rgba| 0.2126 * lin(color.r) + 0.7152 * lin(color.g) + 0.0722 * lin(color.b);
        let (hi, lo) = {
            let (left, right) = (luminance(a), luminance(b));
            if left > right {
                (left, right)
            } else {
                (right, left)
            }
        };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn dark_menu_highlight_stays_in_the_palette() {
        for family in themes::catalog() {
            let colors = Colors::from(&family.dark);
            let highlight = selection_fill(colors);
            let spread = (highlight.r - highlight.g)
                .abs()
                .max((highlight.g - highlight.b).abs())
                .max((highlight.r - highlight.b).abs());
            assert!(
                spread > 0.04,
                "{} selection is gray ({highlight:?})",
                family.dark.id
            );
            let text = contrast(colors.ink, highlight);
            assert!(
                text >= 4.5,
                "{} ink on selection is {text:.2}",
                family.dark.id
            );
            let edge = contrast(colors.line, colors.paper);
            assert!(
                edge >= 2.2,
                "{} dialog edge on paper is {edge:.2}",
                family.dark.id
            );
            assert!(
                colors.wash != color(family.dark.wash),
                "{} wash was not lifted",
                family.dark.id
            );
            let light = Colors::from(&family.light);
            assert_eq!(light.line, color(family.light.line));
            assert_eq!(light.wash, color(family.light.wash));
        }
    }
}
