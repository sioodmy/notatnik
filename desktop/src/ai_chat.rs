//! Minimalist, Apple-grade local Gemma 3 1B AI Chat UI + 3D Ceramic Sputnik Voice Assistant.
//! Supports rich Markdown output, collapsible thinking & tool pills, interactive widgets
//! (albums, PDFs, calendar items, voice notes, sheets, notes), and Piper TTS voice mode.

use super::*;
use crate::ai_runtime::{AiCommand, AiEvent, HistoryTurn, RuntimeStatus, ToolCallUi};
use crate::piper::{PiperEvent, PiperState};
use crate::sputnik::{SputnikPhase, sputnik_3d_stage, sputnik_icon};
use crate::whisper::{WhisperEvent, WhisperRequest, WhisperState};
use pulldown_cmark::{Event as MdEvent, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Clone)]
pub struct ChatMessage {
    pub id: u64,
    pub role: ChatRole,
    pub text: String,
    pub thinking: String,
    pub thinking_expanded: bool,
    pub thinking_started: Option<Instant>,
    pub thinking_ms: Option<u64>,
    pub tools: Vec<ToolCallUi>,
    pub tools_expanded: bool,
    pub widgets: Vec<Value>,
    pub streaming: bool,
    pub error: Option<String>,
    pub voice_turn: bool,
}

pub struct ChatState {
    pub messages: Vec<ChatMessage>,
    pub composer: Field,
    pub scroll: ScrollHandle,
    pub scope_book: bool,
    pub status: RuntimeStatus,
    pub active_turn_id: Option<u64>,
    pub next_turn_id: u64,
    pub anim_start: Instant,
    pub anim_frame: u64,
    // Sputnik 3D Voice Assistant state
    pub voice_open: bool,
    pub voice_muted: bool,
    pub voice_transcribing: bool,
    pub voice_utterance_id: u64,
    pub voice_last_user: String,
    pub voice_error: Option<String>,
    pub piper_state: PiperState,
    pub whisper_state: WhisperState,
    pub pending_speech_text: Option<String>,
}

impl ChatState {
    pub fn new(w: &mut Window, cx: &mut App) -> Self {
        Self {
            messages: Vec::new(),
            composer: input("", "Zapytaj o swoje notatki…", false, w, cx),
            scroll: ScrollHandle::new(),
            scope_book: false,
            status: RuntimeStatus::Off,
            active_turn_id: None,
            next_turn_id: 1,
            anim_start: Instant::now(),
            anim_frame: 0,
            voice_open: false,
            voice_muted: false,
            voice_transcribing: false,
            voice_utterance_id: 0,
            voice_last_user: String::new(),
            voice_error: None,
            piper_state: PiperState::Idle,
            whisper_state: WhisperState::Idle,
            pending_speech_text: None,
        }
    }

    pub fn is_animating(&self, player: &audio::Status) -> bool {
        self.voice_open
            || self.active_turn_id.is_some()
            || self.voice_transcribing
            || player.voice_listening
            || player.voice_speaking
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.active_turn_id = None;
        self.voice_last_user.clear();
        self.voice_error = None;
        self.voice_transcribing = false;
        self.pending_speech_text = None;
    }
}

/// Render Markdown into clean, minimalist GPUI elements using `pulldown-cmark`.
fn render_markdown(md: &str, c: Colors) -> Div {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(md, opts);

    let mut root = col().w_full().gap(px(7.));
    let mut plain = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut bold = 0u32;
    let mut italic = 0u32;
    let mut strike = 0u32;
    let mut heading: Option<HeadingLevel> = None;
    let mut in_blockquote = false;
    let mut in_code_block = false;
    let mut code_buf = String::new();
    let mut list_stack: Vec<Option<u64>> = Vec::new(); // None = bullet, Some(n) = ordered counter
    let mut current_bullet: Option<String> = None;

    let flush_text = |root: &mut Div,
                      plain: &mut String,
                      highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
                      heading: Option<HeadingLevel>,
                      in_blockquote: bool,
                      bullet: &mut Option<String>| {
        if plain.is_empty() {
            return;
        }
        let text = std::mem::take(plain);
        let hl = std::mem::take(highlights);
        let styled = StyledText::new(text).with_highlights(hl);
        let mut node = div().flex_1().min_w_0().child(styled);
        if let Some(level) = heading {
            node = node
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(match level {
                    HeadingLevel::H1 => 18.,
                    HeadingLevel::H2 => 16.5,
                    _ => 15.,
                }))
                .mt_1();
        } else {
            node = node.text_size(px(14.5)).line_height(px(22.5));
        }

        let elem: Div = if let Some(marker) = bullet.take() {
            row()
                .w_full()
                .items_start()
                .gap_2()
                .pl_1()
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .text_size(px(13.5))
                        .text_color(c.dim)
                        .child(marker),
                )
                .child(node)
        } else if in_blockquote {
            div()
                .w_full()
                .pl_3()
                .py_1()
                .border_l_2()
                .border_color(c.line)
                .text_color(c.dim)
                .child(node)
        } else {
            div().w_full().child(node)
        };
        *root = std::mem::replace(root, col()).child(elem);
    };

    for event in parser {
        match event {
            MdEvent::Start(Tag::Heading { level, .. }) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                heading = Some(level);
            }
            MdEvent::End(TagEnd::Heading(_)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                heading = None;
            }
            MdEvent::Start(Tag::Paragraph) => {}
            MdEvent::End(TagEnd::Paragraph) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
            }
            MdEvent::Start(Tag::BlockQuote(_)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                in_blockquote = true;
            }
            MdEvent::End(TagEnd::BlockQuote(_)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                in_blockquote = false;
            }
            MdEvent::Start(Tag::List(first)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                list_stack.push(first);
            }
            MdEvent::End(TagEnd::List(_)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                list_stack.pop();
            }
            MdEvent::Start(Tag::Item) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                current_bullet = match list_stack.last_mut() {
                    Some(Some(num)) => {
                        let s = format!("{num}.");
                        *num += 1;
                        Some(s)
                    }
                    _ => Some("•".into()),
                };
            }
            MdEvent::End(TagEnd::Item) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
            }
            MdEvent::Start(Tag::CodeBlock(_)) => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                in_code_block = true;
                code_buf.clear();
            }
            MdEvent::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let code = std::mem::take(&mut code_buf);
                root = root.child(
                    div()
                        .w_full()
                        .rounded(px(10.))
                        .bg(c.wash)
                        .border_1()
                        .border_color(c.line)
                        .px_3()
                        .py_2()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .child(code.trim_end().to_owned()),
                );
            }
            MdEvent::Start(Tag::Strong) => bold += 1,
            MdEvent::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            MdEvent::Start(Tag::Emphasis) => italic += 1,
            MdEvent::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            MdEvent::Start(Tag::Strikethrough) => strike += 1,
            MdEvent::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            MdEvent::Text(t) => {
                if in_code_block {
                    code_buf.push_str(&t);
                } else {
                    let start = plain.len();
                    plain.push_str(&t);
                    if bold > 0 || italic > 0 || strike > 0 {
                        let mut style = HighlightStyle::default();
                        if bold > 0 {
                            style.font_weight = Some(FontWeight::SEMIBOLD);
                        }
                        if italic > 0 {
                            style.font_style = Some(FontStyle::Italic);
                        }
                        if strike > 0 {
                            style.strikethrough = Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: None,
                            });
                        }
                        highlights.push((start..plain.len(), style));
                    }
                }
            }
            MdEvent::Code(t) => {
                if in_code_block {
                    code_buf.push_str(&t);
                } else {
                    let start = plain.len();
                    plain.push(' ');
                    plain.push_str(&t);
                    plain.push(' ');
                    highlights.push((
                        start..plain.len(),
                        HighlightStyle {
                            background_color: Some(c.wash.into()),
                            font_weight: Some(FontWeight::MEDIUM),
                            ..Default::default()
                        },
                    ));
                }
            }
            MdEvent::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    plain.push(' ');
                }
            }
            MdEvent::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    plain.push('\n');
                }
            }
            MdEvent::Rule => {
                flush_text(
                    &mut root,
                    &mut plain,
                    &mut highlights,
                    heading,
                    in_blockquote,
                    &mut current_bullet,
                );
                root = root.child(div().w_full().h(px(1.)).my_1().bg(c.line));
            }
            _ => {}
        }
    }
    flush_text(
        &mut root,
        &mut plain,
        &mut highlights,
        heading,
        in_blockquote,
        &mut current_bullet,
    );
    root
}

