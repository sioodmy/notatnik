use super::*;
use crate::proofreading::{self, Hint, Kind, Slice};
use notatnik_core::dates_nlp::remap_date_dismissals;
use std::collections::BTreeMap;
use std::time::Instant;

const DEBOUNCE: Duration = Duration::from_millis(650);
const SLICE_BYTES: usize = 1_200;

pub(super) struct Assistance {
    revision: Arc<()>,
    changed: Instant,
    visible: BTreeMap<usize, (Arc<ProjectedBlock>, Range<usize>)>,
    scanned: Vec<Slice>,
    local_hints: Vec<Hint>,
    dismissed: Vec<DismissedHints>,
    pub(super) punctuation_edits: Option<(Range<usize>, u8)>,
    pub(super) before_backspace: Option<(DocPos, DocPos, String)>,
    pub(super) rejected: Option<(DocPos, String)>,
    pub(super) popup: Option<Suggestion>,
}

struct DismissedHints {
    block: usize,
    kind: Kind,
    text: String,
    ranges: Vec<Range<usize>>,
}

#[derive(Clone)]
pub struct Suggestion {
    pub position: Point<Pixels>,
    pub hint: Hint,
}

impl Assistance {
    pub(super) fn new() -> Self {
        Self {
            revision: Arc::new(()),
            changed: Instant::now(),
            visible: BTreeMap::new(),
            scanned: Vec::new(),
            local_hints: Vec::new(),
            dismissed: Vec::new(),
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
            self.local_hints.retain(|hint| hint.block != block);
        } else {
            self.local_hints.clear();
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
            let at_y = |y: Pixels| {
                layout.source_for_position(point(px(0.), (y - layout.bounds.top()).max(px(0.))))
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
                let variables = variables::literal_ranges(&projected.text)
                    .filter(|range| range.end > start && range.start < end)
                    .chain(std::iter::once(end..end));
                let mut cursor = start;
                for excluded in variables {
                    let limit = excluded.start.max(cursor).min(end);
                    let text = &projected.text[cursor..limit];
                    if text.trim().len() >= 3 {
                        slices.push(Slice {
                            block,
                            start: cursor,
                            text: text.to_owned(),
                        });
                        bytes += text.len();
                    }
                    cursor = excluded.end.min(end);
                    if bytes >= 8_000 || slices.len() >= 48 {
                        break;
                    }
                }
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

    pub(super) fn remap_dismissals(&mut self, doc: &RichDoc, lang: &str, structure_changed: bool) {
        self.dismissed.retain_mut(|dismissed| {
            let Some(Block::Text { runs, .. }) = doc.blocks.get(dismissed.block) else {
                return false;
            };
            let text = project_runs(runs, lang).text;
            if dismissed.text != text {
                if structure_changed {
                    return false;
                }
                remap_date_dismissals(&dismissed.text, &text, &mut dismissed.ranges);
                dismissed.text = text;
            }
            !dismissed.ranges.is_empty()
        });
    }

    fn is_dismissed(&self, block: usize, kind: Kind, range: &Range<usize>, original: &str) -> bool {
        self.dismissed.iter().any(|entry| {
            entry.block == block
                && entry.kind == kind
                && entry.ranges.contains(range)
                && entry.text.get(range.clone()) == Some(original)
        })
    }

    fn dismiss(&mut self, hint: Hint, text: String) {
        if let Some(entry) = self
            .dismissed
            .iter_mut()
            .find(|entry| entry.block == hint.block && entry.kind == hint.kind)
        {
            entry.ranges.push(hint.range);
        } else {
            self.dismissed.push(DismissedHints {
                block: hint.block,
                kind: hint.kind,
                text,
                ranges: vec![hint.range],
            });
        }
    }

    fn pending_punctuation(&self) -> Option<Hint> {
        let (blocks, _) = self.punctuation_edits.as_ref()?;
        self.scanned
            .iter()
            .filter(|slice| blocks.contains(&slice.block))
            .flat_map(proofreading::punctuation)
            .find(|hint| {
                !self.is_dismissed(hint.block, hint.kind, &hint.range, &hint.original)
                    && !self.rejected.as_ref().is_some_and(|(pos, from)| {
                        pos.block == hint.block
                            && pos.offset == hint.range.start
                            && *from == hint.original
                    })
            })
    }

    pub(super) fn hints<'a>(
        &'a self,
        block: usize,
        text: &'a str,
    ) -> impl Iterator<Item = &'a Hint> {
        let matches_text = move |hint: &Hint| {
            hint.block == block && text.get(hint.range.clone()) == Some(hint.original.as_str())
        };
        self.local_hints
            .iter()
            .enumerate()
            .filter_map(move |(i, hint)| {
                (matches_text(hint)
                    && !self.is_dismissed(block, hint.kind, &hint.range, &hint.original)
                    && !self.local_hints[..i].iter().any(|earlier| {
                        earlier.range.start < hint.range.end
                            && hint.range.start < earlier.range.end
                            && matches_text(earlier)
                    }))
                .then_some(hint)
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
                        || ed.dictating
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
                    if let Some(hint) = state.pending_punctuation()
                        && ed.fix_punctuation(hint, w, cx)
                    {
                        return None;
                    }
                    work
                }) else {
                    break;
                };
                if let Some((slices, revision)) = work {
                    let hints = cx
                        .background_executor()
                        .spawn(async move {
                            // Keep one underline at overlapping punctuation, spelling and synonym hints.
                            let mut hints: Vec<_> =
                                slices.iter().flat_map(proofreading::punctuation).collect();
                            hints.extend(proofreading::spelling(&slices));
                            hints.extend(proofreading::repetitions(&slices));
                            hints
                        })
                        .await;
                    let _ = this.update_in(cx, |ed, _, cx| {
                        if let Some(state) = &mut ed.assistance
                            && revision.ptr_eq(&Arc::downgrade(&state.revision))
                            && state.local_hints != hints
                        {
                            state.local_hints = hints;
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
        let caret = self.doc.selection.head;
        let projected = self.active_block_text();
        let word_end = caret.offset.saturating_sub(delimiter.len());
        if variables::literal_ranges(&projected)
            .any(|range| range.start < word_end && word_end <= range.end)
        {
            return None;
        }
        let assist = self.assistance.as_mut()?;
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
        if assist.is_dismissed(
            pos.block,
            Kind::Spelling,
            &(pos.offset..origin + word_end),
            word,
        ) || assist
            .rejected
            .as_ref()
            .is_some_and(|(at, rejected)| *at == pos && rejected == word)
        {
            return None;
        }
        let replacement = proofreading::correction(word)
            .or_else(|| proofreading::contextual_correction(text, start..word_end))?;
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

    pub fn reject_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &mut self.assistance else {
            return;
        };
        let Some(Suggestion { hint, .. }) = state.popup.take() else {
            return;
        };
        if let Some(Block::Text { runs, .. }) = self.doc.blocks.get(hint.block) {
            let text = project_runs(runs, &self.lang).text;
            if text.get(hint.range.clone()) == Some(hint.original.as_str()) {
                state.dismiss(hint, text);
            }
        }
        self.focus_handle.focus(window, cx);
        cx.emit(RichEditorEvent::Suggestions);
        cx.notify();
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
                layout.display_range(hint.range.clone()),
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

#[cfg(test)]
mod tests {
    use super::{Assistance, Hint, Kind, RichDoc, Slice, proofreading};

    #[test]
    fn dismissed_punctuation_stays_hidden_after_rescan_and_edit_before_it() {
        let scan = |text: &str| Slice {
            block: 0,
            start: 0,
            text: text.to_owned(),
        };
        let text = "Wiem że wracasz. Wiem że to trudne.";
        let mut state = Assistance::new();
        let hints = proofreading::punctuation(&scan(text));
        state.dismiss(hints[0].clone(), text.to_owned());
        state.invalidate(Some(0));
        state.local_hints = proofreading::punctuation(&scan(text));
        state.local_hints.push(Hint {
            kind: Kind::Repetition,
            choices: vec!["Rozumiem".to_owned()],
            ..hints[0].clone()
        });
        assert_eq!(state.hints(0, text).collect::<Vec<_>>(), [&hints[1]]);

        let edited = "Już wiem, ale Wiem że wracasz. Wiem że to trudne.";
        let doc = RichDoc::from_markdown(edited);
        state.remap_dismissals(&doc, "pl", false);
        state.scanned = vec![scan(edited)];
        state.local_hints = proofreading::punctuation(&state.scanned[0]);
        state.punctuation_edits = Some((0..1, 3));
        assert_eq!(state.hints(0, edited).count(), 1);
        assert_eq!(
            state.pending_punctuation().unwrap().range.start,
            edited.rfind("Wiem").unwrap()
        );
    }
}
