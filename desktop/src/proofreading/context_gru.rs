use super::{Hint, Kind, Slice, prose_token, words};
use blake2::{Blake2b, Digest, digest::consts::U8};
use flate2::read::GzDecoder;
use half::f16;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::ops::Range;
use std::sync::OnceLock;

const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyząćęłńóśźż";
const START: usize = 1;
const END: usize = 2;
const UNKNOWN: usize = 3;
const VOCAB: usize = 39;
const EMBED: usize = 48;
const HIDDEN: usize = 128;
const GATES: usize = HIDDEN * 3;
const MAX_WORD: usize = 26;
const MAX_CONTEXT: usize = 44;
const FILTER_BYTES: usize = 1 << 23;
const CONFUSIONS: [(&str, &str); 7] = [
    ("może", "morze"),
    ("każe", "karze"),
    ("lód", "lud"),
    ("bóg", "buk"),
    ("waży", "warzy"),
    ("hart", "chart"),
    ("hełm", "chełm"),
];

static MODEL: OnceLock<Model> = OnceLock::new();

pub(super) fn load() {
    MODEL.get_or_init(Model::load);
}

pub(super) fn protects(word: &str) -> bool {
    MODEL.get().is_some_and(|model| model.valid_form(word))
}

#[derive(Deserialize)]
struct Tensor {
    dtype: String,
    shape: Vec<usize>,
    data_offsets: [usize; 2],
}

struct Gru {
    input: Vec<f32>,
    recurrent: Vec<f32>,
    bias: Vec<f32>,
}

fn dot(x: &[f32], y: &[f32]) -> f32 {
    x.iter().zip(y).map(|(a, b)| a * b).sum()
}

#[cfg(target_os = "macos")]
#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn cblas_sgemv(
        layout: i32,
        transpose: i32,
        rows: i32,
        columns: i32,
        alpha: f32,
        matrix: *const f32,
        stride: i32,
        input: *const f32,
        input_stride: i32,
        beta: f32,
        output: *mut f32,
        output_stride: i32,
    );
}

fn project<const N: usize, const M: usize>(
    matrix: &[f32],
    input: &[f32; N],
    bias: &[f32],
) -> [f32; M] {
    #[cfg(target_os = "macos")]
    {
        const ROW_MAJOR: i32 = 101;
        const NO_TRANSPOSE: i32 = 111;
        assert_eq!(matrix.len(), M * N);
        let mut output: [f32; M] = bias.try_into().expect("Invalid bias shape");
        // The row-major matrix and both vectors occupy their full, disjoint slices.
        unsafe {
            cblas_sgemv(
                ROW_MAJOR,
                NO_TRANSPOSE,
                M as i32,
                N as i32,
                1.0,
                matrix.as_ptr(),
                N as i32,
                input.as_ptr(),
                1,
                1.0,
                output.as_mut_ptr(),
                1,
            );
        }
        output
    }
    #[cfg(not(target_os = "macos"))]
    std::array::from_fn(|i| dot(&matrix[i * N..][..N], input) + bias[i])
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl Gru {
    fn step(&self, token: usize, state: &mut [f32; HIDDEN]) {
        let input = &self.input[token * GATES..][..GATES];
        let recurrent: [f32; GATES] = project(&self.recurrent, state, &self.bias);
        // PyTorch GRU gate order: reset, update, candidate.
        for (i, old) in state.iter_mut().enumerate() {
            let reset = sigmoid(input[i] + recurrent[i]);
            let update = sigmoid(input[HIDDEN + i] + recurrent[HIDDEN + i]);
            let candidate = (input[2 * HIDDEN + i] + reset * recurrent[2 * HIDDEN + i]).tanh();
            *old = (1.0 - update) * candidate + update * *old;
        }
    }

    fn encode(&self, ids: impl Iterator<Item = usize>) -> [f32; HIDDEN] {
        let mut state = [0.0; HIDDEN];
        self.step(START, &mut state);
        for id in ids {
            self.step(id, &mut state);
        }
        state
    }
}

struct Model {
    context: Gru,
    decoder: Gru,
    initial: Vec<f32>,
    initial_bias: Vec<f32>,
    output: Vec<f32>,
    output_bias: Vec<f32>,
    frequencies: HashMap<String, u32>,
    accents: HashMap<String, Vec<String>>,
    valid_forms: Vec<u8>,
}

fn letter(c: char) -> usize {
    ALPHABET
        .chars()
        .position(|a| a == c)
        .map_or(UNKNOWN, |i| i + 4)
}

fn unaccent(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c => c,
        })
        .collect()
}

