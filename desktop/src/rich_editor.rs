use notatnik_core::feed::validate_public_url;
use notatnik_core::note_links::NoteLink;
use notatnik_core::table_query::Query;
mod assistance;

use crate::rich_doc::{
    Block, BlockKind, DateEditTarget, DateTag, DisplaySpanKind, DocPos, DocSelection, Mark, Marks,
    ProjectedBlock, RichDoc, Run, hidden_blocks, project_runs,
};
use crate::ui::{Colors, DATE_LABEL_SIZE, I};
use assistance::Assistance;
use gpui::{prelude::*, *};
use notatnik_core::variables::{self, NotebookVariables};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const WEB_CHIP_ICON: f32 = 13.;
const WEB_CHIP_ACTION: f32 = 11.;
const WEB_CHIP_GAP: f32 = 5.;
const WEB_CHIP_PADDING: f32 = 7.;
const WEB_CHIP_CHROME: f32 =
    WEB_CHIP_ICON + WEB_CHIP_ACTION + 2. * (WEB_CHIP_GAP + WEB_CHIP_PADDING);

#[derive(Clone, Debug)]
pub enum RichEditorEvent {
    Change,
    Suggestions,
    LinkPreview,
    OpenVariable(Vec<String>),
    OpenLink(NoteLink),
    OpenQuery(usize, usize, Query),
    OpenFormula(usize, usize, String),
    OpenDate {
        target: DateEditTarget,
        tag: Option<DateTag>,
    },
    RemoveMedia(Vec<String>),
}

#[derive(Clone)]
pub struct BlockLayout {
    pub bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    pub layout: Arc<WrappedLineLayout>,
    pub is_placeholder: bool,
    chips: Vec<VariableLayout>,
}

#[derive(Clone)]
struct VariableLayout {
    source: Range<usize>,
    label_start: usize,
    value_start: usize,
    whole: Range<usize>,
    inline_run: Option<usize>,
    names: Vec<String>,
    occurrences: Vec<(Range<usize>, Vec<String>)>,
}

impl VariableLayout {
    fn history_targets(&self) -> impl Iterator<Item = (&Range<usize>, &[String])> {
        self.occurrences
            .iter()
            .map(|(range, names)| (range, names.as_slice()))
            .chain(std::iter::once((&self.whole, self.names.as_slice())))
    }
}

fn display_offset(chips: &[VariableLayout], offset: usize) -> usize {
    let mut source_end = 0;
    let mut display_end = 0;
    for chip in chips {
        if offset <= chip.source.start {
            break;
        }
        if offset < chip.source.end {
            return chip.label_start;
        }
        source_end = chip.source.end;
        display_end = chip.whole.end;
    }
    display_end + offset - source_end
}

impl BlockLayout {
    fn display_range(&self, range: Range<usize>) -> Range<usize> {
        display_offset(&self.chips, range.start)..display_offset(&self.chips, range.end)
    }

    fn position_for_source(&self, offset: usize) -> Option<Point<Pixels>> {
        self.layout
            .position_for_index(display_offset(&self.chips, offset), self.line_height)
    }

    fn source_for_position(&self, position: Point<Pixels>) -> usize {
        let (Ok(index) | Err(index)) = self
            .layout
            .closest_index_for_position(position, self.line_height);
        let mut source_end = 0;
        let mut display_end = 0;
        for chip in &self.chips {
            if index < chip.whole.start {
                break;
            }
            if index < chip.whole.end {
                return if index < chip.value_start {
                    chip.source.start
                } else {
                    chip.source.end
                };
            }
            source_end = chip.source.end;
            display_end = chip.whole.end;
        }
        source_end + index - display_end
    }
}

pub struct RichEditor {
    pub focus_handle: FocusHandle,
    pub doc: RichDoc,
    pub scroll_handle: ScrollHandle,
    pub contents_open: bool,
    lang: String,
    placeholder: SharedString,
    read_only: bool,
    link_preview_overrides: HashMap<(usize, usize), NoteLink>,
    marked_range: Option<(usize, Range<usize>)>, // (block_idx, byte range in display text)
    block_layouts: Vec<Option<BlockLayout>>,
    measured_blocks: RefCell<HashMap<usize, CachedMeasurement>>,
    dragging: bool,
    goal_x: Option<Pixels>,
    caret_visible: bool,
    blink_epoch: u64,
    cached_markdown: OnceCell<String>,
    assistance: Option<Assistance>,
    ignored_dates: HashMap<usize, (String, Vec<Range<usize>>)>,
    pending_scroll_to_caret: bool,
    query_results: HashMap<(usize, usize), String>,
    variables: NotebookVariables,
    variable_note_id: String,
    variable_raw_lines: HashMap<usize, String>,
    completion_index: usize,
    dismissed_completion: Option<DocPos>,
    revealed_variable: bool,
    search_match: Option<(usize, Range<usize>)>,
}

impl EventEmitter<RichEditorEvent> for RichEditor {}

impl Focusable for RichEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RichEditor {
    pub fn new(
        body: &str,
        placeholder: impl Into<SharedString>,
        lang: &str,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let doc = RichDoc::from_markdown(body);
        let block_count = doc.blocks.len();
        let mut this = Self {
            focus_handle: focus_handle.clone(),
            doc,
            scroll_handle: ScrollHandle::new(),
            contents_open: false,
            lang: lang.to_owned(),
            placeholder: placeholder.into(),
            read_only,
            link_preview_overrides: HashMap::new(),
            marked_range: None,
            block_layouts: vec![None; block_count],
            measured_blocks: RefCell::new(HashMap::new()),
            dragging: false,
            goal_x: None,
            caret_visible: true,
            blink_epoch: 0,
            cached_markdown: OnceCell::from(body.to_owned()),
            assistance: (!read_only).then(Assistance::new),
            ignored_dates: HashMap::new(),
            pending_scroll_to_caret: false,
            query_results: HashMap::new(),
            variables: NotebookVariables::default(),
            variable_note_id: String::new(),
            variable_raw_lines: HashMap::new(),
            completion_index: 0,
            dismissed_completion: None,
            revealed_variable: false,
            search_match: None,
        };
        cx.on_focus(&focus_handle, window, |s, w, cx| {
            s.reset_blink(w, cx);
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus_handle, window, |s, _, cx| {
            s.dragging = false;
            s.marked_range = None;
            s.caret_visible = false;
            if let Some(state) = &mut s.assistance {
                state.cancel_interaction();
                cx.emit(RichEditorEvent::Suggestions);
            }
            cx.notify();
        })
        .detach();
        this.reset_blink(window, cx);
        this.start_assistance(window, cx);
        this
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        self.reset_blink(window, cx);
        cx.notify();
    }

    pub fn set_language(&mut self, lang: &str) {
        if self.lang != lang {
            self.lang = lang.to_owned();
            self.measured_blocks.get_mut().clear();
        }
    }

    pub fn value_ref(&self) -> &str {
        self.cached_markdown.get_or_init(|| self.doc.to_markdown())
    }

    pub fn set_from_markdown(&mut self, body: &str, cx: &mut Context<Self>) {
        if self
            .cached_markdown
            .get()
            .is_some_and(|cached| cached == body)
        {
            return;
        }
        let block_count = self.doc.blocks.len();
        self.doc.replace_from_markdown(body, &self.lang);
        self.link_preview_overrides.clear();
        self.search_match = None;
        self.ignored_dates.clear();
        self.marked_range = None;
        self.block_layouts.resize(self.doc.blocks.len(), None);
        let count = self.doc.blocks.len();
        self.measured_blocks
            .get_mut()
            .retain(|&index, _| index < count);
        self.cached_markdown = OnceCell::from(body.to_owned());
        if let Some(state) = &mut self.assistance {
            state.remap_dismissals(&self.doc, &self.lang, block_count != self.doc.blocks.len());
            state.invalidate(None);
        }
        cx.notify();
    }

    fn invalidate(&mut self, window: &mut Window, cx: &mut Context<Self>, emit_change: bool) {
        self.invalidate_prose(window, cx, emit_change, None);
    }

    fn invalidate_prose(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        emit_change: bool,
        changed_block: Option<usize>,
    ) {
        self.cached_markdown.take();
        self.revealed_variable = false;
        self.search_match = None;
        self.completion_index = 0;
        self.dismissed_completion = None;
        let structure_changed = self.block_layouts.len() != self.doc.blocks.len();
        self.ignored_dates.retain(|&block, (text, ranges)| {
            let Some(Block::Text { runs, .. }) = self.doc.blocks.get(block) else {
                return false;
            };
            let next = project_runs(runs, &self.lang).text;
            if *text != next {
                if structure_changed {
                    return false;
                }
                notatnik_core::dates_nlp::remap_date_dismissals(text, &next, ranges);
                *text = next;
            }
            !ranges.is_empty()
        });
        let count = self.doc.blocks.len();
        if count < self.block_layouts.len() {
            self.measured_blocks
                .get_mut()
                .retain(|&index, _| index < count);
        }
        self.block_layouts.resize(count, None);
        if let Some(state) = &mut self.assistance {
            state.remap_dismissals(&self.doc, &self.lang, structure_changed);
            state.invalidate(changed_block);
        }
        self.reveal_selection();
        self.pending_scroll_to_caret = true;
        self.reset_blink(window, cx);
        if emit_change {
            cx.emit(RichEditorEvent::Change);
        }
        cx.notify();
    }

    fn reset_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        let epoch = self.blink_epoch;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let keep = this
                    .update_in(cx, |s, w, cx| {
                        if s.blink_epoch != epoch || !s.focus_handle.is_focused(w) || s.read_only {
                            return false;
                        }
                        s.caret_visible = !s.caret_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn active_marks(&self) -> Marks {
        self.doc.active_marks(&self.lang)
    }

    pub fn active_block_kind(&self) -> Option<BlockKind> {
        self.doc.active_block_kind()
    }

    pub fn toggle_mark(&mut self, mark: Mark, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let changed = !self.doc.selection.is_collapsed();
        self.doc.toggle_mark(mark, &self.lang);
        self.focus_handle.focus(window, cx);
        self.invalidate(window, cx, changed);
    }

    pub fn toggle_block_kind(
        &mut self,
        kind: BlockKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.doc.toggle_block_kind(kind);
        self.focus_handle.focus(window, cx);
        self.invalidate(window, cx, true);
    }

    pub fn toggle_disclosure_style(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            self.doc.toggle_disclosure_style();
            self.focus_handle.focus(window, cx);
            self.invalidate(window, cx, true);
        }
    }

    pub fn toggle_disclosure(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(BlockKind::Toggle { collapsed, .. }) =
            self.doc.blocks.get(index).and_then(Block::kind)
        else {
            return;
        };
        self.doc.set_collapsed(index, !collapsed);
        if !collapsed {
            let hidden = hidden_blocks(&self.doc.blocks);
            let (start, end) = self.doc.selection.ordered();
            if hidden[start.block..=end.block].contains(&Some(index)) {
                self.doc.focus_line(index, None, &self.lang);
                self.marked_range = None;
                self.pending_scroll_to_caret = true;
            }
            for (slot, owner) in self.block_layouts.iter_mut().zip(hidden) {
                if owner.is_some() {
                    *slot = None;
                }
            }
        }
        self.search_match = None;
        cx.notify();
    }

    fn reveal_selection(&mut self) {
        let (start, end) = self.doc.selection.ordered();
        if self.doc.blocks.iter().any(|block| {
            matches!(
                block.kind(),
                Some(BlockKind::Toggle {
                    collapsed: true,
                    ..
                })
            )
        }) {
            self.doc.reveal_blocks(start.block..end.block + 1);
        }
    }

    pub fn toggle_task_at(
        &mut self,
        block_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if self.doc.toggle_task_at(block_idx) {
            self.invalidate(window, cx, true);
        }
    }

    pub(super) fn query_result(&self, block: usize, run: usize) -> Option<&str> {
        self.query_results.get(&(block, run)).map(String::as_str)
    }

    pub fn set_query_results(
        &mut self,
        next: HashMap<(usize, usize), String>,
        cx: &mut Context<Self>,
    ) {
        if self.query_results != next {
            for (block, _) in self.query_results.keys().chain(next.keys()) {
                self.measured_blocks.get_mut().remove(block);
            }
            self.query_results = next;
            cx.notify();
        }
    }

    pub fn apply_query(
        &mut self,
        target: Option<(usize, usize, Query)>,
        query: Query,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_inline_run(
            target.map(|(block, run, expected)| (block, run, Run::Query(Box::new(expected)))),
            &query.markup(),
            w,
            cx,
        );
    }

    pub fn apply_formula(
        &mut self,
        target: Option<(usize, usize, String)>,
        source: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_inline_run(
            target.map(|(block, run, expected)| (block, run, Run::Formula(expected))),
            &notatnik_core::inline_math::markup(source),
            w,
            cx,
        );
    }

    fn apply_inline_run(
        &mut self,
        target: Option<(usize, usize, Run)>,
        markup: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if let Some((block, run, expected)) = target {
            let Some(Block::Text { runs, .. }) = self.doc.blocks.get(block) else {
                return;
            };
            if runs.get(run) != Some(&expected) {
                return;
            }
            let Some(span) = project_runs(runs, &self.lang)
                .spans
                .into_iter()
                .find(|s| s.run_index == run)
            else {
                return;
            };
            self.doc.selection = DocSelection {
                anchor: DocPos {
                    block,
                    offset: span.range.start,
                },
                head: DocPos {
                    block,
                    offset: span.range.end,
                },
            };
        }
        let removed = self.doc.insert_text(markup, &self.lang);
        self.focus(w, cx);
        self.invalidate(w, cx, true);
        if !removed.is_empty() {
            cx.emit(RichEditorEvent::RemoveMedia(removed));
        }
    }

    pub fn apply_date(
        &mut self,
        target: DateEditTarget,
        tag: Option<DateTag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.doc.apply_date(target, tag, &self.lang);
        self.focus_handle.focus(window, cx);
        self.invalidate(window, cx, true);
    }

    pub fn insert_link(&mut self, link: NoteLink, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let removed = self.doc.insert_link(link, &self.lang);
        self.focus(w, cx);
        self.invalidate(w, cx, true);
        if !removed.is_empty() {
            cx.emit(RichEditorEvent::RemoveMedia(removed));
        }
    }

    pub fn toggle_link_preview(
        &mut self,
        block: usize,
        run: usize,
        expected: &NoteLink,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            let Some(Block::Text { runs, .. }) = self.doc.blocks.get(block) else {
                return;
            };
            if matches!(runs.get(run), Some(Run::Link(link)) if link == expected) {
                let position = (block, run);
                if self.link_preview_overrides.get(&position) == Some(expected) {
                    self.link_preview_overrides.remove(&position);
                } else {
                    self.link_preview_overrides
                        .insert(position, expected.clone());
                }
                cx.emit(RichEditorEvent::LinkPreview);
                cx.notify();
            }
        } else if self.doc.toggle_link_preview(block, run, expected) {
            self.cached_markdown.take();
            cx.emit(RichEditorEvent::Change);
            cx.notify();
        }
    }

    pub fn link_is_compact(&self, block: usize, run: usize, link: &NoteLink) -> bool {
        let compact = match link {
            NoteLink::Position(link) => !link.preview,
            NoteLink::Web { compact, .. } | NoteLink::Feed { compact, .. } => *compact,
            NoteLink::Heading(_) => false,
        };
        compact ^ (self.link_preview_overrides.get(&(block, run)) == Some(link))
    }

    pub fn links(&self) -> Vec<(usize, usize, NoteLink)> {
        self.doc.link_runs()
    }

    pub fn upgrade_link_to_feed(
        &mut self,
        block: usize,
        run: usize,
        expected_url: &str,
        feed_url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.read_only {
            return false;
        }
        if !self
            .doc
            .upgrade_link_to_feed(block, run, expected_url, feed_url)
        {
            return false;
        }
        self.cached_markdown.take();
        cx.emit(RichEditorEvent::Change);
        cx.notify();
        true
    }

    pub fn insert_media(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.doc.insert_media(id);
        self.invalidate(window, cx, true);
    }

    pub fn insert_attachments(
        &mut self,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.doc.insert_attachments(ids, &self.lang);
        self.focus_handle.focus(window, cx);
        self.invalidate(window, cx, true);
    }

    pub fn attachment_drop_position(&mut self, position: Point<Pixels>) {
        self.doc.selection = DocSelection::collapsed(self.hit_test_point(position).0);
    }

    pub fn move_media_before(
        &mut self,
        id: &str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if self.doc.move_media_before(id, index) {
            self.invalidate(window, cx, true);
        }
    }

    pub fn swap_media(
        &mut self,
        id: &str,
        other: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if self.doc.swap_media(id, other) {
            self.invalidate(window, cx, true);
        }
    }

    pub fn remove_media(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.doc.remove_media(id, &self.lang);
        self.invalidate(window, cx, true);
    }

    pub fn focus_line(
        &mut self,
        line_0based: usize,
        utf16_col: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_line(line_0based, utf16_col, cx);
        self.focus(window, cx);
    }

    /// Scroll to a result without entering text editing.
    pub fn reveal_line(
        &mut self,
        line_0based: usize,
        utf16_col: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.revealed_variable = false;
        self.search_match = None;
        self.doc.focus_line(line_0based, utf16_col, &self.lang);
        self.reveal_selection();
        self.pending_scroll_to_caret = true;
        cx.notify();
    }

    pub fn reveal_link_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.reveal_line(line, None, cx);
        if matches!(self.doc.blocks.get(line), Some(Block::Text { .. })) {
            self.search_match = Some((line, 0..self.doc.block_display_len(line, &self.lang)));
        }
    }

