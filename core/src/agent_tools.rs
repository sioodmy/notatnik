//! Vault-safe, context-efficient agentic search & retrieval tools shared across Desktop and Mobile.
//! Every tool operates exclusively on the unlocked in-memory `Indexed` projection, so locked private
//! notes are never exposed to the model.

use crate::{
    model::{Book, Entry, Id, Library, Media},
    queries::{Indexed, fold},
};
use anyhow::{Result, anyhow};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const MAX_SNIPPET_CHARS: usize = 240;
const DEFAULT_READ_CHARS: usize = 2400;
const MAX_READ_CHARS: usize = 6000;

/// Canonical OpenAI-compatible tool definitions for local Gemma 3 agent tool calling.
pub fn tool_definitions() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "list_notebooks",
                "description": "List all notebooks with note counts and recent note titles. Use to orient yourself or find which notebook covers a topic.",
                "parameters": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "search_notes",
                "description": "Search across note titles, text, attached photo albums, PDF documents, and sheets. Handles Polish inflections and diacritics. Returns ranked compact snippets and attachment metadata.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Keywords or topic to search for (e.g. 'wykład algorytmy', 'wycieczka Kraków', 'dentysta')."
                        },
                        "book_id": {
                            "type": "string",
                            "description": "Optional notebook UUID to narrow the search."
                        },
                        "media_kind": {
                            "type": "string",
                            "enum": ["album", "pdf", "audio", "sheet"],
                            "description": "Optional filter to only match notes containing this attachment type."
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results to return (default 6, max 12)."
                        }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_calendar_events",
                "description": "Find scheduled dates, deadlines, tasks, and recurring events in a date range (YYYY-MM-DD). Use for any question about schedules, plans, days of the week, 'today', 'tomorrow', 'Thursday', or 'this week'.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "from_date": {
                            "type": "string",
                            "description": "Start date inclusive in YYYY-MM-DD format."
                        },
                        "to_date": {
                            "type": "string",
                            "description": "End date inclusive in YYYY-MM-DD format (same as from_date for a single day; max 62-day span)."
                        }
                    },
                    "required": ["from_date"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_recent_notes",
                "description": "Get the most recently modified notes, optionally filtered by notebook or keyword. Ideal for questions like 'what did I have in my last lecture?' or 'what did I write recently?'.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "book_id": {
                            "type": "string",
                            "description": "Optional notebook UUID."
                        },
                        "query": {
                            "type": "string",
                            "description": "Optional topic/keyword filter applied before sorting by recency."
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Number of recent notes (default 6, max 12)."
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_note",
                "description": "Read the full contents of a specific note by its note_id, including its dates, tasks, sheet formulas, and attached media list. Supports offset pagination for long notes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "note_id": {
                            "type": "string",
                            "description": "The UUID of the note to read."
                        },
                        "offset": {
                            "type": "integer",
                            "description": "Character offset for reading further into a long note (default 0)."
                        },
                        "max_chars": {
                            "type": "integer",
                            "description": "Maximum characters to return (default 2400, max 6000)."
                        }
                    },
                    "required": ["note_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "search_pdf",
                "description": "Search inside attached PDF documents by keywords (returning exact page numbers and excerpts), or read a specific page of a PDF document.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Keywords to search inside PDF text. Omit only when reading a specific page."
                        },
                        "note_id": {
                            "type": "string",
                            "description": "Optional note UUID containing the PDF."
                        },
                        "media_id": {
                            "type": "string",
                            "description": "Optional PDF attachment ID."
                        },
                        "page": {
                            "type": "integer",
                            "description": "Optional 1-based page number to read directly from the PDF."
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_media",
                "description": "Find photo albums, PDF documents, voice notes, or handwritten sheets by topic, description, or note content. Use when the user asks to show photos, albums, recordings, sheets, or PDF files.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Topic, trip name, file title, or note keywords (e.g. 'wycieczka Kraków', 'umowa', 'wykład')."
                        },
                        "kind": {
                            "type": "string",
                            "enum": ["album", "pdf", "audio", "sheet"],
                            "description": "Optional attachment kind filter."
                        },
                        "note_id": {
                            "type": "string",
                            "description": "Optional note UUID to list all media inside that note."
                        }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "present_items",
                "description": "Attach interactive visual widgets (photo album gallery, PDF page preview, playable voice note, sheet, or clickable note card) directly to your answer so the user can open or play them in one tap.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "items": {
                            "type": "array",
                            "description": "List of verified items to render as rich interactive cards.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "kind": {
                                        "type": "string",
                                        "enum": ["album", "pdf", "audio", "sheet", "note"]
                                    },
                                    "note_id": { "type": "string" },
                                    "media_id": { "type": "string" },
                                    "page": { "type": "integer" },
                                    "line": { "type": "integer" },
                                    "caption": { "type": "string" }
                                },
                                "required": ["kind", "note_id"]
                            }
                        }
                    },
                    "required": ["items"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "toggle_todo",
                "description": "Check off or uncheck a todo checkbox task ('- [ ]' / '- [x]') inside a note. Identify the task by task_text or 1-based line number.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "note_id": {
                            "type": "string",
                            "description": "UUID of the note containing the task."
                        },
                        "task_text": {
                            "type": "string",
                            "description": "Text or partial phrase of the task to match (e.g. 'kupić mleko')."
                        },
                        "line": {
                            "type": "integer",
                            "description": "Optional 1-based line number in the note body."
                        },
                        "checked": {
                            "type": "boolean",
                            "description": "True to mark done ([x]), false to mark undone ([ ]). If omitted, toggles current state."
                        }
                    },
                    "required": ["note_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "edit_note",
                "description": "Modify an existing note's text or title when the user asks to update, append, add todos, or rewrite part of a note.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "note_id": {
                            "type": "string",
                            "description": "UUID of the note to modify."
                        },
                        "mode": {
                            "type": "string",
                            "enum": ["append", "prepend", "replace", "set_body"],
                            "description": "How to apply content: 'append' adds lines at the end, 'prepend' at the start, 'replace' replaces find_text, 'set_body' replaces the whole note body."
                        },
                        "content": {
                            "type": "string",
                            "description": "New text to add or replace with. Use '- [ ] ' for new tasks, '@{YYYY-MM-DD}' for calendar dates."
                        },
                        "find_text": {
                            "type": "string",
                            "description": "Exact text substring to replace when mode is 'replace'."
                        },
                        "title": {
                            "type": "string",
                            "description": "Optional new title for the note."
                        }
                    },
                    "required": ["note_id", "mode"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "create_note",
                "description": "Create a brand new note when the user explicitly asks to save, jot down, or create a new note or checklist.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": {
                            "type": "string",
                            "description": "Short descriptive title for the new note."
                        },
                        "body": {
                            "type": "string",
                            "description": "Note body in Notatnik markdown ('- [ ] ' tasks, '- ' bullets, '# ' headings, '@{YYYY-MM-DD}' dates)."
                        },
                        "book_id": {
                            "type": "string",
                            "description": "Optional notebook UUID; defaults to active or first writable notebook."
                        },
                        "emoji": {
                            "type": "string",
                            "description": "Optional single emoji for the note header."
                        }
                    },
                    "required": ["title", "body"]
                }
            }
        }
    ])
}

