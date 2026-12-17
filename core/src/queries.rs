use crate::model::{Content, Id, Media};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Datelike, Months, NaiveDate};
use grep_matcher::Matcher;
use grep_regex::RegexMatcherBuilder;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ł' { 'l' } else { c })
        .collect()
}

/// Find UTF-8 byte ranges in `source` matching `query` (diacritic-insensitive literal,
/// or `re:<regex>` case-insensitive regex via ripgrep's matcher).
pub fn find_text_matches(source: &str, query: &str) -> Vec<(usize, usize)> {
    let raw = query.trim();
    if raw.is_empty() || source.is_empty() {
        return Vec::new();
    }
    if let Some(pattern) = raw.strip_prefix("re:") {
        if pattern.is_empty() {
            return Vec::new();
        }
        let Ok(matcher) = RegexMatcherBuilder::new()
            .fixed_strings(false)
            .case_insensitive(true)
            .size_limit(1024 * 1024)
            .dfa_size_limit(1024 * 1024)
            .build(pattern)
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let bytes = source.as_bytes();
        let mut offset = 0usize;
        while offset < bytes.len() && out.len() < 512 {
            let Ok(Some(m)) = matcher.find_at(bytes, offset) else {
                break;
            };
            if m.end() <= m.start() {
                // Advance past zero-width match on a UTF-8 char boundary.
                let next = source[m.start()..].chars().next().map_or(1, char::len_utf8);
                offset = m.start() + next;
                continue;
            }
            if source.is_char_boundary(m.start()) && source.is_char_boundary(m.end()) {
                out.push((m.start(), m.end()));
            }
            offset = m.end();
        }
        return out;
    }

    // Build folded string with exact byte-offset mapping back to `source`.
    let mut folded = String::with_capacity(source.len());
    let mut map: Vec<(usize, usize)> = Vec::with_capacity(source.len());
    for (byte_idx, ch) in source.char_indices() {
        let end_idx = byte_idx + ch.len_utf8();
        for nfd_ch in ch.nfd() {
            if is_combining_mark(nfd_ch) {
                continue;
            }
            for lower in nfd_ch.to_lowercase() {
                let mapped = if lower == 'ł' { 'l' } else { lower };
                let start_f = folded.len();
                folded.push(mapped);
                for _ in start_f..folded.len() {
                    map.push((byte_idx, end_idx));
                }
            }
        }
    }
    let needle = fold(raw);
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < folded.len() && out.len() < 512 {
        let Some(rel) = folded[pos..].find(&needle) else {
            break;
        };
        let f_start = pos + rel;
        let f_end = f_start + needle.len();
        if let (Some(&(s_start, _)), Some(&(_, s_end))) = (map.get(f_start), map.get(f_end - 1)) {
            out.push((s_start, s_end));
        }
        pos = f_end;
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum Period {
    Days(i64),
    Months(u32),
}

#[derive(Clone)]
pub(crate) struct Event {
    pub(crate) start: NaiveDate,
    pub(crate) repeat: Option<Period>,
    pub(crate) time: Option<crate::time_nlp::TimeSpec>,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) length: usize,
    pub(crate) preview: Option<String>,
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
            time: None,
            line,
            column,
            length: input.len() + 3,
            preview: None,
        })
    }

    pub(crate) fn occurs(&self, day: NaiveDate) -> bool {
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
    pub(crate) title: String,
    pub(crate) folded_title: String,
    pub(crate) pages: Vec<IndexedPdfPage>,
    pub(crate) body_line: usize,
}

pub(crate) struct IndexedSheet {
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) folded: String,
    pub(crate) body_line: usize,
}

pub(crate) struct IndexedSheetMarker {
    pub(crate) media_id: String,
    pub(crate) sheet_title: String,
    pub(crate) marker_id: String,
    pub(crate) title: String,
    pub(crate) breadcrumb: String,
    pub(crate) folded_title: String,
    pub(crate) folded_breadcrumb: String,
    pub(crate) y: f64,
    pub(crate) body_line: usize,
}

pub(crate) struct IndexedAudio {
    pub(crate) title: String,
    pub(crate) transcript: String,
    pub(crate) folded: String,
    pub(crate) body_line: usize,
    pub(crate) is_text_block: bool,
}

