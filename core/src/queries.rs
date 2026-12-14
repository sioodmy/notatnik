use crate::model::{Content, Id, Media};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Datelike, Months, NaiveDate};
use grep_matcher::Matcher;
use grep_regex::RegexMatcherBuilder;
use serde_json::{Value, json};
use std::sync::Arc;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ł' { 'l' } else { c })
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) enum Period {
    Days(i64),
    Months(u32),
}

#[derive(Clone, Copy)]
pub(crate) struct Event {
    pub(crate) start: NaiveDate,
    pub(crate) repeat: Option<Period>,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) length: usize,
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

    pub(crate) fn occurs(self, day: NaiveDate) -> bool {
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

pub(crate) struct IndexedPdfPage {
    pub(crate) page: u32,
    pub(crate) text: String,
    pub(crate) folded: String,
}

pub(crate) struct IndexedPdf {
    pub(crate) media_id: String,
    pub(crate) title: String,
    pub(crate) folded_title: String,
    pub(crate) total_pages: u32,
    pub(crate) pages: Vec<IndexedPdfPage>,
    pub(crate) body_line: usize,
}

pub(crate) struct IndexedSheet {
    pub(crate) media_id: String,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) folded: String,
    pub(crate) body_line: usize,
}

pub(crate) struct IndexedAudio {
    pub(crate) media_id: String,
    pub(crate) title: String,
    pub(crate) transcript: String,
    pub(crate) folded: String,
    pub(crate) body_line: usize,
}

fn find_media_line(body: &str, media_id: &str) -> usize {
    let marker = format!("!{{{media_id}}}");
    body.lines()
        .enumerate()
        .find(|(_, line)| line.trim() == marker)
        .map_or(0, |(idx, _)| idx + 1)
}

