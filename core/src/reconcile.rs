//! Compact ancestors for three-way merges. No prior text or attachment data is retained.
use crate::model::{Content, Entry, Id};
use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

type Hash = [u8; 16];
pub type Ancestors = HashMap<Id, Ancestor>;

fn hash(bytes: &[u8]) -> Hash {
    Blake2s256::digest(bytes)[..16].try_into().unwrap()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ancestor {
    title: Hash,
    emoji: Hash,
    body: Hash,
    lines: Vec<Hash>,
    media: Hash,
}

// One contiguous edit in UTF-8 byte coordinates. No old text travels with a note.
#[derive(Clone, Serialize, Deserialize)]
pub struct EditSpan {
    start: usize,
    old_end: usize,
    new_end: usize,
}
impl EditSpan {
    pub(crate) fn bounds(&self) -> (usize, usize, usize) {
        (self.start, self.old_end, self.new_end)
    }
    pub fn between(base: &str, text: &str) -> Self {
        let start = base
            .chars()
            .zip(text.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        let suffix: usize = base[start..]
            .chars()
            .rev()
            .zip(text[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        Self {
            start,
            old_end: base.len() - suffix,
            new_end: text.len() - suffix,
        }
    }
}
fn media_hash(c: &Content) -> Hash {
    let mut digest = Blake2s256::new();
    serde_json::to_writer(&mut digest, &c.media).expect("serializable media");
    digest.finalize()[..16].try_into().unwrap()
}

impl Ancestor {
    pub fn capture(c: &Content) -> Self {
        let lines = c.body.split('\n').take(4097).collect::<Vec<_>>();
        Self {
            title: hash(c.title.as_bytes()),
            emoji: hash(c.emoji.as_bytes()),
            body: hash(c.body.as_bytes()),
            lines: if lines.len() <= 4096 {
                lines.into_iter().map(|s| hash(s.as_bytes())).collect()
            } else {
                vec![]
            },
            media: media_hash(c),
        }
    }

    fn splice(&self, a: &str, x: &EditSpan, b: &str, y: &EditSpan) -> Option<String> {
        if x.start > y.start {
            return self.splice(b, y, a, x);
        }
        if x.start == y.start || x.start > x.old_end || y.start > y.old_end || x.old_end > y.start {
            return None;
        }
        let end = x.new_end.checked_add(y.old_end.checked_sub(x.old_end)?)?;
        // Verify the reconstructed common ancestor before trusting peer-supplied offsets.
        let original = [
            b.get(..y.start)?,
            a.get(x.new_end.checked_add(y.start - x.old_end)?..end)?,
            b.get(y.new_end..)?,
        ]
        .concat();
        if hash(original.as_bytes()) != self.body
            || EditSpan::between(&original, a).bounds() != x.bounds()
            || EditSpan::between(&original, b).bounds() != y.bounds()
        {
            return None;
        }
        Some([a.get(..x.new_end)?, b.get(x.old_end..)?].concat())
    }

    pub fn merge(
        &self,
        local: &Content,
        remote: &Content,
        spans: Option<(&EditSpan, &EditSpan)>,
        times: (u64, u64),
    ) -> Option<Content> {
        fn field(base: Hash, a: &str, b: &str) -> Option<String> {
            if a == b || hash(b.as_bytes()) == base {
                Some(a.into())
            } else if hash(a.as_bytes()) == base {
                Some(b.into())
            } else {
                None
            }
        }
        let body = field(self.body, &local.body, &remote.body)
            .or_else(|| {
                let (a, b) = spans?;
                self.splice(&local.body, a, &remote.body, b)
            })
            .or_else(|| merge_lines(&self.lines, &local.body, &remote.body))?;
        let media = if local.media == remote.media || media_hash(remote) == self.media {
            &local.media
        } else if media_hash(local) == self.media {
            &remote.media
        } else {
            return None;
        };
        Some(Content {
            title: field(self.title, &local.title, &remote.title)?,
            emoji: field(self.emoji, &local.emoji, &remote.emoji)?,
            variable_times: if local.variable_times.is_empty() && remote.variable_times.is_empty() {
                Vec::new()
            } else {
                crate::variables::retime(
                    &body,
                    &[
                        (&local.body, &local.variable_times, times.0),
                        (&remote.body, &remote.variable_times, times.1),
                    ],
                    crate::archive::now(),
                )
            },
            body,
            media: media.clone(),
        })
    }
}

pub fn capture(notes: &[Entry]) -> Ancestors {
    let mut budget = 8192;
    notes
        .iter()
        .filter_map(|n| {
            let mut base = Ancestor::capture(n.read(None).ok()??.as_ref());
            if base.lines.len() > budget {
                base.lines.clear();
            } else {
                budget -= base.lines.len();
            }
            Some((n.id, base))
        })
        .collect()
}

fn merge_lines(base: &[Hash], a: &str, b: &str) -> Option<String> {
    if base.is_empty() {
        return None;
    }
    let a: Vec<_> = a.split('\n').take(4097).collect();
    let b: Vec<_> = b.split('\n').take(4097).collect();
    if a.len().max(b.len()) > 4096 {
        return None;
    }
    let changed = |lines: &[&str]| {
        let matches = |(s, h): (&&str, &Hash)| hash(s.as_bytes()) == *h;
        let start = lines.iter().zip(base).take_while(|p| matches(*p)).count();
        let end = lines[start..]
            .iter()
            .rev()
            .zip(base[start..].iter().rev())
            .take_while(|p| matches(*p))
            .count();
        (start, base.len() - end, lines.len() - end)
    };
    let (mut first, mut second) = (&a, &b);
    let (mut x, mut y) = (changed(first), changed(second));
    if x.0 > y.0 {
        std::mem::swap(&mut first, &mut second);
        std::mem::swap(&mut x, &mut y);
    }
    if x.0 == y.0 || x.1 > y.0 {
        return None;
    }
    Some([&first[..x.2], &second[x.1..]].concat().join("\n"))
}