struct VisibleNote<'a> {
    book: &'a Book,
    entry: &'a Entry,
    indexed: &'a Indexed,
}

fn visible_notes<'a>(
    library: &'a Library,
    index: &'a HashMap<Id, Indexed>,
    scope_book_id: Option<Id>,
) -> Vec<VisibleNote<'a>> {
    let mut out = Vec::new();
    for book in &library.books {
        if scope_book_id.is_some_and(|id| id != book.id) {
            continue;
        }
        for entry in &book.data.notes {
            if let Some(indexed) = index.get(&entry.id) {
                out.push(VisibleNote {
                    book,
                    entry,
                    indexed,
                });
            }
        }
    }
    out
}

fn format_timestamp(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    DateTime::<Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn weekday_name(day: Weekday, en: bool) -> &'static str {
    match (day, en) {
        (Weekday::Mon, false) => "poniedziałek",
        (Weekday::Tue, false) => "wtorek",
        (Weekday::Wed, false) => "środa",
        (Weekday::Thu, false) => "czwartek",
        (Weekday::Fri, false) => "piątek",
        (Weekday::Sat, false) => "sobota",
        (Weekday::Sun, false) => "niedziela",
        (Weekday::Mon, true) => "Monday",
        (Weekday::Tue, true) => "Tuesday",
        (Weekday::Wed, true) => "Wednesday",
        (Weekday::Thu, true) => "Thursday",
        (Weekday::Fri, true) => "Friday",
        (Weekday::Sat, true) => "Saturday",
        (Weekday::Sun, true) => "Sunday",
    }
}

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "w" | "we"
            | "z"
            | "ze"
            | "na"
            | "do"
            | "od"
            | "po"
            | "za"
            | "o"
            | "u"
            | "i"
            | "a"
            | "oraz"
            | "lub"
            | "czy"
            | "co"
            | "jak"
            | "gdzie"
            | "kiedy"
            | "mam"
            | "masz"
            | "mialem"
            | "mialam"
            | "mi"
            | "mnie"
            | "moj"
            | "moja"
            | "moje"
            | "moich"
            | "nasz"
            | "nasza"
            | "naszej"
            | "nasze"
            | "ten"
            | "ta"
            | "to"
            | "te"
            | "tej"
            | "tym"
            | "tego"
            | "sie"
            | "jest"
            | "sa"
            | "byc"
            | "bylo"
            | "byl"
            | "byla"
            | "pokaz"
            | "znajdz"
            | "szukaj"
            | "sprawdz"
            | "powiedz"
            | "the"
            | "and"
            | "for"
            | "with"
            | "from"
            | "that"
            | "this"
            | "have"
            | "what"
            | "when"
            | "where"
            | "show"
            | "find"
            | "about"
            | "my"
            | "our"
            | "in"
            | "on"
            | "at"
            | "of"
            | "is"
            | "are"
            | "was"
    )
}

/// Lightweight Polish + English stemmer operating on diacritic-folded lowercase words.
fn stem_token(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() <= 3 {
        return word.to_owned();
    }
    const SUFFIXES: &[&str] = &[
        "aniach", "eniach", "owymi", "owego", "owemu", "osci", "ach", "ami", "owi", "ego", "emu",
        "ich", "ych", "imi", "ymi", "cie", "zie", "nie", "rze", "sze", "cze", "dzy", "ing", "tion",
        "ment", "ow", "om", "em", "ie", "iu", "ej", "ym", "im", "es", "ed", "ly", "a", "e", "i",
        "o", "u", "y", "s",
    ];
    let mut s = word.to_owned();
    for suffix in SUFFIXES {
        if let Some(stripped) = s.strip_suffix(suffix)
            && stripped.chars().count() >= 3
        {
            s = stripped.to_owned();
            break;
        }
    }
    // Handle Polish palatalizations at stem end: wycieczka/wycieczce (k/c), ręka/ręce, noga/nodze.
    if s.chars().count() >= 5 && (s.ends_with('k') || s.ends_with('c')) {
        s.pop();
    }
    s
}

#[derive(Clone)]
struct QueryTerm {
    exact: String,
    stem: String,
}

fn tokenize_query(query: &str) -> Vec<QueryTerm> {
    let folded = fold(query);
    let raw_words: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let mut terms: Vec<QueryTerm> = raw_words
        .iter()
        .filter(|w| !is_stopword(w) && w.chars().count() >= 2)
        .map(|w| QueryTerm {
            stem: stem_token(w),
            exact: w.clone(),
        })
        .collect();
    if terms.is_empty() {
        terms = raw_words
            .into_iter()
            .filter(|w| !w.is_empty())
            .map(|w| QueryTerm {
                stem: stem_token(&w),
                exact: w,
            })
            .collect();
    }
    terms
}

/// Score a folded text field against tokenized query terms.
/// Returns `(score, matched_term_count)`.
fn score_folded(haystack: &str, full_folded: &str, terms: &[QueryTerm]) -> (u32, usize) {
    if haystack.is_empty() || terms.is_empty() {
        return (0, 0);
    }
    let mut score = 0u32;
    let mut matched = 0usize;
    if !full_folded.is_empty() && terms.len() > 1 && haystack.contains(full_folded) {
        score += 40;
    }
    let words: Vec<&str> = haystack
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for term in terms {
        let mut best = 0u32;
        for w in &words {
            if *w == term.exact {
                best = best.max(24);
                break;
            } else if w.starts_with(&term.exact) {
                best = best.max(19);
            } else if term.stem.len() >= 3 && w.starts_with(&term.stem) {
                best = best.max(15);
            } else if term.exact.len() >= 4 && w.contains(&term.exact) {
                best = best.max(12);
            } else if term.stem.len() >= 4 && w.contains(&term.stem) {
                best = best.max(9);
            }
        }
        if best > 0 {
            score += best;
            matched += 1;
        }
    }
    if matched == terms.len() && terms.len() > 1 {
        score += 20;
    }
    (score, matched)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn excerpt_matching(raw: &str, terms: &[QueryTerm], max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        return raw.replace('\n', " ").trim().to_owned();
    }
    let folded = fold(raw);
    let mut best_byte = None;
    for term in terms {
        if let Some(pos) = folded.find(&term.exact).or_else(|| folded.find(&term.stem)) {
            best_byte = Some(best_byte.map_or(pos, |cur: usize| cur.min(pos)));
        }
    }
    let char_pos = best_byte.map_or(0, |b| folded[..b].chars().count());
    let chars: Vec<char> = raw.chars().collect();
    let start = char_pos.saturating_sub(max_chars / 3);
    let end = (start + max_chars).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    s = s.replace('\n', " ");
    let s = s.trim().to_owned();
    match (start > 0, end < chars.len()) {
        (true, true) => format!("…{s}…"),
        (true, false) => format!("…{s}"),
        (false, true) => format!("{s}…"),
        (false, false) => s,
    }
}

