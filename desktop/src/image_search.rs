mod cache;
mod download;
mod siglip2;

use super::*;
use siglip2::{Job, Location, Photo, Request, Status};
use std::sync::Arc;
use store::Attachment;

#[derive(Default)]
pub struct ImageSearch {
    worker: Option<mpsc::Sender<Request>>,
    library: Option<Arc<[Photo]>>,
    task: Option<Task<()>>,
    status: Status,
    pub pending: bool,
    hits: Vec<Location>,
}

impl ImageSearch {
    pub fn close(&mut self) {
        self.task = None;
        self.pending = false;
        self.hits.clear();
    }

    pub fn count(&self) -> usize {
        self.hits.len()
    }
}

impl Notebook {
    pub fn start_image_search(&mut self, cx: &mut Cx) {
        let (status, updates) = async_channel::unbounded();
        match siglip2::start(status) {
            Ok(worker) => self.image_search.worker = Some(worker),
            Err(error) => {
                self.image_search.status = Status::Failed(error.to_string());
                return;
            }
        }
        cx.spawn(async move |entity, cx| {
            while let Ok(status) = updates.recv().await {
                if entity
                    .update(cx, |s, cx| {
                        if s.image_search.status != status {
                            let finished = matches!(s.image_search.status, Status::Indexing { .. })
                                && status == Status::Ready;
                            s.image_search.status = status;
                            if finished
                                && matches!(s.panel, Panel::Search | Panel::NoteSearch)
                                && !s.image_search.pending
                                && s.image_search.hits.is_empty()
                            {
                                s.search_photos(cx);
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn refresh_image_library(&mut self) {
        let photos: Arc<[_]> = self
            .db
            .notes
            .iter()
            .flat_map(|note| album_photos(&note.id, &note.media, !note.hidden))
            .collect::<Vec<_>>()
            .into();
        let search = &mut self.image_search;
        if search
            .library
            .as_ref()
            .is_some_and(|old| same_photos(old, &photos))
        {
            return;
        }
        if let Some(worker) = &search.worker {
            let _ = worker.send(Request::Library(photos.clone()));
        }
        search.library = Some(photos);
    }

    pub fn search_photos(&mut self, cx: &mut Cx) {
        self.image_search.close();
        let query = self.query.read(cx).value().trim().to_owned();
        if query.is_empty() || self.link_search.is_some() {
            return;
        }
        let Some(worker) = self.image_search.worker.clone() else {
            return;
        };
        let locations: Vec<_> = if self.panel == Panel::NoteSearch {
            self.draft
                .iter()
                .flat_map(|draft| album_photos(&draft.original.id, &draft.media, false))
                .map(|photo| photo.location)
                .collect()
        } else {
            let notebook = self.scope.then_some(self.selected.as_deref()).flatten();
            self.db
                .notes
                .iter()
                .filter(|note| notebook.is_none_or(|id| note.book_id == id))
                .flat_map(|note| album_photos(&note.id, &note.media, false))
                .map(|photo| photo.location)
                .collect()
        };
        if locations.is_empty() {
            return;
        }
        let (updates, receiver) = async_channel::bounded(1);
        self.image_search.pending = true;
        self.image_search.task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let sent = worker
                .send(Request::Search(Job {
                    locations,
                    query,
                    updates,
                }))
                .is_ok();
            let response = if sent {
                receiver.recv().await.ok()
            } else {
                None
            };
            let _ = entity.update(cx, |s, cx| {
                s.image_search.hits = response.unwrap_or_default();
                s.image_search.pending = false;
                if !sent {
                    s.image_search.worker = None;
                    s.image_search.status = Status::Failed("SigLIP2 worker disconnected".into());
                }
                cx.notify();
            });
        }));
    }

    fn retry_image_search(&mut self, cx: &mut Cx) {
        if self.image_search.worker.is_none() {
            self.start_image_search(cx);
            if let (Some(worker), Some(photos)) =
                (&self.image_search.worker, &self.image_search.library)
            {
                let _ = worker.send(Request::Library(photos.clone()));
            }
        } else if let Some(worker) = &self.image_search.worker {
            let _ = worker.send(Request::Retry);
        }
        if matches!(self.panel, Panel::Search | Panel::NoteSearch) {
            self.search_photos(cx);
        }
    }

    fn image_search_status_label(&self) -> Option<String> {
        Some(match &self.image_search.status {
            Status::Preparing => self
                .t("Sprawdzanie modelu obrazów…", "Checking image model…")
                .into(),
            Status::Downloading(percent) => format!(
                "{} {percent}%",
                self.t("Pobieranie SigLIP2", "Downloading SigLIP2"),
            ),
            Status::Loading => self.t("Uruchamianie SigLIP2…", "Starting SigLIP2…").into(),
            Status::Indexing { done, total } => format!(
                "{} {done}/{total}",
                self.t("Indeksowanie zdjęć", "Indexing photos"),
            ),
            Status::Failed(detail) => format!(
                "{} {detail}",
                self.t("Błąd wyszukiwania obrazów.", "Image search failed."),
            ),
            Status::Ready => return None,
        })
    }

    pub fn image_search_header_status(&self, cx: &Cx) -> Option<AnyElement> {
        let c = self.colors();
        if matches!(self.image_search.status, Status::Failed(_)) {
            return Some(
                tip_btn_plain(
                    cx,
                    "retry-image-search-header",
                    icon(I::ImageOff).size(px(16.)),
                    self.t(
                        "Błąd wyszukiwania obrazów. Kliknij, aby ponowić.",
                        "Image search failed. Click to retry.",
                    ),
                    |s, _, cx| s.retry_image_search(cx),
                )
                .text_color(c.red)
                .into_any_element(),
            );
        }
        self.image_search_status_label().map(|message| {
            self.caption(message)
                .max_w(px(160.))
                .truncate()
                .into_any_element()
        })
    }

    pub fn image_result(&self, index: usize) -> Option<(&Attachment, &str, &str, usize, usize)> {
        let location = self.image_search.hits.get(index)?;
        let (media, title) = if self.panel == Panel::NoteSearch {
            let draft = self.draft.as_ref()?;
            (&draft.media, draft.original.title.as_str())
        } else {
            let note = self.note(&location.note)?;
            (&note.media, note.title.as_str())
        };
        let album = media.iter().find(|block| block.id == location.album)?;
        let file = album.files.get(location.index)?;
        (file.image.as_ref()?.id() == location.image_id).then_some((
            file,
            title,
            &album.title,
            location.index,
            album.files.len(),
        ))
    }

    pub fn open_image_search_result(&mut self, index: usize, w: &mut Window, cx: &mut Cx) {
        let Some(location) = self.image_search.hits.get(index).cloned() else {
            return;
        };
        if self.image_result(index).is_none() {
            return;
        }
        let note = if self.panel == Panel::Search {
            self.note(&location.note).cloned()
        } else {
            None
        };
        self.dismiss(w, cx);
        if let Some(note) = note {
            self.select(Some(note.book_id.clone()));
            self.edit(note, None, w, cx);
        }
        if let Some(draft) = &self.draft
            && let Some(album) = draft
                .media
                .iter()
                .find(|block| block.id == location.album)
                .cloned()
        {
            self.open_album_photo(album, &location.note, location.index, false, w, cx);
        }
    }
}

fn album_photos<'a>(
    id: &'a str,
    media: &'a [Media],
    cache_on_disk: bool,
) -> impl Iterator<Item = Photo> + 'a {
    media
        .iter()
        .filter(|block| matches!(block.kind.as_str(), "album" | "image"))
        .flat_map(move |album| {
            album
                .files
                .iter()
                .enumerate()
                .filter_map(move |(index, file)| {
                    Some(Photo {
                        location: Location {
                            note: id.to_owned(),
                            album: album.id.clone(),
                            index,
                            image_id: file.image.as_ref()?.id(),
                        },
                        data: file.data.clone(),
                        cache_on_disk,
                    })
                })
        })
}

fn same_photos(a: &[Photo], b: &[Photo]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.location == b.location && a.cache_on_disk == b.cache_on_disk)
}
