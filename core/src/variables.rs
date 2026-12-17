//! Notebook variables are derived from the declarations in its current notes.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    Text(Arc<str>),
}

impl Value {
    pub fn label(&self) -> String {
        match self {
            Self::Number(n) if *n != 0. && !(0.000001..1e15).contains(&n.abs()) => {
                let formatted = format!("{n:.13e}");
                let (mantissa, exponent) = formatted.split_once('e').expect("finite number");
                format!(
                    "{}e{exponent}",
                    mantissa.trim_end_matches('0').trim_end_matches('.')
                )
            }
            Self::Number(n) if *n == 0. => "0".into(),
            Self::Number(n) => {
                let decimals = (13 - n.abs().log10().floor() as i32).clamp(0, 20) as usize;
                if decimals == 0 {
                    format!("{n:.0}")
                } else {
                    format!("{n:.decimals$}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .into()
                }
            }
            Self::Text(s) => s
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect(),
        }
    }

    fn excerpt(self) -> Self {
        if let Self::Text(text) = &self
            && let Some((end, _)) = text.char_indices().nth(160)
        {
            return Self::Text(format!("{}…", &text[..end]).into());
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    Set,
    Add,
    Subtract,
    Multiply,
    Divide,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Undefined,
    NumberRequired,
    DivisionByZero,
    Overflow,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    pub start: usize,
    pub end: usize,
    pub source: String,
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occurrences: Vec<Occurrence>,
    pub operation: Option<Operation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operand: Option<Value>,
    pub value: Option<Value>,
    pub problem: Option<Problem>,
}

/// An identifier inside a compound chip, with UTF-16 offsets into its source.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Occurrence {
    pub start: usize,
    pub end: usize,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub note_id: String,
    pub title: String,
    pub line: usize,
    pub before: String,
    pub context: String,
    pub after: String,
    pub modified: u64,
    pub chip: Chip,
    pub previous: Option<Value>,
}

pub type Lines = BTreeMap<usize, Vec<Chip>>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotebookVariables {
    pub values: BTreeMap<String, Value>,
    pub history: BTreeMap<String, Vec<Change>>,
    pub notes: HashMap<String, Lines>,
}

pub struct NoteSource<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub modified: u64,
    pub times: &'a [u64],
    pub conflict: bool,
}

pub fn next_change_time(now: u64, latest_note_modified: u64) -> u64 {
    now.max(latest_note_modified.saturating_add(1))
        .min(9_007_199_254_740_991)
}

#[derive(Debug)]
enum Expr<'a> {
    Literal(Value),
    Var(&'a str),
    Binary(Box<Self>, char, Box<Self>),
    Negative(Box<Self>),
}

fn arithmetic(a: Value, op: char, b: Value) -> Result<Value, Problem> {
    let (Value::Number(a), Value::Number(b)) = (a, b) else {
        return Err(Problem::NumberRequired);
    };
    let n = match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        '/' if b == 0. => return Err(Problem::DivisionByZero),
        '/' => a / b,
        _ => unreachable!(),
    };
    n.is_finite()
        .then_some(Value::Number(n))
        .ok_or(Problem::Overflow)
}

impl<'a> Expr<'a> {
    fn references(&self, names: &mut Vec<&'a str>) {
        match self {
            Self::Var(name) => names.push(name),
            Self::Binary(a, _, b) => {
                a.references(names);
                b.references(names);
            }
            Self::Negative(a) => a.references(names),
            _ => {}
        }
    }

    fn evaluate(&self, values: &BTreeMap<String, Value>) -> Result<Value, Problem> {
        match self {
            Self::Literal(v) => Ok(v.clone()),
            Self::Var(name) => values.get(*name).cloned().ok_or(Problem::Undefined),
            Self::Binary(a, op, b) => arithmetic(a.evaluate(values)?, *op, b.evaluate(values)?),
            Self::Negative(a) => arithmetic(Value::Number(0.), '-', a.evaluate(values)?),
        }
    }
}

fn name_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn name_char(c: char) -> bool {
    name_start(c) || c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c)
}

pub fn valid_name(name: &str) -> bool {
    name.starts_with(name_start) && name.chars().all(name_char)
}