fn extract_sheet_data(media: &Media, body_line: usize) -> (String, Vec<IndexedSheetMarker>) {
    let Some(scene_file) = media.files.first() else {
        return (String::new(), Vec::new());
    };
    let Ok(bytes) = STANDARD.decode(scene_file.data.as_bytes()) else {
        return (String::new(), Vec::new());
    };
    let Ok(scene) = serde_json::from_slice::<Value>(&bytes) else {
        return (String::new(), Vec::new());
    };

    let mut parts: Vec<(f64, f64, String)> = Vec::new();
    if let Some(elements) = scene.get("elements").and_then(Value::as_array) {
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
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let text = parts
        .into_iter()
        .map(|(_, _, s)| s)
        .collect::<Vec<_>>()
        .join("\n");

    let mut markers = Vec::new();
    if let Some(raw_markers) = scene.get("markers").and_then(Value::as_array) {
        struct RawMarker<'a> {
            id: &'a str,
            title: &'a str,
            parent_id: Option<&'a str>,
            y: f64,
        }
        let mut by_id: std::collections::HashMap<&str, RawMarker<'_>> =
            std::collections::HashMap::new();
        let mut ordered_ids: Vec<&str> = Vec::with_capacity(raw_markers.len());
        for m in raw_markers {
            let Some(id) = m
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(title) = m
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let parent_id = m
                .get("parentId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != id);
            let y = m
                .get("y")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            if !by_id.contains_key(id) {
                ordered_ids.push(id);
                by_id.insert(
                    id,
                    RawMarker {
                        id,
                        title,
                        parent_id,
                        y,
                    },
                );
            }
        }
        for id in ordered_ids {
            let m = &by_id[id];
            let mut chain: Vec<&str> = vec![m.title];
            let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
            visited.insert(m.id);
            let mut cur = m.parent_id;
            while let Some(pid) = cur {
                if !visited.insert(pid) || chain.len() >= 16 {
                    break;
                }
                if let Some(parent) = by_id.get(pid) {
                    chain.push(parent.title);
                    cur = parent.parent_id;
                } else {
                    break;
                }
            }
            chain.reverse();
            let breadcrumb = chain.join(" › ");
            let folded_title = fold(m.title);
            let folded_breadcrumb = fold(&breadcrumb);
            markers.push(IndexedSheetMarker {
                media_id: media.id.clone(),
                sheet_title: if media.title.trim().is_empty() {
                    "Kartka".to_owned()
                } else {
                    media.title.clone()
                },
                marker_id: m.id.to_owned(),
                title: m.title.to_owned(),
                breadcrumb,
                folded_title,
                folded_breadcrumb,
                y: m.y,
                body_line,
            });
        }
    }

    (text, markers)
}

pub struct Indexed {
    pub revision: Id,
    pub content: Arc<Content>,
    body_ranges: Vec<std::ops::Range<usize>>,
    media_lines: Vec<usize>,
    folded_lines: OnceLock<Vec<String>>,
    searchable_media: OnceLock<SearchableMedia>,
    pub(crate) has_variables: bool,
    pub(crate) events: Vec<Event>,
    audio: Vec<IndexedAudio>,
}

#[derive(Default)]
struct SearchableMedia {
    pdfs: Vec<IndexedPdf>,
    sheets: Vec<IndexedSheet>,
    sheet_markers: Vec<IndexedSheetMarker>,
}

impl Indexed {
    pub fn new(revision: Id, content: Arc<Content>) -> Self {
        let mut events = vec![];
        let mut body_ranges = Vec::new();
        let mut media_lines = std::collections::HashMap::new();
        std::iter::once(content.title.as_str())
            .chain(content.body.lines())
            .enumerate()
            .for_each(|(line, text)| {
                if line > 0 {
                    let start = text.as_ptr() as usize - content.body.as_ptr() as usize;
                    body_ranges.push(start..start + text.len());
                    if !content.media.is_empty()
                        && let Some(id) = text
                            .trim()
                            .strip_prefix("!{")
                            .and_then(|s| s.strip_suffix('}'))
                    {
                        media_lines.entry(id).or_insert(line);
                    }
                }
                let mut last = 0;
                let mut column = 0;
                let mut line_events = Vec::new();
                let mut tag_ranges = Vec::new();
                for (offset, _) in text.match_indices("@{") {
                    column += text[last..offset].encode_utf16().count();
                    last = offset;
                    // Bound the lookahead even for malformed, unclosed markers.
                    let tail = &text[offset + 2..];
                    if let Some(end) = tail.bytes().take(16).position(|b| b == b'}')
                        && let Some(ev) = Event::parse(&tail[..end], line, column)
                    {
                        tag_ranges.push(offset..offset + 2 + end + 1);
                        line_events.push(ev);
                    }
                }
                if !line_events.is_empty() {
                    for (matched, owner) in
                        crate::time_nlp::extract_times_for_date_tags(text, &tag_ranges)
                    {
                        if let Some(ev) = line_events.get_mut(owner)
                            && ev.time.is_none()
                        {
                            ev.time = Some(matched.spec);
                        }
                    }
                    events.extend(line_events);
                }
            });

        let media_lines: Vec<_> = content
            .media
            .iter()
            .map(|m| media_lines.get(m.id.as_str()).copied().unwrap_or(0))
            .collect();
        let mut audio = Vec::new();
        for (m, &body_line) in content.media.iter().zip(&media_lines) {
            if m.kind == "kanban" {
                if body_line != 0
                    && let Some(board) = m.text.as_deref().and_then(|text| {
                        serde_json::from_str::<crate::note_widgets::Board>(text).ok()
                    })
                {
                    for card in board.columns.into_iter().flat_map(|column| column.cards) {
                        let Some(mut event) = card
                            .date_tag
                            .as_deref()
                            .and_then(|tag| tag.strip_prefix("@{")?.strip_suffix('}'))
                            .and_then(|tag| Event::parse(tag, body_line, 0))
                        else {
                            continue;
                        };
                        let excerpt: String = card
                            .text
                            .trim()
                            .chars()
                            .take(120)
                            .map(|ch| if ch.is_ascii_whitespace() { ' ' } else { ch })
                            .collect();
                        event.length = 0;
                        event.preview = Some(if excerpt.is_empty() {
                            "Kanban".to_owned()
                        } else {
                            format!("Kanban · {excerpt}")
                        });
                        events.push(event);
                    }
                }
            } else if (m.kind == "audio" || m.kind == "transcript")
                && let Some(transcript) = m.transcript.as_deref().map(str::trim)
                && !transcript.is_empty()
            {
                let is_text_block = m.kind == "transcript";
                let badge = if is_text_block { "≡" } else { "🎙" };
                // Also extract any canonical `@{YYYY-MM-DD}` tags from voice note / transcript text
                // so spoken reminders automatically appear in the Calendar!
                for tline in transcript.lines() {
                    let clean_line = tline.trim();
                    let mut line_events = Vec::new();
                    let mut tag_ranges = Vec::new();
                    for (offset, _) in clean_line.match_indices("@{") {
                        let tail = &clean_line[offset + 2..];
                        if let Some(end) = tail.bytes().take(16).position(|b| b == b'}')
                            && let Some(mut ev) = Event::parse(&tail[..end], body_line, 0)
                        {
                            ev.length = 0;
                            let excerpt: String = clean_line.chars().take(120).collect();
                            ev.preview = Some(format!("{badge} {} · {excerpt}", m.title));
                            tag_ranges.push(offset..offset + 2 + end + 1);
                            line_events.push(ev);
                        }
                    }
                    if !line_events.is_empty() {
                        for (matched, owner) in
                            crate::time_nlp::extract_times_for_date_tags(clean_line, &tag_ranges)
                        {
                            if let Some(ev) = line_events.get_mut(owner)
                                && ev.time.is_none()
                            {
                                ev.time = Some(matched.spec);
                            }
                        }
                        events.extend(line_events);
                    }
                }
                audio.push(IndexedAudio {
                    title: m.title.clone(),
                    transcript: transcript.to_owned(),
                    folded: fold(transcript),
                    body_line,
                    is_text_block,
                });
            }
        }

        let has_variables = crate::variables::has_variables(&content.body);
        Self {
            revision,
            content,
            body_ranges,
            media_lines,
            folded_lines: OnceLock::new(),
            searchable_media: OnceLock::new(),
            has_variables,
            events,
            audio,
        }
    }

    fn searchable_media(&self) -> &SearchableMedia {
        self.searchable_media.get_or_init(|| {
            let mut media = SearchableMedia::default();
            for (m, &body_line) in self.content.media.iter().zip(&self.media_lines) {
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
                    media.pdfs.push(IndexedPdf {
                        title: m.title.clone(),
                        folded_title: fold(&m.title),
                        pages: pages_vec,
                        body_line,
                    });
                } else if m.kind == "sheet" {
                    let (text, markers) = extract_sheet_data(m, body_line);
                    if !text.is_empty() {
                        let folded = fold(&text);
                        media.sheets.push(IndexedSheet {
                            title: m.title.clone(),
                            text,
                            folded,
                            body_line,
                        });
                    }
                    media.sheet_markers.extend(markers);
                }
            }
            media
        })
    }

    fn original_lines(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.content.title.as_str()).chain(
            self.body_ranges
                .iter()
                .map(|range| &self.content.body[range.clone()]),
        )
    }

    pub(crate) fn text(&self, line: usize) -> &str {
        if line == 0 {
            &self.content.title
        } else {
            self.body_ranges
                .get(line - 1)
                .map_or("", |range| &self.content.body[range.clone()])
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

fn fuzzy_score(text: &str, needle: &str) -> Option<usize> {
    let mut letters = needle.chars();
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
        return None;
    }
    Some(700 + gaps * 2 + first.min(500))
}

struct SearchHit {
    score: usize,
    id: Id,
    line: usize,
    text: String,
    media_id: Option<String>,
    marker_id: Option<String>,
    marker_y: Option<f64>,
}

impl SearchHit {
    fn plain(score: usize, id: Id, line: usize, text: String) -> Self {
        Self {
            score,
            id,
            line,
            text,
            media_id: None,
            marker_id: None,
            marker_y: None,
        }
    }
}

const SEARCH_LIMIT: usize = 200;

#[derive(Default)]
struct SearchResults {
    hits: Vec<SearchHit>,
    cutoff: Option<usize>,
}

impl SearchResults {
    fn push(&mut self, score: usize, make_hit: impl FnOnce() -> SearchHit) {
        // Later ties cannot displace an existing result in the stable ranking.
        if self.cutoff.is_some_and(|cutoff| score >= cutoff) {
            return;
        }
        self.hits.push(make_hit());
        if self.hits.len() == SEARCH_LIMIT || self.hits.len() == 2 * SEARCH_LIMIT {
            self.hits.sort_by_key(|hit| hit.score);
            self.hits.truncate(SEARCH_LIMIT);
            self.cutoff = self.hits.last().map(|hit| hit.score);
        }
    }
}

pub fn search<'a>(
    notes: impl Iterator<Item = (Id, &'a Indexed)>,
    query: &str,
    link_search: bool,
) -> Result<Value> {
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
    let mut hits = SearchResults::default();
    for (id, n) in notes {
        let folded = (regex.is_none() && !pattern.is_empty()).then(|| {
            n.folded_lines
                .get_or_init(|| n.original_lines().map(fold).collect())
        });
        for (line, source) in n.original_lines().enumerate() {
            let target = folded.map_or(source, |lines| &lines[line]);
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
                && tokens.iter().all(|word| target.contains(word))
            {
                600
            } else if regex.is_none() && tokens.len() == 1 {
                // Telescope-style abbreviations. Prefer consecutive letters and
                // earlier matches, after exact matches and unordered words.
                let Some(s) = fuzzy_score(target, &normalized) else {
                    continue;
                };
                s
            } else {
                continue;
            };
            let score = score + if line == 0 { 0 } else { 10 };
            hits.push(score, || {
                SearchHit::plain(score, id, line, source.to_owned())
            });
        }
        // Also search attached PDF titles & extracted page text, plus sheet markers & text!
        if !link_search && !pattern.is_empty() {
            let media = n.searchable_media();
            for marker in &media.sheet_markers {
                let title_target = if regex.is_some() {
                    marker.title.as_str()
                } else {
                    marker.folded_title.as_str()
                };
                let crumb_target = if regex.is_some() {
                    marker.breadcrumb.as_str()
                } else {
                    marker.folded_breadcrumb.as_str()
                };
                let score = if let Some(found) = matcher
                    .find(title_target.as_bytes())
                    .map_err(|_| anyhow!("Search failed"))?
                {
                    Some(15 + found.start().min(200))
                } else if let Some(found) = matcher
                    .find(crumb_target.as_bytes())
                    .map_err(|_| anyhow!("Search failed"))?
                {
                    Some(35 + found.start().min(200))
                } else if regex.is_none()
                    && tokens.len() > 1
                    && tokens.iter().all(|w| marker.folded_breadcrumb.contains(w))
                {
                    Some(55)
                } else if regex.is_none() && tokens.len() == 1 {
                    fuzzy_score(&marker.folded_title, &normalized)
                        .or_else(|| fuzzy_score(&marker.folded_breadcrumb, &normalized))
                        .map(|s| s.saturating_sub(15))
                } else {
                    None
                };
                if let Some(score) = score {
                    hits.push(score, || SearchHit {
                        score,
                        id,
                        line: marker.body_line,
                        text: format!("§ {} · {}", marker.sheet_title, marker.breadcrumb),
                        media_id: Some(marker.media_id.clone()),
                        marker_id: Some(marker.marker_id.clone()),
                        marker_y: Some(marker.y),
                    });
                }
            }
            for pdf in &media.pdfs {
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
                    hits.push(25, || {
                        SearchHit::plain(25, id, pdf.body_line, format!("PDF · {}", pdf.title))
                    });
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
                        let score = 80 + pdf_matches * 20;
                        hits.push(score, || {
                            let snippet = excerpt_around(
                                &page.text,
                                tokens.first().copied().unwrap_or(&normalized),
                                110,
                            );
                            SearchHit::plain(
                                score,
                                id,
                                pdf.body_line,
                                format!("PDF · {} (str. {}): {}", pdf.title, page.page, snippet),
                            )
                        });
                        pdf_matches += 1;
                        if pdf_matches >= 3 {
                            break;
                        }
                    }
                }
            }
            for sheet in &media.sheets {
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
                    hits.push(90, || {
                        let snippet = excerpt_around(
                            &sheet.text,
                            tokens.first().copied().unwrap_or(&normalized),
                            110,
                        );
                        SearchHit::plain(
                            90,
                            id,
                            sheet.body_line,
                            format!("{} · {}", sheet.title, snippet),
                        )
                    });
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
                    hits.push(85, || {
                        let snippet = excerpt_around(
                            &clip.transcript,
                            tokens.first().copied().unwrap_or(&normalized),
                            110,
                        );
                        let badge = if clip.is_text_block { "≡" } else { "🎙" };
                        SearchHit::plain(
                            85,
                            id,
                            clip.body_line,
                            format!("{badge} {} · {}", clip.title, snippet),
                        )
                    });
                }
            }
        }
    }
    hits.hits.sort_by_key(|h| h.score);
    Ok(Value::Array(
        hits.hits
            .into_iter()
            .take(SEARCH_LIMIT)
            .map(|h| {
                let mut obj = json!({
                    "id": h.id, "line": h.line, "text": h.text
                });
                if let Some(media_id) = h.media_id {
                    obj["mediaId"] = json!(media_id);
                }
                if let Some(marker_id) = h.marker_id {
                    obj["markerId"] = json!(marker_id);
                }
                if let Some(marker_y) = h.marker_y {
                    obj["markerY"] = json!(marker_y);
                }
                obj
            })
            .collect(),
    ))
}