fn clean_note_line(line: &str, media: &[Media]) -> String {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("!{")
        && let Some(id) = rest.strip_suffix('}')
        && let Some(m) = media.iter().find(|m| m.id == id)
    {
        return match m.kind.as_str() {
            "album" => format!(
                "[Album: \"{}\" ({} zdjęć, media_id={})]",
                m.title,
                m.files.len(),
                m.id
            ),
            "pdf" => format!(
                "[PDF: \"{}\" ({} stron, media_id={})]",
                m.title,
                m.pages.unwrap_or(1),
                m.id
            ),
            "audio" => format!("[Głosówka: \"{}\" (media_id={})]", m.title, m.id),
            "sheet" => format!(
                "[Kartka: \"{}\" ({} stron, media_id={})]",
                m.title,
                m.files.len().saturating_sub(1).max(1),
                m.id
            ),
            _ => format!("[Załącznik: {} (media_id={})]", m.title, m.id),
        };
    }
    // Replace @{YYYY-MM-DD|rule} tags with readable date text.
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(idx) = rest.find("@{") {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 2..];
        if let Some(end) = after.find('}') {
            let inner = &after[..end];
            if let Some((date, rule)) = inner.split_once('|') {
                out.push_str(&format!("[{date} co {rule}]"));
            } else {
                out.push_str(&format!("[{inner}]"));
            }
            rest = &after[end + 1..];
        } else {
            out.push_str("@{");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn media_summary_json(m: &Media) -> Value {
    match m.kind.as_str() {
        "album" => json!({
            "mediaId": m.id,
            "kind": "album",
            "title": m.title,
            "photoCount": m.files.len(),
        }),
        "pdf" => json!({
            "mediaId": m.id,
            "kind": "pdf",
            "title": m.title,
            "pages": m.pages.unwrap_or(1),
            "hasText": m.text.as_deref().is_some_and(|t| !t.trim().is_empty()),
        }),
        "audio" => json!({
            "mediaId": m.id,
            "kind": "audio",
            "title": m.title,
            "hasTranscript": m.transcript.as_deref().is_some_and(|t| !t.trim().is_empty()),
        }),
        "sheet" => json!({
            "mediaId": m.id,
            "kind": "sheet",
            "title": m.title,
            "pages": m.files.len().saturating_sub(1).max(1),
        }),
        _ => json!({
            "mediaId": m.id,
            "kind": m.kind,
            "title": m.title,
        }),
    }
}

fn media_widget(
    note: &VisibleNote<'_>,
    media: &Media,
    page: Option<u32>,
    excerpt: Option<String>,
    caption: Option<String>,
) -> Value {
    let mut obj = json!({
        "kind": media.kind,
        "noteId": note.entry.id,
        "noteTitle": note.indexed.content.title,
        "noteEmoji": note.indexed.content.emoji,
        "bookName": note.book.data.name,
        "bookColor": note.book.data.color,
        "mediaId": media.id,
        "title": media.title,
    });
    match media.kind.as_str() {
        "album" => {
            obj["photoCount"] = json!(media.files.len());
        }
        "pdf" => {
            obj["totalPages"] = json!(media.pages.unwrap_or(1));
            if let Some(p) = page {
                obj["page"] = json!(p);
            }
            if let Some(ex) = excerpt {
                obj["excerpt"] = json!(ex);
            }
        }
        "sheet" => {
            obj["totalPages"] = json!(media.files.len().saturating_sub(1).max(1));
        }
        _ => {}
    }
    if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) {
        obj["caption"] = json!(cap);
    }
    obj
}

fn note_widget(note: &VisibleNote<'_>, line: Option<usize>, caption: Option<String>) -> Value {
    let preview = caption.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
        let first_lines: Vec<String> = note
            .indexed
            .content
            .body
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim().starts_with("!{"))
            .take(2)
            .map(|l| clean_note_line(l, &note.indexed.content.media))
            .collect();
        truncate_chars(&first_lines.join(" · "), 140)
    });
    json!({
        "kind": "note",
        "noteId": note.entry.id,
        "noteTitle": note.indexed.content.title,
        "noteEmoji": note.indexed.content.emoji,
        "bookName": note.book.data.name,
        "bookColor": note.book.data.color,
        "line": line.unwrap_or(0),
        "snippet": preview,
    })
}

fn parse_optional_book_id(args: &Value, scope_book_id: Option<Id>) -> Option<Id> {
    if scope_book_id.is_some() {
        return scope_book_id;
    }
    args.get("book_id")
        .and_then(Value::as_str)
        .and_then(|s| Id::parse_str(s.trim()).ok())
}

