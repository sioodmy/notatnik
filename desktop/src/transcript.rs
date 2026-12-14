//! Structured transcript segments, diacritic/regex grep, and retention helpers.
#[cfg(test)]
use notatnik_core::queries::find_text_matches;
#[cfg(test)]
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptSegment {
    pub time_secs: Option<f32>,
    pub time_label: Option<String>,
    pub text: String,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct GrepMatch {
    pub segment_idx: usize,
    pub range: Range<usize>,
}

pub fn format_duration(secs: u32) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_timestamp_tag(secs: u32, use_hours: bool) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if use_hours || h > 0 {
        format!("[{h}:{m:02}:{s:02}]")
    } else {
        format!("[{m:02}:{s:02}]")
    }
}

fn parse_timestamp_prefix(line: &str) -> Option<(f32, String, &str)> {
    let rest = line.strip_prefix('[')?;
    let end = rest.find(']')?;
    let tag = &rest[..end];
    let parts: Vec<&str> = tag.split(':').collect();
    let secs = match parts.as_slice() {
        [m, s] => {
            let m: u32 = m.parse().ok()?;
            let s: u32 = s.parse().ok()?;
            if s >= 60 {
                return None;
            }
            m * 60 + s
        }
        [h, m, s] => {
            let h: u32 = h.parse().ok()?;
            let m: u32 = m.parse().ok()?;
            let s: u32 = s.parse().ok()?;
            if m >= 60 || s >= 60 {
                return None;
            }
            h * 3600 + m * 60 + s
        }
        _ => return None,
    };
    let tail = rest[end + 1..].trim();
    Some((secs as f32, format_duration(secs), tail))
}

fn split_long_paragraph(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_owned()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for sentence in text.split_inclusive(&['.', '!', '?'][..]) {
        let piece = sentence.trim();
        if piece.is_empty() {
            continue;
        }
        if !cur.is_empty() && cur.chars().count() + piece.chars().count() + 1 > max_chars {
            out.push(cur);
            cur = String::new();
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(piece);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(text.to_owned());
    }
    out
}

pub fn parse_segments(transcript: &str) -> Vec<TranscriptSegment> {
    let trimmed = transcript.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut segments = Vec::new();
    let mut has_any_timestamp = false;
    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((secs, label, text)) = parse_timestamp_prefix(line) {
            has_any_timestamp = true;
            if !text.is_empty() {
                segments.push(TranscriptSegment {
                    time_secs: Some(secs),
                    time_label: Some(label),
                    text: text.to_owned(),
                });
            }
        } else {
            segments.push(TranscriptSegment {
                time_secs: None,
                time_label: None,
                text: line.to_owned(),
            });
        }
    }
    if has_any_timestamp {
        return segments;
    }
    // Plain un-timestamped transcript: break very long walls of text into greppable paragraphs.
    let mut broken = Vec::new();
    for seg in segments {
        for para in split_long_paragraph(&seg.text, 340) {
            broken.push(TranscriptSegment {
                time_secs: None,
                time_label: None,
                text: para,
            });
        }
    }
    broken
}

#[cfg(test)]
pub fn grep_segments(segments: &[TranscriptSegment], query: &str) -> Vec<GrepMatch> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        for (start, end) in find_text_matches(&seg.text, q) {
            hits.push(GrepMatch {
                segment_idx: idx,
                range: start..end,
            });
            if hits.len() >= 1000 {
                return hits;
            }
        }
    }
    hits
}

pub fn word_count(transcript: &str) -> usize {
    parse_segments(transcript)
        .iter()
        .map(|s| s.text.split_whitespace().count())
        .sum()
}

pub fn preview_excerpt(transcript: &str, max_chars: usize) -> String {
    let mut joined = String::new();
    for seg in parse_segments(transcript) {
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(&seg.text);
        if joined.chars().count() >= max_chars {
            break;
        }
    }
    if joined.chars().count() > max_chars {
        let cut: String = joined.chars().take(max_chars).collect();
        format!("{}…", cut.trim_end())
    } else {
        joined
    }
}

pub fn effective_cleanup_days(
    audio_policy: Option<&str>,
    global_days: i64,
    global_min_mb: i64,
    audio_bytes: usize,
) -> Option<u32> {
    match audio_policy {
        Some("keep") => None,
        Some("auto7") => Some(7),
        Some("auto14") => Some(14),
        Some("auto30") => Some(30),
        Some("auto90") => Some(90),
        _ => {
            if global_days <= 0 {
                return None;
            }
            let min_bytes = (global_min_mb.max(0) as usize) * 1024 * 1024;
            if min_bytes > 0 && audio_bytes < min_bytes {
                None
            } else {
                Some(global_days as u32)
            }
        }
    }
}

pub fn days_until_cleanup(
    recorded_at: Option<u64>,
    note_modified: i64,
    cleanup_days: u32,
    now_ms: u64,
) -> u32 {
    let anchor = recorded_at.unwrap_or_else(|| note_modified.max(0) as u64);
    let elapsed_days = now_ms.saturating_sub(anchor) / 86_400_000;
    cleanup_days.saturating_sub(elapsed_days as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamped_segments_and_greps_polish_diacritics_and_regex() {
        let raw = "[00:00] Dzisiaj omówimy drzewa czerwono-czarne.\n[01:15] Kluczową własnością jest żółć i wysokość.\n[1:02:05] Podsumowanie algorytmu.";
        let segs = parse_segments(raw);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].time_secs, Some(0.0));
        assert_eq!(segs[1].time_secs, Some(75.0));
        assert_eq!(segs[1].time_label.as_deref(), Some("1:15"));
        assert_eq!(segs[2].time_secs, Some(3725.0));
        assert_eq!(segs[2].time_label.as_deref(), Some("1:02:05"));

        // Diacritic-insensitive grep
        let hits = grep_segments(&segs, "zolc");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].segment_idx, 1);
        assert_eq!(&segs[1].text[hits[0].range.clone()], "żółć");

        // Regex grep
        let rx = grep_segments(&segs, "re:drzew.*czarne");
        assert_eq!(rx.len(), 1);
        assert_eq!(rx[0].segment_idx, 0);
        assert_eq!(word_count(raw), 12);
    }

    #[test]
    fn splits_plain_long_transcript_into_readable_paragraphs() {
        let long = "Pierwsze zdanie wykładu o złożoności obliczeniowej. ".repeat(14);
        let segs = parse_segments(&long);
        assert!(segs.len() >= 2);
        assert!(segs.iter().all(|s| s.time_secs.is_none()));
    }
}
