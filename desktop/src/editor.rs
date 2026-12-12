use super::*;
use regex::Regex;
use std::sync::LazyLock;

static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\*\*([^*]+)\*\*|\*([^*]+)\*|~~([^~]+)~~|@\{(\d{4}-\d{2}-\d{2})(?:\|(\d{1,3}[dwm]))?\}",
    )
    .unwrap()
});

fn rich_text(text: &str, c: Colors) -> StyledText {
    let mut plain = String::new();
    let mut highlights = vec![];
    let mut last = 0;
    for caps in MARKUP.captures_iter(text) {
        let range = caps.get(0).unwrap().range();
        plain.push_str(&text[last..range.start]);
        last = range.end;
        let start = plain.len();
        let mut style = HighlightStyle::default();
        if let Some(bold) = caps.get(1) {
            plain.push_str(bold.as_str());
            style.font_weight = Some(FontWeight::BOLD);
        } else if let Some(italic) = caps.get(2) {
            plain.push_str(italic.as_str());
            style.font_style = Some(FontStyle::Italic);
        } else if let Some(strike) = caps.get(3) {
            plain.push_str(strike.as_str());
            style.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            });
        } else {
            plain.push(' ');
            plain.push_str(&caps[4]);
            if let Some(repeat) = caps.get(5) {
                plain.push_str(" ↻ ");
                plain.push_str(repeat.as_str());
            }
            plain.push(' ');
            style.color = Some(c.red.into());
            style.background_color = Some(c.peach.into());
            style.font_weight = Some(FontWeight::MEDIUM);
        }
        highlights.push((start..plain.len(), style));
    }
    plain.push_str(&text[last..]);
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
                && let (Some(column), Some(length), Some(d)) =
                    (target.column, target.length, &self.draft)
            {
                let range = line_range(&d.original.body, target.line - 1);
                let text = &d.original.body[range.clone()];
                let mut units = 0;
                for (byte, ch) in text.char_indices() {
                    if units == column {
                        // The date marker itself is ASCII. Other text may include emoji.
                        if let Some(tag) = text.get(byte..byte + length)
                            && tag.starts_with("@{")
                            && tag.ends_with('}')
                        {
                            let start = range.start + byte;
                            d.body.update(cx, |s, cx| {
                                s.set_selected_range(start..start + length, cx)
                            });
                        }
                        break;
                    }
                    units += ch.len_utf16();
                }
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
        let body = cx.new(|cx| {
            TextareaState::new(w, cx)
                .default_value(note.body.clone())
                .placeholder(self.t("Zacznij pisać…", "Start writing…"))
        });
        cx.subscribe_in(&body, w, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        if note.id.is_empty() || line == Some(0) {
            title.update(cx, |state, cx| {
                state.focus(w, cx);
                state.set_selected_range(0..note.title.len(), cx);
            });
        } else {
            body.update(cx, |state, cx| {
                state.focus(w, cx);
                if let Some(n) = line {
                    state.set_selected_range(line_range(&note.body, n - 1), cx);
                } else {
                    state.set_selected_range(0..0, cx);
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
            preview: read_only && line.is_none(),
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
        let body = draft.body.read(cx).value();
        if note.body == body.as_str()
            && note.emoji == emoji.as_str()
            && note.title == title.as_str()
            && !draft.media_changed
        {
            return None;
        }
        note.body = body.to_string();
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

    pub fn replace_body(
        &mut self,
        range: Range<usize>,
        value: String,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if let Some(d) = self.draft.as_mut().filter(|d| !d.read_only) {
            d.body.update(cx, |state, cx| {
                state.focus(w, cx);
                state.set_selected_range(range, cx);
                state.replace(value, w, cx);
            });
            cx.notify();
        }
    }

    pub fn format(&mut self, before: &str, after: &str, w: &mut Window, cx: &mut Cx) {
        let Some(d) = self.draft.as_ref().filter(|d| !d.read_only && !d.preview) else {
            return;
        };
        let state = d.body.read(cx);
        let text = state.value();
        let mut range = state.selected_range();
        if after.is_empty() {
            range.start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
            let new = format!(
                "{before}{}",
                text[range.clone()].replace('\n', &format!("\n{before}"))
            );
            self.replace_body(range, new, w, cx);
        } else {
            let inner = range.start + before.len()..range.end + before.len();
            let new = format!("{before}{}{after}", &text[range.clone()]);
            self.replace_body(range, new, w, cx);
            self.draft
                .as_ref()
                .unwrap()
                .body
                .update(cx, |s, cx| s.set_selected_range(inner, cx));
        }
    }

    fn toggle(&mut self, id: &str, line: usize, w: &mut Window, cx: &mut Cx) {
        let body = if let Some(d) = &self.draft {
            d.body.read(cx).value().to_string()
        } else if let Some(note) = self.note(id) {
            note.body.clone()
        } else {
            return;
        };
        let range = line_range(&body, line);
        let replacement = match body[range.clone()].get(..5) {
            Some("- [ ]") => "x",
            Some("- [x]" | "- [X]") => " ",
            _ => return,
        };
        let mark = range.start + 3..range.start + 4;
        if self.draft.is_some() {
            self.replace_body(mark, replacement.into(), w, cx);
        } else if let Some(mut note) = self.note(id).cloned() {
            note.body.replace_range(mark, replacement);
            self.send(Effect::Refresh, Job::Save(note), cx);
        }
    }

    fn rendered(&self, note: &Note, body: &str, media: &[Media], full: bool, cx: &Cx) -> Div {
        let c = self.colors();
        let mut lines = col()
            .flex_none()
            .w_full()
            .gap_1()
            .text_size(px(16.))
            .line_height(px(24.));
        for (n, line) in body
            .lines()
            .take(if full { usize::MAX } else { 12 })
            .enumerate()
        {
            if let Some(id) = line
                .trim()
                .strip_prefix("!{")
                .and_then(|v| v.strip_suffix('}'))
                && let Some(block) = media.iter().find(|b| b.id == id)
            {
                lines = lines.child(
                    div()
                        .id(("block-line", n))
                        .child(self.media_card(block, note, full, cx)),
                );
                continue;
            }
            let done = line.starts_with("- [x]") || line.starts_with("- [X]");
            let task = line.starts_with("- [ ]") || done;
            let mut item = row().items_start().min_h(px(24.)).gap_2();
            let mut text = line;
            if task {
                text = line[5..].trim_start();
                let mark = row()
                    .size(px(18.))
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(c.dim)
                    .when(done, |m| {
                        m.bg(c.red)
                            .border_color(c.red)
                            .child(icon(I::Check).size(px(14.)).text_color(rgb(0xffffff)))
                    });
                if self.writable(&note.book_id) {
                    let id = note.id.clone();
                    item = item.child(
                        btn(cx, ("todo", n), mark, move |s, w, cx| {
                            s.toggle(&id, n, w, cx)
                        })
                        .size(px(24.))
                        .px_0(),
                    );
                } else {
                    item = item.child(mark);
                }
            } else if let Some(heading) = line.strip_prefix("## ") {
                text = heading;
                item = item
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(19.))
                    .mt_2();
            } else if let Some(bullet) = line.strip_prefix("- ") {
                item = item.child(div().w(px(22.)).text_center().text_color(c.dim).child("•"));
                text = bullet;
            }
            lines = lines.child(
                item.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(done, |t| t.text_color(c.dim).line_through())
                        .child(rich_text(text, c)),
                ),
            );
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
                head = head.child(btn(cx,"protect",icon(if note.hidden { I::Lock } else { I::LockOpen }),move |s,_,cx| {
                    if let Some(note) = s.note(&id) {
                        s.command(Effect::Refresh,json!({"op":"protect","id":id,"revision":note.revision,"hidden":!note.hidden}),cx);
                    }
                }).text_color(if note.hidden { c.red } else { c.dim }));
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
                                s.expanded.insert(key);
                            } else {
                                s.expanded.remove(&key);
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .child(self.rendered(note, &note.body, &note.media, false, cx))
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
            .when_some(note.conflict_of.as_deref().and_then(|id| self.note(id)), |card, original| {
                let comparing = self.comparing.as_ref() == Some(&note.id);
                let key = note.id.clone();
                let card = card.child(btn(cx,"compare",self.t("Porównaj wersje","Compare versions"),move |s,_,_| {
                    s.comparing = (!comparing).then(||key.clone());
                }));
                if !comparing { return card; }
                let mut actions = row().gap_2();
                if self.writable(&note.book_id) {
                    for (keep, label) in [(true,self.t("Zachowaj tę wersję","Keep this version")), (false,self.t("Zachowaj oryginał","Keep original"))] {
                        let command = json!({"op":"resolveConflict","id":note.id,"revision":note.revision,
                            "originalRevision":original.revision,"keepVariant":keep});
                        actions = actions.child(btn(cx,label,label,move |s,_,cx| s.command(Effect::Refresh,command.clone(),cx)));
                    }
                }
                let mut versions = col().gap_2();
                for (label,version) in [(self.t("Oryginał","Original"),original),(self.t("Równoległa edycja","Concurrent edit"),note)] {
                    versions = versions.child(self.caption(label))
                        .child(format!("{} {}",version.emoji,version.title)).child(version.body.clone());
                    for item in &version.media { versions = versions.child(self.caption(item.title.clone())); }
                }
                card.child(versions)
                    .child(actions)
            })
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

    fn toolbar(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let mut bar = row().gap_1().flex_wrap().text_color(c.dim);
        for (icon, before, after) in [
            (I::Bold, "**", "**"),
            (I::Italic, "*", "*"),
            (I::Strikethrough, "~~", "~~"),
            (I::Heading2, "## ", ""),
            (I::List, "- ", ""),
            (I::ListChecks, "- [ ] ", ""),
        ] {
            bar = bar.child(btn(cx, before, ui::icon(icon), move |s, w, cx| {
                s.format(before, after, w, cx)
            }));
        }
        bar.child(div().mx_1().h(px(20.)).w(px(1.)).bg(c.line))
            .child(btn(
                cx,
                "date",
                label(I::CalendarDays, self.t("Data", "Date")),
                |s, w, cx| s.open_date(None, w, cx),
            ))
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
    }

    pub fn editor(&self, draft: &Draft, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let note = &draft.original;
        let name = self
            .book(&note.book_id)
            .map_or("", |b| b.name.as_str())
            .to_owned();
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
            .child(space())
            .child(
                btn(
                    cx,
                    "preview",
                    if draft.preview {
                        self.t("Tekst", "Text")
                    } else {
                        self.t("Podgląd", "Preview")
                    },
                    |s, w, cx| {
                        if let Some(d) = s.draft.as_mut() {
                            d.preview = !d.preview;
                            if !d.preview {
                                d.body.update(cx, |v, cx| v.focus(w, cx));
                            } else {
                                s.focus.focus(w, cx);
                            }
                        }
                    },
                )
                .bg(c.wash),
            );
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
            .max_w(px(888.))
            .px_8()
            .pb_6()
            .gap_3();
        let frozen = draft.read_only || self.busy == Some(Effect::Save);
        if !note.id.is_empty()
            && self
                .note(&note.id)
                .is_none_or(|latest| latest.revision != note.revision)
        {
            let mut conflict = row().gap_2().rounded_md().bg(c.peach).px_3().py_2().text_color(c.red)
                .child(div().flex_1().child(self.t("Na innym urządzeniu zmieniono tę notatkę. Otwarty tekst nie został zastąpiony.",
                    "The note changed on another device. Your open text has not been replaced.")));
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
        content = content.child(
            row()
                .gap_2()
                .child(
                    div().w(px(62.)).child(
                        Input::new(&draft.emoji)
                            .appearance(false)
                            .readonly(frozen)
                            .text_size(px(24.))
                            .aria_label("Emoji"),
                    ),
                )
                .child(
                    div().flex_1().child(
                        Input::new(&draft.title)
                            .appearance(false)
                            .readonly(frozen)
                            .text_size(px(26.))
                            .h(px(48.))
                            .font_weight(FontWeight::BOLD),
                    ),
                ),
        );
        let text = draft.body.read(cx).value();
        if draft.preview {
            content = content.child(
                div()
                    .id("preview-body")
                    .overflow_y_scroll()
                    .flex_1()
                    .child(self.rendered(note, &text, &draft.media, true, cx)),
            );
        } else {
            if !draft.read_only {
                content = content.child(self.toolbar(cx));
            }
            let mut blocks = col().gap_2();
            let mut any = false;
            let mut dates = row().gap_2().flex_wrap();
            if !draft.read_only {
                for (i, m) in dates::TAG.find_iter(&text).enumerate() {
                    any = true;
                    let range = m.range();
                    let name = m
                        .as_str()
                        .trim_start_matches("@{")
                        .trim_end_matches('}')
                        .replace('|', " ↻ ");
                    dates = dates.child(
                        btn(cx, ("date-tag", i), name, move |s, w, cx| {
                            s.open_date(Some(range.clone()), w, cx)
                        })
                        .bg(c.peach)
                        .text_color(c.red)
                        .h(px(26.))
                        .text_size(px(12.)),
                    );
                }
            }
            blocks = blocks.child(dates);
            for block in &draft.media {
                any = true;
                blocks = blocks.child(self.media_card(block, note, true, cx));
            }
            content = content.child(
                div().flex_1().min_h_0().child(
                    Textarea::new(&draft.body)
                        .appearance(false)
                        .readonly(frozen)
                        .h(relative(1.))
                        .text_size(px(17.))
                        .line_height(px(27.)),
                ),
            );
            if any {
                content = content.child(
                    div()
                        .id("attachments")
                        .max_h(w.viewport_size().height * 0.25)
                        .overflow_y_scroll()
                        .child(blocks),
                );
            }
        }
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