/// Serialize a value entered through the variable form as a single note declaration.
pub fn declaration(name: &str, value: &str, numeric: bool) -> Option<String> {
    format_declaration('$', name, value, numeric)
}

pub fn initializer(name: &str, value: &str, numeric: bool) -> Option<String> {
    format_declaration('@', name, value, numeric)
}

fn format_declaration(marker: char, name: &str, value: &str, numeric: bool) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let literal = if numeric {
        let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
        let Some((Expr::Literal(Value::Number(number)), end)) = atom(digits, 0) else {
            return None;
        };
        if end != digits.len() || !number.is_finite() {
            return None;
        }
        value.to_owned()
    } else {
        // Protect note markup inside the JSON string while preserving its decoded value.
        serde_json::to_string(value)
            .ok()?
            .chars()
            .map(|ch| match ch {
                '*' | '~' | '@' | '[' | ']' | '`' => format!("\\u{:04x}", ch as u32),
                _ => ch.to_string(),
            })
            .collect()
    };
    Some(format!("{marker}{name} = {literal}"))
}

pub fn may_contain_syntax(text: &str) -> bool {
    text.contains(['$', '@'])
}

pub fn insertion_spacing(
    before: Option<char>,
    after: Option<char>,
) -> (&'static str, &'static str) {
    let leading =
        before.is_some_and(|ch| name_char(ch) || matches!(ch, '$' | '@' | '\\' | ':' | ';' | ','));
    let trailing = after.is_some_and(|ch| name_char(ch) || matches!(ch, '$' | '@'));
    (
        if leading { " " } else { "" },
        if trailing { " " } else { "" },
    )
}

fn name(s: &str, marker: char) -> Option<(&str, usize)> {
    let rest = s.strip_prefix(marker)?;
    if !rest.starts_with(name_start) {
        return None;
    }
    let end = rest.find(|c| !name_char(c)).unwrap_or(rest.len());
    Some((&rest[..end], end + 1))
}

pub fn completion(text: &str, caret: usize) -> Option<(std::ops::Range<usize>, &str)> {
    let before = text.get(..caret)?;
    let start = before.rfind('$')?;
    let prefix = &before[start + 1..];
    if !(boundary(before, start)
        || parse_line(&before[..start], 0, 0)
            .last()
            .is_some_and(|p| p.end == start && p.is_reference()))
        || (!prefix.is_empty()
            && (!prefix.starts_with(name_start) || !prefix.chars().all(name_char)))
    {
        return None;
    }
    let tail = &text[caret..];
    let end = caret + tail.find(|c| !name_char(c)).unwrap_or(tail.len());
    Some((start..end, prefix))
}

fn boundary(line: &str, start: usize) -> bool {
    !line[..start].ends_with(|c| name_char(c) || matches!(c, '$' | '\\'))
}

fn atom(s: &str, depth: usize) -> Option<(Expr<'_>, usize)> {
    if depth >= 16 {
        return None;
    }
    if let Some((id, len)) = name(s, '$') {
        return Some((Expr::Var(id), len));
    }
    if s.starts_with(['+', '-']) {
        let inner = s[1..].trim_start();
        let (expr, len) = atom(inner, depth + 1)?;
        let expr = if s.starts_with('-') {
            Expr::Negative(Box::new(expr))
        } else {
            expr
        };
        return Some((expr, s.len() - inner.len() + len));
    }
    if let Some(inner) = s.strip_prefix('(') {
        let inner = inner.trim_start();
        let (expr, len) = expression(inner, 0, depth + 1)?;
        let tail = inner[len..].trim_start();
        return tail
            .starts_with(')')
            .then_some((expr, s.len() - tail.len() + 1));
    }
    if s.starts_with(['"', '“', '„']) {
        let quote = s.chars().next()?;
        let mut escape = false;
        for (i, c) in s.char_indices().skip(1) {
            if !escape && (c == if quote == '"' { '"' } else { '”' } || (quote == '„' && c == '“'))
            {
                let value = if quote == '"' {
                    serde_json::from_str::<String>(&s[..=i]).ok()?
                } else {
                    s[quote.len_utf8()..i].to_owned()
                };
                return Some((Expr::Literal(Value::Text(value.into())), i + c.len_utf8()));
            }
            escape = !escape && c == '\\';
        }
        return None;
    }
    let integer = s.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = integer;
    if let Some(fraction) = s[end..].strip_prefix(['.', ',']) {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            end += digits + 1;
        }
    }
    if end == 0 || s[end..].starts_with(name_char) {
        return None;
    }
    let n: f64 = if s[..end].contains(',') {
        s[..end].replace(',', ".").parse().ok()?
    } else {
        s[..end].parse().ok()?
    };
    Some((Expr::Literal(Value::Number(n)), end))
}

