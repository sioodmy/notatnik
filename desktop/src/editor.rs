use super::*;
use crate::rich_doc::{
    Block, BlockKind, Mark, Run, enclosing_toggle_depth, hidden_blocks, parse_block_line,
    parse_inline_runs, project_runs, toggle_parents,
};

pub(crate) const NOTE_PAGE_PAD_X: f32 = 32.;
pub(crate) const NOTE_SCROLL_GUTTER: f32 = 8.;
pub(crate) const NOTE_TEXT_MAX_W: f32 = 820.;
pub(crate) const NOTE_WIDE_MAX_W: f32 = 1360.;
pub(crate) const WIDGET_GRIP_W: f32 = 26.;

pub(super) fn widget_title(notebook: &Notebook, media: &Media) -> String {
    let title = media.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    match media.kind.as_str() {
        "kanban" => notebook.t("Tablica", "Board"),
        "stash" => "Stash",
        "table" => notebook.t("Tabela", "Table"),
        "form" => notebook.t("Formularz", "Form"),
        "flashcards" => notebook.t("Fiszki", "Flashcards"),
        "routine" => notebook.t("Rutyna", "Routine"),
        "album" => notebook.t("Album", "Album"),
        "image" => notebook.t("Obraz", "Image"),
        "sheet" => notebook.t("Kartka", "Sheet"),
        "audio" => notebook.t("Nagranie", "Recording"),
        "pdf" => "PDF",
        "transcript" => notebook.t("Transkrypcja", "Transcript"),
        _ => notebook.t("Widget", "Widget"),
    }
    .to_owned()
}

