use super::*;
use crate::{
    editor::{rich_text_from_runs, widget_title},
    rich_doc::{Block, BlockKind, Marks, Run, project_runs},
};

#[derive(Default)]
struct Slide {
    heading: Option<Vec<Run>>,
    body: Vec<Block>,
}

fn blank_runs(runs: &[Run]) -> bool {
    runs.iter()
        .all(|run| matches!(run, Run::Text { text, .. } if text.trim().is_empty()))
}

fn slides(blocks: impl IntoIterator<Item = Block>) -> Vec<Slide> {
    let mut slides = Vec::new();
    let mut current = Slide::default();
    for block in blocks {
        match block {
            Block::Text { kind, runs, .. } if kind.heading_level().is_some() => {
                if current.heading.is_some()
                    || current.body.iter().any(|block| {
                        !matches!(block, Block::Text { kind: BlockKind::Paragraph, runs, .. }
                            if blank_runs(runs))
                    })
                {
                    slides.push(current);
                }
                current = Slide {
                    heading: Some(runs),
                    body: Vec::new(),
                };
            }
            block => current.body.push(block),
        }
    }
    slides.push(current);
    slides
}

pub struct Presentation {
    draft: EntityId,
    title: String,
    emoji: String,
    slides: Vec<Slide>,
    media: HashMap<String, Media>,
    index: usize,
    overview: bool,
    scroll: ScrollHandle,
    overview_scroll: ScrollHandle,
    previous_focus: Option<FocusHandle>,
    restore_window: bool,
    transition: Instant,
    direction: f32,
}

impl Presentation {
    fn go_to(&mut self, index: usize) {
        self.overview = false;
        if index != self.index {
            self.direction = if index > self.index { 1. } else { -1. };
            self.index = index;
            self.transition = Instant::now();
            self.scroll = ScrollHandle::new();
        }
    }

    fn last(&self) -> usize {
        self.slides.len() - 1
    }
}

