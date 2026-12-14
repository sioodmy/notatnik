use super::*;
use crate::rich_doc::{Block, BlockKind, Mark, Run, parse_block_line, parse_inline_runs};
use crate::rich_editor::{RichEditor, RichEditorEvent, RichTextBlockElement};

fn rich_text_from_runs(runs: &[Run], lang: &str, c: Colors) -> StyledText {
    let mut plain = String::new();
    let mut highlights = vec![];
    for run in runs {
        let start = plain.len();
        match run {
            Run::Text { text, marks } => {
                plain.push_str(text);
                if !marks.is_empty() {
                    let mut style = HighlightStyle::default();
                    if marks.bold {
                        style.font_weight = Some(FontWeight::BOLD);
                    }
                    if marks.italic {
                        style.font_style = Some(FontStyle::Italic);
                    }
                    if marks.strike {
                        style.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        });
                    }
                    highlights.push((start..plain.len(), style));
                }
            }
            Run::Date(tag) => {
                plain.push_str(&tag.display_label(lang));
                let style = HighlightStyle {
                    color: Some(c.red.into()),
                    background_color: Some(c.peach.into()),
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                };
                highlights.push((start..plain.len(), style));
            }
        }
    }
    StyledText::new(plain).with_highlights(highlights)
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
            self.edit(note, Some(target.line), w, cx);
            if target.line > 0
                && let Some(d) = &self.draft
            {
                let col = target.column.filter(|_| target.length.is_some());
                d.body.update(cx, |ed, cx| {
                    ed.focus_line(target.line - 1, col, w, cx);
                });
            }
        }
    }

    pub fn edit(&mut self, note: Note, line: Option<usize>, w: &mut Window, cx: &mut Cx) {
        let read_only = !self.writable(&note.book_id);
        let title = input(
            &note.title,
            self.t("Tytuł notatki", "Note title"),
            false,
            w,
            cx,
        );
        let emoji = input(&note.emoji, "＋", false, w, cx);
        let placeholder = self.t("Zacznij pisać…", "Start writing…");
        let lang = self.db.settings.language.clone();
        let body = cx.new(|cx| RichEditor::new(&note.body, placeholder, &lang, read_only, w, cx));
        cx.subscribe_in(
            &body,
            w,
            |s, _, event: &RichEditorEvent, w, cx| match event {
                RichEditorEvent::Change => {
                    s.last_input = Instant::now();
                    cx.notify();
                }
                RichEditorEvent::OpenDate { target, tag } => {
                    s.open_date(Some((target.clone(), tag.clone())), w, cx);
                }
                RichEditorEvent::RemoveMedia(ids) => {
                    if let Some(d) = s.draft.as_mut() {
                        let before = d.media.len();
                        d.media.retain(|m| !ids.contains(&m.id));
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
            body.update(cx, |ed, cx| {
                if let Some(n) = line {
                    ed.focus_line(n.saturating_sub(1), None, w, cx);
                } else {
                    ed.focus(w, cx);
                }
            });
        }
        self.draft = Some(Draft {
            title,
            emoji,
            body,
            media: note.media.clone(),
            media_changed: false,
            read_only,
            original: note,
        });
        self.message = None;
        self.close_after_save = false;
        cx.notify();
    }

    pub fn changed(&self, cx: &Cx) -> Option<Note> {
        let draft = self.draft.as_ref()?;
        if draft.read_only {
            return None;
        }
        let mut note = draft.original.clone();
        let title = draft.title.read(cx).value();
        let emoji = draft.emoji.read(cx).value();
        let body = draft.body.read(cx).value_ref();
        if note.body == body
            && note.emoji == emoji.as_str()
            && note.title == title.as_str()
            && !draft.media_changed
        {
            return None;
        }
        note.body = body;
        note.emoji = emoji.to_string();
        note.title = title.to_string();
        note.media = draft.media.clone();
        Some(note)
    }

    pub fn finish(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.live_sent.is_some() {
            self.finish_after_live = true;
            return;
        }
        if let Some(note) = self.changed(cx) {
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
            self.dismiss(w, cx);
        }
        cx.notify();
    }

    fn toggle(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        if let Some(d) = &self.draft {
            d.body.update(cx, |ed, cx| ed.toggle_task_at(line, w, cx));
            return;
        }
        let Some(mut note) = self.note(id).cloned() else {
            return;
        };
        let range = line_range(&note.body, line);
        let replacement = match note.body[range.clone()].get(..5) {
            Some("- [ ]") => "x",
            Some("- [x]" | "- [X]") => " ",
            _ => return,
        };
        let mark = range.start + 3..range.start + 4;
        note.body.replace_range(mark, replacement);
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
            .flex_none()
            .w_full()
            .gap_1()
            .text_size(px(16.))
            .line_height(px(24.));
        let full = line_number.is_some();
        let body = if full {
            body
        } else {
            &body[..body.floor_char_boundary(4096.min(body.len()))]
        };
        for (n, line) in body
            .lines()
            .take(if full { usize::MAX } else { 12 })
            .enumerate()
        {
            let n = line_number.unwrap_or(n);
            match parse_block_line(line) {
                Block::Media { id } => {
                    if let Some(block) = media.iter().find(|b| b.id == id) {
                        lines = lines.child(
                            div()
                                .id(("block-line", n))
                                .child(self.media_card(block, note, full, cx)),
                        );
                    }
                }
                Block::Text { kind, runs } => {
                    let done = matches!(kind, BlockKind::Task { checked: true });
                    let mut item = row().items_start().min_h(px(24.)).gap_2();
                    match kind {
                        BlockKind::Task { checked } => {
                            let mark = row()
                                .size(px(18.))
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { c.red } else { c.dim })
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
                        BlockKind::Heading => {
                            item = item.font_weight(FontWeight::BOLD).text_size(px(19.)).mt_1();
                        }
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
                    let styled = if runs.is_empty() {
                        rich_text_from_runs(&parse_inline_runs(""), lang, c)
                    } else {
                        rich_text_from_runs(&runs, lang, c)
                    };
                    lines = lines.child(
                        item.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(done, |t| t.text_color(c.dim).line_through())
                                .child(styled),
                        ),
                    );
                }
            }
        }
        lines
    }

    pub fn card(&self, note: &Note, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let id = note.id.clone();
        let overflow = self.expanded.contains(&id);
        let mut head = row()
            .gap_2()
            .mb_2()
            .child(div().text_size(px(22.)).child(note.emoji.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(23.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::BOLD)
                    .child(if note.title.is_empty() {
                        self.t("Bez tytułu", "Untitled").to_owned()
                    } else {
                        note.title.clone()
                    }),
            );
        if let Some(book) = self.book(&note.book_id) {
            if self.selected.is_none() {
                head = head
                    .child(book_icon(&book.color))
                    .child(self.caption(book.name.clone()).max_w(px(124.)).truncate());
            } else if !book.read_only {
                for (name, direction) in [(I::ChevronUp, -1), (I::ChevronDown, 1)] {
                    let id = id.clone();
                    head = head.child(
                        btn(
                            cx,
                            format!("move-{direction}"),
                            icon(name),
                            move |s, _, cx| {
                                s.command(
                                    Effect::Refresh,
                                    json!({"op":"move","id":id,"direction":direction}),
                                    cx,
                                );
                            },
                        )
                        .text_color(c.dim)
                        .size(px(26.))
                        .px_0(),
                    );
                }
            }
            if book.unlocked && !book.read_only {
                let id = id.clone();
                head = head.child(
                    btn(
                        cx,
                        "protect",
                        icon(if note.hidden { I::Lock } else { I::LockOpen }),
                        move |s, _, cx| {
                            if let Some(note) = s.note(&id) {
                                s.command(
                                    Effect::Refresh,
                                    json!({"op":"protect","id":id,"revision":note.revision,"hidden":!note.hidden}),
                                    cx,
                                );
                            }
                        },
                    )
                    .text_color(if note.hidden { c.red } else { c.dim }),
                );
            }
        }
        let view = cx.weak_entity();
        let key = id.clone();
        let preview = col()
            .relative()
            .max_h(px(210.))
            .overflow_hidden()
            .on_children_prepainted(move |bounds, w, _| {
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
                            linear_color_stop(c.paper.opacity(0.), 0.),
                            linear_color_stop(c.paper, 1.),
                        )),
                )
            });
        col()
            .id(format!("note-{id}"))
            .w_full()
            .flex_none()
            .max_w(px(810.))
            .py_5()
            .border_b_1()
            .border_color(c.line)
            .cursor_pointer()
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
            .when(overflow, |p| {
                p.child(
                    self.caption(self.t("Pokaż więcej  ↓", "Show more  ↓"))
                        .text_color(c.red)
                        .mt_1(),
                )
            })
            .on_click(cx.listener(move |s, _, w, cx| {
                if s.busy.is_none()
                    && let Some(note) = s.note(&id).cloned()
                {
                    s.edit(note, None, w, cx);
                }
            }))
    }

    fn toolbar(&self, draft: &Draft, cx: &Cx) -> Div {
        let c = self.colors();
        let editor = draft.body.read(cx);
        let marks = editor.active_marks();
        let block_kind = editor.active_block_kind();
        let has_date = editor.date_at_cursor().is_some();

        let mut bar = row()
            .gap_1()
            .flex_wrap()
            .text_color(c.dim)
            .pb_2()
            .border_b_1()
            .border_color(c.line);

        for (id, icon_name, mark, active) in [
            ("fmt-bold", I::Bold, Mark::Bold, marks.bold),
            ("fmt-italic", I::Italic, Mark::Italic, marks.italic),
            ("fmt-strike", I::Strikethrough, Mark::Strike, marks.strike),
        ] {
            bar = bar.child(
                btn(cx, id, ui::icon(icon_name), move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body.update(cx, |ed, cx| ed.toggle_mark(mark, w, cx));
                    }
                })
                .when(active, |b| b.bg(c.peach).text_color(c.red)),
            );
        }

        bar = bar.child(div().mx_1().h(px(18.)).w(px(1.)).bg(c.line));

        for (id, icon_name, target, active) in [
            (
                "fmt-heading",
                I::Heading2,
                BlockKind::Heading,
                block_kind == Some(BlockKind::Heading),
            ),
            (
                "fmt-bullet",
                I::List,
                BlockKind::Bullet,
                block_kind == Some(BlockKind::Bullet),
            ),
            (
                "fmt-task",
                I::ListChecks,
                BlockKind::Task { checked: false },
                matches!(block_kind, Some(BlockKind::Task { .. })),
            ),
        ] {
            bar = bar.child(
                btn(cx, id, ui::icon(icon_name), move |s, w, cx| {
                    if let Some(d) = s.draft.as_ref().filter(|d| !d.read_only) {
                        d.body
                            .update(cx, |ed, cx| ed.toggle_block_kind(target, w, cx));
                    }
                })
                .when(active, |b| b.bg(c.peach).text_color(c.red)),
            );
        }

        bar.child(div().mx_1().h(px(18.)).w(px(1.)).bg(c.line))
            .child(btn(
                cx,
                "sheet",
                label(I::Pencil, self.t("Kartka", "Sheet")),
                |s, w, cx| s.open_sheet(None, w, cx),
            ))
            .child(
                btn(
                    cx,
                    "date",
                    label(I::CalendarDays, self.t("Data", "Date")),
                    |s, w, cx| s.open_date(None, w, cx),
                )
                .when(has_date, |b| b.bg(c.peach).text_color(c.red)),
            )
            .child(btn(
                cx,
                "album",
                label(I::Image, self.t("Album", "Album")),
                |s, w, cx| s.media_editor(None, true, w, cx),
            ))
            .child(btn(
                cx,
                "audio",
                label(I::Mic, self.t("Głosówka", "Voice")),
                |s, w, cx| s.media_editor(None, false, w, cx),
            ))
            .child(btn(cx, "pdf", label(I::FileText, "PDF"), |s, w, cx| {
                s.pick_file(Effect::AttachPdf, w, cx)
            }))
    }

    pub fn editor(&self, draft: &Draft, _w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let note = &draft.original;
        let name = self
            .book(&note.book_id)
            .map_or("", |b| b.name.as_str())
            .to_owned();
        let frozen = draft.read_only || self.busy == Some(Effect::Save);

        let mut head = row()
            .w_full()
            .px_6()
            .py_4()
            .gap_2()
            .child(btn(
                cx,
                "back",
                label(I::ArrowLeft, self.t("Wróć", "Back")),
                |s, w, cx| s.finish(w, cx),
            ))
            .child(self.caption(name).truncate().max_w(relative(0.24)))
            .when(
                !note.id.is_empty() && self.book(&note.book_id).is_some_and(|b| b.connected),
                |r| r.child(self.caption(self.t("Autozapis", "Autosave"))),
            )
            .when(note.hidden, |r| r.child(icon(I::Lock).text_color(c.red)))
            .child(space());

        if !draft.read_only {
            head = head.child(
                btn(cx, "discard", self.t("Odrzuć", "Discard"), |s, w, cx| {
                    s.show(Panel::Discard, w, cx)
                })
                .text_color(c.dim),
            );
            if !note.id.is_empty() {
                head = head.child(
                    btn(cx, "delete", icon(I::Trash), |s, w, cx| {
                        s.show(Panel::Delete, w, cx)
                    })
                    .text_color(c.red),
                );
            }
        }
        head = head.child(
            self.strong(btn(cx, "finish", self.t("Gotowe", "Done"), |s, w, cx| {
                s.finish(w, cx)
            })),
        );

        let mut content = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(860.))
            .px_8()
            .gap_3();

        if !note.id.is_empty()
            && self
                .note(&note.id)
                .is_none_or(|latest| latest.revision != note.revision)
        {
            let mut conflict = row()
                .gap_2()
                .rounded_md()
                .bg(c.peach)
                .px_3()
                .py_2()
                .text_color(c.red)
                .child(div().flex_1().child(self.t(
                    "Na innym urządzeniu zmieniono tę notatkę. Otwarty tekst nie został zastąpiony.",
                    "The note changed on another device. Your open text has not been replaced.",
                )));
            if !note.hidden && !draft.read_only {
                conflict = conflict.child(
                    btn(
                        cx,
                        "copy-draft",
                        self.t("Zapisz jako kopię", "Save as copy"),
                        |s, _, cx| {
                            let mut copy = s
                                .changed(cx)
                                .unwrap_or_else(|| s.draft.as_ref().unwrap().original.clone());
                            copy.id.clear();
                            copy.revision.clear();
                            s.send(Effect::Save, Job::Save(copy), cx);
                        },
                    )
                    .bg(c.paper),
                );
            }
            content = content.child(conflict);
        }

        if !draft.read_only {
            content = content.child(self.toolbar(draft, cx));
        }

        let title_row = row()
            .gap_2()
            .mb_3()
            .items_center()
            .child(
                div()
                    .w(px(44.))
                    .h(px(44.))
                    .rounded_lg()
                    .when(!frozen, |d| d.hover(|s| s.bg(c.wash)))
                    .child(
                        Input::new(&draft.emoji)
                            .appearance(false)
                            .readonly(frozen)
                            .h(px(44.))
                            .px_0()
                            .py_0()
                            .text_size(px(26.))
                            .line_height(px(36.))
                            .text_center()
                            .aria_label("Emoji"),
                    ),
            )
            .child(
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

        let body_entity = draft.body.clone();
        let body_state = body_entity.read(cx);
        let focus_handle = body_state.focus_handle.clone();
        let scroll_handle = body_state.scroll_handle.clone();
        let blocks = body_state.doc.blocks.clone();
        let selection = body_state.doc.selection;

        let is_single_empty = blocks.len() == 1
            && matches!(&blocks[0], Block::Text { kind: BlockKind::Paragraph, runs } if runs.is_empty());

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

        let mut doc_rows = col().w_full().gap(px(4.));
        for (idx, block) in blocks.iter().enumerate() {
            match block {
                Block::Media { id } => {
                    if let Some(media) = draft.media.iter().find(|m| m.id == *id) {
                        let selected = selection.head.block == idx;
                        doc_rows = doc_rows.child(
                            div()
                                .id(("editor-media", idx))
                                .my_2()
                                .rounded_lg()
                                .cursor_default()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .when(selected, |d| d.border_2().border_color(c.red))
                                .child(self.media_card(media, note, true, cx)),
                        );
                    }
                }
                Block::Text { kind, .. } => {
                    let is_heading = *kind == BlockKind::Heading;
                    let mut block_row = row()
                        .w_full()
                        .items_start()
                        .gap_2()
                        .when(is_heading && idx > 0, |r| r.mt_3());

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
                        BlockKind::Heading | BlockKind::Paragraph => {}
                    }

                    block_row =
                        block_row.child(div().flex_1().min_w_0().child(RichTextBlockElement::new(
                            body_entity.clone(),
                            idx,
                            c,
                            is_single_empty && idx == 0,
                            idx == input_handler_idx,
                        )));
                    doc_rows = doc_rows.child(block_row);
                }
            }
        }

        let body_down = body_entity.clone();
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
                MouseButton::Left,
                cx.listener(move |s, event: &MouseDownEvent, w, cx| {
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
                cx.listener(move |_, _: &MouseUpEvent, _, cx| {
                    body_up.update(cx, |ed, _| ed.handle_mouse_up());
                }),
            )
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                s.last_input = Instant::now();
                let handled = body_key.update(cx, |ed, cx| ed.handle_key_down(event, w, cx));
                if handled {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(doc_rows);

        let page = div()
            .id("editor-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&scroll_handle)
            .pr_2()
            .child(col().w_full().pt_2().child(title_row).child(editor_canvas));

        content = content.child(page);
        col().size_full().items_center().child(head).child(content)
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
