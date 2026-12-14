use super::*;
use crate::proofreading::{self, Hint, Kind, Model, Outcome, Slice};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

const DEBOUNCE: Duration = Duration::from_millis(650);
const RETRY: Duration = Duration::from_secs(8);
const SLICE_BYTES: usize = 1_200;

pub(super) struct Assistance {
    model: Model,
    revision: Arc<()>,
    changed: Instant,
    visible: BTreeMap<usize, (Arc<ProjectedBlock>, Range<usize>)>,
    scanned: Vec<Slice>,
    repeats: Vec<Hint>,
    checked: VecDeque<(Slice, Option<Hint>)>,
    grammar: Vec<Hint>,
    request: Option<(Slice, async_channel::Receiver<Outcome>)>,
    next_check: Instant,
    pub(super) punctuation_edits: Option<(Range<usize>, u8)>,
    pub(super) before_backspace: Option<(DocPos, DocPos, String)>,
    pub(super) rejected: Option<(DocPos, String)>,
    pub(super) popup: Option<Suggestion>,
}

#[derive(Clone)]
pub struct Suggestion {
    pub position: Point<Pixels>,
    pub hint: Hint,
}

impl Assistance {
    pub(super) fn new(model: Model) -> Self {
        Self {
            model,
            revision: Arc::new(()),
            changed: Instant::now(),
            visible: BTreeMap::new(),
            scanned: Vec::new(),
            repeats: Vec::new(),
            checked: VecDeque::new(),
            grammar: Vec::new(),
            request: None,
            next_check: Instant::now(),
            punctuation_edits: None,
            before_backspace: None,
            rejected: None,
            popup: None,
        }
    }

    pub(super) fn invalidate(&mut self, changed_block: Option<usize>) {
        self.revision = Arc::new(());
        self.changed = Instant::now();
        self.visible.clear();
        self.scanned.clear();
        self.popup = None;
        self.before_backspace = None;
        self.punctuation_edits = None;
        if let Some(block) = changed_block {
            self.repeats.retain(|hint| hint.block != block);
            self.grammar.retain(|hint| hint.block != block);
        } else {
            self.repeats.clear();
            self.grammar.clear();
        }
    }

    pub(super) fn cancel_interaction(&mut self) {
        self.popup = None;
        self.before_backspace = None;
        self.punctuation_edits = None;
        self.scanned.clear();
        self.revision = Arc::new(());
    }

    pub(super) fn viewport(
        &mut self,
        block: usize,
        layout: &BlockLayout,
        projected: &Arc<ProjectedBlock>,
        viewport: Bounds<Pixels>,
    ) {
        if layout.is_placeholder
            || projected.text.is_empty()
            || !viewport.intersects(&layout.bounds)
        {
            self.visible.remove(&block);
            return;
        }
        let text = &projected.text;
        let (mut start, mut end) = (0, text.len());
        if text.len() > SLICE_BYTES {
            let at_y = |y: Pixels| match layout.layout.closest_index_for_position(
                point(px(0.), (y - layout.bounds.top()).max(px(0.))),
                layout.line_height,
            ) {
                Ok(i) | Err(i) => i.min(text.len()),
            };
            start = at_y(viewport.top()).saturating_sub(96);
            end = (at_y(viewport.bottom()) + 160)
                .min(start + SLICE_BYTES)
                .min(text.len());
            start = text.ceil_char_boundary(start);
            end = text.floor_char_boundary(end);
            if start != 0 {
                start = text[start..end]
                    .find(char::is_whitespace)
                    .map_or(end, |i| start + i);
            }
            if end != text.len() {
                end = text[start..end]
                    .rfind(char::is_whitespace)
                    .map_or(start, |i| start + i);
            }
        }
        if start < end {
            self.visible.insert(block, (projected.clone(), start..end));
        } else {
            self.visible.remove(&block);
        }
    }