pub fn execute_tool(
    library: &Library,
    index: &HashMap<Id, Indexed>,
    name: &str,
    args: &Value,
    today: NaiveDate,
    scope_book_id: Option<Id>,
    en: bool,
) -> Result<Value> {
    let book_filter = parse_optional_book_id(args, scope_book_id);
    let visible = visible_notes(library, index, book_filter);

    match name {
        "list_notebooks" => {
            let mut notebooks = Vec::new();
            for book in &library.books {
                if book_filter.is_some_and(|id| id != book.id) {
                    continue;
                }
                let mut notes_in_book: Vec<&VisibleNote<'_>> =
                    visible.iter().filter(|vn| vn.book.id == book.id).collect();
                notes_in_book.sort_by_key(|vn| std::cmp::Reverse(vn.entry.modified));
                let recent_titles: Vec<Value> = notes_in_book
                    .iter()
                    .take(5)
                    .map(|vn| {
                        json!({
                            "noteId": vn.entry.id,
                            "title": vn.indexed.content.title,
                            "modified": format_timestamp(vn.entry.modified),
                        })
                    })
                    .collect();
                notebooks.push(json!({
                    "bookId": book.id,
                    "name": book.data.name,
                    "noteCount": notes_in_book.len(),
                    "recentNotes": recent_titles,
                }));
            }
            let summary = if en {
                format!("Checked {} notebooks", notebooks.len())
            } else {
                format!("Przejrzano {} notatników", notebooks.len())
            };
            Ok(json!({
                "result": { "notebooks": notebooks },
                "summary": summary,
                "widgets": []
            }))
        }

        "search_notes" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let media_kind = args.get("media_kind").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n.clamp(1, 12) as usize)
                .unwrap_or(6);

            let full_folded = fold(query);
            let terms = tokenize_query(query);
            let mut scored: Vec<(u32, &VisibleNote<'_>, Vec<Value>, Vec<Value>)> = Vec::new();

            for vn in &visible {
                if let Some(kind) = media_kind
                    && !vn.indexed.content.media.iter().any(|m| m.kind == kind)
                {
                    continue;
                }
                let mut total_score = 0u32;
                let mut snippets = Vec::new();
                let mut widgets = Vec::new();

                // 1. Title score (3x boost)
                if let Some(title_folded) = vn.indexed.lines.first() {
                    let (s, _) = score_folded(title_folded, &full_folded, &terms);
                    total_score += s * 3;
                }

                // 2. Notebook name mild boost
                let (book_s, _) = score_folded(&fold(&vn.book.data.name), &full_folded, &terms);
                total_score += book_s;

                // 3. Body lines
                let mut line_hits: Vec<(u32, usize, &str)> = Vec::new();
                for (idx, (folded_line, raw_line)) in vn
                    .indexed
                    .lines
                    .iter()
                    .skip(1)
                    .zip(vn.indexed.content.body.lines())
                    .enumerate()
                {
                    let (s, _) = score_folded(folded_line, &full_folded, &terms);
                    if s > 0 {
                        line_hits.push((s, idx + 1, raw_line));
                    }
                }
                line_hits.sort_by_key(|h| std::cmp::Reverse(h.0));
                if let Some(top) = line_hits.first() {
                    total_score += top.0 * 2;
                }
                for (s, line_no, raw_line) in line_hits.into_iter().take(3) {
                    total_score += s / 3;
                    let clean = clean_note_line(raw_line, &vn.indexed.content.media);
                    snippets.push(json!({
                        "source": "note",
                        "line": line_no,
                        "text": truncate_chars(&clean, MAX_SNIPPET_CHARS),
                    }));
                }

                // 4. Media titles (2.5x boost)
                for m in &vn.indexed.content.media {
                    let (s, _) = score_folded(&fold(&m.title), &full_folded, &terms);
                    if s > 0 {
                        total_score += (s * 5) / 2;
                        snippets.push(json!({
                            "source": m.kind,
                            "mediaId": m.id,
                            "title": m.title,
                        }));
                    }
                }

                // 5. PDF extracted page text
                for pdf in &vn.indexed.pdfs {
                    let mut best_page: Option<(u32, u32, &str)> = None;
                    for page in &pdf.pages {
                        let (s, _) = score_folded(&page.folded, &full_folded, &terms);
                        if s > 0 && best_page.is_none_or(|b| s > b.0) {
                            best_page = Some((s, page.page, &page.text));
                        }
                    }
                    if let Some((s, page_no, raw_text)) = best_page {
                        total_score += s * 2;
                        let ex = excerpt_matching(raw_text, &terms, MAX_SNIPPET_CHARS);
                        snippets.push(json!({
                            "source": "pdf",
                            "mediaId": pdf.media_id,
                            "pdfTitle": pdf.title,
                            "page": page_no,
                            "text": ex,
                        }));
                        if let Some(m) = vn
                            .indexed
                            .content
                            .media
                            .iter()
                            .find(|m| m.id == pdf.media_id)
                        {
                            widgets.push(media_widget(vn, m, Some(page_no), Some(ex), None));
                        }
                    }
                }

                // 6. Kartka (sheet) text & math formulas
                for sheet in &vn.indexed.sheets {
                    let (s, _) = score_folded(&sheet.folded, &full_folded, &terms);
                    if s > 0 {
                        total_score += s * 2;
                        snippets.push(json!({
                            "source": "sheet",
                            "mediaId": sheet.media_id,
                            "title": sheet.title,
                            "text": excerpt_matching(&sheet.text, &terms, MAX_SNIPPET_CHARS),
                        }));
                    }
                }

                // 7. Transcribed voice notes (Whisper-small cached transcripts)
                for clip in &vn.indexed.audio {
                    let (s, _) = score_folded(&clip.folded, &full_folded, &terms);
                    if s > 0 {
                        total_score += s * 2;
                        let ex = excerpt_matching(&clip.transcript, &terms, MAX_SNIPPET_CHARS);
                        snippets.push(json!({
                            "source": "audio",
                            "mediaId": clip.media_id,
                            "title": clip.title,
                            "text": ex,
                        }));
                        if let Some(m) = vn
                            .indexed
                            .content
                            .media
                            .iter()
                            .find(|m| m.id == clip.media_id)
                        {
                            widgets.push(media_widget(vn, m, None, None, Some(ex)));
                        }
                    }
                }

                if total_score > 0 || query.is_empty() {
                    if let Some(kind) = media_kind {
                        for m in vn.indexed.content.media.iter().filter(|m| m.kind == kind) {
                            widgets.push(media_widget(vn, m, None, None, None));
                        }
                    }
                    scored.push((total_score, vn, snippets, widgets));
                }
            }

            scored.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.entry.modified.cmp(&a.1.entry.modified))
            });
            scored.truncate(limit);

            let mut out_widgets = Vec::new();
            let hits: Vec<Value> = scored
                .into_iter()
                .map(|(score, vn, snippets, widgets)| {
                    out_widgets.extend(widgets.into_iter().take(2));
                    let media: Vec<Value> = vn
                        .indexed
                        .content
                        .media
                        .iter()
                        .map(media_summary_json)
                        .collect();
                    json!({
                        "noteId": vn.entry.id,
                        "bookName": vn.book.data.name,
                        "title": vn.indexed.content.title,
                        "emoji": vn.indexed.content.emoji,
                        "modified": format_timestamp(vn.entry.modified),
                        "score": score,
                        "snippets": snippets,
                        "media": media,
                    })
                })
                .collect();

            let summary = if en {
                format!("Searched \"{query}\" · {} matches", hits.len())
            } else {
                format!("Przeszukano „{query}” · {} wyników", hits.len())
            };
            Ok(json!({
                "result": { "query": query, "hits": hits },
                "summary": summary,
                "widgets": out_widgets.into_iter().take(3).collect::<Vec<_>>()
            }))
        }

        "get_calendar_events" => {
            let from_str = args
                .get("from_date")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let from = if from_str.is_empty() {
                today
            } else {
                NaiveDate::parse_from_str(from_str, "%Y-%m-%d")
                    .map_err(|_| anyhow!("Expected YYYY-MM-DD for from_date"))?
            };
            let to = match args
                .get("to_date")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .map_err(|_| anyhow!("Expected YYYY-MM-DD for to_date"))?,
                None => from,
            };
            let (from, to) = if to < from { (to, from) } else { (from, to) };
            let span_days = (to - from).num_days().min(62);
            let clamped_to = from + Duration::days(span_days);

            let mut events = Vec::new();
            for vn in &visible {
                for ev in &vn.indexed.events {
                    let mut d = from;
                    while d <= clamped_to {
                        if ev.occurs(d) {
                            let raw = vn.indexed.text(ev.line);
                            let trimmed = raw.trim();
                            let (is_task, done) = if trimmed.starts_with("- [ ]") {
                                (true, false)
                            } else if trimmed.starts_with("- [x]") || trimmed.starts_with("- [X]") {
                                (true, true)
                            } else {
                                (false, false)
                            };
                            let clean = clean_note_line(raw, &vn.indexed.content.media);
                            events.push((
                                d,
                                json!({
                                    "date": d.to_string(),
                                    "weekday": weekday_name(d.weekday(), en),
                                    "noteId": vn.entry.id,
                                    "bookName": vn.book.data.name,
                                    "bookColor": vn.book.data.color,
                                    "noteTitle": vn.indexed.content.title,
                                    "noteEmoji": vn.indexed.content.emoji,
                                    "line": ev.line,
                                    "text": truncate_chars(&clean, 200),
                                    "isTask": is_task,
                                    "done": done,
                                }),
                            ));
                        }
                        d += Duration::days(1);
                    }
                }
            }
            events.sort_by_key(|(d, _)| *d);
            let event_values: Vec<Value> = events.into_iter().take(40).map(|(_, v)| v).collect();

            let range_label = if from == clamped_to {
                format!("{}, {}", weekday_name(from.weekday(), en), from)
            } else {
                format!("{from} – {clamped_to}")
            };
            let summary = if en {
                format!("Calendar ({range_label}) · {} events", event_values.len())
            } else {
                format!(
                    "Kalendarz ({range_label}) · {} wydarzeń",
                    event_values.len()
                )
            };
            let widgets = if !event_values.is_empty() {
                vec![json!({
                    "kind": "calendar",
                    "fromDate": from.to_string(),
                    "toDate": clamped_to.to_string(),
                    "label": range_label,
                    "events": event_values,
                })]
            } else {
                vec![]
            };
            Ok(json!({
                "result": {
                    "fromDate": from.to_string(),
                    "toDate": clamped_to.to_string(),
                    "events": event_values,
                },
                "summary": summary,
                "widgets": widgets
            }))
        }

        "get_recent_notes" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n.clamp(1, 12) as usize)
                .unwrap_or(6);

            let full_folded = fold(query);
            let terms = tokenize_query(query);
            let mut filtered: Vec<&VisibleNote<'_>> = visible
                .iter()
                .filter(|vn| {
                    if terms.is_empty() {
                        return true;
                    }
                    let combined_head = format!(
                        "{} {} {}",
                        vn.book.data.name,
                        vn.indexed.content.title,
                        vn.indexed
                            .content
                            .body
                            .chars()
                            .take(1500)
                            .collect::<String>()
                    );
                    let (s, _) = score_folded(&fold(&combined_head), &full_folded, &terms);
                    if s > 0 {
                        return true;
                    }
                    vn.indexed.pdfs.iter().any(|p| {
                        score_folded(&p.folded_title, &full_folded, &terms).0 > 0
                            || p.pages
                                .iter()
                                .any(|pg| score_folded(&pg.folded, &full_folded, &terms).0 > 0)
                    })
                })
                .collect();
            filtered.sort_by_key(|vn| std::cmp::Reverse(vn.entry.modified));
            filtered.truncate(limit);

            let items: Vec<Value> = filtered
                .iter()
                .map(|vn| {
                    let preview_lines: Vec<String> = vn
                        .indexed
                        .content
                        .body
                        .lines()
                        .filter(|l| !l.trim().is_empty())
                        .take(5)
                        .map(|l| clean_note_line(l, &vn.indexed.content.media))
                        .collect();
                    let open_tasks = vn
                        .indexed
                        .content
                        .body
                        .lines()
                        .filter(|l| l.trim_start().starts_with("- [ ]"))
                        .count();
                    json!({
                        "noteId": vn.entry.id,
                        "bookName": vn.book.data.name,
                        "title": vn.indexed.content.title,
                        "emoji": vn.indexed.content.emoji,
                        "modified": format_timestamp(vn.entry.modified),
                        "openTasks": open_tasks,
                        "preview": truncate_chars(&preview_lines.join("\n"), 320),
                        "media": vn.indexed.content.media.iter().map(media_summary_json).collect::<Vec<_>>(),
                    })
                })
                .collect();

            let summary = if en {
                format!("Checked {} recent notes", items.len())
            } else {
                format!("Przejrzano {} ostatnich notatek", items.len())
            };
            Ok(json!({
                "result": { "notes": items },
                "summary": summary,
                "widgets": []
            }))
        }

        "read_note" => {
            let id_str = args
                .get("note_id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing note_id"))?;
            let id = Id::parse_str(id_str.trim()).map_err(|_| anyhow!("Invalid note_id"))?;
            let vn = visible
                .iter()
                .find(|v| v.entry.id == id)
                .ok_or_else(|| anyhow!("Note not found or locked"))?;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| n.clamp(200, MAX_READ_CHARS as u64) as usize)
                .unwrap_or(DEFAULT_READ_CHARS);

            let mut full = vn
                .indexed
                .content
                .body
                .lines()
                .map(|l| clean_note_line(l, &vn.indexed.content.media))
                .collect::<Vec<_>>()
                .join("\n");
            for sheet in &vn.indexed.sheets {
                if !sheet.text.is_empty() {
                    full.push_str(&format!(
                        "\n\n[Treść kartki „{}”]:\n{}",
                        sheet.title, sheet.text
                    ));
                }
            }
            for clip in &vn.indexed.audio {
                if !clip.transcript.is_empty() {
                    full.push_str(&format!(
                        "\n\n[Transkrypcja głosówki „{}” (media_id={})]:\n{}",
                        clip.title, clip.media_id, clip.transcript
                    ));
                }
            }
            let total_chars = full.chars().count();
            let slice: String = full.chars().skip(offset).take(max_chars).collect();
            let has_more = offset + slice.chars().count() < total_chars;

            let title_label = if vn.indexed.content.title.is_empty() {
                if en { "Untitled" } else { "Bez tytułu" }
            } else {
                vn.indexed.content.title.as_str()
            };
            let summary = if en {
                format!("Read note “{title_label}”")
            } else {
                format!("Odczytano notatkę „{title_label}”")
            };
            Ok(json!({
                "result": {
                    "noteId": vn.entry.id,
                    "bookName": vn.book.data.name,
                    "title": vn.indexed.content.title,
                    "emoji": vn.indexed.content.emoji,
                    "modified": format_timestamp(vn.entry.modified),
                    "body": slice,
                    "offset": offset,
                    "totalChars": total_chars,
                    "hasMore": has_more,
                    "media": vn.indexed.content.media.iter().map(media_summary_json).collect::<Vec<_>>(),
                },
                "summary": summary,
                "widgets": [note_widget(vn, None, None)]
            }))
        }

        "search_pdf" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let note_filter = args
                .get("note_id")
                .and_then(Value::as_str)
                .and_then(|s| Id::parse_str(s.trim()).ok());
            let media_filter = args.get("media_id").and_then(Value::as_str).map(str::trim);
            let direct_page = args
                .get("page")
                .and_then(Value::as_u64)
                .map(|p| p.max(1) as u32);

            let full_folded = fold(query);
            let terms = tokenize_query(query);
            let mut results: Vec<(u32, Value, Option<Value>)> = Vec::new();

            for vn in &visible {
                if note_filter.is_some_and(|id| id != vn.entry.id) {
                    continue;
                }
                for pdf in &vn.indexed.pdfs {
                    if media_filter.is_some_and(|mid| !mid.is_empty() && mid != pdf.media_id) {
                        continue;
                    }
                    let media_ref = vn
                        .indexed
                        .content
                        .media
                        .iter()
                        .find(|m| m.id == pdf.media_id);

                    // Direct page read mode
                    if let Some(target_page) = direct_page {
                        if let Some(pg) = pdf.pages.iter().find(|p| p.page == target_page) {
                            let text = truncate_chars(&pg.text, 2400);
                            let w = media_ref.map(|m| {
                                media_widget(
                                    vn,
                                    m,
                                    Some(pg.page),
                                    Some(truncate_chars(&pg.text, 160)),
                                    None,
                                )
                            });
                            results.push((
                                1000,
                                json!({
                                    "noteId": vn.entry.id,
                                    "noteTitle": vn.indexed.content.title,
                                    "mediaId": pdf.media_id,
                                    "pdfTitle": pdf.title,
                                    "totalPages": pdf.total_pages,
                                    "page": pg.page,
                                    "text": text,
                                }),
                                w,
                            ));
                        }
                        continue;
                    }

                    // Keyword search mode across PDF title + pages
                    let (title_score, _) = score_folded(&pdf.folded_title, &full_folded, &terms);
                    let mut page_hits: Vec<(u32, u32, String)> = Vec::new();
                    for pg in &pdf.pages {
                        let (s, _) = score_folded(&pg.folded, &full_folded, &terms);
                        if s > 0 {
                            page_hits.push((s, pg.page, excerpt_matching(&pg.text, &terms, 320)));
                        }
                    }
                    page_hits.sort_by_key(|h| std::cmp::Reverse(h.0));
                    let best_score = title_score * 2 + page_hits.first().map_or(0, |h| h.0 * 2);
                    if best_score > 0
                        || (query.is_empty() && (note_filter.is_some() || media_filter.is_some()))
                    {
                        let first_page = page_hits.first().map(|h| h.1).unwrap_or(1);
                        let first_excerpt = page_hits
                            .first()
                            .map(|h| h.2.clone())
                            .or_else(|| pdf.pages.first().map(|p| truncate_chars(&p.text, 220)));
                        let w = media_ref.map(|m| {
                            media_widget(vn, m, Some(first_page), first_excerpt.clone(), None)
                        });
                        let matched_pages: Vec<Value> = page_hits
                            .into_iter()
                            .take(4)
                            .map(|(_, p, ex)| json!({ "page": p, "excerpt": ex }))
                            .collect();
                        results.push((
                            best_score,
                            json!({
                                "noteId": vn.entry.id,
                                "noteTitle": vn.indexed.content.title,
                                "mediaId": pdf.media_id,
                                "pdfTitle": pdf.title,
                                "totalPages": pdf.total_pages,
                                "matches": matched_pages,
                            }),
                            w,
                        ));
                    }
                }
            }

            results.sort_by_key(|(s, _, _)| std::cmp::Reverse(*s));
            results.truncate(6);
            let widgets: Vec<Value> = results
                .iter()
                .filter_map(|(_, _, w)| w.clone())
                .take(3)
                .collect();
            let docs: Vec<Value> = results.into_iter().map(|(_, v, _)| v).collect();

            let summary = if let Some(p) = direct_page {
                if en {
                    format!("Read PDF page {p}")
                } else {
                    format!("Odczytano stronę {p} z PDF")
                }
            } else if en {
                format!("Searched PDFs · {} matching docs", docs.len())
            } else {
                format!("Przeszukano PDF · {} pasujących dokumentów", docs.len())
            };
            Ok(json!({
                "result": { "query": query, "documents": docs },
                "summary": summary,
                "widgets": widgets
            }))
        }

        "find_media" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let kind_filter = args.get("kind").and_then(Value::as_str).map(str::trim);
            let note_filter = args
                .get("note_id")
                .and_then(Value::as_str)
                .and_then(|s| Id::parse_str(s.trim()).ok());

            let full_folded = fold(query);
            let terms = tokenize_query(query);
            let mut found: Vec<(u32, Value, Value)> = Vec::new();

            for vn in &visible {
                if note_filter.is_some_and(|id| id != vn.entry.id) {
                    continue;
                }
                if vn.indexed.content.media.is_empty() {
                    continue;
                }
                let note_title_s = vn
                    .indexed
                    .lines
                    .first()
                    .map_or(0, |t| score_folded(t, &full_folded, &terms).0);
                let note_body_s = vn
                    .indexed
                    .lines
                    .iter()
                    .skip(1)
                    .map(|l| score_folded(l, &full_folded, &terms).0)
                    .max()
                    .unwrap_or(0);
                let book_s = score_folded(&fold(&vn.book.data.name), &full_folded, &terms).0;

                for m in &vn.indexed.content.media {
                    if kind_filter.is_some_and(|k| !k.is_empty() && m.kind != k) {
                        continue;
                    }
                    let media_title_s = score_folded(&fold(&m.title), &full_folded, &terms).0;
                    let pdf_text_s = if m.kind == "pdf" {
                        vn.indexed
                            .pdfs
                            .iter()
                            .find(|p| p.media_id == m.id)
                            .and_then(|p| {
                                p.pages
                                    .iter()
                                    .map(|pg| score_folded(&pg.folded, &full_folded, &terms).0)
                                    .max()
                            })
                            .unwrap_or(0)
                    } else {
                        0
                    };
                    let audio_text_s = if m.kind == "audio" {
                        vn.indexed
                            .audio
                            .iter()
                            .find(|a| a.media_id == m.id)
                            .map_or(0, |a| score_folded(&a.folded, &full_folded, &terms).0)
                    } else {
                        0
                    };
                    let score = media_title_s * 3
                        + note_title_s * 3
                        + note_body_s * 2
                        + book_s
                        + pdf_text_s * 2
                        + audio_text_s * 2;
                    if query.is_empty() || score > 0 {
                        let context = if m.kind == "audio"
                            && let Some(tr) = m.transcript.as_deref().map(str::trim)
                            && !tr.is_empty()
                        {
                            truncate_chars(tr, 200)
                        } else {
                            vn.indexed
                                .content
                                .body
                                .lines()
                                .filter(|l| !l.trim().is_empty() && !l.trim().starts_with("!{"))
                                .take(2)
                                .map(|l| clean_note_line(l, &vn.indexed.content.media))
                                .collect::<Vec<_>>()
                                .join(" · ")
                        };
                        let mut item = media_summary_json(m);
                        item["noteId"] = json!(vn.entry.id);
                        item["noteTitle"] = json!(vn.indexed.content.title);
                        item["bookName"] = json!(vn.book.data.name);
                        item["modified"] = json!(format_timestamp(vn.entry.modified));
                        if !context.is_empty() {
                            item["context"] = json!(truncate_chars(&context, 160));
                        }
                        let widget = media_widget(vn, m, None, None, None);
                        found.push((score, item, widget));
                    }
                }
            }

            found.sort_by_key(|(s, _, _)| std::cmp::Reverse(*s));
            found.truncate(8);
            let widgets: Vec<Value> = found.iter().map(|(_, _, w)| w.clone()).take(4).collect();
            let items: Vec<Value> = found.into_iter().map(|(_, v, _)| v).collect();

            let summary = if en {
                match kind_filter {
                    Some("album") => format!("Found {} photo albums", items.len()),
                    Some("pdf") => format!("Found {} PDF documents", items.len()),
                    Some("audio") => format!("Found {} voice notes", items.len()),
                    Some("sheet") => format!("Found {} sheets", items.len()),
                    _ => format!("Found {} attachments", items.len()),
                }
            } else {
                match kind_filter {
                    Some("album") => format!("Znaleziono {} albumów zdjęć", items.len()),
                    Some("pdf") => format!("Znaleziono {} dokumentów PDF", items.len()),
                    Some("audio") => format!("Znaleziono {} głosówek", items.len()),
                    Some("sheet") => format!("Znaleziono {} kartek", items.len()),
                    _ => format!("Znaleziono {} załączników", items.len()),
                }
            };
            Ok(json!({
                "result": { "items": items },
                "summary": summary,
                "widgets": widgets
            }))
        }

        "present_items" => {
            let raw_items = args
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut widgets = Vec::new();
            let mut seen = HashSet::new();
            for item in raw_items.into_iter().take(6) {
                let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
                let Some(note_id) = item
                    .get("note_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Id::parse_str(s.trim()).ok())
                else {
                    continue;
                };
                let Some(vn) = visible.iter().find(|v| v.entry.id == note_id) else {
                    continue;
                };
                let caption = item
                    .get("caption")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if kind == "note" {
                    let key = format!("note:{note_id}");
                    if seen.insert(key) {
                        let line = item.get("line").and_then(Value::as_u64).map(|n| n as usize);
                        widgets.push(note_widget(vn, line, caption));
                    }
                } else {
                    let media_id = item.get("media_id").and_then(Value::as_str);
                    let media = if let Some(mid) = media_id {
                        vn.indexed.content.media.iter().find(|m| m.id == mid)
                    } else {
                        vn.indexed.content.media.iter().find(|m| m.kind == kind)
                    };
                    if let Some(m) = media {
                        let key = format!("{}:{}:{}", m.kind, note_id, m.id);
                        if seen.insert(key) {
                            let page = item.get("page").and_then(Value::as_u64).map(|p| p as u32);
                            widgets.push(media_widget(vn, m, page, None, caption));
                        }
                    }
                }
            }
            let summary = if en {
                format!("Attached {} cards", widgets.len())
            } else {
                format!("Dołączono {} kart", widgets.len())
            };
            Ok(json!({
                "result": { "presented": widgets.len() },
                "summary": summary,
                "widgets": widgets
            }))
        }

        _ => Err(anyhow!("Unknown tool: {name}")),
    }
}

