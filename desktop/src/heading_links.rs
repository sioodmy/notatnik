use crate::rich_doc::{Block, Run, parse_block_line};
use crate::*;
use notatnik_core::note_widgets::{HeadingLink, HeadingQuery, match_rank};
use std::collections::HashMap;

#[derive(Clone)]
pub struct HeadingChoice {
    pub link: HeadingLink,
    pub note_title: String,
    pub line: usize,
}

fn headings(body: &str, note_id: &str, note_title: &str) -> Vec<HeadingChoice> {
    let mut occurrences = HashMap::new();
    let mut results = Vec::new();
    for (line, raw) in body.lines().enumerate() {
        if !raw.trim_start_matches('\t').starts_with('#') {
            continue;
        }
        let Block::Text { kind, runs, .. } = parse_block_line(raw) else {
            continue;
        };
        if kind.heading_level().is_none() {
            continue;
        }
        let label: String = runs
            .into_iter()
            .map(|run| match run {
                Run::Text { text, .. } => text,
                Run::Query(q) => q.label("…", "pl"),
                Run::Formula(source) => source,
                Run::Link(link) => link.label(),
                Run::Date(tag) => tag.to_markdown(),
            })
            .collect();
        let label = label.trim().to_owned();
        if label.is_empty() || label.len() > 1024 {
            continue;
        }
        let occurrence = occurrences.entry(label.clone()).or_insert(0);
        let link = HeadingLink {
            note_id: note_id.into(),
            occurrence: *occurrence,
            heading: label,
        };
        *occurrence += 1;
        results.push(HeadingChoice {
            link,
            note_title: note_title.into(),
            line,
        });
    }
    results
}

impl Notebook {
    pub fn heading_choices(
        &self,
        query: &HeadingQuery<'_>,
        skip_line: Option<usize>,
        cx: &Cx,
    ) -> Vec<HeadingChoice> {
        let Some(draft) = &self.draft else {
            return Vec::new();
        };
        let body = draft.body.read(cx).value_ref();
        let title = draft.title.read(cx).value();
        let title = if title.trim().is_empty() {
            self.t("Bez tytułu", "Untitled")
        } else {
            title.as_ref()
        };
        let mut results = Vec::new();
        let mut add = |body: &str, note_id: &str, title: &str, current: bool| {
            let Some(note_rank) = query.note.map_or(Some(0), |term| match_rank(title, term)) else {
                return;
            };
            results.extend(
                headings(body, note_id, title)
                    .into_iter()
                    .filter_map(|choice| {
                        if current && skip_line == Some(choice.line) {
                            return None;
                        }
                        let rank = match_rank(&choice.link.heading, query.heading)?;
                        Some(((note_rank, rank, !current), choice))
                    }),
            );
        };
        add(body, "", title, true);
        if query.note.is_some() {
            for note in self.db.notes.iter().filter(|note| {
                note.book_id == draft.original.book_id && note.id != draft.original.id
            }) {
                let title = if note.title.trim().is_empty() {
                    self.t("Bez tytułu", "Untitled")
                } else {
                    &note.title
                };
                add(&note.body, &note.id, title, false);
            }
        }
        results.sort_by_key(|(rank, _)| *rank);
        results
            .into_iter()
            .take(6)
            .map(|(_, choice)| choice)
            .collect()
    }

    pub fn follow_heading(&mut self, link: &HeadingLink, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = &self.draft else { return };
        let local = link.note_id.is_empty() || link.note_id == draft.original.id;
        let body = if local {
            Some(draft.body.read(cx).value_ref())
        } else {
            self.note(&link.note_id)
                .filter(|n| n.book_id == draft.original.book_id)
                .map(|n| n.body.as_ref())
        };
        let line = body.and_then(|body| {
            headings(body, &link.note_id, "")
                .into_iter()
                .find(|choice| choice.link == *link)
                .map(|choice| choice.line)
        });
        let Some(line) = line else {
            self.message = Some(
                self.t("Nie można znaleźć nagłówka.", "Heading unavailable.")
                    .into(),
            );
            cx.notify();
            return;
        };
        self.navigate_note_link(&link.note_id, line + 1, w, cx);
    }
}
