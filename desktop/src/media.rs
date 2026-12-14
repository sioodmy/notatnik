use super::*;
use audio::{Action, Event};
use std::sync::Arc;
use store::Attachment;

fn duration(secs: f32) -> String {
    transcript::format_duration(secs.max(0.0) as u32)
}

fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

fn styled_transcript_text(
    raw: &str,
    lang: &str,
    query: &str,
    active_match: Option<Range<usize>>,
    c: Colors,
) -> StyledText {
    use crate::rich_doc::{Run, parse_inline_runs};
    let runs = parse_inline_runs(raw);
    let mut plain = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for run in runs {
        let start = plain.len();
        match run {
            Run::Text { text, .. } => {
                plain.push_str(&text);
            }
            Run::Date(tag) => {
                plain.push_str(&tag.display_label(lang));
                highlights.push((
                    start..plain.len(),
                    HighlightStyle {
                        color: Some(c.red.into()),
                        background_color: Some(c.peach.into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
        }
    }
    if !query.trim().is_empty() {
        for (s, e) in notatnik_core::queries::find_text_matches(&plain, query) {
            let is_active = active_match
                .as_ref()
                .is_some_and(|a| a.start == s && a.end == e);
            highlights.push((
                s..e,
                HighlightStyle {
                    color: Some(if is_active {
                        rgb(0xffffff).into()
                    } else {
                        c.ink.into()
                    }),
                    background_color: Some(if is_active {
                        c.red.into()
                    } else {
                        c.peach.into()
                    }),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            ));
        }
    }
    StyledText::new(plain).with_highlights(highlights)
}

type PhotoKey = (std::sync::Arc<Image>, Option<bool>);

#[derive(Default)]
struct PhotoCache {
    thumbnails: std::collections::VecDeque<PhotoKey>,
    full: std::collections::VecDeque<PhotoKey>,
}
impl Global for PhotoCache {}

struct AlbumImage;
impl Asset for AlbumImage {
    type Source = PhotoKey;
    type Output = Result<std::sync::Arc<RenderImage>, ImageCacheError>;
    fn load(
        (source, thumbnail): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let image = match thumbnail {
                Some(cold) => store::thumbnail(&source, cold)
                    .ok_or_else(|| ImageCacheError::Asset("Invalid photo".into()))?,
                None => source,
            };
            Ok(image.to_image_data(renderer)?)
        }
    }
}

pub fn clear_image_cache(cx: &mut App) {
    let cache = std::mem::take(cx.default_global::<PhotoCache>());
    for key in cache.thumbnails.into_iter().chain(cache.full) {
        cx.remove_asset::<AlbumImage>(&key);
    }
}

fn photo(file: &Attachment, fit: ObjectFit) -> AnyElement {
    photo_preview(file, fit, None)
}

fn photo_preview(file: &Attachment, fit: ObjectFit, thumbnail: Option<bool>) -> AnyElement {
    if let Some(full) = file.image.as_ref() {
        let source = if thumbnail.is_some() {
            file.preview_image.as_ref().unwrap_or(full)
        } else {
            full
        };
        let key = (source.clone(), thumbnail);
        let source = ImageSource::from(move |window: &mut Window, cx: &mut App| {
            let cache = cx.default_global::<PhotoCache>();
            let (entries, limit) = if key.1.is_some() {
                (&mut cache.thumbnails, 128)
            } else {
                (&mut cache.full, 3)
            };
            if let Some(i) = entries
                .iter()
                .position(|(image, mode)| image.id == key.0.id && mode == &key.1)
            {
                entries.remove(i);
            }
            entries.push_back(key.clone());
            let expired = if entries.len() > limit {
                entries.pop_front()
            } else {
                None
            };
            if let Some(expired) = expired {
                cx.remove_asset::<AlbumImage>(&expired);
            }
            window.use_asset::<AlbumImage>(&key, cx)
        });
        img(source)
            .size_full()
            .object_fit(fit)
            .with_loading(|| {
                gpui_component::skeleton::Skeleton::new()
                    .size_full()
                    .into_any_element()
            })
            .with_fallback(|| icon(I::ImageOff).into_any_element())
            .into_any_element()
    } else {
        row()
            .items_center()
            .justify_center()
            .size_full()
            .child(icon(I::ImageOff))
            .child(file.mime.clone())
            .into_any_element()
    }
}

impl Notebook {
    pub fn sound(&self, action: Action) {
        let _ = self.audio.send((self.epoch, action));
    }

    fn touch_media(&mut self, id: &str, note_id: &str, cx: &mut Cx) {
        if note_id.is_empty() {
            return;
        }
        let now = Local::now().timestamp_millis();
        if let Some(note) = self.db.notes.iter_mut().find(|n| n.id == note_id) {
            note.last_media_use = now;
        }
        if let Some(d) = self.draft.as_mut().filter(|d| d.original.id == note_id) {
            d.original.last_media_use = now;
        }
        self.command(
            Effect::TouchMedia,
            json!({"op":"touchMedia","mediaId":id,"noteId":note_id}),
            cx,
        );
    }

    pub fn sound_event(&mut self, event: Event, w: &mut Window, cx: &mut Cx) {
        match event {
            Event::Status(status) => self.player = status,
            Event::Error(err) => {
                self.player = Default::default();
                self.mic_mode = MicUiMode::Idle;
                self.message = Some(format!(
                    "Audio: {err} · {}",
                    self.t(
                        "Sprawdź urządzenie lub wybierz plik audio.",
                        "Check your device or select an audio file."
                    )
                ));
            }
            Event::Clip {
                file,
                peaks,
                duration_secs,
            } => {
                self.player = Default::default();
                let now_ms = Local::now().timestamp_millis().max(0) as u64;
                let default_title = if duration_secs >= 900 {
                    self.t("Wykład", "Lecture")
                } else {
                    self.t("Głosówka", "Voice note")
                }
                .to_owned();
                if self.panel == Panel::Voice
                    && let Some(block) = self.media.as_mut()
                {
                    block.files = vec![file];
                    block.peaks = peaks;
                    block.duration_secs = Some(duration_secs);
                    block.recorded_at = Some(now_ms);
                    block.transcript = None;
                } else if let Some(d) = self.draft.as_mut()
                    && !d.read_only
                {
                    let id = uuid::Uuid::new_v4().simple().to_string();
                    let block = Media {
                        id: id.clone(),
                        title: default_title,
                        kind: "audio".into(),
                        peaks,
                        pages: None,
                        text: None,
                        transcript: None,
                        duration_secs: Some(duration_secs),
                        recorded_at: Some(now_ms),
                        audio_policy: None,
                        files: vec![file],
                    };
                    d.media.push(block);
                    d.media_changed = true;
                    let body = d.body.clone();
                    body.update(cx, |ed, cx| ed.insert_media(id, w, cx));
                    self.mic_mode = MicUiMode::Idle;
                }
            }
            Event::DictationPcm(pcm) => {
                self.player = Default::default();
                self.dictation_seq += 1;
                let id = self.dictation_seq;
                self.mic_mode = MicUiMode::TranscribingDictation(id);
                self.whisper.enqueue(whisper::WhisperRequest::Dictate {
                    id,
                    pcm,
                    language: self.db.settings.language.clone(),
                });
            }
        }
    }

    pub fn media_editor(&mut self, block: Option<Media>, album: bool, w: &mut Window, cx: &mut Cx) {
        let block = block.unwrap_or_else(|| Media {
            id: uuid::Uuid::new_v4().simple().to_string(),
            title: String::new(),
            kind: if album { "album" } else { "audio" }.into(),
            files: vec![],
            peaks: vec![],
            pages: None,
            text: None,
            transcript: None,
            duration_secs: None,
            recorded_at: None,
            audio_policy: None,
        });
        self.panel = if album { Panel::Album } else { Panel::Voice };
        self.form = input(&block.title, self.t("Nazwa", "Name"), false, w, cx);
        self.form.update(cx, |v, cx| v.focus(w, cx));
        self.media = Some(block);
    }

    pub fn commit_media(&mut self, remove: bool, w: &mut Window, cx: &mut Cx) {
        if self.player.recording {
            return;
        }
        let Some(mut block) = self.media.clone() else {
            return;
        };
        let album = block.kind == "album";
        if !remove && block.files.is_empty() {
            self.message = Some(
                self.t(
                    "Najpierw dodaj plik lub nagranie.",
                    "Add a file or recording first.",
                )
                .into(),
            );
            return;
        }
        block.title = self.form.read(cx).value().trim().to_owned();
        if block.title.is_empty() {
            block.title = if album {
                "Album"
            } else {
                self.t("Głosówka", "Voice note")
            }
            .into();
        }
        let Some(d) = self.draft.as_mut() else { return };
        let id = block.id.clone();
        if remove {
            d.media.retain(|m| m.id != id);
        } else if let Some(existing) = d.media.iter_mut().find(|m| m.id == id) {
            *existing = block;
        } else {
            d.media.push(block);
        }
        d.media_changed = true;
        let body = d.body.clone();
        self.dismiss(w, cx);
        if remove {
            body.update(cx, |ed, cx| ed.remove_media(&id, w, cx));
        } else {
            body.update(cx, |ed, cx| ed.insert_media(id, w, cx));
        }
    }

    pub fn step_photo(&mut self, forward: bool) {
        let len = self.media.as_ref().map_or(0, |m| m.files.len());
        if len > 0 {
            self.photo = if forward {
                (self.photo + 1) % len
            } else {
                (self.photo + len - 1) % len
            };
            self.zoom = false;
        }
    }

    pub fn gallery(&self, w: &Window, cx: &Cx) -> Div {
        let Some(block) = &self.media else {
            return col();
        };
        let Some(current) = block.files.get(self.photo) else {
            return col();
        };
        let height = w.viewport_size().height - px(165.);
        let width = w.viewport_size().width - px(140.);
        let scale = if self.zoom { 2. } else { 1. };
        let frame = div()
            .id("zoom-area")
            .w(width)
            .h(height)
            .overflow_scroll()
            .child(
                div()
                    .w(width * scale)
                    .h(height * scale)
                    .child(photo(current, ObjectFit::Contain)),
            );
        let mut thumbs = row()
            .id("thumbs")
            .gap_2()
            .overflow_x_scroll()
            .max_w_full()
            .py_2();
        for (i, file) in block.files.iter().enumerate() {
            thumbs = thumbs.child(
                btn(
                    cx,
                    ("thumb", i),
                    photo_preview(file, ObjectFit::Cover, Some(false)),
                    move |s, _, _| {
                        s.photo = i;
                        s.zoom = false;
                    },
                )
                .size(px(54.))
                .px_0()
                .overflow_hidden()
                .border_2()
                .border_color(if i == self.photo {
                    rgb(0xff8068)
                } else {
                    rgb(0x333337)
                }),
            );
        }
        col()
            .size_full()
            .items_center()
            .justify_between()
            .bg(rgb(0x151517))
            .text_color(rgb(0xffffff))
            .p_4()
            .child(
                row()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(block.title.clone()),
                    )
                    .child(format!("{} / {}", self.photo + 1, block.files.len()))
                    .child(btn(
                        cx,
                        "zoom",
                        icon(if self.zoom { I::ZoomOut } else { I::ZoomIn }),
                        |s, _, _| s.zoom = !s.zoom,
                    ))
                    .child(btn(cx, "close", icon(I::X), |s, w, cx| s.dismiss(w, cx))),
            )
            .child(
                row()
                    .gap_2()
                    .child(btn(cx, "prev", icon(I::ChevronLeft), |s, _, _| {
                        s.step_photo(false)
                    }))
                    .child(frame)
                    .child(btn(cx, "next", icon(I::ChevronRight), |s, _, _| {
                        s.step_photo(true)
                    })),
            )
            .child(thumbs)
    }

    fn ensure_transcript_search(
        &mut self,
        key: (String, String),
        w: &mut Window,
        cx: &mut Cx,
    ) -> Field {
        if let Some(existing) = self.transcript_search_inputs.get(&key) {
            return existing.clone();
        }
        let hint = self.t("Szukaj / grep (re:…)", "Search / grep (re:…)");
        let field = input("", hint, false, w, cx);
        let k_sub = key.clone();
        cx.subscribe_in(&field, w, move |s, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                s.transcript_match_cursor.insert(k_sub.clone(), 0);
                s.invalidate_note(&k_sub.0);
                cx.notify();
            }
        })
        .detach();
        self.transcript_search_inputs.insert(key, field.clone());
        field
    }

    fn convert_audio_block(&mut self, note_id: &str, media_id: &str, cx: &mut Cx) {
        if let Some(d) = self
            .draft
            .as_mut()
            .filter(|d| !d.read_only && (d.original.id == note_id || note_id.is_empty()))
            && let Some(m) = d
                .media
                .iter_mut()
                .find(|m| m.id == media_id && m.kind == "audio")
            && m.transcript
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty())
        {
            m.kind = "transcript".into();
            m.files.clear();
            m.peaks.clear();
            m.audio_policy = None;
            d.media_changed = true;
        }
        if !note_id.is_empty()
            && self
                .note(note_id)
                .is_some_and(|n| self.writable(&n.book_id))
        {
            self.command(
                Effect::AudioAction,
                json!({
                    "op": "convertAudioToText",
                    "noteId": note_id,
                    "mediaId": media_id,
                }),
                cx,
            );
        }
        self.invalidate_note(note_id);
        cx.notify();
    }

    fn set_audio_block_policy(
        &mut self,
        note_id: &str,
        media_id: &str,
        policy: Option<&str>,
        cx: &mut Cx,
    ) {
        let owned = policy.map(str::to_owned);
        if let Some(d) = self
            .draft
            .as_mut()
            .filter(|d| !d.read_only && (d.original.id == note_id || note_id.is_empty()))
            && let Some(m) = d
                .media
                .iter_mut()
                .find(|m| m.id == media_id && m.kind == "audio")
        {
            m.audio_policy = owned.clone();
            d.media_changed = true;
        }
        if !note_id.is_empty()
            && self
                .note(note_id)
                .is_some_and(|n| self.writable(&n.book_id))
        {
            self.command(
                Effect::AudioAction,
                json!({
                    "op": "setAudioPolicy",
                    "noteId": note_id,
                    "mediaId": media_id,
                    "policy": owned,
                }),
                cx,
            );
        }
        self.invalidate_note(note_id);
        cx.notify();
    }

    fn transcript_drawer(
        &self,
        block: &Media,
        note: &Note,
        transcript_text: &str,
        is_audio: bool,
        writable: bool,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let lang = &self.db.settings.language;
        let key = (note.id.clone(), block.id.clone());
        let segments = transcript::parse_segments(transcript_text);
        let search_field = self.transcript_search_inputs.get(&key);
        let query = search_field
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        let search_visible = self.transcript_search_open.contains(&key) || !query.is_empty();
        let grep_only = self.transcript_grep_only.contains(&key);

        // Compute grep hits against rendered text (including formatted Date Pills!)
        let mut rendered_matches: Vec<(usize, Range<usize>)> = Vec::new();
        if !query.trim().is_empty() {
            for (seg_idx, seg) in segments.iter().enumerate() {
                let plain = crate::rich_doc::plain_snippet(&seg.text, lang, false);
                for (s, e) in notatnik_core::queries::find_text_matches(&plain, &query) {
                    rendered_matches.push((seg_idx, s..e));
                }
            }
        }
        let match_total = rendered_matches.len();
        let active_idx = self
            .transcript_match_cursor
            .get(&key)
            .copied()
            .unwrap_or(0)
            .min(match_total.saturating_sub(1));
        let active_hit = rendered_matches.get(active_idx).cloned();

        let mut drawer = col()
            .w_full()
            .pt_2()
            .gap_2()
            .border_t_1()
            .border_color(c.line);

        // Sticky grep toolbar
        if search_visible && let Some(field) = search_field {
            let k_prev = key.clone();
            let k_next = key.clone();
            let k_filter = key.clone();
            let k_clear = key.clone();
            let count_text = if query.trim().is_empty() {
                String::new()
            } else if match_total == 0 {
                self.t("0 wyników", "0 matches").into()
            } else {
                format!("{} / {}", active_idx + 1, match_total)
            };
            let mut grep_bar = row()
                .w_full()
                .gap(px(4.))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(9.))
                .bg(c.paper)
                .border_1()
                .border_color(c.line)
                .child(icon(I::Search).size(px(14.)).text_color(c.dim))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(field)
                            .appearance(false)
                            .h(px(24.))
                            .text_size(px(13.)),
                    ),
                );
            if !count_text.is_empty() {
                grep_bar = grep_bar.child(self.caption(count_text).text_size(px(11.5)).px(px(4.)));
            }
            if match_total > 1 {
                grep_bar = grep_bar
                    .child(
                        tip_btn(
                            cx,
                            format!("tr-prev-{}", block.id),
                            icon(I::ChevronUp).size(px(14.)),
                            self.t("Poprzedni wynik", "Previous match"),
                            move |s, _, cx| {
                                let cur =
                                    s.transcript_match_cursor.get(&k_prev).copied().unwrap_or(0);
                                let next = if cur == 0 { match_total - 1 } else { cur - 1 };
                                s.transcript_match_cursor.insert(k_prev.clone(), next);
                                s.invalidate_note(&k_prev.0);
                                cx.notify();
                            },
                        )
                        .size(px(24.))
                        .px_0()
                        .rounded_md()
                        .text_color(c.dim),
                    )
                    .child(
                        tip_btn(
                            cx,
                            format!("tr-next-{}", block.id),
                            icon(I::ChevronDown).size(px(14.)),
                            self.t("Następny wynik", "Next match"),
                            move |s, _, cx| {
                                let cur =
                                    s.transcript_match_cursor.get(&k_next).copied().unwrap_or(0);
                                let next = (cur + 1) % match_total;
                                s.transcript_match_cursor.insert(k_next.clone(), next);
                                s.invalidate_note(&k_next.0);
                                cx.notify();
                            },
                        )
                        .size(px(24.))
                        .px_0()
                        .rounded_md()
                        .text_color(c.dim),
                    );
            }
            grep_bar = grep_bar
                .child(
                    tip_btn(
                        cx,
                        format!("tr-grep-{}", block.id),
                        icon(I::ListFilter).size(px(14.)),
                        self.t(
                            "Tryb grep: pokaż tylko pasujące fragmenty",
                            "Grep filter: show matching segments only",
                        ),
                        move |s, _, cx| {
                            if !s.transcript_grep_only.remove(&k_filter) {
                                s.transcript_grep_only.insert(k_filter.clone());
                            }
                            s.invalidate_note(&k_filter.0);
                            cx.notify();
                        },
                    )
                    .size(px(24.))
                    .px_0()
                    .rounded_md()
                    .when(grep_only, |b| b.bg(c.peach).text_color(c.red))
                    .when(!grep_only, |b| b.text_color(c.dim)),
                )
                .child(
                    tip_btn(
                        cx,
                        format!("tr-clear-{}", block.id),
                        icon(I::X).size(px(14.)),
                        self.t("Zamknij szukanie", "Close search"),
                        move |s, w, cx| {
                            if let Some(f) = s.transcript_search_inputs.get(&k_clear).cloned() {
                                f.update(cx, |inp, cx| inp.set_value("", w, cx));
                            }
                            s.transcript_search_open.remove(&k_clear);
                            s.transcript_grep_only.remove(&k_clear);
                            s.invalidate_note(&k_clear.0);
                            cx.notify();
                        },
                    )
                    .size(px(24.))
                    .px_0()
                    .rounded_md()
                    .text_color(c.dim),
                );
            drawer = drawer.child(grep_bar);
        }

        // Scrollable transcript segments
        let mut body = col()
            .id(format!("tr-scroll-{}", block.id))
            .w_full()
            .max_h(px(260.))
            .overflow_y_scroll()
            .gap(px(6.));
        let mut shown_segments = 0usize;
        let player_id = format!("{}/{}", note.id, block.id);
        let audio_file = block.files.first().cloned();
        let active_player = self.player.id == player_id;

        for (seg_idx, seg) in segments.iter().enumerate() {
            let seg_has_match = rendered_matches.iter().any(|(i, _)| *i == seg_idx);
            if grep_only && !query.trim().is_empty() && !seg_has_match {
                continue;
            }
            shown_segments += 1;
            let active_range = active_hit
                .as_ref()
                .filter(|(i, _)| *i == seg_idx)
                .map(|(_, r)| r.clone());
            let styled = styled_transcript_text(&seg.text, lang, &query, active_range, c);

            let mut seg_row = row().w_full().items_start().gap_2();
            if let (Some(secs), Some(label_text)) = (seg.time_secs, seg.time_label.as_ref()) {
                if is_audio && let Some(file) = audio_file.clone() {
                    let pid = player_id.clone();
                    let note_id_seek = note.id.clone();
                    let block_id_seek = block.id.clone();
                    seg_row = seg_row.child(
                        tip_btn(
                            cx,
                            format!("seek-seg-{}-{seg_idx}", block.id),
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label_text.clone()),
                            self.t("Przejdź do tego momentu nagrania", "Jump to this timestamp"),
                            move |s, _, cx| {
                                s.touch_media(&block_id_seek, &note_id_seek, cx);
                                if active_player {
                                    s.sound(Action::SeekSeconds(secs));
                                } else {
                                    s.sound(Action::PlayAt(pid.clone(), file.clone(), secs));
                                }
                            },
                        )
                        .h(px(20.))
                        .px(px(6.))
                        .mt(px(1.))
                        .rounded(px(6.))
                        .bg(c.paper)
                        .text_color(c.red),
                    );
                } else {
                    seg_row = seg_row.child(
                        div()
                            .flex_none()
                            .h(px(20.))
                            .px(px(6.))
                            .mt(px(1.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(c.paper)
                            .text_size(px(11.))
                            .text_color(c.dim)
                            .child(label_text.clone()),
                    );
                }
            }
            seg_row = seg_row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .text_color(c.ink)
                    .child(styled),
            );
            body = body.child(seg_row);
        }
        if shown_segments == 0 && !query.trim().is_empty() {
            body = body.child(
                self.caption(self.t("Brak pasujących fragmentów.", "No matching segments."))
                    .py_2(),
            );
        }
        drawer = drawer.child(body);

        // Footer actions: Search toggle (if hidden), Copy, Retention policy / Convert to text block
        let k_search = key.clone();
        let k_copy = key.clone();
        let copy_payload = transcript_text.to_owned();
        let just_copied = self
            .copied_transcript
            .as_ref()
            .is_some_and(|(nid, mid, at)| {
                nid == &note.id && mid == &block.id && at.elapsed().as_secs() < 2
            });

        let mut footer = row().w_full().gap(px(6.)).flex_wrap().pt_1();
        if !search_visible {
            footer = footer.child(
                tip_btn(
                    cx,
                    format!("tr-open-grep-{}", block.id),
                    row()
                        .gap(px(4.))
                        .child(icon(I::Search).size(px(13.)))
                        .child(div().text_size(px(12.)).child(self.t("Szukaj", "Grep"))),
                    self.t(
                        "Szukaj lub grepuj w transkrypcji",
                        "Search or grep transcript",
                    ),
                    move |s, w, cx| {
                        s.transcript_search_open.insert(k_search.clone());
                        let f = s.ensure_transcript_search(k_search.clone(), w, cx);
                        f.update(cx, |inp, cx| inp.focus(w, cx));
                        s.invalidate_note(&k_search.0);
                        cx.notify();
                    },
                )
                .h(px(26.))
                .px(px(8.))
                .rounded_md()
                .bg(c.paper)
                .text_color(c.dim),
            );
        }
        footer = footer.child(
            tip_btn(
                cx,
                format!("tr-copy-{}", block.id),
                icon(if just_copied { I::Check } else { I::Copy }).size(px(13.)),
                self.t("Kopiuj transkrypcję", "Copy transcript"),
                move |s, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_payload.clone()));
                    s.copied_transcript =
                        Some((k_copy.0.clone(), k_copy.1.clone(), Instant::now()));
                    cx.notify();
                },
            )
            .size(px(26.))
            .px_0()
            .rounded_md()
            .bg(c.paper)
            .text_color(if just_copied { c.red } else { c.dim }),
        );

        if is_audio && writable {
            let bytes = block.files.first().map_or(0, Attachment::byte_size);
            let note_id_conv = note.id.clone();
            let media_id_conv = block.id.clone();
            let note_id_pol = note.id.clone();
            let media_id_pol = block.id.clone();
            let current_pol = block.audio_policy.clone();
            let pol_label = match current_pol.as_deref() {
                Some("keep") => self.t("Audio: zachowaj", "Audio: keep"),
                Some("auto7") => self.t("Auto-tekst: 7d", "Auto-text: 7d"),
                Some("auto14") => self.t("Auto-tekst: 14d", "Auto-text: 14d"),
                Some("auto30") => self.t("Auto-tekst: 30d", "Auto-text: 30d"),
                Some("auto90") => self.t("Auto-tekst: 90d", "Auto-text: 90d"),
                _ => self.t("Auto-tekst: dom.", "Auto-text: default"),
            };
            footer = footer
                .child(space())
                .child(
                    tip_btn(
                        cx,
                        format!("tr-policy-{}", block.id),
                        row()
                            .gap(px(4.))
                            .child(icon(I::Clock).size(px(13.)))
                            .child(div().text_size(px(11.5)).child(pol_label)),
                        self.t(
                            "Kliknij, aby przełączyć regułę czyszczenia audio (domyślna / 30 dni / zachowaj / 7 dni)",
                            "Cycle audio auto-convert policy (default / 30d / keep / 7d)",
                        ),
                        move |s, _, cx| {
                            let next = match current_pol.as_deref() {
                                None => Some("auto30"),
                                Some("auto30") => Some("keep"),
                                Some("keep") => Some("auto7"),
                                _ => None,
                            };
                            s.set_audio_block_policy(&note_id_pol, &media_id_pol, next, cx);
                        },
                    )
                    .h(px(26.))
                    .px(px(8.))
                    .rounded_md()
                    .bg(c.paper)
                    .text_color(c.dim),
                )
                .child(
                    tip_btn(
                        cx,
                        format!("tr-to-text-{}", block.id),
                        row()
                            .gap(px(4.))
                            .child(icon(I::FileText).size(px(13.)).text_color(c.red))
                            .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).child(
                                format!(
                                    "{} (−{})",
                                    self.t("Blok tekstu", "Text block"),
                                    format_bytes(bytes)
                                ),
                            )),
                        self.t(
                            "Zamień głosówkę na zwijany blok tekstu (usuwa plik audio i zwalnia miejsce)",
                            "Convert voice note to collapsible text block (frees audio storage)",
                        ),
                        move |s, _, cx| {
                            s.convert_audio_block(&note_id_conv, &media_id_conv, cx);
                        },
                    )
                    .h(px(26.))
                    .px(px(8.))
                    .rounded_md()
                    .bg(c.peach)
                    .text_color(c.ink),
                );
        } else if !is_audio {
            let k_collapse = key.clone();
            footer = footer.child(space()).child(
                btn(
                    cx,
                    format!("tr-collapse-{}", block.id),
                    row()
                        .gap(px(3.))
                        .child(icon(I::ChevronUp).size(px(13.)))
                        .child(div().text_size(px(12.)).child(self.t("Zwiń", "Collapse"))),
                    move |s, _, cx| {
                        s.expanded_transcripts.remove(&k_collapse);
                        s.invalidate_note(&k_collapse.0);
                        cx.notify();
                    },
                )
                .h(px(26.))
                .px(px(8.))
                .rounded_md()
                .bg(c.paper)
                .text_color(c.dim),
            );
        }

        drawer.child(footer)
    }

    fn audio_controls(&self, block: &Media, note: &Note, cx: &Cx) -> Div {
        let note_id = note.id.clone();
        let Some(file) = block.files.first().cloned() else {
            return row();
        };
        let id = block.id.clone();
        let p = &self.player;
        let player_id = format!("{note_id}/{}", block.id);
        let active = player_id == p.id;
        let c = self.colors();
        let bytes = file.byte_size();
        let now_ms = Local::now().timestamp_millis().max(0) as u64;
        let cleanup_days = transcript::effective_cleanup_days(
            block.audio_policy.as_deref(),
            self.db.settings.audio_cleanup_days,
            self.db.settings.audio_cleanup_min_mb,
            bytes,
        );
        let mut meta_parts = Vec::new();
        if let Some(secs) = block.duration_secs {
            meta_parts.push(transcript::format_duration(secs));
        }
        meta_parts.push(format_bytes(bytes));
        if let Some(days) = cleanup_days {
            let rem =
                transcript::days_until_cleanup(block.recorded_at, note.modified, days, now_ms);
            meta_parts.push(if self.db.settings.language == "en" {
                format!("→ text in {rem}d")
            } else {
                format!("→ tekst za {rem}d")
            });
        }
        let meta_line = meta_parts.join(" · ");

        let mut controls = row().gap_2().flex_1().min_w_0().child(
            self.strong(btn(
                cx,
                format!("play-{}", block.id),
                icon(if active && !p.paused {
                    I::Pause
                } else {
                    I::Play
                }),
                move |s, _, cx| {
                    if !active || s.player.paused {
                        s.touch_media(&id, &note_id, cx);
                    }
                    s.sound(if active {
                        Action::Toggle
                    } else {
                        Action::Play(player_id.clone(), file.clone())
                    });
                },
            ))
            .rounded_full()
            .size(px(34.))
            .px_0(),
        );
        let mut waveform = row().h(px(28.)).gap(px(2.)).min_w_0().flex_1();
        let bars = 40usize;
        let progress = if active && p.duration > 0. {
            (p.position / p.duration).clamp(0., 1.) * bars as f32
        } else {
            0.
        };
        for i in 0..bars {
            let part = i as f32 / bars as f32;
            let fill = (progress - i as f32).clamp(0., 1.);
            let peak = if !block.peaks.is_empty() {
                f32::from(block.peaks[i * block.peaks.len() / bars]) / 255.
            } else if active {
                p.peaks.get(i).copied().unwrap_or(0.1)
            } else {
                0.
            };
            let bar = div()
                .relative()
                .overflow_hidden()
                .w_full()
                .h(px(4. + peak.min(1.) * 21.))
                .rounded_full()
                .bg(c.dim.opacity(0.35))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(fill))
                        .bg(c.red),
                );
            waveform = waveform.child(
                div()
                    .id(format!("seek-{}-{i}", block.id))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(bar)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        if active && s.player.duration > 0. {
                            s.sound(Action::Seek(part));
                            cx.notify();
                        }
                    })),
            );
        }
        controls = controls.child(
            col()
                .flex_1()
                .min_w_0()
                .child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.ink)
                                .truncate()
                                .child(block.title.clone()),
                        )
                        .child(self.caption(meta_line).text_size(px(11.5)).truncate()),
                )
                .child(waveform),
        );
        if active {
            controls = controls
                .child(self.caption(format!(
                    "{} / {}",
                    duration(p.position),
                    duration(p.duration)
                )))
                .child(
                    btn(
                        cx,
                        format!("speed-{}", block.id),
                        format!("{}×", p.speed),
                        |s, _, _| s.sound(Action::Speed),
                    )
                    .bg(c.paper),
                );
        }
        controls
    }

    pub fn media_card(&self, block: &Media, note: &Note, full: bool, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let album = block.kind == "album";
        let days = self.db.settings.sleep_days;
        let asleep = days > 0
            && note.modified > 0
            && Local::now()
                .timestamp_millis()
                .saturating_sub(note.modified.max(note.last_media_use))
                >= days * 86_400_000;
        let mut card = row()
            .id(format!("media-{}", block.id))
            .bg(c.wash)
            .rounded_lg()
            .w_full()
            .gap_3()
            .p_2()
            .flex_none()
            .when(asleep, |r| r.opacity(0.65).child(icon(I::Moon)));
        if block.kind == "sheet" {
            let source = block.clone();
            let note_id = note.id.clone();
            let pages = block.files.len().saturating_sub(1).max(1);
            let mut body = row().flex_1().min_w_0().gap_3();
            if let Some(file) = block.files.get(1) {
                body = body.child(
                    div()
                        .flex_none()
                        .w(px(52.))
                        .h(px(72.))
                        .rounded_md()
                        .overflow_hidden()
                        .bg(rgb(0xfffefa))
                        .border_1()
                        .border_color(c.line)
                        .shadow_sm()
                        .child(photo(file, ObjectFit::Cover)),
                );
            }
            let title = if block.title.is_empty() {
                self.t("Kartka", "Sheet").to_owned()
            } else {
                block.title.clone()
            };
            body = body.child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(self.caption(format!(
                        "{} · {} {}",
                        self.t("Kartka", "Sheet"),
                        pages,
                        if pages == 1 {
                            self.t("strona", "page")
                        } else {
                            self.t("str.", "pages")
                        }
                    ))),
            );
            let sheet_id_for_bounds = block.id.clone();
            let view_for_bounds = cx.weak_entity();
            let tracked_body = div()
                .flex_1()
                .min_w_0()
                .on_children_prepainted(move |bounds, w, _| {
                    if let Some(first) = bounds.first().copied() {
                        let id = sheet_id_for_bounds.clone();
                        let view = view_for_bounds.clone();
                        w.on_next_frame(move |_, cx| {
                            let _ = view.update(cx, |s, _| {
                                s.sheet_card_bounds.insert(id.clone(), first);
                            });
                        });
                    }
                })
                .child(body);
            card = card.child(
                btn(cx, "open-sheet", tracked_body, move |s, w, cx| {
                    if s.draft.is_none()
                        && let Some(note) = s.note(&note_id).cloned()
                    {
                        s.edit(note, None, w, cx);
                    }
                    s.open_sheet(Some(source.clone()), w, cx);
                })
                .flex_1()
                .min_w_0()
                .h_auto()
                .px_1()
                .py_1()
                .justify_start(),
            );
            if full && self.draft.as_ref().is_some_and(|d| !d.read_only) {
                let source = block.clone();
                card = card.child(
                    btn(cx, "remove-sheet", icon(I::Trash), move |s, w, cx| {
                        s.media = Some(source.clone());
                        s.commit_media(true, w, cx);
                    })
                    .text_color(c.dim),
                );
            }
            return card;
        }
        if block.kind == "pdf" {
            let source = block.clone();
            let pages = block.pages.unwrap_or(1).max(1);
            let bytes = block.files.first().map_or(0, Attachment::byte_size);
            let size_label = if bytes >= 1024 * 1024 {
                format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
            } else {
                format!("{} KB", (bytes / 1024).max(1))
            };
            let title = if block.title.is_empty() {
                self.t("Dokument PDF", "PDF document").to_owned()
            } else {
                block.title.clone()
            };
            let thumb: AnyElement =
                if let Some(img_arc) = block.files.first().and_then(|f| f.preview_image.clone()) {
                    div()
                        .flex_none()
                        .w(px(50.))
                        .h(px(66.))
                        .rounded_md()
                        .overflow_hidden()
                        .bg(rgb(0xffffff))
                        .border_1()
                        .border_color(c.line)
                        .shadow_sm()
                        .child(
                            img(ImageSource::Image(img_arc))
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .into_any_element()
                } else {
                    col()
                        .flex_none()
                        .w(px(50.))
                        .h(px(66.))
                        .rounded_md()
                        .bg(c.paper)
                        .border_1()
                        .border_color(c.line)
                        .items_center()
                        .justify_center()
                        .child(icon(I::FileText).size(px(20.)).text_color(c.red))
                        .into_any_element()
                };
            let body = row().flex_1().min_w_0().gap_3().child(thumb).child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(self.caption(format!(
                        "PDF · {} {} · {}",
                        pages,
                        if pages == 1 {
                            self.t("strona", "page")
                        } else {
                            self.t("str.", "pages")
                        },
                        size_label
                    ))),
            );
            card = card.child(
                btn(cx, "open-pdf", body, move |s, w, cx| {
                    s.open_pdf(&source, 1, w, cx);
                })
                .flex_1()
                .min_w_0()
                .h_auto()
                .px_1()
                .py_1()
                .justify_start(),
            );
            if full && self.draft.as_ref().is_some_and(|d| !d.read_only) {
                let source = block.clone();
                card = card.child(
                    btn(cx, "remove-pdf", icon(I::Trash), move |s, w, cx| {
                        s.media = Some(source.clone());
                        s.commit_media(true, w, cx);
                    })
                    .text_color(c.dim),
                );
            }
            return card;
        }
        if block.kind == "transcript" {
            let key = (note.id.clone(), block.id.clone());
            let open = self.expanded_transcripts.contains(&key);
            let text = block.transcript.as_deref().unwrap_or("");
            let words = transcript::word_count(text);
            let mut meta = Vec::new();
            if let Some(secs) = block.duration_secs {
                meta.push(transcript::format_duration(secs));
            }
            meta.push(if self.db.settings.language == "en" {
                format!("{words} words")
            } else {
                format!("{words} słów")
            });
            let k_toggle = key.clone();
            let k_search = key.clone();
            let k_more = key.clone();
            let title = if block.title.is_empty() {
                self.t("Transkrypcja", "Transcript").to_owned()
            } else {
                block.title.clone()
            };

            let mut header = row()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .size(px(30.))
                        .rounded(px(9.))
                        .bg(c.peach)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(I::FileText).size(px(15.)).text_color(c.red)),
                )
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
                        .child(self.caption(meta.join(" · ")).text_size(px(11.5))),
                )
                .child(
                    tip_btn(
                        cx,
                        format!("tb-grep-{}", block.id),
                        icon(I::Search).size(px(14.)),
                        self.t("Szukaj / grep w bloku", "Search / grep in block"),
                        move |s, w, cx| {
                            s.expanded_transcripts.insert(k_search.clone());
                            s.transcript_search_open.insert(k_search.clone());
                            let f = s.ensure_transcript_search(k_search.clone(), w, cx);
                            f.update(cx, |inp, cx| inp.focus(w, cx));
                            s.invalidate_note(&k_search.0);
                            cx.notify();
                        },
                    )
                    .size(px(28.))
                    .px_0()
                    .rounded_md()
                    .bg(c.paper)
                    .text_color(c.dim),
                )
                .child(
                    tip_btn(
                        cx,
                        format!("tb-toggle-{}", block.id),
                        icon(if open { I::ChevronUp } else { I::ChevronDown }).size(px(15.)),
                        if open {
                            self.t("Zwiń blok", "Collapse block")
                        } else {
                            self.t("Rozwiń blok", "Expand block")
                        },
                        move |s, _, cx| {
                            if !s.expanded_transcripts.remove(&k_toggle) {
                                s.expanded_transcripts.insert(k_toggle.clone());
                            }
                            s.invalidate_note(&k_toggle.0);
                            cx.notify();
                        },
                    )
                    .size(px(28.))
                    .px_0()
                    .rounded_md()
                    .bg(if open { c.peach } else { c.paper })
                    .text_color(if open { c.red } else { c.dim }),
                );
            if full && self.draft.as_ref().is_some_and(|d| !d.read_only) {
                let source = block.clone();
                header = header.child(
                    btn(
                        cx,
                        format!("remove-tb-{}", block.id),
                        icon(I::Trash),
                        move |s, w, cx| {
                            s.media = Some(source.clone());
                            s.commit_media(true, w, cx);
                        },
                    )
                    .size(px(28.))
                    .px_0()
                    .text_color(c.dim),
                );
            }

            let mut box_col = col().flex_1().min_w_0().gap_2().child(header);
            if open {
                box_col =
                    box_col.child(self.transcript_drawer(block, note, text, false, false, cx));
            } else {
                let raw_excerpt = transcript::preview_excerpt(text, 165);
                let clean_excerpt =
                    crate::rich_doc::plain_snippet(&raw_excerpt, &self.db.settings.language, false);
                box_col = box_col.child(
                    col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(18.5))
                                .text_color(c.dim)
                                .child(clean_excerpt),
                        )
                        .child(
                            btn(
                                cx,
                                format!("tb-more-{}", block.id),
                                row()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(self.t("Pokaż więcej", "Show more")),
                                    )
                                    .child(icon(I::ChevronDown).size(px(13.))),
                                move |s, _, cx| {
                                    s.expanded_transcripts.insert(k_more.clone());
                                    s.invalidate_note(&k_more.0);
                                    cx.notify();
                                },
                            )
                            .h(px(24.))
                            .px_0()
                            .justify_start()
                            .text_color(c.red),
                        ),
                );
            }
            return card.border_1().border_color(c.line).p_3().child(box_col);
        }
        if album {
            let mut strip = row().gap_1();
            for (i, file) in block
                .files
                .iter()
                .take(if full { 3 } else { 1 })
                .enumerate()
            {
                let block = block.clone();
                let note_id = note.id.clone();
                strip = strip.child(
                    btn(
                        cx,
                        ("open-photo", i),
                        photo_preview(file, ObjectFit::Cover, Some(asleep)),
                        move |s, w, cx| {
                            s.touch_media(&block.id, &note_id, cx);
                            s.media = Some(block.clone());
                            s.photo = i;
                            s.zoom = false;
                            s.panel = Panel::Gallery;
                            s.focus.focus(w, cx);
                        },
                    )
                    .w(px(if full { 98. } else { 76. }))
                    .h(px(if full { 76. } else { 58. }))
                    .px_0()
                    .overflow_hidden(),
                );
            }
            card = card.child(strip).child(
                col()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(block.title.clone()),
                    )
                    .child(self.caption(format!(
                        "{}: {}",
                        self.t("Zdjęcia", "Photos"),
                        block.files.len()
                    ))),
            );
        } else {
            let key = (note.id.clone(), block.id.clone());
            let open = self.expanded_transcripts.contains(&key);
            let busy = self.transcribing_media.contains(&key);
            let live_prog = self.transcript_progress.get(&key);
            let has_transcript = block
                .transcript
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty());
            let writable =
                self.writable(&note.book_id) && self.draft.as_ref().is_none_or(|d| !d.read_only);
            let toggle_note_id = note.id.clone();
            let toggle_block = block.clone();
            let bytes = block.files.first().map_or(0, Attachment::byte_size);
            let is_large = bytes >= 1_500_000 || block.duration_secs.unwrap_or(0) >= 180;

            let mut audio_col = col().flex_1().min_w_0().gap_2().child(
                row()
                    .w_full()
                    .gap_2()
                    .child(self.audio_controls(block, note, cx))
                    .child(
                        tip_btn(
                            cx,
                            format!("transcript-toggle-{}", block.id),
                            icon(I::Captions).size(px(15.)),
                            self.t("Transkrypcja i grep", "Transcript & grep"),
                            move |s, w, cx| {
                                let k = (toggle_note_id.clone(), toggle_block.id.clone());
                                if s.expanded_transcripts.contains(&k) {
                                    s.expanded_transcripts.remove(&k);
                                } else {
                                    s.expanded_transcripts.insert(k.clone());
                                    if toggle_block
                                        .transcript
                                        .as_deref()
                                        .is_some_and(|t| t.len() > 220)
                                    {
                                        s.transcript_search_open.insert(k.clone());
                                        s.ensure_transcript_search(k, w, cx);
                                    }
                                    if toggle_block
                                        .transcript
                                        .as_deref()
                                        .is_none_or(|t| t.trim().is_empty())
                                        && !toggle_note_id.is_empty()
                                    {
                                        s.request_urgent_transcription(
                                            &toggle_note_id,
                                            &toggle_block,
                                            cx,
                                        );
                                    }
                                }
                                s.invalidate_note(&toggle_note_id);
                                cx.notify();
                            },
                        )
                        .size(px(30.))
                        .px_0()
                        .rounded_md()
                        .bg(if open { c.peach } else { c.paper })
                        .text_color(if open || has_transcript { c.ink } else { c.dim }),
                    ),
            );
            if open {
                if let Some(t) = block.transcript.as_deref().filter(|s| !s.trim().is_empty()) {
                    audio_col =
                        audio_col.child(self.transcript_drawer(block, note, t, true, writable, cx));
                } else if busy {
                    let (pct_opt, partial) = match live_prog {
                        Some((p, part)) => (Some(*p), part.as_str()),
                        None => (None, ""),
                    };
                    let detail = match &self.whisper_state {
                        crate::whisper::WhisperState::Downloading { detail, .. } => detail.clone(),
                        crate::whisper::WhisperState::Transcribing { label, .. } => label.clone(),
                        _ => self
                            .t(
                                "Transkrybowanie głosówki (Whisper)…",
                                "Transcribing voice note (Whisper)…",
                            )
                            .into(),
                    };
                    let mut prog_box = col()
                        .w_full()
                        .pt_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(c.line)
                        .child(self.caption(detail));
                    if let Some(pct) = pct_opt {
                        prog_box = prog_box.child(
                            div()
                                .w_full()
                                .h(px(4.))
                                .rounded_full()
                                .bg(c.paper)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative((f32::from(pct) / 100.0).clamp(0.03, 1.0)))
                                        .bg(c.red),
                                ),
                        );
                    }
                    if !partial.is_empty() {
                        prog_box = prog_box.child(
                            div()
                                .id(format!("tr-partial-{}", block.id))
                                .max_h(px(140.))
                                .overflow_y_scroll()
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(c.ink.opacity(0.85))
                                .child(partial.to_owned()),
                        );
                    }
                    audio_col = audio_col.child(prog_box);
                } else {
                    audio_col = audio_col.child(
                        div()
                            .w_full()
                            .pt_2()
                            .border_t_1()
                            .border_color(c.line)
                            .text_size(px(12.5))
                            .text_color(c.dim)
                            .child(self.t(
                                "Zapisz notatkę, aby wykonać transkrypcję.",
                                "Save note to transcribe this recording.",
                            )),
                    );
                }
            }
            // Non-intrusive lecture storage decision strip when large recording is transcribed and policy unset
            if is_large && has_transcript && writable && block.audio_policy.is_none() {
                let n1 = note.id.clone();
                let m1 = block.id.clone();
                let n2 = note.id.clone();
                let m2 = block.id.clone();
                let n3 = note.id.clone();
                let m3 = block.id.clone();
                audio_col = audio_col.child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(px(6.))
                        .pt(px(6.))
                        .border_t_1()
                        .border_color(c.line)
                        .child(
                            self.caption(format!(
                                "{} ({})",
                                self.t("Długie nagranie", "Long recording"),
                                format_bytes(bytes)
                            ))
                            .text_size(px(11.5)),
                        )
                        .child(space())
                        .child(
                            btn(
                                cx,
                                format!("lec-30d-{}", block.id),
                                div()
                                    .text_size(px(11.5))
                                    .child(self.t("Auto-tekst 30d", "Auto-text 30d")),
                                move |s, _, cx| {
                                    s.set_audio_block_policy(&n1, &m1, Some("auto30"), cx)
                                },
                            )
                            .h(px(24.))
                            .px(px(7.))
                            .rounded_md()
                            .bg(c.paper)
                            .text_color(c.ink),
                        )
                        .child(
                            btn(
                                cx,
                                format!("lec-txt-{}", block.id),
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(self.t("Zamień na tekst", "Convert to text")),
                                move |s, _, cx| s.convert_audio_block(&n2, &m2, cx),
                            )
                            .h(px(24.))
                            .px(px(7.))
                            .rounded_md()
                            .bg(c.peach)
                            .text_color(c.red),
                        )
                        .child(
                            btn(
                                cx,
                                format!("lec-keep-{}", block.id),
                                div().text_size(px(11.5)).child(self.t("Zachowaj", "Keep")),
                                move |s, _, cx| {
                                    s.set_audio_block_policy(&n3, &m3, Some("keep"), cx)
                                },
                            )
                            .h(px(24.))
                            .px(px(7.))
                            .rounded_md()
                            .text_color(c.dim),
                        ),
                );
            }
            card = card.child(audio_col);
        }
        if full && self.draft.as_ref().is_some_and(|d| !d.read_only) {
            let block = block.clone();
            card = card.child(btn(cx, "edit-media", icon(I::Pencil), move |s, w, cx| {
                s.media_editor(Some(block.clone()), album, w, cx)
            }));
        }
        card
    }

    pub fn media_panel(&self, cx: &Cx) -> Div {
        let Some(block) = &self.media else {
            return col();
        };
        let album = block.kind == "album";
        let c = self.colors();
        let mut pane = col()
            .gap_3()
            .child(Input::new(&self.form))
            .child(self.caption(if album {
                "JPEG · PNG · GIF · WebP"
            } else {
                "WAV · MP3 · AAC · M4A · Ogg · WebM"
            }));
        if album {
            let mut photos = row().flex_wrap().gap_2();
            for (i, file) in block.files.iter().enumerate() {
                photos = photos.child(
                    div()
                        .relative()
                        .size(px(106.))
                        .rounded_md()
                        .overflow_hidden()
                        .child(photo(file, ObjectFit::Cover))
                        .child(
                            btn(cx, ("remove", i), icon(I::X), move |s, _, _| {
                                if let Some(block) = s.media.as_mut() {
                                    block.files.remove(i);
                                }
                            })
                            .absolute()
                            .right_1()
                            .top_1()
                            .size(px(26.))
                            .px_0()
                            .bg(c.paper),
                        ),
                );
            }
            pane = pane.child(
                div()
                    .id("album-grid")
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .child(photos),
            );
        } else if self.player.recording {
            pane = pane.child(
                row()
                    .gap_3()
                    .child(icon(I::Mic).text_color(c.red))
                    .child(duration(self.player.position))
                    .child(
                        btn(
                            cx,
                            "pause",
                            if self.player.paused {
                                self.t("Wznów", "Resume")
                            } else {
                                self.t("Pauza", "Pause")
                            },
                            |s, _, _| s.sound(Action::PauseRecording),
                        )
                        .bg(c.wash),
                    )
                    .child(self.strong(btn(cx, "stop", "Stop", |s, _, _| s.sound(Action::Finish)))),
            );
        } else {
            if !block.files.is_empty() {
                let placeholder = Note::default();
                let target_note = self
                    .draft
                    .as_ref()
                    .map_or(&placeholder, |draft| &draft.original);
                pane = pane.child(self.audio_controls(block, target_note, cx));
            }
            pane = pane.child(
                btn(
                    cx,
                    "record",
                    label(I::Mic, self.t("Nagraj", "Record")),
                    |s, _, _| s.sound(Action::Record),
                )
                .text_color(c.red),
            );
        }
        if !self.player.recording {
            pane = pane.child(
                btn(
                    cx,
                    "files",
                    label(
                        I::Plus,
                        if album {
                            self.t("Dodaj zdjęcia", "Add photos")
                        } else {
                            self.t("Wybierz plik audio", "Choose audio file")
                        },
                    ),
                    |s, w, cx| s.pick_file(Effect::Attach, w, cx),
                )
                .bg(c.wash)
                .on_drop(cx.listener(move |s, paths: &ExternalPaths, _, cx| {
                    let paths = paths
                        .paths()
                        .iter()
                        .take(if album { usize::MAX } else { 1 })
                        .cloned()
                        .collect();
                    s.send(
                        Effect::Attach,
                        Job::Attach(
                            paths,
                            if album {
                                store::AttachKind::Album
                            } else {
                                store::AttachKind::Audio
                            },
                        ),
                        cx,
                    );
                })),
            );
            let exists = self
                .draft
                .as_ref()
                .is_some_and(|d| d.media.iter().any(|m| m.id == block.id));
            pane = pane.child(
                row()
                    .gap_2()
                    .justify_end()
                    .when(exists, |r| {
                        r.child(
                            btn(
                                cx,
                                "remove-media",
                                self.t("Usuń blok", "Remove block"),
                                |s, w, cx| s.commit_media(true, w, cx),
                            )
                            .text_color(c.red),
                        )
                    })
                    .child(self.strong(btn(
                        cx,
                        "save-media",
                        if album {
                            self.t("Zapisz album", "Save album")
                        } else {
                            self.t("Wstaw", "Insert")
                        },
                        |s, w, cx| s.commit_media(false, w, cx),
                    ))),
            );
        }
        pane
    }

    pub fn receive_whisper_event(
        &mut self,
        event: whisper::WhisperEvent,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        match event {
            whisper::WhisperEvent::State(st) => {
                self.whisper_state = st;
            }
            whisper::WhisperEvent::NoteProgress {
                note_id,
                media_id,
                progress,
                partial_transcript,
            } => {
                self.transcript_progress
                    .insert((note_id.clone(), media_id), (progress, partial_transcript));
                self.invalidate_note(&note_id);
            }
            whisper::WhisperEvent::NoteTranscript {
                note_id,
                media_id,
                transcript,
                duration_secs,
            } => {
                let key = (note_id.clone(), media_id.clone());
                self.transcribing_media.remove(&key);
                self.transcript_progress.remove(&key);

                // Resolve spoken dates relative to recording timestamp (local timezone)
                let recorded_ms = self
                    .db
                    .notes
                    .iter()
                    .find(|n| n.id == note_id)
                    .and_then(|n| {
                        n.media
                            .iter()
                            .find(|m| m.id == media_id)
                            .and_then(|m| m.recorded_at)
                            .or(Some(n.modified.max(0) as u64))
                    });
                let anchor_naive = recorded_ms
                    .and_then(|ms| {
                        use chrono::TimeZone;
                        Local.timestamp_millis_opt(ms as i64).single()
                    })
                    .map_or_else(|| Local::now().date_naive(), |dt| dt.date_naive());
                let tagged = notatnik_core::dates_nlp::apply_date_tags(
                    transcript.trim(),
                    anchor_naive,
                    transcript.trim().len() > 500,
                );
                let anchor_str = anchor_naive.format("%Y-%m-%d").to_string();

                if let Some(note) = self.db.notes.iter_mut().find(|n| n.id == note_id)
                    && let Some(m) = note.media.iter_mut().find(|m| m.id == media_id)
                {
                    m.transcript = Some(Arc::from(tagged.as_str()));
                    if duration_secs > 0 && m.duration_secs.is_none() {
                        m.duration_secs = Some(duration_secs);
                    }
                }
                if let Some(d) = self.draft.as_mut().filter(|d| d.original.id == note_id)
                    && let Some(m) = d.media.iter_mut().find(|m| m.id == media_id)
                {
                    m.transcript = Some(Arc::from(tagged.as_str()));
                    if duration_secs > 0 && m.duration_secs.is_none() {
                        m.duration_secs = Some(duration_secs);
                    }
                }
                self.invalidate_note(&note_id);
                // Persist cleanly in core DB (non-blocking)
                self.command(
                    Effect::SetTranscript,
                    json!({
                        "op": "setTranscript",
                        "noteId": note_id,
                        "mediaId": media_id,
                        "transcript": tagged,
                        "durationSecs": if duration_secs > 0 { Some(duration_secs) } else { None },
                        "anchorDate": anchor_str,
                    }),
                    cx,
                );
            }
            whisper::WhisperEvent::NoteError {
                note_id,
                media_id,
                error,
            } => {
                let key = (note_id.clone(), media_id.clone());
                self.transcript_progress.remove(&key);
                let was_urgent = self.transcribing_media.remove(&key);
                if was_urgent && self.expanded_transcripts.contains(&(note_id, media_id)) {
                    self.message = Some(format!("Transkrypcja: {error}"));
                }
            }
            whisper::WhisperEvent::DictationResult { id, text } => {
                if self.mic_mode == MicUiMode::TranscribingDictation(id) {
                    self.mic_mode = MicUiMode::Idle;
                    let today = Local::now().date_naive();
                    let tagged = notatnik_core::dates_nlp::apply_date_tags(&text, today, false);
                    if tagged.trim().is_empty() {
                        self.message = Some(
                            self.t(
                                "Nie rozpoznano mowy. Spróbuj ponownie.",
                                "No speech detected. Try again.",
                            )
                            .into(),
                        );
                    } else if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
                        let body = d.body.clone();
                        body.update(cx, |ed, cx| ed.insert_dictated_text(&tagged, w, cx));
                    }
                }
            }
            whisper::WhisperEvent::DictationError { id, error } => {
                if self.mic_mode == MicUiMode::TranscribingDictation(id) {
                    self.mic_mode = MicUiMode::Idle;
                    self.message = Some(format!("{}: {error}", self.t("Dyktowanie", "Dictation")));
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
                self.whisper.enqueue(whisper::WhisperRequest::Note {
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
        self.whisper.enqueue(whisper::WhisperRequest::Note {
            note_id: note_id.to_owned(),
            media_id: block.id.clone(),
            audio_bytes,
            language: self.db.settings.language.clone(),
            urgent: true,
        });
        cx.notify();
    }
}