    pub fn reveal_search_match(
        &mut self,
        line: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.reveal_line(line, None, cx);
        self.doc.selection = DocSelection::collapsed(self.doc.clamp_pos_in_block(
            line,
            range.start,
            &self.lang,
            false,
        ));
        self.search_match = Some((line, range));
    }

    pub fn set_variables(
        &mut self,
        note_id: String,
        variables: NotebookVariables,
        cx: &mut Context<Self>,
    ) {
        let raw_lines: HashMap<_, _> =
            variables
                .notes
                .get(&note_id)
                .map_or_else(HashMap::new, |lines| {
                    self.value_ref()
                        .split('\n')
                        .enumerate()
                        .filter(|(index, _)| lines.contains_key(index))
                        .map(|(index, raw)| (index, raw.to_owned()))
                        .collect()
                });
        let measured = self.measured_blocks.get_mut();
        for index in self.variable_raw_lines.keys().chain(raw_lines.keys()) {
            measured.remove(index);
        }
        self.variable_raw_lines = raw_lines;
        self.variable_note_id = note_id;
        self.variables = variables;
        cx.notify();
    }

    pub fn variables(&self) -> &NotebookVariables {
        &self.variables
    }

    fn completion_range(&self) -> Option<(Range<usize>, String)> {
        let pos = self.doc.selection.head;
        if self.read_only
            || !self.doc.selection.is_collapsed()
            || self.dismissed_completion == Some(pos)
        {
            return None;
        }
        let Block::Text { runs, .. } = self.doc.blocks.get(pos.block)? else {
            return None;
        };
        let projected = project_runs(runs, &self.lang);
        let text = projected.without_link_labels();
        let (range, prefix) = variables::completion(&text, pos.offset)?;
        if text[..range.start].bytes().filter(|&b| b == 96).count() % 2 != 0 {
            return None;
        }
        Some((range, prefix.to_owned()))
    }

    fn completion_choices(&self) -> Vec<(&str, &variables::Value)> {
        let Some((_, prefix)) = self.completion_range() else {
            return Vec::new();
        };
        let folded = prefix.to_lowercase();
        self.variables
            .values
            .iter()
            .filter(|(name, _)| name.to_lowercase().starts_with(&folded) && name.as_str() != prefix)
            .take(6)
            .map(|(name, value)| (name.as_str(), value))
            .collect()
    }

