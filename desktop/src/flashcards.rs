use crate::*;
use gpui_component::input::{Textarea, TextareaState};
use notatnik_core::flashcards::{Card, Deck, MAX_CARDS, Tone, valid_title};
use uuid::Uuid;

#[derive(Default)]
pub struct Review {
    index: usize,
    revealed: Option<String>,
}

pub struct Session {
    id: String,
    edit: Edit,
    error: Option<&'static str>,
}

enum Edit {
    Menu(Option<String>),
    Card {
        id: Option<String>,
        front: Entity<TextareaState>,
        back: Entity<TextareaState>,
    },
    Appearance(Field, Tone),
    DeleteCard(String),
    DeleteDeck,
}

fn read(media: &Media) -> Option<Deck> {
    Deck::parse(media.text.as_deref()?)
}

fn tone_color(tone: Tone, c: Colors) -> Rgba {
    match tone {
        Tone::Neutral => c.dim,
        Tone::Blue => rgb(0x4285d4),
        Tone::Mint => rgb(0x349879),
        Tone::Lilac => rgb(0x9468ca),
    }
}

fn surface(tone: Tone, c: Colors) -> Rgba {
    match tone {
        Tone::Neutral => c.wash,
        _ => tone_color(tone, c).opacity(0.13),
    }
}

fn frame() -> Div {
    col()
        .w_full()
        .max_w(px(420.))
        .rounded(px(20.))
        .overflow_hidden()
}