fn expression(s: &str, minimum: u8, depth: usize) -> Option<(Expr<'_>, usize)> {
    let (mut lhs, mut end) = atom(s, depth)?;
    for _ in 0..64 {
        let tail = s[end..].trim_start();
        let Some(op) = tail.chars().next() else { break };
        let precedence = match op {
            '+' | '-' => 1,
            '*' | '/' => 2,
            _ => break,
        };
        if precedence < minimum {
            break;
        }
        let rhs = tail[1..].trim_start();
        let Some((rhs_expr, len)) = expression(rhs, precedence + 1, depth + 1) else {
            break;
        };
        lhs = Expr::Binary(Box::new(lhs), op, Box::new(rhs_expr));
        end = s.len() - rhs.len() + len;
    }
    Some((lhs, end))
}

struct Parsed<'a> {
    line: usize,
    raw: &'a str,
    offset: usize,
    start: usize,
    end: usize,
    start_utf16: usize,
    end_utf16: usize,
    target: Option<(&'a str, Operation)>,
    expr: Expr<'a>,
}

impl<'a> Parsed<'a> {
    fn is_reference(&self) -> bool {
        self.target.is_none() && matches!(self.expr, Expr::Var(_))
    }

    fn source(&self) -> &'a str {
        &self.raw[self.start..self.end]
    }

    fn chip(&self, result: Result<Value, Problem>) -> Chip {
        let mut references = Vec::new();
        references.extend(self.target.map(|(name, _)| name));
        self.expr.references(&mut references);
        let mut names = Vec::new();
        for &name in &references {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let source = self.source();
        let occurrences = if self.is_reference() || (self.target.is_some() && references.len() == 1)
        {
            Vec::new()
        } else {
            let mut cursor = 0;
            let mut column = 0;
            references
                .into_iter()
                .map(|name| {
                    // The parser borrows every identifier from this expression's source.
                    let start = name.as_ptr() as usize - source.as_ptr() as usize - 1;
                    let end = start + 1 + name.len();
                    column += source[cursor..start].encode_utf16().count();
                    let start = column;
                    column += 1 + name.encode_utf16().count();
                    cursor = end;
                    Occurrence {
                        start,
                        end: column,
                        name: name.into(),
                    }
                })
                .collect()
        };
        Chip {
            start: self.start_utf16,
            end: self.end_utf16,
            source: source.into(),
            names: names.into_iter().map(str::to_owned).collect(),
            group_names: Vec::new(),
            occurrences,
            operation: self.target.map(|(_, op)| op),
            operand: None,
            value: result.clone().ok().map(Value::excerpt),
            problem: result.err(),
        }
    }
}

