use crate::{
    archive,
    crypto::{self, Secret},
    model::Library,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const DATA: &str = "library.v1";
const KEY: &str = "device.key";
const AAD: &[u8] = b"notatnik/v1/local";

pub struct Storage {
    dir: PathBuf,
    _guard: File,
    key: Secret,
}

// Never truncate the last good copy. Persist replaces the destination in the
// same directory; on Windows tempfile uses MoveFileEx with REPLACE_EXISTING.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dir.join(name))?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

impl Storage {
    pub fn open(dir: &Path) -> Result<(Self, Library)> {
        fs::create_dir_all(dir)?;
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("library.lock"))?;
        guard
            .try_lock()
            .context("This library is already open or cannot be locked")?;
        let data_exists = dir.join(DATA).try_exists()?;
        let key = if dir.join(KEY).try_exists()? {
            let bytes = Zeroizing::new(fs::read(dir.join(KEY))?);
            ensure!(bytes.len() == 32, "Invalid local device key");
            let mut key = Secret::new([0; 32]);
            key.copy_from_slice(&bytes);
            key
        } else {
            ensure!(
                !data_exists,
                "Device key missing. Restore device.key; the library was not modified."
            );
            let key = Secret::new(crypto::random()?);
            write_atomic(dir, KEY, key.as_slice())?;
            key
        };
        let store = Self {
            dir: dir.to_path_buf(),
            key,
            _guard: guard,
        };
        let data = if data_exists {
            let bytes = fs::read(dir.join(DATA))?;
            let data = crypto::open(&store.key, AAD, &bytes)?;
            let (library, repack) = archive::decode(&data, archive::now())?;
            library.validate()?;
            // An opportunistic compression pass must never prevent reading
            // an existing library when storage is full.
            if repack {
                let _ = store.save(&library);
            }
            library
        } else {
            let initial = Library::new();
            store.save(&initial)?;
            initial
        };
        Ok((store, data))
    }

    pub fn save(&self, library: &Library) -> Result<()> {
        let packed = archive::encode(library, archive::now())?;
        let bytes = crypto::seal(&self.key, AAD, &packed)?;
        write_atomic(&self.dir, DATA, &bytes).context("Failed to save the library")
    }
}