impl Model {
    fn load() -> Self {
        let raw =
            include_bytes!("../../assets/proofreading/context-gru/context-gru-pl.safetensors");
        let header_len = u64::from_le_bytes(raw[..8].try_into().unwrap()) as usize;
        let (header, data) = raw[8..].split_at(header_len);
        let tensors: HashMap<String, serde_json::Value> = serde_json::from_slice(header).unwrap();
        let tensor = |name: &str, shape: &[usize]| -> Vec<f32> {
            let spec: Tensor = serde_json::from_value(tensors[name].clone()).unwrap();
            assert_eq!(spec.dtype, "F16");
            assert_eq!(spec.shape, shape);
            let [from, to] = spec.data_offsets;
            assert_eq!(to - from, shape.iter().product::<usize>() * 2);
            data[from..to]
                .chunks_exact(2)
                .map(|pair| f16::from_le_bytes([pair[0], pair[1]]).to_f32())
                .collect()
        };
        let embedding = tensor("embedding.weight", &[VOCAB, EMBED]);
        let gru = |prefix| {
            let weights = tensor(&format!("{prefix}.weight_ih_l0"), &[GATES, EMBED]);
            let bias = tensor(&format!("{prefix}.bias_ih_l0"), &[GATES]);
            let mut input = Vec::with_capacity(VOCAB * GATES);
            for embed in embedding.chunks_exact(EMBED) {
                for (i, weight) in weights.chunks_exact(EMBED).enumerate() {
                    input.push(dot(weight, embed) + bias[i]);
                }
            }
            Gru {
                input,
                recurrent: tensor(&format!("{prefix}.weight_hh_l0"), &[GATES, HIDDEN]),
                bias: tensor(&format!("{prefix}.bias_hh_l0"), &[GATES]),
            }
        };
        let frequencies: HashMap<String, u32> = serde_json::from_reader(GzDecoder::new(
            include_bytes!("../../assets/proofreading/context-gru/lexicon.json.gz").as_slice(),
        ))
        .unwrap();
        let mut accents: HashMap<String, Vec<String>> = HashMap::new();
        for word in frequencies.keys() {
            let plain = unaccent(word);
            if &plain != word {
                accents.entry(plain).or_default().push(word.clone());
            }
        }
        let mut valid_forms = Vec::with_capacity(FILTER_BYTES);
        GzDecoder::new(
            include_bytes!("../../assets/proofreading/context-gru/valid-forms.gz").as_slice(),
        )
        .read_to_end(&mut valid_forms)
        .unwrap();
        assert_eq!(valid_forms.len(), FILTER_BYTES);

        Self {
            context: gru("context"),
            decoder: gru("decoder"),
            initial: tensor("initial_state.weight", &[HIDDEN, HIDDEN * 2]),
            initial_bias: tensor("initial_state.bias", &[HIDDEN]),
            output: tensor("output.weight", &[VOCAB, HIDDEN]),
            output_bias: tensor("output.bias", &[VOCAB]),
            frequencies,
            accents,
            valid_forms,
        }
    }

    fn known(&self, word: &str) -> bool {
        self.frequencies.contains_key(word) || self.valid_form(word)
    }

    fn valid_form(&self, word: &str) -> bool {
        let hash = Blake2b::<U8>::digest(word.as_bytes());
        let first = u32::from_le_bytes(hash[..4].try_into().unwrap()) as usize;
        let stride = u32::from_le_bytes(hash[4..].try_into().unwrap()) as usize | 1;
        (0_usize..3).all(|i| {
            let bit = first.wrapping_add(i.wrapping_mul(stride)) & (FILTER_BYTES * 8 - 1);
            self.valid_forms[bit / 8] & (1 << (bit % 8)) != 0
        })
    }

    fn accent_variants<'a>(&'a self, word: &'a str) -> impl Iterator<Item = &'a String> {
        self.accents
            .get(&unaccent(word))
            .into_iter()
            .flatten()
            .filter(move |candidate| {
                candidate.as_str() != word
                    && word
                        .chars()
                        .zip(candidate.chars())
                        .all(|(from, to)| from.is_ascii() || from == to)
            })
    }