fn parse_line(raw: &str, line: usize, offset: usize) -> impl Iterator<Item = Parsed<'_>> {
    let mut cursor = 0;
    let mut reference_end = None;
    let mut code_delimiter = 0;
    let mut last = 0;
    let mut column = 0;
    let mut finish = move |start, end, target, expr| {
        let start_utf16 = column + raw[last..start].encode_utf16().count();
        let end_utf16 = start_utf16 + raw[start..end].encode_utf16().count();
        column = end_utf16;
        last = end;
        Parsed {
            line,
            raw,
            offset,
            start,
            end,
            start_utf16,
            end_utf16,
            target,
            expr,
        }
    };
    std::iter::from_fn(move || {
        while let Some(relative) = raw[cursor..].find(['$', '@', '`']) {
            let start = cursor + relative;
            cursor = start + 1;
            if raw.as_bytes()[start] == b'`' {
                let count = raw[start..].bytes().take_while(|&b| b == 96).count();
                cursor = start + count;
                if code_delimiter == count {
                    code_delimiter = 0;
                } else if code_delimiter == 0 {
                    code_delimiter = count;
                }
                continue;
            }
            if code_delimiter != 0 {
                continue;
            }
            let source = &raw[start..];
            let marker = raw.as_bytes()[start] as char;
            if marker == '@' {
                if let Some((_, len)) = crate::note_links::NoteLink::from_prefix(source) {
                    cursor = start + len;
                    continue;
                }
                if !boundary(raw, start) || raw[..start].ends_with('@') {
                    continue;
                }
            } else if !(boundary(raw, start) || reference_end == Some(start)) {
                continue;
            }
            let Some((name, name_len)) = name(source, marker) else {
                continue;
            };
            let tail = source[name_len..].trim_start();
            if marker == '@' {
                cursor = start + name_len;
                let (expr, end) = if let Some(rhs) = tail.strip_prefix('=') {
                    let rhs = rhs.trim_start();
                    let Some((expr, len)) = expression(rhs, 0, 0) else {
                        continue;
                    };
                    (expr, raw.len() - rhs.len() + len)
                } else if ["+=", "-=", "*=", "/="]
                    .iter()
                    .any(|sign| tail.starts_with(sign))
                {
                    continue;
                } else {
                    (Expr::Literal(Value::Number(0.)), cursor)
                };
                cursor = end;
                return Some(finish(start, end, Some((name, Operation::Set)), expr));
            }
            for (sign, operation) in [
                ("+=", Operation::Add),
                ("-=", Operation::Subtract),
                ("*=", Operation::Multiply),
                ("/=", Operation::Divide),
                ("=", Operation::Set),
            ] {
                if let Some(rhs) = tail.strip_prefix(sign).filter(|rhs| !rhs.starts_with('=')) {
                    let rhs = rhs.trim_start();
                    if let Some((expr, len)) = expression(rhs, 0, 0) {
                        cursor = raw.len() - rhs.len() + len;
                        return Some(finish(start, cursor, Some((name, operation)), expr));
                    }
                    // Keep the unfinished declaration editable.
                    cursor = start + name_len;
                    break;
                }
            }
            let (expr, len) = expression(source, 0, 0)?;
            cursor = start + len;
            let parsed = finish(start, cursor, None, expr);
            reference_end = parsed.is_reference().then_some(cursor);
            return Some(parsed);
        }
        None
    })
}

pub fn literal_ranges(line: &str) -> impl Iterator<Item = std::ops::Range<usize>> {
    parse_line(line, 0, 0).map(|p| p.start..p.end)
}

fn parse(body: &str) -> impl Iterator<Item = Parsed<'_>> {
    body.split('\n')
        .enumerate()
        .scan(0, |offset, (i, line)| {
            let start = *offset;
            *offset += line.len() + 1;
            Some((i, line, start))
        })
        .flat_map(|(i, line, offset)| parse_line(line, i, offset))
}

pub(crate) fn has_variables(body: &str) -> bool {
    may_contain_syntax(body) && parse(body).next().is_some()
}