    pub fn handle_variable_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = keystroke.key.as_str();
        let mods = keystroke.modifiers;
        if mods.control
            || mods.platform
            || mods.shift
            || mods.alt
            || !self.focus_handle.is_focused(window)
            || !matches!(key, "tab" | "up" | "down" | "escape")
        {
            return false;
        }
        let choices = self.completion_choices();
        if choices.is_empty() {
            return false;
        }
        let index = self.completion_index.min(choices.len() - 1);
        match key {
            "tab" => {
                let name = choices[index].0.to_owned();
                self.apply_variable_completion(&name, window, cx);
            }
            "up" => self.completion_index = (index + choices.len() - 1) % choices.len(),
            "down" => self.completion_index = (index + 1) % choices.len(),
            "escape" => self.dismissed_completion = Some(self.doc.selection.head),
            _ => unreachable!(),
        }
        cx.notify();
        true
    }

    pub fn variable_menu(
        &self,
        window: &Window,
    ) -> Option<(Point<Pixels>, Vec<(&str, &variables::Value)>, usize)> {
        if !self.focus_handle.is_focused(window) {
            return None;
        }
        let choices = self.completion_choices();
        if choices.is_empty() {
            return None;
        }
        let pos = self.doc.selection.head;
        let (range, _) = self.completion_range()?;
        let layout = self.block_layouts.get(pos.block)?.as_ref()?;
        let position = layout.bounds.origin
            + layout.position_for_source(range.start)?
            + point(px(0.), layout.line_height);
        let selected = self.completion_index.min(choices.len() - 1);
        Some((position, choices, selected))
    }

    pub fn apply_variable_completion(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((range, _)) = self.completion_range() else {
            return;
        };
        let block = self.doc.selection.head.block;
        let text = self.active_block_text();
        if self.doc.replace_prose(
            block,
            range.clone(),
            &text[range],
            &format!("${name}"),
            &self.lang,
        ) {
            self.invalidate_prose(window, cx, true, Some(block));
            self.dismissed_completion = Some(self.doc.selection.head);
        }
    }

    pub fn insert_variable(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.doc.selection.ordered();
        let neighbor = |pos: DocPos, before: bool| {
            let Block::Text { runs, .. } = self.doc.blocks.get(pos.block)? else {
                return None;
            };
            let text = project_runs(runs, &self.lang).text;
            if before {
                text.get(..pos.offset)?.chars().next_back()
            } else {
                text.get(pos.offset..)?.chars().next()
            }
        };
        let (leading, trailing) =
            variables::insertion_spacing(neighbor(start, true), neighbor(end, false));
        self.replace_text_in_range(None, &format!("{leading}{source}{trailing}"), window, cx);
        self.dismissed_completion = Some(self.doc.selection.head);
    }

    pub fn reveal_variable(&mut self, block: usize, column: usize, cx: &mut Context<Self>) {
        self.reveal_line(block, None, cx);
        if let (Some(Block::Text { runs, .. }), Some(chips)) = (
            self.doc.blocks.get(block),
            self.variables
                .notes
                .get(&self.variable_note_id)
                .and_then(|lines| lines.get(&block)),
        ) {
            let raw = self
                .variable_raw_lines
                .get(&block)
                .map_or("", String::as_str);
            let projected = project_runs(runs, &self.lang);
            if let Some((range, _)) =
                variables::project_chips(raw, &projected.without_link_labels(), chips)
                    .into_iter()
                    .find(|(_, chip)| chip.start == column)
            {
                self.revealed_variable = true;
                self.doc.selection = DocSelection {
                    anchor: DocPos {
                        block,
                        offset: range.start,
                    },
                    head: DocPos {
                        block,
                        offset: range.end,
                    },
                };
            }
        }
        cx.notify();
    }

    pub fn date_at_cursor(&self) -> Option<(DateEditTarget, DateTag)> {
        self.doc
            .date_at_cursor(&self.lang)
            .map(|(block, run_index, tag)| (DateEditTarget::Existing { block, run_index }, tag))
    }

    pub fn date_menu(&self, window: &Window) -> Option<(Point<Pixels>, DateTag)> {
        if !self.focus_handle.is_focused(window) || self.dragging || self.marked_range.is_some() {
            return None;
        }
        let (DateEditTarget::ReplaceSuggestion { block, range, .. }, tag) =
            self.suggested_date_at_cursor()?
        else {
            return None;
        };
        let layout = self.block_layouts.get(block)?.as_ref()?;
        let origin = layout.bounds.origin
            + layout.position_for_source(range.start)?
            + point(px(0.), layout.line_height);
        let viewport = self.scroll_handle.bounds();
        (origin.y >= viewport.top() && origin.y <= viewport.bottom())
            .then_some((origin + point(px(0.), px(4.)), tag))
    }

    pub fn accept_date_suggestion(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((target, tag)) = self.suggested_date_at_cursor() {
            self.apply_date(target, Some(tag), w, cx);
        }
    }

    fn date_suggestions(
        &self,
        projected: &ProjectedBlock,
        anchor: chrono::NaiveDate,
    ) -> Vec<(Range<usize>, DateTag)> {
        if self.read_only {
            return Vec::new();
        }
        let mut suggestions = Vec::new();
        let mut start = 0;
        // Search the text between existing tags, keeping formatting runs contiguous.
        let ends = projected
            .spans
            .iter()
            .filter(|span| !matches!(span.kind, DisplaySpanKind::Text(_)))
            .map(|span| (span.range.start, span.range.end))
            .chain(std::iter::once((
                projected.text.len(),
                projected.text.len(),
            )));
        for (end, next_start) in ends {
            for (range, canonical) in
                notatnik_core::dates_nlp::date_suggestions(&projected.text[start..end], anchor)
            {
                let range = start + range.start..start + range.end;
                if let Some(tag) = DateTag::parse(&canonical) {
                    suggestions.push((range, tag));
                }
            }
            start = next_start;
        }
        let ranges: Vec<_> = variables::literal_ranges(&projected.text).collect();
        suggestions.retain(|(range, _)| {
            !ranges
                .iter()
                .any(|v| v.start < range.end && range.start < v.end)
        });
        suggestions
    }

    fn ignored_date_ranges(&self, block: usize, text: &str) -> &[Range<usize>] {
        self.ignored_dates
            .get(&block)
            .filter(|(ignored_text, _)| ignored_text == text)
            .map(|(_, ranges)| ranges.as_slice())
            .unwrap_or_default()
    }

    fn suggested_date_at_cursor(&self) -> Option<(DateEditTarget, DateTag)> {
        let (start, end) = self.doc.selection.ordered();
        if start.block != end.block {
            return None;
        }
        let Block::Text { runs, .. } = self.doc.blocks.get(start.block)? else {
            return None;
        };
        let projected = project_runs(runs, &self.lang);
        let ignored = self.ignored_date_ranges(start.block, &projected.text);
        let (range, tag) = self
            .date_suggestions(&projected, chrono::Local::now().date_naive())
            .into_iter()
            .find(|(range, _)| {
                let just_after =
                    start == end && projected.text.get(range.end..end.offset) == Some(" ");
                range.start <= start.offset
                    && (end.offset <= range.end || just_after)
                    && !ignored.contains(range)
            })?;
        Some((
            DateEditTarget::ReplaceSuggestion {
                block: start.block,
                range,
                text: projected.text,
            },
            tag,
        ))
    }

    pub fn ignore_date_at_cursor(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some((DateEditTarget::ReplaceSuggestion { block, range, text }, _)) =
            self.suggested_date_at_cursor()
        {
            let entry = self.ignored_dates.entry(block).or_default();
            if entry.0 != text {
                *entry = (text, Vec::new());
            }
            entry.1.push(range);
            cx.notify();
            return true;
        }
        false
    }

    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.revealed_variable = false;
        if self.search_match.take().is_some() {
            cx.notify();
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let cmd = (mods.control || mods.platform) && !mods.alt;
        let shift = mods.shift;
        self.dismiss_suggestion(cx);
        if let Some(state) = &mut self.assistance {
            let previous = state.before_backspace.take();
            if key == "backspace"
                && !cmd
                && !shift
                && !mods.alt
                && let Some((from, pos, original)) = previous
                && from == self.doc.selection.head
                && self.doc.selection.is_collapsed()
                && self.doc.undo()
            {
                state.rejected = Some((pos, original));
                self.invalidate_prose(window, cx, true, Some(self.doc.selection.head.block));
                return true;
            }
        }

        match key {
            "a" if cmd => {
                self.doc.select_all(&self.lang);
                self.reveal_selection();
                self.goal_x = None;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "c" if cmd => {
                if let Some(plain) = self.doc.copy_selection(&self.lang, &self.query_results) {
                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                }
                return true;
            }
            "x" if cmd && !shift && !self.read_only => {
                if let Some((plain, removed)) =
                    self.doc.cut_selection(&self.lang, &self.query_results)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                    self.invalidate(window, cx, true);
                    if !removed.is_empty() {
                        cx.emit(RichEditorEvent::RemoveMedia(removed));
                    }
                }
                return true;
            }
            "x" if cmd && shift && !self.read_only => {
                self.toggle_mark(Mark::Strike, window, cx);
                return true;
            }
            "v" if cmd && !self.read_only => {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(text) = item.text()
                {
                    let first = self.doc.selection.ordered().0.block;
                    let removed = self.doc.paste(&text, &self.lang);
                    self.invalidate(window, cx, true);
                    self.allow_punctuation(first);
                    if !removed.is_empty() {
                        cx.emit(RichEditorEvent::RemoveMedia(removed));
                    }
                }
                return true;
            }
            "z" if cmd && !self.read_only => {
                let changed = if shift {
                    self.doc.redo()
                } else {
                    self.doc.undo()
                };
                if changed {
                    self.invalidate(window, cx, true);
                }
                return true;
            }
            "y" if cmd && !self.read_only => {
                if self.doc.redo() {
                    self.invalidate(window, cx, true);
                }
                return true;
            }
            "b" if cmd && !self.read_only => {
                self.toggle_mark(Mark::Bold, window, cx);
                return true;
            }
            "i" if cmd && !self.read_only => {
                self.toggle_mark(Mark::Italic, window, cx);
                return true;
            }
            "h" if cmd && shift && !self.read_only => {
                self.toggle_block_kind(BlockKind::Heading { level: 2 }, window, cx);
                return true;
            }
            "l" if cmd && shift && !self.read_only => {
                self.toggle_block_kind(BlockKind::Task { checked: false }, window, cx);
                return true;
            }
            "u" if cmd && shift && !self.read_only => {
                self.toggle_block_kind(BlockKind::Bullet, window, cx);
                return true;
            }
            "tab" if !cmd && !self.read_only => {
                if self.doc.change_indent(shift) {
                    self.invalidate(window, cx, true);
                    return true;
                }
            }
            "backspace" if !self.read_only => {
                let pos = self.doc.selection.head;
                if self.doc.selection.is_collapsed()
                    && pos.offset == 0
                    && pos.block > 0
                    && self.doc.reveal_blocks(pos.block - 1..pos.block)
                {
                    cx.notify();
                    return true;
                }
                self.marked_range = None;
                self.goal_x = None;
                let removed = self.doc.backspace(cmd, &self.lang);
                self.invalidate(window, cx, true);
                if !removed.is_empty() {
                    cx.emit(RichEditorEvent::RemoveMedia(removed));
                }
                return true;
            }
            "delete" if !self.read_only => {
                let pos = self.doc.selection.head;
                if self.doc.selection.is_collapsed()
                    && pos.offset == self.doc.block_display_len(pos.block, &self.lang)
                    && self.doc.reveal_blocks(pos.block + 1..pos.block + 2)
                {
                    cx.notify();
                    return true;
                }
                self.marked_range = None;
                self.goal_x = None;
                let removed = self.doc.delete_forward(cmd, &self.lang);
                self.invalidate(window, cx, true);
                if !removed.is_empty() {
                    cx.emit(RichEditorEvent::RemoveMedia(removed));
                }
                return true;
            }
            "enter" if !self.read_only => {
                self.marked_range = None;
                self.goal_x = None;
                let first = self.doc.selection.ordered().0.block;
                let removed = self.doc.insert_newline(&self.lang);
                self.invalidate(window, cx, true);
                self.allow_punctuation(first);
                if !removed.is_empty() {
                    cx.emit(RichEditorEvent::RemoveMedia(removed));
                }
                return true;
            }
            "left" => {
                self.goal_x = None;
                self.move_horizontal(false, cmd, shift);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "right" => {
                self.goal_x = None;
                self.move_horizontal(true, cmd, shift);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "up" => {
                self.move_vertical(false, shift);
                if shift {
                    self.reveal_selection();
                }
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "down" => {
                self.move_vertical(true, shift);
                if shift {
                    self.reveal_selection();
                }
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "home" => {
                self.goal_x = None;
                if cmd {
                    self.doc.move_to_doc_edge(false, shift, &self.lang);
                    self.reveal_selection();
                } else {
                    self.doc.move_to_block_edge(false, shift, &self.lang);
                }
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "end" => {
                self.goal_x = None;
                if cmd {
                    self.doc.move_to_doc_edge(true, shift, &self.lang);
                    self.reveal_selection();
                } else {
                    self.doc.move_to_block_edge(true, shift, &self.lang);
                }
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            _ => {}
        }
        false
    }

    fn move_horizontal(&mut self, forward: bool, word: bool, extend: bool) {
        let previous = self.doc.selection.head;
        self.doc.move_horizontal(forward, word, extend, &self.lang);
        if extend {
            self.reveal_selection();
            return;
        }
        let position = self.doc.selection.head;
        if position.block == previous.block {
            return;
        }
        let hidden = hidden_blocks(&self.doc.blocks);
        if let Some(parent) = hidden[position.block] {
            let target = if forward {
                (position.block..hidden.len())
                    .find(|&index| hidden[index].is_none())
                    .map(|block| DocPos { block, offset: 0 })
                    .unwrap_or(previous)
            } else {
                DocPos {
                    block: parent,
                    offset: self.doc.block_display_len(parent, &self.lang),
                }
            };
            self.doc.selection = DocSelection::collapsed(target);
        }
    }

    fn move_vertical(&mut self, down: bool, extend: bool) {
        let pos = self.doc.selection.head;
        let current_pt = self
            .block_layouts
            .get(pos.block)
            .and_then(|l| l.as_ref())
            .and_then(|block_layout| {
                if block_layout.is_placeholder {
                    Some(point(px(0.), px(0.)))
                } else {
                    block_layout.position_for_source(pos.offset)
                }
            })
            .unwrap_or_else(|| point(px(0.), px(0.)));

        let goal_x = *self.goal_x.get_or_insert(current_pt.x);

        let next_pos = if let Some(Some(block_layout)) = self.block_layouts.get(pos.block) {
            let lh = block_layout.line_height;
            let total_h = block_layout.layout.size(lh).height;
            if !down && current_pt.y >= lh - px(1.) {
                let target = point(goal_x, (current_pt.y - lh).max(px(0.)));
                let raw = block_layout.source_for_position(target);
                self.doc
                    .clamp_pos_in_block(pos.block, raw, &self.lang, false)
            } else if down && current_pt.y + lh < total_h - px(1.) {
                let target = point(goal_x, current_pt.y + lh);
                let raw = block_layout.source_for_position(target);
                self.doc
                    .clamp_pos_in_block(pos.block, raw, &self.lang, true)
            } else {
                self.step_to_adjacent_block(pos.block, down, goal_x)
            }
        } else {
            self.step_to_adjacent_block(pos.block, down, goal_x)
        };

        if extend {
            self.doc.selection.head = next_pos;
        } else {
            self.doc.selection = DocSelection::collapsed(next_pos);
        }
        self.doc.pending_marks = None;
    }

    fn step_to_adjacent_block(&self, block: usize, down: bool, goal_x: Pixels) -> DocPos {
        let hidden = hidden_blocks(&self.doc.blocks);
        if !down {
            let Some(prev) = (0..block).rev().find(|&index| hidden[index].is_none()) else {
                return DocPos {
                    block: 0,
                    offset: 0,
                };
            };
            if let Some(Some(block_layout)) = self.block_layouts.get(prev) {
                if block_layout.is_placeholder {
                    return DocPos {
                        block: prev,
                        offset: 0,
                    };
                }
                let lh = block_layout.line_height;
                let last_y = (block_layout.layout.size(lh).height - lh).max(px(0.));
                let raw = block_layout.source_for_position(point(goal_x, last_y));
                return self.doc.clamp_pos_in_block(prev, raw, &self.lang, false);
            }
            DocPos {
                block: prev,
                offset: self.doc.block_display_len(prev, &self.lang),
            }
        } else {
            let Some(next) = (block + 1..hidden.len()).find(|&index| hidden[index].is_none())
            else {
                let last = block;
                return DocPos {
                    block: last,
                    offset: self.doc.block_display_len(last, &self.lang),
                };
            };
            if let Some(Some(block_layout)) = self.block_layouts.get(next) {
                if block_layout.is_placeholder {
                    return DocPos {
                        block: next,
                        offset: 0,
                    };
                }
                let raw = block_layout.source_for_position(point(goal_x, px(0.)));
                return self.doc.clamp_pos_in_block(next, raw, &self.lang, true);
            }
            DocPos {
                block: next,
                offset: 0,
            }
        }
    }

    fn hit_test_point(&self, position: Point<Pixels>) -> (DocPos, Option<(usize, DateTag)>) {
        // If clicking well below the last text block, jump straight to end of last text block.
        if let Some((last_idx, last_layout)) = self
            .block_layouts
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| s.as_ref().map(|l| (i, l)))
            && position.y > last_layout.bounds.bottom() + px(8.)
        {
            return (
                DocPos {
                    block: last_idx,
                    offset: self.doc.block_display_len(last_idx, &self.lang),
                },
                None,
            );
        }

        // First check if directly inside any text block's vertical bounds.
        let mut best_block: Option<usize> = None;
        let mut best_dist = Pixels::MAX;

        for (i, slot) in self.block_layouts.iter().enumerate() {
            let Some(layout) = slot.as_ref() else {
                continue;
            };
            let top = layout.bounds.origin.y;
            let bottom = layout.bounds.bottom();
            if position.y >= top && position.y <= bottom {
                best_block = Some(i);
                break;
            }
            let dist = if position.y < top {
                top - position.y
            } else {
                position.y - bottom
            };
            if dist < best_dist {
                best_dist = dist;
                best_block = Some(i);
            }
        }

        let Some(block_idx) = best_block else {
            let last = self.doc.blocks.len().saturating_sub(1);
            return (
                DocPos {
                    block: last,
                    offset: self.doc.block_display_len(last, &self.lang),
                },
                None,
            );
        };

        let Some(Some(layout)) = self.block_layouts.get(block_idx) else {
            return (
                DocPos {
                    block: block_idx,
                    offset: 0,
                },
                None,
            );
        };

        if layout.is_placeholder {
            return (
                DocPos {
                    block: block_idx,
                    offset: 0,
                },
                None,
            );
        }

        let rel = point(
            (position.x - layout.bounds.origin.x).max(px(0.)),
            (position.y - layout.bounds.origin.y).max(px(0.)),
        );
        let raw_idx = layout.source_for_position(rel);

        // Check if click directly hit inside a Date pill!
        let date_hit = if position.y >= layout.bounds.origin.y
            && position.y <= layout.bounds.bottom()
            && position.x >= layout.bounds.origin.x
        {
            self.doc.date_at_point(block_idx, raw_idx, &self.lang)
        } else {
            None
        };

        let clamped = self
            .doc
            .clamp_pos_in_block(block_idx, raw_idx, &self.lang, false);
        (clamped, date_hit)
    }

    pub fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Right {
            let (pos, _) = self.hit_test_point(event.position);
            if let Some((run, link @ NoteLink::Position(_))) =
                self.link_at(pos.block, event.position)
            {
                self.toggle_link_preview(pos.block, run, &link, cx);
                cx.stop_propagation();
            }
            return;
        }
        self.revealed_variable = false;
        self.search_match = None;
        self.focus_handle.focus(window, cx);
        self.dismiss_suggestion(cx);
        if let Some(state) = &mut self.assistance {
            state.before_backspace = None;
        }
        self.goal_x = None;
        let (pos, date_hit) = self.hit_test_point(event.position);
        if event.click_count == 1
            && !event.modifiers.shift
            && let Some((run, link)) = self.link_at(pos.block, event.position)
        {
            self.dragging = false;
            if !event.modifiers.control
                && !event.modifiers.platform
                && !event.modifiers.alt
                && self.link_is_compact(pos.block, run, &link)
                && match &link {
                    NoteLink::Feed { .. } => true,
                    NoteLink::Web { url, .. } => validate_public_url(url.as_str()).is_some(),
                    _ => false,
                }
            {
                self.toggle_link_preview(pos.block, run, &link, cx);
            } else {
                cx.emit(RichEditorEvent::OpenLink(link));
            }
            return;
        }
        if event.click_count == 1
            && !event.modifiers.shift
            && !event.modifiers.alt
            && let Some(Some(layout)) = self.block_layouts.get(pos.block)
            && let Some((_, names, inline_run)) = layout
                .chips
                .iter()
                .flat_map(|chip| {
                    chip.history_targets()
                        .map(|(range, names)| (range, names, chip.inline_run))
                })
                .find(|(range, _, _)| {
                    range_rects(
                        &layout.layout,
                        (*range).clone(),
                        layout.bounds,
                        layout.line_height,
                        px(2.),
                    )
                    .any(|rect| rect.contains(&event.position))
                })
        {
            self.dragging = false;
            if let Some(run) = inline_run {
                if !self.read_only
                    && let Some(Block::Text { runs, .. }) = self.doc.blocks.get(pos.block)
                {
                    match runs.get(run) {
                        Some(Run::Query(q)) => {
                            cx.emit(RichEditorEvent::OpenQuery(pos.block, run, (**q).clone()))
                        }
                        Some(Run::Formula(source)) => {
                            cx.emit(RichEditorEvent::OpenFormula(pos.block, run, source.clone()))
                        }
                        _ => {}
                    }
                }
            } else {
                cx.emit(RichEditorEvent::OpenVariable(names.to_vec()));
            }
            return;
        }
        if event.click_count == 1 && !event.modifiers.shift {
            if let Some((run_index, tag)) = date_hit {
                self.doc.selection = DocSelection::collapsed(pos);
                self.dragging = false;
                if !self.read_only {
                    cx.emit(RichEditorEvent::OpenDate {
                        target: DateEditTarget::Existing {
                            block: pos.block,
                            run_index,
                        },
                        tag: Some(tag),
                    });
                }
                self.reset_blink(window, cx);
                cx.notify();
                return;
            }
            self.doc.selection = DocSelection::collapsed(pos);
            self.dragging = true;
        } else if event.click_count == 1 && event.modifiers.shift {
            self.doc.selection.head = pos;
            self.reveal_selection();
            self.dragging = true;
        } else if event.click_count == 2 {
            self.doc.select_word_at(pos, &self.lang);
            self.dragging = false;
        } else if event.click_count >= 3 {
            self.doc.select_block(pos.block, &self.lang);
            self.dragging = false;
        }
        self.doc.pending_marks = None;
        self.reset_blink(window, cx);
        cx.notify();
    }

    fn link_at(&self, block: usize, position: Point<Pixels>) -> Option<(usize, NoteLink)> {
        let layout = self.block_layouts.get(block)?.as_ref()?;
        let Block::Text { runs, .. } = self.doc.blocks.get(block)? else {
            return None;
        };
        project_runs(runs, &self.lang)
            .spans
            .into_iter()
            .find_map(|span| {
                let DisplaySpanKind::Link(link) = span.kind else {
                    return None;
                };
                range_rects(
                    &layout.layout,
                    display_offset(&layout.chips, span.range.start)
                        ..display_offset(&layout.chips, span.range.end),
                    layout.bounds,
                    layout.line_height,
                    px(2.),
                )
                .any(|rect| rect.contains(&position))
                .then_some((span.run_index, link))
            })
    }

    pub fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        if !event.dragging() {
            self.dragging = false;
            return;
        }
        let (pos, _) = self.hit_test_point(event.position);
        if self.doc.selection.head != pos {
            self.doc.selection.head = pos;
            self.reveal_selection();
            self.doc.pending_marks = None;
            cx.notify();
        }
    }

    pub fn handle_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        self.click_suggestion(event, cx);
        self.dragging = false;
    }

    pub fn ensure_caret_in_view(&mut self, window: &mut Window) {
        if !self.pending_scroll_to_caret {
            return;
        }
        let pos = self.doc.selection.head;
        let Some(Some(layout)) = self.block_layouts.get(pos.block) else {
            return;
        };
        let caret_rel_y = if layout.is_placeholder {
            px(0.)
        } else {
            layout
                .position_for_source(pos.offset)
                .map_or(px(0.), |p| p.y)
        };
        let caret_top = layout.bounds.origin.y + caret_rel_y;
        let caret_bottom = caret_top + layout.line_height;
        self.ensure_range_in_view(caret_top, caret_bottom, window);
    }

    pub fn ensure_media_in_view(
        &mut self,
        block: usize,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        if self.pending_scroll_to_caret && self.doc.selection.head.block == block {
            let visible_height = (self.scroll_handle.bounds().size.height - px(64.)).max(px(0.));
            self.ensure_range_in_view(
                bounds.top(),
                bounds.top() + bounds.size.height.min(visible_height),
                window,
            );
        }
    }

    fn ensure_range_in_view(&mut self, top: Pixels, bottom: Pixels, window: &mut Window) {
        let viewport = self.scroll_handle.bounds();
        if viewport.size.height <= px(0.) {
            return;
        }
        self.pending_scroll_to_caret = false;
        let margin = px(32.);
        let mut offset = self.scroll_handle.offset();
        let old_y = offset.y;
        if bottom > viewport.bottom() - margin {
            let delta = bottom - (viewport.bottom() - margin);
            offset.y -= delta;
        } else if top < viewport.origin.y + margin {
            let delta = (viewport.origin.y + margin) - top;
            offset.y = (offset.y + delta).min(px(0.));
        }
        if offset.y != old_y {
            self.scroll_handle.set_offset(offset);
            window.refresh();
        }
    }

    fn utf16_to_byte(text: &str, utf16_offset: usize) -> usize {
        let mut units = 0;
        for (byte, ch) in text.char_indices() {
            if units >= utf16_offset {
                return byte;
            }
            units += ch.len_utf16();
        }
        text.len()
    }

    fn byte_to_utf16(text: &str, byte_offset: usize) -> usize {
        let clamped = byte_offset.min(text.len());
        let mut end = clamped;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].encode_utf16().count()
    }

    fn active_block_text(&self) -> String {
        let b = self.doc.selection.head.block;
        match self.doc.blocks.get(b) {
            Some(Block::Text { runs, .. }) => project_runs(runs, &self.lang).text,
            _ => String::new(),
        }
    }
}