fn scope_offsets(depth: usize, parent: Option<usize>, step: f32) -> (f32, f32) {
    let total = (depth.min(10) as f32) * step;
    let Some(parent) = parent else {
        return (0., total);
    };
    let lead = (parent.min(10) as f32) * step + 8.;
    (lead, (total - lead).max(0.))
}
use crate::rich_editor::{RichEditor, RichEditorEvent, RichTextBlockElement};
use gpui_component::{
    Sizable,
    button::{Button as MenuButton, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use notatnik_core::{note_links::NoteLink, social_preview::PreviewSource};

fn rich_text_from_runs_with_highlights(
    runs: &[Run],
    lang: &str,
    c: Colors,
    time_ranges: &[Range<usize>],
) -> StyledText {
    let mut plain = String::new();
    let mut highlights = vec![];
    let time_bg = c.time_highlight();
    for run in runs {
        let start = plain.len();
        match run {
            Run::Text { text, marks } => {
                plain.push_str(text);
                let end = plain.len();
                let mut base = HighlightStyle::default();
                if marks.bold {
                    base.font_weight = Some(FontWeight::BOLD);
                }
                if marks.italic {
                    base.font_style = Some(FontStyle::Italic);
                }
                if marks.strike {
                    base.strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: None,
                    });
                }
                let has_marks = !marks.is_empty();
                let mut cursor = start;
                for tr in time_ranges {
                    if tr.end <= start || tr.start >= end {
                        continue;
                    }
                    let lo = tr.start.max(cursor);
                    let hi = tr.end.min(end);
                    if cursor < lo && has_marks {
                        highlights.push((cursor..lo, base));
                    }
                    if lo < hi {
                        highlights.push((
                            lo..hi,
                            HighlightStyle {
                                background_color: Some(time_bg),
                                ..base
                            },
                        ));
                    }
                    cursor = cursor.max(hi);
                }
                if cursor < end && has_marks {
                    highlights.push((cursor..end, base));
                }
            }
            Run::Query(q) => plain.push_str(&q.label("…", lang)),
            Run::Formula(source) => plain.push_str(source),
            Run::Link(link) => {
                let web = matches!(link, NoteLink::Web { .. } | NoteLink::Feed { .. });
                if web {
                    plain.push_str(&format!("\u{a0}{}\u{a0}↗\u{a0}", link.label()));
                } else {
                    plain.push_str(&link.pill());
                }
                highlights.push((
                    start..plain.len(),
                    HighlightStyle {
                        color: Some(if web { c.ink } else { c.red }.into()),
                        background_color: Some(if web { c.wash } else { c.peach }.into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
            Run::Date(tag) => {
                plain.push('\u{00A0}');
                plain.push_str(&tag.short_text(lang));
                if let Some(repeat) = tag.short_repeat_text(lang) {
                    plain.push_str("\u{2002}\u{202F}↻\u{00A0}");
                    plain.push_str(&repeat);
                }
                plain.push('\u{00A0}');
                let style = HighlightStyle {
                    color: Some(c.red.into()),
                    background_color: Some(c.peach.into()),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                };
                highlights.push((start..plain.len(), style));
            }
        }
    }
    StyledText::new(plain).with_highlights(highlights)
}

pub(super) fn rich_text_from_runs(runs: &[Run], lang: &str, c: Colors) -> StyledText {
    rich_text_from_runs_with_highlights(runs, lang, c, &[])
}

fn line_range(body: &str, index: usize) -> Range<usize> {
    let start = body
        .split_inclusive('\n')
        .take(index)
        .map(str::len)
        .sum::<usize>();
    let len = body[start..].find('\n').unwrap_or(body.len() - start);
    start..start + len
}

impl Notebook {
    pub fn new_note(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(book) = self
            .active()
            .or_else(|| self.db.books.iter().find(|b| !b.read_only))
        else {
            return;
        };
        if book.read_only {
            return;
        }
        self.edit(
            Note {
                book_id: book.id.clone(),
                ..Default::default()
            },
            None,
            w,
            cx,
        );
    }

    pub fn jump(&mut self, target: &Hit, w: &mut Window, cx: &mut Cx) {
        if let Some(note) = self.note(&target.id).cloned() {
            self.dismiss(w, cx);
            let marker_sheet = target.media_id.as_ref().and_then(|mid| {
                note.media
                    .iter()
                    .find(|m| m.id == *mid && m.kind == "sheet")
                    .cloned()
            });
            self.edit(note, Some(target.line), w, cx);
            if let Some(sheet_block) = marker_sheet {
                self.open_sheet_at(
                    Some(sheet_block),
                    target.marker_id.clone(),
                    target.marker_y,
                    w,
                    cx,
                );
                return;
            }
            if target.line > 0
                && let Some(d) = &self.draft
            {
                let col = target.column.filter(|_| target.length.is_some());
                d.body.update(cx, |ed, cx| {
                    ed.reveal_line(target.line - 1, col, cx);
                });
            }
        }
    }

    pub fn edit(&mut self, note: Note, line: Option<usize>, w: &mut Window, cx: &mut Cx) {
        if self.returning_draft.is_some() {
            return;
        }
        self.insert_open = false;
        self.board = None;
        self.table_edit = None;
        self.full_table = None;
        self.form_settings = None;
        self.flashcard_edit = None;
        self.emoji_picker.close();
        self.stop_quick_recording();
        if self.mic_mode == MicUiMode::Recording {
            self.sound(audio::Action::Stop);
        }
        self.mic_mode = MicUiMode::Idle;
        let read_only = !self.writable(&note.book_id);
        let title = input(
            &note.title,
            self.t("Tytuł notatki", "Note title"),
            false,
            w,
            cx,
        );
        let emoji = note.emoji.clone();
        let placeholder = self.t("Zacznij pisać…", "Start writing…");
        let lang = self.db.settings.language.clone();
        let body = cx.new(|cx| RichEditor::new(&note.body, placeholder, &lang, read_only, w, cx));
        cx.subscribe_in(
            &body,
            w,
            |s, _, event: &RichEditorEvent, w, cx| match event {
                RichEditorEvent::Change => {
                    s.last_input = Instant::now();
                    s.refresh_variables(cx);
                    s.refresh_note_search(cx);
                    s.sync_note_feeds(cx);
                    cx.notify();
                }
                RichEditorEvent::Suggestions => cx.notify(),
                RichEditorEvent::LinkPreview => {
                    s.sync_note_feeds(cx);
                    cx.notify();
                }
                RichEditorEvent::OpenQuery(block, run, query) => {
                    s.open_query(Some((*block, *run, query.clone())), w, cx);
                }
                RichEditorEvent::OpenFormula(block, run, source) => {
                    s.open_formula(Some((*block, *run, source.clone())), w, cx);
                }
                RichEditorEvent::OpenLink(link) => s.follow_note_link(link, w, cx),
                RichEditorEvent::OpenVariable(names) => {
                    if let Some(book_id) = s.draft.as_ref().map(|d| d.original.book_id.clone()) {
                        s.open_variable_history(book_id, names.clone(), w, cx);
                    }
                }

                RichEditorEvent::OpenDate { target, tag } => {
                    s.open_date(Some((target.clone(), tag.clone())), w, cx);
                }
                RichEditorEvent::RemoveMedia(ids) => {
                    if let Some(d) = s.draft.as_mut() {
                        let before = d.media.len();
                        let mut attached: HashSet<_> = d
                            .media
                            .iter()
                            .filter(|m| ids.contains(&m.id))
                            .flat_map(crate::kanban::board_canvases)
                            .collect();
                        let mut stash_attachments: HashSet<_> = d
                            .media
                            .iter()
                            .filter(|m| ids.contains(&m.id))
                            .filter_map(crate::stash::read_stash)
                            .flat_map(|stash| {
                                stash.items.into_iter().flat_map(|item| item.attachments)
                            })
                            .collect();
                        if !stash_attachments.is_empty() {
                            for item in d
                                .media
                                .iter()
                                .filter(|m| !ids.contains(&m.id))
                                .filter_map(crate::stash::read_stash)
                                .flat_map(|stash| stash.items)
                            {
                                for id in item.attachments {
                                    stash_attachments.remove(&id);
                                }
                            }
                            for block in &d.body.read(cx).doc.blocks {
                                if let Block::Media { id, .. } = block {
                                    stash_attachments.remove(id);
                                }
                            }
                            attached.extend(stash_attachments);
                        }
                        d.media.retain(|m| {
                            d.imported_attachments.contains(&m.id)
                                || (!ids.contains(&m.id) && !attached.contains(&m.id))
                        });
                        if d.media.len() != before {
                            d.media_changed = true;
                        }
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        if note.id.is_empty() || line == Some(0) {
            title.update(cx, |state, cx| {
                state.focus(w, cx);
                state.set_selected_range(0..note.title.len(), cx);
            });
        } else {
            self.focus.focus(w, cx);
            if let Some(n) = line.filter(|n| *n > 0) {
                body.update(cx, |ed, cx| {
                    ed.reveal_line(n - 1, None, cx);
                });
            }
        }
        self.draft = Some(Draft {
            title,
            emoji,
            body,
            media: note.media.clone(),
            imported_attachments: HashSet::new(),
            media_changed: false,
            read_only,
            conflict_since: None,
            original: note,
        });
        self.message = None;
        self.close_after_save = false;
        self.refresh_variables(cx);
        self.prepare_note_feeds(cx);
        cx.notify();
    }

    fn draft_has_changes(draft: &Draft, cx: &Cx) -> bool {
        !draft.read_only
            && (draft.media_changed
                || draft.original.emoji != draft.emoji
                || draft.original.title != draft.title.read(cx).value().as_str()
                || draft.original.body.as_ref() != draft.body.read(cx).value_ref())
    }

    pub fn changed(&self, cx: &Cx) -> Option<Note> {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| Self::draft_has_changes(draft, cx))?;
        let title = draft.title.read(cx).value();
        let body = draft.body.read(cx).value_ref();
        let mut note = draft.original.clone();
        note.body = body.into();
        note.emoji = draft.emoji.clone();
        note.title = title.to_string();
        let referenced: HashSet<_> = draft
            .body
            .read(cx)
            .doc
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Media { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        note.media = draft
            .media
            .iter()
            .filter(|media| {
                !draft.imported_attachments.contains(&media.id)
                    || referenced.contains(media.id.as_str())
            })
            .cloned()
            .collect();
        Some(note)
    }

    pub fn finish(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.busy.is_some() || !self.commit_active_table_cell(w, cx) {
            return;
        }
        self.emoji_picker.close();
        if self.mic_mode == MicUiMode::Recording {
            self.sound(audio::Action::Stop);
        }
        self.mic_mode = MicUiMode::Idle;
        if let Some(draft) = &self.draft {
            draft.body.update(cx, |ed, _| ed.stop_punctuation());
        }
        self.finish_editor(false, w, cx);
    }

    pub fn finish_editor(&mut self, already_in_notebook: bool, w: &mut Window, cx: &mut Cx) {
        let returning =
            !self.close_after_save && self.note_link_jump.is_none() && self.variable_jump.is_none();
        if self.live_sent.is_some() {
            self.finish_after_live = true;
            if returning {
                self.busy = Some(Effect::Save);
            }
        } else if let Some(note) = self.changed(cx) {
            self.send(
                Effect::Save,
                Job::SaveDraft(
                    note,
                    Box::new(self.draft.as_ref().unwrap().original.clone()),
                ),
                cx,
            );
        } else {
            self.draft = None;
            if !already_in_notebook {
                self.dismiss(w, cx);
            }
            self.finish_note_link_jump(w, cx);
            if let Some((id, line, column)) = self.variable_jump.take() {
                self.reveal_variable_note(&id, line, column, w, cx);
            }
        }
        if returning && self.busy == Some(Effect::Save) {
            self.returning_draft = self.draft.take();
            if !already_in_notebook {
                self.dismiss(w, cx);
            }
        } else if already_in_notebook && self.draft.is_some() {
            // A stopped worker leaves the draft in the editor for recovery.
            let message = self.message.take();
            self.dismiss(w, cx);
            self.message = message;
        }
        cx.notify();
    }

    pub fn restore_returning_draft(
        &mut self,
        draft: Draft,
        error: anyhow::Error,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.draft = Some(draft);
        self.dismiss(w, cx);
        self.refresh_variables(cx);
        self.update_conflict(cx);
        self.message = Some(format!(
            "{}: {error}",
            self.t("Nie udało się zapisać notatki", "Could not save the note")
        ));
    }

    fn toggle(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        if let Some(d) = &self.draft {
            d.body.update(cx, |ed, cx| ed.toggle_task_at(line, w, cx));
            return;
        }
        if self
            .returning_draft
            .as_ref()
            .is_some_and(|d| d.original.id == id)
        {
            return;
        }
        let Some(mut note) = self.note(id).cloned() else {
            return;
        };
        let range = line_range(&note.body, line);
        let raw = &note.body[range.clone()];
        let task = raw.trim_start_matches('\t');
        let replacement = match task.get(..5) {
            Some("- [ ]") => "x",
            Some("- [x]" | "- [X]") => " ",
            _ => return,
        };
        let mark_start = range.start + raw.len() - task.len() + 3;
        let mark = mark_start..mark_start + 1;
        let mut body = note.body.to_string();
        body.replace_range(mark, replacement);
        note.body = body.into();
        if !cx.reduce_motion() {
            self.task_pulse = Some((id.to_owned(), line, Instant::now()));
        }
        self.send(Effect::Refresh, Job::Save(note), cx);
    }

    fn rendered(
        &self,
        note: &Note,
        body: &str,
        media: &[Media],
        line_number: Option<usize>,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let lang = &self.db.settings.language;
        let mut lines = col()
            .font_family(NOTE_FONT)
            .flex_none()
            .w_full()
            .gap_1()
            .text_size(px(16.))
            .line_height(px(24.));
        let full = line_number.is_some();
        let body = if full {
            body
        } else {
            let preview = &body[..body.floor_char_boundary(4096.min(body.len()))];
            // Avoid exposing a partial encoded query at the card's text cutoff.
            if body.len() > preview.len()
                && let Some(start) = preview.rfind("@?{")
                && !preview[start..].contains('}')
            {
                &preview[..start]
            } else {
                preview
            }
        };
        let mut in_section = false;
        let mut toggle_depths = Vec::new();
        for (n, line) in body
            .lines()
            .take(if full { usize::MAX } else { 12 })
            .enumerate()
        {
            let n = line_number.unwrap_or(n);
            let parsed = parse_block_line(line);
            let parent_depth = enclosing_toggle_depth(&mut toggle_depths, &parsed);
            let (lead, pad) = scope_offsets(parsed.depth(), parent_depth, 24.);
            match parsed {
                Block::Media { id, .. } => {
                    if let Some(block) = media.iter().find(|b| b.id == id) {
                        lines = lines.child(
                            div()
                                .id(("block-line", n))
                                .ml(px(lead + if in_section { 14. } else { 0. }))
                                .when(parent_depth.is_some(), |item| {
                                    item.border_l_1().border_color(c.line)
                                })
                                .pl(px(pad))
                                .child(self.media_card(block, note, full, cx)),
                        );
                    }
                }
                Block::Text { kind, runs, .. } => {
                    let done = matches!(kind, BlockKind::Task { checked: true });
                    let heading = kind.heading_level();
                    let is_heading = heading.is_some();
                    let mut item = row()
                        .items_start()
                        .min_h(px(24.))
                        .gap_2()
                        .ml(px(lead + if in_section && !is_heading { 14. } else { 0. }))
                        .when(parent_depth.is_some(), |item| {
                            item.border_l_1().border_color(c.line)
                        })
                        .pl(px(pad))
                        .when(!full, |item| item.text_color(c.ink.opacity(0.9)));
                    match kind {
                        BlockKind::Task { checked } => {
                            let scale = self
                                .task_pulse
                                .as_ref()
                                .filter(|(id, line, _)| id == &note.id && *line == n && !full)
                                .map_or(1., |(_, _, started)| {
                                    let t = (started.elapsed().as_secs_f32() / 0.23).min(1.);
                                    if t < 0.5 {
                                        0.76 + 0.37 * ease_out_quint()(2. * t)
                                    } else {
                                        1.13 - 0.13 * ease_out_quint()(2. * t - 1.)
                                    }
                                });
                            let mark = row()
                                .size(px(18. * scale))
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { c.red } else { c.dim.opacity(0.55) })
                                .when(checked, |m| {
                                    m.bg(c.red).child(
                                        icon(I::Check).size(px(12.)).text_color(rgb(0xffffff)),
                                    )
                                });
                            if self.writable(&note.book_id) && !full {
                                let id = note.id.clone();
                                item = item.child(
                                    btn(cx, ("todo", n), mark, move |s, w, cx| {
                                        s.toggle(&id, n, w, cx)
                                    })
                                    .size(px(24.))
                                    .px_0(),
                                );
                            } else {
                                item = item.child(row().size(px(24.)).justify_center().child(mark));
                            }
                        }
                        BlockKind::Toggle { .. } => {
                            item = item.child(
                                row()
                                    .size(px(24.))
                                    .justify_center()
                                    .text_color(c.dim)
                                    .child(icon(I::ChevronDown).size(px(12.))),
                            );
                        }
                        BlockKind::Heading { .. } => {}
                        BlockKind::Bullet => {
                            item = item.child(
                                div()
                                    .w(px(20.))
                                    .text_center()
                                    .text_color(c.dim)
                                    .font_weight(FontWeight::BOLD)
                                    .child("•"),
                            );
                        }
                        BlockKind::Paragraph => {}
                    }
                    if let Some(level) = heading {
                        let size = match level {
                            1 => 21.,
                            3 => 17.,
                            _ => 19.,
                        };
                        item = item
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(size))
                            .when(n > 0, |item| item.mt_2());
                        in_section = true;
                    }
                    let annotations = self
                        .db
                        .variables
                        .get(&note.book_id)
                        .and_then(|view| view.notes.get(&note.id))
                        .and_then(|lines| lines.get(&n));
                    let has_dates = runs
                        .iter()
                        .any(|r| matches!(r, Run::Date(_) | Run::Query(_) | Run::Formula(_)));
                    let line_body: AnyElement = if has_dates || annotations.is_some() {
                        // Build flat text + date pill ranges so time expressions anywhere on this
                        // line get highlighted in the date tag's color.
                        let mut flat = String::new();
                        let mut date_ranges: Vec<Range<usize>> = Vec::new();
                        let mut run_offsets: Vec<usize> = Vec::with_capacity(runs.len());
                        for run in &runs {
                            run_offsets.push(flat.len());
                            match run {
                                Run::Text { text, .. } => flat.push_str(text),
                                Run::Query(_) | Run::Formula(_) => flat.push('\u{fffc}'),
                                Run::Link(link) => flat.push_str(&" ".repeat(link.pill().len())),
                                Run::Date(tag) => {
                                    let s = flat.len();
                                    flat.push_str(&tag.to_markdown());
                                    date_ranges.push(s..flat.len());
                                }
                            }
                        }
                        let variables = notatnik_core::variables::project_chips(
                            line,
                            &flat,
                            annotations.map_or(&[], Vec::as_slice),
                        );
                        let time_matches: Vec<Range<usize>> =
                            notatnik_core::time_nlp::extract_times_for_date_tags(
                                &flat,
                                &date_ranges,
                            )
                            .into_iter()
                            .map(|(m, _)| m.start_byte..m.end_byte)
                            .collect();

                        let mut parts = row().flex_wrap().items_center().gap_y(px(2.));
                        let mut text_chunk: Vec<Run> = Vec::new();
                        let mut chunk_start: Option<usize> = None;
                        let mut chunk_len = 0usize;
                        let flush_chunk = |parts: Div,
                                           chunk: &mut Vec<Run>,
                                           c_start: &mut Option<usize>,
                                           c_len: &mut usize|
                         -> Div {
                            if chunk.is_empty() {
                                return parts;
                            }
                            let base = c_start.take().unwrap_or(0);
                            let end = base + *c_len;
                            *c_len = 0;
                            let local_times: Vec<Range<usize>> = time_matches
                                .iter()
                                .filter(|r| r.end > base && r.start < end)
                                .map(|r| (r.start.max(base) - base)..(r.end.min(end) - base))
                                .collect();
                            let styled =
                                rich_text_from_runs_with_highlights(chunk, lang, c, &local_times);
                            chunk.clear();
                            parts.child(
                                div()
                                    .when(done, |t| t.text_color(c.dim).line_through())
                                    .child(styled),
                            )
                        };
                        for (idx, run) in runs.iter().enumerate() {
                            match run {
                                Run::Text { text, marks } => {
                                    let start = run_offsets[idx];
                                    let end = start + text.len();
                                    let mut cursor = start;
                                    for (range, chip) in variables
                                        .iter()
                                        .filter(|(range, _)| range.end > start && range.start < end)
                                    {
                                        if cursor < range.start {
                                            chunk_start.get_or_insert(cursor);
                                            chunk_len += range.start - cursor;
                                            text_chunk.push(Run::Text {
                                                text: flat[cursor..range.start].into(),
                                                marks: *marks,
                                            });
                                        }
                                        if range.start >= start {
                                            parts = flush_chunk(
                                                parts,
                                                &mut text_chunk,
                                                &mut chunk_start,
                                                &mut chunk_len,
                                            );
                                            parts =
                                                parts.child(self.variable_chip(note, n, chip, cx));
                                        }
                                        cursor = range.end;
                                    }
                                    if cursor < end {
                                        chunk_start.get_or_insert(cursor);
                                        chunk_len += end - cursor;
                                        text_chunk.push(Run::Text {
                                            text: flat[cursor..end].into(),
                                            marks: *marks,
                                        });
                                    }
                                }
                                Run::Query(q) => {
                                    parts = flush_chunk(
                                        parts,
                                        &mut text_chunk,
                                        &mut chunk_start,
                                        &mut chunk_len,
                                    );
                                    parts = parts.child(
                                        self.query_badge(q, self.saved_query_label(note, q)),
                                    );
                                }
                                Run::Formula(source) => {
                                    parts = flush_chunk(
                                        parts,
                                        &mut text_chunk,
                                        &mut chunk_start,
                                        &mut chunk_len,
                                    );
                                    parts = parts.child(crate::inline_math::formula_element(
                                        source,
                                        c.ink,
                                        px(230.),
                                        1.,
                                    ));
                                }
                                Run::Link(link) => {
                                    parts = flush_chunk(
                                        parts,
                                        &mut text_chunk,
                                        &mut chunk_start,
                                        &mut chunk_len,
                                    );
                                    parts = parts.child(div().child(rich_text_from_runs(
                                        &[Run::Link(link.clone())],
                                        lang,
                                        c,
                                    )));
                                }
                                Run::Date(tag) => {
                                    parts = flush_chunk(
                                        parts,
                                        &mut text_chunk,
                                        &mut chunk_start,
                                        &mut chunk_len,
                                    );
                                    parts = parts.child(
                                        row()
                                            .mx(px(4.))
                                            .h(px(22.))
                                            .px(px(9.))
                                            .gap(px(5.))
                                            .rounded(px(7.))
                                            .bg(c.peach)
                                            .text_color(c.red)
                                            .text_size(px(DATE_LABEL_SIZE))
                                            .font_weight(FontWeight::BOLD)
                                            .child(
                                                icon(I::Calendar).size(px(13.)).text_color(c.red),
                                            )
                                            .child(tag.short_text(lang))
                                            .when_some(tag.short_repeat_text(lang), |r, repeat| {
                                                r.child(
                                                    row()
                                                        .pl(px(4.))
                                                        .gap(px(4.))
                                                        .child(
                                                            icon(I::RefreshCw)
                                                                .size(px(11.5))
                                                                .text_color(c.red),
                                                        )
                                                        .child(repeat),
                                                )
                                            }),
                                    );
                                }
                            }
                        }
                        parts =
                            flush_chunk(parts, &mut text_chunk, &mut chunk_start, &mut chunk_len);
                        parts.flex_1().min_w_0().into_any_element()
                    } else {
                        let styled = if runs.is_empty() {
                            rich_text_from_runs(&parse_inline_runs(""), lang, c)
                        } else {
                            rich_text_from_runs(&runs, lang, c)
                        };
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(done, |t| t.text_color(c.dim).line_through())
                            .child(styled)
                            .into_any_element()
                    };
                    lines = lines.child(item.child(line_body));
                    if !full {
                        for (run, item) in runs.iter().enumerate() {
                            if let Run::Link(NoteLink::Position(link)) = item
                                && link.preview
                            {
                                lines = lines.child(self.note_preview_card(
                                    note,
                                    None,
                                    (n, run),
                                    link,
                                    cx,
                                ));
                            }
                        }
                    }
                }
            }
        }
        lines
    }

    fn note_stamp(&self, modified: i64) -> Option<String> {
        if modified <= 0 {
            return None;
        }
        let date = chrono::DateTime::from_timestamp_millis(modified)?
            .with_timezone(&Local)
            .date_naive();
        let today = Local::now().date_naive();
        Some(match (today - date).num_days() {
            0 => self.t("Dziś", "Today").into(),
            1 => self.t("Wczoraj", "Yesterday").into(),
            _ => rich_doc::DateTag {
                date: date.to_string(),
                repeat: None,
            }
            .short_text(&self.db.settings.language),
        })
    }

    fn note_menu(&self, note: &Note, index: usize, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let book = self.book(&note.book_id)?;
        if book.read_only {
            return None;
        }
        let can_move = self.selected.is_some() && self.rows.len() > 1;
        let can_protect = book.unlocked;
        let moves = [
            (
                I::ArrowUp,
                self.t("Przenieś wyżej", "Move up"),
                -1,
                index == 0,
            ),
            (
                I::ArrowDown,
                self.t("Przenieś niżej", "Move down"),
                1,
                index + 1 == self.rows.len(),
            ),
        ];
        let (lock_icon, lock_label) = if note.hidden {
            (I::LockOpen, self.t("Usuń blokadę", "Remove protection"))
        } else {
            (I::Lock, self.t("Zaszyfruj i ukryj", "Protect and hide"))
        };
        let view = cx.weak_entity();
        let id = note.id.clone();
        let dim = self.colors().dim;
        let delete_label = self.t("Usuń notatkę", "Delete note");
        Some(
            MenuButton::new(format!("note-menu-{id}"))
                .ghost()
                .with_size(px(29.))
                .icon(icon(I::Ellipsis).text_color(dim))
                .tooltip(self.t("Opcje notatki", "Note options"))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    if can_move {
                        for (icon, label, direction, disabled) in moves {
                            let (view, id) = (view.clone(), id.clone());
                            menu = menu.item(PopupMenuItem::new(label).icon(icon).disabled(disabled)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |s, cx| {
                                        if s.busy.is_none() {
                                            s.move_note(&id, direction, cx);
                                        }
                                    });
                                }));
                        }
                    }
                    if can_protect {
                        if can_move {
                            menu = menu.item(PopupMenuItem::separator());
                        }
                        let (view, id) = (view.clone(), id.clone());
                        menu = menu.item(PopupMenuItem::new(lock_label).icon(lock_icon)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |s, cx| {
                                    if s.busy.is_none() && let Some(note) = s.note(&id) {
                                        s.command(
                                            Effect::Refresh,
                                            json!({"op":"protect","id":id,"revision":note.revision,"hidden":!note.hidden}),
                                            cx,
                                        );
                                    }
                                });
                            }));
                    }
                    if can_move || can_protect {
                        menu = menu.item(PopupMenuItem::separator());
                    }
                    let (view, id) = (view.clone(), id.clone());
                    menu.item(
                        PopupMenuItem::new(delete_label)
                            .icon(I::Trash)
                            .on_click(move |_, w, cx| {
                                let _ = view.update(cx, |s, cx| {
                                    if s.busy.is_none()
                                        && let Some(note) = s.note(&id)
                                        && s.writable(&note.book_id)
                                    {
                                        let target = (id.clone(), note.revision.clone());
                                        s.show(Panel::Delete, w, cx);
                                        s.delete_target = Some(target);
                                    }
                                });
                            }),
                    )
                }),
        )
    }

    pub fn card(&self, note: &Note, index: usize, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let privacy = vault::colors(c);
        let surface = if note.hidden {
            privacy.surface
        } else {
            c.paper
        };
        let id = note.id.clone();
        let title = if note.title.is_empty() {
            self.t("Bez tytułu", "Untitled").to_owned()
        } else {
            note.title.clone()
        };
        let can_reorder =
            self.selected.is_some() && self.rows.len() > 1 && self.writable(&note.book_id);
        let transcript_open = note.media.iter().any(|block| {
            self.expanded_transcripts
                .contains(&(id.clone(), block.id.clone()))
        });
        let overflow = self.expanded.contains(&id) && !transcript_open;
        let open = {
            let id = id.clone();
            move |s: &mut Self, _: &ClickEvent, w: &mut Window, cx: &mut Cx| {
                if s.busy.is_none()
                    && let Some(note) = s.note(&id).cloned()
                {
                    s.edit(note, None, w, cx);
                }
            }
        };
        let head = row()
            .w_full()
            .gap(px(12.))
            .mb(px(12.))
            .child(
                row()
                    .id("title")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .ml(px(-32.))
                    .pl(px(32.))
                    .text_size(px(29.))
                    .line_height(px(37.))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|title| title.text_color(c.red))
                    .when(!note.emoji.is_empty(), |title| {
                        title.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .flex()
                                .justify_center()
                                .w(px(25.))
                                .text_size(px(24.))
                                .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                    d.font_family(f)
                                })
                                .child(note.emoji.clone()),
                        )
                    })
                    .child(div().min_w_0().child(title.clone()))
                    .when(can_reorder && self.busy.is_none(), |head| {
                        head.cursor(CursorStyle::OpenHand).on_drag(
                            DraggedNote {
                                id: id.clone(),
                                title,
                                colors: c,
                            },
                            |drag, _, _, cx| cx.new(|_| drag.clone()),
                        )
                    })
                    .on_click(cx.listener(open.clone())),
            )
            .when_some(
                if self.selected.is_some() {
                    self.note_stamp(note.modified)
                } else {
                    self.book(&note.book_id).map(|book| book.name.clone())
                },
                |head, stamp| {
                    head.child(self.caption(stamp).flex_none().max_w(px(125.)).truncate())
                },
            )
            .children(self.note_menu(note, index, cx));
        let view = cx.weak_entity();
        let key = id.clone();
        let preview = col()
            .relative()
            .when(!transcript_open, |preview| {
                preview.max_h(px(210.)).overflow_hidden()
            })
            .on_children_prepainted(move |bounds, w, _| {
                if transcript_open {
                    return;
                }
                let clipped = bounds.first().is_some_and(|b| b.size.height > px(210.));
                if clipped != overflow {
                    let key = key.clone();
                    let view = view.clone();
                    w.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |s, cx| {
                            if clipped {
                                s.expanded.insert(key.clone());
                            } else {
                                s.expanded.remove(&key);
                            }
                            s.invalidate_note(&key);
                            cx.notify();
                        });
                    });
                }
            })
            .id("preview")
            .cursor_pointer()
            .on_click(cx.listener(open.clone()))
            .child(self.rendered(note, &note.body, &note.media, None, cx))
            .when(overflow, |p| {
                p.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(56.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(surface.opacity(0.), 0.),
                            linear_color_stop(surface, 1.),
                        )),
                )
            });
        col()
            .id(format!("note-{id}"))
            .w_full()
            .flex_none()
            .max_w(px(NOTE_TEXT_MAX_W))
            .pt(px(if index == 0 { 25. } else { 32. }))
            .pb(px(32.))
            .when(index > 0 && !note.hidden, |card| card.border_t_1().border_color(c.line))
            .when(note.hidden, |card| {
                card.mt_3()
                    .mb_3()
                    .rounded(px(16.))
                    .border_1()
                    .border_l(px(3.))
                    .border_color(privacy.line)
                    .bg(surface)
                    .pt_4()
                    .pb_5()
                    .pl(px(37.))
                    .pr_4()
                    .child(self.privacy_badge().self_start().mb_2())
            })
            .when(can_reorder, |card| {
                let target = id.clone();
                let highlight = id.clone();
                card.drag_over::<DraggedNote>(move |style, drag, _, _| {
                    if drag.id == highlight {
                        style
                    } else {
                        style.bg(c.red.opacity(0.06))
                    }
                })
                .on_drop(cx.listener(move |s, drag: &DraggedNote, _, cx| {
                    s.swap_notes(&drag.id, &target, cx);
                }))
            })
            .child(head)
            .child(preview)
            .when_some(
                note.conflict_of.as_deref().and_then(|id| self.note(id)),
                |card, original| {
                    let comparing = self.comparing.as_ref() == Some(&note.id);
                    let key = note.id.clone();
                    let card = card.child(btn(
                        cx,
                        "compare",
                        self.t("Porównaj wersje", "Compare versions"),
                        move |s, _, _| {
                            let prior = s.comparing.take();
                            if let Some(id) = prior {
                                s.invalidate_note(&id);
                            }
                            s.comparing = (!comparing).then(|| key.clone());
                            s.invalidate_note(&key);
                        },
                    ));
                    if !comparing {
                        return card;
                    }
                    let mut actions = row().gap_2();
                    if self.writable(&note.book_id) {
                        for (keep, label) in [
                            (true, self.t("Zachowaj tę wersję", "Keep this version")),
                            (false, self.t("Zachowaj oryginał", "Keep original")),
                        ] {
                            let command = json!({"op":"resolveConflict","id":note.id,"revision":note.revision,
                                "originalRevision":original.revision,"keepVariant":keep});
                            actions = actions.child(btn(cx, label, label, move |s, _, cx| {
                                s.command(Effect::Refresh, command.clone(), cx)
                            }));
                        }
                    }
                    let mut versions = col().gap_3().p_3().rounded_lg().bg(c.wash);
                    for (label, version) in [
                        (self.t("Oryginał", "Original"), original),
                        (self.t("Równoległa edycja", "Concurrent edit"), note),
                    ] {
                        versions = versions
                            .child(self.caption(label).font_weight(FontWeight::SEMIBOLD))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} {}", version.emoji, version.title)),
                            )
                            .child(self.rendered(version, &version.body, &version.media, Some(0), cx));
                    }
                    card.child(versions).child(actions)
                },
            )
            .child(
                row()
                    .id("open-note")
                    .self_start()
                    .mt(px(12.))
                    .gap(px(5.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.dim)
                    .cursor_pointer()
                    .hover(|link| link.text_color(c.red))
                    .child(if overflow {
                        self.t("Pokaż więcej", "Show more")
                    } else {
                        self.t("Otwórz notatkę", "Open note")
                    })
                    .child(icon(I::ChevronRight).size(px(13.)))
                    .on_click(cx.listener(open)),
            )
    }

    fn mic_toolbar_control(&self, cx: &Cx) -> AnyElement {
        let c = self.colors();

        match self.mic_mode {
            MicUiMode::Idle => tip_btn_plain(
                cx,
                "audio",
                ui::icon(I::Mic),
                self.t("Głosówka", "Voice note"),
                |s, _, _| {
                    s.mic_mode = MicUiMode::Picker;
                },
            )
            .size(px(32.))
            .px_0()
            .rounded(px(9.))
            .hover(|b| b.bg(c.wash).text_color(c.ink))
            .into_any_element(),

            MicUiMode::Picker => row()
                .h(px(34.))
                .px(px(4.))
                .gap(px(3.))
                .rounded_full()
                .bg(c.wash)
                .border_1()
                .border_color(c.line)
                .shadow_sm()
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-voice",
                        row()
                            .gap(px(5.))
                            .child(icon(I::AudioLines).size(px(15.)).text_color(c.red))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .child(self.t("Głosówka", "Voice")),
                            ),
                        self.t("Nagraj głosówkę do notatki", "Record a voice note"),
                        |s, _, _| {
                            s.mic_mode = MicUiMode::Recording;
                            s.sound(audio::Action::Record);
                        },
                    )
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(c.paper)
                    .shadow_xs(),
                )
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-file",
                        icon(I::Paperclip).size(px(14.)),
                        self.t("Dodaj plik audio", "Attach audio file"),
                        |s, w, cx| {
                            s.mic_mode = MicUiMode::Idle;
                            s.pick_file(Effect::Attach, w, cx);
                        },
                    )
                    .size(px(26.))
                    .px_0()
                    .rounded_full()
                    .text_color(c.dim),
                )
                .child(
                    tip_btn(
                        cx,
                        "mic-pick-close",
                        icon(I::X).size(px(14.)),
                        self.t("Zamknij", "Close"),
                        |s, _, _| s.mic_mode = MicUiMode::Idle,
                    )
                    .size(px(26.))
                    .px_0()
                    .rounded_full()
                    .text_color(c.dim),
                )
                .into_any_element(),

            MicUiMode::Recording => {
                let accent = c.red;
                let surface = c.peach;
                let secs = self.player.position as u32;
                let mut eq = row().h(px(20.)).gap(px(2.)).items_center();
                let bar_count = 14usize;
                let bars = &self.player.live_bars;
                let start = bars.len().saturating_sub(bar_count);
                for i in 0..bar_count {
                    let level = bars.get(start + i).copied().unwrap_or(0.08);
                    let h = if self.player.paused {
                        3.5
                    } else {
                        3.5 + level.clamp(0.0, 1.0) * 14.5
                    };
                    eq = eq.child(
                        div()
                            .w(px(2.5))
                            .h(px(h))
                            .rounded_full()
                            .bg(accent.opacity(if self.player.paused { 0.35 } else { 0.85 })),
                    );
                }

                let mut capsule = row()
                    .h(px(34.))
                    .px(px(6.))
                    .gap(px(6.))
                    .rounded_full()
                    .bg(surface)
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .shadow_sm()
                    .child(
                        div()
                            .ml(px(3.))
                            .size(px(8.))
                            .rounded_full()
                            .bg(if self.player.paused { c.dim } else { accent }),
                    )
                    .child(eq)
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .child(transcript::format_duration(secs)),
                    );

                if secs >= 180 {
                    let (_, kbps) = audio::speech_profile_for_duration(u64::from(secs));
                    capsule = capsule.child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(c.paper.opacity(0.75))
                            .text_size(px(10.5))
                            .text_color(c.dim)
                            .child(format!("{kbps}k")),
                    );
                }

                capsule
                    .child(
                        tip_btn(
                            cx,
                            "mic-pause",
                            icon(if self.player.paused {
                                I::Play
                            } else {
                                I::Pause
                            })
                            .size(px(14.)),
                            if self.player.paused {
                                self.t("Wznów nagrywanie", "Resume recording")
                            } else {
                                self.t("Wstrzymaj nagrywanie", "Pause recording")
                            },
                            |s, _, _| s.sound(audio::Action::PauseRecording),
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .bg(c.paper.opacity(0.8))
                        .text_color(c.ink),
                    )
                    .child(
                        tip_btn(
                            cx,
                            "mic-cancel",
                            icon(I::Trash).size(px(14.)),
                            self.t("Odrzuć nagranie", "Discard recording"),
                            |s, _, _| {
                                s.sound(audio::Action::Stop);
                                s.mic_mode = MicUiMode::Idle;
                            },
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .text_color(c.dim),
                    )
                    .child(
                        tip_btn(
                            cx,
                            "mic-finish",
                            icon(I::Check).size(px(15.)).text_color(rgb(0xffffff)),
                            self.t("Zakończ i wstaw głosówkę", "Finish and insert voice note"),
                            |s, _, _| s.sound(audio::Action::Finish),
                        )
                        .size(px(26.))
                        .px_0()
                        .rounded_full()
                        .bg(accent),
                    )
                    .into_any_element()
            }
        }
    }

    fn toolbar(&self, draft: &Draft, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let editor = draft.body.read(cx);
        let marks = editor.active_marks();
        let block_kind = editor.active_block_kind();
        let has_date = editor.date_at_cursor().is_some();

        let mut bar = row()
            .id("floating-toolbar")
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(18.))
            .bg(c.paper)
            .border_1()
            .border_color(c.line)
            .shadow_lg()
            .text_color(c.dim)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        for (id, icon_name, tip, mark, active) in [
            (
                "fmt-bold",
                I::Bold,
                self.t("Pogrubienie (Ctrl+B)", "Bold (Ctrl+B)"),
                Mark::Bold,
                marks.bold,
            ),
            (
                "fmt-italic",
                I::Italic,
                self.t("Kursywa (Ctrl+I)", "Italic (Ctrl+I)"),
                Mark::Italic,
                marks.italic,
            ),
            (
                "fmt-strike",
                I::Strikethrough,
                self.t(
                    "Przekreślenie (Ctrl+Shift+X)",
                    "Strikethrough (Ctrl+Shift+X)",
                ),
                Mark::Strike,
                marks.strike,
            ),
        ] {
            bar = bar.child(
                tip_btn_plain(cx, id, ui::icon(icon_name), tip, move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body.update(cx, |ed, cx| ed.toggle_mark(mark, w, cx));
                    }
                })
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .when(active, |b| {
                    b.bg(c.peach).text_color(c.red).hover(|s| s.opacity(0.82))
                })
                .when(!active, |b| b.hover(|s| s.bg(c.wash).text_color(c.ink))),
            );
        }

        bar = bar.child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line));

        for (id, icon_name, tip, target, active) in [
            (
                "fmt-heading",
                I::Heading2,
                self.t("Nagłówek 2", "Heading 2"),
                BlockKind::Heading { level: 2 },
                block_kind == Some(BlockKind::Heading { level: 2 }),
            ),
            (
                "fmt-heading-3",
                I::Heading2,
                self.t("Nagłówek 3", "Heading 3"),
                BlockKind::Heading { level: 3 },
                block_kind == Some(BlockKind::Heading { level: 3 }),
            ),
            (
                "fmt-bullet",
                I::List,
                self.t("Lista punktowana", "Bullet list"),
                BlockKind::Bullet,
                block_kind == Some(BlockKind::Bullet),
            ),
            (
                "fmt-task",
                I::ListChecks,
                self.t("Lista zadań", "Checklist"),
                BlockKind::Task { checked: false },
                matches!(block_kind, Some(BlockKind::Task { .. })),
            ),
        ] {
            let glyph = if matches!(target, BlockKind::Heading { .. }) {
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if id == "fmt-heading-3" { "H3" } else { "H2" })
            } else {
                div().child(ui::icon(icon_name))
            };
            bar = bar.child(
                tip_btn_plain(cx, id, glyph, tip, move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body
                            .update(cx, |ed, cx| ed.toggle_block_kind(target, w, cx));
                    }
                })
                .size(px(34.))
                .px_0()
                .rounded(px(11.))
                .when(active, |b| {
                    b.bg(c.peach).text_color(c.red).hover(|s| s.opacity(0.82))
                })
                .when(!active, |b| b.hover(|s| s.bg(c.wash).text_color(c.ink))),
            );
        }

        bar.child(
            tip_btn_plain(
                cx,
                "fmt-toggle",
                icon(I::ChevronRight).size(px(15.)),
                self.t(
                    "Zmień typ na zwijany lub zwykły",
                    "Convert between toggle and regular block",
                ),
                |s, w, cx| {
                    if let Some(draft) = s.draft.as_ref() {
                        draft
                            .body
                            .update(cx, |editor, cx| editor.toggle_disclosure_style(w, cx));
                    }
                },
            )
            .size(px(34.))
            .px_0()
            .rounded(px(11.))
            .hover(|button| button.bg(c.wash))
            .when(
                matches!(block_kind, Some(BlockKind::Toggle { .. })),
                |button| button.bg(c.peach).text_color(c.red),
            ),
        )
        .child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line))
        .child(
            tip_btn_plain(
                cx,
                "insert-link",
                ui::icon(I::Link2),
                self.t("Wstaw link (Ctrl+Shift+K)", "Insert link (Ctrl+Shift+K)"),
                |s, w, cx| s.open_link_search(w, cx),
            )
            .size(px(34.))
            .px_0()
            .rounded(px(11.))
            .hover(|b| b.bg(c.wash)),
        )
        .child(
            div()
                .relative()
                .child(
                    tip_btn_plain(
                        cx,
                        "insert-menu",
                        ui::icon(I::Plus),
                        self.t("Wstaw", "Insert"),
                        |s, _, cx| {
                            s.insert_open = !s.insert_open;
                            cx.notify();
                        },
                    )
                    .size(px(34.))
                    .px_0()
                    .rounded(px(11.))
                    .hover(|b| b.bg(c.wash))
                    .when(self.insert_open || has_date, |b| {
                        b.bg(c.peach).text_color(c.red)
                    }),
                )
                .when(self.insert_open, |anchor| {
                    anchor.child(self.insert_menu(cx))
                }),
        )
        .child(div().mx(px(4.)).h(px(18.)).w(px(1.)).bg(c.line))
        .child(self.mic_toolbar_control(cx))
        .child(
            tip_btn_plain(
                cx,
                "toolbar-done",
                ui::icon(I::Check),
                self.t("Ukryj pasek narzędzi", "Hide toolbar"),
                |s, w, cx| {
                    s.focus.focus(w, cx);
                },
            )
            .size(px(34.))
            .px_0()
            .rounded(px(11.))
            .text_color(c.red)
            .hover(|b| b.bg(c.peach)),
        )
    }

    fn insert_menu(&self, cx: &Cx) -> impl IntoElement {
        let c = self.colors();
        let mut menu = col()
            .id("insert-options")
            .w(px(189.))
            .p(px(5.))
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .shadow_lg()
            .occlude();
        menu = menu.child(
            btn_plain(
                cx,
                "insert-variable",
                row()
                    .gap_2()
                    .child(icon(I::Brain).size(px(17.)))
                    .child(self.t("Zmienna", "Variable")),
                |s, w, cx| {
                    s.insert_open = false;
                    s.open_variable_picker(w, cx);
                },
            )
            .h(px(36.))
            .justify_start()
            .rounded(px(9.))
            .bg(c.peach)
            .text_color(c.red)
            .hover(|r| r.opacity(0.82)),
        );
        for (index, (icon, label)) in [
            (I::Image, self.t("Zdjęcia", "Photos")),
            (I::CalendarDays, self.t("Data", "Date")),
            (I::PenTool, "Canvas"),
            (I::Columns3, "Kanban"),
            (I::Table, self.t("Tabela", "Table")),
            (I::Hash, self.t("Dane z tabeli", "Table data")),
            (I::Layers, self.t("Fiszki", "Flashcards")),
            (I::ListChecks, self.t("Rutyna", "Routine")),
            (I::ListChecks, self.t("Formularz", "Form")),
            (I::FileText, "PDF"),
            (I::Inbox, "Stash"),
            (I::Sigma, self.t("Wzór", "Formula")),
        ]
        .into_iter()
        .enumerate()
        {
            menu = menu.child(
                btn_plain(
                    cx,
                    ("insert-option", index),
                    row()
                        .gap_2()
                        .child(ui::icon(icon).size(px(17.)).text_color(c.dim))
                        .child(label),
                    move |s, w, cx| {
                        s.insert_open = false;
                        match index {
                            0 => s.media_editor(None, true, w, cx),
                            1 => s.open_date(None, w, cx),
                            2 => s.open_sheet(None, w, cx),
                            3 => s.new_board(w, cx),
                            4 => s.new_table(w, cx),
                            5 => s.open_query(None, w, cx),
                            6 => s.new_flashcards(w, cx),
                            7 => s.edit_draft_routine(None, w, cx),
                            8 => s.new_form(w, cx),
                            10 => s.new_stash(w, cx),
                            11 => s.open_formula(None, w, cx),
                            _ => s.pick_file(Effect::AttachPdf, w, cx),
                        }
                        cx.notify();
                    },
                )
                .h(px(35.))
                .justify_start()
                .rounded(px(9.))
                .hover(|r| r.bg(c.wash)),
            );
        }
        div()
            .absolute()
            .bottom(px(43.))
            .right_0()
            .child(motion::appear(menu, "insert-menu-entrance", 6.))
    }

    fn move_widget_before(&mut self, id: &str, index: usize, window: &mut Window, cx: &mut Cx) {
        let Some(body) = self.draft.as_ref().map(|draft| draft.body.clone()) else {
            return;
        };
        body.update(cx, |editor, cx| {
            editor.move_media_before(id, index, window, cx);
        });
    }

    fn swap_widgets(&mut self, id: &str, other: &str, window: &mut Window, cx: &mut Cx) {
        let Some(body) = self.draft.as_ref().map(|draft| draft.body.clone()) else {
            return;
        };
        body.update(cx, |editor, cx| {
            editor.swap_media(id, other, window, cx);
        });
    }

    pub fn editor(&self, draft: &Draft, w: &mut Window, cx: &mut Cx) -> Div {
        let c = self.colors();
        let note = &draft.original;
        let name = self
            .book(&note.book_id)
            .map_or("", |b| b.name.as_str())
            .to_owned();
        let back_label = if name.is_empty() {
            self.t("Wróć", "Back").to_owned()
        } else {
            name
        };
        let frozen = draft.read_only || self.busy == Some(Effect::Save);
        let has_changes = Self::draft_has_changes(draft, cx);

        let status_label =
            if !note.id.is_empty() && self.book(&note.book_id).is_some_and(|b| b.connected) {
                Some(self.t("Autozapis", "Autosave"))
            } else if !note.id.is_empty() && !has_changes {
                Some(self.t("Zapisano", "Saved"))
            } else {
                None
            };

        let mut head = topbar()
            .gap_2()
            .child(
                btn_plain(
                    cx,
                    "back",
                    row()
                        .gap(px(5.))
                        .child(icon(I::ChevronLeft).size(px(18.)))
                        .child(div().max_w(px(260.)).truncate().child(back_label)),
                    |s, w, cx| s.finish(w, cx),
                )
                .px(px(6.))
                .text_size(px(15.))
                .text_color(c.dim)
                .hover(|b| b.text_color(c.ink)),
            )
            .when(note.hidden, |r| r.child(self.privacy_badge()))
            .child(space())
            .when_some(status_label, |r, text| {
                r.child(
                    div()
                        .text_size(px(12.))
                        .text_color(c.dim)
                        .mr_1()
                        .child(text),
                )
            });

        if !frozen && has_changes {
            head = head.child(
                tip_btn_plain(
                    cx,
                    "discard",
                    icon(I::Undo2).size(px(16.)),
                    self.t("Odrzuć zmiany", "Discard changes"),
                    |s, w, cx| s.show(Panel::Discard, w, cx),
                )
                .size(px(30.))
                .px_0()
                .text_color(c.dim)
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            );
        }
        head = head
            .child(
                tip_btn_plain(
                    cx,
                    "present-note",
                    icon(I::MonitorPlay).size(px(17.)),
                    self.t("Uruchom prezentację", "Start presentation"),
                    |s, w, cx| s.open_presentation(w, cx),
                )
                .size(px(32.))
                .px_0()
                .text_color(c.dim)
                .hover(|b| b.bg(c.wash).text_color(c.ink)),
            )
            .child(
                btn_plain(cx, "finish", self.t("Gotowe", "Done"), |s, w, cx| {
                    s.finish(w, cx)
                })
                .px(px(8.))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.red)
                .hover(|b| b.opacity(0.75)),
            );

        let mut content = col().flex_1().min_h_0().w_full().gap_3();

        let conflict = draft
            .conflict_since
            .is_some_and(|since| since.elapsed() >= CONFLICT_DELAY)
            .then(|| {
                row()
                    .gap_2()
                    .rounded_full()
                    .border_1()
                    .border_color(c.line)
                    .shadow_md()
                    .bg(c.peach)
                    .pl_3()
                    .pr_2()
                    .py_1()
                    .min_h(px(36.))
                    .text_size(px(13.))
                    .text_color(c.red)
                    .child(icon(I::TriangleAlert).size(px(15.)).flex_none())
                    .child(self.t(
                        "Notatka zmieniła się na innym urządzeniu",
                        "Note changed on another device",
                    ))
                    .when(!note.hidden && !draft.read_only, |pill| {
                        pill.child(
                            btn(
                                cx,
                                "copy-draft",
                                self.t("Zapisz kopię", "Save a copy"),
                                |s, _, cx| {
                                    let mut copy = s.changed(cx).unwrap_or_else(|| {
                                        s.draft.as_ref().unwrap().original.clone()
                                    });
                                    copy.id.clear();
                                    copy.revision.clear();
                                    s.send(Effect::Save, Job::Save(copy), cx);
                                },
                            )
                            .rounded_full()
                            .bg(c.paper),
                        )
                    })
            });

        let mut title_row = row()
            .w_full()
            .max_w(px(NOTE_TEXT_MAX_W))
            .mx_auto()
            .gap_2()
            .mb_3()
            .items_center();
        if !frozen || !draft.emoji.is_empty() {
            let picker_open = self.emoji_picker.open;
            let bounds_cell = self.emoji_picker.trigger_bounds.clone();
            let trigger_content = if draft.emoji.is_empty() {
                icon(I::FaceSlightlySmilingPlus)
                    .size(px(21.))
                    .text_color(if picker_open { c.ink } else { c.dim })
                    .into_any_element()
            } else {
                div()
                    .text_size(px(28.))
                    .line_height(px(32.))
                    .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                        d.font_family(f)
                    })
                    .child(draft.emoji.clone())
                    .into_any_element()
            };
            let trigger = div()
                .id("note-emoji-trigger")
                .flex()
                .items_center()
                .justify_center()
                .w(px(44.))
                .h(px(44.))
                .rounded(px(10.))
                .when(!frozen, |d| {
                    d.cursor_pointer()
                        .when(picker_open, |d| d.bg(c.wash))
                        .when(!picker_open, |d| d.hover(|s| s.bg(c.wash)))
                        .on_click(cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.last_input = Instant::now();
                            s.toggle_emoji_picker(w, cx);
                            cx.notify();
                        }))
                })
                .child(trigger_content);
            title_row = title_row.child(
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(&b) = bounds.first() {
                            bounds_cell.set(Some(b));
                        }
                    })
                    .child(trigger),
            );
        }
        title_row = title_row.child(
            div().flex_1().min_w_0().child(
                Input::new(&draft.title)
                    .appearance(false)
                    .readonly(frozen)
                    .h(px(44.))
                    .px_0()
                    .py_0()
                    .text_size(px(28.))
                    .line_height(px(38.))
                    .font_weight(FontWeight::BOLD),
            ),
        );

        let board_scrolls: HashMap<_, _> = draft
            .media
            .iter()
            .filter(|media| media.kind == "kanban")
            .map(|media| {
                let scroll =
                    w.use_keyed_state(format!("kanban-scroll-{}", media.id), cx, |_, _| {
                        ScrollHandle::new()
                    });
                (media.id.as_str(), scroll.read(cx).clone())
            })
            .collect();
        let table_views: HashMap<_, _> = draft
            .media
            .iter()
            .filter(|media| media.kind == "table")
            .map(|media| {
                let view = w.use_keyed_state(format!("table-view-{}", media.id), cx, |_, cx| {
                    crate::note_table::ViewState::new(cx)
                });
                (media.id.as_str(), view)
            })
            .collect();
        let flashcard_views: HashMap<_, _> = draft
            .media
            .iter()
            .filter(|media| media.kind == "flashcards")
            .map(|media| {
                let view =
                    w.use_keyed_state(format!("flashcards-view-{}", media.id), cx, |_, _| {
                        crate::flashcards::Review::default()
                    });
                (media.id.as_str(), view)
            })
            .collect();
        let body_entity = draft.body.clone();
        let body_state = body_entity.read(cx);
        let hidden = hidden_blocks(&body_state.doc.blocks);
        let mut social_previews = Vec::new();
        let mut web_previews = Vec::new();
        let mut feed_previews = Vec::new();
        let mut preview_cards = HashMap::<usize, Vec<AnyElement>>::new();
        for (block, item) in body_state.doc.blocks.iter().enumerate() {
            if hidden[block].is_some() {
                continue;
            }
            let runs = match item {
                Block::Text { runs, .. } => runs.as_slice(),
                Block::Media { .. } => &[],
            };
            for (run, item) in runs.iter().enumerate() {
                let Run::Link(link) = item else {
                    continue;
                };
                if body_state.link_is_compact(block, run, link) {
                    continue;
                }
                match link {
                    NoteLink::Position(link) => {
                        let card =
                            self.note_preview_card(note, Some(draft), (block, run), link, cx);
                        preview_cards
                            .entry(block)
                            .or_default()
                            .push(card.into_any_element());
                    }
                    NoteLink::Web { url, .. } => {
                        if let Some(source) = PreviewSource::for_url(url) {
                            social_previews.push(((block, run), link.clone(), source));
                        } else {
                            web_previews.push(((block, run), link.clone(), url.to_string()));
                        }
                    }
                    NoteLink::Feed { url, .. } => {
                        feed_previews.push(((block, run), link.clone(), url.to_string()));
                    }
                    _ => {}
                }
            }
        }
        for (position, link, source) in social_previews {
            let card = self.social_preview_card(
                &body_entity,
                position,
                &link,
                source,
                self.busy != Some(Effect::Save),
                w,
                cx,
            );
            preview_cards
                .entry(position.0)
                .or_default()
                .push(card.into_any_element());
        }
        for (position, link, url) in web_previews {
            if let Some(card) = self.web_article_card(
                &body_entity,
                position,
                &link,
                &url,
                self.busy != Some(Effect::Save),
                cx,
            ) {
                preview_cards
                    .entry(position.0)
                    .or_default()
                    .push(card.into_any_element());
            }
        }
        for (position, link, url) in feed_previews {
            let card = self.feed_widget(
                &body_entity,
                position,
                &link,
                &url,
                self.busy != Some(Effect::Save),
                w,
                cx,
            );
            preview_cards
                .entry(position.0)
                .or_default()
                .push(card.into_any_element());
        }
        let visible_media = body_entity
            .read(cx)
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| {
                if let Block::Media { id, .. } = block
                    && hidden[index].is_none()
                {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect::<HashSet<_>>();
        let mut data_widgets = HashMap::new();
        for media in draft
            .media
            .iter()
            .filter(|media| visible_media.contains(&media.id))
        {
            let widget = if let Some(view) = table_views.get(media.id.as_str()) {
                self.table_widget(media, frozen, view, false, w, cx)
            } else if media.kind == "form" {
                self.note_form_widget(media, frozen, w, cx)
            } else if media.kind == "stash" {
                self.stash_widget(draft, media, frozen, w, cx)
            } else {
                continue;
            };
            data_widgets.insert(media.id.as_str(), widget);
        }
        let body_state = body_entity.read(cx);
        let focus_handle = body_state.focus_handle.clone();
        let scroll_handle = body_state.scroll_handle.clone();
        let blocks = &body_state.doc.blocks;
        let selection = body_state.doc.selection;

        let is_single_empty = blocks.len() == 1
            && matches!(&blocks[0], Block::Text { kind: BlockKind::Paragraph, runs, .. } if runs.is_empty());

        let first_text_idx = blocks
            .iter()
            .position(|b| matches!(b, Block::Text { .. }))
            .unwrap_or(0);
        let input_handler_idx =
            if matches!(blocks.get(selection.head.block), Some(Block::Text { .. })) {
                selection.head.block
            } else {
                first_text_idx
            };

        let mut media_by_id = HashMap::with_capacity(draft.media.len());
        for media in &draft.media {
            media_by_id.entry(media.id.as_str()).or_insert(media);
        }
        let date = chrono::Local::now().date_naive();
        let parents = toggle_parents(blocks);
        let mut doc_rows = col().w_full().gap(px(4.));
        let mut in_section = false;
        for (idx, block) in blocks.iter().enumerate() {
            if hidden[idx].is_some() {
                continue;
            }
            let parent_depth = parents[idx].map(|parent| blocks[parent].depth());
            let (lead, pad) = scope_offsets(block.depth(), parent_depth, 26.);
            match block {
                Block::Media { id, .. } => {
                    if let Some(&media) = media_by_id.get(id.as_str()) {
                        let inline_image = crate::media::is_inline_image(media);
                        let selected = selection.head.block == idx;
                        let media_id = id.clone();
                        let swap_id = media_id.clone();
                        let drag_title = widget_title(self, media);
                        let move_tip = self.t("Przenieś widget", "Move widget");
                        let is_wide = parent_depth.is_none()
                            && matches!(media.kind.as_str(), "kanban" | "table" | "form" | "stash");
                        let container_max_w = if is_wide {
                            NOTE_WIDE_MAX_W
                        } else {
                            NOTE_TEXT_MAX_W
                        };
                        let media_lead = if is_wide {
                            0.
                        } else {
                            lead + if in_section { 14. } else { 0. }
                        };
                        let media_pad = if is_wide { 0. } else { pad };
                        let has_grip = !frozen && !inline_image;
                        let media_item = div()
                            .ml(px(media_lead))
                            .when(parent_depth.is_some(), |item| {
                                item.border_l_1().border_color(c.line)
                            })
                            .pl(px(media_pad))
                            .when(
                                selected
                                    && matches!(
                                        media.kind.as_str(),
                                        "kanban" | "table" | "flashcards" | "form" | "stash"
                                    ),
                                |d| {
                                    let body = body_entity.clone();
                                    d.on_children_prepainted(move |bounds, w, cx| {
                                        if let Some(bounds) = bounds.first().copied() {
                                            body.update(cx, |ed, _| {
                                                ed.ensure_media_in_view(idx, bounds, w);
                                            });
                                        }
                                    })
                                },
                            )
                            .id(("editor-media", idx))
                            .when(!frozen && inline_image, |item| {
                                item.on_drag(
                                    DraggedWidget {
                                        id: id.clone(),
                                        title: drag_title.clone(),
                                        colors: c,
                                    },
                                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                                )
                            })
                            .when(!frozen, |item| {
                                item.drag_over::<DraggedWidget>(move |style, drag, _, _| {
                                    if drag.id == swap_id {
                                        style
                                    } else {
                                        style.bg(c.red.opacity(0.08))
                                    }
                                })
                                .on_drop(cx.listener(
                                    move |s, drag: &DraggedWidget, window, cx| {
                                        cx.stop_propagation();
                                        if drag.id != media_id {
                                            s.swap_widgets(&drag.id, &media_id, window, cx);
                                        }
                                    },
                                ))
                            })
                            .my_2()
                            .rounded_lg()
                            .cursor_default()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .when(selected && !inline_image, |d| {
                                d.border_2().border_color(c.red)
                            })
                            .child(
                                row()
                                    .w_full()
                                    .items_start()
                                    .gap_1()
                                    .when(!frozen && !inline_image, |row| {
                                        let dragged = DraggedWidget {
                                            id: id.clone(),
                                            title: drag_title.clone(),
                                            colors: c,
                                        };
                                        row.child(
                                            div()
                                                .id(("widget-grip", idx))
                                                .flex_none()
                                                .mt(px(8.))
                                                .w(px(22.))
                                                .h(px(28.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded_md()
                                                .cursor(CursorStyle::OpenHand)
                                                .text_color(c.dim)
                                                .hover(|grip| grip.bg(c.wash).text_color(c.ink))
                                                .tooltip(move |w, cx| {
                                                    gpui_component::tooltip::Tooltip::new(move_tip)
                                                        .build(w, cx)
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_drag(dragged, |drag, _, _, cx| {
                                                    cx.new(|_| drag.clone())
                                                })
                                                .child(icon(I::GripVertical).size(px(14.))),
                                        )
                                    })
                                    .child(div().flex_1().min_w_0().child(
                                        if let Some(scroll) = board_scrolls.get(media.id.as_str()) {
                                            self.board_widget(
                                                draft,
                                                media,
                                                scroll,
                                                container_max_w,
                                                media_lead + media_pad,
                                                has_grip,
                                                w,
                                                cx,
                                            )
                                        } else if let Some(widget) =
                                            data_widgets.remove(media.id.as_str())
                                        {
                                            widget
                                        } else if let Some(view) =
                                            flashcard_views.get(media.id.as_str())
                                        {
                                            self.flashcard_widget(media, frozen, view, cx)
                                        } else if media.kind == "routine" {
                                            self.note_routine_widget(media, note, true, cx)
                                        } else {
                                            self.media_card(media, note, true, cx)
                                        },
                                    )),
                            );
                        doc_rows = doc_rows.child(
                            div()
                                .w_full()
                                .max_w(px(container_max_w))
                                .mx_auto()
                                .child(media_item),
                        );
                    }
                }
                Block::Text { kind, .. } => {
                    let is_heading = kind.heading_level().is_some();
                    let mut block_row = row()
                        .id(("editor-block", idx))
                        .items_start()
                        .gap_2()
                        .when(!frozen, |row| {
                            let insert_at = idx;
                            row.drag_over::<DraggedWidget>(move |style, _, _, _| {
                                style.border_t_2().border_color(c.red)
                            })
                            .on_drop(cx.listener(
                                move |s, drag: &DraggedWidget, window, cx| {
                                    cx.stop_propagation();
                                    s.move_widget_before(&drag.id, insert_at, window, cx);
                                },
                            ))
                        })
                        .when(is_heading && idx > 0, |r| r.mt_4())
                        .ml(px(lead + if in_section && !is_heading { 14. } else { 0. }))
                        .when(parent_depth.is_some(), |row| {
                            row.border_l_1().border_color(c.line)
                        })
                        .pl(px(pad));
                    in_section |= is_heading;

                    match *kind {
                        BlockKind::Task { checked } => {
                            let mark = row()
                                .size(px(19.))
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { c.red } else { c.dim })
                                .when(checked, |m| {
                                    m.bg(c.red).child(
                                        icon(I::Check).size(px(12.)).text_color(rgb(0xffffff)),
                                    )
                                });
                            if !frozen {
                                block_row = block_row.child(
                                    div()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .child(
                                            btn(cx, ("ed-todo", idx), mark, move |s, w, cx| {
                                                if let Some(d) = s.draft.as_ref() {
                                                    d.body.update(cx, |ed, cx| {
                                                        ed.toggle_task_at(idx, w, cx);
                                                    });
                                                }
                                            })
                                            .size(px(26.))
                                            .px_0(),
                                        ),
                                );
                            } else {
                                block_row = block_row
                                    .child(row().size(px(26.)).justify_center().child(mark));
                            }
                        }
                        BlockKind::Bullet => {
                            block_row = block_row.child(
                                div()
                                    .w(px(22.))
                                    .h(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(c.dim)
                                    .child("•"),
                            );
                        }
                        BlockKind::Toggle { collapsed, .. } => {
                            block_row = block_row.gap(px(3.));
                            let arrow = if collapsed {
                                I::ChevronRight
                            } else {
                                I::ChevronDown
                            };
                            block_row = block_row.child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        tip_btn_plain(
                                            cx,
                                            ("toggle-block", idx),
                                            icon(arrow).size(px(13.)),
                                            if collapsed {
                                                self.t("Rozwiń blok", "Expand block")
                                            } else {
                                                self.t("Zwiń blok", "Collapse block")
                                            },
                                            move |s, _, cx| {
                                                if let Some(draft) = &s.draft {
                                                    draft.body.update(cx, |editor, cx| {
                                                        editor.toggle_disclosure(idx, cx)
                                                    });
                                                }
                                            },
                                        )
                                        .w(px(23.))
                                        .h(px(if is_heading { 29. } else { 26. }))
                                        .px_0()
                                        .text_color(c.dim)
                                        .hover(|button| button.bg(c.wash).text_color(c.ink)),
                                    ),
                            );
                        }
                        BlockKind::Heading { .. } | BlockKind::Paragraph => {}
                    }

                    let content = col().flex_1().min_w_0().child(RichTextBlockElement::new(
                        body_entity.clone(),
                        idx,
                        c,
                        is_single_empty && idx == 0,
                        idx == input_handler_idx,
                        date,
                    ));
                    doc_rows =
                        doc_rows.child(div().w_full().max_w(px(NOTE_TEXT_MAX_W)).mx_auto().child(
                            block_row.child(
                                content.children(preview_cards.remove(&idx).unwrap_or_default()),
                            ),
                        ));
                }
            }
        }

        if !frozen {
            doc_rows = doc_rows.child(
                div()
                    .id("widget-drop-end")
                    .w_full()
                    .max_w(px(NOTE_TEXT_MAX_W))
                    .mx_auto()
                    .h(px(22.))
                    .drag_over::<DraggedWidget>(move |style, _, _, _| {
                        style.border_t_2().border_color(c.red)
                    })
                    .on_drop(cx.listener(|s, drag: &DraggedWidget, window, cx| {
                        cx.stop_propagation();
                        s.move_widget_before(&drag.id, usize::MAX, window, cx);
                    })),
            );
        }
        let body_down = body_entity.clone();
        let body_right = body_entity.clone();
        let body_move = body_entity.clone();
        let body_up = body_entity.clone();
        let body_key = body_entity.clone();

        let editor_canvas = div()
            .id("rich-editor-canvas")
            .track_focus(&focus_handle)
            .w_full()
            .min_h(px(340.))
            .pb(px(180.))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, event: &MouseDownEvent, w, cx| {
                    if !s.input_blocked() && s.card_date_target().is_none() {
                        body_right.update(cx, |ed, cx| ed.handle_mouse_down(event, w, cx));
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, event: &MouseDownEvent, w, cx| {
                    if s.input_blocked() || s.card_date_target().is_some() {
                        return;
                    }
                    s.last_input = Instant::now();
                    body_down.update(cx, |ed, cx| ed.handle_mouse_down(event, w, cx));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, event: &MouseMoveEvent, w, cx| {
                body_move.update(cx, |ed, cx| ed.handle_mouse_move(event, w, cx));
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseUpEvent, _, cx| {
                    body_up.update(cx, |ed, cx| ed.handle_mouse_up(event, cx));
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                if s.input_blocked() || !body_key.read(cx).focus_handle.is_focused(w) {
                    return;
                }
                s.last_input = Instant::now();
                let handled = body_key.update(cx, |ed, cx| ed.handle_key_down(event, w, cx));
                if handled {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(doc_rows);

        let mut entries = col()
            .id("contents-entries")
            .max_h(px(216.))
            .overflow_y_scroll();
        let mut levels = Vec::new();
        let mut has_headings = false;
        for (index, block) in blocks.iter().enumerate() {
            let Block::Text { kind, runs, .. } = block else {
                continue;
            };
            let Some(level) = kind.heading_level() else {
                continue;
            };
            has_headings = true;
            if !body_state.contents_open {
                break;
            }
            levels.retain(|&parent| parent < level);
            let depth = levels.len();
            levels.push(level);
            let label = project_runs(runs, &self.db.settings.language).text;
            let label = if label.trim().is_empty() {
                self.t("Nagłówek", "Heading").to_owned()
            } else {
                label.trim().to_owned()
            };
            entries = entries.child(
                btn_plain(
                    cx,
                    ("contents-heading", index),
                    div().w_full().truncate().child(label),
                    move |s, _, cx| {
                        if let Some(draft) = &s.draft {
                            draft
                                .body
                                .update(cx, |editor, cx| editor.reveal_link_line(index, cx));
                        }
                    },
                )
                .h(px(26.))
                .w_full()
                .pl(px(12. + depth as f32 * 14.))
                .pr(px(10.))
                .text_size(px(13.))
                .text_color(if depth == 0 { c.ink } else { c.dim })
                .hover(|button| button.bg(c.wash).text_color(c.ink)),
            );
        }
        let contents = col()
            .w_full()
            .max_w(px(NOTE_TEXT_MAX_W))
            .mx_auto()
            .items_start()
            .pb(px(10.))
            .child(
                btn_plain(
                    cx,
                    "contents-disclosure",
                    row()
                        .gap_1()
                        .child(
                            icon(if body_state.contents_open {
                                I::ChevronDown
                            } else {
                                I::ChevronRight
                            })
                            .size(px(11.)),
                        )
                        .child(self.t("Spis treści", "Contents")),
                    |s, _, cx| {
                        if let Some(draft) = &s.draft {
                            draft.body.update(cx, |editor, cx| {
                                editor.contents_open = !editor.contents_open;
                                cx.notify();
                            });
                        }
                    },
                )
                .h(px(28.))
                .px(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.dim)
                .hover(|button| button.bg(c.wash).text_color(c.ink)),
            )
            .when(body_state.contents_open, |contents| {
                contents.child(
                    entries
                        .w_full()
                        .ml(px(6.))
                        .border_l_1()
                        .border_color(c.line),
                )
            });

        let page = div()
            .id("editor-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .when(!frozen && self.panel == Panel::None, |page| {
                page.on_drag_move(|drag: &DragMoveEvent<ExternalPaths>, w, cx| {
                    if w.last_input_was_keyboard() {
                        // GPUI leaves keyboard modality active for native FileDrop events.
                        // Drop hit testing needs pointer modality, even before a real mouse move.
                        let movement = drag.event.clone();
                        w.defer(cx, move |w, cx| {
                            if w.last_input_was_keyboard() && cx.has_active_drag() {
                                w.dispatch_event(PlatformInput::MouseMove(movement), cx);
                            }
                        });
                    }
                })
                .on_drop(cx.listener(|s, paths: &ExternalPaths, w, cx| {
                    if s.input_blocked() || s.panel != Panel::None {
                        return;
                    }
                    let Some(draft) = s.draft.as_ref().filter(|draft| !draft.read_only) else {
                        return;
                    };
                    if paths.paths().is_empty() {
                        return;
                    }
                    s.last_input = Instant::now();
                    draft.body.update(cx, |editor, _| {
                        editor.attachment_drop_position(w.mouse_position())
                    });
                    cx.stop_propagation();
                    s.send(
                        Effect::AttachToNote,
                        Job::AttachToNote(crate::attachment_clipboard::Files::Paths(
                            paths.paths().to_vec(),
                        )),
                        cx,
                    );
                }))
            })
            .on_scroll({
                let body = body_entity.clone();
                move |_, _, cx| {
                    body.update(cx, |ed, cx| {
                        ed.dismiss_suggestion(cx);
                    });
                }
            })
            .track_scroll(&scroll_handle)
            .pl(px(NOTE_PAGE_PAD_X))
            .pr(px(NOTE_PAGE_PAD_X + NOTE_SCROLL_GUTTER))
            .child(
                col()
                    .w_full()
                    .pt_2()
                    .child(title_row)
                    .when(has_headings, |page| page.child(contents))
                    .child(editor_canvas),
            );

        let body_focused = focus_handle.is_focused(w);
        let show_dock = !frozen
            && self.card_date_target().is_none()
            && (self.insert_open
                || body_focused
                || draft.title.read(cx).focus_handle(cx).is_focused(w)
                || self.mic_mode != MicUiMode::Idle
                || matches!(self.panel, Panel::Date | Panel::Album | Panel::Voice));

        content = content.child(page);
        let show_suggestions = !frozen && self.panel == Panel::None;
        let show_suggestions = show_suggestions && !self.insert_open;
        let variable_menu = if show_suggestions {
            body_state.variable_menu(w)
        } else {
            None
        };
        let date_menu = if show_suggestions && variable_menu.is_none() {
            body_state.date_menu(w)
        } else {
            None
        };
        let proof_menu = body_state
            .suggestion()
            .filter(|_| show_suggestions && variable_menu.is_none() && date_menu.is_none());
        col()
            .relative()
            .size_full()
            .items_center()
            .child(head)
            .child(content)
            .when_some(conflict, |root, pill| {
                root.child(
                    div()
                        .absolute()
                        .bottom(px(if show_dock { 72. } else { 18. }))
                        .right(px(18.))
                        .max_w(w.viewport_size().width - px(36.))
                        .child(pill),
                )
            })
            .when(self.insert_open, |root| {
                root.child(div().absolute().size_full().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.insert_open = false;
                        cx.notify();
                    }),
                ))
            })
            .when(show_dock, |root| {
                root.child(
                    row()
                        .absolute()
                        .bottom(px(18.))
                        .left_0()
                        .right_0()
                        .justify_center()
                        .child(motion::appear(self.toolbar(draft, cx), "editor-dock", 6.)),
                )
            })
            .when_some(variable_menu, |root, (position, choices, selected)| {
                let width = px(246.);
                let height = px(36.) + px(31.) * choices.len() as f32;
                let x = position
                    .x
                    .min(w.bounds().size.width - width - px(8.))
                    .max(px(8.));
                let y = if position.y + height + px(70.) > w.bounds().size.height {
                    (position.y - height - px(26.)).max(px(8.))
                } else {
                    position.y
                };
                root.child(
                    col()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(width)
                        .p_1()
                        .bg(c.paper)
                        .rounded_lg()
                        .border_1()
                        .border_color(c.line)
                        .shadow_md()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            row()
                                .h(px(28.))
                                .px_2()
                                .justify_between()
                                .text_xs()
                                .text_color(c.dim)
                                .child(self.t("Zmienne notatnika", "Notebook variables"))
                                .child("↑ ↓ · Tab"),
                        )
                        .children(
                            choices
                                .into_iter()
                                .enumerate()
                                .map(|(index, (name, value))| {
                                    let name = name.to_owned();
                                    btn_plain(
                                        cx,
                                        ("variable-choice", index),
                                        row()
                                            .w_full()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(c.red)
                                                    .child(format!("${name}")),
                                            )
                                            .child(
                                                div()
                                                    .max_w(px(95.))
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(value.label()),
                                            ),
                                        move |s, w, cx| {
                                            if let Some(d) = &s.draft {
                                                d.body.update(cx, |ed, cx| {
                                                    ed.apply_variable_completion(&name, w, cx)
                                                });
                                            }
                                        },
                                    )
                                    .w_full()
                                    .h(px(31.))
                                    .text_size(px(13.))
                                    .when(index == selected, |b| b.bg(c.wash))
                                    .hover(|b| b.bg(c.wash))
                                }),
                        ),
                )
            })
            .when_some(date_menu, |root, (position, tag)| {
                let width = px(242.);
                let x = position
                    .x
                    .min(w.bounds().size.width - width - px(8.))
                    .max(px(8.));
                let y = if position.y + px(119.) > w.bounds().size.height {
                    (position.y - px(80.)).max(px(8.))
                } else {
                    position.y
                };
                root.child(
                    row()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(width)
                        .gap_1()
                        .p_1()
                        .bg(c.paper)
                        .border_1()
                        .border_color(c.line)
                        .rounded_lg()
                        .shadow_md()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            tip_btn_plain(
                                cx,
                                "accept-date-suggestion",
                                row()
                                    .gap_2()
                                    .child(icon(I::CalendarDays).size(px(15.)))
                                    .child(
                                        div()
                                            .truncate()
                                            .child(tag.short_text(&self.db.settings.language)),
                                    )
                                    .when_some(
                                        tag.short_repeat_text(&self.db.settings.language),
                                        |r, repeat| {
                                            r.child(div().truncate().text_xs().child(repeat))
                                        },
                                    ),
                                self.t("Zamień na znacznik daty", "Convert to date tag"),
                                |s, w, cx| {
                                    if let Some(draft) = &s.draft {
                                        draft
                                            .body
                                            .update(cx, |ed, cx| ed.accept_date_suggestion(w, cx));
                                    }
                                },
                            )
                            .flex_1()
                            .justify_start()
                            .text_color(c.red)
                            .bg(c.peach),
                        )
                        .child(
                            btn_plain(
                                cx,
                                "ignore-date-suggestion",
                                self.t("Odrzuć", "Dismiss"),
                                |s, _, cx| {
                                    if let Some(draft) = &s.draft {
                                        draft.body.update(cx, |ed, cx| {
                                            ed.ignore_date_at_cursor(cx);
                                        });
                                    }
                                },
                            )
                            .text_color(c.dim)
                            .hover(|b| b.bg(c.wash)),
                        ),
                )
            })
            .when_some(proof_menu, |root, popup| {
                let width = px(206.);
                let height = px(32.) + px(29.) * (popup.hint.choices.len() + 1) as f32;
                let x = popup
                    .position
                    .x
                    .min(w.bounds().size.width - width - px(8.))
                    .max(px(8.));
                let y = if popup.position.y + height + px(70.) > w.bounds().size.height {
                    (popup.position.y - height - px(34.)).max(px(8.))
                } else {
                    popup.position.y
                };
                let heading = match popup.hint.kind {
                    crate::proofreading::Kind::Punctuation => self.t("Korekta", "Correction"),
                    crate::proofreading::Kind::Spelling => self.t("Literówka", "Spelling"),
                    crate::proofreading::Kind::Repetition => self.t("Synonimy", "Synonyms"),
                };
                let menu = col()
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(width)
                    .p(px(5.))
                    .bg(c.paper)
                    .border_1()
                    .border_color(c.line)
                    .rounded_lg()
                    .shadow_md()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_size(px(11.))
                            .text_color(c.dim)
                            .child(heading),
                    )
                    .children(
                        popup
                            .hint
                            .choices
                            .iter()
                            .enumerate()
                            .map(|(index, choice)| {
                                btn_plain(
                                    cx,
                                    ("prose-choice", index),
                                    choice.clone(),
                                    move |s, w, cx| {
                                        if let Some(draft) = &s.draft {
                                            draft.body.update(cx, |ed, cx| {
                                                ed.apply_suggestion(index, w, cx)
                                            });
                                        }
                                    },
                                )
                                .w_full()
                                .h(px(29.))
                                .justify_start()
                                .text_size(px(13.))
                                .hover(|b| b.bg(c.wash))
                            }),
                    )
                    .child(
                        btn_plain(
                            cx,
                            "reject-prose-suggestion",
                            self.t("Odrzuć", "Dismiss"),
                            |s, w, cx| {
                                if let Some(draft) = &s.draft {
                                    draft.body.update(cx, |ed, cx| ed.reject_suggestion(w, cx));
                                }
                            },
                        )
                        .w_full()
                        .h(px(29.))
                        .justify_start()
                        .text_size(px(13.))
                        .text_color(c.dim)
                        .hover(|b| b.bg(c.wash)),
                    );
                root.child(menu)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::line_range;
    #[test]
    fn context_line_uses_utf8_offsets() {
        let text = "Łódź\n🌱 Ogród\n";
        assert_eq!(&text[line_range(text, 1)], "🌱 Ogród");
        assert_eq!(&text[line_range(text, 2)], "");
    }
}
