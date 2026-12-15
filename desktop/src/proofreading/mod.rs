mod context_gru;
mod polish;

pub use context_gru::{contextual_correction, spelling};
pub use polish::correction;

pub fn load() {
    polish::load();
    context_gru::load();
}

use std::ops::Range;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slice {
    pub block: usize,
    pub start: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Spelling,
    Punctuation,
    Repetition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hint {
    pub block: usize,
    pub range: Range<usize>,
    pub original: String,
    pub choices: Vec<String>,
    pub kind: Kind,
}

pub use polish::repetitions;

pub fn words(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, _) = chars.find(|(_, c)| c.is_alphabetic())?;
        while chars.peek().is_some_and(|(_, c)| c.is_alphabetic()) {
            chars.next();
        }
        let end = chars.peek().map_or(text.len(), |&(i, _)| i);
        Some((start..end, &text[start..end]))
    })
}

pub fn prose_token(text: &str, range: &Range<usize>) -> bool {
    // Words inside URLs, paths, code identifiers, hashtags and email addresses
    // are not prose. Use the whitespace-delimited token to catch interior words.
    let before = text[..range.start].rsplit_once(char::is_whitespace);
    let after = text[range.end..].split_once(char::is_whitespace);
    let prefix = before.map_or(&text[..range.start], |(_, tail)| tail);
    let suffix = after.map_or(&text[range.end..], |(head, _)| head);
    const TECH: [char; 10] = ['/', '\\', '@', '_', '#', '`', '=', '*', '~', '|'];
    !prefix.contains(TECH)
        && !suffix.contains(TECH)
        && !prefix
            .chars()
            .chain(suffix.chars())
            .any(|c| c.is_ascii_digit())
        && !prefix.ends_with(['.', '-', '\''])
        && !suffix
            .trim_end_matches(['.', '!', '?', ')', '”', '»'])
            .starts_with(['.', '-', '\''])
}

/// Find unambiguous Polish punctuation corrections.
pub fn punctuation(slice: &Slice) -> Vec<Hint> {
    let mut hints = Vec::new();
    let mut previous: Vec<(Range<usize>, &str)> = Vec::new();
    for (range, token) in words(&slice.text) {
        if let Some((left, word)) = previous.last() {
            let gap = &slice.text[left.end..range.start];
            if gap.starts_with(' ')
                && (matches!(gap.trim(), "," | ";") || (gap.trim() == ":" && gap.ends_with(' ')))
                && prose_token(&slice.text, left)
                && prose_token(&slice.text, &range)
            {
                hints.push(Hint {
                    block: slice.block,
                    range: slice.start + left.start..slice.start + range.start,
                    original: slice.text[left.start..range.start].to_owned(),
                    choices: vec![format!("{}{} ", word, gap.trim())],
                    kind: Kind::Punctuation,
                });
            }
        }
        if let [.., (verb, predicate)] = previous.as_slice()
            && slice.text[range.end..]
                .trim_start()
                .starts_with(char::is_alphabetic)
            && prose_token(&slice.text, verb)
            && prose_token(&slice.text, &range)
            && slice.text[verb.end..range.start]
                .chars()
                .all(char::is_whitespace)
            && ((token == "że"
                && matches!(
                    predicate.to_lowercase().as_str(),
                    "wiem"
                        | "wiemy"
                        | "myślę"
                        | "myślimy"
                        | "uważam"
                        | "uważamy"
                        | "sądzę"
                        | "pamiętam"
                        | "powiedział"
                        | "powiedziała"
                        | "potwierdzam"
                ))
                || (["czy", "kiedy", "gdzie", "dlaczego"].contains(&token)
                    && ["wiem", "wiesz", "wiemy", "pamiętam"].contains(predicate)
                    && matches!(previous.as_slice(), [.., (negation, "nie" | "Nie"), _]
                        if slice.text[negation.end..verb.start].chars().all(char::is_whitespace))))
        {
            let original = &slice.text[verb.clone()];
            hints.push(Hint {
                block: slice.block,
                range: slice.start + verb.start..slice.start + verb.end,
                original: original.to_owned(),
                choices: vec![format!("{original},")],
                kind: Kind::Punctuation,
            });
        }
        previous.push((range, token));
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_fixes_clear_commas_without_changing_words() {
        let slice = |text: &str| Slice {
            block: 1,
            start: 5,
            text: text.to_owned(),
        };
        let hint = punctuation(&slice("Nie wiem czy dzisiaj wrócę"))
            .pop()
            .unwrap();
        assert_eq!(hint.kind, Kind::Punctuation);
        assert_eq!(hint.choices, ["wiem,"]);
        let hint = punctuation(&slice("Tak , to właśnie ona.")).pop().unwrap();
        assert_eq!(hint.choices, ["Tak, "]);
        assert!(punctuation(&slice("Wiem, że już wracasz.")).is_empty());
        assert!(punctuation(&slice("Nie wiem czy")).is_empty());
    }
}