impl Notebook {
    pub fn open_assistant(&mut self, w: &mut Window, cx: &mut Cx) {
        self.assistant = true;
        self.agenda = false;
        self.draft = None;
        let hint = self.t("Zapytaj o swoje notatki…", "Ask about your notes…");
        self.chat.composer.update(cx, |inp, cx| {
            inp.set_placeholder(hint, w, cx);
            inp.focus(w, cx);
        });
        // Warm up Gemma 3 1B cleanly in the background once the user opens Assistant.
        if matches!(
            self.chat.status,
            RuntimeStatus::Off | RuntimeStatus::Standby
        ) {
            self.ai.send(AiCommand::Warmup);
        }
        cx.notify();
    }

    pub fn open_sputnik_voice(&mut self, w: &mut Window, cx: &mut Cx) {
        self.assistant = true;
        self.agenda = false;
        self.draft = None;
        self.chat.voice_open = true;
        self.chat.voice_error = None;
        // Warm up Gemma 3 1B + Piper TTS quietly in the background
        if matches!(
            self.chat.status,
            RuntimeStatus::Off | RuntimeStatus::Standby
        ) {
            self.ai.send(AiCommand::Warmup);
        }
        self.piper.warmup(self.db.settings.language.clone());
        // Start listening right away (like invoking Siri)
        self.start_sputnik_listening(cx);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub fn close_sputnik_voice(&mut self, w: &mut Window, cx: &mut Cx) {
        self.chat.voice_open = false;
        self.chat.voice_transcribing = false;
        self.chat.pending_speech_text = None;
        self.piper.stop();
        self.sound(audio::Action::StopSpeech);
        if self.player.voice_listening {
            self.sound(audio::Action::Stop);
        }
        self.chat.composer.update(cx, |inp, cx| inp.focus(w, cx));
        cx.notify();
    }

    pub fn start_sputnik_listening(&mut self, cx: &mut Cx) {
        self.piper.stop();
        self.sound(audio::Action::StopSpeech);
        self.ai.stop_generation();
        self.chat.active_turn_id = None;
        self.chat.voice_transcribing = false;
        self.chat.voice_error = None;
        self.chat.pending_speech_text = None;
        self.sound(audio::Action::RecordVoiceAssistant);
        cx.notify();
    }

    pub fn finish_sputnik_listening(&mut self, cx: &mut Cx) {
        if self.player.voice_listening {
            self.chat.voice_transcribing = true;
            self.sound(audio::Action::FinishVoiceAssistant);
            cx.notify();
        }
    }

    pub fn handle_sputnik_tap(&mut self, cx: &mut Cx) {
        if self.player.voice_listening {
            self.finish_sputnik_listening(cx);
        } else if self.player.voice_speaking
            || self.chat.active_turn_id.is_some()
            || self.chat.voice_transcribing
        {
            // Tap to barge in / interrupt and speak a new question immediately
            self.start_sputnik_listening(cx);
        } else {
            self.start_sputnik_listening(cx);
        }
    }

    pub fn send_chat_prompt(
        &mut self,
        prompt: String,
        voice_mode: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let prompt = prompt.trim().to_owned();
        if prompt.is_empty() || self.chat.active_turn_id.is_some() {
            return;
        }
        if voice_mode {
            self.chat.voice_last_user = prompt.clone();
            self.chat.voice_error = None;
        } else {
            self.chat
                .composer
                .update(cx, |inp, cx| inp.set_value("", w, cx));
        }

        let user_id = self.chat.next_turn_id;
        self.chat.next_turn_id += 1;
        self.chat.messages.push(ChatMessage {
            id: user_id,
            role: ChatRole::User,
            text: prompt,
            thinking: String::new(),
            thinking_expanded: false,
            thinking_started: None,
            thinking_ms: None,
            tools: Vec::new(),
            tools_expanded: false,
            widgets: Vec::new(),
            streaming: false,
            error: None,
            voice_turn: voice_mode,
        });

        let turn_id = self.chat.next_turn_id;
        self.chat.next_turn_id += 1;
        self.chat.messages.push(ChatMessage {
            id: turn_id,
            role: ChatRole::Assistant,
            text: String::new(),
            thinking: String::new(),
            thinking_expanded: false,
            thinking_started: Some(Instant::now()),
            thinking_ms: None,
            tools: Vec::new(),
            tools_expanded: false,
            widgets: Vec::new(),
            streaming: true,
            error: None,
            voice_turn: voice_mode,
        });
        self.chat.active_turn_id = Some(turn_id);

        let history: Vec<HistoryTurn> = self
            .chat
            .messages
            .iter()
            .filter(|m| !m.streaming && !m.text.trim().is_empty())
            .map(|m| HistoryTurn {
                role: match m.role {
                    ChatRole::User => "user".into(),
                    ChatRole::Assistant => "assistant".into(),
                },
                content: m.text.clone(),
            })
            .collect();

        let (scope_book_id, scope_book_name) = if self.chat.scope_book {
            self.active()
                .map(|b| (Some(b.id.clone()), Some(b.name.clone())))
                .unwrap_or((None, None))
        } else {
            (None, None)
        };
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.ai.send(AiCommand::SendTurn {
            turn_id,
            history,
            scope_book_id,
            scope_book_name,
            language: self.db.settings.language.clone(),
            today,
            voice_mode,
        });
        self.chat.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub fn stop_chat_generation(&mut self, cx: &mut Cx) {
        self.ai.stop_generation();
        self.piper.stop();
        self.sound(audio::Action::StopSpeech);
        if let Some(tid) = self.chat.active_turn_id.take()
            && let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == tid)
        {
            msg.streaming = false;
            if let Some(t0) = msg.thinking_started.take() {
                msg.thinking_ms = Some(t0.elapsed().as_millis() as u64);
            }
        }
        cx.notify();
    }

    pub fn receive_ai_event(&mut self, event: AiEvent, cx: &mut Cx) {
        match event {
            AiEvent::Status(st) => {
                self.chat.status = st;
            }
            AiEvent::ThinkingDelta { turn_id, delta } => {
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    if msg.thinking_started.is_none() {
                        msg.thinking_started = Some(Instant::now());
                    }
                    msg.thinking.push_str(&delta);
                }
            }
            AiEvent::TextDelta { turn_id, delta } => {
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    if msg.thinking_ms.is_none()
                        && let Some(t0) = msg.thinking_started.take()
                        && !msg.thinking.trim().is_empty()
                    {
                        msg.thinking_ms = Some(t0.elapsed().as_millis() as u64);
                    }
                    msg.text.push_str(&delta);
                }
                self.chat.scroll.scroll_to_bottom();
            }
            AiEvent::ToolStart {
                turn_id,
                call_id,
                name,
                label,
                detail,
            } => {
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    msg.tools.push(ToolCallUi {
                        id: call_id,
                        name,
                        label,
                        summary: String::new(),
                        running: true,
                        ok: true,
                        detail,
                    });
                }
                self.chat.scroll.scroll_to_bottom();
            }
            AiEvent::ToolDone {
                turn_id,
                call_id,
                summary,
                ok,
                widgets,
                mutated,
            } => {
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    if let Some(tool) = msg.tools.iter_mut().find(|t| t.id == call_id) {
                        tool.running = false;
                        tool.ok = ok;
                        tool.summary = summary;
                    }
                    msg.widgets.extend(widgets);
                }
                if mutated {
                    // Refresh snapshot immediately so UI reflects checked todos / edited / created notes!
                    self.command(Effect::Poll, json!({"op":"snapshot"}), cx);
                }
                self.chat.scroll.scroll_to_bottom();
            }
            AiEvent::TurnDone { turn_id } => {
                let mut speak_text: Option<String> = None;
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    msg.streaming = false;
                    if msg.thinking_ms.is_none()
                        && let Some(t0) = msg.thinking_started.take()
                        && !msg.thinking.trim().is_empty()
                    {
                        msg.thinking_ms = Some(t0.elapsed().as_millis() as u64);
                    }
                    if msg.voice_turn && self.chat.voice_open && !self.chat.voice_muted {
                        let t = msg.text.trim();
                        if !t.is_empty() {
                            speak_text = Some(t.to_owned());
                        }
                    }
                }
                if self.chat.active_turn_id == Some(turn_id) {
                    self.chat.active_turn_id = None;
                }
                if let Some(text) = speak_text {
                    let uid = self.piper.speak(text, self.db.settings.language.clone());
                    self.chat.voice_utterance_id = uid;
                }
                self.chat.scroll.scroll_to_bottom();
            }
            AiEvent::TurnError { turn_id, error } => {
                if let Some(msg) = self.chat.messages.iter_mut().find(|m| m.id == turn_id) {
                    msg.streaming = false;
                    msg.error = Some(error.clone());
                }
                if self.chat.active_turn_id == Some(turn_id) {
                    self.chat.active_turn_id = None;
                }
                if self.chat.voice_open {
                    self.chat.voice_error = Some(error);
                }
            }
        }
        cx.notify();
    }

    pub fn receive_whisper_event(&mut self, event: WhisperEvent, w: &mut Window, cx: &mut Cx) {
        match event {
            WhisperEvent::State(st) => {
                self.chat.whisper_state = st;
            }
            WhisperEvent::Dictation(res) => {
                self.chat.voice_transcribing = false;
                match res {
                    Ok(text) => {
                        let cleaned = text.trim().to_owned();
                        if cleaned.is_empty() {
                            self.chat.voice_error = Some(
                                self.t(
                                    "Nie usłyszałem słów — dotknij Sputnika i spróbuj ponownie.",
                                    "Didn’t catch any speech — tap Sputnik to try again.",
                                )
                                .into(),
                            );
                        } else if self.chat.voice_open {
                            self.send_chat_prompt(cleaned, true, w, cx);
                        }
                    }
                    Err(err) => {
                        self.chat.voice_error = Some(err);
                    }
                }
            }
            WhisperEvent::NoteTranscript {
                note_id,
                media_id,
                transcript,
            } => {
                self.transcribing_media
                    .remove(&(note_id.clone(), media_id.clone()));
                if let Some(note) = self.db.notes.iter_mut().find(|n| n.id == note_id)
                    && let Some(m) = note.media.iter_mut().find(|m| m.id == media_id)
                {
                    m.transcript = Some(Arc::from(transcript.as_str()));
                }
                if let Some(d) = self.draft.as_mut().filter(|d| d.original.id == note_id)
                    && let Some(m) = d.media.iter_mut().find(|m| m.id == media_id)
                {
                    m.transcript = Some(Arc::from(transcript.as_str()));
                }
                self.invalidate_note(&note_id);
                // Persist cleanly in core DB (non-blocking)
                self.command(
                    Effect::SetTranscript,
                    json!({
                        "op": "setTranscript",
                        "noteId": note_id,
                        "mediaId": media_id,
                        "transcript": transcript,
                    }),
                    cx,
                );
            }
            WhisperEvent::NoteError {
                note_id,
                media_id,
                error,
            } => {
                let was_urgent = self
                    .transcribing_media
                    .remove(&(note_id.clone(), media_id.clone()));
                if was_urgent && self.expanded_transcripts.contains(&(note_id, media_id)) {
                    self.message = Some(format!("Transkrypcja: {error}"));
                }
            }
        }
        cx.notify();
    }

    pub fn receive_piper_event(&mut self, event: PiperEvent, cx: &mut Cx) {
        match event {
            PiperEvent::State(st) => {
                self.chat.piper_state = st;
            }
            PiperEvent::Audio {
                utterance_id,
                wav_bytes,
                envelope,
                duration_secs,
            } => {
                if self.chat.voice_open
                    && !self.chat.voice_muted
                    && utterance_id == self.chat.voice_utterance_id
                {
                    self.sound(audio::Action::SpeakWav {
                        utterance_id,
                        wav_bytes,
                        envelope,
                        duration_secs,
                    });
                }
            }
            PiperEvent::Error {
                utterance_id,
                error,
            } => {
                if self.chat.voice_open && utterance_id == self.chat.voice_utterance_id {
                    self.chat.voice_error = Some(error);
                }
            }
        }
        cx.notify();
    }

    pub fn enqueue_lazy_transcriptions(&mut self) {
        // Respect privacy & read-only notebooks; only queue writable unlocked notes without transcript.
        let lang = self.db.settings.language.clone();
        let mut jobs = Vec::new();
        for note in &self.db.notes {
            if !self.writable(&note.book_id) {
                continue;
            }
            for block in &note.media {
                if block.kind != "audio" {
                    continue;
                }
                if block
                    .transcript
                    .as_deref()
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    continue;
                }
                let key = (note.id.clone(), block.id.clone());
                if self.lazy_queued_media.contains(&key) {
                    continue;
                }
                if let Some(file) = block.files.first()
                    && let Ok(bytes) = base64::Engine::decode(
                        &base64::engine::general_purpose::STANDARD,
                        file.data.as_bytes(),
                    )
                {
                    self.lazy_queued_media.insert(key);
                    jobs.push((note.id.clone(), block.id.clone(), bytes));
                }
            }
        }
        // Only run automatic lazy background transcription once Whisper model is already cached
        // (or in mock mode), so opening the app never unexpectedly downloads 181 MB without user action.
        if !jobs.is_empty()
            && (crate::whisper::model_installed()
                || std::env::var("NOTATNIK_WHISPER_MOCK").as_deref() == Ok("1"))
        {
            for (note_id, media_id, audio_bytes) in jobs {
                self.whisper.enqueue(WhisperRequest::Note {
                    note_id,
                    media_id,
                    audio_bytes,
                    language: lang.clone(),
                    urgent: false,
                });
            }
        }
    }

    pub fn request_urgent_transcription(&mut self, note_id: &str, block: &Media, cx: &mut Cx) {
        let key = (note_id.to_owned(), block.id.clone());
        if self.transcribing_media.contains(&key) {
            return;
        }
        let Some(file) = block.files.first() else {
            return;
        };
        let Ok(audio_bytes) = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            file.data.as_bytes(),
        ) else {
            return;
        };
        self.transcribing_media.insert(key);
        self.whisper.enqueue(WhisperRequest::Note {
            note_id: note_id.to_owned(),
            media_id: block.id.clone(),
            audio_bytes,
            language: self.db.settings.language.clone(),
            urgent: true,
        });
        cx.notify();
    }

    /// Render a single interactive widget card returned by an agent tool.
    fn render_widget(&self, widget: &Value, id_prefix: usize, cx: &Cx) -> Option<AnyElement> {
        let c = self.colors();
        let kind = widget["kind"].as_str()?;
        match kind {
            "album" => {
                let note_id = widget["noteId"].as_str()?.to_owned();
                let media_id = widget["mediaId"].as_str()?.to_owned();
                let title = widget["title"].as_str().unwrap_or("Album").to_owned();
                let note_title = widget["noteTitle"].as_str().unwrap_or("").to_owned();
                let live_block = self
                    .note(&note_id)
                    .and_then(|n| n.media.iter().find(|m| m.id == media_id))
                    .cloned();
                let count = live_block
                    .as_ref()
                    .map(|b| b.files.len())
                    .unwrap_or_else(|| widget["photoCount"].as_u64().unwrap_or(0) as usize);

                let mut strip = row().gap(px(4.)).w_full();
                if let Some(block) = &live_block {
                    for (i, file) in block.files.iter().take(3).enumerate() {
                        let open_block = block.clone();
                        let open_note_id = note_id.clone();
                        let extra = if i == 2 && block.files.len() > 3 {
                            Some(format!("+{}", block.files.len() - 3))
                        } else {
                            None
                        };
                        let tile = div()
                            .relative()
                            .flex_1()
                            .h(px(108.))
                            .rounded(px(10.))
                            .overflow_hidden()
                            .bg(c.wash)
                            .child(media::photo_preview_elem(
                                file,
                                ObjectFit::Cover,
                                Some(false),
                            ))
                            .when_some(extra, |d, badge| {
                                d.child(
                                    row()
                                        .absolute()
                                        .inset_0()
                                        .justify_center()
                                        .bg(rgba(0x10101478))
                                        .text_color(rgb(0xffffff))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(15.))
                                        .child(badge),
                                )
                            });
                        strip = strip.child(
                            btn(
                                cx,
                                ("w-album-tile", id_prefix * 10 + i),
                                tile,
                                move |s, w, cx| {
                                    s.chat.voice_open = false;
                                    s.media = Some(open_block.clone());
                                    s.photo = i;
                                    s.zoom = false;
                                    s.panel = Panel::Gallery;
                                    s.touch_media_pub(&open_block.id, &open_note_id, cx);
                                    s.focus.focus(w, cx);
                                },
                            )
                            .flex_1()
                            .h(px(108.))
                            .px_0(),
                        );
                    }
                }

                let open_block = live_block.clone();
                let open_note = note_id.clone();
                Some(
                    col()
                        .w_full()
                        .rounded(px(14.))
                        .bg(c.wash)
                        .border_1()
                        .border_color(c.line)
                        .p(px(10.))
                        .gap_2()
                        .child(strip)
                        .child(
                            row()
                                .w_full()
                                .gap_2()
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(13.5))
                                                .child(title),
                                        )
                                        .child(self.caption(format!(
                                            "{} · {} {}",
                                            note_title,
                                            count,
                                            if count == 1 {
                                                self.t("zdjęcie", "photo")
                                            } else {
                                                self.t("zdjęć", "photos")
                                            }
                                        ))),
                                )
                                .when_some(open_block, |r, blk| {
                                    r.child(
                                        btn(
                                            cx,
                                            ("w-album-open", id_prefix),
                                            self.t("Otwórz", "Open"),
                                            move |s, w, cx| {
                                                s.chat.voice_open = false;
                                                s.media = Some(blk.clone());
                                                s.photo = 0;
                                                s.zoom = false;
                                                s.panel = Panel::Gallery;
                                                s.touch_media_pub(&blk.id, &open_note, cx);
                                                s.focus.focus(w, cx);
                                            },
                                        )
                                        .bg(c.paper)
                                        .border_1()
                                        .border_color(c.line)
                                        .text_size(px(12.5)),
                                    )
                                }),
                        )
                        .into_any_element(),
                )
            }
            "pdf" => {
                let note_id = widget["noteId"].as_str()?.to_owned();
                let media_id = widget["mediaId"].as_str()?.to_owned();
                let title = widget["title"]
                    .as_str()
                    .unwrap_or("Dokument PDF")
                    .to_owned();
                let page = widget["page"].as_u64().unwrap_or(1).max(1) as u32;
                let pages = widget["pages"].as_u64().unwrap_or(1).max(1) as u32;
                let excerpt = widget["excerpt"].as_str().unwrap_or("").to_owned();
                let live_block = self
                    .note(&note_id)
                    .and_then(|n| n.media.iter().find(|m| m.id == media_id))
                    .cloned();

                let thumb: AnyElement = if let Some(img_arc) = live_block
                    .as_ref()
                    .and_then(|b| b.files.first())
                    .and_then(|f| f.preview_image.clone())
                {
                    div()
                        .flex_none()
                        .w(px(44.))
                        .h(px(58.))
                        .rounded(px(6.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(c.line)
                        .bg(rgb(0xffffff))
                        .child(
                            img(ImageSource::Image(img_arc))
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .into_any_element()
                } else {
                    col()
                        .flex_none()
                        .w(px(44.))
                        .h(px(58.))
                        .rounded(px(6.))
                        .bg(c.paper)
                        .border_1()
                        .border_color(c.line)
                        .items_center()
                        .justify_center()
                        .child(icon(I::FileText).text_color(c.red))
                        .into_any_element()
                };

                let card_body = row()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(thumb)
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(13.5))
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(c.paper)
                                            .border_1()
                                            .border_color(c.line)
                                            .text_size(px(11.5))
                                            .text_color(c.dim)
                                            .child(format!(
                                                "{} {}/{}",
                                                self.t("str.", "p."),
                                                page,
                                                pages
                                            )),
                                    ),
                            )
                            .when(!excerpt.is_empty(), |d| {
                                d.child(self.caption(excerpt).truncate())
                            }),
                    )
                    .child(icon(I::ChevronRight).size(px(15.)).text_color(c.dim));

                Some(
                    btn(cx, ("w-pdf", id_prefix), card_body, move |s, w, cx| {
                        if let Some(blk) = live_block.clone() {
                            s.chat.voice_open = false;
                            s.open_pdf(&blk, page, w, cx);
                        }
                    })
                    .w_full()
                    .h_auto()
                    .p(px(10.))
                    .rounded(px(13.))
                    .bg(c.wash)
                    .border_1()
                    .border_color(c.line)
                    .justify_start()
                    .into_any_element(),
                )
            }
            "calendar" => {
                let note_id = widget["noteId"].as_str()?.to_owned();
                let line = widget["line"].as_u64().unwrap_or(1) as usize;
                let date = widget["date"].as_str().unwrap_or("").to_owned();
                let text = widget["text"].as_str().unwrap_or("").to_owned();
                let note_title = widget["noteTitle"].as_str().unwrap_or("").to_owned();
                let color_hex = widget["bookColor"].as_str().unwrap_or("#d94b38");
                let dot_color =
                    u32::from_str_radix(color_hex.trim_start_matches('#'), 16).unwrap_or(0xd94b38);
                let hit = Hit {
                    id: note_id,
                    line,
                    text: text.clone(),
                    column: None,
                    length: None,
                    date: date.clone(),
                };
                let body = row()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .flex_none()
                            .bg(rgb(dot_color)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.5))
                                    .child(text),
                            )
                            .child(self.caption(format!("{date} · {note_title}")).truncate()),
                    )
                    .child(icon(I::ChevronRight).size(px(15.)).text_color(c.dim));

                Some(
                    btn(cx, ("w-cal", id_prefix), body, move |s, w, cx| {
                        s.chat.voice_open = false;
                        s.assistant = false;
                        s.jump(&hit, w, cx);
                    })
                    .w_full()
                    .h_auto()
                    .px_3()
                    .py(px(9.))
                    .rounded(px(12.))
                    .bg(c.wash)
                    .border_1()
                    .border_color(c.line)
                    .justify_start()
                    .into_any_element(),
                )
            }
            "audio" => {
                let note_id = widget["noteId"].as_str()?.to_owned();
                let media_id = widget["mediaId"].as_str()?.to_owned();
                let live_block = self
                    .note(&note_id)
                    .and_then(|n| n.media.iter().find(|m| m.id == media_id))
                    .cloned()?;
                let excerpt = widget["excerpt"].as_str().unwrap_or("").to_owned();
                Some(
                    col()
                        .w_full()
                        .rounded(px(13.))
                        .bg(c.wash)
                        .border_1()
                        .border_color(c.line)
                        .p(px(10.))
                        .gap_2()
                        .child(self.audio_controls_pub(&live_block, &note_id, cx))
                        .when(!excerpt.is_empty(), |d| {
                            d.child(self.caption(format!("„{excerpt}”")).truncate())
                        })
                        .into_any_element(),
                )
            }
            "note" | "sheet" => {
                let note_id = widget["noteId"].as_str()?.to_owned();
                let title = widget["title"].as_str().unwrap_or("Notatka").to_owned();
                let emoji = widget["emoji"].as_str().unwrap_or("").to_owned();
                let book_name = widget["bookName"].as_str().unwrap_or("").to_owned();
                let excerpt = widget["excerpt"].as_str().unwrap_or("").to_owned();
                let is_sheet = kind == "sheet";
                let media_id = widget["mediaId"].as_str().map(str::to_owned);
                let hit = Hit {
                    id: note_id.clone(),
                    line: 0,
                    text: title.clone(),
                    column: None,
                    length: None,
                    date: String::new(),
                };
                let body = row()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(if !emoji.is_empty() {
                        div().text_size(px(18.)).child(emoji).into_any_element()
                    } else {
                        icon(if is_sheet { I::Pencil } else { I::BookOpen })
                            .text_color(c.dim)
                            .into_any_element()
                    })
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(13.5))
                                    .child(title),
                            )
                            .child(
                                self.caption(if excerpt.is_empty() {
                                    book_name
                                } else if book_name.is_empty() {
                                    excerpt
                                } else {
                                    format!("{book_name} · {excerpt}")
                                })
                                .truncate(),
                            ),
                    )
                    .child(icon(I::ChevronRight).size(px(15.)).text_color(c.dim));

                Some(
                    btn(cx, ("w-note", id_prefix), body, move |s, w, cx| {
                        s.chat.voice_open = false;
                        s.assistant = false;
                        if is_sheet
                            && let Some(mid) = &media_id
                            && let Some(note) = s.note(&note_id).cloned()
                            && let Some(blk) = note.media.iter().find(|m| m.id == *mid).cloned()
                        {
                            s.edit(note, None, w, cx);
                            s.open_sheet(Some(blk), w, cx);
                        } else {
                            s.jump(&hit, w, cx);
                        }
                    })
                    .w_full()
                    .h_auto()
                    .px_3()
                    .py(px(9.))
                    .rounded(px(12.))
                    .bg(c.wash)
                    .border_1()
                    .border_color(c.line)
                    .justify_start()
                    .into_any_element(),
                )
            }
            _ => None,
        }
    }

    fn thinking_dots(&self, color: Rgba) -> Div {
        let phase = (self.chat.anim_frame as f32) * 0.28;
        let mut dots = row().gap(px(4.)).items_center();
        for i in 0..3 {
            let wave = ((phase - i as f32 * 0.85).sin() * 0.5 + 0.5).powf(1.4);
            let opacity = 0.25 + wave * 0.75;
            let sz = 4.5 + wave * 1.4;
            dots = dots.child(div().size(px(sz)).rounded_full().bg(color.opacity(opacity)));
        }
        dots
    }

    /// Minimalist Apple-style Sputnik 3D Voice Assistant Stage.
    fn sputnik_voice_stage(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let dark_mode = self.db.settings.theme == "dark";
        let time_secs = self.chat.anim_start.elapsed().as_secs_f32();

        // Determine active Sputnik phase & subtle status whisper
        let latest_assistant = self
            .chat
            .messages
            .iter()
            .rev()
            .find(|m| m.role == ChatRole::Assistant && m.voice_turn);
        let running_tool = latest_assistant
            .and_then(|m| m.tools.iter().rev().find(|t| t.running))
            .map(|t| t.label.clone());

        let (phase, status_text, download_pct): (SputnikPhase, String, Option<u8>) =
            if let RuntimeStatus::Downloading { progress, detail } = &self.chat.status {
                (SputnikPhase::Downloading, detail.clone(), Some(*progress))
            } else if let PiperState::Downloading { progress, detail } = &self.chat.piper_state {
                (SputnikPhase::Downloading, detail.clone(), Some(*progress))
            } else if let WhisperState::Downloading { progress, detail } = &self.chat.whisper_state
            {
                (SputnikPhase::Downloading, detail.clone(), Some(*progress))
            } else if self.player.voice_listening {
                (
                    SputnikPhase::Listening,
                    self.t("Słucham…", "Listening…").into(),
                    None,
                )
            } else if self.chat.voice_transcribing {
                (
                    SputnikPhase::Thinking,
                    self.t("Rozpoznaję mowę…", "Transcribing…").into(),
                    None,
                )
            } else if let Some(tool_lbl) = running_tool {
                (SputnikPhase::Thinking, tool_lbl, None)
            } else if self.chat.active_turn_id.is_some() {
                let lbl = match &self.chat.status {
                    RuntimeStatus::Loading { detail } => detail.clone(),
                    _ => self.t("Myśli…", "Thinking…").into(),
                };
                (SputnikPhase::Thinking, lbl, None)
            } else if self.chat.piper_state == PiperState::Synthesizing {
                (
                    SputnikPhase::Thinking,
                    self.t("Przygotowuję odpowiedź…", "Preparing voice…").into(),
                    None,
                )
            } else if self.player.voice_speaking {
                (
                    SputnikPhase::Speaking,
                    self.t("Mówi…", "Speaking…").into(),
                    None,
                )
            } else {
                (
                    SputnikPhase::Idle,
                    self.t("Dotknij Sputnika, aby porozmawiać", "Tap Sputnik to speak")
                        .into(),
                    None,
                )
            };

        let top_bar = row()
            .w_full()
            .px_6()
            .py_4()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(sputnik_icon(17., c.ink))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.5))
                            .child("Sputnik"),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(c.wash)
                            .text_size(px(11.5))
                            .text_color(c.dim)
                            .child(match &self.chat.status {
                                RuntimeStatus::Ready { detail } if detail.contains("MLX") => {
                                    "Piper · MLX GPU"
                                }
                                _ => "Piper · Gemma 3 1B",
                            }),
                    ),
            )
            .child(space())
            .child(
                btn(
                    cx,
                    "sputnik-mute",
                    if self.chat.voice_muted {
                        self.t("Dźwięk wyłączony", "Voice muted")
                    } else {
                        self.t("Dźwięk włączony", "Voice on")
                    },
                    |s, _, cx| {
                        s.chat.voice_muted = !s.chat.voice_muted;
                        if s.chat.voice_muted {
                            s.piper.stop();
                            s.sound(audio::Action::StopSpeech);
                        }
                        cx.notify();
                    },
                )
                .bg(c.wash)
                .text_color(c.dim)
                .text_size(px(12.5)),
            )
            .child(
                btn(cx, "sputnik-close", icon(I::X), |s, w, cx| {
                    s.close_sputnik_voice(w, cx)
                })
                .text_color(c.dim),
            );

        let hero = div()
            .id("sputnik-hero-tap")
            .w(px(360.))
            .h(px(236.))
            .cursor_pointer()
            .active(|b| b.opacity(0.95))
            .on_click(cx.listener(|s, _, _, cx| {
                cx.stop_propagation();
                s.last_input = Instant::now();
                s.handle_sputnik_tap(cx);
            }))
            .child(sputnik_3d_stage(
                time_secs,
                phase,
                self.player.voice_level,
                dark_mode,
                download_pct,
            ));

        let mut caption_col = col()
            .w_full()
            .max_w(px(580.))
            .items_center()
            .gap_3()
            .px_6()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.dim)
                    .child(status_text),
            );

        if !self.chat.voice_last_user.is_empty() {
            caption_col = caption_col.child(
                div()
                    .text_size(px(13.5))
                    .text_color(c.dim)
                    .text_center()
                    .child(format!("„{}”", self.chat.voice_last_user)),
            );
        }

        if let Some(err) = &self.chat.voice_error {
            caption_col = caption_col.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(10.))
                    .bg(c.peach)
                    .text_color(c.red)
                    .text_size(px(13.))
                    .child(err.clone()),
            );
        }

        if let Some(msg) = latest_assistant {
            if !msg.text.trim().is_empty() {
                caption_col = caption_col.child(
                    div()
                        .id("sputnik-reply-scroll")
                        .w_full()
                        .max_h(px(140.))
                        .overflow_y_scroll()
                        .text_size(px(17.))
                        .line_height(px(26.))
                        .text_center()
                        .font_weight(FontWeight::MEDIUM)
                        .child(msg.text.clone()),
                );
            }
            if !msg.widgets.is_empty() {
                let mut w_col = col().w_full().gap_2().mt_1();
                for (i, w_val) in msg.widgets.iter().take(3).enumerate() {
                    if let Some(el) = self.render_widget(w_val, 9000 + i, cx) {
                        w_col = w_col.child(el);
                    }
                }
                caption_col = caption_col.child(w_col);
            }
        }

        let action_label = if self.player.voice_listening {
            self.t("Wyślij", "Send")
        } else if self.player.voice_speaking
            || self.chat.active_turn_id.is_some()
            || self.chat.voice_transcribing
        {
            self.t("Przerwij i mów", "Interrupt & speak")
        } else {
            self.t("Mów", "Speak")
        };

        let bottom_controls = row()
            .w_full()
            .justify_center()
            .gap_3()
            .pb_8()
            .pt_4()
            .child(
                self.strong(btn(cx, "sputnik-action", action_label, |s, _, cx| {
                    s.handle_sputnik_tap(cx)
                }))
                .rounded_full()
                .h(px(40.))
                .px_6(),
            )
            .child(
                btn(
                    cx,
                    "sputnik-back-chat",
                    self.t("Czat tekstowy", "Text chat"),
                    |s, w, cx| s.close_sputnik_voice(w, cx),
                )
                .rounded_full()
                .h(px(40.))
                .px_4()
                .bg(c.wash)
                .text_color(c.dim),
            );

        col()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(c.paper)
            .items_center()
            .justify_between()
            .child(top_bar)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(hero)
                    .child(caption_col),
            )
            .child(bottom_controls)
    }

    pub fn assistant_view(&self, cx: &Cx) -> Div {
        if self.chat.voice_open {
            return self.sputnik_voice_stage(cx);
        }
        let c = self.colors();
        let active_book = self.active().map(|b| b.name.clone());

        // Minimal sub-header: scope toggle + subtle status whisper + new conversation
        let mut sub_bar = row()
            .w_full()
            .max_w(px(760.))
            .px_6()
            .py_2()
            .gap_2()
            .child(self.chip(
                cx,
                self.t("Wszystkie notatki", "All notes"),
                !self.chat.scope_book,
                |s, _, cx| {
                    s.chat.scope_book = false;
                    cx.notify();
                },
            ));
        if let Some(book_name) = active_book {
            sub_bar = sub_bar.child(
                btn(cx, "ai-scope-book", book_name, |s, _, cx| {
                    s.chat.scope_book = true;
                    cx.notify();
                })
                .text_size(px(13.))
                .rounded(px(9.))
                .bg(if self.chat.scope_book {
                    c.peach
                } else {
                    c.wash
                })
                .when(self.chat.scope_book, |b| {
                    b.text_color(c.red).font_weight(FontWeight::SEMIBOLD)
                })
                .max_w(px(180.))
                .overflow_hidden(),
            );
        }
        sub_bar = sub_bar.child(space());

        // Show status whisper only during download / loading / error (clean silence when ready!)
        match &self.chat.status {
            RuntimeStatus::Downloading { detail, .. } | RuntimeStatus::Loading { detail } => {
                sub_bar = sub_bar.child(
                    row()
                        .gap_2()
                        .child(self.thinking_dots(c.dim))
                        .child(self.caption(detail.clone())),
                );
            }
            RuntimeStatus::Error(err) => {
                sub_bar = sub_bar.child(
                    div()
                        .max_w(px(260.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(c.red)
                        .child(err.clone()),
                );
            }
            _ => {}
        }

        if !self.chat.messages.is_empty() && self.chat.active_turn_id.is_none() {
            sub_bar = sub_bar.child(
                btn(
                    cx,
                    "ai-clear",
                    label(I::RotateCcw, self.t("Nowa rozmowa", "New chat")),
                    |s, _, cx| {
                        s.chat.clear();
                        cx.notify();
                    },
                )
                .text_size(px(12.5))
                .text_color(c.dim),
            );
        }

        // Main conversation scroll body or serene Apple empty state
        let body: AnyElement = if self.chat.messages.is_empty() {
            let has_pdf = self
                .db
                .notes
                .iter()
                .any(|n| n.media.iter().any(|m| m.kind == "pdf"));
            let has_album = self
                .db
                .notes
                .iter()
                .any(|n| n.media.iter().any(|m| m.kind == "album"));

            let mut prompts: Vec<&'static str> = vec![
                self.t(
                    "Czy mam coś umówione na czwartek?",
                    "Do I have anything planned for Thursday?",
                ),
                self.t(
                    "Co ostatnio zapisałem w notatkach?",
                    "What did I write in my recent notes?",
                ),
            ];
            if has_album {
                prompts.push(self.t("Pokaż moje ostatnie zdjęcia", "Show my recent photos"));
            } else if has_pdf {
                prompts.push(self.t("Podsumuj moje dokumenty PDF", "Summarize my PDF documents"));
            } else {
                prompts.push(self.t(
                    "Jakie zadania mam jeszcze do zrobienia?",
                    "Which tasks do I still need to finish?",
                ));
            }

            let mut chips = row().flex_wrap().justify_center().gap_2().max_w(px(580.));
            for (idx, p) in prompts.into_iter().enumerate() {
                chips = chips.child(
                    btn(cx, ("ai-suggest", idx), p, move |s, w, cx| {
                        s.send_chat_prompt(p.to_owned(), false, w, cx);
                    })
                    .h_auto()
                    .py(px(8.))
                    .px(px(13.))
                    .rounded_full()
                    .bg(c.wash)
                    .border_1()
                    .border_color(c.line)
                    .text_size(px(13.)),
                );
            }

            col()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .gap_4()
                .px_6()
                .pb_10()
                .child(
                    div()
                        .size(px(48.))
                        .rounded_full()
                        .bg(c.wash)
                        .border_1()
                        .border_color(c.line)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(I::Sparkles).size(px(21.)).text_color(c.ink)),
                )
                .child(
                    col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(22.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.t("Asystent Notatnika", "Notatnik Assistant")),
                        )
                        .child(
                            self.caption(self.t(
                                "Przeszukuje notatki, kalendarz, dokumenty PDF i głosówki — w pełni lokalnie.",
                                "Searches notes, calendar, PDFs and voice notes — completely on device.",
                            )),
                        ),
                )
                .child(chips)
                .child(
                    btn(
                        cx,
                        "ai-open-sputnik-empty",
                        row()
                            .gap_2()
                            .child(sputnik_icon(16., c.ink))
                            .child(self.t("Porozmawiaj ze Sputnikiem", "Talk to Sputnik")),
                        |s, w, cx| s.open_sputnik_voice(w, cx),
                    )
                    .mt_2()
                    .rounded_full()
                    .px_4()
                    .h(px(36.))
                    .bg(c.paper)
                    .border_1()
                    .border_color(c.line)
                    .text_size(px(13.)),
                )
                .into_any_element()
        } else {
            let mut list = col().w_full().max_w(px(740.)).gap_5().px_6().py_4();
            for (msg_idx, msg) in self.chat.messages.iter().enumerate() {
                match msg.role {
                    ChatRole::User => {
                        list = list.child(
                            row().w_full().justify_end().child(
                                div()
                                    .max_w(relative(0.76))
                                    .rounded(px(16.))
                                    .bg(c.wash)
                                    .px_4()
                                    .py(px(10.))
                                    .text_size(px(14.5))
                                    .line_height(px(22.))
                                    .child(msg.text.clone()),
                            ),
                        );
                    }
                    ChatRole::Assistant => {
                        let msg_id = msg.id;
                        let mut assistant_col = col().w_full().gap(px(8.));

                        // 1. Collapsible Thinking indicator
                        let thinking_active = msg.streaming
                            && msg.text.is_empty()
                            && msg.tools.iter().all(|t| !t.running);
                        if thinking_active {
                            assistant_col = assistant_col.child(
                                row()
                                    .gap_2()
                                    .child(self.thinking_dots(c.dim))
                                    .child(self.caption(self.t("Myśli…", "Thinking…"))),
                            );
                        } else if !msg.thinking.trim().is_empty() {
                            let secs = msg.thinking_ms.unwrap_or(800) as f32 / 1000.0;
                            let lbl = if self.db.settings.language == "en" {
                                format!("Thought for {secs:.1} s")
                            } else {
                                format!("Myślał {secs:.1} s")
                            };
                            assistant_col = assistant_col.child(
                                btn(
                                    cx,
                                    ("ai-think", msg_idx),
                                    row().gap_1().child(self.caption(lbl)).child(
                                        icon(if msg.thinking_expanded {
                                            I::ChevronDown
                                        } else {
                                            I::ChevronRight
                                        })
                                        .size(px(13.))
                                        .text_color(c.dim),
                                    ),
                                    move |s, _, cx| {
                                        if let Some(m) =
                                            s.chat.messages.iter_mut().find(|m| m.id == msg_id)
                                        {
                                            m.thinking_expanded = !m.thinking_expanded;
                                        }
                                        cx.notify();
                                    },
                                )
                                .h(px(24.))
                                .px_1()
                                .justify_start(),
                            );
                            if msg.thinking_expanded {
                                assistant_col = assistant_col.child(
                                    div()
                                        .pl_3()
                                        .py_1()
                                        .border_l_2()
                                        .border_color(c.line)
                                        .text_size(px(12.5))
                                        .line_height(px(19.))
                                        .text_color(c.dim)
                                        .child(msg.thinking.trim().to_owned()),
                                );
                            }
                        }

                        // 2. Minimalist Apple-style Tool Activity Pills
                        if !msg.tools.is_empty() {
                            let all_done = msg.tools.iter().all(|t| !t.running);
                            if all_done && msg.tools.len() > 1 && !msg.tools_expanded {
                                let count = msg.tools.len();
                                let summary = if self.db.settings.language == "en" {
                                    format!("Checked {count} sources")
                                } else {
                                    format!("Sprawdzono {count} źródła")
                                };
                                assistant_col = assistant_col.child(
                                    btn(
                                        cx,
                                        ("ai-tools-toggle", msg_idx),
                                        row()
                                            .gap_2()
                                            .child(icon(I::Check).size(px(12.)).text_color(c.dim))
                                            .child(self.caption(summary))
                                            .child(
                                                icon(I::ChevronRight)
                                                    .size(px(13.))
                                                    .text_color(c.dim),
                                            ),
                                        move |s, _, cx| {
                                            if let Some(m) =
                                                s.chat.messages.iter_mut().find(|m| m.id == msg_id)
                                            {
                                                m.tools_expanded = true;
                                            }
                                            cx.notify();
                                        },
                                    )
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded_full()
                                    .bg(c.wash)
                                    .border_1()
                                    .border_color(c.line)
                                    .justify_start(),
                                );
                            } else {
                                let mut pills = col().gap(px(5.)).items_start();
                                for tool in &msg.tools {
                                    let text = if tool.running {
                                        tool.label.clone()
                                    } else if !tool.summary.is_empty() {
                                        tool.summary.clone()
                                    } else {
                                        tool.label.clone()
                                    };
                                    let pill = row()
                                        .gap_2()
                                        .px(px(10.))
                                        .py(px(4.))
                                        .rounded_full()
                                        .bg(c.wash)
                                        .border_1()
                                        .border_color(c.line)
                                        .child(if tool.running {
                                            self.thinking_dots(c.ink).into_any_element()
                                        } else {
                                            icon(if tool.ok { I::Check } else { I::X })
                                                .size(px(12.))
                                                .text_color(if tool.ok { c.dim } else { c.red })
                                                .into_any_element()
                                        })
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(if tool.running {
                                                    c.ink
                                                } else {
                                                    c.dim
                                                })
                                                .child(text),
                                        );
                                    pills = pills.child(pill);
                                }
                                if all_done && msg.tools.len() > 1 {
                                    pills = pills.child(
                                        btn(
                                            cx,
                                            ("ai-tools-hide", msg_idx),
                                            self.caption(self.t("Zwiń", "Collapse")),
                                            move |s, _, cx| {
                                                if let Some(m) = s
                                                    .chat
                                                    .messages
                                                    .iter_mut()
                                                    .find(|m| m.id == msg_id)
                                                {
                                                    m.tools_expanded = false;
                                                }
                                                cx.notify();
                                            },
                                        )
                                        .h(px(22.))
                                        .px_1(),
                                    );
                                }
                                assistant_col = assistant_col.child(pills);
                            }
                        }

                        // 3. Rich Markdown response prose
                        if !msg.text.trim().is_empty() {
                            assistant_col = assistant_col.child(render_markdown(&msg.text, c));
                        }

                        // 4. Error notice if turn failed
                        if let Some(err) = &msg.error {
                            assistant_col = assistant_col.child(
                                div()
                                    .rounded(px(10.))
                                    .bg(c.peach)
                                    .px_3()
                                    .py_2()
                                    .text_size(px(13.))
                                    .text_color(c.red)
                                    .child(err.clone()),
                            );
                        }

                        // 5. Interactive Rich Widgets
                        if !msg.widgets.is_empty() {
                            let mut w_stack = col().w_full().gap_2().mt_1();
                            for (w_idx, w_val) in msg.widgets.iter().enumerate() {
                                if let Some(el) =
                                    self.render_widget(w_val, msg_idx * 100 + w_idx, cx)
                                {
                                    w_stack = w_stack.child(el);
                                }
                            }
                            assistant_col = assistant_col.child(w_stack);
                        }

                        list = list.child(assistant_col);
                    }
                }
            }
            div()
                .id("ai-chat-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&self.chat.scroll)
                .child(col().w_full().items_center().child(list))
                .into_any_element()
        };

        // Floating minimalist bottom composer with Sputnik Satellite button
        let download_pct = match &self.chat.status {
            RuntimeStatus::Downloading { progress, .. } => Some(*progress),
            _ => None,
        };
        let busy_gen = self.chat.active_turn_id.is_some();
        let composer_shell = col()
            .w_full()
            .max_w(px(740.))
            .rounded(px(18.))
            .bg(c.wash)
            .border_1()
            .border_color(c.line)
            .overflow_hidden()
            .when_some(download_pct, |box_el, pct| {
                box_el.child(
                    div().w_full().h(px(2.)).bg(c.line).child(
                        div()
                            .h_full()
                            .w(relative((f32::from(pct.clamp(3, 100))) / 100.0))
                            .bg(c.ink),
                    ),
                )
            })
            .child(
                row()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.chat.composer)
                                .appearance(false)
                                .px_1()
                                .py_1(),
                        ),
                    )
                    .child(
                        btn(
                            cx,
                            "ai-sputnik-btn",
                            sputnik_icon(18., c.ink),
                            |s, w, cx| s.open_sputnik_voice(w, cx),
                        )
                        .rounded_full()
                        .size(px(34.))
                        .px_0()
                        .bg(c.paper)
                        .border_1()
                        .border_color(c.line),
                    )
                    .child(if busy_gen {
                        self.strong(btn(
                            cx,
                            "ai-stop",
                            icon(I::Square).size(px(13.)),
                            |s, _, cx| s.stop_chat_generation(cx),
                        ))
                        .rounded_full()
                        .size(px(34.))
                        .px_0()
                    } else {
                        self.strong(btn(
                            cx,
                            "ai-send",
                            icon(I::ArrowUp).size(px(16.)),
                            |s, w, cx| {
                                let text = s.chat.composer.read(cx).value().to_string();
                                s.send_chat_prompt(text, false, w, cx);
                            },
                        ))
                        .rounded_full()
                        .size(px(34.))
                        .px_0()
                    }),
            );

        col()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .child(sub_bar)
            .child(body)
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .px_6()
                    .pb_5()
                    .pt_2()
                    .child(composer_shell),
            )
    }
}
