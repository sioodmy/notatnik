use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadingLink {
    pub note_id: String,
    pub occurrence: usize,
    pub heading: String,
}

impl HeadingLink {
    pub fn from_prefix(source: &str) -> Option<(Self, usize)> {
        let payload = source.strip_prefix("@<")?;
        let (payload, _) = payload.split_once('>')?;
        let (id, rest) = payload.split_once('|')?;
        let (occurrence, label) = rest.split_once('|')?;
        if !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return None;
        }
        let occurrence = occurrence.parse().ok()?;
        let heading = decode_label(label)?;
        if heading.trim().is_empty() || heading.contains(['\n', '\r']) {
            return None;
        }
        Some((
            Self {
                note_id: id.into(),
                occurrence,
                heading,
            },
            payload.len() + 3,
        ))
    }

    pub fn markup(&self) -> String {
        format!(
            "@<{}|{}|{}>",
            self.note_id,
            self.occurrence,
            encode_label(&self.heading)
        )
    }

    pub fn pill(&self) -> String {
        format!("\u{a0}↗ {}\u{a0}", self.heading)
    }
}

pub(crate) fn encode_label(text: &str) -> String {
    let mut label = String::new();
    for ch in text.chars() {
        if "%|<>*@~$\r\n".contains(ch) {
            use std::fmt::Write as _;
            let _ = write!(label, "%{:02X}", ch as u32);
        } else {
            label.push(ch);
        }
    }
    label
}

pub(crate) fn decode_label(label: &str) -> Option<String> {
    let mut bytes = label.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            decoded.push((hi * 16 + lo) as u8);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingQuery<'a> {
    pub note: Option<&'a str>,
    pub heading: &'a str,
}

pub fn search_key(text: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ł' => 'l',
            '-' | '_' => ' ',
            other => other,
        })
        .collect()
}

pub fn match_rank(value: &str, query: &str) -> Option<u8> {
    let value = search_key(value);
    let query = search_key(query);
    let query = query.trim();
    if query.is_empty() || value == query {
        Some(0)
    } else if value.starts_with(query) {
        Some(1)
    } else if query.split_whitespace().all(|word| value.contains(word)) {
        Some(2)
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stash {
    pub items: Vec<StashItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StashItem {
    pub id: uuid::Uuid,
    pub text: String,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

impl Stash {
    pub fn parse(text: &str) -> Option<Self> {
        let stash: Self = serde_json::from_str(text).ok()?;
        let mut ids = std::collections::HashSet::new();
        stash
            .items
            .iter()
            .all(|item| {
                ids.insert(item.id)
                    && (!item.text.trim().is_empty() || !item.attachments.is_empty())
            })
            .then_some(stash)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub columns: Vec<Column>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub id: String,
    pub title: String,
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub links: Vec<HeadingLink>,
    #[serde(default)]
    pub canvas_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_tag: Option<String>,
}

impl Board {
    pub fn move_card(&mut self, from: &str, card_id: &str, to: &str, before: Option<&str>) {
        if before == Some(card_id) {
            return;
        }
        let Some(target) = self.columns.iter().position(|column| column.id == to) else {
            return;
        };
        let Some(source) = self.columns.iter_mut().find(|column| column.id == from) else {
            return;
        };
        let Some(index) = source.cards.iter().position(|card| card.id == card_id) else {
            return;
        };
        let card = source.cards.remove(index);
        let cards = &mut self.columns[target].cards;
        let index = before
            .and_then(|id| cards.iter().position(|card| card.id == id))
            .unwrap_or(cards.len());
        cards.insert(index, card);
    }
}