fn extract_sheet_text(media: &Media) -> String {
    let Some(scene_file) = media.files.first() else {
        return String::new();
    };
    let Ok(bytes) = STANDARD.decode(scene_file.data.as_bytes()) else {
        return String::new();
    };
    let Ok(scene) = serde_json::from_slice::<Value>(&bytes) else {
        return String::new();
    };
    let Some(elements) = scene.get("elements").and_then(Value::as_array) else {
        return String::new();
    };
    let mut parts: Vec<(f64, f64, String)> = Vec::new();
    for el in elements {
        if el
            .get("isDeleted")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let y = el.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        let x = el.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        if let Some(formula) = el
            .get("customData")
            .and_then(|c| c.get("formula"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push((y, x, formula.to_owned()));
        } else if el.get("type").and_then(Value::as_str) == Some("text")
            && let Some(text) = el
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            parts.push((y, x, text.to_owned()));
        }
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    parts
        .into_iter()
        .map(|(_, _, s)| s)
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct Indexed {
    pub revision: Id,
    pub content: Arc<Content>,
    pub(crate) lines: Vec<String>,
    pub(crate) events: Vec<Event>,
    pub(crate) pdfs: Vec<IndexedPdf>,
    pub(crate) sheets: Vec<IndexedSheet>,
    pub(crate) audio: Vec<IndexedAudio>,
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

        let mut pdfs = Vec::new();
        let mut sheets = Vec::new();
        let mut audio = Vec::new();
        for m in &content.media {
            let body_line = find_media_line(&content.body, &m.id);
            if m.kind == "pdf" {
                let extracted_opt = m.text.as_deref().map(str::to_owned).or_else(|| {
                    m.files
                        .first()
                        .and_then(|f| crate::pdf::extract_pdf_from_base64(&f.data).ok())
                        .map(|s| s.combined_text)
                });
                let pages_vec = if let Some(ref raw) = extracted_opt {
                    crate::pdf::split_pages(raw)
                        .into_iter()
                        .map(|(page, text)| IndexedPdfPage {
                            page,
                            text: text.to_owned(),
                            folded: fold(text),
                        })
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                let total_pages = m.pages.unwrap_or_else(|| pages_vec.len().max(1) as u32);
                pdfs.push(IndexedPdf {
                    media_id: m.id.clone(),
                    title: m.title.clone(),
                    folded_title: fold(&m.title),
                    total_pages,
                    pages: pages_vec,
                    body_line,
                });
            } else if m.kind == "sheet" {
                let text = extract_sheet_text(m);
                if !text.is_empty() {
                    let folded = fold(&text);
                    sheets.push(IndexedSheet {
                        media_id: m.id.clone(),
                        title: m.title.clone(),
                        text,
                        folded,
                        body_line,
                    });
                }
            } else if m.kind == "audio"
                && let Some(transcript) = m.transcript.as_deref().map(str::trim)
                && !transcript.is_empty()
            {
                audio.push(IndexedAudio {
                    media_id: m.id.clone(),
                    title: m.title.clone(),
                    transcript: transcript.to_owned(),
                    folded: fold(transcript),
                    body_line,
                });
            }
        }

        Self {
            revision,
            content,
            lines,
            events,
            pdfs,
            sheets,
            audio,
        }
    }

    pub(crate) fn text(&self, line: usize) -> &str {
        if line == 0 {
            &self.content.title
        } else {
            self.content.body.lines().nth(line - 1).unwrap_or_default()
        }
    }
}

fn excerpt_around(source: &str, needle_folded: &str, max_chars: usize) -> String {
    if source.chars().count() <= max_chars {
        return source.replace('\n', " ");
    }
    let folded = fold(source);
    let byte_hit = folded.find(needle_folded).unwrap_or(0);
    // Approximate character position cleanly on UTF-8 boundaries.
    let char_hit = folded[..byte_hit].chars().count();
    let chars: Vec<char> = source.chars().collect();
    let start = char_hit.saturating_sub(max_chars / 3);
    let end = (start + max_chars).min(chars.len());
    let mut snippet: String = chars[start..end].iter().collect();
    snippet = snippet.replace('\n', " ");
    if start > 0 {
        snippet = format!("…{snippet}");
    }
    if end < chars.len() {
        snippet.push('…');
    }
    snippet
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
    let mut hits: Vec<(usize, Id, usize, String)> = Vec::new();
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
            hits.push((
                score + if line == 0 { 0 } else { 10 },
                id,
                line,
                source.to_owned(),
            ));
            if hits.len() >= 1000 {
                hits.sort_by_key(|h| h.0);
                hits.truncate(200);
            }
        }
        // Also search attached PDF titles & extracted page text, plus sheet text!
        if !pattern.is_empty() {
            for pdf in &n.pdfs {
                let title_target = if regex.is_some() {
                    pdf.title.as_str()
                } else {
                    pdf.folded_title.as_str()
                };
                if matcher
                    .find(title_target.as_bytes())
                    .map_err(|_| anyhow!("Search failed"))?
                    .is_some()
                {
                    hits.push((25, id, pdf.body_line, format!("PDF · {}", pdf.title)));
                }
                let mut pdf_matches = 0;
                for page in &pdf.pages {
                    let target = if regex.is_some() {
                        page.text.as_str()
                    } else {
                        page.folded.as_str()
                    };
                    let matched = matcher
                        .find(target.as_bytes())
                        .map_err(|_| anyhow!("Search failed"))?
                        .is_some()
                        || (regex.is_none()
                            && tokens.len() > 1
                            && tokens.iter().all(|w| page.folded.contains(w)));
                    if matched {
                        let snippet = excerpt_around(
                            &page.text,
                            tokens.first().copied().unwrap_or(&normalized),
                            110,
                        );
                        hits.push((
                            80 + pdf_matches * 20,
                            id,
                            pdf.body_line,
                            format!("PDF · {} (str. {}): {}", pdf.title, page.page, snippet),
                        ));
                        pdf_matches += 1;
                        if pdf_matches >= 3 {
                            break;
                        }
                    }
                }
            }
            for sheet in &n.sheets {
                let target = if regex.is_some() {
                    sheet.text.as_str()
                } else {
                    sheet.folded.as_str()
                };
                if matcher
                    .find(target.as_bytes())
                    .map_err(|_| anyhow!("Search failed"))?
                    .is_some()
                    || (regex.is_none()
                        && tokens.len() > 1
                        && tokens.iter().all(|w| sheet.folded.contains(w)))
                {
                    let snippet = excerpt_around(
                        &sheet.text,
                        tokens.first().copied().unwrap_or(&normalized),
                        110,
                    );
                    hits.push((
                        90,
                        id,
                        sheet.body_line,
                        format!("{} · {}", sheet.title, snippet),
                    ));
                }
            }
            for clip in &n.audio {
                let target = if regex.is_some() {
                    clip.transcript.as_str()
                } else {
                    clip.folded.as_str()
                };
                if matcher
                    .find(target.as_bytes())
                    .map_err(|_| anyhow!("Search failed"))?
                    .is_some()
                    || (regex.is_none()
                        && tokens.len() > 1
                        && tokens.iter().all(|w| clip.folded.contains(w)))
                {
                    let snippet = excerpt_around(
                        &clip.transcript,
                        tokens.first().copied().unwrap_or(&normalized),
                        110,
                    );
                    hits.push((
                        85,
                        id,
                        clip.body_line,
                        format!("🎙 {} · {}", clip.title, snippet),
                    ));
                }
            }
        }
    }
    hits.sort_by_key(|h| h.0);
    Ok(Value::Array(
        hits.into_iter()
            .take(200)
            .map(|(_, id, line, text)| {
                json!({
                    "id": id, "line": line, "text": text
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
                    "id": id, "line": event.line, "column": event.column, "length": event.length,
                    "date": date.to_string(), "text": n.text(event.line)
                })
            })
            .collect(),
    ))
}