impl Notebook {
    pub(super) fn open_presentation(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = &self.draft else { return };
        if self.mic_mode == MicUiMode::Recording {
            return;
        }
        let title = draft.title.read(cx).value();
        let editor = draft.body.read(cx);
        let blocks = editor
            .doc
            .blocks
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, mut block)| {
                if let Block::Text { runs, .. } = &mut block {
                    for (run_index, run) in runs.iter_mut().enumerate() {
                        if matches!(run, Run::Query(_)) {
                            *run = Run::Text {
                                text: editor
                                    .query_result(index, run_index)
                                    .unwrap_or("—")
                                    .to_owned(),
                                marks: Marks {
                                    bold: true,
                                    ..Default::default()
                                },
                            };
                        }
                    }
                }
                block
            });
        self.presentation = Some(Presentation {
            draft: draft.body.entity_id(),
            title: if title.trim().is_empty() {
                self.t("Bez tytułu", "Untitled").to_owned()
            } else {
                title.trim().to_owned()
            },
            emoji: draft.emoji.clone(),
            slides: slides(blocks),
            media: draft
                .media
                .iter()
                .map(|media| (media.id.clone(), media.clone()))
                .collect(),
            index: 0,
            overview: false,
            scroll: ScrollHandle::new(),
            overview_scroll: ScrollHandle::new(),
            previous_focus: w.focused(cx),
            restore_window: !w.is_fullscreen(),
            transition: Instant::now(),
            direction: 0.,
        });
        self.insert_open = false;
        self.emoji_picker.close();
        self.focus.focus(w, cx);
        if !w.is_fullscreen() {
            w.toggle_fullscreen();
        }
    }

    pub(super) fn presentation_matches_draft(&self) -> bool {
        matches!((&self.presentation, &self.draft), (Some(p), Some(d)) if p.draft == d.body.entity_id())
    }

    pub(super) fn close_presentation(&mut self, w: &mut Window, cx: &mut Cx) {
        let restore_focus = self.presentation_matches_draft();
        let Some(p) = self.presentation.take() else {
            return;
        };
        if p.restore_window && w.is_fullscreen() {
            w.toggle_fullscreen();
        }
        if restore_focus && let Some(focus) = p.previous_focus {
            focus.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn presentation_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Cx) {
        let Some(p) = &mut self.presentation else {
            return;
        };
        if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
            return;
        }
        match key.key.as_str() {
            "escape" if p.overview => p.overview = false,
            "escape" => self.close_presentation(w, cx),
            "right" | "pagedown" | "space" | " " => p.go_to((p.index + 1).min(p.last())),
            "left" | "pageup" => p.go_to(p.index.saturating_sub(1)),
            "home" => p.go_to(0),
            "end" => p.go_to(p.last()),
            "o" => p.overview = !p.overview,
            "up" | "down" => {
                let scroll = if p.overview {
                    &p.overview_scroll
                } else {
                    &p.scroll
                };
                let delta = if key.key == "up" { 64. } else { -64. };
                scroll.set_offset(point(
                    px(0.),
                    (scroll.offset().y + px(delta)).clamp(-scroll.max_offset().y, px(0.)),
                ));
            }
            _ => return,
        }
        cx.notify();
    }

    fn presentation_overview(&self, p: &Presentation, cx: &Cx) -> Div {
        let c = self.colors();
        let lang = &self.db.settings.language;
        col()
            .w_full()
            .max_w(px(680.))
            .gap_2()
            .py_6()
            .child(
                div()
                    .text_size(px(27.))
                    .font_weight(FontWeight::BOLD)
                    .child(self.t("Spis slajdów", "Slide outline")),
            )
            .children(p.slides.iter().enumerate().map(|(index, slide)| {
                let title = slide.heading.as_ref().map_or_else(
                    || p.title.clone(),
                    |runs| {
                        let text = project_runs(runs, lang).text;
                        if text.trim().is_empty() {
                            self.t("Bez tytułu", "Untitled").to_owned()
                        } else {
                            text
                        }
                    },
                );
                let active = index == p.index;
                btn_plain(
                    cx,
                    ("presentation-jump", index),
                    row()
                        .w_full()
                        .min_w_0()
                        .gap_4()
                        .child(
                            div()
                                .w(px(32.))
                                .flex_none()
                                .text_color(c.dim)
                                .child(format!("{}", index + 1)),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .when(active, |r| r.child(icon(I::Check).text_color(c.red))),
                    move |s, _, _| {
                        if let Some(p) = &mut s.presentation {
                            p.go_to(index);
                        }
                    },
                )
                .w_full()
                .h(px(48.))
                .px_4()
                .border_1()
                .border_color(if active { c.red.opacity(0.42) } else { c.line })
                .bg(if active { c.peach } else { c.paper })
                .hover(|b| b.bg(c.wash))
            }))
    }

    fn presentation_slide(&self, p: &Presentation, w: &mut Window, cx: &Cx) -> Div {
        let c = self.colors();
        let lang = &self.db.settings.language;
        let slide = &p.slides[p.index];
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let title_size = (width * 0.057)
            .clamp(34., 80.)
            .min((height * 0.14).max(34.));
        let body_size = (width * 0.021)
            .clamp(19., 31.)
            .min((height * 0.06).max(19.));
        let title = slide.heading.as_ref().map_or_else(
            || {
                let title = if p.emoji.is_empty() {
                    p.title.clone()
                } else {
                    format!("{} {}", p.emoji, p.title)
                };
                title.into_any_element()
            },
            |runs| {
                if project_runs(runs, lang).text.trim().is_empty() {
                    self.t("Bez tytułu", "Untitled").into_any_element()
                } else {
                    rich_text_from_runs(runs, lang, c).into_any_element()
                }
            },
        );
        let body = slide.body.iter().filter_map(|block| match block {
            Block::Text { depth, kind, runs } => {
                let inset = px((*depth).min(5) as f32 * body_size * 0.7);
                let marker = match kind {
                    BlockKind::Bullet | BlockKind::Toggle { .. } => Some("•"),
                    BlockKind::Task { checked: true } => Some("☑"),
                    BlockKind::Task { checked: false } => Some("☐"),
                    _ => None,
                };
                if marker.is_none() && blank_runs(runs) {
                    return Some(div().h(px(body_size * 0.45)).into_any_element());
                }
                Some(
                    row()
                        .items_start()
                        .pl(inset)
                        .gap_3()
                        .when_some(marker, |row, marker| {
                            row.child(div().flex_none().text_color(c.red).child(marker))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(rich_text_from_runs(runs, lang, c)),
                        )
                        .into_any_element(),
                )
            }
            Block::Media { id, .. } => p.media.get(id).map(|media| {
                let photos = media
                    .files
                    .iter()
                    .filter(|file| file.mime.starts_with("image/"));
                col()
                    .gap_2()
                    .py_2()
                    .child(
                        row()
                            .gap_2()
                            .text_size(px(16.))
                            .text_color(c.dim)
                            .child(icon(I::Paperclip))
                            .child(widget_title(self, media)),
                    )
                    .children(photos.map(|file| {
                        div()
                            .w_full()
                            .h(px((height * 0.54).clamp(120., 520.)))
                            .rounded(px(14.))
                            .bg(c.wash)
                            .overflow_hidden()
                            .child(media::presentation_photo(file))
                    }))
                    .into_any_element()
            }),
        });
        let mut content = col()
            .w_full()
            .max_w(px(1100.))
            .py(px((height * 0.075).clamp(24., 76.)))
            .gap(px(body_size * 0.8))
            .font_family(NOTE_FONT)
            .child(div().w(px(42.)).h(px(4.)).rounded_full().bg(c.red))
            .child(
                div()
                    .text_size(px(title_size))
                    .line_height(px(title_size * 1.13))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                col()
                    .w_full()
                    .gap(px(body_size * 0.3))
                    .text_size(px(body_size))
                    .line_height(px(body_size * 1.5))
                    .children(body),
            );
        let elapsed = p.transition.elapsed().as_secs_f32();
        if !cx.reduce_motion() && elapsed < 0.28 {
            let progress = ease_out_quint()(elapsed / 0.28);
            content = content
                .relative()
                .left(px(28. * p.direction * (1. - progress)))
                .top(px(8. * (1. - progress)))
                .opacity(progress);
            w.request_animation_frame();
        }
        content
    }

    pub(super) fn presentation_view(&self, w: &mut Window, cx: &mut Cx) -> Div {
        let p = self.presentation.as_ref().unwrap();
        let c = self.colors();
        let controls = row()
            .gap_1()
            .rounded_full()
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .p_1()
            .child(presentation_button(
                cx,
                c,
                "previous-slide",
                I::ChevronLeft,
                self.t("Poprzedni slajd (←)", "Previous slide (←)"),
                p.index > 0,
                |p| p.go_to(p.index.saturating_sub(1)),
            ))
            .child(
                div()
                    .min_w(px(60.))
                    .text_center()
                    .text_color(c.dim)
                    .child(format!("{} / {}", p.index + 1, p.slides.len())),
            )
            .child(presentation_button(
                cx,
                c,
                "next-slide",
                I::ChevronRight,
                self.t("Następny slajd (→)", "Next slide (→)"),
                p.index < p.last(),
                |p| p.go_to(p.index + 1),
            ));
        let side = px((f32::from(w.viewport_size().width) * 0.085).clamp(24., 120.));
        let (scroll, content) = if p.overview {
            (&p.overview_scroll, self.presentation_overview(p, cx))
        } else {
            (&p.scroll, self.presentation_slide(p, w, cx))
        };
        let tint = c
            .paper
            .blend(c.red.opacity(if c.dark() { 0.13 } else { 0.09 }));
        col()
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(linear_gradient(
                135.,
                linear_color_stop(c.paper, 0.28),
                linear_color_stop(tint, 1.),
            ))
            .text_color(c.ink)
            .text_size(px(14.))
            .line_height(px(22.))
            .on_mouse_move(cx.listener(|s, _, _, _| s.last_input = Instant::now()))
            .on_scroll(cx.listener(|s, _, _, _| s.last_input = Instant::now()))
            .child(scroll::capture())
            .children([0., 52., 104.].map(|inset| {
                div()
                    .absolute()
                    .top(px(-278. + inset * 0.5))
                    .right(px(-222. + inset * 0.5))
                    .size(px(660. - inset))
                    .rounded_full()
                    .border_1()
                    .border_color(c.red.opacity(0.12))
            }))
            .child(
                row()
                    .flex_none()
                    .h(px(66.))
                    .px(side)
                    .gap_3()
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(c.red))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(c.dim)
                            .font_weight(FontWeight::MEDIUM)
                            .child(p.title.clone()),
                    )
                    .child(
                        presentation_button(
                            cx,
                            c,
                            "slide-overview",
                            I::List,
                            self.t("Spis slajdów (O)", "Slide outline (O)"),
                            true,
                            |p| p.overview = !p.overview,
                        )
                        .when(p.overview, |button| button.bg(c.peach).text_color(c.red)),
                    )
                    .child(
                        tip_btn_plain(
                            cx,
                            "close-presentation",
                            icon(I::X),
                            self.t("Zakończ prezentację (Esc)", "End presentation (Esc)"),
                            |s, w, cx| s.close_presentation(w, cx),
                        )
                        .size(px(38.))
                        .px_0()
                        .rounded_full()
                        .text_color(c.dim)
                        .hover(|b| b.bg(c.wash).text_color(c.ink)),
                    ),
            )
            .child(
                col()
                    .id(if p.overview {
                        "presentation-outline"
                    } else {
                        "presentation-slide"
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .px(side)
                    .items_center()
                    .child(
                        col()
                            .flex_none()
                            .w_full()
                            .min_h_full()
                            .items_center()
                            .child(
                                content
                                    .flex_none()
                                    .when(!p.overview, |slide| slide.my_auto()),
                            ),
                    ),
            )
            .child(
                col()
                    .flex_none()
                    .px(side)
                    .pb_4()
                    .pt_2()
                    .gap_3()
                    .items_center()
                    .child(controls)
                    .child(
                        div()
                            .w_full()
                            .h(px(3.))
                            .rounded_full()
                            .bg(c.red.opacity(0.17))
                            .child(
                                div()
                                    .w(relative((p.index + 1) as f32 / p.slides.len() as f32))
                                    .h_full()
                                    .rounded_full()
                                    .bg(c.red),
                            ),
                    ),
            )
    }
}

fn presentation_button(
    cx: &Cx,
    c: Colors,
    id: &'static str,
    glyph: I,
    tip: &'static str,
    enabled: bool,
    action: impl Fn(&mut Presentation) + 'static,
) -> Button {
    tip_btn_plain(cx, id, icon(glyph), tip, move |s, _, _| {
        if enabled && let Some(p) = &mut s.presentation {
            action(p);
        }
    })
    .size(px(38.))
    .px_0()
    .rounded_full()
    .text_color(if enabled { c.ink } else { c.dim.opacity(0.38) })
    .when(enabled, |b| b.hover(|b| b.bg(c.wash)))
    .when(!enabled, |b| b.cursor_default())
}

#[cfg(test)]
mod tests {
    use super::slides;
    use crate::rich_doc::{RichDoc, project_runs};

    #[test]
    fn headings_and_folded_subheadings_split_the_deck_without_losing_blocks() {
        let doc = RichDoc::from_markdown(
            "Wstęp\n# Pierwszy\n- [x] Zadanie\n\t!{photo}\n## [>] Drugi\n\tTreść",
        );
        let slides = slides(doc.blocks.iter().cloned());
        assert_eq!(slides.len(), 3);
        assert!(slides[0].heading.is_none());
        assert_eq!(slides[0].body, doc.blocks[..1]);
        assert_eq!(slides[1].body, doc.blocks[2..4]);
        assert_eq!(slides[2].body, doc.blocks[5..]);
        assert_eq!(
            project_runs(slides[2].heading.as_deref().unwrap(), "pl").text,
            "Drugi"
        );
    }

    #[test]
    fn blank_preface_does_not_create_an_extra_slide() {
        let doc = RichDoc::from_markdown("\n   \n# Pierwszy\n## Drugi");
        assert_eq!(slides(doc.blocks).len(), 2);
        let doc = RichDoc::from_markdown("Tekst bez nagłówków");
        let slides = slides(doc.blocks.iter().cloned());
        assert_eq!(slides.len(), 1);
        assert_eq!(slides[0].body, doc.blocks);
    }
}
