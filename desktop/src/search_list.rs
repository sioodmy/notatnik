use super::*;
use notatnik_core::queries::find_text_matches;

const ROW_HEIGHT: f32 = 58.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResultRow {
    Text(usize),
    Photo(usize),
}

#[derive(Default)]
pub struct SearchList {
    selected: Option<ResultRow>,
    scroll: UniformListScrollHandle,
}

impl SearchList {
    pub fn reset(&mut self) {
        self.selected = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

fn result_row(row: usize, texts: usize, photos: usize) -> Option<ResultRow> {
    if row >= texts + photos {
        return None;
    }
    let paired = (texts / 2).min(photos);
    if row < paired * 3 {
        let group = row / 3;
        return Some(match row % 3 {
            2 => ResultRow::Photo(group),
            offset => ResultRow::Text(group * 2 + offset),
        });
    }
    let tail = row - paired * 3;
    let remaining_text = texts - paired * 2;
    Some(if tail < remaining_text {
        ResultRow::Text(paired * 2 + tail)
    } else {
        ResultRow::Photo(paired + tail - remaining_text)
    })
}

impl Notebook {
    fn search_counts(&self) -> (usize, usize) {
        let texts = if self.panel == Panel::NoteSearch {
            self.note_search.as_ref().map_or(0, |search| search.count())
        } else {
            self.matches.len()
        };
        (texts, self.image_search.count())
    }

    fn selected_search_row(&self) -> usize {
        let (texts, photos) = self.search_counts();
        self.search_list
            .selected
            .and_then(|selected| {
                (0..texts + photos).position(|row| result_row(row, texts, photos) == Some(selected))
            })
            .unwrap_or(0)
    }

    pub fn step_search_result(&mut self, backward: bool) {
        let (texts, photos) = self.search_counts();
        let count = texts + photos;
        if count == 0 {
            return;
        }
        let current = self.selected_search_row();
        let next = if backward {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        self.search_list.selected = result_row(next, texts, photos);
        self.search_list
            .scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
    }

    pub fn open_search_result(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Cx) {
        let (texts, photos) = self.search_counts();
        match result_row(
            index.unwrap_or_else(|| self.selected_search_row()),
            texts,
            photos,
        ) {
            Some(ResultRow::Photo(index)) => self.open_image_search_result(index, w, cx),
            Some(ResultRow::Text(index)) if self.panel == Panel::NoteSearch => {
                self.open_note_search_match(index, w, cx);
            }
            Some(ResultRow::Text(index)) => {
                if let Some(hit) = self.matches.get(index).cloned() {
                    self.choose_search_result(&hit, w, cx);
                }
            }
            None => {}
        }
    }

    pub(crate) fn unified_search_size(w: &Window) -> Size<Pixels> {
        let viewport = w.viewport_size();
        size(
            (viewport.width - px(44.)).min(px(832.)),
            (viewport.height - px(200.)).clamp(px(280.), px(376.)),
        )
    }

    pub fn unified_search_modal(&self, w: &Window, cx: &Cx) -> Div {
        let (texts, photos) = self.search_counts();
        let count = texts + photos;
        let c = self.colors();
        let dimensions = Self::unified_search_size(w);
        let modal_w = dimensions.width;
        let split_h = dimensions.height;
        let query_text = self.query.read(cx).value();
        let query_empty = query_text.trim().is_empty();

        let kbd = |label: &'static str| {
            row()
                .justify_center()
                .min_w(px(22.))
                .h(px(22.))
                .px(px(6.))
                .rounded(px(5.))
                .bg(c.wash)
                .text_size(px(11.5))
                .text_color(c.dim)
                .child(label)
        };

        let scoped = self.scope.then(|| self.active()).flatten();
        let scope_content = if let Some(book) = scoped {
            row()
                .gap(px(7.))
                .child(book_icon(&book.color))
                .child(
                    div()
                        .max_w(px(150.))
                        .truncate()
                        .text_size(px(13.))
                        .text_color(c.ink)
                        .child(book.name.clone()),
                )
                .child(icon(I::ChevronDown).size(px(13.)).text_color(c.dim))
        } else {
            row()
                .gap(px(7.))
                .child(icon(I::Layers).size(px(14.)).text_color(c.dim))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(c.ink)
                        .child(self.t("Wszystkie notatki", "All notes")),
                )
                .when(self.active().is_some(), |r| {
                    r.child(icon(I::ChevronDown).size(px(13.)).text_color(c.dim))
                })
        };

        let top = row()
            .px(px(20.))
            .py(px(14.))
            .gap(px(12.))
            .border_b_1()
            .border_color(c.line)
            .child(icon(I::Search).size(px(20.)).text_color(c.dim))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.query)
                        .appearance(false)
                        .px_0()
                        .py_0()
                        .text_size(px(18.)),
                ),
            )
            .when(
                self.panel == Panel::Search && self.active().is_some(),
                |top| {
                    top.child(
                        btn(cx, "search-scope", scope_content, |s, _, cx| {
                            s.scope = !s.scope;
                            s.search(cx);
                        })
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(9.))
                        .bg(c.wash),
                    )
                },
            )
            .child(
                tip_btn_plain(
                    cx,
                    "close-search",
                    icon(I::X).size(px(18.)),
                    self.t("Zamknij", "Close"),
                    |s, w, cx| s.dismiss(w, cx),
                )
                .size(px(28.))
                .px_0()
                .text_color(c.dim),
            );

        let modal = col()
            .w(modal_w)
            .rounded(px(20.))
            .shadow_xl()
            .bg(c.paper)
            .text_color(c.ink)
            .border_1()
            .border_color(c.line)
            .overflow_hidden()
            .child(top);

        if query_empty && self.panel == Panel::NoteSearch {
            return modal.child(
                div()
                    .px(px(20.))
                    .py(px(16.))
                    .text_sm()
                    .text_color(c.dim)
                    .child(self.t(
                        "Wpisz fragment tekstu lub opis zdjęcia.",
                        "Type text or a photo description.",
                    )),
            );
        }

        let empty_message =
            if (self.search_pending && self.panel == Panel::Search) || self.image_search.pending {
                self.t("Wyszukiwanie…", "Searching…").to_owned()
            } else if query_empty {
                self.t("Brak notatek", "No notes").to_owned()
            } else {
                self.message
                    .as_deref()
                    .unwrap_or(self.t("Brak wyników", "No results"))
                    .to_owned()
            };

        let mut list = col().w(relative(0.46)).h(split_h).p(px(8.));
        if count == 0 {
            list = list.child(
                div()
                    .w_full()
                    .py_10()
                    .text_center()
                    .text_size(px(13.5))
                    .text_color(c.dim)
                    .child(empty_message),
            );
        } else {
            list = list.child(
                uniform_list(
                    "unified-search-results",
                    count,
                    cx.processor(|s, indices, _, cx| s.unified_search_rows(indices, cx)),
                )
                .track_scroll(&self.search_list.scroll)
                .w_full()
                .h(split_h - px(16.)),
            );
        }

        let selected = self.selected_search_row();
        let mut preview = col()
            .id("search-preview")
            .w(relative(0.54))
            .h(split_h)
            .border_l_1()
            .border_color(c.line)
            .p(px(24.))
            .gap(px(10.))
            .overflow_y_scroll();
        match result_row(selected, texts, photos) {
            Some(ResultRow::Text(index)) => {
                preview = self.text_search_preview(index, cx, preview);
            }
            Some(ResultRow::Photo(index)) => {
                preview = self.photo_search_preview(index, c, preview);
            }
            None => {
                preview = preview.child(
                    div()
                        .w_full()
                        .py_10()
                        .text_center()
                        .text_size(px(13.5))
                        .text_color(c.dim)
                        .child(self.t(
                            "Wybierz wynik, aby zobaczyć podgląd.",
                            "Select a result to preview it.",
                        )),
                );
            }
        }

        let open_label = match result_row(selected, texts, photos) {
            Some(ResultRow::Photo(_)) => self.t("Otwórz zdjęcie", "Open photo"),
            _ => self.t("Otwórz w notatce", "Open in note"),
        };
        let footer = row()
            .px(px(20.))
            .py(px(11.))
            .gap(px(8.))
            .border_t_1()
            .border_color(c.line)
            .text_size(px(12.))
            .text_color(c.dim)
            .child(kbd("↑"))
            .child(kbd("↓"))
            .child(self.t("Nawigacja", "Navigate"))
            .child(div().ml(px(6.)).child(kbd("esc")))
            .child(self.t("Zamknij", "Close"))
            .child(space())
            .when(count > 0, |footer| {
                footer.child(
                    btn(
                        cx,
                        "search-open-hit",
                        row()
                            .gap(px(8.))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(open_label)
                            .child(kbd("↵")),
                        |s, w, cx| s.apply(w, cx),
                    )
                    .h(px(28.))
                    .px(px(6.)),
                )
            });

        modal
            .child(motion::appear(
                row().items_stretch().child(list).child(preview),
                "search-results-entrance",
                4.,
            ))
            .child(footer)
    }

    fn unified_search_rows(&self, indices: Range<usize>, cx: &Cx) -> Vec<Div> {
        let (texts, photos) = self.search_counts();
        let selected = self.selected_search_row();
        let c = self.colors();
        indices
            .map(|index| {
                let row = result_row(index, texts, photos).and_then(|result| match result {
                    ResultRow::Text(text) => self.text_result(text, cx),
                    ResultRow::Photo(image) => self.photo_result(image),
                });
                div()
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .py(px(2.))
                    .children(row.map(|content| {
                        btn_plain(
                            cx,
                            ("unified-search-result", index),
                            content,
                            move |s, w, cx| s.open_search_result(Some(index), w, cx),
                        )
                        .w_full()
                        .h_full()
                        .justify_start()
                        .px_2()
                        .rounded(px(10.))
                        .when(index == selected, |button| button.bg(c.wash))
                        .when(index != selected, |button| {
                            button.hover(|button| button.bg(c.wash.opacity(0.6)))
                        })
                    }))
            })
            .collect()
    }

    fn text_result(&self, index: usize, cx: &Cx) -> Option<Div> {
        let c = self.colors();
        let lead = |glyph| search_icon_tile(icon(glyph).size(px(17.)).text_color(c.dim), c);
        let line = |line: usize| format!("{} {line}", self.t("Wiersz", "Line"));
        if self.panel == Panel::NoteSearch {
            let (snippet, number) = self.note_search.as_ref()?.snippet(index, c)?;
            return Some(search_result_row(
                lead(I::FileText),
                snippet,
                None,
                Some(line(number)),
                c,
            ));
        }

        let hit = self.matches.get(index)?;
        let note = self.search_result_note(&hit.id)?;
        let title = if note.title.is_empty() {
            self.t("Bez tytułu", "Untitled")
        } else {
            &note.title
        };
        let query = self.query.read(cx).value();
        let plain = if query.trim().is_empty() {
            self.recent_note_preview(note)
        } else if hit.marker_id.is_some() {
            hit.text.trim_start_matches("§ ").to_owned()
        } else if hit.line > 0 {
            rich_doc::plain_snippet(&hit.text, &self.db.settings.language, false)
        } else {
            hit.text.clone()
        };
        let title_range = (!query.trim().is_empty())
            .then(|| match_range(title, &query))
            .flatten();
        let label = if hit.marker_id.is_some() {
            Some(self.t("Znacznik", "Marker").into())
        } else {
            (hit.line > 0).then(|| line(hit.line))
        };
        let label = if note.hidden {
            Some(label.map_or_else(
                || self.t("Prywatna", "Private").into(),
                |label| format!("{} · {label}", self.t("Prywatna", "Private")),
            ))
        } else {
            label
        };
        let lead = if hit.marker_id.is_some() {
            lead(I::Bookmark)
        } else if note.emoji.is_empty() {
            lead(I::FileText)
        } else {
            search_icon_tile(div().text_size(px(17.)).child(note.emoji.clone()), c)
        };
        let snippet = (!plain.is_empty() && plain != title).then(|| {
            let range = (!query.trim().is_empty())
                .then(|| match_range(&plain, &query))
                .flatten();
            note_search::excerpt(&plain, range, 26, 80, c)
        });
        Some(
            search_result_row(
                lead,
                note_search::excerpt(title, title_range, 20, 72, c),
                snippet,
                label,
                c,
            )
            .when(note.hidden, |row| {
                row.bg(vault::colors(c).surface).rounded(px(9.))
            }),
        )
    }

    fn photo_result(&self, index: usize) -> Option<Div> {
        let (file, title, album, position, total) = self.image_result(index)?;
        let c = self.colors();
        let title = if title.is_empty() {
            self.t("Bez tytułu", "Untitled")
        } else {
            title
        };
        let name = if album.is_empty() { title } else { album };
        let source = (name != title && self.panel == Panel::Search)
            .then(|| StyledText::new(title.to_owned()));
        let label = if total > 1 {
            format!("{} {}/{total}", self.t("Zdjęcie", "Photo"), position + 1)
        } else {
            self.t("Zdjęcie", "Photo").to_owned()
        };
        let thumbnail = div()
            .w(px(42.))
            .h(px(36.))
            .flex_none()
            .rounded(px(7.))
            .overflow_hidden()
            .child(media::search_photo_preview(file, ObjectFit::Cover));
        Some(search_result_row(
            thumbnail,
            StyledText::new(name.to_owned()),
            source,
            Some(label),
            c,
        ))
    }

    fn preview_meta(&self, note: &Note, right: String, c: Colors) -> Div {
        let book = self.book(&note.book_id);
        row()
            .w_full()
            .gap(px(7.))
            .mb(px(4.))
            .text_size(px(12.5))
            .text_color(c.dim)
            .when_some(book, |row, book| row.child(book_icon(&book.color)))
            .child(
                div()
                    .truncate()
                    .child(book.map_or(String::new(), |book| book.name.clone())),
            )
            .child(space())
            .child(div().flex_none().child(right))
    }

    fn preview_title(&self, note: &Note, c: Colors) -> Div {
        let title = if note.title.is_empty() {
            self.t("Bez tytułu", "Untitled").to_owned()
        } else {
            note.title.clone()
        };
        row()
            .w_full()
            .gap(px(8.))
            .items_start()
            .mb(px(2.))
            .when(!note.emoji.is_empty(), |row| {
                row.child(div().text_size(px(22.)).child(note.emoji.clone()))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(20.))
                    .line_height(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(c.ink)
                    .child(title),
            )
            .when(note.hidden, |row| row.child(self.privacy_badge()))
    }

    fn text_search_preview(
        &self,
        index: usize,
        cx: &Cx,
        mut detail: Stateful<Div>,
    ) -> Stateful<Div> {
        let c = self.colors();
        if self.panel == Panel::NoteSearch {
            let (Some(draft), Some(search)) = (&self.draft, &self.note_search) else {
                return detail;
            };
            let Some((lines, hit, number)) = search.preview(index, 3, c) else {
                return detail;
            };
            let note = &draft.original;
            detail = detail
                .child(self.preview_meta(note, format!("{} {number}", self.t("Wiersz", "Line")), c))
                .child(self.preview_title(note, c));
            for (offset, line) in lines.into_iter().enumerate() {
                detail = detail.child(preview_line(line, offset == hit, c));
            }
            return detail;
        }

        let Some(hit) = self.matches.get(index) else {
            return detail;
        };
        let Some(note) = self.search_result_note(&hit.id) else {
            return detail;
        };
        let query = self.query.read(cx).value();
        let query_empty = query.trim().is_empty();
        let right = if hit.marker_id.is_some() {
            self.t("Znacznik", "Marker").to_owned()
        } else if !query_empty && hit.line > 0 {
            format!("{} {}", self.t("Wiersz", "Line"), hit.line)
        } else {
            self.t("Notatka", "Note").to_owned()
        };
        detail = detail
            .child(self.preview_meta(note, right, c))
            .child(self.preview_title(note, c));

        if hit.marker_id.is_some() {
            return detail
                .child(
                    row()
                        .gap_2()
                        .mt_1()
                        .text_color(c.red)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon(I::Bookmark).size(px(15.)).text_color(c.red))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(hit.text.trim_start_matches("§ ").to_owned()),
                        ),
                )
                .child(
                    self.caption(self.t(
                        "Enter otworzy kartkę bezpośrednio przy tym znaczniku.",
                        "Enter opens the sheet right at this marker.",
                    ))
                    .mt_1(),
                );
        }

        let (start, take) = if query_empty {
            (0, 8)
        } else {
            (hit.line.saturating_sub(1).saturating_sub(2), 6)
        };
        for (offset, line) in note.body.lines().enumerate().skip(start).take(take) {
            let clean = self.plain_note_line(note, line);
            let clean = clean.trim();
            if clean.is_empty() {
                continue;
            }
            let active = !query_empty && offset + 1 == hit.line;
            let styled = if active {
                note_search::highlight_line(clean, match_range(clean, &query), c)
            } else {
                StyledText::new(clean.to_owned())
            };
            detail = detail.child(preview_line(styled, active, c));
        }
        detail
    }

    pub(crate) fn recent_note_preview(&self, note: &Note) -> String {
        note.body
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| self.plain_note_line(note, line))
            .find(|preview| !preview.trim().is_empty())
            .unwrap_or_else(|| {
                self.book(&note.book_id)
                    .map_or_else(String::new, |book| book.name.clone())
            })
    }

    fn plain_note_line(&self, note: &Note, line: &str) -> String {
        if let Some(id) = rich_doc::media_id_from_line(line) {
            note.media
                .iter()
                .find(|media| media.id == id)
                .map(|media| media.title.clone())
                .unwrap_or_default()
        } else {
            rich_doc::plain_snippet(line, &self.db.settings.language, false)
        }
    }

    fn photo_search_preview(
        &self,
        index: usize,
        c: Colors,
        mut detail: Stateful<Div>,
    ) -> Stateful<Div> {
        let Some((file, note_title, album, position, total)) = self.image_result(index) else {
            return detail;
        };
        let title = if note_title.is_empty() {
            self.t("Bez tytułu", "Untitled")
        } else {
            note_title
        };
        let album = if album.is_empty() {
            self.t("Album ze zdjęciami", "Photo album")
        } else {
            album
        };
        let position = format!("{} {}/{}", self.t("Zdjęcie", "Photo"), position + 1, total);
        detail = detail
            .child(
                row()
                    .w_full()
                    .gap(px(7.))
                    .mb(px(2.))
                    .text_size(px(12.5))
                    .text_color(c.dim)
                    .child(icon(I::Image).size(px(14.)))
                    .child(div().min_w_0().truncate().child(title.to_owned()))
                    .child(space())
                    .child(div().flex_none().child(position)),
            )
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .child(media::search_photo_detail(file, ObjectFit::Contain)),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(album.to_owned()),
            )
            .child(self.caption(title.to_owned()));
        detail
    }
}