    fn candidates(&self, word: &str, known: bool) -> Vec<(String, f32)> {
        if known {
            return CONFUSIONS
                .iter()
                .filter_map(|&(a, b)| {
                    let other = if word == a {
                        b
                    } else if word == b {
                        a
                    } else {
                        return None;
                    };
                    self.frequencies
                        .contains_key(other)
                        .then(|| (other.to_owned(), 1.0))
                })
                .collect();
        }
        let mut edits = HashSet::new();
        let mut check = |value: String| {
            if value != word && self.frequencies.contains_key(&value) {
                edits.insert(value);
            }
        };
        let chars: Vec<_> = word.chars().collect();
        for i in 0..=chars.len() {
            let mut edit = chars.clone();
            if i < chars.len() {
                edit.remove(i);
                check(edit.iter().collect());
                edit.insert(i, chars[i]);
                if i + 1 < chars.len() {
                    edit.swap(i, i + 1);
                    check(edit.iter().collect());
                    edit.swap(i, i + 1);
                }
                for c in ALPHABET.chars() {
                    edit[i] = c;
                    check(edit.iter().collect());
                }
                edit[i] = chars[i];
            }
            edit.insert(i, 'a');
            for c in ALPHABET.chars() {
                edit[i] = c;
                check(edit.iter().collect());
            }
        }
        let accents = self.accent_variants(word);
        let mut candidates: HashMap<_, _> = edits.into_iter().map(|word| (word, 1.0_f32)).collect();
        for accented in accents {
            candidates.insert(accented.clone(), 0.6);
        }
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_unstable_by(|(a, da), (b, db)| {
            da.total_cmp(db)
                .then_with(|| self.frequencies[b].cmp(&self.frequencies[a]))
                .then_with(|| a.cmp(b))
        });
        candidates.truncate(12);
        candidates
    }

    fn score(&self, initial: [f32; HIDDEN], word: &str, distance: f32) -> f32 {
        let mut state = initial;
        let mut input = START;
        let mut sum = 0.0;
        let mut count = 0;
        for target in word.chars().map(letter).chain(std::iter::once(END)) {
            self.decoder.step(input, &mut state);
            let logits: [f32; VOCAB] = project(&self.output, &state, &self.output_bias);
            let max = logits.into_iter().fold(f32::NEG_INFINITY, f32::max);
            let normalizer = logits
                .into_iter()
                .map(|v| (v - max).exp())
                .sum::<f32>()
                .ln();
            sum += logits[target] - max - normalizer;
            count += 1;
            input = target;
        }
        sum / count as f32
            + 0.07 * (self.frequencies.get(word).copied().unwrap_or(0) as f32).ln_1p()
            - 0.12 * distance
    }

    fn suggest(&self, sentence: &[String], index: usize, automatic: bool) -> Option<String> {
        let word = &sentence[index];
        let known = self.known(word);
        if automatic && (known || word.chars().count() < 5 || sentence.len() < 2) {
            return None;
        }
        let mut accents = self.accent_variants(word);
        if !known
            && let Some(candidate) = accents.next()
            && accents.next().is_none()
            && word
                .chars()
                .zip(candidate.chars())
                .filter(|(a, b)| a != b)
                .count()
                >= 2
            && self.frequencies[candidate] >= 3
        {
            return Some(candidate.clone());
        }
        let candidates = self.candidates(word, known);
        if candidates.is_empty() {
            return None;
        }
        let left = sentence[index.saturating_sub(3)..index].join(" ");
        let mut left_ids: Vec<_> = left.chars().rev().take(MAX_CONTEXT).map(letter).collect();
        left_ids.reverse();
        let right = sentence[index + 1..(index + 4).min(sentence.len())].join(" ");
        let right_ids: Vec<_> = right.chars().take(MAX_CONTEXT).map(letter).collect();
        let left = self.context.encode(left_ids.into_iter());
        let right = self.context.encode(right_ids.into_iter().rev());
        let state = std::array::from_fn(|i| {
            let row = &self.initial[i * 2 * HIDDEN..][..(2 * HIDDEN)];
            (dot(&row[..HIDDEN], &left) + dot(&row[HIDDEN..], &right) + self.initial_bias[i]).tanh()
        });
        let mut best = (self.score(state, word, 0.0), None);
        let mut runner_up = f32::NEG_INFINITY;
        for (candidate, distance) in candidates {
            let score = self.score(state, &candidate, distance);
            if score > best.0 {
                runner_up = best.0;
                best = (score, Some(candidate));
            } else {
                runner_up = runner_up.max(score);
            }
        }
        let margin = if automatic || known { 0.24 } else { 0.10 };
        (best.0 - runner_up >= margin).then_some(best.1).flatten()
    }
}

