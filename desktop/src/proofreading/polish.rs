use super::{Hint, Kind, Slice, prose_token, words};
use flate2::read::GzDecoder;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;

const DATA: &str = "Polish proofreading data";
static SPELLING: OnceLock<Table> = OnceLock::new();
static LEXICON: OnceLock<Lexicon> = OnceLock::new();

struct Table {
    text: String,
    lines: Vec<u32>,
}

impl Table {
    fn new(gzip: &[u8]) -> Self {
        let mut text = String::new();
        GzDecoder::new(gzip).read_to_string(&mut text).expect(DATA);
        let lines = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| (i + 1) as u32))
            .collect();
        Self { text, lines }
    }

    fn row(&self, n: usize) -> (&str, &str) {
        let line = &self.text[self.lines[n] as usize..self.lines[n + 1] as usize - 1];
        line.split_once('\t').expect(DATA)
    }

    fn lookup(&self, key: &str) -> impl Iterator<Item = &str> {
        let indices = &self.lines[..self.lines.len() - 1];
        let first = indices.partition_point(|offset| {
            let tail = &self.text[*offset as usize..];
            let end = tail.find('\t').expect(DATA);
            &tail[..end] < key
        });
        let length = indices[first..]
            .iter()
            .take_while(|offset| {
                self.text[**offset as usize..]
                    .strip_prefix(key)
                    .is_some_and(|tail| tail.starts_with('\t'))
            })
            .count();
        (first..first + length).map(|n| self.row(n).1)
    }

    fn frequency(&self, key: &str) -> Option<u32> {
        self.lookup(key).next()?.parse().ok()
    }
}

struct Lexicon {
    analysis: Table,
    inflection: Table,
    senses: Table,
}

pub fn load() {
    SPELLING
        .get_or_init(|| Table::new(include_bytes!("../../assets/proofreading/spelling.tsv.gz")));
    LEXICON.get_or_init(|| Lexicon {
        analysis: Table::new(include_bytes!("../../assets/proofreading/analysis.tsv.gz")),
        inflection: Table::new(include_bytes!(
            "../../assets/proofreading/inflection.tsv.gz"
        )),
        senses: Table::new(include_bytes!("../../assets/proofreading/senses.tsv.gz")),
    });
}

pub(super) fn plausible_recognition(before: &str, after: &str) -> bool {
    let Some(spelling) = SPELLING.get() else {
        return false;
    };
    let before = spelling.frequency(before).unwrap_or(0);
    let after = spelling.frequency(after).unwrap_or(0);
    after >= 25 && after >= before.saturating_mul(5)
}

pub fn correction(raw: &str) -> Option<String> {
    let spelling = SPELLING.get()?;
    let chars: Vec<_> = raw.chars().collect();
    if !(3..=24).contains(&chars.len())
        || !raw
            .chars()
            .all(|c| "aąbcćdeęfghijklłmnńoópqrsśtuvwxyzźż".contains(c))
        || spelling.frequency(raw).is_some()
    {
        return None;
    }
    let mut candidates = HashMap::new();
    let mut consider = |candidate: String, cost: u32| {
        if let Some(count) = spelling.frequency(&candidate)
            && count >= if chars.len() == 3 { 35_000 } else { 90 * cost }
        {
            candidates
                .entry(candidate)
                .and_modify(|score: &mut u32| *score = (*score).max(count / cost))
                .or_insert(count / cost);
        }
    };
    for i in 0..chars.len() {
        let mut edited = chars.clone();
        if i > 0 && chars[i - 1] != chars[i] {
            edited.swap(i - 1, i);
            consider(edited.iter().collect(), 1);
            edited.swap(i - 1, i);
        }
        if i > 0 && chars[i - 1] == chars[i] {
            edited.remove(i);
            consider(edited.iter().collect(), 1);
            edited.insert(i, chars[i]);
        }
        for accent in match chars[i] {
            'a' => "ą",
            'c' => "ć",
            'e' => "ę",
            'l' => "ł",
            'n' => "ń",
            'o' => "ó",
            's' => "ś",
            'z' => "źż",
            _ => "",
        }
        .chars()
        {
            edited[i] = accent;
            consider(edited.iter().collect(), 1);
        }
        // Missing vowel in a longer word. Require stronger corpus evidence.
        if chars.len() >= 5 {
            edited[i] = chars[i];
            edited.insert(i, 'a');
            for vowel in "aeiouy".chars() {
                edited[i] = vowel;
                consider(edited.iter().collect(), 5);
            }
        }
    }
    let mut ranked: Vec<_> = candidates.into_iter().collect();
    ranked.sort_unstable_by_key(|(_, score)| std::cmp::Reverse(*score));
    let (word, score) = ranked.first()?;
    if ranked
        .get(1)
        .is_some_and(|(_, next)| *score < next.saturating_mul(5))
    {
        return None;
    }
    Some(word.clone())
}

