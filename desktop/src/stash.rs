use super::*;
use gpui_component::input::{Textarea, TextareaState};
use notatnik_core::note_widgets::{Stash, StashItem};
use std::cell::Cell;
use uuid::Uuid;

pub fn read_stash(media: &Media) -> Option<Stash> {
    if media.kind != "stash" {
        return None;
    }
    Stash::parse(media.text.as_deref()?)
}

pub fn stashes(note: &Note) -> Vec<&Media> {
    let mut widgets: HashMap<_, _> = note
        .media
        .iter()
        .filter(|media| media.kind == "stash")
        .map(|media| (media.id.as_str(), media))
        .collect();
    if widgets.is_empty() {
        return Vec::new();
    }
    note.body
        .lines()
        .filter_map(crate::rich_doc::media_id_from_line)
        .filter_map(|id| widgets.remove(id))
        .collect()
}

pub struct StashView {
    open: bool,
    archive: bool,
    composer: Entity<TextareaState>,
    name: Option<Field>,
    added: Option<(Uuid, Instant)>,
}

impl Notebook {
    pub fn new_stash(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        let titled = |title: &str| {
            draft
                .media
                .iter()
                .any(|m| m.kind == "stash" && m.title == title)
        };
        let mut title = String::from("Stash");
        let mut number = 2;
        while titled(&title) {
            title = format!("Stash {number}");
            number += 1;
        }
        let id = Uuid::new_v4().simple().to_string();
        draft.media.push(Media {
            id: id.clone(),
            kind: "stash".into(),
            title,
            text: Some("{\"items\":[]}".into()),
            files: Vec::new(),
            peaks: Vec::new(),
            pages: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: Vec::new(),
        });
        draft.media_changed = true;
        draft
            .body
            .update(cx, |editor, cx| editor.insert_media(id, w, cx));
    }

