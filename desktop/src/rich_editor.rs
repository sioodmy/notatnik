mod assistance;

use crate::rich_doc::{
    Block, BlockKind, DateEditTarget, DateTag, DisplaySpanKind, DocPos, DocSelection, Mark, Marks,
    ProjectedBlock, RichDoc, project_runs,
};
use crate::ui::Colors;
use assistance::Assistance;
use gpui::{prelude::*, *};
use std::cell::{OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum RichEditorEvent {
    Change,
    Suggestions,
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
}

pub struct RichEditor {
    pub focus_handle: FocusHandle,
    pub doc: RichDoc,
    pub scroll_handle: ScrollHandle,
    lang: String,
    placeholder: SharedString,
    read_only: bool,
    marked_range: Option<(usize, Range<usize>)>, // (block_idx, byte range in display text)
    block_layouts: Vec<Option<BlockLayout>>,
    dragging: bool,
    goal_x: Option<Pixels>,
    caret_visible: bool,
    blink_epoch: u64,
    cached_markdown: OnceCell<String>,
    assistance: Option<Assistance>,
    pending_scroll_to_caret: bool,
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
        model: crate::proofreading::Model,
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
            lang: lang.to_owned(),
            placeholder: placeholder.into(),
            read_only,
            marked_range: None,
            block_layouts: vec![None; block_count],
            dragging: false,
            goal_x: None,
            caret_visible: true,
            blink_epoch: 0,
            cached_markdown: OnceCell::from(body.to_owned()),
            assistance: (!read_only).then(|| Assistance::new(model)),
            pending_scroll_to_caret: false,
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
        self.doc.replace_from_markdown(body, &self.lang);
        self.marked_range = None;
        self.block_layouts.resize(self.doc.blocks.len(), None);
        self.cached_markdown = OnceCell::from(body.to_owned());
        if let Some(state) = &mut self.assistance {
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
        self.block_layouts.resize(self.doc.blocks.len(), None);
        if let Some(state) = &mut self.assistance {
            state.invalidate(changed_block);
        }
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

    pub fn insert_media(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.doc.insert_media(id);
        self.invalidate(window, cx, true);
    }

    pub fn insert_dictated_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let cleaned = text.trim();
        if cleaned.is_empty() {
            return;
        }
        // Add a clean leading space when appending directly after non-whitespace text.
        let needs_space = {
            let pos = self.doc.selection.head;
            if self.doc.selection.is_collapsed()
                && let Some(Block::Text { runs, .. }) = self.doc.blocks.get(pos.block)
            {
                let proj = project_runs(runs, &self.lang);
                let idx = pos.offset.min(proj.text.len());
                proj.text[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|ch| !ch.is_whitespace() && !matches!(ch, '(' | '[' | '"'))
            } else {
                false
            }
        };
        let payload = if needs_space {
            format!(" {cleaned}")
        } else {
            cleaned.to_owned()
        };
        let first = self.doc.selection.ordered().0.block;
        let removed = self.doc.insert_text(&payload, &self.lang);
        self.focus_handle.focus(window, cx);
        self.invalidate(window, cx, true);
        self.allow_punctuation(first);
        if !removed.is_empty() {
            cx.emit(RichEditorEvent::RemoveMedia(removed));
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
        self.doc.focus_line(line_0based, utf16_col, &self.lang);
        self.pending_scroll_to_caret = true;
        cx.notify();
    }

    pub fn date_at_cursor(&self) -> Option<(DateEditTarget, DateTag)> {
        self.doc
            .date_at_cursor(&self.lang)
            .map(|(block, run_index, tag)| (DateEditTarget::Existing { block, run_index }, tag))
    }

    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
                self.goal_x = None;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "c" if cmd => {
                if let Some(plain) = self.doc.copy_selection(&self.lang) {
                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                }
                return true;
            }
            "x" if cmd && !shift && !self.read_only => {
                if let Some((plain, removed)) = self.doc.cut_selection(&self.lang) {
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
                    let removed = self.doc.insert_text(&text, &self.lang);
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
                self.toggle_block_kind(BlockKind::Heading, window, cx);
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
            "backspace" if !self.read_only => {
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
                self.doc.move_horizontal(false, cmd, shift, &self.lang);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "right" => {
                self.goal_x = None;
                self.doc.move_horizontal(true, cmd, shift, &self.lang);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "up" => {
                self.move_vertical(false, shift);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "down" => {
                self.move_vertical(true, shift);
                self.pending_scroll_to_caret = true;
                self.reset_blink(window, cx);
                cx.notify();
                return true;
            }
            "home" => {
                self.goal_x = None;
                if cmd {
                    self.doc.move_to_doc_edge(false, shift, &self.lang);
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
                    block_layout
                        .layout
                        .position_for_index(pos.offset, block_layout.line_height)
                }
            })
            .unwrap_or_else(|| point(px(0.), px(0.)));

        let goal_x = *self.goal_x.get_or_insert(current_pt.x);

        let next_pos = if let Some(Some(block_layout)) = self.block_layouts.get(pos.block) {
            let lh = block_layout.line_height;
            let total_h = block_layout.layout.size(lh).height;
            if !down && current_pt.y >= lh - px(1.) {
                let target = point(goal_x, (current_pt.y - lh).max(px(0.)));
                let raw = match block_layout.layout.closest_index_for_position(target, lh) {
                    Ok(i) | Err(i) => i,
                };
                self.doc
                    .clamp_pos_in_block(pos.block, raw, &self.lang, false)
            } else if down && current_pt.y + lh < total_h - px(1.) {
                let target = point(goal_x, current_pt.y + lh);
                let raw = match block_layout.layout.closest_index_for_position(target, lh) {
                    Ok(i) | Err(i) => i,
                };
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
        if !down {
            if block == 0 {
                return DocPos {
                    block: 0,
                    offset: 0,
                };
            }
            let prev = block - 1;
            if let Some(Some(block_layout)) = self.block_layouts.get(prev) {
                if block_layout.is_placeholder {
                    return DocPos {
                        block: prev,
                        offset: 0,
                    };
                }
                let lh = block_layout.line_height;
                let last_y = (block_layout.layout.size(lh).height - lh).max(px(0.));
                let raw = match block_layout
                    .layout
                    .closest_index_for_position(point(goal_x, last_y), lh)
                {
                    Ok(i) | Err(i) => i,
                };
                return self.doc.clamp_pos_in_block(prev, raw, &self.lang, false);
            }
            DocPos {
                block: prev,
                offset: self.doc.block_display_len(prev, &self.lang),
            }
        } else {
            if block + 1 >= self.doc.blocks.len() {
                let last = self.doc.blocks.len().saturating_sub(1);
                return DocPos {
                    block: last,
                    offset: self.doc.block_display_len(last, &self.lang),
                };
            }
            let next = block + 1;
            if let Some(Some(block_layout)) = self.block_layouts.get(next) {
                if block_layout.is_placeholder {
                    return DocPos {
                        block: next,
                        offset: 0,
                    };
                }
                let lh = block_layout.line_height;
                let raw = match block_layout
                    .layout
                    .closest_index_for_position(point(goal_x, px(0.)), lh)
                {
                    Ok(i) | Err(i) => i,
                };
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
        let raw_idx = match layout
            .layout
            .closest_index_for_position(rel, layout.line_height)
        {
            Ok(i) | Err(i) => i,
        };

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
        self.focus_handle.focus(window, cx);
        self.dismiss_suggestion(cx);
        if let Some(state) = &mut self.assistance {
            state.before_backspace = None;
        }
        self.goal_x = None;
        let (pos, date_hit) = self.hit_test_point(event.position);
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
        let viewport = self.scroll_handle.bounds();
        if viewport.size.height <= px(0.) {
            return;
        }
        self.pending_scroll_to_caret = false;
        let caret_rel_y = if layout.is_placeholder {
            px(0.)
        } else {
            layout
                .layout
                .position_for_index(pos.offset, layout.line_height)
                .map_or(px(0.), |p| p.y)
        };
        let caret_top = layout.bounds.origin.y + caret_rel_y;
        let caret_bottom = caret_top + layout.line_height;
        let margin = px(32.);
        let mut offset = self.scroll_handle.offset();
        let old_y = offset.y;
        if caret_bottom > viewport.bottom() - margin {
            let delta = caret_bottom - (viewport.bottom() - margin);
            offset.y -= delta;
        } else if caret_top < viewport.origin.y + margin {
            let delta = (viewport.origin.y + margin) - caret_top;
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
                .layout
                .position_for_index(byte_start, layout.line_height)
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
    measured: Rc<RefCell<Option<MeasuredBlock>>>,
}

struct MeasuredBlock {
    wrapped: WrappedLine,
    line_height: Pixels,
    projected: Arc<ProjectedBlock>,
    is_placeholder: bool,
}

impl RichTextBlockElement {
    pub fn new(
        editor: Entity<RichEditor>,
        block_index: usize,
        colors: Colors,
        show_placeholder: bool,
        register_input_handler: bool,
    ) -> Self {
        Self {
            editor,
            block_index,
            colors,
            show_placeholder,
            register_input_handler,
            measured: Rc::new(RefCell::new(None)),
        }
    }

    fn shape_for_width(
        editor: &RichEditor,
        block_index: usize,
        colors: Colors,
        show_placeholder: bool,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> MeasuredBlock {
        let style = window.text_style();
        let (kind, runs) = match editor.doc.blocks.get(block_index) {
            Some(Block::Text { kind, runs }) => (*kind, runs.as_slice()),
            _ => (BlockKind::Paragraph, &[][..]),
        };
        let is_heading = kind == BlockKind::Heading;
        let done = matches!(kind, BlockKind::Task { checked: true });
        let font_size = px(if is_heading { 23. } else { 16.5 });
        let line_height = px(if is_heading { 32. } else { 26. });

        let projected = Arc::new(project_runs(runs, &editor.lang));
        let is_placeholder = projected.text.is_empty() && show_placeholder;

        let (display_str, text_runs): (SharedString, Vec<TextRun>) = if is_placeholder {
            let mut font = style.font();
            if is_heading {
                font.weight = FontWeight::BOLD;
            }
            let text = editor.placeholder.clone();
            let run = TextRun {
                len: text.len(),
                font,
                color: colors.dim.opacity(0.65).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            (text, vec![run])
        } else if projected.text.is_empty() {
            let mut font = style.font();
            if is_heading {
                font.weight = FontWeight::BOLD;
            }
            (SharedString::from(""), vec![])
        } else {
            let base_font = style.font();
            let mut truns = Vec::with_capacity(projected.spans.len());
            let marked = editor
                .marked_range
                .as_ref()
                .filter(|(bi, _)| *bi == block_index)
                .map(|(_, r)| r.clone());

            for span in &projected.spans {
                let len = span.range.len();
                if len == 0 {
                    continue;
                }
                match &span.kind {
                    DisplaySpanKind::Date(_) => {
                        let mut font = base_font.clone();
                        font.weight = FontWeight::MEDIUM;
                        truns.push(TextRun {
                            len,
                            font,
                            color: colors.red.into(),
                            // Painted manually as rounded pill background before text
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        });
                    }
                    DisplaySpanKind::Text(marks) => {
                        let mut font = base_font.clone();
                        if is_heading || marks.bold {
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
                        let underline = marked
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

        let mut shaped = window
            .text_system()
            .shape_text(display_str, font_size, &text_runs, wrap_width, None)
            .unwrap_or_default();
        let wrapped = shaped.pop().unwrap_or_default();
        MeasuredBlock {
            wrapped,
            line_height,
            projected,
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

        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, cx| {
                let wrap_width = known_dimensions.width.or(match available_space.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let measured = Self::shape_for_width(
                    editor.read(cx),
                    block_index,
                    colors,
                    show_placeholder,
                    wrap_width,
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
            *slot = Some(Self::shape_for_width(
                self.editor.read(cx),
                self.block_index,
                self.colors,
                self.show_placeholder,
                Some(bounds.size.width),
                window,
            ));
        }
        let mut interactive_hitboxes = Vec::new();
        if let Some(m) = slot.as_ref() {
            if !m.is_placeholder {
                for span in &m.projected.spans {
                    if matches!(span.kind, DisplaySpanKind::Date(_)) && !span.range.is_empty() {
                        for rect in range_rects(
                            &m.wrapped,
                            span.range.clone(),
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
            let editor = self.editor.read(cx);
            if bounds.intersects(&window.content_mask().bounds)
                && let Some(assistance) = &editor.assistance
            {
                for hint in assistance.hints(self.block_index, &m.projected.text) {
                    for rect in range_rects(
                        &m.wrapped,
                        hint.range.clone(),
                        bounds,
                        m.line_height,
                        px(0.),
                    ) {
                        interactive_hitboxes
                            .push(window.insert_hitbox(rect, HitboxBehavior::Normal));
                    }
                }
            }
            let block_layout = BlockLayout {
                bounds,
                line_height: m.line_height,
                layout: m.wrapped.clone(),
                is_placeholder: m.is_placeholder,
            };
            let idx = self.block_index;
            self.editor.update(cx, |ed, _| {
                if ed.block_layouts.len() <= idx {
                    ed.block_layouts.resize(idx + 1, None);
                }
                if let Some(state) = &mut ed.assistance {
                    state.viewport(
                        idx,
                        &block_layout,
                        &m.projected,
                        window.content_mask().bounds,
                    );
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

        if !read_only {
            for hitbox in interactive_hitboxes.iter() {
                window.set_cursor_style(CursorStyle::PointingHand, hitbox);
            }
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

        // 1. Paint rounded date pill backgrounds + crisp calendar icon
        if !measured.is_placeholder {
            for span in &measured.projected.spans {
                if matches!(span.kind, DisplaySpanKind::Date(_)) && !span.range.is_empty() {
                    let rects = range_rects(
                        &measured.wrapped,
                        span.range.clone(),
                        bounds,
                        measured.line_height,
                        px(2.),
                    );
                    for (ri, rect) in rects.iter().enumerate() {
                        window.paint_quad(PaintQuad {
                            corner_radii: Corners::all(px(7.)),
                            ..fill(*rect, self.colors.peach)
                        });
                        if ri == 0 && rect.size.width > px(18.) {
                            paint_calendar_icon(
                                point(
                                    rect.origin.x + px(6.),
                                    rect.origin.y + (rect.size.height - px(12.)) / 2.,
                                ),
                                self.colors.red.into(),
                                window,
                            );
                        }
                    }
                }
            }
        }

        // 2. Paint selection highlight if selection intersects this block
        if focused && !selection.is_collapsed() {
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
                let sel_color: Hsla = self.colors.red.opacity(0.18).into();
                if lo < hi && !measured.is_placeholder {
                    paint_range_rects(
                        &measured.wrapped,
                        lo..hi,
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
                    crate::proofreading::Kind::Grammar | crate::proofreading::Kind::Punctuation => {
                        self.colors.red.opacity(0.52)
                    }
                    crate::proofreading::Kind::Repetition => self.colors.dim.opacity(0.48),
                };
                for rect in range_rects(
                    &measured.wrapped,
                    hint.range.clone(),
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
                    .position_for_index(selection.head.offset, measured.line_height)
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

fn range_rects(
    wrapped: &WrappedLineLayout,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    v_inset: Pixels,
) -> Vec<Bounds<Pixels>> {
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
                rects.push(Bounds::new(
                    bounds.origin + point(x0, y + v_inset),
                    size(x1 - x0, (line_height - v_inset * 2.).max(px(4.))),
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
    for rect in range_rects(wrapped, range, bounds, line_height, v_inset) {
        window.paint_quad(PaintQuad {
            corner_radii: Corners::all(radius),
            ..fill(rect, color)
        });
    }
}
