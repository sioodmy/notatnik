use crate::{Cx, Effect, Job, Media, Notebook, Panel};
use gpui::{App, ClipboardEntry, ClipboardItem, Focusable as _, Image, Window};
use std::path::PathBuf;

pub enum Files {
    Paths(Vec<PathBuf>),
    Image(Image),
}

fn clipboard_files(item: ClipboardItem) -> Option<Files> {
    let mut image = None;
    for entry in item.entries {
        match entry {
            ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                return Some(Files::Paths(paths.paths().to_vec()));
            }
            ClipboardEntry::Image(value) if image.is_none() => image = Some(value),
            _ => {}
        }
    }
    image.map(Files::Image)
}

pub fn install(window: &mut Window, cx: &mut Cx) {
    let notebook = cx.entity().downgrade();
    let window_handle = window.window_handle();
    App::intercept_keystrokes(cx, move |event, window, cx| {
        let key = &event.keystroke;
        if window.window_handle() != window_handle
            || key.key != "v"
            || !(key.modifiers.control || key.modifiers.platform)
            || key.modifiers.alt
        {
            return;
        }
        let _ = notebook.update(cx, |notebook, cx| {
            let Some(draft) = notebook.draft.as_ref() else {
                return;
            };
            let body_focused = draft.body.read(cx).focus_handle.is_focused(window);
            if draft.read_only
                || notebook.panel != Panel::None
                || notebook.presentation.is_some()
                || notebook.sheet.is_some()
                || !(body_focused
                    || draft.title.read(cx).focus_handle(cx).is_focused(window)
                    || notebook.focus.is_focused(window))
            {
                return;
            }
            if notebook.input_blocked() {
                cx.stop_propagation();
                return;
            }

            let files = cx.read_from_clipboard().and_then(clipboard_files);
            if let Some(files) = files {
                notebook.last_input = std::time::Instant::now();
                notebook.send(Effect::AttachToNote, Job::AttachToNote(files), cx);
                cx.stop_propagation();
            }
        });
    })
    .detach();
}

impl Notebook {
    pub fn insert_note_attachments(&mut self, blocks: Vec<Media>, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.read_only) else {
            return;
        };
        let changed = self.changed(cx);
        let note = changed.as_ref().unwrap_or(&draft.original);
        let bytes = note
            .media
            .iter()
            .chain(&blocks)
            .chain(
                self.db
                    .notes
                    .iter()
                    .chain(&self.db.inbox)
                    .filter(|other| other.book_id == note.book_id && other.id != note.id)
                    .flat_map(|other| &other.media),
            )
            .flat_map(|media| &media.files)
            .map(crate::store::Attachment::byte_size)
            .sum::<usize>();
        if bytes > 24 * 1024 * 1024 {
            self.message = Some(
                self.t(
                    "Limit plików: 24 MiB na notatnik.",
                    "File limit: 24 MiB per notebook.",
                )
                .into(),
            );
            return;
        }
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let ids = blocks
            .iter()
            .map(|block| block.id.clone())
            .collect::<Vec<_>>();
        draft.imported_attachments.extend(ids.iter().cloned());
        draft.media.extend(blocks);
        draft.media_changed = true;
        draft
            .body
            .update(cx, |editor, cx| editor.insert_attachments(ids, w, cx));
    }
}
