//! Device-only representation. Each note has an independent frame so idle
//! photos and recordings can be compressed without changing their sync revision.
use crate::model::{Entry, Library, MAX_DOCUMENT};
use anyhow::{Context, Result, anyhow, ensure};
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"NTK1\0";
const DAY: u64 = 86_400_000;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn cold(lib: &Library, n: &Entry, time: u64) -> bool {
    let days = lib.settings.sleep_days as u64;
    let last = lib
        .last_played
        .get(&n.id)
        .copied()
        .unwrap_or_default()
        .max(n.modified);
    days > 0 && n.has_media() && time.saturating_sub(last) >= days * DAY
}

fn write_frame(out: &mut Vec<u8>, data: &[u8]) -> Result<()> {
    out.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
    out.extend_from_slice(data);
    Ok(())
}

pub fn encode(lib: &Library, time: u64) -> Result<Zeroizing<Vec<u8>>> {
    let mut metadata = lib.clone();
    for b in &mut metadata.books {
        b.data.notes.clear()
    }
    let mut out = Zeroizing::new(MAGIC.to_vec());
    write_frame(&mut out, &Zeroizing::new(serde_json::to_vec(&metadata)?))?;
    for b in &lib.books {
        out.extend_from_slice(&u32::try_from(b.data.notes.len())?.to_le_bytes());
        for n in &b.data.notes {
            let raw = Zeroizing::new(serde_json::to_vec(n)?);
            if cold(lib, n, time) {
                let deflated = Zeroizing::new(compress_to_vec_zlib(&raw, 6));
                if deflated.len() < raw.len() {
                    out.push(1);
                    write_frame(&mut out, &deflated)?;
                    continue;
                }
                // Mark incompressible frames so we don't rewrite on each startup.
                out.push(2);
            } else {
                out.push(0);
            }
            write_frame(&mut out, &raw)?;
        }
    }
    Ok(out)
}

fn number(bytes: &mut &[u8]) -> Result<usize> {
    let array = bytes.split_off(..4).context("Truncated archive")?;
    Ok(u32::from_le_bytes(array.try_into()?) as usize)
}

fn read_frame<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8]> {
    let length = number(bytes)?;
    bytes
        .split_off(..length)
        .context("Incomplete archive frame")
}

pub fn decode(bytes: &[u8], time: u64) -> Result<(Library, bool)> {
    let Some(mut source) = bytes.strip_prefix(MAGIC) else {
        return Ok((serde_json::from_slice(bytes)?, true));
    };
    let mut lib: Library = serde_json::from_slice(read_frame(&mut source)?)?;
    let mut repack = false;
    for i in 0..lib.books.len() {
        let count = number(&mut source)?;
        ensure!(count <= 20000, "Invalid frame count");
        for _ in 0..count {
            let flag = *source.split_off_first().context("Truncated record")?;
            let data = read_frame(&mut source)?;
            let n: Entry = match flag {
                0 | 2 => serde_json::from_slice(data)?,
                1 => {
                    let raw = Zeroizing::new(
                        decompress_to_vec_zlib_with_limit(data, MAX_DOCUMENT)
                            .map_err(|_| anyhow!("Unreadable compressed record"))?,
                    );
                    serde_json::from_slice(&raw)?
                }
                _ => anyhow::bail!("Unknown archive format"),
            };
            repack |= cold(&lib, &n, time) != (flag != 0);
            lib.books[i].data.notes.push(n);
        }
    }
    ensure!(source.is_empty(), "Unexpected trailing data");
    Ok((lib, repack))
}
