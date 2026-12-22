use chrono::NaiveDate;
use notatnik_core::feed::validate_public_url;
use notatnik_core::note_links::NoteLink;
use notatnik_core::table_query::Query;
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
}

impl Marks {
    pub fn get(self, mark: Mark) -> bool {
        match mark {
            Mark::Bold => self.bold,
            Mark::Italic => self.italic,
            Mark::Strike => self.strike,
        }
    }

    pub fn set(&mut self, mark: Mark, val: bool) {
        match mark {
            Mark::Bold => self.bold = val,
            Mark::Italic => self.italic = val,
            Mark::Strike => self.strike = val,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            strike: self.strike || other.strike,
        }
    }

    pub fn is_empty(self) -> bool {
        !self.bold && !self.italic && !self.strike
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Strike,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateTag {
    pub date: String,
    pub repeat: Option<(u32, char)>,
}

impl DateTag {
    pub fn parse(raw: &str) -> Option<Self> {
        let inner = raw.strip_prefix("@{")?.strip_suffix('}')?;
        let (day, rule) = inner
            .split_once('|')
            .map_or((inner, None), |(a, b)| (a, Some(b)));
        if day.len() != 10 || day.starts_with("0000") {
            return None;
        }
        let parsed = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
        if parsed.to_string() != day {
            return None;
        }
        let repeat = if let Some(rule) = rule {
            let (num, unit_str) = rule.split_at_checked(rule.len().checked_sub(1)?)?;
            if num.is_empty()
                || num.len() > 3
                || num.starts_with('0')
                || !num.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let every: u32 = num.parse().ok()?;
            if !(1..=365).contains(&every) {
                return None;
            }
            let unit = unit_str.chars().next()?;
            if !matches!(unit, 'd' | 'w' | 'm') {
                return None;
            }
            Some((every, unit))
        } else {
            None
        };
        Some(Self {
            date: day.to_owned(),
            repeat,
        })
    }

    pub fn to_markdown(&self) -> String {
        if let Some((every, unit)) = self.repeat {
            format!("@{{{}|{}{}}}", self.date, every, unit)
        } else {
            format!("@{{{}}}", self.date)
        }
    }

    pub fn short_text(&self, lang: &str) -> String {
        if let Ok(d) = NaiveDate::parse_from_str(&self.date, "%Y-%m-%d") {
            let months_pl = [
                "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
            ];
            let months_en = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m = chrono::Datelike::month0(&d) as usize;
            let day = chrono::Datelike::day(&d);
            let year = chrono::Datelike::year(&d);
            let current_year = chrono::Datelike::year(&chrono::Local::now().date_naive());
            let month = if lang == "en" {
                months_en[m]
            } else {
                months_pl[m]
            };
            if year == current_year {
                format!("{day} {month}")
            } else {
                format!("{day} {month} {year}")
            }
        } else {
            self.date.clone()
        }
    }

    pub fn short_repeat_text(&self, lang: &str) -> Option<String> {
        let (every, unit) = self.repeat?;
        let unit = match (lang == "en", unit) {
            (true, 'd') => "d",
            (true, 'w') => "wk",
            (true, 'm') => "mo",
            (false, 'd') if every == 1 => "dz",
            (false, 'd') => "dni",
            (false, 'w') => "tyg",
            (false, 'm') => "mies",
            _ => return None,
        };
        Some(format!("{every} {unit}"))
    }

    pub fn display_label(&self, lang: &str) -> String {
        let formatted = self.short_text(lang);
        if let Some(repeat) = self.short_repeat_text(lang) {
            format!("\u{00A0}\u{2002}\u{2002}{formatted}\u{2002}\u{202F}↻\u{00A0}{repeat}\u{00A0}")
        } else {
            format!("\u{00A0}\u{2002}\u{2002}{formatted}\u{00A0}")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Text { text: String, marks: Marks },
    Date(DateTag),
    Link(NoteLink),
    Query(Box<Query>),
    Formula(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading {
        level: u8,
    },
    Bullet,
    Toggle {
        heading: Option<u8>,
        collapsed: bool,
    },
    Task {
        checked: bool,
    },
}

impl BlockKind {
    pub fn heading_level(self) -> Option<u8> {
        match self {
            Self::Heading { level } => Some(level),
            Self::Toggle { heading, .. } => heading,
            _ => None,
        }
    }

    fn with_disclosure(self) -> Self {
        match self {
            Self::Toggle {
                heading: Some(level),
                ..
            } => Self::Heading { level },
            Self::Toggle { heading: None, .. } => Self::Bullet,
            kind => Self::Toggle {
                heading: kind.heading_level(),
                collapsed: false,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text {
        kind: BlockKind,
        runs: Vec<Run>,
        depth: usize,
    },
    Media {
        id: String,
        depth: usize,
    },
}

impl Block {
    pub fn empty_paragraph() -> Self {
        Self::Text {
            kind: BlockKind::Paragraph,
            runs: Vec::new(),
            depth: 0,
        }
    }

    pub fn is_media(&self) -> bool {
        matches!(self, Self::Media { .. })
    }

    pub fn kind(&self) -> Option<BlockKind> {
        match self {
            Self::Text { kind, .. } => Some(*kind),
            Self::Media { .. } => None,
        }
    }

    pub fn depth(&self) -> usize {
        match self {
            Self::Text { depth, .. } | Self::Media { depth, .. } => *depth,
        }
    }

    fn set_depth(&mut self, value: usize) {
        match self {
            Self::Text { depth, .. } | Self::Media { depth, .. } => *depth = value,
        }
    }
}

/// Nearest toggle whose indented body contains the block.
/// A toggle owns the following run of blocks that are indented deeper than it.
pub fn toggle_parents(blocks: &[Block]) -> Vec<Option<usize>> {
    let mut stack = Vec::<(usize, usize)>::new();
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let depth = block.depth();
            while stack
                .last()
                .is_some_and(|(_, parent_depth)| depth <= *parent_depth)
            {
                stack.pop();
            }
            let parent = stack.last().map(|(parent, _)| *parent);
            if matches!(block.kind(), Some(BlockKind::Toggle { .. })) {
                stack.push((index, depth));
            }
            parent
        })
        .collect()
}

/// Parent depth of `block`, recorded so the next row can keep the same scope.
pub fn enclosing_toggle_depth(stack: &mut Vec<usize>, block: &Block) -> Option<usize> {
    let depth = block.depth();
    while stack.last().is_some_and(|parent| depth <= *parent) {
        stack.pop();
    }
    let parent = stack.last().copied();
    if matches!(block.kind(), Some(BlockKind::Toggle { .. })) {
        stack.push(depth);
    }
    parent
}

/// Each hidden row points at the outermost closed toggle that contains it.
pub fn hidden_blocks(blocks: &[Block]) -> Vec<Option<usize>> {
    let parents = toggle_parents(blocks);
    parents
        .iter()
        .map(|parent| {
            let mut owner = *parent;
            let mut outermost = None;
            while let Some(parent_index) = owner {
                if matches!(
                    blocks[parent_index].kind(),
                    Some(BlockKind::Toggle {
                        collapsed: true,
                        ..
                    })
                ) {
                    outermost = Some(parent_index);
                }
                owner = parents[parent_index];
            }
            outermost
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct DocPos {
    pub block: usize,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocSelection {
    pub anchor: DocPos,
    pub head: DocPos,
}

impl DocSelection {
    pub fn collapsed(pos: DocPos) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn is_collapsed(self) -> bool {
        self.anchor == self.head
    }

    pub fn ordered(self) -> (DocPos, DocPos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplaySpanKind {
    Text(Marks),
    Date(DateTag),
    Link(NoteLink),
    Query(Box<Query>),
    Formula(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplaySpan {
    pub range: Range<usize>,
    pub run_index: usize,
    pub kind: DisplaySpanKind,
}

#[derive(Clone, Debug)]
pub struct ProjectedBlock {
    pub text: String,
    pub spans: Vec<DisplaySpan>,
}

impl ProjectedBlock {
    pub fn without_link_labels(&self) -> std::borrow::Cow<'_, str> {
        let mut spans = self
            .spans
            .iter()
            .filter(|span| matches!(span.kind, DisplaySpanKind::Link(_)))
            .peekable();
        if spans.peek().is_none() {
            return std::borrow::Cow::Borrowed(&self.text);
        }
        let mut text = self.text.clone();
        for span in spans {
            text.replace_range(span.range.clone(), &" ".repeat(span.range.len()));
        }
        std::borrow::Cow::Owned(text)
    }
}

pub fn normalize_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for run in runs {
        match run {
            run @ (Run::Date(_) | Run::Link(_) | Run::Query(_) | Run::Formula(_)) => out.push(run),
            Run::Text { text, marks } => {
                if text.is_empty() {
                    continue;
                }
                if let Some(Run::Text {
                    text: prev,
                    marks: prev_marks,
                }) = out.last_mut()
                    && *prev_marks == marks
                {
                    prev.push_str(&text);
                    continue;
                }
                out.push(Run::Text { text, marks });
            }
        }
    }
    out
}

fn count_stars(bytes: &[u8], at: usize) -> usize {
    let mut n = 0;
    while at + n < bytes.len() && bytes[at + n] == b'*' {
        n += 1;
    }
    n
}

fn find_closing_triple_star(s: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        if b[i] == b'*' {
            let count = count_stars(b, i);
            if count >= 3 && i > from {
                return Some(i);
            }
            i += count;
            continue;
        }
        i += 1;
    }
    None
}

fn find_closing_double_star(s: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    let mut inner_italic = false;
    while i < b.len() {
        if b[i] == b'*' {
            let count = count_stars(b, i);
            if count >= 3 {
                return Some(if inner_italic { i + 1 } else { i });
            }
            if count == 2 {
                if i > from {
                    return Some(i);
                }
                i += 2;
                continue;
            }
            let surrounded = i > from && b[i - 1] == b' ' && i + 1 < b.len() && b[i + 1] == b' ';
            if !surrounded {
                inner_italic = !inner_italic;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    None
}

fn find_closing_single_star(s: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    let mut inner_bold = false;
    while i < b.len() {
        if b[i] == b'*' {
            let count = count_stars(b, i);
            if count >= 3 {
                return Some(if inner_bold { i + 2 } else { i });
            }
            if count == 2 {
                inner_bold = !inner_bold;
                i += 2;
                continue;
            }
            if i > from {
                let prev_space = b[i - 1] == b' ';
                let next_space = i + 1 < b.len() && b[i + 1] == b' ';
                if !(prev_space && next_space) {
                    return Some(i);
                }
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    None
}

fn parse_inline_inner(input: &str, active: Marks) -> Vec<Run> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let flush = |out: &mut Vec<Run>, buf: &mut String, active: Marks| {
        if !buf.is_empty() {
            out.push(Run::Text {
                text: std::mem::take(buf),
                marks: active,
            });
        }
    };

    let syntax = if notatnik_core::variables::may_contain_syntax(input) {
        let mut syntax = input.as_bytes().to_vec();
        for range in notatnik_core::variables::literal_ranges(input) {
            for byte in &mut syntax[range] {
                if matches!(*byte, b'*' | b'~' | b'@') {
                    *byte = b' ';
                }
            }
        }
        std::borrow::Cow::Owned(String::from_utf8(syntax).expect("only ASCII syntax was replaced"))
    } else {
        std::borrow::Cow::Borrowed(input)
    };
    let bytes = syntax.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@'
            && let Some((source, len)) = notatnik_core::inline_math::from_prefix(&input[i..])
        {
            flush(&mut out, &mut buf, active);
            out.push(Run::Formula(source));
            i += len;
            continue;
        }
        if bytes[i] == b'@'
            && let Some((query, len)) = Query::from_prefix(&input[i..])
        {
            flush(&mut out, &mut buf, active);
            out.push(Run::Query(Box::new(query)));
            i += len;
            continue;
        }
        if bytes[i] == b'@'
            && let Some((link, len)) = NoteLink::from_prefix(&input[i..])
        {
            flush(&mut out, &mut buf, active);
            out.push(Run::Link(link));
            i += len;
            continue;
        }
        if bytes[i] == b'@'
            && bytes.get(i + 1) == Some(&b'{')
            && let Some(rel) = input[i + 2..].find('}')
            && rel <= 18
        {
            let close = i + 2 + rel;
            if let Some(tag) = DateTag::parse(&input[i..=close]) {
                flush(&mut out, &mut buf, active);
                out.push(Run::Date(tag));
                i = close + 1;
                continue;
            }
        }
        if !active.strike
            && bytes[i] == b'~'
            && bytes.get(i + 1) == Some(&b'~')
            && let Some(rel) = syntax[i + 2..].find("~~")
            && rel > 0
        {
            let end = i + 2 + rel;
            flush(&mut out, &mut buf, active);
            let mut next = active;
            next.strike = true;
            out.extend(parse_inline_inner(&input[i + 2..end], next));
            i = end + 2;
            continue;
        }
        if bytes[i] == b'*' {
            let stars = count_stars(bytes, i);
            if stars >= 3
                && !active.bold
                && !active.italic
                && let Some(end) = find_closing_triple_star(&syntax, i + 3)
            {
                flush(&mut out, &mut buf, active);
                let mut next = active;
                next.bold = true;
                next.italic = true;
                out.extend(parse_inline_inner(&input[i + 3..end], next));
                i = end + 3;
                continue;
            }
            if stars >= 2
                && !active.bold
                && let Some(end) = find_closing_double_star(&syntax, i + 2)
            {
                flush(&mut out, &mut buf, active);
                let mut next = active;
                next.bold = true;
                out.extend(parse_inline_inner(&input[i + 2..end], next));
                i = end + 2;
                continue;
            }
            if !active.italic && (stars == 1 || (stars >= 3 && active.bold)) {
                let prev_space = i > 0 && bytes[i - 1] == b' ';
                let next_space = i + 1 < bytes.len() && bytes[i + 1] == b' ';
                if !(prev_space && next_space)
                    && let Some(end) = find_closing_single_star(&syntax, i + 1)
                {
                    flush(&mut out, &mut buf, active);
                    let mut next = active;
                    next.italic = true;
                    out.extend(parse_inline_inner(&input[i + 1..end], next));
                    i = end + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut out, &mut buf, active);
    normalize_runs(out)
}

pub fn parse_inline_runs(line: &str) -> Vec<Run> {
    parse_inline_inner(line, Marks::default())
}

fn standalone_web_link(line: &str) -> Option<Vec<Run>> {
    let trimmed = line.trim();
    let link = NoteLink::web(trimmed)?;
    let NoteLink::Web { url, .. } = &link else {
        return None;
    };
    validate_public_url(url.as_str())?;
    let start = line.len() - line.trim_start().len();
    let mut runs = Vec::new();
    if start > 0 {
        runs.push(Run::Text {
            text: line[..start].to_owned(),
            marks: Marks::default(),
        });
    }
    runs.push(Run::Link(link));
    let tail = &line[start + trimmed.len()..];
    if !tail.is_empty() {
        runs.push(Run::Text {
            text: tail.to_owned(),
            marks: Marks::default(),
        });
    }
    Some(runs)
}

fn parse_note_line_runs(line: &str) -> Vec<Run> {
    standalone_web_link(line).unwrap_or_else(|| parse_inline_runs(line))
}

const MARK_ORDER: [Mark; 3] = [Mark::Strike, Mark::Bold, Mark::Italic];
fn mark_delim(mark: Mark) -> &'static str {
    match mark {
        Mark::Strike => "~~",
        Mark::Bold => "**",
        Mark::Italic => "*",
    }
}

pub fn serialize_inline_runs(runs: &[Run]) -> String {
    let normalized = normalize_runs(runs.to_vec());
    let mut out = String::new();
    let mut open: Vec<Mark> = Vec::new();

    let close_until = |out: &mut String, open: &mut Vec<Mark>, desired: Marks| {
        while let Some(&top) = open.last() {
            if desired.get(top) {
                break;
            }
            open.pop();
            out.push_str(mark_delim(top));
        }
        if let Some(idx) = open.iter().position(|&m| !desired.get(m)) {
            while open.len() > idx {
                let m = open.pop().unwrap();
                out.push_str(mark_delim(m));
            }
        }
    };

    for run in normalized {
        match run {
            Run::Date(tag) => {
                close_until(&mut out, &mut open, Marks::default());
                out.push_str(&tag.to_markdown());
            }
            Run::Formula(source) => {
                close_until(&mut out, &mut open, Marks::default());
                out.push_str(&notatnik_core::inline_math::markup(&source));
            }
            Run::Query(query) => {
                close_until(&mut out, &mut open, Marks::default());
                out.push_str(&query.markup());
            }
            Run::Link(link) => {
                close_until(&mut out, &mut open, Marks::default());
                out.push_str(&link.markup());
            }
            Run::Text { text, marks } => {
                close_until(&mut out, &mut open, marks);
                for mark in MARK_ORDER {
                    if marks.get(mark) && !open.contains(&mark) {
                        open.push(mark);
                        out.push_str(mark_delim(mark));
                    }
                }
                out.push_str(&text);
            }
        }
    }
    close_until(&mut out, &mut open, Marks::default());
    out
}

pub fn media_id_from_line(line: &str) -> Option<&str> {
    let id = line.trim().strip_prefix("!{")?.strip_suffix('}')?;
    if !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        Some(id)
    } else {
        None
    }
}

pub fn parse_block_line(line: &str) -> Block {
    let body = line.trim_start_matches('\t');
    let depth = line.len() - body.len();
    if let Some(id) = media_id_from_line(body) {
        return Block::Media {
            id: id.to_owned(),
            depth,
        };
    }
    let (kind, prefix) = block_prefix(body);
    Block::Text {
        kind,
        runs: parse_note_line_runs(&body[prefix..]),
        depth,
    }
}

fn block_prefix(line: &str) -> (BlockKind, usize) {
    for (prefix, checked) in [("- [x]", true), ("- [X]", true), ("- [ ]", false)] {
        if let Some(rest) = line.strip_prefix(prefix) {
            if rest.is_empty() || rest.starts_with(' ') {
                return (
                    BlockKind::Task { checked },
                    prefix.len() + usize::from(!rest.is_empty()),
                );
            }
        }
    }
    if line.starts_with("- [>] ") {
        return (
            BlockKind::Toggle {
                heading: None,
                collapsed: false,
            },
            6,
        );
    }
    for (level, prefix) in [(1, "# "), (2, "## "), (3, "### ")] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return if rest.starts_with("[>] ") {
                (
                    BlockKind::Toggle {
                        heading: Some(level),
                        collapsed: false,
                    },
                    prefix.len() + 4,
                )
            } else {
                (BlockKind::Heading { level }, prefix.len())
            };
        }
    }
    if line.starts_with("- ") {
        return (BlockKind::Bullet, 2);
    }
    (BlockKind::Paragraph, 0)
}

pub fn serialize_block(block: &Block) -> String {
    let indent = "\t".repeat(block.depth());
    match block {
        Block::Media { id, .. } => format!("{indent}!{{{id}}}"),
        Block::Text { kind, runs, .. } => {
            let heading_prefix = |level| match level {
                1 => "# ",
                3 => "### ",
                _ => "## ",
            };
            let prefix = match *kind {
                BlockKind::Paragraph => "",
                BlockKind::Heading { level } => heading_prefix(level),
                BlockKind::Toggle {
                    heading: Some(level),
                    ..
                } => heading_prefix(level),
                BlockKind::Toggle { heading: None, .. } | BlockKind::Bullet => "- ",
                BlockKind::Task { checked: false } => "- [ ] ",
                BlockKind::Task { checked: true } => "- [x] ",
            };
            let marker = if matches!(kind, BlockKind::Toggle { .. }) {
                "[>] "
            } else {
                ""
            };
            format!("{indent}{prefix}{marker}{}", serialize_inline_runs(runs))
        }
    }
}

pub fn project_runs(runs: &[Run], lang: &str) -> ProjectedBlock {
    let mut text = String::new();
    let mut spans = Vec::with_capacity(runs.len());
    for (run_index, run) in runs.iter().enumerate() {
        let start = text.len();
        match run {
            Run::Text { text: chunk, marks } => {
                if chunk.is_empty() {
                    continue;
                }
                text.push_str(chunk);
                spans.push(DisplaySpan {
                    range: start..text.len(),
                    run_index,
                    kind: DisplaySpanKind::Text(*marks),
                });
            }
            Run::Formula(source) => {
                text.push('\u{fffc}');
                spans.push(DisplaySpan {
                    range: start..text.len(),
                    run_index,
                    kind: DisplaySpanKind::Formula(source.clone()),
                });
            }
            Run::Query(query) => {
                // A fixed object character keeps selection offsets stable as results change.
                text.push('\u{fffc}');
                spans.push(DisplaySpan {
                    range: start..text.len(),
                    run_index,
                    kind: DisplaySpanKind::Query(query.clone()),
                });
            }
            Run::Link(link) => {
                text.push_str(&link.pill());
                spans.push(DisplaySpan {
                    range: start..text.len(),
                    run_index,
                    kind: DisplaySpanKind::Link(link.clone()),
                });
            }
            Run::Date(tag) => {
                let label = tag.display_label(lang);
                text.push_str(&label);
                spans.push(DisplaySpan {
                    range: start..text.len(),
                    run_index,
                    kind: DisplaySpanKind::Date(tag.clone()),
                });
            }
        }
    }
    ProjectedBlock { text, spans }
}

/// Produce clean, syntax-free preview text for search results and calendar agenda.
pub fn plain_snippet(line: &str, lang: &str, agenda: bool) -> String {
    match parse_block_line(line) {
        Block::Media { .. } => String::new(),
        Block::Text { kind, runs, .. } => {
            let mut out = String::new();
            match kind {
                BlockKind::Task { checked: false } => out.push_str("○ "),
                BlockKind::Task { checked: true } => out.push_str("✓ "),
                BlockKind::Bullet => out.push_str("• "),
                _ => {}
            }
            for run in runs {
                match run {
                    Run::Text { text, .. } => out.push_str(&text),
                    Run::Query(query) => out.push_str(&query.label("…", lang)),
                    Run::Formula(source) => out.push_str(&source),
                    Run::Link(link) => out.push_str(&link.label()),
                    Run::Date(tag) => {
                        if agenda {
                            if let Some((every, unit)) = tag.repeat {
                                out.push_str(&format!("↻ {every}{unit}"));
                            }
                        } else {
                            out.push_str(&tag.short_text(lang));
                            if tag.repeat.is_some() {
                                out.push_str(" ↻");
                            }
                        }
                    }
                }
            }
            out.trim().to_owned()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateEditTarget {
    Existing {
        block: usize,
        run_index: usize,
    },
    InsertAtCursor,
    ReplaceSuggestion {
        block: usize,
        range: Range<usize>,
        text: String,
    },
}

#[derive(Clone, Debug)]
enum HistoryBlocks {
    Document(Vec<Block>),
    Local { index: usize, block: Block },
}

#[derive(Clone, Debug)]
struct Snapshot {
    blocks: HistoryBlocks,
    selection: DocSelection,
}

impl Snapshot {
    fn swap(self, doc: &mut RichDoc) -> Self {
        let blocks = match self.blocks {
            HistoryBlocks::Document(blocks) => {
                HistoryBlocks::Document(std::mem::replace(&mut doc.blocks, blocks))
            }
            HistoryBlocks::Local { index, block } => HistoryBlocks::Local {
                index,
                block: std::mem::replace(&mut doc.blocks[index], block),
            },
        };
        doc.pending_marks = None;
        Self {
            blocks,
            selection: std::mem::replace(&mut doc.selection, self.selection),
        }
    }

    fn keep_before_reload(&mut self, current: &[Block]) {
        if let HistoryBlocks::Local { index, block } = &self.blocks {
            let mut document = current.to_vec();
            document[*index] = block.clone();
            self.blocks = HistoryBlocks::Document(document);
        }
    }
}

#[derive(Clone, Debug)]
pub struct RichDoc {
    pub blocks: Vec<Block>,
    pub selection: DocSelection,
    pub pending_marks: Option<Marks>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_copied: Option<(String, String)>, // (plain_text, markdown)
}

impl RichDoc {
    pub fn from_markdown(body: &str) -> Self {
        let blocks: Vec<Block> = body.split('\n').map(parse_block_line).collect();
        let blocks = if blocks.is_empty() {
            vec![Block::empty_paragraph()]
        } else {
            blocks
        };
        Self {
            blocks,
            selection: DocSelection::collapsed(DocPos {
                block: 0,
                offset: 0,
            }),
            pending_marks: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_copied: None,
        }
    }

    pub fn to_markdown(&self) -> String {
        self.blocks
            .iter()
            .map(serialize_block)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn replace_from_markdown(&mut self, body: &str, lang: &str) {
        let old_pos = self.selection.head;
        if let Some(snapshot) = self.undo.last_mut() {
            snapshot.keep_before_reload(&self.blocks);
        }
        if let Some(snapshot) = self.redo.last_mut() {
            snapshot.keep_before_reload(&self.blocks);
        }
        let blocks: Vec<Block> = body.split('\n').map(parse_block_line).collect();
        self.blocks = if blocks.is_empty() {
            vec![Block::empty_paragraph()]
        } else {
            blocks
        };
        let block_idx = old_pos.block.min(self.blocks.len() - 1);
        let max_off = self.block_display_len(block_idx, lang);
        let clamped = self.clamp_pos_in_block(block_idx, old_pos.offset.min(max_off), lang, false);
        self.selection = DocSelection::collapsed(clamped);
        self.pending_marks = None;
    }

    fn push_undo(&mut self) {
        self.record_undo(HistoryBlocks::Document(self.blocks.clone()));
    }

    fn push_local_undo(&mut self, index: usize) {
        self.record_undo(HistoryBlocks::Local {
            index,
            block: self.blocks[index].clone(),
        });
    }

    fn record_undo(&mut self, blocks: HistoryBlocks) {
        self.undo.push(Snapshot {
            blocks,
            selection: self.selection,
        });
        if self.undo.len() > 120 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        let next = prev.swap(self);
        self.redo.push(next);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let prev = next.swap(self);
        self.undo.push(prev);
        true
    }

    pub fn block_display_len(&self, block_idx: usize, lang: &str) -> usize {
        match &self.blocks[block_idx] {
            Block::Media { .. } => 0,
            Block::Text { runs, .. } => project_runs(runs, lang).text.len(),
        }
    }

    /// Snap byte offset to valid UTF-8 boundary and outside the interior of atomic Date pills.
    pub fn clamp_pos_in_block(
        &self,
        block_idx: usize,
        offset: usize,
        lang: &str,
        prefer_right: bool,
    ) -> DocPos {
        let block_idx = block_idx.min(self.blocks.len().saturating_sub(1));
        match &self.blocks[block_idx] {
            Block::Media { .. } => DocPos {
                block: block_idx,
                offset: 0,
            },
            Block::Text { runs, .. } => {
                let proj = project_runs(runs, lang);
                let mut off = offset.min(proj.text.len());
                while off > 0 && !proj.text.is_char_boundary(off) {
                    off -= 1;
                }
                for span in &proj.spans {
                    if !matches!(span.kind, DisplaySpanKind::Text(_))
                        && off > span.range.start
                        && off < span.range.end
                    {
                        off = if prefer_right {
                            span.range.end
                        } else {
                            span.range.start
                        };
                        break;
                    }
                }
                DocPos {
                    block: block_idx,
                    offset: off,
                }
            }
        }
    }

    pub fn date_at_point(
        &self,
        block_idx: usize,
        offset: usize,
        lang: &str,
    ) -> Option<(usize, DateTag)> {
        let Block::Text { runs, .. } = self.blocks.get(block_idx)? else {
            return None;
        };
        let proj = project_runs(runs, lang);
        for span in proj.spans {
            if let DisplaySpanKind::Date(tag) = span.kind
                && offset >= span.range.start
                && offset <= span.range.end
                && (offset > span.range.start && offset < span.range.end
                    || (offset == span.range.start && !span.range.is_empty()))
            {
                return Some((span.run_index, tag));
            }
        }
        None
    }

    pub fn date_at_cursor(&self, lang: &str) -> Option<(usize, usize, DateTag)> {
        let pos = self.selection.head;
        let Block::Text { runs, .. } = self.blocks.get(pos.block)? else {
            return None;
        };
        let proj = project_runs(runs, lang);
        for span in proj.spans {
            if let DisplaySpanKind::Date(tag) = span.kind
                && (pos.offset == span.range.start || pos.offset == span.range.end)
            {
                return Some((pos.block, span.run_index, tag));
            }
        }
        None
    }

    pub fn active_marks(&self, lang: &str) -> Marks {
        if self.selection.is_collapsed() {
            if let Some(m) = self.pending_marks {
                return m;
            }
            let pos = self.selection.head;
            if let Some(Block::Text { runs, .. }) = self.blocks.get(pos.block) {
                let proj = project_runs(runs, lang);
                if pos.offset > 0 {
                    for span in &proj.spans {
                        if span.range.start < pos.offset && pos.offset <= span.range.end {
                            return match span.kind {
                                DisplaySpanKind::Text(m) => m,
                                DisplaySpanKind::Date(_)
                                | DisplaySpanKind::Link(_)
                                | DisplaySpanKind::Query(_)
                                | DisplaySpanKind::Formula(_) => Marks::default(),
                            };
                        }
                    }
                } else if let Some(first) = proj.spans.first() {
                    return match first.kind {
                        DisplaySpanKind::Text(m) => m,
                        DisplaySpanKind::Date(_)
                        | DisplaySpanKind::Link(_)
                        | DisplaySpanKind::Query(_)
                        | DisplaySpanKind::Formula(_) => Marks::default(),
                    };
                }
            }
            return Marks::default();
        }

        let (start, end) = self.selection.ordered();
        let mut has_text = false;
        let mut all = Marks {
            bold: true,
            italic: true,
            strike: true,
        };
        for bi in start.block..=end.block {
            let Block::Text { runs, .. } = &self.blocks[bi] else {
                continue;
            };
            let proj = project_runs(runs, lang);
            let lo = if bi == start.block { start.offset } else { 0 };
            let hi = if bi == end.block {
                end.offset
            } else {
                proj.text.len()
            };
            for span in proj.spans {
                if let DisplaySpanKind::Text(m) = span.kind
                    && span.range.start.max(lo) < span.range.end.min(hi)
                {
                    has_text = true;
                    all.bold &= m.bold;
                    all.italic &= m.italic;
                    all.strike &= m.strike;
                }
            }
        }
        if has_text { all } else { Marks::default() }
    }

    pub fn active_block_kind(&self) -> Option<BlockKind> {
        let pos = self.selection.head;
        match self.blocks.get(pos.block)? {
            Block::Text { kind, .. } => Some(*kind),
            Block::Media { .. } => None,
        }
    }

    pub fn select_all(&mut self, lang: &str) {
        let last = self.blocks.len().saturating_sub(1);
        let end_off = self.block_display_len(last, lang);
        self.selection = DocSelection {
            anchor: DocPos {
                block: 0,
                offset: 0,
            },
            head: DocPos {
                block: last,
                offset: end_off,
            },
        };
        self.pending_marks = None;
    }

    pub fn select_word_at(&mut self, pos: DocPos, lang: &str) {
        let Some(Block::Text { runs, .. }) = self.blocks.get(pos.block) else {
            return;
        };
        let proj = project_runs(runs, lang);
        let off = pos.offset.min(proj.text.len());
        // If clicked on a date pill, select the whole pill.
        for span in &proj.spans {
            if !matches!(span.kind, DisplaySpanKind::Text(_))
                && off >= span.range.start
                && off <= span.range.end
                && !span.range.is_empty()
            {
                self.selection = DocSelection {
                    anchor: DocPos {
                        block: pos.block,
                        offset: span.range.start,
                    },
                    head: DocPos {
                        block: pos.block,
                        offset: span.range.end,
                    },
                };
                self.pending_marks = None;
                return;
            }
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut start = off;
        for (idx, ch) in proj.text[..off].char_indices().rev() {
            if !is_word(ch) {
                break;
            }
            start = idx;
        }
        let mut end = off;
        for (idx, ch) in proj.text[off..].char_indices() {
            if !is_word(ch) {
                break;
            }
            end = off + idx + ch.len_utf8();
        }
        self.selection = DocSelection {
            anchor: self.clamp_pos_in_block(pos.block, start, lang, false),
            head: self.clamp_pos_in_block(pos.block, end, lang, true),
        };
        self.pending_marks = None;
    }

    pub fn select_block(&mut self, block_idx: usize, lang: &str) {
        if block_idx >= self.blocks.len() {
            return;
        }
        let len = self.block_display_len(block_idx, lang);
        self.selection = DocSelection {
            anchor: DocPos {
                block: block_idx,
                offset: 0,
            },
            head: DocPos {
                block: block_idx,
                offset: len,
            },
        };
        self.pending_marks = None;
    }

    pub fn move_horizontal(&mut self, forward: bool, word: bool, extend: bool, lang: &str) {
        if !extend && !self.selection.is_collapsed() {
            let (start, end) = self.selection.ordered();
            self.selection = DocSelection::collapsed(if forward { end } else { start });
            self.pending_marks = None;
            return;
        }
        let mut pos = self.selection.head;
        if forward {
            match &self.blocks[pos.block] {
                Block::Media { .. } => {
                    if pos.block + 1 < self.blocks.len() {
                        pos = DocPos {
                            block: pos.block + 1,
                            offset: 0,
                        };
                    }
                }
                Block::Text { runs, .. } => {
                    let proj = project_runs(runs, lang);
                    if pos.offset >= proj.text.len() {
                        if pos.block + 1 < self.blocks.len() {
                            pos = DocPos {
                                block: pos.block + 1,
                                offset: 0,
                            };
                        }
                    } else if let Some(date_span) = proj.spans.iter().find(|s| {
                        !matches!(s.kind, DisplaySpanKind::Text(_)) && s.range.start == pos.offset
                    }) {
                        pos.offset = date_span.range.end;
                    } else if word {
                        pos.offset = next_word_boundary(&proj.text, pos.offset);
                        pos = self.clamp_pos_in_block(pos.block, pos.offset, lang, true);
                    } else if let Some(ch) = proj.text[pos.offset..].chars().next() {
                        pos.offset += ch.len_utf8();
                        pos = self.clamp_pos_in_block(pos.block, pos.offset, lang, true);
                    }
                }
            }
        } else {
            match &self.blocks[pos.block] {
                Block::Media { .. } => {
                    if pos.block > 0 {
                        let prev = pos.block - 1;
                        pos = DocPos {
                            block: prev,
                            offset: self.block_display_len(prev, lang),
                        };
                    }
                }
                Block::Text { runs, .. } => {
                    let proj = project_runs(runs, lang);
                    if pos.offset == 0 {
                        if pos.block > 0 {
                            let prev = pos.block - 1;
                            pos = DocPos {
                                block: prev,
                                offset: self.block_display_len(prev, lang),
                            };
                        }
                    } else if let Some(date_span) = proj.spans.iter().find(|s| {
                        !matches!(s.kind, DisplaySpanKind::Text(_)) && s.range.end == pos.offset
                    }) {
                        pos.offset = date_span.range.start;
                    } else if word {
                        pos.offset = prev_word_boundary(&proj.text, pos.offset);
                        pos = self.clamp_pos_in_block(pos.block, pos.offset, lang, false);
                    } else if let Some(ch) = proj.text[..pos.offset].chars().next_back() {
                        pos.offset -= ch.len_utf8();
                        pos = self.clamp_pos_in_block(pos.block, pos.offset, lang, false);
                    }
                }
            }
        }
        if extend {
            self.selection.head = pos;
        } else {
            self.selection = DocSelection::collapsed(pos);
        }
        self.pending_marks = None;
    }

    pub fn move_to_block_edge(&mut self, end: bool, extend: bool, lang: &str) {
        let b = self.selection.head.block;
        let offset = if end {
            self.block_display_len(b, lang)
        } else {
            0
        };
        let pos = DocPos { block: b, offset };
        if extend {
            self.selection.head = pos;
        } else {
            self.selection = DocSelection::collapsed(pos);
        }
        self.pending_marks = None;
    }

    pub fn move_to_doc_edge(&mut self, end: bool, extend: bool, lang: &str) {
        let pos = if end {
            let b = self.blocks.len().saturating_sub(1);
            DocPos {
                block: b,
                offset: self.block_display_len(b, lang),
            }
        } else {
            DocPos {
                block: 0,
                offset: 0,
            }
        };
        if extend {
            self.selection.head = pos;
        } else {
            self.selection = DocSelection::collapsed(pos);
        }
        self.pending_marks = None;
    }

    fn ensure_text_block_at_cursor(&mut self) {
        let b = self.selection.head.block;
        if self.blocks[b].is_media() {
            let insert_at = b + 1;
            let mut next = Block::empty_paragraph();
            next.set_depth(self.blocks[b].depth());
            self.blocks.insert(insert_at, next);
            self.selection = DocSelection::collapsed(DocPos {
                block: insert_at,
                offset: 0,
            });
        }
    }

    /// Delete the active selection range (across 1 or multiple blocks). Returns removed media IDs.
    fn delete_selection_inner(&mut self, lang: &str) -> Vec<String> {
        let (start, end) = self.selection.ordered();
        if start == end {
            return Vec::new();
        }
        let mut removed_media = Vec::new();
        if start.block == end.block {
            match &mut self.blocks[start.block] {
                Block::Media { id, .. } => {
                    removed_media.push(id.clone());
                    self.blocks[start.block] = Block::empty_paragraph();
                    self.selection = DocSelection::collapsed(DocPos {
                        block: start.block,
                        offset: 0,
                    });
                }
                Block::Text { runs, .. } => {
                    let (left, _) = split_runs_at(runs, start.offset, lang);
                    let (_, right) = split_runs_at(runs, end.offset, lang);
                    let mut combined = left;
                    combined.extend(right);
                    *runs = normalize_runs(combined);
                    self.selection = DocSelection::collapsed(start);
                }
            }
            return removed_media;
        }

        for bi in (start.block + 1)..end.block {
            if let Block::Media { id, .. } = &self.blocks[bi] {
                removed_media.push(id.clone());
            }
        }
        let depth = self.blocks[start.block].depth();
        let left_part = match &self.blocks[start.block] {
            Block::Text { kind, runs, .. } => {
                let (l, _) = split_runs_at(runs, start.offset, lang);
                Some((*kind, l))
            }
            Block::Media { id, .. } => {
                removed_media.push(id.clone());
                None
            }
        };
        let right_part = match &self.blocks[end.block] {
            Block::Text { runs, .. } => {
                let (_, r) = split_runs_at(runs, end.offset, lang);
                Some(r)
            }
            Block::Media { id, .. } => {
                removed_media.push(id.clone());
                None
            }
        };

        let mut merged_runs = Vec::new();
        let kind = if let Some((k, l)) = left_part {
            merged_runs.extend(l);
            k
        } else {
            BlockKind::Paragraph
        };
        let new_offset = project_runs(&merged_runs, lang).text.len();
        if let Some(r) = right_part {
            merged_runs.extend(r);
        }
        self.blocks.splice(
            start.block..=end.block,
            std::iter::once(Block::Text {
                kind,
                depth,
                runs: normalize_runs(merged_runs),
            }),
        );
        self.selection = DocSelection::collapsed(DocPos {
            block: start.block,
            offset: new_offset,
        });
        removed_media
    }

    /// Find a single text run in display coordinates. Inline dates are atomic.
    pub fn prose_run_at(&self, pos: DocPos, lang: &str) -> Option<(usize, &str, usize)> {
        let Block::Text { runs, .. } = self.blocks.get(pos.block)? else {
            return None;
        };
        let mut start = 0;
        for run in runs {
            match run {
                Run::Text { text, .. }
                    if start < pos.offset && pos.offset <= start + text.len() =>
                {
                    let local = pos.offset - start;
                    return text.is_char_boundary(local).then_some((start, text, local));
                }
                Run::Text { text, .. } => start += text.len(),
                Run::Date(tag) => start += tag.display_label(lang).len(),
                Run::Query(_) | Run::Formula(_) => start += '\u{fffc}'.len_utf8(),
                Run::Link(link) => start += link.pill().len(),
            }
        }
        None
    }

    /// Replace literal text while keeping the run's marks and existing selection.
    pub fn replace_prose(
        &mut self,
        block: usize,
        range: Range<usize>,
        original: &str,
        replacement: &str,
        lang: &str,
    ) -> bool {
        if range.is_empty() || replacement.is_empty() || replacement.contains(['\n', '\r']) {
            return false;
        }
        let Some(Block::Text { runs, .. }) = self.blocks.get(block) else {
            return false;
        };
        let mut start = 0;
        let mut target = None;
        for (index, run) in runs.iter().enumerate() {
            match run {
                Run::Text { text, .. }
                    if range.start >= start && range.end <= start + text.len() =>
                {
                    let local = range.start - start..range.end - start;
                    if text.get(local.clone()) == Some(original) {
                        target = Some((index, local));
                    }
                    break;
                }
                Run::Text { text, .. } => start += text.len(),
                Run::Date(tag) => start += tag.display_label(lang).len(),
                Run::Query(_) | Run::Formula(_) => start += '\u{fffc}'.len_utf8(),
                Run::Link(link) => start += link.pill().len(),
            }
        }
        let Some((index, local)) = target else {
            return false;
        };
        self.push_local_undo(block);
        let Block::Text { runs, .. } = &mut self.blocks[block] else {
            unreachable!()
        };
        let Run::Text { text, .. } = &mut runs[index] else {
            unreachable!()
        };
        text.replace_range(local, replacement);
        for pos in [&mut self.selection.anchor, &mut self.selection.head] {
            if pos.block == block && pos.offset > range.start {
                pos.offset = range.start + replacement.len() + pos.offset.saturating_sub(range.end);
            }
        }
        true
    }

    pub fn insert_text(&mut self, text: &str, lang: &str) -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        let normalized_input = text.replace("\r\n", "\n").replace('\r', "\n");
        self.insert_normalized(&normalized_input, false, lang)
    }

    fn insert_normalized(&mut self, effective: &str, rich: bool, lang: &str) -> Vec<String> {
        let (start, end) = self.selection.ordered();
        if start.block == end.block
            && !self.blocks[start.block].is_media()
            && !effective.contains('\n')
        {
            self.push_local_undo(start.block);
        } else {
            self.push_undo();
        }
        let removed_media = self.delete_selection_inner(lang);
        self.ensure_text_block_at_cursor();

        if effective.contains('\n') {
            self.insert_multiline_inner(effective, lang);
            self.pending_marks = None;
            return removed_media;
        }

        let pos = self.selection.head;
        let insert_marks = self.active_marks(lang);
        let Block::Text { kind, runs, .. } = &mut self.blocks[pos.block] else {
            return removed_media;
        };
        let (mut left, right) = split_runs_at(runs, pos.offset, lang);

        let mut converted_paste = false;
        let inserted_runs = if effective.len() > 2 || rich {
            let parsed = parse_inline_runs(effective);
            let is_plain_same = parsed.len() == 1
                && matches!(&parsed[0], Run::Text { text: t, marks } if t == effective && marks.is_empty());
            if !is_plain_same {
                converted_paste = true;
                parsed
                    .into_iter()
                    .map(|r| match r {
                        Run::Text { text, marks } => Run::Text {
                            text,
                            marks: marks.union(insert_marks),
                        },
                        other => other,
                    })
                    .collect()
            } else {
                vec![Run::Text {
                    text: effective.to_owned(),
                    marks: insert_marks,
                }]
            }
        } else {
            vec![Run::Text {
                text: effective.to_owned(),
                marks: insert_marks,
            }]
        };

        let left_len = project_runs(&left, lang).text.len();
        let inserted_len = project_runs(&inserted_runs, lang).text.len();
        left.extend(inserted_runs);
        left.extend(right);
        *runs = normalize_runs(left);
        let mut new_offset = left_len + inserted_len;
        let mut clear_pending = converted_paste;

        // Smart block-prefix conversion when typing space at start of a Paragraph
        if effective.contains(' ')
            && *kind == BlockKind::Paragraph
            && let Some((new_kind, cut)) = detect_block_prefix_shortcut(runs)
        {
            *kind = new_kind;
            strip_leading_bytes(runs, cut);
            new_offset = new_offset.saturating_sub(cut);
        }

        // Smart inline markdown auto-conversion when typing '*' or '~'
        if (effective.ends_with('*') || effective.ends_with('~'))
            && let Some(converted_off) = try_inline_shortcut(runs, new_offset, lang)
        {
            new_offset = converted_off;
            clear_pending = true;
        }

        self.selection = DocSelection::collapsed(DocPos {
            block: pos.block,
            offset: new_offset,
        });
        if clear_pending {
            self.pending_marks = Some(Marks::default());
        }
        removed_media
    }

    fn insert_multiline_inner(&mut self, text: &str, lang: &str) {
        let pos = self.selection.head;
        let Block::Text { kind, runs, .. } = &self.blocks[pos.block] else {
            return;
        };
        let depth = self.blocks[pos.block].depth();
        let block_kind = *kind;
        let (left, right) = split_runs_at(runs, pos.offset, lang);
        let parts: Vec<&str> = text.split('\n').collect();

        let source_depth = parts
            .iter()
            .map(|line| line.len() - line.trim_start_matches('\t').len())
            .min()
            .unwrap_or(0);
        let shift = depth.saturating_sub(source_depth);
        let first_block = if left.is_empty() && block_kind == BlockKind::Paragraph {
            parse_block_line(parts[0])
        } else {
            let mut combined = left;
            combined.extend(parse_inline_runs(parts[0]));
            Block::Text {
                kind: block_kind,
                depth: depth - shift,
                runs: normalize_runs(combined),
            }
        };

        let mut inserted = vec![first_block];
        for mid in &parts[1..parts.len() - 1] {
            inserted.push(parse_block_line(mid));
        }

        let last_parsed = parse_block_line(parts[parts.len() - 1]);
        let (final_block_idx, final_offset) = match last_parsed {
            Block::Text {
                kind: last_kind,
                runs: mut last_runs,
                depth: last_depth,
            } => {
                let off = project_runs(&last_runs, lang).text.len();
                last_runs.extend(right);
                inserted.push(Block::Text {
                    kind: last_kind,
                    depth: last_depth,
                    runs: normalize_runs(last_runs),
                });
                (pos.block + inserted.len() - 1, off)
            }
            Block::Media { id, depth } => {
                inserted.push(Block::Media { id, depth });
                if !right.is_empty() {
                    inserted.push(Block::Text {
                        kind: BlockKind::Paragraph,
                        depth,
                        runs: normalize_runs(right),
                    });
                    (pos.block + inserted.len() - 1, 0)
                } else {
                    (pos.block + inserted.len() - 1, 0)
                }
            }
        };

        for block in &mut inserted {
            block.set_depth(block.depth() + shift);
        }
        self.blocks.splice(pos.block..=pos.block, inserted);
        self.selection = DocSelection::collapsed(DocPos {
            block: final_block_idx,
            offset: final_offset,
        });
    }

    pub fn insert_newline(&mut self, lang: &str) -> Vec<String> {
        self.push_undo();
        let removed = self.delete_selection_inner(lang);
        let pos = self.selection.head;
        if self.blocks[pos.block].is_media() {
            let insert_at = pos.block + 1;
            let mut next = Block::empty_paragraph();
            next.set_depth(self.blocks[pos.block].depth());
            self.blocks.insert(insert_at, next);
            self.selection = DocSelection::collapsed(DocPos {
                block: insert_at,
                offset: 0,
            });
            self.pending_marks = None;
            return removed;
        }
        let Block::Text { kind, runs, depth } = &mut self.blocks[pos.block] else {
            return removed;
        };
        let visible = project_runs(runs, lang).text;
        if *depth > 0
            && !matches!(kind, BlockKind::Heading { .. } | BlockKind::Toggle { .. })
            && visible.trim().is_empty()
        {
            self.shift_block_depth(pos.block, pos.block, true);
            return removed;
        }
        // Enter on empty bullet/task exits list cleanly (Apple Notes feel!)
        if matches!(kind, BlockKind::Bullet | BlockKind::Task { .. }) && visible.trim().is_empty() {
            *kind = BlockKind::Paragraph;
            runs.clear();
            self.selection = DocSelection::collapsed(DocPos {
                block: pos.block,
                offset: 0,
            });
            self.pending_marks = None;
            return removed;
        }
        let (left, right) = split_runs_at(runs, pos.offset, lang);
        let next_kind = match *kind {
            BlockKind::Bullet => BlockKind::Bullet,
            BlockKind::Task { .. } => BlockKind::Task { checked: false },
            BlockKind::Heading { .. } | BlockKind::Toggle { .. } | BlockKind::Paragraph => {
                BlockKind::Paragraph
            }
        };
        *runs = match left.as_slice() {
            [Run::Text { text, marks }] if *marks == Marks::default() && right.is_empty() => {
                standalone_web_link(text).unwrap_or(left)
            }
            _ => left,
        };
        let next_depth = *depth + usize::from(matches!(kind, BlockKind::Toggle { .. }));
        if let BlockKind::Toggle { collapsed, .. } = kind {
            *collapsed = false;
        }
        let next_block = Block::Text {
            kind: next_kind,
            depth: next_depth,
            runs: right,
        };
        self.blocks.insert(pos.block + 1, next_block);
        self.selection = DocSelection::collapsed(DocPos {
            block: pos.block + 1,
            offset: 0,
        });
        self.pending_marks = None;
        removed
    }

    pub fn backspace(&mut self, word: bool, lang: &str) -> Vec<String> {
        if !self.selection.is_collapsed() {
            self.push_undo();
            let removed = self.delete_selection_inner(lang);
            self.pending_marks = None;
            return removed;
        }
        let pos = self.selection.head;
        if self.blocks[pos.block].is_media() {
            self.push_undo();
            let mut removed = Vec::new();
            if let Block::Media { id, .. } = &self.blocks[pos.block] {
                removed.push(id.clone());
            }
            if self.blocks.len() == 1 {
                self.blocks[0] = Block::empty_paragraph();
                self.selection = DocSelection::collapsed(DocPos {
                    block: 0,
                    offset: 0,
                });
            } else {
                self.blocks.remove(pos.block);
                let target = pos.block.saturating_sub(1);
                let off = self.block_display_len(target, lang);
                self.selection = DocSelection::collapsed(DocPos {
                    block: target,
                    offset: off,
                });
            }
            return removed;
        }

        if pos.offset == 0 {
            let Block::Text { kind, .. } = self.blocks[pos.block] else {
                return Vec::new();
            };
            if kind != BlockKind::Paragraph {
                self.push_undo();
                if let Block::Text { kind, .. } = &mut self.blocks[pos.block] {
                    *kind = BlockKind::Paragraph;
                }
                return Vec::new();
            }
            if self.blocks[pos.block].depth() > 0 {
                self.push_undo();
                self.shift_block_depth(pos.block, pos.block, true);
                return Vec::new();
            }
            if pos.block == 0 {
                return Vec::new();
            }
            if self.blocks[pos.block - 1].is_media() {
                // Move selection onto media block (non-destructive on first Backspace)
                self.selection = DocSelection::collapsed(DocPos {
                    block: pos.block - 1,
                    offset: 0,
                });
                return Vec::new();
            }
            self.push_undo();
            let curr = self.blocks.remove(pos.block);
            let Block::Text {
                runs: curr_runs, ..
            } = curr
            else {
                return Vec::new();
            };
            let prev_idx = pos.block - 1;
            let join_offset = self.block_display_len(prev_idx, lang);
            if let Block::Text { runs, .. } = &mut self.blocks[prev_idx] {
                runs.extend(curr_runs);
                *runs = normalize_runs(std::mem::take(runs));
            }
            self.selection = DocSelection::collapsed(DocPos {
                block: prev_idx,
                offset: join_offset,
            });
            self.pending_marks = None;
            return Vec::new();
        }

        self.push_local_undo(pos.block);
        let Block::Text { runs, .. } = &mut self.blocks[pos.block] else {
            return Vec::new();
        };
        let proj = project_runs(runs, lang);
        // Atomic delete if cursor is right after a date pill!
        let del_start = if let Some(date_span) = proj
            .spans
            .iter()
            .find(|s| !matches!(s.kind, DisplaySpanKind::Text(_)) && s.range.end == pos.offset)
        {
            date_span.range.start
        } else if word {
            prev_word_boundary(&proj.text, pos.offset)
        } else {
            proj.text[..pos.offset]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let (mut left, _) = split_runs_at(runs, del_start, lang);
        let (_, right) = split_runs_at(runs, pos.offset, lang);
        let new_off = project_runs(&left, lang).text.len();
        left.extend(right);
        *runs = normalize_runs(left);
        self.selection = DocSelection::collapsed(DocPos {
            block: pos.block,
            offset: new_off,
        });
        self.pending_marks = None;
        Vec::new()
    }

    pub fn delete_forward(&mut self, word: bool, lang: &str) -> Vec<String> {
        if !self.selection.is_collapsed() {
            self.push_undo();
            let removed = self.delete_selection_inner(lang);
            self.pending_marks = None;
            return removed;
        }
        let pos = self.selection.head;
        let len = self.block_display_len(pos.block, lang);
        if self.blocks[pos.block].is_media() {
            return self.backspace(false, lang);
        }
        if pos.offset >= len {
            if pos.block + 1 >= self.blocks.len() {
                return Vec::new();
            }
            if self.blocks[pos.block + 1].is_media() {
                self.selection = DocSelection::collapsed(DocPos {
                    block: pos.block + 1,
                    offset: 0,
                });
                return Vec::new();
            }
            self.push_undo();
            let next = self.blocks.remove(pos.block + 1);
            if let Block::Text {
                runs: next_runs, ..
            } = next
                && let Block::Text { runs, .. } = &mut self.blocks[pos.block]
            {
                runs.extend(next_runs);
                *runs = normalize_runs(std::mem::take(runs));
            }
            return Vec::new();
        }

        self.push_local_undo(pos.block);
        let Block::Text { runs, .. } = &mut self.blocks[pos.block] else {
            return Vec::new();
        };
        let proj = project_runs(runs, lang);
        let del_end =
            if let Some(date_span) = proj.spans.iter().find(|s| {
                !matches!(s.kind, DisplaySpanKind::Text(_)) && s.range.start == pos.offset
            }) {
                date_span.range.end
            } else if word {
                next_word_boundary(&proj.text, pos.offset)
            } else {
                proj.text[pos.offset..]
                    .chars()
                    .next()
                    .map_or(pos.offset, |c| pos.offset + c.len_utf8())
            };
        let (mut left, _) = split_runs_at(runs, pos.offset, lang);
        let (_, right) = split_runs_at(runs, del_end, lang);
        left.extend(right);
        *runs = normalize_runs(left);
        self.pending_marks = None;
        Vec::new()
    }

    pub fn toggle_mark(&mut self, mark: Mark, lang: &str) {
        if self.selection.is_collapsed() {
            let mut next = self.active_marks(lang);
            next.set(mark, !next.get(mark));
            self.pending_marks = Some(next);
            return;
        }
        self.push_undo();
        let target_val = !self.active_marks(lang).get(mark);
        let (start, end) = self.selection.ordered();
        for bi in start.block..=end.block {
            let Block::Text { runs, .. } = &mut self.blocks[bi] else {
                continue;
            };
            let proj = project_runs(runs, lang);
            let lo = if bi == start.block { start.offset } else { 0 };
            let hi = if bi == end.block {
                end.offset
            } else {
                proj.text.len()
            };
            if lo >= hi {
                continue;
            }
            let (left, rest) = split_runs_at(runs, lo, lang);
            let (mut mid, right) = split_runs_at(&rest, hi - lo, lang);
            for run in &mut mid {
                if let Run::Text { marks, .. } = run {
                    marks.set(mark, target_val);
                }
            }
            let mut combined = left;
            combined.extend(mid);
            combined.extend(right);
            *runs = normalize_runs(combined);
        }
        self.pending_marks = None;
    }

    pub fn toggle_block_kind(&mut self, target: BlockKind) {
        self.push_undo();
        let (start, end) = self.selection.ordered();
        let all_match = (start.block..=end.block).all(|bi| match self.blocks[bi] {
            Block::Media { .. } => true,
            Block::Text { kind, .. } => match (kind, target) {
                (BlockKind::Task { .. }, BlockKind::Task { .. }) => true,
                (a, b) => a == b,
            },
        });
        let next = if all_match {
            BlockKind::Paragraph
        } else {
            target
        };
        for bi in start.block..=end.block {
            if let Block::Text { kind, .. } = &mut self.blocks[bi] {
                *kind = next;
            }
        }
    }

    pub fn toggle_disclosure_style(&mut self) {
        self.push_undo();
        let (start, end) = self.selection.ordered();
        for index in start.block..=end.block {
            let Some(kind) = self.blocks[index].kind() else {
                continue;
            };
            if matches!(kind, BlockKind::Heading { .. }) {
                let section_end = self.heading_section_end(index);
                self.bump_depth(index + 1..section_end, false);
            } else if matches!(
                kind,
                BlockKind::Toggle {
                    heading: Some(_),
                    ..
                }
            ) {
                let child_end = self.indented_child_end(index);
                self.bump_depth(index + 1..child_end, true);
            }
            if let Block::Text { kind, .. } = &mut self.blocks[index] {
                *kind = kind.with_disclosure();
            }
        }
    }

    /// Blocks a heading would fold: same indent, until the next heading of the same or higher rank.
    fn heading_section_end(&self, index: usize) -> usize {
        let depth = self.blocks[index].depth();
        let Some(level) = self.blocks[index].kind().and_then(BlockKind::heading_level) else {
            return index + 1;
        };
        let mut end = index + 1;
        while let Some(block) = self.blocks.get(end) {
            if block.depth() > depth {
                end += 1;
                continue;
            }
            if block.depth() < depth
                || block
                    .kind()
                    .and_then(BlockKind::heading_level)
                    .is_some_and(|next| next <= level)
            {
                break;
            }
            end += 1;
        }
        end
    }

    fn indented_child_end(&self, index: usize) -> usize {
        let depth = self.blocks[index].depth();
        let mut end = index + 1;
        while self
            .blocks
            .get(end)
            .is_some_and(|block| block.depth() > depth)
        {
            end += 1;
        }
        end
    }

    fn bump_depth(&mut self, range: Range<usize>, out: bool) {
        for block in &mut self.blocks[range] {
            let depth = block.depth();
            block.set_depth(if out {
                depth.saturating_sub(1)
            } else {
                depth + 1
            });
        }
    }

    pub fn set_collapsed(&mut self, index: usize, value: bool) {
        if let Some(Block::Text {
            kind: BlockKind::Toggle { collapsed, .. },
            ..
        }) = self.blocks.get_mut(index)
        {
            *collapsed = value;
        }
    }

    pub fn reveal_blocks(&mut self, range: Range<usize>) -> bool {
        let mut changed = false;
        loop {
            let owners = hidden_blocks(&self.blocks);
            let mut parents = owners
                .get(range.clone())
                .unwrap_or_default()
                .iter()
                .flatten()
                .copied()
                .peekable();
            if parents.peek().is_none() {
                return changed;
            }
            for parent in parents {
                self.set_collapsed(parent, false);
            }
            changed = true;
        }
    }

    pub fn change_indent(&mut self, outdent: bool) -> bool {
        let (start, end) = self.selection.ordered();
        let depth = self.blocks[start.block].depth();
        let can_indent = start.block.checked_sub(1).is_some_and(|prev| {
            let block = &self.blocks[prev];
            block.depth() > depth
                || (block.depth() == depth
                    && matches!(block.kind(), Some(BlockKind::Toggle { .. })))
        });
        if (outdent && depth == 0) || (!outdent && !can_indent) {
            return false;
        }
        self.push_undo();
        self.shift_block_depth(start.block, end.block, outdent);
        true
    }

    fn shift_block_depth(&mut self, start: usize, end: usize, outdent: bool) {
        let mut last = end + 1;
        let last_depth = self.blocks[end].depth();
        while self
            .blocks
            .get(last)
            .is_some_and(|block| block.depth() > last_depth)
        {
            last += 1;
        }
        let base_depth = self.blocks[start].depth();
        let following_siblings = if outdent {
            self.blocks[last..]
                .iter()
                .take_while(|block| block.depth() >= base_depth)
                .count()
        } else {
            0
        };
        for block in &mut self.blocks[start..last] {
            let depth = block.depth();
            block.set_depth(if outdent {
                depth.saturating_sub(1)
            } else {
                depth + 1
            });
        }
        if following_siblings > 0 {
            self.blocks[start..last + following_siblings].rotate_left(last - start);
            self.selection.head.block += following_siblings;
            self.selection.anchor.block += following_siblings;
        }
    }

    pub fn toggle_task_at(&mut self, block_idx: usize) -> bool {
        if matches!(
            self.blocks.get(block_idx),
            Some(Block::Text {
                kind: BlockKind::Task { .. },
                ..
            })
        ) {
            self.push_undo();
            if let Some(Block::Text {
                kind: BlockKind::Task { checked },
                ..
            }) = self.blocks.get_mut(block_idx)
            {
                *checked = !*checked;
                return true;
            }
        }
        false
    }

    pub fn toggle_link_preview(&mut self, block: usize, run: usize, expected: &NoteLink) -> bool {
        let Some(Block::Text { runs, .. }) = self.blocks.get(block) else {
            return false;
        };
        let Some(Run::Link(link)) = runs.get(run) else {
            return false;
        };
        if !matches!(
            link,
            NoteLink::Web { .. } | NoteLink::Feed { .. } | NoteLink::Position(_)
        ) || link != expected
        {
            return false;
        }
        self.push_local_undo(block);
        if let Block::Text { runs, .. } = &mut self.blocks[block]
            && let Run::Link(link) = &mut runs[run]
        {
            match link {
                NoteLink::Web { compact, .. } | NoteLink::Feed { compact, .. } => {
                    *compact = !*compact;
                }
                NoteLink::Position(link) => link.preview = !link.preview,
                _ => {}
            }
        }
        true
    }

    pub fn link_runs(&self) -> Vec<(usize, usize, NoteLink)> {
        self.blocks
            .iter()
            .enumerate()
            .flat_map(|(block, item)| {
                let runs = match item {
                    Block::Text { runs, .. } => runs.as_slice(),
                    Block::Media { .. } => &[],
                };
                runs.iter().enumerate().filter_map(move |(run, item)| {
                    let Run::Link(link) = item else { return None };
                    Some((block, run, link.clone()))
                })
            })
            .collect()
    }

    pub fn upgrade_link_to_feed(
        &mut self,
        block: usize,
        run: usize,
        expected_url: &str,
        feed_url: &str,
    ) -> bool {
        let Some(Block::Text { runs, .. }) = self.blocks.get(block) else {
            return false;
        };
        let Some(Run::Link(NoteLink::Web { url, compact })) = runs.get(run) else {
            return false;
        };
        let compact = *compact;
        if url.as_str() != expected_url {
            return false;
        }
        let Some(NoteLink::Feed { url, .. }) = NoteLink::feed(feed_url) else {
            return false;
        };
        self.push_local_undo(block);
        if let Block::Text { runs, .. } = &mut self.blocks[block]
            && let Some(Run::Link(link)) = runs.get_mut(run)
        {
            *link = NoteLink::Feed { url, compact };
        }
        true
    }

    pub fn copy_selection(
        &mut self,
        lang: &str,
        results: &HashMap<(usize, usize), String>,
    ) -> Option<String> {
        if self.selection.is_collapsed() {
            return None;
        }
        let (start, end) = self.selection.ordered();
        let mut plain_lines = Vec::new();
        let mut md_lines = Vec::new();
        for bi in start.block..=end.block {
            match &self.blocks[bi] {
                Block::Media { .. } => {}
                Block::Text { kind, runs, .. } => {
                    let proj = project_runs(runs, lang);
                    let lo = if bi == start.block { start.offset } else { 0 };
                    let hi = if bi == end.block {
                        end.offset
                    } else {
                        proj.text.len()
                    };
                    let mut plain = proj.text[lo..hi].to_owned();
                    for span in proj.spans.iter().rev() {
                        if span.range.start < lo || span.range.end > hi {
                            continue;
                        }
                        let replacement = match &span.kind {
                            DisplaySpanKind::Link(NoteLink::Web { url, .. }) => url.as_str(),
                            DisplaySpanKind::Formula(source) => source.as_str(),
                            DisplaySpanKind::Query(_) => results
                                .get(&(bi, span.run_index))
                                .map_or("—", String::as_str),
                            _ => continue,
                        };
                        plain
                            .replace_range(span.range.start - lo..span.range.end - lo, replacement);
                    }
                    plain_lines.push(plain);
                    let (_, rest) = split_runs_at(runs, lo, lang);
                    let (mid, _) = split_runs_at(&rest, hi - lo, lang);
                    if start.block == end.block {
                        md_lines.push(serialize_inline_runs(&mid));
                    } else {
                        let k = if bi == start.block && lo > 0 {
                            BlockKind::Paragraph
                        } else {
                            *kind
                        };
                        md_lines.push(serialize_block(&Block::Text {
                            kind: k,
                            runs: mid,
                            depth: self.blocks[bi].depth(),
                        }));
                    }
                }
            }
        }
        let plain = plain_lines.join("\n");
        let md = md_lines.join("\n");
        self.last_copied = Some((plain.clone(), md));
        Some(plain)
    }

    pub fn cut_selection(
        &mut self,
        lang: &str,
        results: &HashMap<(usize, usize), String>,
    ) -> Option<(String, Vec<String>)> {
        let plain = self.copy_selection(lang, results)?;
        self.push_undo();
        let removed = self.delete_selection_inner(lang);
        self.pending_marks = None;
        Some((plain, removed))
    }

    pub fn apply_date(&mut self, target: DateEditTarget, tag: Option<DateTag>, lang: &str) {
        match target {
            DateEditTarget::Existing { block, run_index } => {
                self.push_undo();
                if let Some(Block::Text { runs, .. }) = self.blocks.get_mut(block)
                    && run_index < runs.len()
                    && matches!(runs[run_index], Run::Date(_))
                {
                    let offset_before = project_runs(&runs[..run_index], lang).text.len();
                    let new_offset = if let Some(new_tag) = tag {
                        let pill_len = new_tag.display_label(lang).len();
                        runs[run_index] = Run::Date(new_tag);
                        offset_before + pill_len
                    } else {
                        runs.remove(run_index);
                        offset_before
                    };
                    *runs = normalize_runs(std::mem::take(runs));
                    self.selection = DocSelection::collapsed(DocPos {
                        block,
                        offset: new_offset,
                    });
                }
            }
            DateEditTarget::InsertAtCursor => {
                let Some(new_tag) = tag else { return };
                self.push_undo();
                self.delete_selection_inner(lang);
                self.ensure_text_block_at_cursor();
                let pos = self.selection.head;
                let Block::Text { runs, .. } = &mut self.blocks[pos.block] else {
                    return;
                };
                let (mut left, right) = split_runs_at(runs, pos.offset, lang);
                let left_text = project_runs(&left, lang).text;
                let right_text = project_runs(&right, lang).text;
                let space_before =
                    !left_text.is_empty() && !left_text.chars().last().unwrap().is_whitespace();
                let space_after =
                    right_text.is_empty() || !right_text.chars().next().unwrap().is_whitespace();
                if space_before {
                    left.push(Run::Text {
                        text: " ".into(),
                        marks: Marks::default(),
                    });
                }
                let pill_len = new_tag.display_label(lang).len();
                left.push(Run::Date(new_tag));
                if space_after {
                    left.push(Run::Text {
                        text: " ".into(),
                        marks: Marks::default(),
                    });
                }
                let new_off = left_text.len()
                    + usize::from(space_before)
                    + pill_len
                    + usize::from(space_after);
                left.extend(right);
                *runs = normalize_runs(left);
                self.selection = DocSelection::collapsed(DocPos {
                    block: pos.block,
                    offset: new_off,
                });
            }
            DateEditTarget::ReplaceSuggestion { block, range, text } => {
                let Some(tag) = tag else { return };
                let Some(Block::Text { runs, .. }) = self.blocks.get(block) else {
                    return;
                };
                let projected = project_runs(runs, lang);
                if projected.text != text
                    || projected.text.get(range.clone()).is_none_or(str::is_empty)
                    || projected.spans.iter().any(|span| {
                        !matches!(span.kind, DisplaySpanKind::Text(_))
                            && range.start < span.range.end
                            && range.end > span.range.start
                    })
                {
                    return;
                }
                let (mut left, _) = split_runs_at(runs, range.start, lang);
                let (_, right) = split_runs_at(runs, range.end, lang);
                let offset = range.start + tag.display_label(lang).len();
                left.push(Run::Date(tag));
                left.extend(right);
                self.push_local_undo(block);
                if let Block::Text { runs, .. } = &mut self.blocks[block] {
                    *runs = normalize_runs(left);
                }
                self.selection = DocSelection::collapsed(DocPos { block, offset });
            }
        }
        self.pending_marks = None;
    }

    pub fn insert_link(&mut self, link: NoteLink, lang: &str) -> Vec<String> {
        self.insert_text(&format!("{} ", link.markup()), lang)
    }

    pub fn paste(&mut self, text: &str, lang: &str) -> Vec<String> {
        if let Some(link) = NoteLink::web(text) {
            return self.insert_link(link, lang);
        }
        // A copied result may be a single digit. Typing it must not insert a query.
        if let Some((plain, md)) = &self.last_copied
            && *plain == text.replace("\r\n", "\n").replace('\r', "\n")
        {
            return self.insert_normalized(&md.clone(), true, lang);
        }
        self.insert_text(text, lang)
    }

    pub fn insert_media(&mut self, id: String) {
        if self
            .blocks
            .iter()
            .any(|b| matches!(b, Block::Media { id: existing, .. } if existing == &id))
        {
            return;
        }
        self.push_undo();
        let insert_at = (self.selection.head.block + 1).min(self.blocks.len());
        let parent = &self.blocks[self.selection.head.block];
        let depth =
            parent.depth() + usize::from(matches!(parent.kind(), Some(BlockKind::Toggle { .. })));
        self.blocks.insert(insert_at, Block::Media { id, depth });
        if !matches!(self.blocks.get(insert_at + 1), Some(Block::Text { depth: next_depth, .. }) if *next_depth == depth)
        {
            let mut next = Block::empty_paragraph();
            next.set_depth(depth);
            self.blocks.insert(insert_at + 1, next);
        }
        self.selection = DocSelection::collapsed(DocPos {
            block: insert_at + 1,
            offset: 0,
        });
        self.pending_marks = None;
    }

    pub fn insert_attachments(&mut self, ids: Vec<String>, lang: &str) {
        if ids.is_empty() {
            return;
        }
        self.push_undo();
        let pos = self.selection.head;
        let parent = &mut self.blocks[pos.block];
        let depth =
            parent.depth() + usize::from(matches!(parent.kind(), Some(BlockKind::Toggle { .. })));
        let mut insert_at = pos.block + 1;
        if let Block::Text {
            kind: BlockKind::Paragraph,
            runs,
            ..
        } = parent
        {
            if pos.offset == 0 {
                insert_at = pos.block;
                if runs.is_empty() {
                    self.blocks.remove(pos.block);
                }
            } else {
                let (left, right) = split_runs_at(runs, pos.offset, lang);
                if !right.is_empty() {
                    *runs = left;
                    self.blocks.insert(
                        insert_at,
                        Block::Text {
                            kind: BlockKind::Paragraph,
                            runs: right,
                            depth,
                        },
                    );
                }
            }
        }
        let next = insert_at + ids.len();
        self.blocks.splice(
            insert_at..insert_at,
            ids.into_iter().map(|id| Block::Media { id, depth }),
        );
        if !matches!(self.blocks.get(next), Some(Block::Text { depth: next_depth, .. }) if *next_depth == depth)
        {
            let mut paragraph = Block::empty_paragraph();
            paragraph.set_depth(depth);
            self.blocks.insert(next, paragraph);
        }
        self.selection = DocSelection::collapsed(DocPos {
            block: next,
            offset: 0,
        });
        self.pending_marks = None;
    }

    pub fn move_media_before(&mut self, id: &str, index: usize) -> bool {
        let Some(from) = self
            .blocks
            .iter()
            .position(|block| matches!(block, Block::Media { id: existing, .. } if existing == id))
        else {
            return false;
        };
        let index = index.min(self.blocks.len());
        let landing = self.blocks.get(index).map(Block::depth).unwrap_or(0);
        if from == index || (from + 1 == index && self.blocks[from].depth() == landing) {
            return false;
        }
        self.push_undo();
        let mut block = self.blocks.remove(from);
        let insert_at = if index > from { index - 1 } else { index };
        let depth = self.blocks.get(insert_at).map(Block::depth).unwrap_or(0);
        block.set_depth(depth);
        self.blocks.insert(insert_at, block);
        self.selection = DocSelection::collapsed(DocPos {
            block: insert_at,
            offset: 0,
        });
        self.pending_marks = None;
        true
    }

    pub fn swap_media(&mut self, id: &str, other: &str) -> bool {
        if id == other {
            return false;
        }
        let Some(from) = self
            .blocks
            .iter()
            .position(|block| matches!(block, Block::Media { id: existing, .. } if existing == id))
        else {
            return false;
        };
        let Some(to) = self.blocks.iter().position(
            |block| matches!(block, Block::Media { id: existing, .. } if existing == other),
        ) else {
            return false;
        };
        self.push_undo();
        let from_depth = self.blocks[from].depth();
        let to_depth = self.blocks[to].depth();
        self.blocks.swap(from, to);
        self.blocks[from].set_depth(from_depth);
        self.blocks[to].set_depth(to_depth);
        self.selection = DocSelection::collapsed(DocPos {
            block: to,
            offset: 0,
        });
        self.pending_marks = None;
        true
    }

    pub fn remove_media(&mut self, id: &str, lang: &str) {
        if !self
            .blocks
            .iter()
            .any(|b| matches!(b, Block::Media { id: existing, .. } if existing == id))
        {
            return;
        }
        self.push_undo();
        self.blocks
            .retain(|b| !matches!(b, Block::Media { id: existing, .. } if existing == id));
        if self.blocks.is_empty() {
            self.blocks.push(Block::empty_paragraph());
        }
        let b = self.selection.head.block.min(self.blocks.len() - 1);
        let off = self
            .selection
            .head
            .offset
            .min(self.block_display_len(b, lang));
        self.selection = DocSelection::collapsed(self.clamp_pos_in_block(b, off, lang, false));
        self.pending_marks = None;
    }

    pub fn focus_line(&mut self, line_0based: usize, utf16_col: Option<usize>, lang: &str) {
        let block = line_0based.min(self.blocks.len().saturating_sub(1));
        if let Some(col) = utf16_col
            && let Block::Text { runs, .. } = &self.blocks[block]
        {
            let raw = serialize_block(&self.blocks[block]);
            // Find which date tag starts at utf16_col in raw line
            let mut units = 0usize;
            let mut target_byte = None;
            for (byte, ch) in raw.char_indices() {
                if units == col {
                    target_byte = Some(byte);
                    break;
                }
                units += ch.len_utf16();
            }
            if let Some(byte) = target_byte
                && raw[byte..].starts_with("@{")
            {
                let date_ordinal = raw[..byte].matches("@{").count();
                let proj = project_runs(runs, lang);
                if let Some(span) = proj
                    .spans
                    .iter()
                    .filter(|s| matches!(s.kind, DisplaySpanKind::Date(_)))
                    .nth(date_ordinal)
                {
                    self.selection = DocSelection {
                        anchor: DocPos {
                            block,
                            offset: span.range.start,
                        },
                        head: DocPos {
                            block,
                            offset: span.range.end,
                        },
                    };
                    self.pending_marks = None;
                    return;
                }
            }
        }
        let len = self.block_display_len(block, lang);
        self.selection = DocSelection::collapsed(DocPos { block, offset: len });
        self.pending_marks = None;
    }
}

pub fn split_runs_at(runs: &[Run], offset: usize, lang: &str) -> (Vec<Run>, Vec<Run>) {
    let proj = project_runs(runs, lang);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for span in proj.spans {
        if span.range.end <= offset {
            left.push(runs[span.run_index].clone());
        } else if span.range.start >= offset {
            right.push(runs[span.run_index].clone());
        } else {
            match &runs[span.run_index] {
                run @ (Run::Date(_) | Run::Link(_) | Run::Query(_) | Run::Formula(_)) => {
                    if offset - span.range.start >= span.range.end - offset {
                        left.push(run.clone());
                    } else {
                        right.push(run.clone());
                    }
                }
                Run::Text { text, marks } => {
                    let mut cut = offset - span.range.start;
                    while cut > 0 && !text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    if cut > 0 {
                        left.push(Run::Text {
                            text: text[..cut].to_owned(),
                            marks: *marks,
                        });
                    }
                    if cut < text.len() {
                        right.push(Run::Text {
                            text: text[cut..].to_owned(),
                            marks: *marks,
                        });
                    }
                }
            }
        }
    }
    (normalize_runs(left), normalize_runs(right))
}

fn detect_block_prefix_shortcut(runs: &[Run]) -> Option<(BlockKind, usize)> {
    let Some(Run::Text { text, .. }) = runs.first() else {
        return None;
    };
    for (prefix, kind) in [
        (
            "> ",
            BlockKind::Toggle {
                heading: None,
                collapsed: false,
            },
        ),
        ("### ", BlockKind::Heading { level: 3 }),
        ("## ", BlockKind::Heading { level: 2 }),
        ("# ", BlockKind::Heading { level: 1 }),
        ("- [ ] ", BlockKind::Task { checked: false }),
        ("- [] ", BlockKind::Task { checked: false }),
        ("[ ] ", BlockKind::Task { checked: false }),
        ("[] ", BlockKind::Task { checked: false }),
        ("- [x] ", BlockKind::Task { checked: true }),
        ("- [X] ", BlockKind::Task { checked: true }),
        ("[x] ", BlockKind::Task { checked: true }),
        ("[X] ", BlockKind::Task { checked: true }),
        ("- ", BlockKind::Bullet),
        ("* ", BlockKind::Bullet),
        ("• ", BlockKind::Bullet),
    ] {
        if text.starts_with(prefix) {
            return Some((kind, prefix.len()));
        }
    }
    None
}

fn strip_leading_bytes(runs: &mut Vec<Run>, cut: usize) {
    if let Some(Run::Text { text, .. }) = runs.first_mut() {
        if cut >= text.len() {
            runs.remove(0);
        } else {
            text.drain(..cut);
        }
    }
}

fn try_inline_shortcut(runs: &mut Vec<Run>, caret_offset: usize, lang: &str) -> Option<usize> {
    let proj = project_runs(runs, lang);
    let span = proj.spans.iter().find(|s| {
        matches!(s.kind, DisplaySpanKind::Text(_))
            && s.range.start < caret_offset
            && caret_offset <= s.range.end
    })?;
    let DisplaySpanKind::Text(base_marks) = span.kind else {
        return None;
    };
    let Run::Text { text, .. } = &runs[span.run_index] else {
        return None;
    };
    let local = caret_offset - span.range.start;
    let before = &text[..local];
    let after = &text[local..];

    let matched = if let Some(stripped) = before.strip_suffix("**")
        && let Some(open) = stripped.rfind("**")
        && open + 2 < stripped.len()
        && !stripped[open + 2..].contains('*')
    {
        Some((open, &stripped[open + 2..], Mark::Bold))
    } else if let Some(stripped) = before.strip_suffix("~~")
        && let Some(open) = stripped.rfind("~~")
        && open + 2 < stripped.len()
        && !stripped[open + 2..].contains('~')
    {
        Some((open, &stripped[open + 2..], Mark::Strike))
    } else if let Some(stripped) = before.strip_suffix('*')
        && !stripped.ends_with('*')
        && let Some(open) = stripped.rfind('*')
        && (open == 0 || stripped.as_bytes()[open - 1] != b'*')
        && open + 1 < stripped.len()
    {
        let inner = &stripped[open + 1..];
        if !inner.starts_with(' ') && !inner.ends_with(' ') && !inner.contains('*') {
            Some((open, inner, Mark::Italic))
        } else {
            None
        }
    } else {
        None
    };

    let (match_start, inner, mark) = matched?;
    let opening = span.range.start + match_start;
    if notatnik_core::variables::literal_ranges(&proj.without_link_labels())
        .any(|range| range.contains(&opening) || range.contains(&(caret_offset - 1)))
    {
        return None;
    }
    let left_text = before[..match_start].to_owned();
    let inner_text = inner.to_owned();
    let right_text = after.to_owned();
    let new_caret = span.range.start + left_text.len() + inner_text.len();

    let mut next_marks = base_marks;
    next_marks.set(mark, true);

    let mut replacement = Vec::new();
    if !left_text.is_empty() {
        replacement.push(Run::Text {
            text: left_text,
            marks: base_marks,
        });
    }
    replacement.push(Run::Text {
        text: inner_text,
        marks: next_marks,
    });
    if !right_text.is_empty() {
        replacement.push(Run::Text {
            text: right_text,
            marks: base_marks,
        });
    }
    runs.splice(span.run_index..=span.run_index, replacement);
    *runs = normalize_runs(std::mem::take(runs));
    Some(new_caret)
}

fn prev_word_boundary(text: &str, offset: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut it = text[..offset].char_indices().rev().peekable();
    while let Some(&(_, c)) = it.peek() {
        if is_word(c) {
            break;
        }
        it.next();
    }
    let mut pos = it.peek().map_or(0, |&(i, c)| i + c.len_utf8());
    for (i, c) in it {
        if !is_word(c) {
            break;
        }
        pos = i;
    }
    pos
}

fn next_word_boundary(text: &str, offset: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut it = text[offset..].char_indices().peekable();
    while let Some(&(_, c)) = it.peek() {
        if is_word(c) {
            break;
        }
        it.next();
    }
    while let Some(&(i, c)) = it.peek() {
        if !is_word(c) {
            return offset + i;
        }
        it.next();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_keep_order_and_undo_as_one_edit() {
        let mut doc = RichDoc::from_markdown("Przed i po");
        doc.selection = DocSelection::collapsed(DocPos {
            block: 0,
            offset: 5,
        });
        doc.insert_attachments(vec!["image".into(), "pdf".into(), "audio".into()], "pl");
        let expected = "Przed\n!{image}\n!{pdf}\n!{audio}\n i po";
        assert_eq!(doc.to_markdown(), expected);
        assert_eq!(
            doc.selection.head,
            DocPos {
                block: 4,
                offset: 0
            }
        );
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), "Przed i po");
        assert!(doc.redo());
        assert_eq!(doc.to_markdown(), expected);
    }

    #[test]
    fn toggle_sections_preserve_levels_children_and_attachments() {
        let body =
            "# Tytuł\n## Sekcja\n### Szczegóły\n- [>] Lista\n\t!{attachment}\n- Obok\n## Następna";
        let adopted = "# Tytuł\n## [>] Sekcja\n\t### Szczegóły\n\t- [>] Lista\n\t\t!{attachment}\n\t- Obok\n## Następna";
        let mut doc = RichDoc::from_markdown(body);
        doc.focus_line(1, None, "pl");
        doc.toggle_disclosure_style();
        assert_eq!(doc.to_markdown(), adopted);
        doc.set_collapsed(1, true);
        doc.set_collapsed(3, true);
        assert_eq!(
            hidden_blocks(&doc.blocks),
            [None, None, Some(1), Some(1), Some(1), Some(1), None]
        );
        assert!(doc.reveal_blocks(4..5));
        assert_eq!(hidden_blocks(&doc.blocks), [None; 7]);
        assert_eq!(doc.to_markdown(), adopted);
        doc.focus_line(1, None, "pl");
        doc.toggle_disclosure_style();
        assert_eq!(doc.to_markdown(), body);
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), adopted);
    }

    #[test]
    fn heading_toggle_scope_is_indented_and_outdent_pulls_a_line_out() {
        let mut doc = RichDoc::from_markdown("## [>] Sekcja\nAkapit\n## Dalej");
        doc.set_collapsed(0, true);
        assert_eq!(hidden_blocks(&doc.blocks), [None, None, None]);

        doc.focus_line(0, None, "pl");
        doc.insert_newline("pl");
        doc.insert_text("W środku", "pl");
        assert_eq!(
            doc.to_markdown(),
            "## [>] Sekcja\n\tW środku\nAkapit\n## Dalej"
        );
        doc.set_collapsed(0, true);
        assert_eq!(hidden_blocks(&doc.blocks), [None, Some(0), None, None]);

        doc.set_collapsed(0, false);
        doc.focus_line(1, None, "pl");
        assert!(doc.change_indent(true));
        assert_eq!(
            doc.to_markdown(),
            "## [>] Sekcja\nW środku\nAkapit\n## Dalej"
        );
        doc.set_collapsed(0, true);
        assert_eq!(hidden_blocks(&doc.blocks), [None, None, None, None]);
    }

    #[test]
    fn widgets_can_be_inserted_at_a_new_place_or_swapped() {
        let mut doc = RichDoc::from_markdown("Akapit\n!{one}\nDalej\n!{two}");
        assert!(doc.move_media_before("one", 0));
        assert_eq!(doc.to_markdown(), "!{one}\nAkapit\nDalej\n!{two}");
        assert!(!doc.move_media_before("one", 0));
        assert!(doc.swap_media("one", "two"));
        assert_eq!(doc.to_markdown(), "!{two}\nAkapit\nDalej\n!{one}");
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), "!{one}\nAkapit\nDalej\n!{two}");

        let mut nested = RichDoc::from_markdown("## [>] Sekcja\n\t!{one}\nPoza");
        assert!(nested.move_media_before("one", 2));
        assert_eq!(nested.to_markdown(), "## [>] Sekcja\n!{one}\nPoza");
        let mut pair = RichDoc::from_markdown("!{one}\n\t!{two}");
        assert!(pair.swap_media("one", "two"));
        assert_eq!(pair.to_markdown(), "!{two}\n\t!{one}");
    }

    #[test]
    fn toggle_list_enter_and_outdent_keep_following_siblings_inside() {
        let mut doc = RichDoc::from_markdown("- Punkt\n- Obok");
        doc.focus_line(0, None, "pl");
        doc.toggle_disclosure_style();
        doc.set_collapsed(0, true);
        doc.insert_newline("pl");
        doc.insert_text("Pierwszy", "pl");
        doc.insert_newline("pl");
        doc.insert_text("Drugi", "pl");
        assert_eq!(
            doc.to_markdown(),
            "- [>] Punkt\n\tPierwszy\n\tDrugi\n- Obok"
        );
        doc.focus_line(1, None, "pl");
        assert!(doc.change_indent(true));
        assert_eq!(doc.to_markdown(), "- [>] Punkt\n\tDrugi\nPierwszy\n- Obok");
        assert_eq!(doc.selection.head.block, 2);
    }

    #[test]
    fn feed_link_upgrades_from_pasted_url_and_toggles_preview() {
        let url = "https://example.org/rss.xml";
        let mut doc = RichDoc::from_markdown("");
        doc.paste(url, "pl");
        assert!(doc.to_markdown().starts_with("@^<web|"));
        assert!(doc.upgrade_link_to_feed(0, 0, url, url));
        assert_eq!(doc.to_markdown().trim(), format!("@^<feed|{url}>"));
        let link = NoteLink::feed(url).unwrap();
        let selection = doc.selection;
        assert!(doc.toggle_link_preview(0, 0, &link));
        assert_eq!(doc.selection, selection);
        assert_eq!(doc.to_markdown().trim(), format!("@^<feed-chip|{url}>"));
        let reopened = RichDoc::from_markdown(&doc.to_markdown());
        assert_eq!(reopened.to_markdown(), doc.to_markdown());
    }

    #[test]
    fn pasted_web_link_copies_as_url_and_undoes_in_one_step() {
        let url = "https://example.org/article?key=%40#part";
        let mut doc = RichDoc::from_markdown("");
        doc.paste(url, "pl");
        assert!(doc.to_markdown().starts_with("@^<web|"));
        assert_eq!(
            doc.to_markdown(),
            RichDoc::from_markdown(&doc.to_markdown()).to_markdown()
        );
        doc.select_all("pl");
        assert_eq!(
            doc.copy_selection("pl", &Default::default())
                .unwrap()
                .trim(),
            url
        );
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), "");
    }

    #[test]
    fn web_link_compact_preview_preserves_url_and_selection_through_save_and_undo() {
        let url = "https://x.com/NASA/status/1546877352243859458?s=20";
        let link = NoteLink::web(url).unwrap();
        let legacy = RichDoc::from_markdown(&format!("  {url} "));
        assert_eq!(legacy.to_markdown(), format!("  {} ", link.markup()));
        let mut doc = RichDoc::from_markdown("");
        doc.paste(url, "pl");
        let selection = doc.selection;
        let expanded = doc.to_markdown();

        assert!(doc.toggle_link_preview(0, 0, &link));
        assert_eq!(doc.selection, selection);
        let compact = doc.to_markdown();
        assert!(compact.starts_with("@^<web-chip|"));
        let mut reopened = RichDoc::from_markdown(&compact);
        reopened.select_all("pl");
        assert_eq!(
            reopened
                .copy_selection("pl", &Default::default())
                .unwrap()
                .trim(),
            url
        );
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), expanded);
    }

    #[test]
    fn undo_mixes_single_block_corrections_with_structural_edits() {
        let mut doc = RichDoc::from_markdown("**błędna** linia\nNastępny blok.");
        let end = "błędna".len();
        doc.selection = DocSelection::collapsed(DocPos {
            block: 0,
            offset: end,
        });
        assert!(doc.replace_prose(0, 0..end, "błędna", "poprawna", "pl"));
        assert_eq!(doc.to_markdown(), "**poprawna** linia\nNastępny blok.");
        doc.insert_newline("pl");
        assert!(doc.undo());
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), "**błędna** linia\nNastępny blok.");
        assert!(doc.redo());
        doc.replace_from_markdown("Odświeżona notatka.", "pl");
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), "**błędna** linia\nNastępny blok.");
    }

    #[test]
    fn applying_a_date_suggestion_preserves_surrounding_text_and_is_undoable() {
        let source = "**Łódź** (w przyszłą *środę*), rano.";
        let mut doc = RichDoc::from_markdown(source);
        let text = "Łódź (w przyszłą środę), rano.";
        let start = text.find("w przyszłą").unwrap();
        let end = text.find(')').unwrap();
        let target = DateEditTarget::ReplaceSuggestion {
            block: 0,
            range: start..end,
            text: text.into(),
        };
        let tag = DateTag::parse("@{2026-12-23}");
        doc.apply_date(target.clone(), None, "pl");
        assert_eq!(doc.to_markdown(), source);
        doc.apply_date(target.clone(), tag.clone(), "pl");
        assert_eq!(doc.to_markdown(), "**Łódź** (@{2026-12-23}), rano.");
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), source);
        doc.replace_from_markdown("Zmieniona treść", "pl");
        doc.apply_date(target, tag, "pl");
        assert_eq!(doc.to_markdown(), "Zmieniona treść");
    }

    #[test]
    fn markdown_round_trips_nested_marks_dates_and_media() {
        let src = [
            "## **Plan** na *wakacje* ~~2026~~",
            "- ***Pogrubiona kursywa*** i **część *kursywą***",
            "- [ ] Zarezerwować lot @{2027-04-14|2w} wcześnie",
            "- [x] Spakować **~~stary~~** paszport",
            "!{album-1}",
            "Równanie 2 * 3 + 4 * 5 = 26",
        ]
        .join("\n");
        let doc = RichDoc::from_markdown(&src);
        assert_eq!(doc.blocks.len(), 6);
        let serialized = doc.to_markdown();
        let reparsed = RichDoc::from_markdown(&serialized);
        assert_eq!(doc.blocks, reparsed.blocks);

        // Adjacent style transitions round-trip losslessly
        let cases = [
            vec![
                Run::Text {
                    text: "a".into(),
                    marks: Marks {
                        bold: true,
                        italic: false,
                        strike: false,
                    },
                },
                Run::Text {
                    text: "b".into(),
                    marks: Marks {
                        bold: false,
                        italic: true,
                        strike: false,
                    },
                },
            ],
            vec![
                Run::Text {
                    text: "a".into(),
                    marks: Marks {
                        bold: true,
                        italic: true,
                        strike: false,
                    },
                },
                Run::Text {
                    text: "b".into(),
                    marks: Marks {
                        bold: false,
                        italic: true,
                        strike: false,
                    },
                },
            ],
            vec![
                Run::Text {
                    text: "a".into(),
                    marks: Marks {
                        bold: true,
                        italic: false,
                        strike: true,
                    },
                },
                Run::Text {
                    text: "b".into(),
                    marks: Marks {
                        bold: true,
                        italic: false,
                        strike: false,
                    },
                },
            ],
        ];
        for runs in cases {
            let md = serialize_inline_runs(&runs);
            assert_eq!(parse_inline_runs(&md), runs, "failed for {md}");
        }
    }

    #[test]
    fn typing_multiplication_keeps_the_expression_and_caret_in_source_coordinates() {
        let source = "@wynik = $x*$y";
        let mut doc = RichDoc::from_markdown(source);
        doc.selection = DocSelection::collapsed(DocPos {
            block: 0,
            offset: source.len(),
        });
        doc.insert_text("*", "pl");
        assert_eq!(doc.selection.head.offset, source.len() + 1);
        assert_eq!(
            doc.blocks[0],
            Block::Text {
                kind: BlockKind::Paragraph,
                depth: 0,
                runs: vec![Run::Text {
                    text: format!("{source}*"),
                    marks: Marks::default()
                }],
            }
        );
    }

    #[test]
    fn shortcuts_enter_backspace_and_atomic_dates_behave_like_apple_notes() {
        let mut doc = RichDoc::from_markdown("");
        doc.insert_text("## ", "pl");
        assert_eq!(
            doc.active_block_kind(),
            Some(BlockKind::Heading { level: 2 })
        );
        doc.insert_text("Nagłówek", "pl");
        doc.insert_newline("pl");
        assert_eq!(doc.active_block_kind(), Some(BlockKind::Paragraph));

        doc.insert_text("- [ ] ", "pl");
        assert_eq!(
            doc.active_block_kind(),
            Some(BlockKind::Task { checked: false })
        );
        doc.insert_text("Kupić **mleko**", "pl");
        assert_eq!(doc.to_markdown(), "## Nagłówek\n- [ ] Kupić **mleko**");

        // Enter in non-empty task creates new unchecked task
        doc.insert_newline("pl");
        assert_eq!(
            doc.active_block_kind(),
            Some(BlockKind::Task { checked: false })
        );
        // Enter in empty task exits checklist back to paragraph
        doc.insert_newline("pl");
        assert_eq!(doc.active_block_kind(), Some(BlockKind::Paragraph));

        // Insert date and verify atomic delete on single Backspace
        doc.apply_date(
            DateEditTarget::InsertAtCursor,
            Some(DateTag {
                date: "2027-04-14".into(),
                repeat: Some((2, 'w')),
            }),
            "pl",
        );
        assert!(doc.to_markdown().contains("@{2027-04-14|2w}"));
        let Block::Text { runs, .. } = &doc.blocks[2] else {
            panic!("expected a date in the third block");
        };
        assert!(project_runs(runs, "pl").text.contains("↻\u{00A0}2 tyg"));
        assert!(project_runs(runs, "en").text.contains("↻\u{00A0}2 wk"));
        // Trailing space + date pill -> 2 backspaces remove space then whole date atomically
        doc.backspace(false, "pl");
        doc.backspace(false, "pl");
        assert!(!doc.to_markdown().contains("@{"));

        // Undo restores date
        assert!(doc.undo());
        assert!(doc.to_markdown().contains("@{2027-04-14|2w}"));
    }

    #[test]
    fn plain_snippet_strips_all_markdown_syntax() {
        assert_eq!(
            plain_snippet("- [ ] **Kioto** @{2027-04-14|2w}", "pl", true),
            "○ Kioto ↻ 2w"
        );
        assert_eq!(plain_snippet("## ***Ważne***", "pl", false), "Ważne");
        assert_eq!(plain_snippet("!{media-1}", "pl", false), "");
    }
}

#[cfg(test)]
mod table_query_tests {
    use super::*;
    use notatnik_core::{note_table::Summary, table_query::Size};
    #[test]
    fn query_is_one_inline_object_for_editing_and_undo() {
        let q = Query {
            table: "table".into(),
            summary: Summary::Count,
            column: String::new(),
            filters: vec![],
            prefix: "Łącznie".into(),
            suffix: String::new(),
            size: Size::Normal,
            highlight: true,
        };
        let mut doc = RichDoc::from_markdown("Za zakupy.");
        doc.selection = DocSelection::collapsed(DocPos {
            block: 0,
            offset: 9,
        });
        doc.insert_text(&q.markup(), "pl");
        let body = format!("Za zakupy{}.", q.markup());
        assert_eq!(doc.to_markdown(), body);
        assert_eq!(RichDoc::from_markdown(&body).to_markdown(), body);
        doc.backspace(false, "pl");
        assert_eq!(doc.to_markdown(), "Za zakupy.");
        assert!(doc.undo());
        assert_eq!(doc.to_markdown(), body);
        doc.selection.anchor.offset = 9;
        let results = HashMap::from([((0, 1), "7".to_owned())]);
        assert_eq!(doc.copy_selection("pl", &results).as_deref(), Some("7"));
        doc.insert_text("7", "pl");
        assert_eq!(doc.to_markdown(), "Za zakupy7.");
        doc.selection.anchor.offset = 9;
        doc.paste("7", "pl");
        assert_eq!(doc.to_markdown(), body);
    }
}
