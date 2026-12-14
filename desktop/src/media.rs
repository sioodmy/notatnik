use super::*;
use audio::{Action, Event};
use store::Attachment;

fn duration(secs: f32) -> String {
    let n = secs as u32;
    format!("{}:{:02}", n / 60, n % 60)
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

pub fn photo_preview_elem(
    file: &Attachment,
    fit: ObjectFit,
    thumbnail: Option<bool>,
) -> AnyElement {
    photo_preview(file, fit, thumbnail)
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

    pub fn touch_media_pub(&mut self, id: &str, note_id: &str, cx: &mut Cx) {
        self.touch_media(id, note_id, cx);
    }

    pub fn audio_controls_pub(&self, block: &Media, note_id: &str, cx: &Cx) -> Div {
        self.audio_controls(block, note_id, cx)
    }

    pub fn sound_event(&mut self, event: Event) {
        match event {
            Event::Status(status) => self.player = status,
            Event::Error(err) => {
                let was_voice = self.player.voice_listening || self.player.voice_speaking;
                self.player = Default::default();
                self.chat.voice_transcribing = false;
                if was_voice && self.chat.voice_open {
                    self.chat.voice_error = Some(err);
                } else {
                    self.message = Some(format!(
                        "Audio: {err} · {}",
                        self.t(
                            "Sprawdź urządzenie lub wybierz plik WAV.",
                            "Check your device or select a WAV file."
                        )
                    ));
                }
            }
            Event::VoicePcm(pcm) => {
                self.player.voice_listening = false;
                self.player.voice_level = 0.0;
                if self.chat.voice_open {
                    self.chat.voice_transcribing = true;
                    self.whisper
                        .enqueue(crate::whisper::WhisperRequest::Dictation {
                            pcm_16k_mono: pcm,
                            language: self.db.settings.language.clone(),
                        });
                }
            }
            Event::SpeechDone(_uid) => {
                self.player.voice_speaking = false;
                self.player.voice_level = 0.0;
            }
            Event::Clip(file, peaks) => {
                self.player = Default::default();
                if self.panel == Panel::Voice
                    && let Some(block) = self.media.as_mut()
                {
                    block.files = vec![file];
                    block.peaks = peaks;
                    block.transcript = None;
                }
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

    fn audio_controls(&self, block: &Media, note_id: &str, cx: &Cx) -> Div {
        let note_id = note_id.to_owned();
        let Some(file) = block.files.first().cloned() else {
            return row();
        };
        let id = block.id.clone();
        let p = &self.player;
        let player_id = format!("{note_id}/{}", block.id);
        let active = player_id == p.id;
        let c = self.colors();
        let mut controls = row().gap_2().flex_1().min_w_0().child(
            self.strong(btn(
                cx,
                "play",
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
        let mut waveform = row().gap(px(2.)).min_w_0().flex_1();
        for i in 0..40usize {
            let part = i as f32 / 40.;
            let played = active && p.duration > 0. && part < p.position / p.duration;
            let peak = if !block.peaks.is_empty() {
                f32::from(block.peaks[i * block.peaks.len() / 40]) / 255.
            } else if active {
                p.peaks.get(i).copied().unwrap_or(0.1)
            } else {
                0.
            };
            let bar = div()
                .w_full()
                .h(px(4. + peak.min(1.) * 21.))
                .rounded_full()
                .bg(if played { c.red } else { c.dim.opacity(0.45) });
            waveform = waveform.child(
                btn(cx, ("seek", i), bar, move |s, _, _| {
                    if active && s.player.duration > 0. {
                        s.sound(Action::Seek(part));
                    }
                })
                .flex_1()
                .px_0(),
            );
        }
        controls = controls.child(
            col()
                .flex_1()
                .child(self.caption(block.title.clone()).truncate())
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
                    btn(cx, "speed", format!("{}×", p.speed), |s, _, _| {
                        s.sound(Action::Speed)
                    })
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
            card = card.child(
                btn(cx, "open-sheet", body, move |s, w, cx| {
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
            let has_transcript = block
                .transcript
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty());
            let toggle_note_id = note.id.clone();
            let toggle_block = block.clone();

            let mut audio_col = col().flex_1().min_w_0().gap_2().child(
                row()
                    .w_full()
                    .gap_2()
                    .child(self.audio_controls(block, &note.id, cx))
                    .child(
                        btn(
                            cx,
                            format!("transcript-toggle-{}", block.id),
                            icon(I::Captions).size(px(15.)),
                            move |s, _, cx| {
                                let k = (toggle_note_id.clone(), toggle_block.id.clone());
                                if s.expanded_transcripts.contains(&k) {
                                    s.expanded_transcripts.remove(&k);
                                } else {
                                    s.expanded_transcripts.insert(k);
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
                let text_view = if let Some(t) =
                    block.transcript.as_deref().filter(|s| !s.trim().is_empty())
                {
                    div()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(c.line)
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(c.ink)
                        .child(t.to_owned())
                } else if busy {
                    let detail = match &self.chat.whisper_state {
                        crate::whisper::WhisperState::Downloading { detail, .. } => detail.clone(),
                        _ => self
                            .t(
                                "Transkrybowanie głosówki (Whisper)…",
                                "Transcribing voice note (Whisper)…",
                            )
                            .into(),
                    };
                    div()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(c.line)
                        .text_size(px(12.5))
                        .text_color(c.dim)
                        .child(detail)
                } else {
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
                        ))
                };
                audio_col = audio_col.child(text_view);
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
                let note_id = self
                    .draft
                    .as_ref()
                    .map_or("", |draft| draft.original.id.as_str());
                pane = pane.child(self.audio_controls(block, note_id, cx));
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
}
