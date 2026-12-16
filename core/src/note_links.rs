use crate::feed::normalize_feed_url;
use crate::note_widgets::{HeadingLink, decode_label, encode_label};
use url::Url;

#[derive(Clone, Debug, serde::Deserialize)]
pub struct SubnoteDraft {
    pub id: crate::model::Id,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteLink {
    Heading(HeadingLink),
    Position(PositionLink),
    Web { url: Url, compact: bool },
    Feed { url: Url, compact: bool },
}

/// Body lines are one-based, with zero reserved for the note title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionLink {
    pub note_id: String,
    pub line: usize,
    pub anchor: String,
    pub label: String,
    pub preview: bool,
    pub subnote: bool,
}

impl PositionLink {
    pub fn new(note_id: String, line: usize, raw: &str, label: &str) -> Self {
        Self {
            note_id,
            line,
            anchor: anchor(raw),
            label: short_label(label),
            preview: false,
            subnote: false,
        }
    }

    pub fn resolve(&self, body: &str) -> usize {
        if self.line == 0 {
            return 0;
        }
        let mut closest = None;
        let mut count = 0;
        for (index, raw) in body.split('\n').enumerate() {
            count = index + 1;
            if !self.anchor.is_empty()
                && anchor(raw) == self.anchor
                && closest.is_none_or(|other: usize| {
                    count.abs_diff(self.line) < other.abs_diff(self.line)
                })
            {
                if count == self.line {
                    return count;
                }
                closest = Some(count);
            }
        }
        closest.unwrap_or(self.line.min(count))
    }
}

// The same fingerprint is used by the mobile editor. Ignore inline links so
// adding one to the destination line does not change its anchor.
fn anchor(raw: &str) -> String {
    let mut text = String::new();
    let mut rest = raw;
    while let Some(index) = rest.find('@') {
        text.push_str(&rest[..index]);
        rest = &rest[index..];
        if (rest.starts_with("@^<") || rest.starts_with("@<"))
            && let Some(end) = rest.find('>')
        {
            rest = &rest[end + 1..];
        } else {
            text.push('@');
            rest = &rest[1..];
        }
    }
    text.push_str(rest);
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let hash = normalized
        .encode_utf16()
        .fold(0x811c_9dc5u32, |hash, unit| {
            (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
        });
    format!("{hash:08x}")
}

fn short_label(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let mut label: String = chars.by_ref().take(32).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    label
}

impl NoteLink {
    pub fn web(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.len() > 8192
            || text.contains(|ch: char| ch.is_whitespace() || ch.is_control())
            || !text.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
            })
        {
            return None;
        }
        let url = Url::parse(text).ok()?;
        url.host_str()?;
        Some(Self::Web {
            url,
            compact: false,
        })
    }

    pub fn feed(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.len() > 8192 || text.contains(|ch: char| ch.is_whitespace() || ch.is_control()) {
            return None;
        }
        let canonical = normalize_feed_url(text)?;
        let url = Url::parse(&canonical).ok()?;
        Some(Self::Feed {
            url,
            compact: false,
        })
    }

    pub fn from_prefix(source: &str) -> Option<(Self, usize)> {
        if let Some((link, len)) = HeadingLink::from_prefix(source) {
            return Some((Self::Heading(link), len));
        }
        let (payload, _) = source.strip_prefix("@^<")?.split_once('>')?;
        let (kind, fields) = payload.split_once('|')?;
        let link = match kind {
            "web" | "web-chip" => {
                let Self::Web { url, .. } = Self::web(&decode_label(fields)?)? else {
                    return None;
                };
                Self::Web {
                    url,
                    compact: kind == "web-chip",
                }
            }
            "feed" | "feed-chip" => {
                let Self::Feed { url, .. } = Self::feed(&decode_label(fields)?)? else {
                    return None;
                };
                Self::Feed {
                    url,
                    compact: kind == "feed-chip",
                }
            }
            "note" | "note-card" | "subnote" | "subnote-card" => {
                let mut fields = fields.splitn(4, '|');
                let note_id = fields.next()?;
                if !note_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return None;
                }
                let line = fields.next()?.parse().ok()?;
                let anchor = decode_label(fields.next()?)?;
                let label = decode_label(fields.next()?)?;
                let subnote = kind.starts_with("subnote");
                if label.trim().is_empty()
                    || label.contains(['\n', '\r'])
                    || (subnote && (note_id.is_empty() || line != 0))
                {
                    return None;
                }
                Self::Position(PositionLink {
                    note_id: note_id.into(),
                    line,
                    anchor,
                    label,
                    preview: kind.ends_with("-card"),
                    subnote,
                })
            }
            _ => return None,
        };
        Some((link, payload.len() + 4))
    }

    pub fn markup(&self) -> String {
        match self {
            Self::Heading(link) => link.markup(),
            Self::Web { url, compact } => {
                let kind = if *compact { "web-chip" } else { "web" };
                format!("@^<{kind}|{}>", encode_label(url.as_str()))
            }
            Self::Feed { url, compact } => {
                let kind = if *compact { "feed-chip" } else { "feed" };
                format!("@^<{kind}|{}>", encode_label(url.as_str()))
            }
            Self::Position(link) => {
                let kind = match (link.subnote, link.preview) {
                    (false, false) => "note",
                    (false, true) => "note-card",
                    (true, false) => "subnote",
                    (true, true) => "subnote-card",
                };
                format!(
                    "@^<{kind}|{}|{}|{}|{}>",
                    link.note_id,
                    link.line,
                    encode_label(&link.anchor),
                    encode_label(&link.label),
                )
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Heading(link) => link.heading.clone(),
            Self::Position(link) => link.label.clone(),
            Self::Web { url, .. } | Self::Feed { url, .. } => {
                let host = url.host_str().unwrap_or_default();
                let host = host.strip_prefix("www.").unwrap_or(host);
                let text = match url.path().split('/').find(|part| !part.is_empty()) {
                    Some(part) => format!(
                        "{host}/{}",
                        decode_label(part).unwrap_or_else(|| part.into())
                    ),
                    None => host.into(),
                };
                short_label(&text.replace(char::is_control, ""))
            }
        }
    }

    pub fn pill(&self) -> String {
        match self {
            Self::Web { .. } | Self::Feed { .. } => {
                format!("\u{a0}\u{2002}\u{a0}{}\u{a0}", self.label())
            }
            _ => format!("\u{a0}↗ {}\u{a0}", self.label()),
        }
    }

    pub fn favicon_url(&self) -> Option<String> {
        let (Self::Web { url, .. } | Self::Feed { url, .. }) = self else {
            return None;
        };
        let domain = url.domain()?;
        let domain = domain.trim_end_matches('.');
        if url.scheme() != "https" || !domain.contains('.') || domain.ends_with(".local") {
            return None;
        }
        Some(format!(
            "{}/favicon.ico",
            url.origin().ascii_serialization()
        ))
    }
}

