//! Pure-Rust PDF validation and per-page text extraction for full-text search and AI retrieval.

use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Maximum UTF-8 bytes of extracted text stored per PDF document.
pub const MAX_EXTRACTED_TEXT_BYTES: usize = 512 * 1024;
/// ASCII Form Feed separates per-page text inside `Media.text`.
pub const PAGE_SEPARATOR: char = '\u{000c}';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfSummary {
    pub pages: u32,
    pub page_texts: Vec<String>,
    pub combined_text: String,
}

/// Annotations use normalized coordinates in the displayed page (top-left origin).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Annotation {
    pub page: u32,
    #[serde(flatten)]
    pub mark: Mark,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Mark {
    Ink { points: Vec<[f32; 2]> },
    Highlight { rects: Vec<[f32; 4]> },
}

pub const MAX_ANNOTATIONS: usize = 2048;
pub const MAX_ANNOTATION_GEOMETRY: usize = 100_000;

impl Annotation {
    pub fn geometry_len(&self) -> usize {
        match &self.mark {
            Mark::Ink { points } => points.len(),
            Mark::Highlight { rects } => rects.len(),
        }
    }

    pub(crate) fn valid(&self) -> bool {
        fn normalized<const N: usize>(values: &[f32; N]) -> bool {
            values.iter().all(|value| (0.0..=1.0).contains(value))
        }
        self.page > 0
            && match &self.mark {
                Mark::Ink { points } => !points.is_empty() && points.iter().all(normalized),
                Mark::Highlight { rects } => {
                    !rects.is_empty()
                        && rects
                            .iter()
                            .all(|r| normalized(r) && r[0] < r[2] && r[1] < r[3])
                }
            }
    }
}

/// ISO 32000-1 permits `%PDF-` anywhere within the first 1024 bytes.
pub fn is_pdf_header(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.windows(5).any(|w| w == b"%PDF-")
}

/// Normalize extracted PDF page text: clean control characters and collapse noisy runs
/// while preserving line breaks and paragraphs.
fn clean_page_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(32768));
    let mut prev_blank = false;
    for line in raw.lines() {
        let mut cleaned_line = String::with_capacity(line.len());
        let mut prev_space = false;
        for ch in line.chars() {
            if ch == '\0' || ch == PAGE_SEPARATOR {
                continue;
            }
            if ch.is_control() && ch != '\t' {
                continue;
            }
            if ch.is_whitespace() {
                if !prev_space && !cleaned_line.is_empty() {
                    cleaned_line.push(' ');
                    prev_space = true;
                }
            } else {
                cleaned_line.push(ch);
                prev_space = false;
            }
        }
        let trimmed = cleaned_line.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !prev_blank {
                out.push('\n');
                prev_blank = true;
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
            prev_blank = false;
        }
    }
    out.trim().to_owned()
}

/// Fallback page counter when text extraction fails (e.g. image-only/scanned PDFs).
fn fallback_page_count(bytes: &[u8]) -> u32 {
    // Count `/Type /Page` (not `/Pages`) occurrences cleanly.
    let mut count = 0u32;
    let mut i = 0;
    while i + 5 < bytes.len() {
        if &bytes[i..i + 5] == b"/Type" {
            let mut j = i + 5;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j..j + 5) == Some(b"/Page")
                && !matches!(
                    bytes.get(j + 5),
                    Some(b's' | b'S') | Some(b'a'..=b'z') | Some(b'A'..=b'Z')
                )
            {
                count = count.saturating_add(1);
                i = j + 5;
                continue;
            }
        }
        i += 1;
    }
    count.max(1)
}

/// Join cleaned page texts with `\x0c`, bounded cleanly at `MAX_EXTRACTED_TEXT_BYTES`.
fn join_bounded(pages: &[String]) -> String {
    let mut out = String::new();
    for (idx, page) in pages.iter().enumerate() {
        if idx > 0 {
            if out.len() + 1 > MAX_EXTRACTED_TEXT_BYTES {
                break;
            }
            out.push(PAGE_SEPARATOR);
        }
        let remaining = MAX_EXTRACTED_TEXT_BYTES.saturating_sub(out.len());
        if remaining == 0 {
            break;
        }
        if page.len() <= remaining {
            out.push_str(page);
        } else {
            let mut cut = remaining;
            while cut > 0 && !page.is_char_boundary(cut) {
                cut -= 1;
            }
            out.push_str(&page[..cut]);
            break;
        }
    }
    out
}

/// Extract per-page text and page count from raw PDF bytes safely (never panics).
pub fn extract_pdf(bytes: &[u8]) -> Result<PdfSummary> {
    ensure!(is_pdf_header(bytes), "Invalid PDF document");
    let extracted = catch_unwind(AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem_by_pages(bytes)
    }));
    match extracted {
        Ok(Ok(raw_pages)) if !raw_pages.is_empty() => {
            let page_texts: Vec<String> = raw_pages.iter().map(|p| clean_page_text(p)).collect();
            let pages = u32::try_from(page_texts.len()).unwrap_or(u32::MAX).max(1);
            let combined_text = join_bounded(&page_texts);
            Ok(PdfSummary {
                pages,
                page_texts,
                combined_text,
            })
        }
        _ => {
            // Try single-string extraction before falling back to page-count only.
            let single = catch_unwind(AssertUnwindSafe(|| {
                pdf_extract::extract_text_from_mem(bytes)
            }))
            .ok()
            .and_then(|r| r.ok())
            .map(|t| clean_page_text(&t))
            .unwrap_or_default();
            let pages = fallback_page_count(bytes);
            let page_texts = if single.is_empty() {
                vec![String::new(); pages as usize]
            } else {
                let mut v = vec![single];
                v.resize(pages as usize, String::new());
                v
            };
            let combined_text = join_bounded(&page_texts);
            Ok(PdfSummary {
                pages,
                page_texts,
                combined_text,
            })
        }
    }
}

pub fn extract_pdf_from_base64(data: &str) -> Result<PdfSummary> {
    let bytes = STANDARD
        .decode(data.as_bytes())
        .map_err(|_| anyhow!("Invalid base64 PDF payload"))?;
    extract_pdf(&bytes)
}

/// Split stored `Media.text` into 1-based `(page_number, text)` pairs.
pub fn split_pages(text: &str) -> Vec<(u32, &str)> {
    text.split(PAGE_SEPARATOR)
        .enumerate()
        .map(|(i, page)| ((i + 1) as u32, page))
        .collect()
}