fn stop(word: &str) -> bool {
    word.chars().count() < 4
        || "bardzo także również tylko jednak nawet potem teraz wtedy dlatego jeszcze zawsze nigdy można trzeba warto mieć być zrobić robić oraz albo więc który jaki taki swój jego wiele mało dużo więcej mniej jeden drugi pierwszy ostatni sam rzecz ktoś coś wszystko każdy żaden tutaj tamten według między przez mimo wobec dzięki ponad około podczas często znów czyli".split_ascii_whitespace().any(|w| w == word)
}

struct Token<'a> {
    word: &'a str,
    lower: String,
    block: usize,
    offset: usize,
    entries: Vec<(&'a str, &'a str)>,
}

pub fn repetitions(slices: &[Slice]) -> Vec<Hint> {
    load();
    let lexicon = LEXICON.get().expect(DATA);
    let spelling = SPELLING.get().expect(DATA);
    let mut tokens = Vec::new();
    for slice in slices {
        for (range, word) in words(&slice.text) {
            let lower = word.to_lowercase();
            // Ignore acronyms, mixed case, and capitalized proper names within a sentence.
            let plain_case = word == lower
                || (word.chars().skip(1).all(char::is_lowercase)
                    && ((slice.start == 0 && slice.text[..range.start].trim().is_empty())
                        || slice.text[..range.start]
                            .trim_end()
                            .ends_with(['.', '!', '?']))
                    && spelling.frequency(&lower).unwrap_or(0) >= 25);
            let entries = if plain_case
                && !stop(&lower)
                && spelling.frequency(&lower).unwrap_or(0) < 70_000
                && prose_token(&slice.text, &range)
            {
                lexicon
                    .analysis
                    .lookup(&lower)
                    .filter_map(|row| row.split_once('\t'))
                    .filter(|(lemma, _)| !stop(lemma))
                    .take(20)
                    .collect()
            } else {
                Vec::new()
            };
            tokens.push(Token {
                word,
                lower,
                block: slice.block,
                offset: slice.start + range.start,
                entries,
            });
        }
    }

    let mut last_seen = HashMap::new();
    let mut hints = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let mut repeated = HashSet::new();
        for &(lemma, tag) in &token.entries {
            let key = (lemma, pos(tag));
            if let Some(previous) = last_seen.insert(key, i)
                && (1..=42).contains(&(i - previous))
                && token.block.saturating_sub(tokens[previous].block) <= 2
            {
                repeated.insert(key);
            }
        }
        if repeated.is_empty() || hints.len() == 16 {
            continue;
        }
        let context = &tokens[i.saturating_sub(6)..(i + 7).min(tokens.len())];
        let previous = i
            .checked_sub(1)
            .and_then(|p| tokens.get(p))
            .filter(|p| p.block == token.block);
        let next = tokens.get(i + 1).filter(|n| n.block == token.block);
        let choices = lexicon.synonyms(token, context, previous, next, &repeated, spelling);
        if !choices.is_empty() {
            hints.push(Hint {
                block: token.block,
                range: token.offset..token.offset + token.word.len(),
                original: token.word.to_owned(),
                choices,
                kind: Kind::Repetition,
            });
        }
    }
    hints
}

fn pos(tag: &str) -> &str {
    match tag.split(':').next().unwrap_or_default() {
        "subst" => "n",
        "adj" => "a",
        "adv" => "r",
        _ => "v",
    }
}

fn governed_cases(word: &str) -> &[&str] {
    match word {
        "do" | "od" | "bez" | "dla" | "według" | "wobec" | "podczas" | "mimo" | "obok" => &["gen"],
        "przez" | "poprzez" => &["acc"],
        "ku" | "dzięki" | "wbrew" => &["dat"],
        "o" => &["loc", "acc"],
        "w" | "na" | "po" => &["loc", "acc"],
        "z" | "ze" => &["inst", "gen"],
        "nad" | "pod" | "przed" | "między" => &["inst", "acc"],
        _ => &[],
    }
}

fn prefix(word: &str) -> &str {
    word.char_indices().nth(5).map_or(word, |(i, _)| &word[..i])
}