impl EntityInputHandler for RichEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.active_block_text();
        let start = Self::utf16_to_byte(&text, range_utf16.start);
        let end = Self::utf16_to_byte(&text, range_utf16.end);
        adjusted_range.replace(Self::byte_to_utf16(&text, start)..Self::byte_to_utf16(&text, end));
        Some(text[start..end].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let text = self.active_block_text();
        let b = self.doc.selection.head.block;
        let (start, end) = if self.doc.selection.anchor.block == b {
            let (s, e) = self.doc.selection.ordered();
            (s.offset, e.offset)
        } else {
            (
                self.doc.selection.head.offset,
                self.doc.selection.head.offset,
            )
        };
        Some(UTF16Selection {
            range: Self::byte_to_utf16(&text, start)..Self::byte_to_utf16(&text, end),
            reversed: self.doc.selection.anchor > self.doc.selection.head,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let (b, range) = self.marked_range.as_ref()?;
        if *b != self.doc.selection.head.block {
            return None;
        }
        let text = self.active_block_text();
        Some(Self::byte_to_utf16(&text, range.start)..Self::byte_to_utf16(&text, range.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let b = self.doc.selection.head.block;
        let was_collapsed = self.doc.selection.is_collapsed();
        let direct = range_utf16.is_none() && self.marked_range.is_none() && was_collapsed;
        let count = self.doc.blocks.len();
        if let Some(r_utf16) = range_utf16 {
            let cur = self.active_block_text();
            let s = Self::utf16_to_byte(&cur, r_utf16.start);
            let e = Self::utf16_to_byte(&cur, r_utf16.end);
            self.doc.selection = DocSelection {
                anchor: DocPos {
                    block: b,
                    offset: s,
                },
                head: DocPos {
                    block: b,
                    offset: e,
                },
            };
        } else if let Some((mb, mrange)) = self.marked_range.take()
            && mb == b
        {
            self.doc.selection = DocSelection {
                anchor: DocPos {
                    block: mb,
                    offset: mrange.start,
                },
                head: DocPos {
                    block: mb,
                    offset: mrange.end,
                },
            };
        }
        self.marked_range = None;
        self.goal_x = None;
        let removed = self.doc.insert_text(text, &self.lang);
        let auto = if direct && matches!(text, " " | "," | "." | "!" | "?" | ";" | ":") {
            self.autocorrect(text)
        } else {
            None
        };
        let same_block =
            (was_collapsed && count == self.doc.blocks.len() && b == self.doc.selection.head.block)
                .then_some(b);
        self.invalidate_prose(window, cx, true, same_block);
        if !text.is_empty() {
            self.allow_punctuation(b);
        }
        if let Some(state) = &mut self.assistance {
            state.before_backspace = auto;
        }
        if !removed.is_empty() {
            cx.emit(RichEditorEvent::RemoveMedia(removed));
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let b = self.doc.selection.head.block;
        if let Some(r_utf16) = range_utf16 {
            let cur = self.active_block_text();
            let s = Self::utf16_to_byte(&cur, r_utf16.start);
            let e = Self::utf16_to_byte(&cur, r_utf16.end);
            self.doc.selection = DocSelection {
                anchor: DocPos {
                    block: b,
                    offset: s,
                },
                head: DocPos {
                    block: b,
                    offset: e,
                },
            };
        } else if let Some((mb, mrange)) = self.marked_range.take()
            && mb == b
        {
            self.doc.selection = DocSelection {
                anchor: DocPos {
                    block: mb,
                    offset: mrange.start,
                },
                head: DocPos {
                    block: mb,
                    offset: mrange.end,
                },
            };
        }
        let start_pos = self.doc.selection.ordered().0;
        let removed = self.doc.insert_text(new_text, &self.lang);
        let end_pos = self.doc.selection.head;
        if !new_text.is_empty() && start_pos.block == end_pos.block {
            self.marked_range = Some((start_pos.block, start_pos.offset..end_pos.offset));
            if let Some(sel_rel) = new_selected_range_utf16 {
                let s = start_pos.offset + Self::utf16_to_byte(new_text, sel_rel.start);
                let e = start_pos.offset + Self::utf16_to_byte(new_text, sel_rel.end);
                self.doc.selection = DocSelection {
                    anchor: DocPos {
                        block: start_pos.block,
                        offset: s,
                    },
                    head: DocPos {
                        block: start_pos.block,
                        offset: e,
                    },
                };
            }
        } else {
            self.marked_range = None;
        }
        self.invalidate(window, cx, true);
        if !removed.is_empty() {
            cx.emit(RichEditorEvent::RemoveMedia(removed));
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let b = self.doc.selection.head.block;
        let layout = self.block_layouts.get(b)?.as_ref()?;
        let text = self.active_block_text();
        let byte_start = Self::utf16_to_byte(&text, range_utf16.start);
        let pt = if layout.is_placeholder {
            point(px(0.), px(0.))
        } else {
            layout
                .position_for_source(byte_start)
                .unwrap_or_else(|| point(px(0.), px(0.)))
        };
        let origin = layout.bounds.origin + pt;
        let _ = element_bounds;
        Some(Bounds::new(origin, size(px(2.), layout.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (pos, _) = self.hit_test_point(point);
        if pos.block != self.doc.selection.head.block {
            return None;
        }
        let text = self.active_block_text();
        Some(Self::byte_to_utf16(&text, pos.offset))
    }
}

/// Custom GPUI Element rendering one rich text block with exact wrapped line layout,
/// rounded date pills, translucent selection rects, and crisp blinking caret.
pub struct RichTextBlockElement {
    editor: Entity<RichEditor>,
    block_index: usize,
    colors: Colors,
    show_placeholder: bool,
    register_input_handler: bool,
    date: chrono::NaiveDate,
    measured: Rc<RefCell<Option<Rc<MeasuredBlock>>>>,
}

#[derive(PartialEq)]
struct MeasurementOptions {
    width: Option<Pixels>,
    colors: Colors,
    date: chrono::NaiveDate,
    placeholder: bool,
    editing: bool,
    marked: Option<Range<usize>>,
}

struct CachedMeasurement {
    block: Block,
    options: MeasurementOptions,
    measured: Rc<MeasuredBlock>,
}

struct MeasuredBlock {
    inline_labels: HashMap<usize, ShapedLine>,
    formulas: HashMap<usize, crate::inline_math::FormulaImage>,
    wrapped: WrappedLine,
    line_height: Pixels,
    projected: Arc<ProjectedBlock>,
    date_suggestions: Vec<(Range<usize>, DateTag)>,
    time_ranges: Vec<Range<usize>>,
    chips: Vec<VariableLayout>,
    display: SharedString,
    is_placeholder: bool,
}

impl RichTextBlockElement {
    pub fn new(
        editor: Entity<RichEditor>,
        block_index: usize,
        colors: Colors,
        show_placeholder: bool,
        register_input_handler: bool,
        date: chrono::NaiveDate,
    ) -> Self {
        Self {
            editor,
            block_index,
            colors,
            show_placeholder,
            register_input_handler,
            date,
            measured: Rc::new(RefCell::new(None)),
        }
    }

    fn measure(
        editor: &RichEditor,
        index: usize,
        colors: Colors,
        placeholder: bool,
        width: Option<Pixels>,
        date: chrono::NaiveDate,
        window: &Window,
    ) -> Rc<MeasuredBlock> {
        let selection = editor.doc.selection;
        let editing = !editor.read_only
            && (selection.anchor.block == index || selection.head.block == index)
            && editor.focus_handle.is_focused(window);
        let marked = editor
            .marked_range
            .as_ref()
            .filter(|(block, _)| *block == index)
            .map(|(_, range)| range.clone());
        let options = MeasurementOptions {
            width,
            colors,
            date,
            placeholder,
            editing,
            marked,
        };
        let block = &editor.doc.blocks[index];
        let mut cache = editor.measured_blocks.borrow_mut();
        if let Some(entry) = cache.get(&index)
            && entry.options == options
            && &entry.block == block
        {
            return entry.measured.clone();
        }
        let measured = Rc::new(Self::shape_for_width(editor, index, &options, window));
        cache.insert(
            index,
            CachedMeasurement {
                block: block.clone(),
                options,
                measured: measured.clone(),
            },
        );
        measured
    }

    fn shape_for_width(
        editor: &RichEditor,
        block_index: usize,
        options: &MeasurementOptions,
        window: &Window,
    ) -> MeasuredBlock {
        let colors = options.colors;
        let (kind, runs) = match editor.doc.blocks.get(block_index) {
            Some(Block::Text { kind, runs, .. }) => (*kind, runs.as_slice()),
            _ => (BlockKind::Paragraph, &[][..]),
        };
        let heading_level = kind.heading_level().unwrap_or(0);
        let is_heading = heading_level > 0;
        let done = matches!(kind, BlockKind::Task { checked: true });
        let font_size = px(if is_heading {
            match heading_level {
                1 => 26.,
                3 => 20.,
                _ => 23.,
            }
        } else {
            16.5
        });
        let mut line_height = px(if is_heading {
            match heading_level {
                1 => 34.,
                3 => 27.,
                _ => 32.,
            }
        } else {
            26.
        });
        let base_font = Font {
            family: crate::ui::NOTE_FONT.into(),
            weight: if is_heading {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            ..Default::default()
        };

        let projected = Arc::new(project_runs(runs, &editor.lang));
        let is_placeholder = projected.text.is_empty() && options.placeholder;
        let mut inline_labels = HashMap::new();
        let mut reservations = HashMap::new();
        let mut formulas = HashMap::new();
        let bold_font = Font {
            weight: FontWeight::BOLD,
            ..base_font.clone()
        };
        let space = "\u{a0}";
        let unit = OnceCell::new();
        let slot_unit = || {
            *unit.get_or_init(|| {
                window
                    .text_system()
                    .shape_line(
                        space.into(),
                        font_size,
                        &[TextRun {
                            len: space.len(),
                            font: bold_font.clone(),
                            ..Default::default()
                        }],
                        None,
                    )
                    .width()
                    .max(px(1.))
            })
        };
        let available_width = options.width.unwrap_or(px(4096.));
        for span in &projected.spans {
            let (text, size, padding, color, weight) = match &span.kind {
                DisplaySpanKind::Query(q) => (
                    editor
                        .query_result(block_index, span.run_index)
                        .unwrap_or("—")
                        .to_owned(),
                    px(q.size.pixels()),
                    if q.highlight { px(12.) } else { px(2.) },
                    if q.highlight { colors.red } else { colors.ink },
                    FontWeight::BOLD,
                ),
                DisplaySpanKind::Formula(source) => {
                    let color = if done { colors.dim } else { colors.ink };
                    if let Some(formula) =
                        crate::inline_math::FormulaImage::new(source, color, window.scale_factor())
                    {
                        let formula_size =
                            formula.fit((available_width - slot_unit() - px(2.)).max(px(1.)));

                        let count = (formula_size.width / slot_unit()).ceil() as usize;
                        reservations.insert(
                            span.range.start,
                            (
                                span.run_index,
                                format!("\u{200b}{}\u{200b}", space.repeat(count)),
                            ),
                        );
                        formulas.insert(span.run_index, formula);
                        continue;
                    }
                    (source.clone(), font_size, px(2.), color, FontWeight::BOLD)
                }
                DisplaySpanKind::Link(link @ (NoteLink::Web { .. } | NoteLink::Feed { .. }))
                    if available_width >= px(WEB_CHIP_CHROME + 26.) + slot_unit() =>
                {
                    (
                        link.label(),
                        px(DATE_LABEL_SIZE),
                        px(WEB_CHIP_CHROME + 2.),
                        colors.ink,
                        FontWeight::SEMIBOLD,
                    )
                }
                _ => continue,
            };
            let run = TextRun {
                len: text.len(),
                font: Font {
                    weight,
                    ..base_font.clone()
                },
                color: color.into(),
                ..Default::default()
            };
            line_height = line_height.max(size + px(11.));
            let (text, label_runs) = window
                .text_system()
                .line_wrapper(run.font.clone(), size)
                .truncate_line(
                    text.into(),
                    (available_width - padding - px(12.)).max(px(24.)),
                    "…",
                    std::slice::from_ref(&run),
                    TruncateFrom::Middle,
                );
            let label = window
                .text_system()
                .shape_line(text, size, &label_runs, None);
            let count = ((label.width() + padding) / slot_unit()).ceil() as usize;
            // Keep the inline label together, with wrap opportunities at both edges.
            let slot = format!("\u{200b}{}\u{200b}", space.repeat(count));
            reservations.insert(span.range.start, (span.run_index, slot));
            inline_labels.insert(span.run_index, label);
        }

        let (display_str, text_runs): (SharedString, Vec<TextRun>) = if is_placeholder {
            let text = editor.placeholder.clone();
            let run = TextRun {
                len: text.len(),
                font: base_font,
                color: colors.dim.opacity(0.65).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            (text, vec![run])
        } else if projected.text.is_empty() {
            (SharedString::from(""), vec![])
        } else {
            let mut truns = Vec::with_capacity(projected.spans.len());
            for span in &projected.spans {
                let len = span.range.len();
                if len == 0 {
                    continue;
                }
                match &span.kind {
                    DisplaySpanKind::Date(_)
                    | DisplaySpanKind::Link(_)
                    | DisplaySpanKind::Query(_)
                    | DisplaySpanKind::Formula(_) => {
                        let mut font = base_font.clone();
                        font.weight = FontWeight::BOLD;
                        truns.push(TextRun {
                            len,
                            font,
                            // Reserve space in the wrapped layout for the pill and its hit target.
                            // The smaller label is painted separately.
                            color: transparent_black(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        });
                    }
                    DisplaySpanKind::Text(marks) => {
                        let mut font = base_font.clone();
                        if marks.bold {
                            font.weight = FontWeight::BOLD;
                        }
                        if marks.italic {
                            font.style = FontStyle::Italic;
                        }
                        let color: Hsla = if done {
                            colors.dim.into()
                        } else {
                            colors.ink.into()
                        };
                        let strikethrough = if done || marks.strike {
                            Some(StrikethroughStyle {
                                thickness: px(1.2),
                                color: Some(color),
                            })
                        } else {
                            None
                        };
                        let underline = options
                            .marked
                            .as_ref()
                            .filter(|m| m.start < span.range.end && m.end > span.range.start)
                            .map(|_| UnderlineStyle {
                                thickness: px(1.5),
                                color: Some(colors.red.into()),
                                wavy: false,
                            });
                        truns.push(TextRun {
                            len,
                            font,
                            color,
                            background_color: None,
                            underline,
                            strikethrough,
                        });
                    }
                }
            }
            (SharedString::from(projected.text.clone()), truns)
        };

        let mut chips = Vec::new();
        // Keep a single source layout while the caret or selection is in the block.
        // Replacing individual expressions here would move the caret and wrap points
        // every time the cursor crossed a chip or an evaluated value changed.
        let projected_chips = if !options.editing
            && let Some(annotations) = editor
                .variables
                .notes
                .get(&editor.variable_note_id)
                .and_then(|lines| lines.get(&block_index))
            && let Some(raw) = editor.variable_raw_lines.get(&block_index)
        {
            variables::project_chips(raw, &projected.without_link_labels(), annotations)
        } else {
            Vec::new()
        };
        let (display_str, text_runs) = augment_variables(
            display_str,
            text_runs,
            projected_chips,
            colors,
            &mut chips,
            &reservations,
        );

        let mut shaped = window
            .text_system()
            .shape_text(
                display_str.clone(),
                font_size,
                &text_runs,
                options.width,
                None,
            )
            .unwrap_or_default();
        let wrapped = shaped.pop().unwrap_or_default();
        let baseline_shift =
            (wrapped.unwrapped_layout.ascent - wrapped.unwrapped_layout.descent) / 2.;
        for formula in formulas.values() {
            let fitted = formula.fit((available_width - slot_unit() - px(2.)).max(px(1.)));
            let baseline = formula.baseline(fitted);
            let above = baseline - baseline_shift;
            let below = fitted.height - baseline + baseline_shift;
            line_height = line_height.max(above.max(below) * 2. + px(6.));
        }

        let date_suggestions = editor.date_suggestions(&projected, options.date);
        let mut excluded = projected
            .spans
            .iter()
            .filter(|span| !matches!(span.kind, DisplaySpanKind::Text(_)) && !span.range.is_empty())
            .map(|span| span.range.clone())
            .collect::<Vec<_>>();
        let mut time_ranges = Vec::new();
        if !excluded.is_empty() {
            excluded.extend(date_suggestions.iter().map(|(range, _)| range.clone()));
            excluded.extend(variables::literal_ranges(&projected.text));
            excluded.sort_unstable_by_key(|range| range.start);
            time_ranges = notatnik_core::time_nlp::extract_times_skipping(
                &projected.without_link_labels(),
                &excluded,
            )
            .into_iter()
            .map(|matched| matched.start_byte..matched.end_byte)
            .collect();
        }
        MeasuredBlock {
            inline_labels,
            formulas,
            wrapped,
            line_height,
            projected,
            date_suggestions,
            time_ranges,
            chips,
            display: display_str,
            is_placeholder,
        }
    }
}

impl Element for RichTextBlockElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Some(("rich-block", self.block_index).into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();

        let editor = self.editor.clone();
        let block_index = self.block_index;
        let colors = self.colors;
        let show_placeholder = self.show_placeholder;
        let measured_slot = self.measured.clone();
        let date = self.date;

        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, cx| {
                let wrap_width = known_dimensions.width.or(match available_space.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let measured = Self::measure(
                    editor.read(cx),
                    block_index,
                    colors,
                    show_placeholder,
                    wrap_width,
                    date,
                    window,
                );
                let sz = measured.wrapped.size(measured.line_height);
                let width = wrap_width.unwrap_or(sz.width);
                let height = sz.height.max(measured.line_height);
                *measured_slot.borrow_mut() = Some(measured);
                size(width, height)
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let mut slot = self.measured.borrow_mut();
        if slot.is_none() {
            *slot = Some(Self::measure(
                self.editor.read(cx),
                self.block_index,
                self.colors,
                self.show_placeholder,
                Some(bounds.size.width),
                self.date,
                window,
            ));
        }
        let mut interactive_hitboxes = Vec::new();
        if let Some(m) = slot.as_ref() {
            let viewport = window.content_mask().bounds;
            if bounds.intersects(&viewport) {
                if !m.is_placeholder {
                    for span in &m.projected.spans {
                        if !matches!(span.kind, DisplaySpanKind::Text(_)) && !span.range.is_empty()
                        {
                            for rect in range_rects(
                                &m.wrapped,
                                display_offset(&m.chips, span.range.start)
                                    ..display_offset(&m.chips, span.range.end),
                                bounds,
                                m.line_height,
                                px(2.),
                            ) {
                                interactive_hitboxes
                                    .push(window.insert_hitbox(rect, HitboxBehavior::Normal));
                            }
                        }
                    }
                }
                for (range, _) in m
                    .chips
                    .iter()
                    .filter(|chip| chip.inline_run.is_none())
                    .flat_map(VariableLayout::history_targets)
                {
                    for rect in
                        range_rects(&m.wrapped, range.clone(), bounds, m.line_height, px(2.))
                    {
                        interactive_hitboxes
                            .push(window.insert_hitbox(rect, HitboxBehavior::Normal));
                    }
                }
                if let Some(assistance) = &self.editor.read(cx).assistance {
                    for hint in assistance.hints(self.block_index, &m.projected.text) {
                        for rect in range_rects(
                            &m.wrapped,
                            display_offset(&m.chips, hint.range.start)
                                ..display_offset(&m.chips, hint.range.end),
                            bounds,
                            m.line_height,
                            px(0.),
                        ) {
                            interactive_hitboxes
                                .push(window.insert_hitbox(rect, HitboxBehavior::Normal));
                        }
                    }
                }
            }
            let block_layout = BlockLayout {
                bounds,
                line_height: m.line_height,
                layout: m.wrapped.clone(),
                is_placeholder: m.is_placeholder,
                chips: m.chips.clone(),
            };
            let idx = self.block_index;
            self.editor.update(cx, |ed, _| {
                if ed.block_layouts.len() <= idx {
                    ed.block_layouts.resize(idx + 1, None);
                }
                if let Some(state) = &mut ed.assistance {
                    state.viewport(idx, &block_layout, &m.projected, viewport);
                }
                ed.block_layouts[idx] = Some(block_layout);
                if ed.doc.selection.head.block == idx {
                    ed.ensure_caret_in_view(window);
                }
            });
        }
        interactive_hitboxes
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        interactive_hitboxes: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let slot = self.measured.borrow();
        let Some(measured) = slot.as_ref() else {
            return;
        };
        let editor_ref = self.editor.read(cx);
        let focused = editor_ref.focus_handle.is_focused(window);
        let read_only = editor_ref.read_only;
        let selection = editor_ref.doc.selection;
        let caret_visible = editor_ref.caret_visible;

        for hitbox in interactive_hitboxes.iter() {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }

        if self.register_input_handler && !read_only {
            window.handle_input(
                &editor_ref.focus_handle,
                ElementInputHandler::new(bounds, self.editor.clone()),
                cx,
            );
        }

        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }

        let display_range = |range: Range<usize>| {
            display_offset(&measured.chips, range.start)..display_offset(&measured.chips, range.end)
        };
        for chip in measured
            .chips
            .iter()
            .filter(|chip| chip.inline_run.is_none())
        {
            for (index, mut rect) in range_rects(
                &measured.wrapped,
                chip.whole.clone(),
                bounds,
                measured.line_height,
                px(1.),
            )
            .enumerate()
            {
                if rect.size.width > px(4.) {
                    rect.origin.x += px(1.);
                    rect.size.width -= px(2.);
                }
                window.paint_quad(PaintQuad {
                    corner_radii: Corners::all(px(7.)),
                    ..fill(rect, self.colors.peach)
                });
                if index == 0 && rect.size.width >= px(25.) {
                    let icon_size = px(15.);
                    let icon_bounds = Bounds::new(
                        rect.origin + point(px(8.), (rect.size.height - icon_size) / 2.),
                        size(icon_size, icon_size),
                    );
                    let _ = window.paint_svg(
                        icon_bounds,
                        I::Brain.path(),
                        None,
                        Default::default(),
                        self.colors.red.into(),
                        cx,
                    );
                }
            }
        }

        let mut pill_labels = Vec::new();
        if !measured.is_placeholder {
            let date_font = Font {
                family: crate::ui::NOTE_FONT.into(),
                weight: FontWeight::BOLD,
                ..Default::default()
            };
            for span in &measured.projected.spans {
                if !matches!(span.kind, DisplaySpanKind::Text(_)) && !span.range.is_empty() {
                    let fragments = range_fragments(
                        &measured.wrapped,
                        display_range(span.range.clone()),
                        bounds,
                        measured.line_height,
                        px(2.),
                    );
                    for (i, (rect, range)) in fragments.into_iter().enumerate() {
                        if matches!(
                            span.kind,
                            DisplaySpanKind::Query(_) | DisplaySpanKind::Formula(_)
                        ) {
                            if matches!(&span.kind, DisplaySpanKind::Query(q) if q.highlight) {
                                window.paint_quad(PaintQuad {
                                    corner_radii: Corners::all(px(7.)),
                                    ..fill(rect, self.colors.peach)
                                });
                            }
                            if i == 0
                                && let Some(formula) = measured.formulas.get(&span.run_index)
                            {
                                let size = formula.fit(rect.size.width);
                                let line = &measured.wrapped.unwrapped_layout;
                                let baseline =
                                    rect.size.height / 2. + (line.ascent - line.descent) / 2.;
                                let bounds = Bounds::new(
                                    rect.origin
                                        + point(
                                            (rect.size.width - size.width) / 2.,
                                            baseline - formula.baseline(size),
                                        ),
                                    size,
                                );
                                let _ = window.paint_image(
                                    bounds,
                                    bounds,
                                    Corners::default(),
                                    formula.image.clone(),
                                    0,
                                    false,
                                );
                            }
                            if i == 0
                                && let Some(label) = measured.inline_labels.get(&span.run_index)
                            {
                                let x = (rect.size.width - label.width()).max(px(0.)) / 2.;
                                let _ = label.paint(
                                    rect.origin + point(x, px(0.)),
                                    rect.size.height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                            continue;
                        }
                        let web = matches!(
                            span.kind,
                            DisplaySpanKind::Link(NoteLink::Web { .. } | NoteLink::Feed { .. })
                        );
                        if let DisplaySpanKind::Link(
                            link @ (NoteLink::Web { .. } | NoteLink::Feed { .. }),
                        ) = &span.kind
                            && let Some(label) = measured.inline_labels.get(&span.run_index)
                        {
                            if i == 0 {
                                let can_expand = self.editor.read(cx).link_is_compact(
                                    self.block_index,
                                    span.run_index,
                                    link,
                                ) && match link {
                                    NoteLink::Web { url, .. } => {
                                        validate_public_url(url.as_str()).is_some()
                                    }
                                    _ => true,
                                };
                                let height = rect.size.height.min(px(22.));
                                let origin =
                                    rect.origin + point(px(1.), (rect.size.height - height) / 2.);
                                let chip =
                                    Bounds::new(origin, size(rect.size.width - px(2.), height));
                                paint_web_chip(chip, link, can_expand, self.colors, window, cx);
                                pill_labels.push((
                                    label.clone(),
                                    origin
                                        + point(
                                            px(WEB_CHIP_PADDING + WEB_CHIP_ICON + WEB_CHIP_GAP),
                                            px(0.),
                                        ),
                                    height,
                                ));
                            }
                            continue;
                        }
                        window.paint_quad(PaintQuad {
                            corner_radii: Corners::all(px(7.)),
                            ..fill(
                                rect,
                                if web {
                                    self.colors.wash
                                } else {
                                    self.colors.peach
                                },
                            )
                        });
                        let with_icon = matches!(span.kind, DisplaySpanKind::Date(_))
                            && i == 0
                            && rect.size.width > px(28.);
                        if with_icon {
                            paint_calendar_icon(
                                point(
                                    rect.origin.x + px(8.),
                                    rect.origin.y + (rect.size.height - px(12.)) / 2.,
                                ),
                                self.colors.red.into(),
                                window,
                            );
                        }
                        let Some(text) = measured.display.get(range) else {
                            continue;
                        };
                        let text = if web && i == 0 {
                            format!("↗ {}", text.trim())
                        } else {
                            text.trim().to_owned()
                        };
                        if !text.is_empty() {
                            let run = TextRun {
                                len: text.len(),
                                font: date_font.clone(),
                                color: if web {
                                    self.colors.ink
                                } else {
                                    self.colors.red
                                }
                                .into(),
                                ..Default::default()
                            };
                            let label = window.text_system().shape_line(
                                text.into(),
                                px(DATE_LABEL_SIZE),
                                &[run],
                                None,
                            );
                            let icon_space = px(if with_icon { 17. } else { 0. });
                            let x = (rect.size.width + icon_space - label.width()) / 2.;
                            pill_labels.push((
                                label,
                                rect.origin + point(x, px(0.)),
                                rect.size.height,
                            ));
                        }
                    }
                }
            }
            let time_bg = self.colors.time_highlight();
            for range in &measured.time_ranges {
                paint_padded_range_rects(
                    &measured.wrapped,
                    display_range(range.clone()),
                    bounds,
                    measured.line_height,
                    time_bg,
                    px(5.),
                    px(2.5),
                    px(2.),
                    window,
                );
            }
            let ignored = self
                .editor
                .read(cx)
                .ignored_date_ranges(self.block_index, &measured.projected.text);
            for (range, _) in &measured.date_suggestions {
                if ignored.contains(range) {
                    continue;
                }
                for rect in range_rects(
                    &measured.wrapped,
                    display_range(range.clone()),
                    bounds,
                    measured.line_height,
                    px(3.),
                ) {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(rect.left(), rect.bottom() - px(2.)),
                            size(rect.size.width, px(1.)),
                        ),
                        self.colors.red.opacity(0.65),
                    ));
                }
            }
        }

        let editor_ref = self.editor.read(cx);
        if let Some((line, range)) = &editor_ref.search_match
            && *line == self.block_index
        {
            paint_range_rects(
                &measured.wrapped,
                display_range(range.clone()),
                bounds,
                measured.line_height,
                self.colors.red.opacity(0.27).into(),
                px(4.),
                px(1.),
                window,
            );
        }

        // 2. Paint selection highlight if selection intersects this block
        if (focused || editor_ref.revealed_variable) && !selection.is_collapsed() {
            let (start, end) = selection.ordered();
            if self.block_index >= start.block && self.block_index <= end.block {
                let lo = if self.block_index == start.block {
                    start.offset
                } else {
                    0
                };
                let hi = if self.block_index == end.block {
                    end.offset
                } else {
                    measured.projected.text.len()
                };
                let sel_color = if editor_ref.revealed_variable {
                    self.colors.red.opacity(0.20).into()
                } else {
                    self.colors.red.opacity(0.18).into()
                };
                if lo < hi && !measured.is_placeholder {
                    paint_range_rects(
                        &measured.wrapped,
                        display_range(lo..hi),
                        bounds,
                        measured.line_height,
                        sel_color,
                        px(4.),
                        px(1.),
                        window,
                    );
                } else if self.block_index < end.block && measured.projected.text.is_empty() {
                    // Highlight empty selected paragraph so multi-line selection looks continuous
                    let rect = Bounds::new(
                        bounds.origin + point(px(0.), px(1.)),
                        size(px(8.), measured.line_height - px(2.)),
                    );
                    window.paint_quad(PaintQuad {
                        corner_radii: Corners::all(px(3.)),
                        ..fill(rect, sel_color)
                    });
                }
            }
        }

        if let Some(assistance) = &editor_ref.assistance
            && !measured.is_placeholder
        {
            for hint in assistance.hints(self.block_index, &measured.projected.text) {
                let tint = match hint.kind {
                    crate::proofreading::Kind::Punctuation => self.colors.red.opacity(0.52),
                    crate::proofreading::Kind::Spelling => self.colors.red.opacity(0.82),
                    crate::proofreading::Kind::Repetition => self.colors.dim.opacity(0.48),
                };
                for rect in range_rects(
                    &measured.wrapped,
                    display_range(hint.range.clone()),
                    bounds,
                    measured.line_height,
                    px(3.),
                ) {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(rect.left(), rect.bottom() - px(2.)),
                            size(rect.size.width, px(1.)),
                        ),
                        tint,
                    ));
                }
            }
        }

        // 3. Paint text glyphs
        let _ = measured.wrapped.paint(
            bounds.origin,
            measured.line_height,
            TextAlign::Left,
            Some(bounds),
            window,
            cx,
        );
        for (label, origin, height) in pill_labels {
            let _ = label.paint(origin, height, TextAlign::Left, None, window, cx);
        }

        // 4. Paint blinking Apple-style caret
        if focused
            && !read_only
            && caret_visible
            && selection.is_collapsed()
            && selection.head.block == self.block_index
        {
            let caret_pt = if measured.is_placeholder || measured.projected.text.is_empty() {
                point(px(0.), px(0.))
            } else {
                measured
                    .wrapped
                    .position_for_index(
                        display_offset(&measured.chips, selection.head.offset),
                        measured.line_height,
                    )
                    .unwrap_or_else(|| point(px(0.), px(0.)))
            };
            let caret_bounds = Bounds::new(
                bounds.origin + caret_pt + point(px(0.), px(2.)),
                size(px(2.), measured.line_height - px(4.)),
            );
            window.paint_quad(PaintQuad {
                corner_radii: Corners::all(px(1.)),
                ..fill(caret_bounds, self.colors.red)
            });
        }
    }
}

fn augment_variables(
    source: SharedString,
    runs: Vec<TextRun>,
    annotations: Vec<(Range<usize>, &variables::Chip)>,
    colors: Colors,
    chips: &mut Vec<VariableLayout>,
    reservations: &HashMap<usize, (usize, String)>,
) -> (SharedString, Vec<TextRun>) {
    if annotations.is_empty() && reservations.is_empty() {
        return (source, runs);
    }
    let foreground = colors.red.into();
    let mut display = String::new();
    let mut styled = Vec::new();
    let mut run_start = 0;
    let mut consumed = 0;
    let mut annotations = annotations.iter().peekable();
    for run in runs {
        let run_end = run_start + run.len;
        if let Some((index, spaces)) = reservations.get(&run_start) {
            let start = display.len();
            display.push_str(spaces);
            styled.push(TextRun {
                len: spaces.len(),
                ..run
            });
            chips.push(VariableLayout {
                source: run_start..run_end,
                label_start: start,
                value_start: start + spaces.len() / 2,
                whole: start..display.len(),
                names: vec![],
                occurrences: vec![],
                inline_run: Some(*index),
            });
            run_start = run_end;
            continue;
        }
        let mut start = run_start.max(consumed);
        while let Some((range, chip)) = annotations
            .peek()
            .filter(|(range, _)| range.start < run_end)
        {
            if start < range.start {
                display.push_str(&source[start..range.start]);
                styled.push(TextRun {
                    len: range.start - start,
                    ..run.clone()
                });
            }
            let whole_start = display.len();
            // Reserve a slot for the icon in the wrapped layout without adding it to the source.
            display.push_str("\u{a0}\u{a0}\u{2007}\u{2007}\u{a0}");
            let label_start = display.len();
            let mut occurrences = Vec::new();
            let mut operation_range = None;
            if !chip.occurrences.is_empty() {
                let mut cursor = 0;
                for (occurrence, name) in chip.occurrence_ranges() {
                    display.push_str(&chip.source[cursor..occurrence.start]);
                    let start = display.len();
                    display.push_str(&chip.source[occurrence.clone()]);
                    occurrences.push((start..display.len(), vec![name.to_owned()]));
                    cursor = occurrence.end;
                }
                display.push_str(&chip.source[cursor..]);
            } else {
                display.push_str(
                    &chip
                        .display_name()
                        .chars()
                        .take(64)
                        .collect::<String>()
                        .replace(' ', "\u{a0}"),
                );
                if let Some(operation) = chip.operation_label() {
                    let operation_start = display.len();
                    display.push('\u{a0}');
                    display.push_str(&operation.replace(' ', "\u{a0}"));
                    let operation_end = display.len();
                    display.push_str("\u{a0}\u{2192}");
                    operation_range = Some(operation_start..operation_end);
                }
            }
            let value_start = display.len();
            if let Some(operation) = operation_range {
                styled.push(TextRun {
                    len: operation.start - whole_start,
                    color: foreground,
                    ..run.clone()
                });
                styled.push(TextRun {
                    len: operation.end - operation.start,
                    font: Font {
                        weight: FontWeight::SEMIBOLD,
                        ..run.font.clone()
                    },
                    color: foreground,
                    ..run.clone()
                });
                styled.push(TextRun {
                    len: value_start - operation.end,
                    color: foreground,
                    ..run.clone()
                });
            } else {
                styled.push(TextRun {
                    len: value_start - whole_start,
                    color: foreground,
                    ..run.clone()
                });
            }
            let label = format!(
                "\u{a0}\u{a0}\u{a0}{}\u{a0}\u{a0}",
                chip.label().replace(' ', "\u{a0}")
            );
            display.push_str(&label);
            styled.push(TextRun {
                len: label.len(),
                font: Font {
                    weight: FontWeight::BOLD,
                    ..run.font.clone()
                },
                color: foreground,
                ..Default::default()
            });
            chips.push(VariableLayout {
                source: range.clone(),
                label_start,
                value_start,
                whole: whole_start..display.len(),
                inline_run: None,
                names: chip.history_names().to_vec(),
                occurrences,
            });
            start = range.end;
            consumed = range.end;
            annotations.next();
        }
        if start < run_end {
            display.push_str(&source[start..run_end]);
            styled.push(TextRun {
                len: run_end - start,
                ..run
            });
        }
        run_start = run_end;
    }
    (display.into(), styled)
}

#[cfg(test)]
mod variable_layout_tests {
    use super::{Colors, SharedString, TextRun, augment_variables, display_offset, rgb, variables};

    #[test]
    fn adjacent_chips_keep_exact_source_boundaries_through_styled_runs() {
        let body = "$ż = 4\n$b = 8\n$ż$b!";
        let view = variables::evaluate(&[variables::NoteSource {
            id: "n",
            title: "",
            body,
            modified: 0,
            times: &[],
            conflict: false,
        }]);
        let source: SharedString = "$ż$b!".into();
        let annotations = variables::project_chips(&source, &source, &view.notes["n"][&2]);
        let ink = rgb(0x222222);
        let colors = Colors {
            paper: ink,
            ink,
            dim: ink,
            wash: ink,
            line: ink,
            red: ink,
            peach: ink,
        };
        let runs = vec![
            TextRun {
                len: 1,
                ..Default::default()
            },
            TextRun {
                len: source.len() - 1,
                ..Default::default()
            },
        ];
        let mut chips = Vec::new();
        let (display, runs) = augment_variables(
            source,
            runs,
            annotations,
            colors,
            &mut chips,
            &Default::default(),
        );
        assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), display.len());
        assert_eq!(display_offset(&chips, 3), chips[1].whole.start);
        assert_eq!(display_offset(&chips, 5), display.len() - 1);
        assert_eq!(
            &*display,
            concat!(
                "\u{a0}\u{a0}\u{2007}\u{2007}\u{a0}ż\u{a0}\u{a0}\u{a0}4\u{a0}\u{a0}",
                "\u{a0}\u{a0}\u{2007}\u{2007}\u{a0}b\u{a0}\u{a0}\u{a0}8\u{a0}\u{a0}!",
            ),
        );
        assert_eq!(chips[0].names, ["ż", "b"]);
    }

    #[test]
    fn operation_chips_show_the_applied_change_before_the_result() {
        let body = "$cecylia = 0\n$cecylia += 111";
        let view = variables::evaluate(&[variables::NoteSource {
            id: "n",
            title: "",
            body,
            modified: 0,
            times: &[],
            conflict: false,
        }]);
        let raw = "$cecylia += 111";
        let annotations = variables::project_chips(raw, raw, &view.notes["n"][&1]);
        let ink = rgb(0x222222);
        let colors = Colors {
            paper: ink,
            ink,
            dim: ink,
            wash: ink,
            line: ink,
            red: ink,
            peach: ink,
        };
        let runs = vec![TextRun {
            len: raw.len(),
            ..Default::default()
        }];
        let mut chips = Vec::new();
        let (display, runs) = augment_variables(
            raw.into(),
            runs,
            annotations,
            colors,
            &mut chips,
            &Default::default(),
        );
        assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), display.len());
        assert_eq!(
            &*display,
            concat!(
                "\u{a0}\u{a0}\u{2007}\u{2007}\u{a0}cecylia\u{a0}+111\u{a0}→",
                "\u{a0}\u{a0}\u{a0}111\u{a0}\u{a0}",
            ),
        );
        assert_eq!(chips[0].names, ["cecylia"]);
    }

    #[test]
    fn a_formula_has_a_history_target_for_each_occurrence() {
        let body = "$wynik = $ż + $ż";
        let view = variables::evaluate(&[variables::NoteSource {
            id: "n",
            title: "",
            body,
            modified: 0,
            times: &[],
            conflict: false,
        }]);
        let annotations = variables::project_chips(body, body, &view.notes["n"][&0]);
        let ink = rgb(0x222222);
        let colors = Colors {
            paper: ink,
            ink,
            dim: ink,
            wash: ink,
            line: ink,
            red: ink,
            peach: ink,
        };
        let runs = vec![TextRun {
            len: body.len(),
            ..Default::default()
        }];
        let mut chips = Vec::new();
        let (display, _) = augment_variables(
            body.into(),
            runs,
            annotations,
            colors,
            &mut chips,
            &Default::default(),
        );
        let targets = chips[0]
            .history_targets()
            .take(3)
            .map(|(range, names)| (&display[range.clone()], names[0].as_str()))
            .collect::<Vec<_>>();
        assert_eq!(targets, [("$wynik", "wynik"), ("$ż", "ż"), ("$ż", "ż")]);
        assert_ne!(chips[0].occurrences[1].0, chips[0].occurrences[2].0);
    }
}

fn range_rects(
    wrapped: &WrappedLineLayout,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    v_inset: Pixels,
) -> impl Iterator<Item = Bounds<Pixels>> {
    range_fragments(wrapped, range, bounds, line_height, v_inset)
        .into_iter()
        .map(|(rect, _)| rect)
}

fn range_fragments(
    wrapped: &WrappedLineLayout,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    v_inset: Pixels,
) -> Vec<(Bounds<Pixels>, Range<usize>)> {
    let layout = wrapped;
    let total_len = layout.len();
    let range_start = range.start.min(total_len);
    let range_end = range.end.min(total_len);
    if range_start >= range_end {
        return Vec::new();
    }

    let mut rects = Vec::new();
    let first_row = layout.wrap_boundaries.partition_point(|boundary| {
        layout.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index <= range_start
    });
    let wrap_indices = layout.wrap_boundaries.iter().map(|boundary| {
        layout.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
    });
    let mut line_start_ix = first_row
        .checked_sub(1)
        .and_then(|row| wrap_indices.clone().nth(row))
        .unwrap_or(0);
    let line_ends = wrap_indices
        .skip(first_row)
        .chain(std::iter::once(total_len));
    for (row, line_end_ix) in (first_row..).zip(line_ends) {
        if line_start_ix >= range_end {
            break;
        }
        let seg_start = range_start.max(line_start_ix);
        let seg_end = range_end.min(line_end_ix);
        if seg_start < seg_end {
            let line_start_x = layout.unwrapped_layout.x_for_index(line_start_ix);
            let x0 = layout.unwrapped_layout.x_for_index(seg_start) - line_start_x;
            let x1 = layout.unwrapped_layout.x_for_index(seg_end) - line_start_x;
            if x1 > x0 {
                let y = row as f32 * line_height;
                rects.push((
                    Bounds::new(
                        bounds.origin + point(x0, y + v_inset),
                        size(x1 - x0, (line_height - v_inset * 2.).max(px(4.))),
                    ),
                    seg_start..seg_end,
                ));
            }
        }
        line_start_ix = line_end_ix;
    }
    rects
}

#[allow(clippy::too_many_arguments)]
fn paint_calendar_icon(origin: Point<Pixels>, color: Hsla, window: &mut Window) {
    // Outer rounded calendar frame
    let frame = Bounds::new(origin + point(px(0.), px(1.5)), size(px(11.5), px(10.5)));
    window.paint_quad(PaintQuad {
        bounds: frame,
        corner_radii: Corners::all(px(2.5)),
        background: transparent_black().into(),
        border_widths: Edges::all(px(1.2)),
        border_color: color,
        border_style: BorderStyle::Solid,
    });
    // Header divider bar
    window.paint_quad(fill(
        Bounds::new(origin + point(px(1.), px(4.8)), size(px(9.5), px(1.1))),
        color,
    ));
    // Left & right top rings
    for dx in [2.6, 7.6] {
        window.paint_quad(PaintQuad {
            corner_radii: Corners::all(px(0.6)),
            ..fill(
                Bounds::new(origin + point(px(dx), px(0.)), size(px(1.3), px(2.8))),
                color,
            )
        });
    }
}

fn paint_web_chip(
    bounds: Bounds<Pixels>,
    link: &NoteLink,
    can_expand: bool,
    colors: Colors,
    window: &mut Window,
    cx: &mut App,
) {
    window.paint_quad(PaintQuad {
        corner_radii: Corners::all(bounds.size.height / 2.),
        border_widths: Edges::all(px(1.)),
        border_color: colors.line.into(),
        ..fill(bounds, colors.wash)
    });

    let icon_bounds = |x, side| {
        Bounds::new(
            bounds.origin + point(x, (bounds.size.height - side) / 2.),
            size(side, side),
        )
    };
    let leading = icon_bounds(px(WEB_CHIP_PADDING), px(WEB_CHIP_ICON));
    let favicon = (!can_expand)
        .then(|| link.favicon_url())
        .flatten()
        .and_then(|url| {
            window
                .use_asset::<crate::note_links::Favicon>(&url, cx)
                .flatten()
        });
    if let Some(image) = favicon {
        let _ = window.paint_image(leading, leading, Corners::all(px(3.)), image, 0, false);
    } else {
        let icon = if matches!(link, NoteLink::Feed { .. }) {
            I::Rss
        } else {
            I::Globe
        };
        let _ = window.paint_svg(
            leading,
            icon.path(),
            None,
            Default::default(),
            colors.red.into(),
            cx,
        );
    }

    let action = if can_expand {
        I::Maximize
    } else {
        I::ExternalLink
    };
    let trailing = icon_bounds(
        bounds.size.width - px(WEB_CHIP_PADDING + WEB_CHIP_ACTION),
        px(WEB_CHIP_ACTION),
    );
    let _ = window.paint_svg(
        trailing,
        action.path(),
        None,
        Default::default(),
        colors.dim.into(),
        cx,
    );
}

/// Clip multi-line fills to the wrapped rows in the scroll viewport.
fn visible_fill_range(
    wrapped: &WrappedLineLayout,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    viewport: Bounds<Pixels>,
) -> Range<usize> {
    let line_start = |row: usize| {
        if row == 0 {
            return 0;
        }
        wrapped
            .wrap_boundaries
            .get(row - 1)
            .map_or(wrapped.len(), |boundary| {
                wrapped.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
            })
    };
    let first = ((viewport.top() - bounds.top()) / line_height).floor() as usize;
    let end = ((viewport.bottom() - bounds.top()) / line_height).ceil() as usize;
    range.start.max(line_start(first))..range.end.min(line_start(end))
}

fn paint_range_rects(
    wrapped: &WrappedLine,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    color: Hsla,
    radius: Pixels,
    v_inset: Pixels,
    window: &mut Window,
) {
    let range = visible_fill_range(
        wrapped,
        range,
        bounds,
        line_height,
        window.content_mask().bounds,
    );
    for rect in range_rects(wrapped, range, bounds, line_height, v_inset) {
        window.paint_quad(PaintQuad {
            corner_radii: Corners::all(radius),
            ..fill(rect, color)
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_padded_range_rects(
    wrapped: &WrappedLine,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    color: Hsla,
    radius: Pixels,
    v_inset: Pixels,
    h_pad: Pixels,
    window: &mut Window,
) {
    let range = visible_fill_range(
        wrapped,
        range,
        bounds,
        line_height,
        window.content_mask().bounds,
    );
    for mut rect in range_rects(wrapped, range, bounds, line_height, v_inset) {
        let min_x = bounds.origin.x - px(2.);
        let new_x = (rect.origin.x - h_pad).max(min_x);
        let extra_left = rect.origin.x - new_x;
        rect.origin.x = new_x;
        rect.size.width += extra_left + h_pad;
        window.paint_quad(PaintQuad {
            corner_radii: Corners::all(radius),
            ..fill(rect, color)
        });
    }
}