pub fn is_mutation_tool(name: &str) -> bool {
    matches!(name, "toggle_todo" | "edit_note" | "create_note")
}

/// Apply a note-modifying agent tool cleanly to `next`, preserving vault encryption & read-only guards.
pub fn execute_mutation_tool(
    library: &mut Library,
    keys: &HashMap<Id, crate::crypto::Secret>,
    name: &str,
    args: &Value,
    scope_book_id: Option<Id>,
    en: bool,
) -> Result<Value> {
    use crate::model::{Content, Entry};
    use std::sync::Arc;

    match name {
        "toggle_todo" => {
            let id_str = args
                .get("note_id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing note_id"))?;
            let note_id = Id::parse_str(id_str.trim()).map_err(|_| anyhow!("Invalid note_id"))?;
            let line_hint = args.get("line").and_then(Value::as_u64).map(|l| l as usize);
            let task_query = args
                .get("task_text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let desired = args.get("checked").and_then(Value::as_bool);

            let (book, idx) = library.locate(note_id)?;
            if scope_book_id.is_some_and(|id| id != book.id) {
                anyhow::bail!("Note is outside the active notebook scope");
            }
            book.writable()?;
            let key = keys.get(&book.id);
            let entry = &book.data.notes[idx];
            let private = entry.hidden();
            let current = entry
                .read(key)?
                .ok_or_else(|| anyhow!("Note is locked in vault"))?;

            let mut lines: Vec<String> = current.body.split('\n').map(str::to_owned).collect();
            let is_task_line = |l: &str| {
                let t = l.trim_start();
                t.starts_with("- [ ]") || t.starts_with("- [x]") || t.starts_with("- [X]")
            };

            let target_idx = if let Some(ln) = line_hint
                && ln >= 1
                && ln <= lines.len()
                && is_task_line(&lines[ln - 1])
            {
                ln - 1
            } else if !task_query.is_empty() {
                let full_folded = fold(task_query);
                let terms = tokenize_query(task_query);
                lines
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| is_task_line(l))
                    .map(|(i, l)| (i, score_folded(&fold(l), &full_folded, &terms).0))
                    .filter(|(_, s)| *s > 0)
                    .max_by_key(|(_, s)| *s)
                    .map(|(i, _)| i)
                    .ok_or_else(|| anyhow!("Matching task not found in note"))?
            } else {
                lines
                    .iter()
                    .position(|l| is_task_line(l))
                    .ok_or_else(|| anyhow!("No tasks found in note"))?
            };

            let orig_line = &lines[target_idx];
            let indent_len = orig_line.len() - orig_line.trim_start().len();
            let trimmed = &orig_line[indent_len..];
            let was_checked = trimmed.starts_with("- [x]") || trimmed.starts_with("- [X]");
            let now_checked = desired.unwrap_or(!was_checked);
            let rest = trimmed.get(5..).unwrap_or("");
            let updated_line = format!(
                "{}- [{}]{}",
                &orig_line[..indent_len],
                if now_checked { "x" } else { " " },
                rest
            );
            let task_label = rest.trim().to_owned();
            lines[target_idx] = updated_line;

            let updated_content = Arc::new(Content {
                title: current.title.clone(),
                emoji: current.emoji.clone(),
                body: lines.join("\n"),
                media: current.media.clone(),
            });
            let mut updated_entry =
                Entry::write(note_id, updated_content.clone(), key.filter(|_| private))?;
            updated_entry.conflict_of = book.data.notes[idx].conflict_of;
            let book_name = book.data.name.clone();
            let book_color = book.data.color.clone();
            book.data.notes[idx] = updated_entry;

            let summary = if en {
                if now_checked {
                    format!("Completed task “{}”", truncate_chars(&task_label, 48))
                } else {
                    format!("Unchecked task “{}”", truncate_chars(&task_label, 48))
                }
            } else if now_checked {
                format!("Odznaczono zadanie „{}”", truncate_chars(&task_label, 48))
            } else {
                format!("Przywrócono zadanie „{}”", truncate_chars(&task_label, 48))
            };
            Ok(json!({
                "mutated": true,
                "result": {
                    "noteId": note_id,
                    "title": updated_content.title,
                    "line": target_idx + 1,
                    "task": task_label,
                    "checked": now_checked,
                },
                "summary": summary,
                "widgets": [{
                    "kind": "note",
                    "noteId": note_id,
                    "noteTitle": updated_content.title,
                    "noteEmoji": updated_content.emoji,
                    "bookName": book_name,
                    "bookColor": book_color,
                    "line": target_idx + 1,
                    "snippet": format!("{} {}", if now_checked { "✓" } else { "○" }, task_label),
                }]
            }))
        }

        "edit_note" => {
            let id_str = args
                .get("note_id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing note_id"))?;
            let note_id = Id::parse_str(id_str.trim()).map_err(|_| anyhow!("Invalid note_id"))?;
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("append");
            let content_arg = args.get("content").and_then(Value::as_str).unwrap_or("");
            let find_text = args.get("find_text").and_then(Value::as_str).unwrap_or("");
            let new_title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let (book, idx) = library.locate(note_id)?;
            if scope_book_id.is_some_and(|id| id != book.id) {
                anyhow::bail!("Note is outside the active notebook scope");
            }
            book.writable()?;
            let key = keys.get(&book.id);
            let entry = &book.data.notes[idx];
            let private = entry.hidden();
            let current = entry
                .read(key)?
                .ok_or_else(|| anyhow!("Note is locked in vault"))?;

            let next_body = match mode {
                "append" => {
                    if content_arg.is_empty() {
                        current.body.clone()
                    } else if current.body.is_empty() {
                        content_arg.to_owned()
                    } else if current.body.ends_with('\n') {
                        format!("{}{}", current.body, content_arg)
                    } else {
                        format!("{}\n{}", current.body, content_arg)
                    }
                }
                "prepend" => {
                    if content_arg.is_empty() {
                        current.body.clone()
                    } else if current.body.is_empty() {
                        content_arg.to_owned()
                    } else {
                        format!("{}\n{}", content_arg, current.body)
                    }
                }
                "replace" => {
                    if find_text.is_empty() {
                        anyhow::bail!("Missing find_text for replace mode");
                    }
                    if !current.body.contains(find_text) {
                        anyhow::bail!("find_text not found in note");
                    }
                    current.body.replacen(find_text, content_arg, 1)
                }
                "set_body" => content_arg.to_owned(),
                _ => anyhow::bail!("Unknown edit mode: {mode}"),
            };

            let next_title = new_title.map_or_else(|| current.title.clone(), str::to_owned);
            let updated_content = Arc::new(Content {
                title: next_title.clone(),
                emoji: current.emoji.clone(),
                body: next_body.clone(),
                media: current.media.clone(),
            });
            let mut updated_entry =
                Entry::write(note_id, updated_content.clone(), key.filter(|_| private))?;
            updated_entry.conflict_of = book.data.notes[idx].conflict_of;
            let book_name = book.data.name.clone();
            let book_color = book.data.color.clone();
            book.data.notes[idx] = updated_entry;

            let title_label = if next_title.is_empty() {
                if en { "Untitled" } else { "Bez tytułu" }
            } else {
                next_title.as_str()
            };
            let summary = if en {
                format!("Updated note “{title_label}”")
            } else {
                format!("Zaktualizowano notatkę „{title_label}”")
            };
            Ok(json!({
                "mutated": true,
                "result": {
                    "noteId": note_id,
                    "title": next_title,
                    "mode": mode,
                    "updated": true,
                },
                "summary": summary,
                "widgets": [{
                    "kind": "note",
                    "noteId": note_id,
                    "noteTitle": next_title,
                    "noteEmoji": updated_content.emoji,
                    "bookName": book_name,
                    "bookColor": book_color,
                    "line": 0,
                    "snippet": truncate_chars(content_arg.lines().next().unwrap_or(&next_body), 140),
                }]
            }))
        }

        "create_note" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let body = args
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let emoji = args
                .get("emoji")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let target_book_id = parse_optional_book_id(args, scope_book_id);
            let book = if let Some(bid) = target_book_id {
                library.book_mut(bid)?
            } else {
                library
                    .books
                    .iter_mut()
                    .find(|b| !b.read_only())
                    .ok_or_else(|| anyhow!("No writable notebook available"))?
            };
            book.writable()?;
            let note_id = Id::new_v4();
            let content = Arc::new(Content {
                title: title.clone(),
                emoji: emoji.clone(),
                body: body.clone(),
                media: Vec::new(),
            });
            book.data.notes.push(Entry::write(note_id, content, None)?);
            let book_name = book.data.name.clone();
            let book_color = book.data.color.clone();
            let title_label = if title.is_empty() {
                if en { "Untitled" } else { "Bez tytułu" }
            } else {
                title.as_str()
            };
            let summary = if en {
                format!("Created note “{title_label}”")
            } else {
                format!("Utworzono notatkę „{title_label}”")
            };
            Ok(json!({
                "mutated": true,
                "result": {
                    "noteId": note_id,
                    "bookName": book_name,
                    "title": title,
                    "created": true,
                },
                "summary": summary,
                "widgets": [{
                    "kind": "note",
                    "noteId": note_id,
                    "noteTitle": title,
                    "noteEmoji": emoji,
                    "bookName": book_name,
                    "bookColor": book_color,
                    "line": 0,
                    "snippet": truncate_chars(body.lines().next().unwrap_or(""), 140),
                }]
            }))
        }

        _ => Err(anyhow!("Unknown mutation tool: {name}")),
    }
}