    fn slices(&self, caret: DocPos) -> Vec<Slice> {
        // Prioritize the cursor while keeping a bounded sample of visible prose.
        let mut blocks: Vec<_> = self.visible.iter().collect();
        blocks.sort_unstable_by_key(|(block, _)| block.abs_diff(caret.block));
        let mut slices = Vec::new();
        let mut bytes = 0;
        for (&block, (projected, visible)) in blocks.into_iter().take(24) {
            for span in projected
                .spans
                .iter()
                .skip(
                    projected
                        .spans
                        .partition_point(|span| span.range.end <= visible.start),
                )
                .take_while(|span| span.range.start < visible.end)
            {
                if !matches!(span.kind, DisplaySpanKind::Text(_)) {
                    continue;
                }
                let start = span.range.start.max(visible.start);
                let end = span.range.end.min(visible.end);
                let text = &projected.text[start..end];
                if text.trim().len() < 3 {
                    continue;
                }
                slices.push(Slice {
                    block,
                    start,
                    text: text.to_owned(),
                });
                bytes += text.len();
                if bytes >= 8_000 || slices.len() >= 48 {
                    break;
                }
            }
            if bytes >= 8_000 || slices.len() >= 48 {
                break;
            }
        }
        slices.sort_unstable_by_key(|slice| (slice.block, slice.start));
        slices
    }

    fn can_fix_punctuation(&self, hint: &Hint) -> bool {
        self.punctuation_edits
            .as_ref()
            .is_some_and(|(blocks, _)| blocks.contains(&hint.block))
            && !self.rejected.as_ref().is_some_and(|(pos, from)| {
                pos.block == hint.block && pos.offset == hint.range.start && *from == hint.original
            })
    }

    fn grammar(&mut self, caret: DocPos) -> (bool, Option<Hint>) {
        if let Some((source, receiver)) = &self.request {
            let finished = match receiver.try_recv() {
                Ok(Outcome::Checked(result)) => {
                    self.checked.push_back((source.clone(), result));
                    if self.checked.len() > 100 {
                        self.checked.pop_front();
                    }
                    true
                }
                Ok(Outcome::Unavailable) | Err(async_channel::TryRecvError::Closed) => {
                    self.next_check = Instant::now() + RETRY;
                    true
                }
                Err(async_channel::TryRecvError::Empty) => false,
            };
            if finished {
                self.request = None;
            }
        }
        if let Some((blocks, _)) = &self.punctuation_edits
            && let Some(hint) = self
                .scanned
                .iter()
                .filter(|s| blocks.contains(&s.block))
                .filter_map(proofreading::punctuation)
                .find(|hint| self.can_fix_punctuation(hint))
        {
            return (false, Some(hint));
        }
        let mut candidates: Vec<_> = self
            .scanned
            .iter()
            .flat_map(proofreading::sentences)
            .collect();
        candidates.sort_unstable_by_key(|s| {
            let distance = caret
                .offset
                .abs_diff(s.start)
                .min(caret.offset.abs_diff(s.start + s.text.len()));
            (caret.block.abs_diff(s.block), distance)
        });
        let mut hints = Vec::new();
        let mut next = None;
        for candidate in candidates.into_iter().take(10) {
            if let Some((source, hint)) = self
                .checked
                .iter()
                .find(|(sentence, _)| sentence.text == candidate.text)
            {
                if let Some(hint) = hint {
                    let mut hint = hint.clone();
                    hint.block = candidate.block;
                    hint.range = candidate.start + (hint.range.start - source.start)
                        ..candidate.start + (hint.range.end - source.start);
                    if hint.kind == Kind::Punctuation {
                        if self.can_fix_punctuation(&hint) {
                            return (false, Some(hint));
                        }
                    } else if hints.len() < 5 {
                        hints.push(hint);
                    }
                }
            } else if next.is_none() {
                next = Some(candidate);
            }
        }
        if self.request.is_none()
            && self.next_check <= Instant::now()
            && let Some(input) = next
            && let Some(recv) = self
                .model
                .check(input.clone(), Arc::downgrade(&self.revision))
        {
            self.request = Some((input, recv));
        }
        if self.grammar == hints {
            return (false, None);
        }
        self.grammar = hints;
        (true, None)
    }

