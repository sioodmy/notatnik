use super::*;
use crate::rich_doc::{Block, project_runs};
use notatnik_core::queries::find_text_matches;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Match {
    line: usize,
    range: Range<usize>,
}

#[derive(Default)]
pub struct NoteSearch {
    pub restore_focus: Option<FocusHandle>,
    lines: Vec<Option<String>>,
    matches: Vec<Match>,
}

impl NoteSearch {
    fn search(&mut self, query: &str) {
        self.matches = if query.trim().is_empty() {
            Vec::new()
        } else {
            self.lines
                .iter()
                .enumerate()
                .filter_map(|(line, text)| Some((line, text.as_ref()?)))
                .flat_map(|(line, text)| {
                    find_text_matches(text, query)
                        .into_iter()
                        .map(move |(start, end)| Match {
                            line,
                            range: start..end,
                        })
                })
                .collect()
        };
    }

    pub fn count(&self) -> usize {
        self.matches.len()
    }

    pub fn snippet(&self, index: usize, c: Colors) -> Option<(StyledText, usize)> {
        let hit = self.matches.get(index)?;
        let line = self.lines[hit.line].as_deref().unwrap_or_default();
        Some((
            excerpt(line, Some(hit.range.clone()), 24, 90, c),
            hit.line + 1,
        ))
    }

    /// Lines around a hit for the preview column, with the matching line highlighted.
    pub fn preview(
        &self,
        index: usize,
        radius: usize,
        c: Colors,
    ) -> Option<(Vec<StyledText>, usize, usize)> {
        let hit = self.matches.get(index)?;
        let start = hit.line.saturating_sub(radius);
        let end = (hit.line + radius + 1).min(self.lines.len());
        let mut lines = Vec::new();
        for line in start..end {
            let Some(text) = self.lines.get(line).and_then(Option::as_deref) else {
                continue;
            };
            let range = (line == hit.line).then(|| hit.range.clone());
            lines.push(highlight_line(text, range, c));
        }
        Some((lines, hit.line - start, hit.line + 1))
    }
}

impl Notebook {
    pub fn refresh_note_search(&mut self, cx: &mut Cx) {
        let (Some(draft), Some(search)) = (&self.draft, &mut self.note_search) else {
            return;
        };
        let lang = &self.db.settings.language;
        let lines = draft
            .body
            .read(cx)
            .doc
            .blocks
            .iter()
            .map(|block| match block {
                Block::Text { runs, .. } => Some(project_runs(runs, lang).text),
                Block::Media { .. } => None,
            })
            .collect();
        if search.lines != lines {
            search.lines = lines;
            search.search(&self.query.read(cx).value());
            self.search_list.reset();
            cx.notify();
        }
    }

    pub fn search_note(&mut self, cx: &mut Cx) {
        if let Some(search) = &mut self.note_search {
            search.search(&self.query.read(cx).value());
            self.search_list.reset();
            self.search_photos(cx);
            cx.notify();
        }
    }

    pub fn open_note_search_match(&mut self, index: usize, w: &mut Window, cx: &mut Cx) {
        let Some(hit) = self
            .note_search
            .as_ref()
            .and_then(|s| s.matches.get(index))
            .cloned()
        else {
            return;
        };
        self.dismiss(w, cx);
        if let Some(draft) = &self.draft {
            let editable = !draft.read_only;
            draft.body.update(cx, |ed, cx| {
                if editable {
                    ed.focus(w, cx);
                }
                ed.reveal_search_match(hit.line, hit.range, cx);
            });
        }
    }
}

pub(crate) fn excerpt(
    text: &str,
    range: Option<Range<usize>>,
    before: usize,
    after: usize,
    c: Colors,
) -> StyledText {
    let (lo, hi) = if let Some(range) = &range {
        let lo = text[..range.start]
            .char_indices()
            .rev()
            .nth(before)
            .map_or(0, |(i, ch)| i + ch.len_utf8());
        let hi = text[range.start..]
            .char_indices()
            .nth(after)
            .map_or(text.len(), |(i, _)| range.start + i);
        (lo, hi)
    } else {
        (
            0,
            text.char_indices()
                .nth(after)
                .map_or(text.len(), |(i, _)| i),
        )
    };
    let prefix = if lo > 0 { "…" } else { "" };
    let suffix = if hi < text.len() { "…" } else { "" };
    let mut result = StyledText::new(format!("{prefix}{}{suffix}", &text[lo..hi]));
    if let Some(range) = range {
        result = result.with_highlights([(
            (prefix.len() + range.start - lo)..(prefix.len() + range.end.min(hi) - lo),
            highlight(c),
        )]);
    }
    result
}

fn highlight(c: Colors) -> HighlightStyle {
    HighlightStyle {
        color: Some(c.red.into()),
        background_color: Some(c.peach.into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    }
}

/// Whole line with the matching range highlighted, for the search preview.
pub(crate) fn highlight_line(text: &str, range: Option<Range<usize>>, c: Colors) -> StyledText {
    let mut result = StyledText::new(text.to_owned());
    if let Some(range) = range {
        result = result.with_highlights([(range, highlight(c))]);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Match, NoteSearch};

    #[test]
    fn search_keeps_unicode_positions_and_each_occurrence_in_document_order() {
        let mut search = NoteSearch {
            lines: vec![Some("🌿 Łódź i ŁÓDŹ".into()), None, Some("Łódź".into())],
            ..Default::default()
        };
        search.search("lodz");
        assert_eq!(
            search.matches,
            [
                Match {
                    line: 0,
                    range: 5..12
                },
                Match {
                    line: 0,
                    range: 15..22
                },
                Match {
                    line: 2,
                    range: 0..7
                },
            ]
        );
        search.search("");
        assert!(search.matches.is_empty());
    }

    #[test]
    fn preview_returns_surrounding_lines_and_highlighted_hit() {
        let mut search = NoteSearch {
            lines: vec![
                Some("pierwsza".into()),
                Some("druga Łódź".into()),
                Some("trzecia".into()),
            ],
            ..Default::default()
        };
        search.search("lodz");
        let c: crate::ui::Colors = crate::themes::selected("").1.into();
        let (lines, hit, number) = search.preview(0, 1, c).unwrap();
        assert_eq!(hit, 1);
        assert_eq!(number, 2);
        assert_eq!(lines.len(), 3);
    }
}
