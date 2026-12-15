use super::siglip2::{DIMENSIONS, Photo};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::PathBuf,
};

pub(super) struct Embeddings {
    directory: PathBuf,
    public: HashMap<u64, PathBuf>,
    values: HashMap<u64, Option<Vec<f32>>>,
}

impl Embeddings {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            public: HashMap::new(),
            values: HashMap::new(),
        }
    }

    pub fn set_library(&mut self, photos: &[Photo]) {
        let visible: HashSet<_> = photos.iter().map(|photo| photo.location.image_id).collect();
        self.values.retain(|id, _| visible.contains(id));
        let mut previous = std::mem::take(&mut self.public);
        for photo in photos.iter().filter(|photo| photo.cache_on_disk) {
            let id = photo.location.image_id;
            let already_public = previous.contains_key(&id) || self.public.contains_key(&id);
            let path = self.public.entry(id).or_insert_with(|| {
                previous.remove(&id).unwrap_or_else(|| {
                    let digest = Sha256::digest(photo.data.as_bytes());
                    self.directory.join(format!("{digest:x}.f32"))
                })
            });
            if already_public && self.values.contains_key(&id) {
                continue;
            }
            if let Some(vector) = read_vector(path) {
                self.values.insert(id, Some(vector));
            } else if let Some(Some(vector)) = self.values.get(&id) {
                // A previously unsaved photo may already have an in-memory vector.
                Self::persist(path, vector);
            }
        }
        let keep: HashSet<_> = self.public.values().map(PathBuf::as_path).collect();
        if let Ok(files) = fs::read_dir(&self.directory) {
            for file in files.flatten() {
                let path = file.path();
                if path.extension().is_some_and(|ext| ext == "f32")
                    && !keep.contains(path.as_path())
                    && let Err(error) = fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    eprintln!("Could not prune SigLIP2 vector: {error}");
                }
            }
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        self.values.contains_key(&id)
    }

    pub fn get(&self, id: u64) -> Option<&[f32]> {
        self.values.get(&id)?.as_deref()
    }

    pub fn insert(&mut self, id: u64, vector: Option<Vec<f32>>) {
        if let (Some(path), Some(vector)) = (self.public.get(&id), vector.as_ref()) {
            Self::persist(path, vector);
        }
        self.values.insert(id, vector);
    }

    fn persist(path: &std::path::Path, vector: &[f32]) {
        let result = (|| -> std::io::Result<()> {
            let directory = path.parent().unwrap();
            fs::create_dir_all(directory)?;
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            let mut bytes = Vec::with_capacity(DIMENSIONS * 4);
            for value in vector {
                bytes.extend(value.to_le_bytes());
            }
            file.write_all(&bytes)?;
            file.persist(path)?;
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("Could not cache SigLIP2 vector: {error}");
        }
    }
}

fn read_vector(path: &std::path::Path) -> Option<Vec<f32>> {
    let mut bytes = Vec::with_capacity(DIMENSIONS * 4);
    fs::File::open(path)
        .ok()?
        .take((DIMENSIONS * 4 + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() != DIMENSIONS * 4 {
        return None;
    }
    let vector: Vec<_> = bytes
        .chunks_exact(4)
        .map(|value| f32::from_le_bytes(value.try_into().unwrap()))
        .collect();
    let norm: f32 = vector.iter().map(|value| value * value).sum();
    ((0.99..=1.01).contains(&norm)).then_some(vector)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_search::siglip2::Location;

    fn photo(id: u64, cache_on_disk: bool) -> Photo {
        Photo {
            location: Location {
                note: "note".into(),
                album: "album".into(),
                index: id as usize,
                image_id: id,
            },
            data: id.to_string().into(),
            cache_on_disk,
        }
    }

    #[test]
    fn reopens_public_vectors_and_removes_them_when_the_photo_becomes_private() {
        let directory = tempfile::tempdir().unwrap();
        let photos = [photo(1, true), photo(2, false)];
        let mut vector = vec![0.; DIMENSIONS];
        vector[0] = 1.;
        let mut cache = Embeddings::new(directory.path().into());
        cache.set_library(&photos);
        cache.insert(1, Some(vector.clone()));
        cache.insert(2, Some(vector.clone()));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        drop(cache);

        let mut cache = Embeddings::new(directory.path().into());
        cache.set_library(&photos);
        assert_eq!(cache.get(1), Some(vector.as_slice()));
        assert!(!cache.contains(2));

        cache.set_library(&[photo(1, false)]);
        assert_eq!(cache.get(1), Some(vector.as_slice()));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
        cache.set_library(&[]);
        assert!(!cache.contains(1));
    }
}