    fn change_stash_media(&mut self, id: &str, change: impl FnOnce(&mut Media) -> bool) -> bool {
        if self.busy == Some(Effect::Save) {
            return false;
        }
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return false;
        };
        let Some(media) = draft
            .media
            .iter_mut()
            .find(|media| media.id == id && media.kind == "stash")
        else {
            return false;
        };
        if !change(media) {
            return false;
        }
        draft.media_changed = true;
        true
    }

    fn change_stash(&mut self, id: &str, change: impl FnOnce(&mut Stash)) -> bool {
        self.change_stash_media(id, |media| {
            let Some(mut stash) = read_stash(media) else {
                return false;
            };
            change(&mut stash);
            let Ok(payload) = serde_json::to_string(&stash) else {
                return false;
            };
            media.text = Some(payload.into());
            true
        })
    }

    fn save_stash_name(&mut self, id: &str, view: &Entity<StashView>, cx: &mut Cx) {
        let Some(field) = view.read(cx).name.as_ref() else {
            return;
        };
        let title = field.read(cx).value();
        let title = title.trim();
        if !title.is_empty()
            && title.len() <= 4096
            && self.change_stash_media(id, |media| {
                media.title = title.to_owned();
                true
            })
        {
            view.update(cx, |state, _| state.name = None);
            cx.notify();
        }
    }

    pub fn stash_preview(&self, media: &Media, note: &Note, cx: &Cx) -> Button {
        let c = self.colors();
        let id = note.id.clone();
        let line = note
            .body
            .lines()
            .position(|line| crate::rich_doc::media_id_from_line(line) == Some(&media.id));
        let count = read_stash(media).map_or(0, |stash| {
            stash.items.iter().filter(|item| !item.archived).count()
        });
        btn(
            cx,
            format!("stash-preview-{}", media.id),
            row()
                .w_full()
                .gap_2()
                .child(icon(I::Inbox).text_color(c.red))
                .child(div().flex_1().truncate().child(media.title.clone()))
                .child(self.caption(count.to_string()))
                .child(icon(I::ChevronRight).size(px(14.)).text_color(c.dim)),
            move |s, w, cx| {
                if let Some(note) = s.note(&id).cloned() {
                    s.edit(note, line.map(|line| line + 1), w, cx);
                }
            },
        )
        .w_full()
        .h(px(46.))
        .bg(c.wash)
    }

    pub fn stash_widget(
        &self,
        draft: &Draft,
        media: &Media,
        frozen: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let widget = col()
            .id(format!("stash-{}", media.id))
            .w_full()
            .rounded(px(14.))
            .border_1()
            .border_color(c.line);
        let Some(stash) = read_stash(media) else {
            return widget.child(media.title.clone());
        };
        let initial_open = draft
            .original
            .media
            .iter()
            .all(|block| block.id != media.id);
        let placeholder = self.t("Nowa szybka notatka…", "New quick note…");
        let view = w.use_keyed_state(format!("stash-view-{}", media.id), cx, |w, cx| {
            let composer = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .placeholder(placeholder)
                    .auto_grow(2, 5)
            });
            let has_text = Cell::new(false);
            cx.subscribe_in(&composer, w, move |_, field, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let ready = !field.read(cx).value().trim().is_empty();
                    if has_text.replace(ready) != ready {
                        cx.notify();
                    }
                }
            })
            .detach();
            StashView {
                open: initial_open,
                archive: false,
                composer,
                name: None,
                added: None,
            }
        });
        let state = view.read(cx);
        let (open, archive) = (state.open, state.archive);
        let composer = state.composer.clone();
        let name = state.name.clone();
        let added = state.added;
        let archived = stash.items.iter().filter(|item| item.archived).count();
        let active = stash.items.len() - archived;
        let header = btn_plain(
            cx,
            format!("stash-toggle-{}", media.id),
            row()
                .w_full()
                .gap_3()
                .child(
                    row()
                        .size(px(34.))
                        .justify_center()
                        .rounded(px(9.))
                        .bg(c.peach)
                        .child(icon(I::Inbox).text_color(c.red)),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(media.title.clone()),
                )
                .child(self.caption(active.to_string()))
                .child(
                    icon(if open {
                        I::ChevronDown
                    } else {
                        I::ChevronRight
                    })
                    .size(px(15.))
                    .text_color(c.dim),
                ),
            {
                let view = view.clone();
                move |_, _, cx| {
                    view.update(cx, |state, cx| {
                        state.open = !state.open;
                        cx.notify();
                    })
                }
            },
        )
        .flex_1()
        .flex_shrink_1()
        .min_w_0()
        .h(px(49.))
        .hover(|button| button.bg(c.wash))
        .tab_index(0);
        let widget = widget.child(row().child(header).when(!frozen, |row| {
            let view = view.clone();
            let id = media.id.clone();
            let title = media.title.clone();
            let rename = self.t("Zmień nazwę stashu", "Rename stash");
            row.child(
                tip_btn(
                    cx,
                    format!("stash-rename-{id}"),
                    icon(I::Pencil).size(px(15.)),
                    rename,
                    move |_, w, cx| {
                        let field = input(&title, rename, false, w, cx);
                        cx.subscribe_in(&field, w, {
                            let view = view.downgrade();
                            let id = id.clone();
                            move |s, _, event: &InputEvent, _, cx| match event {
                                InputEvent::PressEnter { .. } => {
                                    if let Some(view) = view.upgrade() {
                                        s.save_stash_name(&id, &view, cx);
                                    }
                                }
                                InputEvent::Change => cx.notify(),
                                _ => {}
                            }
                        })
                        .detach();
                        field.update(cx, |field, cx| field.focus(w, cx));
                        view.update(cx, |state, _| {
                            state.open = true;
                            state.name = Some(field);
                        });
                    },
                )
                .mr_2()
                .text_color(c.dim)
                .tab_index(0),
            )
        }));
        if !open {
            return widget;
        }
        let mut body = col().gap_2().px_3().pb_3();
        if let Some(name) = name.filter(|_| !frozen) {
            let value = name.read(cx).value();
            let title = value.trim();
            let valid = !title.is_empty() && title.len() <= 4096;
            let cancel = view.clone();
            let save = view.clone();
            let id = media.id.clone();
            body =
                body.child(
                    row()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(
                            Input::new(&name).aria_label(self.t("Nazwa stashu", "Stash name")),
                        ))
                        .child(
                            btn(
                                cx,
                                format!("stash-name-cancel-{id}"),
                                self.t("Anuluj", "Cancel"),
                                move |_, _, cx| cancel.update(cx, |state, _| state.name = None),
                            )
                            .tab_index(0),
                        )
                        .when(valid, |row| {
                            row.child(
                                self.strong(btn(
                                    cx,
                                    format!("stash-name-save-{id}"),
                                    self.t("Zapisz", "Save"),
                                    move |s, _, cx| s.save_stash_name(&id, &save, cx),
                                ))
                                .tab_index(0),
                            )
                        }),
                );
        }
        if archived > 0 || archive {
            let tabs = [
                (false, self.t("Aktywne", "Active").to_owned()),
                (
                    true,
                    format!("{} · {archived}", self.t("Archiwum", "Archive")),
                ),
            ];
            body = body.child(row().gap_2().children(tabs.map(|(show_archive, title)| {
                let view = view.clone();
                btn(
                    cx,
                    format!("stash-tab-{}-{show_archive}", media.id),
                    title,
                    move |_, _, cx| {
                        view.update(cx, |state, cx| {
                            state.archive = show_archive;
                            cx.notify();
                        })
                    },
                )
                .when(archive == show_archive, |button| button.bg(c.wash))
            })));
        }
        if (archive && archived == 0) || (!archive && active == 0) {
            body = body.child(self.caption(if archive {
                self.t("Archiwum jest puste.", "The archive is empty.")
            } else {
                self.t("Brak aktywnych szybkich notatek.", "No active quick notes.")
            }));
        }
        for item in stash
            .items
            .iter()
            .rev()
            .filter(|item| item.archived == archive)
        {
            let stamp = chrono::DateTime::from_timestamp_millis(item.created_at as i64)
                .map(|date| {
                    date.with_timezone(&Local)
                        .format("%d.%m · %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let item_id = item.id;
            let stash_id = media.id.clone();
            let mut card = col().gap_2().rounded(px(10.)).bg(c.wash).p_2().child(
                row()
                    .justify_between()
                    .child(self.caption(stamp))
                    .when(!frozen, |row| {
                        row.child(
                            tip_btn(
                                cx,
                                format!("stash-archive-{item_id}"),
                                icon(if archive { I::Undo2 } else { I::Archive }).size(px(16.)),
                                if archive {
                                    self.t("Przywróć", "Restore")
                                } else {
                                    self.t("Archiwizuj", "Archive")
                                },
                                move |s, _, _| {
                                    s.change_stash(&stash_id, |stash| {
                                        if let Some(item) =
                                            stash.items.iter_mut().find(|item| item.id == item_id)
                                        {
                                            item.archived = !archive;
                                        }
                                    });
                                },
                            )
                            .text_color(c.dim)
                            .tab_index(0),
                        )
                    }),
            );
            if !item.text.is_empty() {
                card = card.child(div().child(item.text.clone()));
            }
            for clip in draft
                .media
                .iter()
                .filter(|m| item.attachments.contains(&m.id))
            {
                if clip.kind == "audio" {
                    card = card.child(self.audio_controls(clip, &draft.original, None, cx));
                } else if clip.kind == "transcript" {
                    card = card.child(self.media_card(clip, &draft.original, true, cx));
                }
            }
            body = if !cx.reduce_motion()
                && added.is_some_and(|(id, at)| {
                    id == item_id && at.elapsed() < Duration::from_millis(450)
                }) {
                body.child(motion::appear(card, format!("stash-item-{item_id}"), 11.))
            } else {
                body.child(card)
            };
        }
        if !archive && !frozen {
            let id = media.id.clone();
            let ready = !composer.read(cx).value().trim().is_empty();
            body = body.child(
                Textarea::new(&composer)
                    .aria_label(placeholder)
                    .bg(c.wash)
                    .rounded(px(9.)),
            );
            let button = if ready {
                self.strong(btn(
                    cx,
                    format!("stash-add-{id}"),
                    label(I::Plus, self.t("Dodaj", "Add")),
                    move |s, w, cx| {
                        let text = composer.read(cx).value().trim().to_owned();
                        let item_id = Uuid::new_v4();
                        if !text.is_empty()
                            && s.change_stash(&id, |stash| {
                                stash.items.push(StashItem {
                                    id: item_id,
                                    text,
                                    created_at: Local::now().timestamp_millis().max(0) as u64,
                                    attachments: Vec::new(),
                                    archived: false,
                                })
                            })
                        {
                            composer.update(cx, |field, cx| field.set_value("", w, cx));
                            view.update(cx, |state, _| {
                                state.added = Some((item_id, Instant::now()))
                            });
                        }
                    },
                ))
                .tab_index(0)
                .into_any_element()
            } else {
                row()
                    .h(px(32.))
                    .px_2()
                    .text_color(c.dim)
                    .child(label(I::Plus, self.t("Dodaj", "Add")))
                    .into_any_element()
            };
            body = body.child(row().justify_end().child(button));
        }
        widget.child(body)
    }
}