impl Lexicon {
    fn synonyms(
        &self,
        token: &Token,
        context: &[Token],
        previous: Option<&Token>,
        next: Option<&Token>,
        repeated: &HashSet<(&str, &str)>,
        spelling: &Table,
    ) -> Vec<String> {
        let cases = previous.map_or(&[][..], |p| governed_cases(&p.lower));
        let agreement = [previous, next].into_iter().flatten().any(|t| {
            t.entries.iter().any(|(_, tag)| pos(tag) == "a")
                || [
                    "ten", "ta", "to", "tego", "tej", "tym", "tę", "mój", "moje", "nasz", "nasza",
                    "swoje", "swój", "naszego",
                ]
                .contains(&t.lower.as_str())
        });
        let mut candidates = HashMap::new();
        for &(lemma, tag) in &token.entries {
            if !repeated.contains(&(lemma, pos(tag))) {
                continue;
            }
            for row in self.senses.lookup(lemma).take(30) {
                let Some((part, data)) = row.split_once('\t') else {
                    continue;
                };
                if part != pos(tag) {
                    continue;
                }
                let (group, gloss) = data.split_once('\t').unwrap_or((data, ""));
                let relevance = words(gloss)
                    .filter(|(_, key)| {
                        !stop(key)
                            && context
                                .iter()
                                .any(|w| w.lower != token.lower && prefix(&w.lower) == prefix(key))
                    })
                    .take(4)
                    .count() as u32;
                for synonym in group.split(' ').filter(|s| *s != lemma) {
                    for row in self.inflection.lookup(synonym) {
                        let Some((other_tag, form)) = row.split_once('\t') else {
                            continue;
                        };
                        let Some(compatibility) = compatible(tag, other_tag, cases, agreement)
                        else {
                            continue;
                        };
                        let frequency = spelling.frequency(form).unwrap_or(0);
                        if form == token.lower
                            || frequency < 3
                            || context.iter().any(|t| t.lower == form)
                        {
                            continue;
                        }
                        let score = relevance * 20 + compatibility + frequency.ilog2();
                        candidates
                            .entry((synonym, form))
                            .and_modify(|s: &mut u32| *s = (*s).max(score))
                            .or_insert(score);
                    }
                }
            }
        }
        let mut ranked: Vec<_> = candidates.into_iter().collect();
        ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut used_lemmas = HashSet::new();
        let mut used_forms = HashSet::new();
        ranked
            .into_iter()
            .filter(|&((lemma, form), _)| used_lemmas.insert(lemma) && used_forms.insert(form))
            .take(4)
            .map(|((_, form), _)| {
                if token.word.starts_with(char::is_uppercase) {
                    let mut chars = form.chars();
                    return chars
                        .next()
                        .into_iter()
                        .flat_map(char::to_uppercase)
                        .chain(chars)
                        .collect();
                }
                form.to_owned()
            })
            .collect()
    }
}

fn overlap(a: &str, b: &str) -> bool {
    a.split('.')
        .any(|value| b.split('.').any(|other| other == value))
}

fn compatible(source: &str, target: &str, cases: &[&str], agreement: bool) -> Option<u32> {
    let mut a = source.split(':');
    let mut b = target.split(':');
    let flexeme = a.next()?;
    if b.next()? != flexeme {
        return None;
    }
    if flexeme == "adv" {
        return (a.eq(b)).then_some(8);
    }
    if !matches!(flexeme, "subst" | "adj") {
        return a.zip(b).all(|(a, b)| overlap(a, b)).then_some(8);
    }
    let (number, target_number) = (a.next()?, b.next()?);
    if !overlap(number, target_number) {
        return None;
    }
    let (case, target_case) = (a.next()?, b.next()?);
    // If the original is ambiguous, only offer a substitute that preserves
    // all plausible readings narrowed by a governing preposition.
    let plausible = |value: &str| {
        if cases.is_empty() {
            value != "voc" || case == "voc"
        } else {
            cases.contains(&value)
        }
    };
    let mut readings = case.split('.').filter(|value| plausible(value)).peekable();
    readings.peek()?;
    if !readings.all(|value| target_case.split('.').any(|other| other == value)) {
        return None;
    }
    let same_gender = overlap(a.next()?, b.next()?);
    if (agreement || flexeme == "adj") && !same_gender || !a.zip(b).all(|(a, b)| overlap(a, b)) {
        return None;
    }
    Some(if same_gender { 10 } else { 3 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrects_high_confidence_typos_but_keeps_dictionary_words() {
        load();
        assert_eq!(correction("techinka").as_deref(), Some("technika"));
        assert_eq!(correction("wogóle"), None); // two words are outside spellcheck
        assert_eq!(correction("nei").as_deref(), Some("nie"));
        assert_eq!(correction("może"), None);
        assert_eq!(correction("Warszawa"), None);
    }

    #[test]
    fn finds_inflected_repetitions_with_a_matching_case() {
        let slices = [
            Slice {
                block: 1,
                start: 17,
                text: "Omówiliśmy pomysł na warsztaty.".into(),
            },
            Slice {
                block: 2,
                start: 0,
                text: "Wrócimy do pomysłu podczas spotkania.".into(),
            },
        ];
        let hints = repetitions(&slices);
        let hint = hints
            .iter()
            .find(|h| h.original == "pomysłu")
            .expect("repeat");
        assert_eq!(hint.block, 2);
        assert_eq!(&slices[1].text[hint.range.clone()], "pomysłu");
        assert!(hint.choices.iter().any(|s| s == "konceptu"), "{hint:?}");
        assert!(!hint.choices.iter().any(|s| s == "koncepcja" || s == "idea"));
    }

    #[test]
    fn ignores_function_words_acronyms_and_identifiers() {
        let slices = [Slice {
            block: 0,
            start: 0,
            text: "Jednak projekt_id jest tutaj, a projekt_id jest tam. GPS i GPS. Można i można."
                .into(),
        }];
        assert!(repetitions(&slices).is_empty());
    }
}
