use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_CARDS: usize = 64;
pub const MAX_SIDE: usize = 1024;
pub const MAX_TITLE: usize = 120;
const MAX_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Neutral,
    Blue,
    Mint,
    Lilac,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub id: String,
    pub front: String,
    pub back: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deck {
    pub tone: Tone,
    pub cards: Vec<Card>,
}

impl Deck {
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_BYTES {
            return None;
        }
        let deck: Self = serde_json::from_str(text).ok()?;
        deck.valid().then_some(deck)
    }

    fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        self.cards.len() <= MAX_CARDS
            && self.cards.iter().all(|card| {
                !card.id.is_empty()
                    && card.id.len() <= 128
                    && card
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && ids.insert(&card.id)
                    && [&card.front, &card.back].iter().all(|side| {
                        !side.trim().is_empty()
                            && side.len() <= MAX_SIDE
                            && !side
                                .chars()
                                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
                    })
            })
    }

    pub fn encode(&self) -> Option<String> {
        if !self.valid() {
            return None;
        }
        let text = serde_json::to_string(self).ok()?;
        (text.len() <= MAX_BYTES).then_some(text)
    }
}

pub fn valid_title(title: &str) -> bool {
    title.len() <= MAX_TITLE && !title.chars().any(char::is_control)
}