/// Return the source line of the relationship, using the same one-based lines
/// as position links. The marker on the parent is the source of truth.
pub fn subnote_line(body: &str, id: &str) -> Option<usize> {
    if id.is_empty() {
        return None;
    }
    let pill = format!("@^<subnote|{id}|");
    let card = format!("@^<subnote-card|{id}|");
    if !body.contains(&pill) && !body.contains(&card) {
        return None;
    }
    for (index, line) in body.lines().enumerate() {
        for marker in [&pill, &card] {
            if line.match_indices(marker).any(|(start, _)| {
                matches!(NoteLink::from_prefix(&line[start..]), Some((NoteLink::Position(link), _)) if link.subnote)
            }) {
                return Some(index + 1);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_markup_round_trips_and_tracks_a_moved_line() {
        let link = PositionLink::new("other".into(), 2, "Łódź 🦊", "Łódź | 50% *@ <r>");
        assert_eq!(link.anchor, "b91cb1fd");
        let body = format!(
            "Wstęp\nWstawiony tekst\nŁódź 🦊 {}\nKoniec",
            NoteLink::Position(link.clone()).markup()
        );
        assert_eq!(link.resolve(&body), 3);
        assert_eq!(link.resolve("Wstęp\nZmieniony tekst"), 2);
        let link = NoteLink::Position(link);
        let markup = link.markup();
        assert_eq!(
            NoteLink::from_prefix(&format!("{markup}.")),
            Some((link, markup.len()))
        );
    }

    #[test]
    fn web_markup_preserves_the_destination_and_shortens_the_label() {
        let link = NoteLink::web(" https://www.example.org/w%C4%99ze%C5%82/detail?a=1&b=%40#item ")
            .unwrap();
        assert_eq!(link.label(), "example.org/węzeł");
        assert_eq!(
            link.favicon_url().as_deref(),
            Some("https://www.example.org/favicon.ico")
        );
        let markup = link.markup();
        assert_eq!(NoteLink::from_prefix(&markup), Some((link, markup.len())));
        assert!(NoteLink::web("javascript:alert(1)").is_none());
        assert!(NoteLink::web(" https://example.org and text").is_none());
    }

    #[test]
    fn feed_markup_round_trips_and_rejects_local_hosts() {
        let link = NoteLink::feed(" https://www.example.org/rss.xml#top ").unwrap();
        assert_eq!(link.markup(), "@^<feed|https://www.example.org/rss.xml>");
        assert_eq!(
            NoteLink::from_prefix(&link.markup()),
            Some((link.clone(), link.markup().len()))
        );
        let compact = NoteLink::Feed {
            url: Url::parse("https://www.example.org/rss.xml").unwrap(),
            compact: true,
        };
        assert_eq!(
            compact.markup(),
            "@^<feed-chip|https://www.example.org/rss.xml>"
        );
        assert_eq!(
            NoteLink::from_prefix(&compact.markup()),
            Some((
                compact,
                "@^<feed-chip|https://www.example.org/rss.xml>".len()
            ))
        );
        assert!(NoteLink::feed("http://127.0.0.1/feed.xml").is_none());
        assert!(NoteLink::feed("http://localhost/feed.xml").is_none());
    }
}
