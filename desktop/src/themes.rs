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
        Self {
            paper: color(palette.paper),
            ink: color(palette.ink),
            dim: color(palette.dim),
            wash: color(palette.wash),
            line: color(palette.line),
            red: color(palette.accent),
            peach: color(palette.tint),
        }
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
    Theme::update(cx, |theme| {
        theme.font_family = font_family;
        let colors = &mut theme.colors;
        colors.background = c.paper.into();
        colors.foreground = c.ink.into();
        colors.popover = color(palette.sheet).into();
        colors.popover_foreground = c.ink.into();
        colors.muted = c.wash.into();
        colors.muted_foreground = c.dim.into();
        colors.border = c.line.into();
        colors.input = c.line.into();
        colors.caret = c.red.into();
        colors.ring = c.red.into();
        colors.selection = c.red.opacity(0.28).into();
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