pub fn calendar<'a>(notes: impl Iterator<Item = (Id, &'a Indexed)>, month: &str) -> Result<Value> {
    ensure!(month.len() == 7, "Expected YYYY-MM");
    let first = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")?;
    let dates: Vec<_> = first
        .iter_days()
        .take_while(|d| d.month() == first.month())
        .collect();
    events_between(notes, &dates, None)
}

pub fn upcoming<'a>(
    notes: impl Iterator<Item = (Id, &'a Indexed)>,
    day: NaiveDate,
) -> Result<Value> {
    let dates: Vec<_> = day.iter_days().take(7).collect();
    events_between(notes, &dates, Some(12))
}

fn events_between<'a>(
    notes: impl Iterator<Item = (Id, &'a Indexed)>,
    dates: &[NaiveDate],
    limit: Option<usize>,
) -> Result<Value> {
    let mut hits = vec![];
    for (id, n) in notes {
        for event in &n.events {
            for &date in dates {
                if event.occurs(date) {
                    ensure!(hits.len() < 20000, "Too many dates in one month");
                    hits.push((date, id, event, n));
                }
            }
        }
    }
    hits.sort_by_key(|h| {
        let time_key =
            h.2.time
                .map_or((1u8, 0u16), |t| (0u8, t.start.total_minutes()));
        (h.0, time_key)
    });
    Ok(Value::Array(
        hits.into_iter()
            .take(limit.unwrap_or(usize::MAX))
            .map(|(date, id, event, n)| {
                let mut obj = json!({
                    "id": id,
                    "line": event.line,
                    "column": event.column,
                    "length": event.length,
                    "date": date.to_string(),
                    "text": event.preview.as_deref().unwrap_or_else(|| n.text(event.line))
                });
                if let Some(time) = event.time {
                    obj["startTime"] = json!(time.start.format_hhmm());
                    if let Some(end) = time.end {
                        obj["endTime"] = json!(end.format_hhmm());
                    }
                    obj["timeLabel"] = json!(time.format_label());
                }
                obj
            })
            .collect(),
    ))
}