impl Notebook {
    pub fn new_flashcards(&mut self, w: &mut Window, cx: &mut Cx) {
        let id = Uuid::new_v4().simple().to_string();
        let media = Media {
            id: id.clone(),
            kind: "flashcards".into(),
            title: "".into(),
            text: Deck::default().encode().map(Into::into),
            files: Vec::new(),
            peaks: Vec::new(),
            pages: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
            pdf_annotations: Vec::new(),
        };
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) else {
            return;
        };
        draft.media.push(media);
        draft.media_changed = true;
        draft
            .body
            .update(cx, |ed, cx| ed.insert_media(id.clone(), w, cx));
        self.edit_flashcard(&id, None, w, cx);
    }

    fn deck_media(&self, id: &str) -> Option<&Media> {
        self.draft
            .as_ref()?
            .media
            .iter()
            .find(|media| media.id == id && media.kind == "flashcards")
    }

    fn begin_flashcard_edit(&mut self, id: &str, edit: Edit, w: &mut Window, cx: &mut Cx) {
        if self.draft.as_ref().is_none_or(|draft| draft.read_only) {
            return;
        }
        match &edit {
            Edit::Card { front, .. } => front.update(cx, |field, cx| field.focus(w, cx)),
            Edit::Appearance(title, _) => title.update(cx, |field, cx| field.focus(w, cx)),
            _ => self.focus.focus(w, cx),
        }
        self.flashcard_edit = Some(Session {
            id: id.into(),
            edit,
            error: None,
        });
        self.table_edit = None;
        self.board = None;
        self.insert_open = false;
        cx.notify();
    }

    fn edit_flashcard(&mut self, id: &str, card_id: Option<String>, w: &mut Window, cx: &mut Cx) {
        let Some(deck) = self.deck_media(id).and_then(read) else {
            return;
        };
        let card = card_id
            .as_ref()
            .and_then(|id| deck.cards.iter().find(|card| &card.id == id));
        if card_id.is_some() && card.is_none() || card_id.is_none() && deck.cards.len() >= MAX_CARDS
        {
            return;
        }
        let front = card.map_or("", |card| &card.front).to_owned();
        let back = card.map_or("", |card| &card.back).to_owned();
        let question = self.t("Pytanie", "Question");
        let answer = self.t("Odpowiedź", "Answer");
        let front = cx.new(|cx| {
            TextareaState::new(w, cx)
                .auto_grow(2, 5)
                .placeholder(question)
                .default_value(front)
        });
        let back = cx.new(|cx| {
            TextareaState::new(w, cx)
                .auto_grow(2, 5)
                .placeholder(answer)
                .default_value(back)
        });
        self.begin_flashcard_edit(
            id,
            Edit::Card {
                id: card_id,
                front,
                back,
            },
            w,
            cx,
        );
    }

    fn close_flashcard_editor(&mut self, w: &mut Window, cx: &mut Cx) {
        self.flashcard_edit = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn flashcard_escape(&mut self, key: &str, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(session) = self.flashcard_edit.as_ref() else {
            return false;
        };
        if self.deck_media(&session.id).is_none() {
            self.flashcard_edit = None;
            return false;
        }
        if key != "escape" {
            return false;
        }
        self.close_flashcard_editor(w, cx);
        true
    }

    fn save_flashcard_editor(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(session) = self.flashcard_edit.as_ref() else {
            return;
        };
        let id = session.id.clone();
        let Some(mut deck) = self.deck_media(&id).and_then(read) else {
            self.close_flashcard_editor(w, cx);
            return;
        };
        let mut title = None;
        match &session.edit {
            Edit::Menu(_) => return,
            Edit::DeleteDeck => {
                if let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only) {
                    draft.media.retain(|media| media.id != id);
                    draft.media_changed = true;
                    draft.body.update(cx, |ed, cx| ed.remove_media(&id, w, cx));
                }
                self.close_flashcard_editor(w, cx);
                return;
            }
            Edit::DeleteCard(card) => deck.cards.retain(|item| &item.id != card),
            Edit::Appearance(field, tone) => {
                title = Some(field.read(cx).value().trim().to_owned());
                deck.tone = *tone;
            }
            Edit::Card { id, front, back } => {
                let front = front.read(cx).value().trim().to_owned();
                let back = back.read(cx).value().trim().to_owned();
                if let Some(id) = id {
                    let Some(card) = deck.cards.iter_mut().find(|card| &card.id == id) else {
                        self.close_flashcard_editor(w, cx);
                        return;
                    };
                    card.front = front;
                    card.back = back;
                } else {
                    deck.cards.push(Card {
                        id: Uuid::new_v4().simple().to_string(),
                        front,
                        back,
                    });
                }
            }
        }
        let Some(text) = deck
            .encode()
            .filter(|_| title.as_deref().is_none_or(valid_title))
        else {
            let error = self.t(
                "Sprawdź, czy obie strony mają tekst, i zmieść się w limicie długości.",
                "Fill in both sides and check the text length.",
            );
            if let Some(session) = &mut self.flashcard_edit {
                session.error = Some(error);
            }
            cx.notify();
            return;
        };
        if let Some(draft) = self.draft.as_mut().filter(|draft| !draft.read_only)
            && let Some(media) = draft.media.iter_mut().find(|media| media.id == id)
        {
            if let Some(title) = title {
                media.title = title.into();
            }
            media.text = Some(text.into());
            draft.media_changed = true;
        }
        self.close_flashcard_editor(w, cx);
    }

    fn flashcard_editor(&self, media: &Media, deck: &Deck, session: &Session, cx: &Cx) -> Div {
        let c = self.colors();
        let close = tip_btn_plain(
            cx,
            "close",
            icon(I::X),
            self.t("Zamknij", "Close"),
            |s, w, cx| s.close_flashcard_editor(w, cx),
        )
        .size(px(32.))
        .px_0();
        let title = match &session.edit {
            Edit::Menu(_) => self.t("Fiszki", "Flashcards"),
            Edit::Appearance(..) => self.t("Wygląd", "Appearance"),
            Edit::Card { id: Some(_), .. } => self.t("Edytuj fiszkę", "Edit flashcard"),
            Edit::Card { .. } => self.t("Nowa fiszka", "New flashcard"),
            Edit::DeleteCard(_) => self.t("Usunąć fiszkę?", "Delete flashcard?"),
            Edit::DeleteDeck => self.t("Usunąć zestaw fiszek?", "Delete flashcard deck?"),
        };
        let mut panel = col()
            .p_3()
            .gap_2()
            .bg(c.paper)
            .border_t_1()
            .border_color(c.line)
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(close),
            );
        let id = media.id.clone();
        match &session.edit {
            Edit::Menu(card) => {
                let mut actions = col().gap_1();
                if deck.cards.len() < MAX_CARDS {
                    let id = id.clone();
                    actions = actions.child(
                        btn_plain(
                            cx,
                            "add",
                            label(I::Plus, self.t("Dodaj fiszkę", "Add flashcard")),
                            move |s, w, cx| s.edit_flashcard(&id, None, w, cx),
                        )
                        .justify_start()
                        .hover(|b| b.bg(c.wash)),
                    );
                }
                if let Some(card) = card
                    .as_ref()
                    .filter(|id| deck.cards.iter().any(|card| &card.id == *id))
                {
                    let (edit_deck, edit_card) = (id.clone(), card.clone());
                    let (remove_deck, remove_card) = (id.clone(), card.clone());
                    actions = actions
                        .child(
                            btn_plain(
                                cx,
                                "edit",
                                label(I::Pencil, self.t("Edytuj tę fiszkę", "Edit this flashcard")),
                                move |s, w, cx| {
                                    s.edit_flashcard(&edit_deck, Some(edit_card.clone()), w, cx)
                                },
                            )
                            .justify_start()
                            .hover(|b| b.bg(c.wash)),
                        )
                        .child(
                            btn_plain(
                                cx,
                                "remove-card",
                                self.t("Usuń tę fiszkę", "Delete this flashcard"),
                                move |s, w, cx| {
                                    s.begin_flashcard_edit(
                                        &remove_deck,
                                        Edit::DeleteCard(remove_card.clone()),
                                        w,
                                        cx,
                                    )
                                },
                            )
                            .justify_start()
                            .text_color(c.red)
                            .hover(|b| b.bg(c.wash)),
                        );
                }
                let appearance = id.clone();
                actions = actions
                    .child(
                        btn_plain(
                            cx,
                            "appearance",
                            self.t("Wygląd", "Appearance"),
                            move |s, w, cx| {
                                if let Some(media) = s.deck_media(&appearance)
                                    && let Some(deck) = read(media)
                                {
                                    let name = media.title.clone();
                                    let field = input(
                                        &name,
                                        s.t("Opcjonalny tytuł", "Optional title"),
                                        false,
                                        w,
                                        cx,
                                    );
                                    s.begin_flashcard_edit(
                                        &appearance,
                                        Edit::Appearance(field, deck.tone),
                                        w,
                                        cx,
                                    );
                                }
                            },
                        )
                        .justify_start()
                        .hover(|b| b.bg(c.wash)),
                    )
                    .child(
                        btn_plain(
                            cx,
                            "remove-deck",
                            self.t("Usuń zestaw", "Delete deck"),
                            move |s, w, cx| s.begin_flashcard_edit(&id, Edit::DeleteDeck, w, cx),
                        )
                        .justify_start()
                        .text_color(c.red)
                        .hover(|b| b.bg(c.wash)),
                    );
                return panel.child(actions);
            }
            Edit::Appearance(field, selected) => {
                let swatches = [
                    (Tone::Neutral, self.t("Neutralny", "Neutral")),
                    (Tone::Blue, self.t("Błękitny", "Blue")),
                    (Tone::Mint, self.t("Miętowy", "Mint")),
                    (Tone::Lilac, self.t("Liliowy", "Lilac")),
                ];
                panel = panel
                    .child(
                        Input::new(field).aria_label(self.t("Opcjonalny tytuł", "Optional title")),
                    )
                    .child(
                        row()
                            .gap_1()
                            .children(swatches.into_iter().map(|(tone, name)| {
                                let color = tone_color(tone, c);
                                tip_btn_plain(
                                    cx,
                                    name,
                                    div()
                                        .size(px(18.))
                                        .rounded_full()
                                        .bg(color)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(tone == *selected, |d| {
                                            d.child(
                                                icon(I::Check)
                                                    .size(px(13.))
                                                    .text_color(rgb(0xffffff)),
                                            )
                                        }),
                                    name,
                                    move |s, _, cx| {
                                        if let Some(Session {
                                            edit: Edit::Appearance(_, current),
                                            ..
                                        }) = &mut s.flashcard_edit
                                        {
                                            *current = tone;
                                            cx.notify();
                                        }
                                    },
                                )
                                .size(px(32.))
                                .px_0()
                                .hover(|b| b.bg(c.wash))
                            })),
                    );
            }
            Edit::Card { front, back, .. } => {
                panel = panel
                    .child(Textarea::new(front).aria_label(self.t("Pytanie", "Question")))
                    .child(Textarea::new(back).aria_label(self.t("Odpowiedź", "Answer")));
            }
            Edit::DeleteCard(_) | Edit::DeleteDeck => {}
        }
        let deleting = matches!(&session.edit, Edit::DeleteCard(_) | Edit::DeleteDeck);
        panel
            .when_some(session.error, |d, error| {
                d.child(div().text_sm().text_color(c.red).child(error))
            })
            .child(
                row().justify_end().child(
                    btn(
                        cx,
                        "save",
                        if deleting {
                            self.t("Usuń", "Delete")
                        } else {
                            self.t("Gotowe", "Done")
                        },
                        |s, w, cx| s.save_flashcard_editor(w, cx),
                    )
                    .bg(if deleting { c.peach } else { c.wash })
                    .text_color(if deleting { c.red } else { c.ink }),
                ),
            )
    }

    pub fn flashcard_widget(
        &self,
        media: &Media,
        frozen: bool,
        view: &Entity<Review>,
        cx: &Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let Some(deck) = read(media) else {
            return div().id("bad-flashcards").text_color(c.dim).child(self.t(
                "Nie można odczytać fiszek.",
                "Could not read the flashcards.",
            ));
        };
        let review = view.read(cx);
        let count = deck.cards.len();
        let current = review.index.min(count.saturating_sub(1));
        let card = deck.cards.get(current);
        let flipped = card.is_some_and(|card| review.revealed.as_ref() == Some(&card.id));
        let turn = if flipped {
            self.t("Pokaż pytanie", "Show question")
        } else {
            self.t("Pokaż odpowiedź", "Show answer")
        };
        let id = media.id.clone();
        let widget = frame()
            .id("flashcards")
            .bg(surface(deck.tone, c))
            .border_1()
            .border_color(c.line);
        if !frozen
            && let Some(session) = self
                .flashcard_edit
                .as_ref()
                .filter(|session| session.id == id)
        {
            return widget.child(self.flashcard_editor(media, &deck, session, cx));
        }
        let face = card.map_or_else(
            || {
                if frozen {
                    self.t("Brak fiszek", "No flashcards")
                } else {
                    self.t("Dodaj fiszkę", "Add flashcard")
                }
            },
            |card| if flipped { &card.back } else { &card.front },
        );
        let content = col()
            .min_h(px(115.))
            .justify_center()
            .text_center()
            .px_5()
            .py_5()
            .when(media.title.is_empty() && !frozen, |d| d.pt(px(38.)))
            .text_size(px(22.))
            .line_height(px(28.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if card.is_some() { c.ink } else { c.dim })
            .child(face.to_owned())
            .id("face");
        let content = if let Some(card) = card {
            let view = view.clone();
            let card = card.id.clone();
            content
                .cursor_pointer()
                .active(|d| d.opacity(0.65))
                .on_click(move |_, _, cx| {
                    view.update(cx, |state, cx| {
                        state.revealed = (!flipped).then(|| card.clone());
                        cx.notify();
                    })
                })
        } else if !frozen {
            let id = id.clone();
            content
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, w, cx| s.edit_flashcard(&id, None, w, cx)))
        } else {
            content
        };
        let widget = widget.child(
            div()
                .relative()
                .when(!media.title.is_empty(), |d| {
                    d.child(
                        div()
                            .pt_3()
                            .pl_4()
                            .pr(px(48.))
                            .truncate()
                            .text_color(c.dim)
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(media.title.clone()),
                    )
                })
                .child(content)
                .when(!frozen, |d| {
                    let card = card.map(|card| card.id.clone());
                    d.child(
                        div().absolute().right_1().top_1().child(
                            tip_btn_plain(
                                cx,
                                "options",
                                icon(I::Ellipsis),
                                self.t("Opcje fiszek", "Flashcard options"),
                                move |s, w, cx| {
                                    s.begin_flashcard_edit(&id, Edit::Menu(card.clone()), w, cx)
                                },
                            )
                            .size(px(32.))
                            .px_0()
                            .text_color(c.dim)
                            .hover(|b| b.bg(c.wash)),
                        ),
                    )
                }),
        );
        let Some(card) = card else { return widget };
        let card = card.id.clone();
        let flip_view = view.clone();
        let flip = tip_btn_plain(
            cx,
            "turn",
            icon(I::Repeat).size(px(16.)),
            turn,
            move |_, _, cx| {
                flip_view.update(cx, |state, cx| {
                    state.revealed = (!flipped).then(|| card.clone());
                    cx.notify();
                });
            },
        )
        .size(px(32.))
        .px_0()
        .text_color(c.dim)
        .hover(|b| b.bg(c.wash));
        let mut footer = row().relative().justify_center().min_h(px(38.));
        if count == 1 {
            footer = footer.child(flip);
        } else {
            for (target, glyph, hint) in [
                (
                    current.checked_sub(1),
                    I::ChevronLeft,
                    self.t("Poprzednia fiszka", "Previous flashcard"),
                ),
                (
                    (current + 1 < count).then_some(current + 1),
                    I::ChevronRight,
                    self.t("Następna fiszka", "Next flashcard"),
                ),
            ] {
                let nav = if let Some(target) = target {
                    let view = view.clone();
                    tip_btn_plain(
                        cx,
                        hint,
                        icon(glyph).size(px(15.)),
                        hint,
                        move |_, _, cx| {
                            view.update(cx, |state, cx| {
                                state.index = target;
                                state.revealed = None;
                                cx.notify();
                            });
                        },
                    )
                    .size(px(32.))
                    .px_0()
                    .text_color(c.dim)
                    .hover(|b| b.bg(c.wash))
                    .into_any_element()
                } else {
                    row()
                        .justify_center()
                        .size(px(32.))
                        .text_color(c.dim)
                        .opacity(0.35)
                        .child(icon(glyph).size(px(15.)))
                        .into_any_element()
                };
                footer = footer.child(nav).when(glyph == I::ChevronLeft, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(c.dim)
                            .child(format!("{} / {count}", current + 1)),
                    )
                });
            }
            footer = footer.child(div().absolute().right_1().top(px(3.)).child(flip));
        }
        widget.child(footer)
    }

    pub fn flashcard_preview(&self, media: &Media, note: &Note, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let id = media.id.clone();
        let note_id = note.id.clone();
        let deck = read(media).unwrap_or_default();
        frame()
            .id(format!("flashcards-preview-{id}"))
            .min_h(px(84.))
            .justify_center()
            .bg(surface(deck.tone, c))
            .border_1()
            .border_color(c.line)
            .gap_1()
            .py_3()
            .px_4()
            .text_center()
            .cursor_pointer()
            .hover(|d| d.opacity(0.8))
            .when(!media.title.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(c.dim)
                        .truncate()
                        .child(media.title.clone()),
                )
            })
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .child(deck.cards.first().map_or_else(
                        || self.t("Fiszki", "Flashcards").to_owned(),
                        |card| card.front.clone(),
                    )),
            )
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                if let Some(note) = s.note(&note_id).cloned() {
                    let line = note
                        .body
                        .lines()
                        .position(|line| rich_doc::media_id_from_line(line) == Some(id.as_str()));
                    s.edit(note, line.map(|index| index + 1), w, cx);
                }
            }))
    }
}