fn code_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut ticks = text.match_indices('`').peekable();
    let mut open = None;
    while let Some((start, _)) = ticks.next() {
        let mut end = start + 1;
        while ticks.peek().is_some_and(|(next, _)| *next == end) {
            end += 1;
            ticks.next();
        }
        let width = end - start;
        match open {
            None => open = Some((start, width)),
            Some((from, delimiter)) if width == delimiter => {
                spans.push(from..end);
                open = None;
            }
            _ => {}
        }
    }
    if let Some((from, _)) = open {
        spans.push(from..text.len());
    }
    spans
}

pub fn contextual_correction(text: &str, range: Range<usize>) -> Option<String> {
    let model = MODEL.get()?;
    let word = text.get(range.clone())?;
    if !(5..=MAX_WORD).contains(&word.chars().count())
        || !word.chars().all(|c| ALPHABET.contains(c))
        || !prose_token(text, &range)
        || model.known(word)
        || code_spans(text)
            .iter()
            .any(|span| span.contains(&range.start))
    {
        return None;
    }
    let start = text[..range.start]
        .rfind(['.', '!', '?', '\n'])
        .map_or(0, |i| i + 1);
    let end = text[range.end..]
        .find(['.', '!', '?', '\n'])
        .map_or(text.len(), |i| range.end + i);
    let tokens: Vec<_> = words(&text[start..end]).collect();
    let index = tokens.iter().position(|(token, _)| {
        start + token.start == range.start && start + token.end == range.end
    })?;
    let left = index.saturating_sub(3);
    let right = (index + 4).min(tokens.len());
    let sentence: Vec<_> = tokens[left..right]
        .iter()
        .map(|(_, token)| token.to_lowercase())
        .collect();
    model.suggest(&sentence, index - left, true)
}

pub fn spelling(slices: &[Slice]) -> Vec<Hint> {
    load();
    let model = MODEL.get().unwrap();
    let mut hints = Vec::new();
    for slice in slices {
        let code = code_spans(&slice.text);
        let mut offset = slice.start;
        for text in slice.text.split_inclusive(['.', '!', '?', '\n']) {
            let tokens: Vec<_> = words(text).collect();
            let sentence: Vec<_> = tokens.iter().map(|(_, word)| word.to_lowercase()).collect();
            for (i, (range, word)) in tokens.into_iter().enumerate() {
                // Check against the original slice, where URLs and identifiers still have their full boundaries.
                let local = offset - slice.start + range.start..offset - slice.start + range.end;
                if !(3..=MAX_WORD).contains(&word.chars().count())
                    || !word.chars().all(|c| ALPHABET.contains(c))
                    || !prose_token(&slice.text, &local)
                    || code.iter().any(|span| span.contains(&local.start))
                {
                    continue;
                }
                if let Some(choice) = model.suggest(&sentence, i, false) {
                    hints.push(Hint {
                        block: slice.block,
                        range: offset + range.start..offset + range.end,
                        original: word.to_owned(),
                        choices: vec![choice],
                        kind: Kind::Spelling,
                    });
                    if hints.len() == 12 {
                        return hints;
                    }
                }
            }
            offset += text.len();
        }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_fixes_clear_technical_typos_but_only_suggests_real_word_swaps() {
        load();
        let correct = |text: &str, word: &str| {
            let start = text.find(word).unwrap();
            contextual_correction(text, start..start + word.len())
        };
        assert_eq!(
            correct("zmierzyć częstotliwosc ", "częstotliwosc").as_deref(),
            Some("częstotliwość")
        );
        assert_eq!(
            correct("ustaw oscylokop ", "oscylokop").as_deref(),
            Some("oscyloskop")
        );
        assert_eq!(correct("jutro morze padać", "morze"), None);
        assert_eq!(correct("sprawdź `kod oscylokop test`", "oscylokop"), None);
    }

    #[test]
    fn trained_model_uses_context_and_preserves_known_forms() {
        let text = "Notatka: impednacja zależy od częstotliwości. jutro morze padać przez cały dzień. Kondensator, wyznaczeniem, `let impednacja = 1`.";
        let hints = spelling(&[Slice {
            block: 7,
            start: 5,
            text: text.to_owned(),
        }]);
        assert!(
            hints
                .iter()
                .any(|hint| hint.original == "impednacja" && hint.choices == ["impedancja"])
        );
        assert!(
            hints
                .iter()
                .any(|hint| hint.original == "morze" && hint.choices == ["może"])
        );
        assert_eq!(hints.len(), 2);
        for hint in hints {
            assert_eq!(hint.block, 7);
            assert_eq!(
                &text[hint.range.start - 5..hint.range.end - 5],
                hint.original
            );
        }
    }
}