    pub(super) fn hints<'a>(
        &'a self,
        block: usize,
        text: &'a str,
    ) -> impl Iterator<Item = &'a Hint> {
        self.grammar
            .iter()
            .chain(&self.repeats)
            .filter(move |hint| {
                hint.block == block
                    && text.get(hint.range.clone()) == Some(hint.original.as_str())
                    && (hint.kind != Kind::Repetition
                        || !self.grammar.iter().any(|grammar| {
                            grammar.block == block
                                && grammar.range.start < hint.range.end
                                && hint.range.start < grammar.range.end
                        }))
            })
    }
}

impl RichEditor {
    pub(super) fn start_assistance(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.assistance.is_none() {
            return;
        }
        cx.background_spawn(async { proofreading::load() }).detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(420))
                    .await;
                let Ok(work) = this.update_in(cx, |ed, w, cx| {
                    let state = ed.assistance.as_mut()?;
                    if !w.is_window_active()
                        || !ed.focus_handle.is_focused(w)
                        || ed.marked_range.is_some()
                        || ed.dragging
                        || state.changed.elapsed() < DEBOUNCE
                    {
                        return None;
                    }
                    let caret = ed.doc.selection.head;
                    let slices = state.slices(caret);
                    let work = if state.scanned != slices {
                        state.scanned.clone_from(&slices);
                        Some((slices, Arc::downgrade(&state.revision)))
                    } else {
                        None
                    };
                    let (changed, punctuation) = state.grammar(caret);
                    if let Some(hint) = punctuation
                        && ed.fix_punctuation(hint, w, cx)
                    {
                        return None;
                    }
                    if changed {
                        cx.emit(RichEditorEvent::Suggestions);
                        cx.notify();
                    }
                    work
                }) else {
                    break;
                };
                if let Some((slices, revision)) = work {
                    let hints = cx
                        .background_executor()
                        .spawn(async move { proofreading::repetitions(&slices) })
                        .await;
                    let _ = this.update_in(cx, |ed, _, cx| {
                        if let Some(state) = &mut ed.assistance
                            && revision.ptr_eq(&Arc::downgrade(&state.revision))
                            && state.repeats != hints
                        {
                            state.repeats = hints;
                            cx.emit(RichEditorEvent::Suggestions);
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn allow_punctuation(&mut self, first_block: usize) {
        if let Some(state) = &mut self.assistance {
            let last = self.doc.selection.head.block;
            state.punctuation_edits = Some((first_block.min(last)..first_block.max(last) + 1, 3));
        }
    }

    pub fn stop_punctuation(&mut self) {
        if let Some(state) = &mut self.assistance {
            state.punctuation_edits = None;
        }
    }

    fn fix_punctuation(&mut self, hint: Hint, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.doc.selection.is_collapsed() || self.dragging || self.suggestion().is_some() {
            return false;
        }
        let Some(state) = &mut self.assistance else {
            return false;
        };
        let Some((blocks, remaining)) = state.punctuation_edits.clone() else {
            return false;
        };
        let start = DocPos {
            block: hint.block,
            offset: hint.range.start,
        };
        if !self.doc.replace_prose(
            hint.block,
            hint.range,
            &hint.original,
            &hint.choices[0],
            &self.lang,
        ) {
            return false;
        }
        self.invalidate_prose(window, cx, true, Some(hint.block));
        self.pending_scroll_to_caret = false;
        if let Some(state) = &mut self.assistance {
            state.punctuation_edits = (remaining > 1).then_some((blocks, remaining - 1));
            if self.doc.selection.head.block == hint.block {
                state.before_backspace = Some((self.doc.selection.head, start, hint.original));
            }
        }
        true
    }

    pub(super) fn autocorrect(&mut self, delimiter: &str) -> Option<(DocPos, DocPos, String)> {
        let assist = self.assistance.as_mut()?;
        let caret = self.doc.selection.head;
        let (origin, text, offset) = self.doc.prose_run_at(caret, &self.lang)?;
        let word_end = offset.checked_sub(delimiter.len())?;
        let before = text.get(..word_end)?;
        if text[offset..].starts_with(char::is_alphanumeric) {
            return None;
        }
        let mut start = word_end;
        for (i, ch) in before.char_indices().rev().take(25) {
            if !ch.is_alphabetic() {
                break;
            }
            start = i;
        }
        let word = &text[start..word_end];
        if start == word_end
            || word.chars().count() > 24
            || text[..start].ends_with(char::is_alphanumeric)
        {
            return None;
        }
        // Limit context to the surrounding token and avoid correcting partially
        // formatted words, URLs, and whitespace-separated code spans.
        let token_start = text[..start]
            .rfind(char::is_whitespace)
            .map_or(0, |i| text.ceil_char_boundary(i + 1));
        if start - token_start > 40
            || !proofreading::prose_token(
                &text[token_start..word_end],
                &(start - token_start..word_end - token_start),
            )
        {
            return None;
        }
        let pos = DocPos {
            block: caret.block,
            offset: origin + start,
        };
        if assist
            .rejected
            .as_ref()
            .is_some_and(|(at, rejected)| *at == pos && rejected == word)
        {
            return None;
        }
        let replacement = proofreading::correction(word)?;
        let original = word.to_owned();
        if self.doc.replace_prose(
            caret.block,
            pos.offset..origin + word_end,
            &original,
            &replacement,
            &self.lang,
        ) {
            Some((self.doc.selection.head, pos, original))
        } else {
            None
        }
    }

    pub fn suggestion(&self) -> Option<&Suggestion> {
        self.assistance.as_ref()?.popup.as_ref()
    }

    pub fn dismiss_suggestion(&mut self, cx: &mut Context<Self>) -> bool {
        if self
            .assistance
            .as_mut()
            .is_some_and(|state| state.popup.take().is_some())
        {
            cx.emit(RichEditorEvent::Suggestions);
            cx.notify();
            return true;
        }
        false
    }

    pub fn apply_suggestion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self
            .assistance
            .as_mut()
            .and_then(|state| state.popup.take())
        else {
            return;
        };
        let hint = popup.hint;
        if let Some(replacement) = hint.choices.get(index)
            && self.doc.replace_prose(
                hint.block,
                hint.range,
                &hint.original,
                replacement,
                &self.lang,
            )
        {
            self.invalidate(window, cx, true);
        }
        self.focus_handle.focus(window, cx);
        cx.emit(RichEditorEvent::Suggestions);
        cx.notify();
    }

    pub(super) fn click_suggestion(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.dragging
            || !self.doc.selection.is_collapsed()
            || event.click_count != 1
            || event.modifiers.shift
            || self.marked_range.is_some()
        {
            return;
        }
        let block = self.doc.selection.head.block;
        let Some(state) = self.assistance.as_mut() else {
            return;
        };
        let Some(Some(layout)) = self.block_layouts.get(block) else {
            return;
        };
        let Some((projected, _)) = state.visible.get(&block) else {
            return;
        };
        let Some((hint, bounds)) = state.hints(block, &projected.text).find_map(|hint| {
            range_rects(
                &layout.layout,
                hint.range.clone(),
                layout.bounds,
                layout.line_height,
                px(0.),
            )
            .into_iter()
            .find(|rect| rect.contains(&event.position))
            .map(|rect| (hint.clone(), rect))
        }) else {
            return;
        };
        state.popup = Some(Suggestion {
            position: point(bounds.left(), bounds.bottom() + px(4.)),
            hint,
        });
        cx.emit(RichEditorEvent::Suggestions);
        cx.notify();
    }
}