fn preview_line(line: StyledText, active: bool, c: Colors) -> Div {
    div()
        .w_full()
        .min_w_0()
        .text_size(px(14.))
        .line_height(px(22.))
        .text_color(if active { c.ink } else { c.dim })
        .when(active, |line| {
            line.px(px(6.))
                .py(px(2.))
                .mx(px(-6.))
                .rounded(px(6.))
                .bg(c.peach)
        })
        .child(line)
}

fn match_range(text: &str, query: &str) -> Option<Range<usize>> {
    find_text_matches(text, query)
        .into_iter()
        .next()
        .map(|(start, end)| start..end)
}

fn search_icon_tile(icon: impl IntoElement, c: Colors) -> Div {
    row()
        .w(px(42.))
        .h(px(36.))
        .flex_none()
        .justify_center()
        .child(
            div()
                .size(px(32.))
                .rounded(px(8.))
                .bg(c.wash)
                .flex()
                .items_center()
                .justify_center()
                .child(icon),
        )
}

fn search_result_row(
    lead: Div,
    title: StyledText,
    subtitle: Option<StyledText>,
    label: Option<String>,
    c: Colors,
) -> Div {
    row()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(lead)
        .child(
            col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .when_some(subtitle, |text, subtitle| {
                    text.child(div().truncate().text_xs().text_color(c.dim).child(subtitle))
                }),
        )
        .when_some(label, |row, label| {
            row.child(div().flex_none().text_xs().text_color(c.dim).child(label))
        })
}

#[cfg(test)]
mod tests {
    use super::{ResultRow::*, result_row};

    #[test]
    fn interleaves_results_and_preserves_each_types_order() {
        let rows: Vec<_> = (0..9).filter_map(|row| result_row(row, 5, 3)).collect();
        assert_eq!(
            rows,
            [
                Text(0),
                Text(1),
                Photo(0),
                Text(2),
                Text(3),
                Photo(1),
                Text(4),
                Photo(2)
            ]
        );
        assert_eq!(result_row(0, 0, 2), Some(Photo(0)));
        assert_eq!(result_row(1, 2, 0), Some(Text(1)));
    }
}
