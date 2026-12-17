use crate::{
    crypto::Secret,
    model::{Book, Content, Entry, Id, Media},
    note_widgets::{Stash, StashItem},
    reconcile::EditSpan,
    variable_clock, variables,
};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;

pub(crate) fn capture(
    book: &mut Book,
    text: String,
    audio: Option<Media>,
    english: bool,
) -> Result<Id> {
    book.writable()?;
    let text = text.trim();
    ensure!(!text.is_empty() || audio.is_some(), "Empty quick note");
    let title = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().chars().take(92).collect::<String>())
        .unwrap_or_else(|| if english { "Voice note" } else { "Głosówka" }.into());
    let mut body = text.to_owned();
    let mut media = Vec::new();
    if let Some(audio) = audio {
        ensure!(audio.kind == "audio", "Expected a voice recording");
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&format!("!{{{}}}", audio.id));
        media.push(audio);
    }
    let id = Id::new_v4();
    let mut entry = Entry::write(
        id,
        Arc::new(Content {
            title,
            body,
            media,
            emoji: String::new(),
            variable_times: Vec::new(),
        }),
        None,
    )?;
    entry.inbox = true;
    book.data.notes.push(entry);
    Ok(id)
}

pub(crate) fn file(
    book: &mut Book,
    source_index: usize,
    revision: Id,
    target: Option<(Id, Id)>,
    stash_id: Option<&str>,
    key: Option<&Secret>,
) -> Result<Id> {
    book.writable()?;
    let source = &book.data.notes[source_index];
    ensure!(source.inbox, "Quick note already filed");
    source.check(revision, key)?;
    let captured = source.read(key)?.context("Unlock the notebook first")?;
    let source_private = source.hidden();
    let source_id = source.id;
    let captured_at = source.modified;
    let now = variable_clock(book);
    if let Some((id, revision)) = target {
        let target = book
            .data
            .notes
            .iter_mut()
            .find(|n| n.id == id && !n.inbox)
            .context("Target note must be in the same notebook")?;
        target.check(revision, key)?;
        let current = target.read(key)?.context("Unlock the notebook first")?;
        let mut content = (*current).clone();
        let mut attachments = captured.media.clone();
        if let Some(stash_id) = stash_id {
            ensure!(
                crate::routines::is_placed(&content.body, stash_id),
                "Stash is no longer in the note"
            );
            for clip in &mut attachments {
                if content.media.iter().any(|media| media.id == clip.id) {
                    clip.id = Id::new_v4().simple().to_string();
                }
            }
            let block = content
                .media
                .iter_mut()
                .find(|media| media.id == stash_id && media.kind == "stash")
                .context("Stash not found")?;
            let mut stash = block
                .text
                .as_deref()
                .and_then(Stash::parse)
                .context("Invalid stash")?;
            // Capture adds the voice marker at the end. Store the recording separately
            // so that it uses the usual media sync, playback and retention paths.
            let mut text = captured.body.as_str();
            for clip in captured.media.iter().rev() {
                if let Some(plain) = text.strip_suffix(&format!("!{{{}}}", clip.id)) {
                    text = plain.trim_end();
                }
            }
            stash.items.push(StashItem {
                id: source_id,
                text: text.to_owned(),
                created_at: captured_at,
                attachments: attachments.iter().map(|media| media.id.clone()).collect(),
                archived: false,
            });
            block.text = Some(serde_json::to_string(&stash)?.into());
        } else {
            if !content.body.is_empty() {
                content.body.push_str(if content.body.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                });
            }
            content.body.push_str(&captured.body);
            content.variable_times = variables::retime(
                &content.body,
                &[(&current.body, &current.variable_times, target.modified)],
                now,
            );
        }
        content.media.extend(attachments);
        let private = target.hidden() || source_private;
        let edit = (!private).then(|| {
            (
                target.revision,
                EditSpan::between(&current.body, &content.body),
            )
        });
        let mut updated = Entry::write(id, Arc::new(content), key.filter(|_| private))?;
        updated.edit = edit;
        updated.conflict_of = target.conflict_of;
        *target = updated;
        book.data.notes.remove(source_index);
        Ok(id)
    } else {
        let mut content = (*captured).clone();
        content.variable_times = variables::retime(&content.body, &[], now);
        let id = source.id;
        book.data.notes[source_index] =
            Entry::write(id, Arc::new(content), key.filter(|_| source_private))?;
        Ok(id)
    }
}