fn declaration_clock<'a>(
    body: &str,
    times: &'a [u64],
    fallback: u64,
) -> impl FnMut(&Parsed<'_>) -> u64 + use<'a> {
    // Older notes only stored timestamps for dollar assignments.
    let legacy_times = !times.is_empty()
        && body.contains('@')
        && times.len()
            == parse(body)
                .filter(|p| p.target.is_some() && p.source().starts_with('$'))
                .count();
    let mut times = times.iter();
    move |parsed| {
        if legacy_times && parsed.source().starts_with('@') {
            fallback
        } else {
            times.next().copied().unwrap_or(fallback)
        }
    }
}

/// Keep the dates of unchanged declarations. Match the unchanged regions of an
/// edit first so inserting or removing a repeated command cannot date its neighbor.
pub fn retime(body: &str, old: &[(&str, &[u64], u64)], now: u64) -> Vec<u64> {
    if !may_contain_syntax(body) {
        return Vec::new();
    }
    let declarations: Vec<_> = parse(body).filter(|p| p.target.is_some()).collect();
    let mut stamps = vec![None; declarations.len()];
    for &(prior, times, fallback) in old {
        let (prefix, old_end, new_end) = crate::reconcile::EditSpan::between(prior, body).bounds();
        let mut aligned = vec![None; declarations.len()];
        let mut moved: HashMap<&str, VecDeque<u64>> = HashMap::new();
        let mut next_time = declaration_clock(prior, times, fallback);
        for parsed in parse(prior).filter(|p| p.target.is_some()) {
            let time = next_time(&parsed);
            let start = parsed.offset + parsed.start;
            let position = if parsed.offset + parsed.end <= prefix {
                Some(start)
            } else if start >= old_end {
                Some(new_end + (start - old_end))
            } else {
                None
            };
            let matching = position
                .and_then(|position| {
                    declarations
                        .binary_search_by_key(&position, |p| p.offset + p.start)
                        .ok()
                })
                .filter(|&j| declarations[j].source() == parsed.source());
            if let Some(j) = matching {
                aligned[j] = Some(time);
            } else {
                moved.entry(parsed.source()).or_default().push_back(time);
            }
        }
        for (i, parsed) in declarations.iter().enumerate() {
            let candidate = aligned[i].map(|time| (0, time)).or_else(|| {
                moved
                    .get_mut(parsed.source())
                    .and_then(VecDeque::pop_front)
                    .map(|time| (1, time))
            });
            if let Some(candidate) = candidate {
                stamps[i] = Some(stamps[i].map_or(candidate, |old| candidate.min(old)));
            }
        }
    }
    stamps
        .into_iter()
        .map(|stamp| stamp.map_or(now, |(_, time)| time))
        .collect()
}

pub fn evaluate(sources: &[NoteSource<'_>]) -> NotebookVariables {
    let mut result = NotebookVariables::default();
    let mut declarations = Vec::new();
    let mut reads = Vec::new();
    for note in sources {
        if !may_contain_syntax(note.body) {
            continue;
        }
        let mut next_time = declaration_clock(note.body, note.times, note.modified);
        for p in parse(note.body) {
            if p.target.is_some() && !note.conflict {
                let time = next_time(&p);
                declarations.push((time, note, p));
            } else {
                reads.push((note.id, p, note.conflict));
            }
        }
    }
    declarations.sort_by_key(|(time, note, p)| (*time, note.id, p.line, p.start));
    for (modified, note, p) in declarations {
        let (name, operation) = p.target.expect("declaration");
        let previous = result.values.get(name).cloned();
        let operand = p.expr.evaluate(&result.values);
        let evaluated = operand
            .clone()
            .and_then(|value| {
                let op = match operation {
                    Operation::Set => return Ok(value),
                    Operation::Add => '+',
                    Operation::Subtract => '-',
                    Operation::Multiply => '*',
                    Operation::Divide => '/',
                };
                arithmetic(previous.clone().ok_or(Problem::Undefined)?, op, value)
            })
            .and_then(|value| {
                if matches!(value, Value::Number(n) if !n.is_finite()) {
                    Err(Problem::Overflow)
                } else {
                    Ok(value)
                }
            });
        if let Ok(value) = &evaluated {
            result.values.insert(name.into(), value.clone());
        }
        let mut chip = p.chip(evaluated);
        if operation != Operation::Set {
            chip.operand = operand.ok().map(Value::excerpt);
        }
        result
            .notes
            .entry(note.id.into())
            .or_default()
            .entry(p.line)
            .or_default()
            .push(chip.clone());
        result.history.entry(name.into()).or_default().push(Change {
            note_id: note.id.into(),
            title: note.title.into(),
            line: p.line,
            before: p.raw[..p.start]
                .chars()
                .rev()
                .take(55)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            context: p.source().into(),
            after: p.raw[p.end..].chars().take(55).collect(),
            modified,
            chip,
            previous,
        });
    }
    for (id, p, conflict) in reads {
        let evaluated = match p.target {
            // Conflict copies can show the shared value but do not participate in replay.
            Some((name, _)) if conflict => {
                result.values.get(name).cloned().ok_or(Problem::Undefined)
            }
            _ => p.expr.evaluate(&result.values),
        };
        let chip = p.chip(evaluated);
        result
            .notes
            .entry(id.into())
            .or_default()
            .entry(p.line)
            .or_default()
            .push(chip);
    }
    for lines in result.notes.values_mut() {
        for chips in lines.values_mut() {
            chips.sort_by_key(|chip| chip.start);
            for chip in chips.iter_mut().filter(|chip| chip.source.starts_with('@')) {
                // The history keeps the original result. In the note, an initializer
                // follows the same current value as a reference to its target.
                if let Some(name) = chip.names.first()
                    && let Some(value) = result.values.get(name)
                {
                    chip.value = Some(value.clone().excerpt());
                    chip.problem = None;
                }
                chip.occurrences.clear();
            }
            let mut start = 0;
            while start < chips.len() {
                let mut end = start + 1;
                let is_reference = |chip: &Chip| {
                    chip.operation.is_none()
                        && chip.names.len() == 1
                        && chip.source.strip_prefix('$') == Some(chip.names[0].as_str())
                };
                while end < chips.len()
                    && chips[end - 1].end == chips[end].start
                    && is_reference(&chips[end - 1])
                    && is_reference(&chips[end])
                {
                    end += 1;
                }
                if end - start > 1 {
                    let mut names = Vec::new();
                    for chip in &chips[start..end] {
                        if !names.contains(&chip.names[0]) {
                            names.push(chip.names[0].clone());
                        }
                    }
                    for chip in &mut chips[start..end] {
                        chip.group_names.clone_from(&names);
                    }
                }
                start = end;
            }
        }
    }
    result
}

/// Find annotations within a rich-text projection whose formatting markers
/// have been removed. Caret positions remain offsets into the projected source.
pub fn project_chips<'a>(
    raw: &str,
    text: &str,
    chips: &'a [Chip],
) -> Vec<(std::ops::Range<usize>, &'a Chip)> {
    let mut result = Vec::new();
    let mut visible_end = 0;
    let mut raw_end = 0;
    let mut raw_column = 0;
    let mut chars = raw.char_indices().peekable();
    for chip in chips {
        while raw_column < chip.start {
            let Some((_, c)) = chars.next() else {
                return result;
            };
            raw_column += c.len_utf16();
        }
        let start = chars.peek().map_or(raw.len(), |(i, _)| *i);
        if raw_column != chip.start || !raw[start..].starts_with(&chip.source) {
            continue;
        }
        let ordinal = raw[raw_end..start].matches(&chip.source).count();
        let Some((relative, _)) = text[visible_end..].match_indices(&chip.source).nth(ordinal)
        else {
            continue;
        };
        let start_visible = visible_end + relative;
        visible_end = start_visible + chip.source.len();
        raw_end = start + chip.source.len();
        result.push((start_visible..visible_end, chip));
    }
    result
}

impl Chip {
    pub fn occurrence_ranges(&self) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
        let mut chars = self.source.char_indices().peekable();
        let mut column = 0;
        self.occurrences.iter().map(move |occurrence| {
            let mut byte_offset = |end| {
                while column < end {
                    let Some((_, c)) = chars.next() else { break };
                    column += c.len_utf16();
                }
                chars.peek().map_or(self.source.len(), |(i, _)| *i)
            };
            (
                byte_offset(occurrence.start)..byte_offset(occurrence.end),
                occurrence.name.as_str(),
            )
        })
    }

    pub fn history_names(&self) -> &[String] {
        if self.group_names.is_empty() {
            &self.names
        } else {
            &self.group_names
        }
    }

    pub fn display_name(&self) -> String {
        if !self.occurrences.is_empty() {
            self.source.clone()
        } else if self.operation.is_some() {
            self.names[0].clone()
        } else {
            self.source.replace('$', "")
        }
    }

    /// Compact representation of a compound assignment, such as `+111`.
    pub fn operation_label(&self) -> Option<String> {
        let (sign, marker) = match self.operation? {
            Operation::Set => return None,
            Operation::Add => ('+', "+="),
            Operation::Subtract => ('−', "-="),
            Operation::Multiply => ('×', "*="),
            Operation::Divide => ('÷', "/="),
        };
        let operand = match &self.operand {
            Some(value) => value.label(),
            None => self
                .source
                .strip_prefix('$')
                .and_then(|s| s.strip_prefix(self.names.first()?))
                .and_then(|s| s.strip_prefix(marker))
                .map(str::trim)
                .unwrap_or_default()
                .to_owned(),
        };
        let mut chars = operand.chars();
        let short: String = chars.by_ref().take(18).collect();
        let operand = if chars.next().is_some() {
            format!("{short}…")
        } else {
            short
        };
        Some(format!("{sign}{operand}"))
    }

    pub fn label(&self) -> String {
        if let Some(value) = &self.value {
            let value = value.label();
            if value.is_empty() {
                return "“”".into();
            }
            let mut chars = value.chars();
            let short: String = chars.by_ref().take(32).collect();
            if chars.next().is_some() {
                format!("{short}…")
            } else {
                short
            }
        } else if self.problem == Some(Problem::Undefined) {
            "…".into()
        } else {
            "!".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_declarations_keep_values_literal_and_reject_invalid_numbers() {
        let text = "Opłacono \"bilet\" *na jutro* @{2030-01-01} [link] `kod` \\";
        let text_source = declaration("status_1", text, false).unwrap();
        let number_source = declaration("budżet", "-120,50", true).unwrap();
        let body = format!("{text_source}\n{number_source}\n$budżet = +88\nSaldo: $budżet.");
        let view = evaluate(&[NoteSource {
            id: "n",
            title: "",
            body: &body,
            modified: 40,
            times: &[],
            conflict: false,
        }]);
        assert_eq!(view.values["status_1"], Value::Text(text.into()));
        assert_eq!(view.values["budżet"], Value::Number(88.));
        assert_eq!(
            view.history["budżet"][1].previous,
            Some(Value::Number(-120.5))
        );
        assert_eq!(view.notes["n"][&3][0].value, Some(Value::Number(88.)));
        for invalid in ["", "12 zł", "1 + 2", "1,2.3", "1e10", "--4"] {
            assert!(declaration("budżet", invalid, true).is_none());
        }
        assert!(declaration("mój budżet", "100", true).is_none());
        assert_eq!(insertion_spacing(Some('ż'), Some('a')), (" ", " "));
        assert_eq!(insertion_spacing(Some(':'), Some('.')), (" ", ""));
        assert_eq!(insertion_spacing(Some('('), Some(')')), ("", ""));
    }

    #[test]
    fn adjacent_references_keep_individual_values_and_share_history_names() {
        let body = "$zarobki = 30\n$wydatki = 12\n🌿 $zarobki$wydatki$zarobki\n\\$x$y text$x$y";
        let view = evaluate(&[NoteSource {
            id: "n",
            title: "",
            body,
            modified: 40,
            times: &[],
            conflict: false,
        }]);
        let chips = &view.notes["n"][&2];
        assert_eq!(chips.len(), 3);
        assert_eq!(chips[0].start, 3);
        assert_eq!(chips[0].end, chips[1].start);
        assert_eq!(chips[0].value, Some(Value::Number(30.)));
        assert_eq!(chips[1].value, Some(Value::Number(12.)));
        assert!(
            chips
                .iter()
                .all(|chip| chip.history_names() == ["zarobki", "wydatki"])
        );
        assert!(!view.notes["n"].contains_key(&3));
        assert_eq!(completion("$zarobki$wy", 11), Some((8..11, "wy")));
    }

    #[test]
    fn inline_expressions_use_precedence_and_invalid_operations_keep_the_previous_value() {
        let body = concat!(
            "**$wpływy = 100**\n",
            "$koszt = 10\n$koszt *= 3\n$koszt /= 2\n",
            "$koszt /= 0\n$wpływy - $koszt * 2; $wpływy / ($koszt + 5)\n",
            "$temat = „renesans“\n$temat + 2\n",
            "waluta $30, `$ignoruj = 1`, ``$też = 4``, \\$pomijam",
        );
        let notes = [NoteSource {
            id: "n",
            title: "",
            body,
            modified: 40,
            times: &[],
            conflict: false,
        }];
        let view = evaluate(&notes);
        assert_eq!(view.values["koszt"], Value::Number(15.));
        assert_eq!(
            view.history["koszt"][3].chip.problem,
            Some(Problem::DivisionByZero)
        );
        assert_eq!(view.notes["n"][&5][0].value, Some(Value::Number(70.)));
        assert_eq!(view.notes["n"][&5][1].value, Some(Value::Number(5.)));
        assert_eq!(view.values["temat"], Value::Text("renesans".into()));
        assert_eq!(
            view.notes["n"][&7][0].problem,
            Some(Problem::NumberRequired)
        );
        assert!(!view.notes["n"].contains_key(&8));
        assert_eq!(
            completion("🌿 $wpłYwy tutaj", "🌿 $wpł".len()),
            Some((5..13, "wpł"))
        );
    }

    #[test]
    fn compound_assignments_expose_their_operand_for_the_chip() {
        let body = "$cecylia = 0\n$cecylia += 111\n$cecylia -= 11\n$cecylia *= 2\n$cecylia /= 5\n$x = 2\n$cecylia += $x * 3";
        let view = evaluate(&[NoteSource {
            id: "n",
            title: "",
            body,
            modified: 40,
            times: &[],
            conflict: false,
        }]);
        let chip = &view.notes["n"][&1][0];
        assert_eq!(chip.operation, Some(Operation::Add));
        assert_eq!(chip.operand, Some(Value::Number(111.)));
        assert_eq!(chip.operation_label().as_deref(), Some("+111"));
        assert_eq!(chip.label(), "111");
        assert_eq!(
            view.notes["n"][&2][0].operation_label().as_deref(),
            Some("−11")
        );
        assert_eq!(
            view.notes["n"][&3][0].operation_label().as_deref(),
            Some("×2")
        );
        assert_eq!(
            view.notes["n"][&4][0].operation_label().as_deref(),
            Some("÷5")
        );
        assert_eq!(view.notes["n"][&0][0].operation_label(), None);
        assert_eq!(view.notes["n"][&6][0].operand, Some(Value::Number(6.)));
        assert_eq!(
            view.notes["n"][&6][0].operation_label().as_deref(),
            Some("+6")
        );
        assert_eq!(view.values["cecylia"], Value::Number(46.));
    }

    #[test]
    fn repeated_declarations_keep_the_date_of_the_occurrence_that_survives() {
        let old = "$x += 1\n$x = 10\n$x += 1";
        let new = "$x = 10\n$x += 1";
        assert_eq!(retime(new, &[(old, &[1, 2, 3], 0)], 4), [2, 3]);
        assert_eq!(retime(old, &[(new, &[2, 3], 0)], 4), [4, 2, 3]);
        let mixed = "@y\n$x = 10\n$x += 1";
        assert_eq!(retime(mixed, &[(mixed, &[2, 3], 6)], 7), [6, 2, 3]);
    }

    #[test]
    fn initializers_stay_compact_and_protect_other_at_syntax() {
        let body = concat!(
            "@ż = $wcześniej * 2\n",
            "@zero\n",
            "@{2030-01-01} a@adres.pl \\@ucieczka `@kod` @@podwójny @niedokończony =\n",
            "$wcześniej = 4\n$ż += 4",
        );
        let view = evaluate(&[NoteSource {
            id: "n",
            title: "",
            body,
            modified: 8,
            times: &[2, 3, 1, 6],
            conflict: false,
        }]);
        assert_eq!(view.notes["n"][&0][0].display_name(), "ż");
        assert_eq!(view.notes["n"][&0][0].value, Some(Value::Number(12.)));
        assert_eq!(view.history["ż"][0].chip.value, Some(Value::Number(8.)));
        assert_eq!(view.notes["n"][&1][0].value, Some(Value::Number(0.)));
        assert!(!view.notes["n"].contains_key(&2));
    }

    #[test]
    fn projected_ranges_pass_an_escaped_duplicate_and_markdown() {
        let raw = "🌿 \\$s **$s = 2**";
        let view = evaluate(&[NoteSource {
            id: "n",
            title: "",
            body: raw,
            modified: 40,
            times: &[],
            conflict: false,
        }]);
        let text = "🌿 \\$s $s = 2";
        let projected = project_chips(raw, text, &view.notes["n"][&0]);
        assert_eq!(&text[projected[0].0.clone()], "$s = 2");
    }
}
