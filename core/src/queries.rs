use crate::model::{Content, Id};
use anyhow::{Result, anyhow, ensure};
use chrono::{Datelike, Months, NaiveDate};
use grep_matcher::Matcher;
use grep_regex::RegexMatcherBuilder;
use serde_json::{Value, json};
use std::sync::Arc;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ł' { 'l' } else { c })
        .collect()
}

#[derive(Clone, Copy)]
enum Period {
    Days(i64),
    Months(u32),
}

#[derive(Clone, Copy)]
struct Event {
    start: NaiveDate,
    repeat: Option<Period>,
    line: usize,
    column: usize,
    length: usize,
}

impl Event {
    fn parse(input: &str, line: usize, column: usize) -> Option<Self> {
        let (day, rule) = input
            .split_once('|')
            .map_or((input, None), |(a, b)| (a, Some(b)));
        if day.len() != 10 {
            return None;
        }
        let start = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
        let repeat = if let Some(rule) = rule {
            let (num, unit) = rule.split_at_checked(rule.len().checked_sub(1)?)?;
            if num.len() > 3 || num.starts_with('0') || !num.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let every: u32 = num.parse().ok()?;
            if !(1..=365).contains(&every) {
                return None;
            }
            Some(match unit {
                "d" => Period::Days(every.into()),
                "w" => Period::Days((every * 7).into()),
                "m" => Period::Months(every),
                _ => return None,
            })
        } else {
            None
        };
        Some(Self {
            start,
            repeat,
            line,
            column,
            length: input.len() + 3,
        })
    }

    fn occurs(self, day: NaiveDate) -> bool {
        if day < self.start {
            return false;
        }
        match self.repeat {
            None => day == self.start,
            Some(Period::Days(n)) => (day - self.start).num_days() % n == 0,
            Some(Period::Months(n)) => {
                let delta = ((day.year() - self.start.year()) * 12 + day.month() as i32
                    - self.start.month() as i32) as u32;
                // Always derive from the anchor, never add months to a clamped date.
                delta.is_multiple_of(n)
                    && self.start.checked_add_months(Months::new(delta)) == Some(day)
            }
        }
    }
}

pub struct Indexed {
    pub revision: Id,
    pub content: Arc<Content>,
    lines: Vec<String>,
    events: Vec<Event>,
}
impl Indexed {
    pub fn new(revision: Id, content: Arc<Content>) -> Self {
        let mut events = vec![];
        let lines = std::iter::once(content.title.as_str())
            .chain(content.body.lines())
            .enumerate()
            .map(|(line, text)| {
                let mut last = 0;
                let mut column = 0;
                for (offset, _) in text.match_indices("@{") {
                    column += text[last..offset].encode_utf16().count();
                    last = offset;
                    // Bound the lookahead even for malformed, unclosed markers.
                    let tail = &text[offset + 2..];
                    if let Some(end) = tail.bytes().take(16).position(|b| b == b'}') {
                        events.extend(Event::parse(&tail[..end], line, column));
                    }
                }
                fold(text)
            })
            .collect();
        Self {
            revision,
            content,
            lines,
            events,
        }
    }
    fn text(&self, line: usize) -> &str {
        if line == 0 {
            &self.content.title
        } else {
            self.content.body.lines().nth(line - 1).unwrap_or_default()
        }
    }
}

pub fn search<'a>(notes: impl Iterator<Item = (Id, &'a Indexed)>, query: &str) -> Result<Value> {
    // Run ripgrep's matcher over the in-memory projection, never a plaintext
    // scratch file. Literal mode is the default (e.g. "C++", "[x]", dates).
    let raw = query.trim();
    let regex = raw.strip_prefix("re:");
    let normalized = fold(raw);
    let pattern = regex.unwrap_or(&normalized);
    let matcher = RegexMatcherBuilder::new()
        .fixed_strings(regex.is_none())
        .case_insensitive(regex.is_some())
        .size_limit(2 * 1024 * 1024)
        .dfa_size_limit(2 * 1024 * 1024)
        .build(pattern)
        .map_err(|_| anyhow!("Invalid or too complex search pattern"))?;
    let tokens: Vec<_> = normalized.split_whitespace().collect();
    let mut hits = Vec::new();
    for (id, n) in notes {
        let original = std::iter::once(n.content.title.as_str()).chain(n.content.body.lines());
        for (line, (text, source)) in n.lines.iter().zip(original).enumerate() {
            let target = if regex.is_some() { source } else { text };
            let score = if pattern.is_empty() {
                if line > 0 {
                    break;
                }
                0
            } else if let Some(found) = matcher
                .find(target.as_bytes())
                .map_err(|_| anyhow!("Search failed"))?
            {
                found.start().min(500)
            } else if regex.is_none()
                && tokens.len() > 1
                && tokens.iter().all(|word| text.contains(word))
            {
                600
            } else if regex.is_none() && tokens.len() == 1 {
                // Telescope-style abbreviations. Prefer consecutive letters and
                // earlier matches, after exact matches and unordered words.
                let mut letters = normalized.chars();
                let mut wanted = letters.next();
                let mut first = 0;
                let mut gaps = 0;
                let mut matched = false;
                for (offset, ch) in text.chars().enumerate() {
                    if Some(ch) == wanted {
                        if !matched {
                            first = offset;
                            matched = true;
                        }
                        wanted = letters.next();
                        if wanted.is_none() {
                            break;
                        }
                    } else if matched {
                        gaps += 1;
                    }
                }
                if wanted.is_some() {
                    continue;
                }
                700 + gaps * 2 + first.min(500)
            } else {
                continue;
            };
            hits.push((score + if line == 0 { 0 } else { 10 }, id, line, source));
            if hits.len() >= 1000 {
                hits.sort_by_key(|h| h.0);
                hits.truncate(200);
            }
        }
    }
    hits.sort_by_key(|h| h.0);
    Ok(Value::Array(
        hits.into_iter()
            .take(200)
            .map(|(_, id, line, text)| {
                json!({
                    "id":id,"line":line,"text":text
                })
            })
            .collect(),
    ))
}

pub fn calendar<'a>(notes: impl Iterator<Item = (Id, &'a Indexed)>, month: &str) -> Result<Value> {
    ensure!(month.len() == 7, "Expected YYYY-MM");
    let first = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")?;
    let mut hits = vec![];
    for (id, n) in notes {
        for event in &n.events {
            for date in first.iter_days().take_while(|d| d.month() == first.month()) {
                if event.occurs(date) {
                    ensure!(hits.len() < 20000, "Too many dates in one month");
                    hits.push((date, id, event, n));
                }
            }
        }
    }
    hits.sort_by_key(|h| h.0);
    Ok(Value::Array(
        hits.into_iter()
            .map(|(date, id, event, n)| {
                json!({
                    "id":id,"line":event.line,"column":event.column,"length":event.length,
                    "date":date.to_string(),"text":n.text(event.line)
                })
            })
            .collect(),
    ))
}
