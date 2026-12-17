//! Deterministic Polish natural-language time & time-range extractor for lines containing date tags.
//!
//! Pure text parsing (no ML/LLM) supporting forms like:
//! - `"o 12:00"`, `"12:00"`, `"21:37"`, `"o 12.30"`
//! - `"wyniesc smieci o 19"`, `"o 8 rano"`, `"o 8 wieczorem"`, `"o 19-tej"`
//! - `"praca od 10:00 do 18"`, `"szkoła od ósmej do 21:37"`, `"między 14 a 16"`
//! - `"wyjazd rodzinny 16-18"`, `"16:00-19:00"`, `"16:30–18:00"`, `"w godzinach 10-14"`
//! - `"o wpół do ósmej"`, `"kwadrans po ósmej"`, `"za kwadrans ósma"`, `"w południe"`, `"o północy"`

use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Clock time in 24-hour format.
/// Start times are in `00:00..=23:59`; end times may also be `24:00`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClockTime {
    pub hour: u8,
    pub minute: u8,
}

impl ClockTime {
    pub fn from_hm(hour: u8, minute: u8, allow_24: bool) -> Option<Self> {
        if minute > 59 {
            return None;
        }
        if hour < 24 || (allow_24 && hour == 24 && minute == 0) {
            Some(Self { hour, minute })
        } else {
            None
        }
    }

    pub fn total_minutes(self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }

    pub fn format_hhmm(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// Either a single clock time (`start`) or a time range (`start`..`end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeSpec {
    pub start: ClockTime,
    pub end: Option<ClockTime>,
}

impl TimeSpec {
    pub fn single(start: ClockTime) -> Self {
        Self { start, end: None }
    }

    pub fn range(start: ClockTime, end: ClockTime) -> Self {
        Self {
            start,
            end: Some(end),
        }
    }

    /// Canonical compact display label, e.g. `"19:00"` or `"10:00–18:00"`.
    pub fn format_label(self) -> String {
        match self.end {
            Some(end) => format!("{}–{}", self.start.format_hhmm(), end.format_hhmm()),
            None => self.start.format_hhmm(),
        }
    }
}

/// A matched time or time-range span within a single line (UTF-8 byte offsets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeMatch {
    pub start_byte: usize,
    pub end_byte: usize,
    pub spec: TimeSpec,
}

fn fold_token(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ł' { 'l' } else { c })
        .collect()
}

struct Token<'a> {
    start: usize,
    end: usize,
    raw: &'a str,
    folded: String,
}

fn byte_in_ranges(byte: usize, excluded: &[Range<usize>]) -> Option<usize> {
    for r in excluded {
        if byte >= r.start && byte < r.end {
            return Some(r.end);
        }
    }
    None
}

fn overlaps_excluded(start: usize, end: usize, excluded: &[Range<usize>]) -> bool {
    excluded.iter().any(|r| r.start < end && r.end > start)
}

fn tokenize<'a>(input: &'a str, excluded: &[Range<usize>]) -> Vec<Token<'a>> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(jump) = byte_in_ranges(i, excluded) {
            i = jump;
            continue;
        }
        // Always skip raw canonical `@{...}` tags even if caller didn't list them in `excluded`.
        if input[i..].starts_with("@{")
            && let Some(rel) = input[i + 2..].find('}')
            && rel <= 18
        {
            i = i + 2 + rel + 1;
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if ch.is_alphanumeric() {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                if byte_in_ranges(i, excluded).is_some() {
                    break;
                }
                let Some(next) = input[i..].chars().next() else {
                    break;
                };
                if next.is_alphanumeric() {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            let raw = &input[start..i];
            tokens.push(Token {
                start,
                end: i,
                raw,
                folded: fold_token(raw),
            });
        } else {
            i += ch.len_utf8();
        }
    }
    tokens
}

fn gap_between<'a>(
    input: &'a str,
    tokens: &[Token<'a>],
    a: usize,
    b: usize,
    excluded: &[Range<usize>],
) -> Option<&'a str> {
    let ta = tokens.get(a)?;
    let tb = tokens.get(b)?;
    if ta.end > tb.start || overlaps_excluded(ta.end, tb.start, excluded) {
        return None;
    }
    let slice = &input[ta.end..tb.start];
    if slice.contains("@{") || slice.contains('\n') || slice.contains('\r') {
        return None;
    }
    Some(slice)
}

fn is_h_space(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_whitespace() && c != '\n' && c != '\r')
}

fn is_dot_or_space(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c == '.' || (c.is_whitespace() && c != '\n' && c != '\r'))
}

fn is_dash_gap(s: &str) -> bool {
    let trimmed = s.trim_matches(|c: char| c.is_whitespace() && c != '\n' && c != '\r');
    matches!(trimmed, "-" | "–" | "—")
}

fn is_hour_keyword(word: &str) -> bool {
    matches!(word, "godz" | "godzina" | "godzinie" | "g")
}

fn is_hours_plural_keyword(word: &str) -> bool {
    matches!(word, "godzinach" | "godz")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DayPeriod {
    Morning,
    Afternoon,
    Evening,
    Night,
}

fn parse_day_period(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> Option<(DayPeriod, usize)> {
    let w0 = tokens.get(idx)?.folded.as_str();
    match w0 {
        "rano" => Some((DayPeriod::Morning, 1)),
        "popoludniu" => Some((DayPeriod::Afternoon, 1)),
        "wieczorem" => Some((DayPeriod::Evening, 1)),
        "noca" => Some((DayPeriod::Night, 1)),
        "nad"
            if gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
                && tokens.get(idx + 1).is_some_and(|t| t.folded == "ranem") =>
        {
            Some((DayPeriod::Morning, 2))
        }
        "przed"
            if gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
                && tokens.get(idx + 1).is_some_and(|t| t.folded == "poludniem") =>
        {
            Some((DayPeriod::Morning, 2))
        }
        "po" if gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
            && tokens.get(idx + 1).is_some_and(|t| t.folded == "poludniu") =>
        {
            Some((DayPeriod::Afternoon, 2))
        }
        "w" if gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
            && tokens.get(idx + 1).is_some_and(|t| t.folded == "nocy") =>
        {
            Some((DayPeriod::Night, 2))
        }
        _ => None,
    }
}

fn apply_day_period(hour: u8, period: DayPeriod) -> u8 {
    match period {
        DayPeriod::Morning => {
            if hour == 12 {
                0
            } else {
                hour
            }
        }
        DayPeriod::Afternoon | DayPeriod::Evening => {
            if (1..=11).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
        DayPeriod::Night => {
            if hour == 12 {
                0
            } else if (8..=11).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
    }
}

/// Parse Polish feminine ordinal hour words (`pierwsza`/`pierwszej`/`pierwszą` .. `dwudziesta trzecia`).
/// Returns `(hour, tokens_consumed, is_midnight)`.
fn parse_polish_ordinal_hour(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> Option<(u8, usize, bool)> {
    let w0 = tokens.get(idx)?.folded.as_str();
    // Compound 21..=23: "dwudziesta pierwsza", "dwudziestej trzeciej", etc.
    if matches!(w0, "dwudziesta" | "dwudziestej")
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && let Some(w1) = tokens.get(idx + 1).map(|t| t.folded.as_str())
    {
        let unit = match w1 {
            "pierwsza" | "pierwszej" => Some(1),
            "druga" | "drugiej" => Some(2),
            "trzecia" | "trzeciej" => Some(3),
            _ => None,
        };
        if let Some(u) = unit {
            return Some((20 + u, 2, false));
        }
    }
    match w0 {
        "polnoc" | "polnocy" | "polnoca" => Some((0, 1, true)),
        "poludnie" | "poludnia" | "poludniu" => Some((12, 1, false)),
        "pierwsza" | "pierwszej" => Some((1, 1, false)),
        "druga" | "drugiej" => Some((2, 1, false)),
        "trzecia" | "trzeciej" => Some((3, 1, false)),
        "czwarta" | "czwartej" => Some((4, 1, false)),
        "piata" | "piatej" => Some((5, 1, false)),
        "szosta" | "szostej" => Some((6, 1, false)),
        "siodma" | "siodmej" => Some((7, 1, false)),
        "osma" | "osmej" => Some((8, 1, false)),
        "dziewiata" | "dziewiatej" => Some((9, 1, false)),
        "dziesiata" | "dziesiatej" => Some((10, 1, false)),
        "jedenasta" | "jedenastej" => Some((11, 1, false)),
        "dwunasta" | "dwunastej" => Some((12, 1, false)),
        "trzynasta" | "trzynastej" => Some((13, 1, false)),
        "czternasta" | "czternastej" => Some((14, 1, false)),
        "pietnasta" | "pietnastej" => Some((15, 1, false)),
        "szesnasta" | "szesnastej" => Some((16, 1, false)),
        "siedemnasta" | "siedemnastej" => Some((17, 1, false)),
        "osiemnasta" | "osiemnastej" => Some((18, 1, false)),
        "dziewietnasta" | "dziewietnastej" => Some((19, 1, false)),
        "dwudziesta" | "dwudziestej" => Some((20, 1, false)),
        _ => None,
    }
}

fn parse_polish_unit_minute(word: &str) -> Option<u8> {
    match word {
        "jeden" | "jedna" => Some(1),
        "dwa" | "dwie" => Some(2),
        "trzy" => Some(3),
        "cztery" => Some(4),
        "piec" => Some(5),
        "szesc" => Some(6),
        "siedem" => Some(7),
        "osiem" => Some(8),
        "dziewiec" => Some(9),
        _ => None,
    }
}

fn parse_polish_spoken_minutes(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> Option<(u8, usize)> {
    let w0 = tokens.get(idx)?.folded.as_str();
    if w0 == "zero"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && let Some(u) = tokens
            .get(idx + 1)
            .and_then(|t| parse_polish_unit_minute(&t.folded))
    {
        return Some((u, 2));
    }
    let tens = match w0 {
        "dwadziescia" => Some(20),
        "trzydziesci" => Some(30),
        "czterdziesci" => Some(40),
        "piecdziesiat" => Some(50),
        _ => None,
    };
    if let Some(t) = tens {
        if gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
            && let Some(u) = tokens
                .get(idx + 1)
                .and_then(|tok| parse_polish_unit_minute(&tok.folded))
        {
            return Some((t + u, 2));
        }
        return Some((t, 1));
    }
    let single = match w0 {
        "dziesiec" => Some(10),
        "jedenascie" => Some(11),
        "dwanascie" => Some(12),
        "trzynascie" => Some(13),
        "czternascie" => Some(14),
        "pietnascie" => Some(15),
        "szesnascie" => Some(16),
        "siedemnascie" => Some(17),
        "osiemnascie" => Some(18),
        "dziewietnascie" => Some(19),
        "piec" => Some(5),
        _ => None,
    };
    single.map(|m| (m, 1))
}

fn parse_ascii_u8(raw: &str, max_len: usize) -> Option<u8> {
    if raw.is_empty() || raw.len() > max_len || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Parse an hour token like `"19"`, `"8"`, `"19tej"`, `"8ej"`, or `"19-tej"` / `"8-ej"`.
/// Returns `(hour, tokens_consumed, has_ordinal_suffix)`.
fn parse_numeric_hour(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
    allow_24: bool,
) -> Option<(u8, usize, bool)> {
    let tok = tokens.get(idx)?;
    if let Some(h) = parse_ascii_u8(tok.raw, 2)
        && (h < 24 || (allow_24 && h == 24))
    {
        // Optional hyphenated ordinal suffix: "19-tej", "8-ej", "19-ta", "19-tą"
        if gap_between(input, tokens, idx, idx + 1, excluded) == Some("-")
            && let Some(suf) = tokens.get(idx + 1)
            && matches!(suf.folded.as_str(), "tej" | "ej" | "ta" | "a")
        {
            return Some((h, 2, true));
        }
        return Some((h, 1, false));
    }
    // Directly attached ordinal suffix: "19tej", "8ej"
    let f = tok.folded.as_str();
    for suffix in ["tej", "ej"] {
        if let Some(num) = f.strip_suffix(suffix)
            && let Some(h) = parse_ascii_u8(num, 2)
            && (h < 24 || (allow_24 && h == 24))
        {
            return Some((h, 1, true));
        }
    }
    None
}

fn is_polish_month(word: &str) -> bool {
    matches!(
        word,
        "styczen"
            | "stycznia"
            | "styczniu"
            | "luty"
            | "lutego"
            | "lutym"
            | "marzec"
            | "marca"
            | "marcu"
            | "kwiecien"
            | "kwietnia"
            | "kwietniu"
            | "maj"
            | "maja"
            | "maju"
            | "czerwiec"
            | "czerwca"
            | "czerwcu"
            | "lipiec"
            | "lipca"
            | "lipcu"
            | "sierpien"
            | "sierpnia"
            | "sierpniu"
            | "wrzesien"
            | "wrzesnia"
            | "wrzesniu"
            | "pazdziernik"
            | "pazdziernika"
            | "pazdzierniku"
            | "listopad"
            | "listopada"
            | "listopadzie"
            | "grudzien"
            | "grudnia"
            | "grudniu"
    )
}

fn is_disallowed_following_unit(word: &str) -> bool {
    is_polish_month(word)
        || matches!(
            word,
            "zl" | "zloty"
                | "zlote"
                | "zlotych"
                | "pln"
                | "eur"
                | "euro"
                | "usd"
                | "dolarow"
                | "kg"
                | "dag"
                | "g"
                | "gram"
                | "gramow"
                | "mg"
                | "km"
                | "m"
                | "cm"
                | "mm"
                | "l"
                | "litr"
                | "litrow"
                | "ml"
                | "szt"
                | "sztuk"
                | "sztuki"
                | "osob"
                | "osoby"
                | "osobe"
                | "lat"
                | "lata"
                | "rok"
                | "roku"
                | "dni"
                | "dzien"
                | "dnia"
                | "tyg"
                | "tygodni"
                | "tygodnie"
                | "tydzien"
                | "mies"
                | "miesiecy"
                | "miesiace"
                | "miesiac"
                | "min"
                | "minut"
                | "minuty"
                | "minute"
                | "sek"
                | "sekund"
                | "sekundy"
                | "sekunde"
                | "godz"
                | "godzin"
                | "godziny"
                | "godzine"
                | "h"
                | "hr"
                | "hrs"
                | "proc"
                | "procent"
                | "stopni"
                | "stopnie"
                | "st"
                | "str"
                | "stron"
                | "strony"
                | "strona"
                | "pkt"
                | "punktow"
                | "punkty"
                | "razy"
                | "raz"
                | "klasy"
                | "klasa"
                | "klasie"
                | "miejsc"
                | "miejsca"
                | "pietro"
                | "pietrze"
                | "pietra"
        )
}

fn is_disallowed_preceding_word_for_bare_range(word: &str) -> bool {
    matches!(
        word,
        "str"
            | "strona"
            | "strony"
            | "stron"
            | "zad"
            | "zadanie"
            | "zadania"
            | "zadan"
            | "pkt"
            | "punkt"
            | "punkty"
            | "rozdz"
            | "rozdzial"
            | "rozdzialy"
            | "art"
            | "nr"
            | "numer"
            | "tel"
            | "telefon"
            | "ul"
            | "ulica"
            | "pokoj"
            | "pokoje"
            | "sala"
            | "sale"
            | "klasa"
            | "klasy"
            | "grupa"
            | "wiek"
            | "cena"
            | "kwota"
            | "dnia"
            | "dni"
            | "wersja"
            | "v"
            | "odc"
            | "odcinek"
            | "odcinki"
            | "tom"
            | "cz"
            | "czesc"
            | "czesci"
            | "r"
            | "rok"
            | "lata"
            | "poz"
            | "pozycja"
            | "tab"
            | "tabela"
            | "rys"
            | "rysunek"
            | "slajd"
            | "slajdy"
    )
}

fn has_bad_leading_boundary(input: &str, byte_pos: usize) -> bool {
    let Some(prev) = input[..byte_pos].chars().next_back() else {
        return false;
    };
    prev.is_alphanumeric()
        || matches!(
            prev,
            ':' | '-' | '–' | '—' | '/' | '.' | '@' | '#' | '_' | '$' | '€'
        )
}

fn has_bad_trailing_boundary(input: &str, byte_pos: usize, allow_dash_after: bool) -> bool {
    let rest = &input[byte_pos..];
    let Some(next) = rest.chars().next() else {
        return false;
    };
    if next.is_alphanumeric() || matches!(next, '/' | '%' | '°' | '_' | '@') {
        return true;
    }
    let after_next = rest[next.len_utf8()..].chars().next();
    match next {
        ':' => after_next.is_some_and(|c| c.is_ascii_digit()),
        '.' | ',' => after_next.is_some_and(|c| c.is_ascii_digit()),
        '-' | '–' | '—' if !allow_dash_after => after_next.is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct ParsedAtom {
    time: ClockTime,
    consumed: usize,
    has_colon_minutes: bool,
    has_explicit_period: bool,
    is_spoken_12h_word: bool,
    is_midnight: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomStyle {
    /// Strict bare time (no leading preposition): `HH:MM`, `wpół do ...`, `kwadrans po ...`, `za kwadrans ...`,
    /// or Polish ordinal + minutes / time-of-day.
    Bare,
    /// Strongly cued (`o`, `od`, `do`, `godz.`, `między`, range endpoint): allows bare hour digits, `HH.MM`, and spoken ordinals.
    Cued,
    /// Semi-cued (`na`, `ok.`, `około`, `po`, `przed`): allows `HH:MM`, `HH.MM`, spoken ordinals, relative spoken phrases, or ordinal-suffixed digits (`19-tej`),
    /// plus bare digits ONLY if followed by a day period (`na 8 rano`).
    SemiCued,
}

fn parse_time_atom(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
    style: AtomStyle,
    allow_24: bool,
) -> Option<ParsedAtom> {
    let t0 = tokens.get(idx)?;
    let w0 = t0.folded.as_str();

    // 1. "wpół do <hour>" / "w pół do <hour>" / "pół do <hour>"
    {
        let do_idx = if matches!(w0, "wpol" | "pol")
            && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
            && tokens.get(idx + 1).is_some_and(|t| t.folded == "do")
        {
            Some(idx + 1)
        } else if w0 == "w"
            && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
            && tokens.get(idx + 1).is_some_and(|t| t.folded == "pol")
            && gap_between(input, tokens, idx + 1, idx + 2, excluded).is_some_and(is_h_space)
            && tokens.get(idx + 2).is_some_and(|t| t.folded == "do")
        {
            Some(idx + 2)
        } else {
            None
        };
        if let Some(di) = do_idx
            && gap_between(input, tokens, di, di + 1, excluded).is_some_and(is_h_space)
        {
            let h_idx = di + 1;
            let parsed_h = parse_polish_ordinal_hour(tokens, h_idx, input, excluded)
                .map(|(h, c, _)| (h, c, true))
                .or_else(|| {
                    parse_numeric_hour(tokens, h_idx, input, excluded, true)
                        .map(|(h, c, _)| (h, c, false))
                });
            if let Some((raw_h, h_len, is_word)) = parsed_h {
                let mut end_idx = h_idx + h_len;
                let mut adj_h = raw_h;
                let mut has_period = false;
                if gap_between(input, tokens, end_idx - 1, end_idx, excluded)
                    .is_some_and(is_h_space)
                    && let Some((period, p_len)) =
                        parse_day_period(tokens, end_idx, input, excluded)
                {
                    adj_h = apply_day_period(adj_h, period);
                    end_idx += p_len;
                    has_period = true;
                }
                let final_h = if adj_h == 0 { 23 } else { adj_h - 1 };
                if let Some(time) = ClockTime::from_hm(final_h, 30, false) {
                    return Some(ParsedAtom {
                        time,
                        consumed: end_idx - idx,
                        has_colon_minutes: true,
                        has_explicit_period: has_period,
                        is_spoken_12h_word: is_word && raw_h <= 12,
                        is_midnight: false,
                    });
                }
            }
        }
    }

    // 2. "kwadrans po <hour>"
    if w0 == "kwadrans"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && tokens.get(idx + 1).is_some_and(|t| t.folded == "po")
        && gap_between(input, tokens, idx + 1, idx + 2, excluded).is_some_and(is_h_space)
    {
        let h_idx = idx + 2;
        let parsed_h = parse_polish_ordinal_hour(tokens, h_idx, input, excluded)
            .map(|(h, c, _)| (h, c, true))
            .or_else(|| {
                parse_numeric_hour(tokens, h_idx, input, excluded, false)
                    .map(|(h, c, _)| (h, c, false))
            });
        if let Some((raw_h, h_len, is_word)) = parsed_h {
            let mut end_idx = h_idx + h_len;
            let mut adj_h = raw_h;
            let mut has_period = false;
            if gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
                && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
            {
                adj_h = apply_day_period(adj_h, period);
                end_idx += p_len;
                has_period = true;
            }
            if let Some(time) = ClockTime::from_hm(adj_h, 15, false) {
                return Some(ParsedAtom {
                    time,
                    consumed: end_idx - idx,
                    has_colon_minutes: true,
                    has_explicit_period: has_period,
                    is_spoken_12h_word: is_word && raw_h <= 12,
                    is_midnight: false,
                });
            }
        }
    }

    // 3. "za kwadrans <hour>"
    if w0 == "za"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && tokens.get(idx + 1).is_some_and(|t| t.folded == "kwadrans")
        && gap_between(input, tokens, idx + 1, idx + 2, excluded).is_some_and(is_h_space)
    {
        let h_idx = idx + 2;
        let parsed_h = parse_polish_ordinal_hour(tokens, h_idx, input, excluded)
            .map(|(h, c, _)| (h, c, true))
            .or_else(|| {
                parse_numeric_hour(tokens, h_idx, input, excluded, true)
                    .map(|(h, c, _)| (h, c, false))
            });
        if let Some((raw_h, h_len, is_word)) = parsed_h {
            let mut end_idx = h_idx + h_len;
            let mut adj_h = raw_h;
            let mut has_period = false;
            if gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
                && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
            {
                adj_h = apply_day_period(adj_h, period);
                end_idx += p_len;
                has_period = true;
            }
            let final_h = if adj_h == 0 { 23 } else { adj_h - 1 };
            if let Some(time) = ClockTime::from_hm(final_h, 45, false) {
                return Some(ParsedAtom {
                    time,
                    consumed: end_idx - idx,
                    has_colon_minutes: true,
                    has_explicit_period: has_period,
                    is_spoken_12h_word: is_word && raw_h <= 12,
                    is_midnight: false,
                });
            }
        }
    }

    // 4. Digital HH:MM (always allowed in all styles)
    if let Some(h) = parse_ascii_u8(t0.raw, 2)
        && gap_between(input, tokens, idx, idx + 1, excluded) == Some(":")
        && let Some(t1) = tokens.get(idx + 1)
        && t1.raw.len() == 2
        && let Some(m) = parse_ascii_u8(t1.raw, 2)
        && ClockTime::from_hm(h, m, allow_24).is_some()
    {
        let mut end_idx = idx + 2;
        let mut adj_h = h;
        let mut has_period = false;
        if gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
            && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
        {
            adj_h = apply_day_period(adj_h, period);
            end_idx += p_len;
            has_period = true;
        }
        let time = ClockTime::from_hm(adj_h, m, allow_24)?;
        return Some(ParsedAtom {
            time,
            consumed: end_idx - idx,
            has_colon_minutes: true,
            has_explicit_period: has_period,
            is_spoken_12h_word: false,
            is_midnight: false,
        });
    }

    // 5. Digital HH.MM (dot separator) when cued or semi-cued
    if style != AtomStyle::Bare
        && let Some(h) = parse_ascii_u8(t0.raw, 2)
        && gap_between(input, tokens, idx, idx + 1, excluded) == Some(".")
        && let Some(t1) = tokens.get(idx + 1)
        && t1.raw.len() == 2
        && let Some(m) = parse_ascii_u8(t1.raw, 2)
        && ClockTime::from_hm(h, m, allow_24).is_some()
    {
        // Reject DD.MM.YYYY dates
        if !input[t1.end..].starts_with('.') {
            let mut end_idx = idx + 2;
            let mut adj_h = h;
            let mut has_period = false;
            if gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
                && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
            {
                adj_h = apply_day_period(adj_h, period);
                end_idx += p_len;
                has_period = true;
            }
            let time = ClockTime::from_hm(adj_h, m, allow_24)?;
            return Some(ParsedAtom {
                time,
                consumed: end_idx - idx,
                has_colon_minutes: true,
                has_explicit_period: has_period,
                is_spoken_12h_word: false,
                is_midnight: false,
            });
        }
    }

    // 6. Polish spoken ordinal hour ("ósmej", "dwudziestej pierwszej", "północy", "południe")
    if let Some((raw_h, h_len, is_midnight)) =
        parse_polish_ordinal_hour(tokens, idx, input, excluded)
    {
        let mut end_idx = idx + h_len;
        let mut minute = 0u8;
        let mut has_minutes = false;
        if !is_midnight
            && gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
            && let Some((m, m_len)) = parse_polish_spoken_minutes(tokens, end_idx, input, excluded)
        {
            // Ensure spoken minute isn't followed by a unit like "o ósmej pięć osób"
            let after_m = end_idx + m_len;
            let followed_by_unit = gap_between(input, tokens, after_m - 1, after_m, excluded)
                .is_some_and(is_h_space)
                && tokens
                    .get(after_m)
                    .is_some_and(|t| is_disallowed_following_unit(&t.folded));
            if !followed_by_unit {
                minute = m;
                end_idx += m_len;
                has_minutes = true;
            }
        }
        let mut adj_h = raw_h;
        let mut has_period = false;
        if !is_midnight
            && gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
            && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
        {
            adj_h = apply_day_period(adj_h, period);
            end_idx += p_len;
            has_period = true;
        }
        if style != AtomStyle::Bare || has_minutes || has_period {
            let final_h = if is_midnight && allow_24 { 24 } else { adj_h };
            let time = ClockTime::from_hm(final_h, minute, allow_24)?;
            return Some(ParsedAtom {
                time,
                consumed: end_idx - idx,
                has_colon_minutes: has_minutes,
                has_explicit_period: has_period,
                is_spoken_12h_word: !is_midnight && raw_h <= 12,
                is_midnight,
            });
        }
    }

    // 7. Numeric hour ("19", "8", "19-tej", "19tej")
    if style != AtomStyle::Bare
        && let Some((raw_h, h_len, has_ord_suffix)) =
            parse_numeric_hour(tokens, idx, input, excluded, allow_24)
    {
        let mut end_idx = idx + h_len;
        let mut minute = 0u8;
        let mut has_minutes = false;
        if raw_h < 24
            && gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
            && let Some((m, m_len)) = parse_polish_spoken_minutes(tokens, end_idx, input, excluded)
        {
            let after_m = end_idx + m_len;
            let followed_by_unit = gap_between(input, tokens, after_m - 1, after_m, excluded)
                .is_some_and(is_h_space)
                && tokens
                    .get(after_m)
                    .is_some_and(|t| is_disallowed_following_unit(&t.folded));
            if !followed_by_unit {
                minute = m;
                end_idx += m_len;
                has_minutes = true;
            }
        }
        let mut adj_h = raw_h;
        let mut has_period = false;
        if raw_h < 24
            && gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
            && let Some((period, p_len)) = parse_day_period(tokens, end_idx, input, excluded)
        {
            adj_h = apply_day_period(adj_h, period);
            end_idx += p_len;
            has_period = true;
        }
        if style == AtomStyle::Cued || has_ord_suffix || has_minutes || has_period {
            let time = ClockTime::from_hm(adj_h, minute, allow_24)?;
            return Some(ParsedAtom {
                time,
                consumed: end_idx - idx,
                has_colon_minutes: has_minutes,
                has_explicit_period: has_period,
                is_spoken_12h_word: false,
                is_midnight: false,
            });
        }
    }

    None
}

fn resolve_range_times(start: ParsedAtom, end: ParsedAtom) -> TimeSpec {
    let mut end_time = end.time;
    // Polish spoken 12h convention: e.g. "od ósmej do piątej" -> 08:00–17:00
    if !end.has_explicit_period
        && end.is_spoken_12h_word
        && end_time.hour < 12
        && start.time.hour < 12
        && end_time.hour < start.time.hour
        && let Some(pm) = ClockTime::from_hm(end_time.hour + 12, end_time.minute, false)
    {
        end_time = pm;
    }
    TimeSpec::range(start.time, end_time)
}

fn check_trailing_unit_guard(
    tokens: &[Token<'_>],
    end_idx: usize,
    input: &str,
    excluded: &[Range<usize>],
    has_colon_minutes: bool,
) -> bool {
    if has_colon_minutes {
        return true;
    }
    if gap_between(input, tokens, end_idx - 1, end_idx, excluded).is_some_and(is_h_space)
        && let Some(next_tok) = tokens.get(end_idx)
        && is_disallowed_following_unit(&next_tok.folded)
    {
        return false;
    }
    true
}

fn skip_optional_hour_word(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> usize {
    if let Some(tok) = tokens.get(idx)
        && is_hour_keyword(&tok.folded)
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_dot_or_space)
    {
        return idx + 1;
    }
    idx
}

/// Try to match a time or time-range expression starting at `tokens[idx]`.
/// Returns `(tokens_consumed, TimeSpec)`.
fn match_time_at(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> Option<(usize, TimeSpec)> {
    let t0 = tokens.get(idx)?;
    if has_bad_leading_boundary(input, t0.start) {
        return None;
    }
    let w0 = t0.folded.as_str();

    // Optional "w godzinach" / "w godz." prefix
    if w0 == "w"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && let Some(t1) = tokens.get(idx + 1)
        && is_hours_plural_keyword(&t1.folded)
        && gap_between(input, tokens, idx + 1, idx + 2, excluded).is_some_and(is_dot_or_space)
    {
        let after = idx + 2;
        if let Some((consumed, spec)) =
            match_range_or_cued_after_prefix(tokens, after, input, excluded)
        {
            return Some((after - idx + consumed, spec));
        }
    }

    // 1. Prepositional range: "od [godz.] <T1> (do | - | – | —) [godz.] <T2>"
    if w0 == "od" && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space) {
        let a_idx = skip_optional_hour_word(tokens, idx + 1, input, excluded);
        if let Some(a1) = parse_time_atom(tokens, a_idx, input, excluded, AtomStyle::Cued, false) {
            let after_a1 = a_idx + a1.consumed;
            // Check for "do [godz.] <T2>"
            if gap_between(input, tokens, after_a1 - 1, after_a1, excluded).is_some_and(is_h_space)
                && tokens.get(after_a1).is_some_and(|t| t.folded == "do")
            {
                if gap_between(input, tokens, after_a1, after_a1 + 1, excluded)
                    .is_some_and(is_h_space)
                {
                    let b_idx = skip_optional_hour_word(tokens, after_a1 + 1, input, excluded);
                    if let Some(a2) =
                        parse_time_atom(tokens, b_idx, input, excluded, AtomStyle::Cued, true)
                    {
                        let end_idx = b_idx + a2.consumed;
                        let end_byte = tokens[end_idx - 1].end;
                        if !has_bad_trailing_boundary(input, end_byte, false)
                            && check_trailing_unit_guard(
                                tokens,
                                end_idx,
                                input,
                                excluded,
                                a1.has_colon_minutes || a2.has_colon_minutes,
                            )
                        {
                            return Some((end_idx - idx, resolve_range_times(a1, a2)));
                        }
                    }
                }
                // "od X do Y" where Y failed time validation (e.g. "od 10 do 15 maja" or "od 10 do 50 zł"):
                // never fall back to treating "od X" as a standalone time!
                return None;
            }
            // Check for dash range after "od": "od 10:00 - 18:00"
            if gap_between(input, tokens, after_a1 - 1, after_a1, excluded).is_some_and(is_dash_gap)
            {
                if let Some(a2) =
                    parse_time_atom(tokens, after_a1, input, excluded, AtomStyle::Cued, true)
                {
                    let end_idx = after_a1 + a2.consumed;
                    let end_byte = tokens[end_idx - 1].end;
                    if !has_bad_trailing_boundary(input, end_byte, false)
                        && check_trailing_unit_guard(
                            tokens,
                            end_idx,
                            input,
                            excluded,
                            a1.has_colon_minutes || a2.has_colon_minutes,
                        )
                    {
                        return Some((end_idx - idx, resolve_range_times(a1, a2)));
                    }
                }
                return None;
            }
            // Single open start time: "od 19", "od 10:00", "od ósmej"
            let end_byte = tokens[after_a1 - 1].end;
            if !has_bad_trailing_boundary(input, end_byte, false)
                && check_trailing_unit_guard(
                    tokens,
                    after_a1,
                    input,
                    excluded,
                    a1.has_colon_minutes,
                )
            {
                return Some((after_a1 - idx, TimeSpec::single(a1.time)));
            }
        }
    }

    // 2. "między / pomiędzy [godz.] <T1> a [godz.] <T2>"
    if matches!(w0, "miedzy" | "pomiedzy")
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
    {
        let a_idx = skip_optional_hour_word(tokens, idx + 1, input, excluded);
        if let Some(a1) = parse_time_atom(tokens, a_idx, input, excluded, AtomStyle::Cued, false) {
            let after_a1 = a_idx + a1.consumed;
            if gap_between(input, tokens, after_a1 - 1, after_a1, excluded).is_some_and(is_h_space)
                && tokens.get(after_a1).is_some_and(|t| t.folded == "a")
                && gap_between(input, tokens, after_a1, after_a1 + 1, excluded)
                    .is_some_and(is_h_space)
            {
                let b_idx = skip_optional_hour_word(tokens, after_a1 + 1, input, excluded);
                if let Some(a2) =
                    parse_time_atom(tokens, b_idx, input, excluded, AtomStyle::Cued, true)
                {
                    let end_idx = b_idx + a2.consumed;
                    let end_byte = tokens[end_idx - 1].end;
                    if !has_bad_trailing_boundary(input, end_byte, false)
                        && check_trailing_unit_guard(
                            tokens,
                            end_idx,
                            input,
                            excluded,
                            a1.has_colon_minutes || a2.has_colon_minutes,
                        )
                    {
                        return Some((end_idx - idx, resolve_range_times(a1, a2)));
                    }
                }
            }
        }
    }

    // 3. "w południe"
    if w0 == "w"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        && tokens
            .get(idx + 1)
            .is_some_and(|t| matches!(t.folded.as_str(), "poludnie" | "poludniu"))
    {
        let end_idx = idx + 2;
        if !has_bad_trailing_boundary(input, tokens[end_idx - 1].end, false) {
            return Some((
                2,
                TimeSpec::single(ClockTime {
                    hour: 12,
                    minute: 0,
                }),
            ));
        }
    }

    // 4. Strongly cued single or dash-range: "o [godz.] ...", "godz. ...", "godzina ...", "godzinie ..."
    if w0 == "o" && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space) {
        let a_idx = skip_optional_hour_word(tokens, idx + 1, input, excluded);
        if let Some((consumed, spec)) =
            parse_atom_or_dash_range(tokens, a_idx, input, excluded, AtomStyle::Cued)
        {
            return Some((a_idx - idx + consumed, spec));
        }
    }
    if is_hour_keyword(w0)
        && w0 != "g"
        && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_dot_or_space)
        && let Some((consumed, spec)) =
            parse_atom_or_dash_range(tokens, idx + 1, input, excluded, AtomStyle::Cued)
    {
        return Some((1 + consumed, spec));
    }
    if w0 == "g"
        && gap_between(input, tokens, idx, idx + 1, excluded)
            .is_some_and(|g| g.starts_with('.') && is_dot_or_space(g))
        && let Some((consumed, spec)) =
            parse_atom_or_dash_range(tokens, idx + 1, input, excluded, AtomStyle::Cued)
    {
        return Some((1 + consumed, spec));
    }

    // 5. "do [godz.] <T>" (standalone deadline time, e.g. "oddać projekt do 18:00" or "do 18")
    if w0 == "do" && gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space) {
        let a_idx = skip_optional_hour_word(tokens, idx + 1, input, excluded);
        let has_hour_word = a_idx > idx + 1;
        if let Some(a1) = parse_time_atom(tokens, a_idx, input, excluded, AtomStyle::Cued, true) {
            let end_idx = a_idx + a1.consumed;
            let end_byte = tokens[end_idx - 1].end;
            let bare_digit_safe = a1.has_colon_minutes
                || a1.has_explicit_period
                || a1.is_spoken_12h_word
                || a1.is_midnight
                || has_hour_word
                || (a1.time.hour >= 6 && {
                    // For bare "do 18", only match if not followed by a non-time word or unit
                    // (allow end of line, punctuation, date tag, or short trailing text after comma/space)
                    check_trailing_unit_guard(tokens, end_idx, input, excluded, false)
                        && !tokens
                            .get(end_idx)
                            .filter(|_| {
                                gap_between(input, tokens, end_idx - 1, end_idx, excluded)
                                    .is_some_and(is_h_space)
                            })
                            .is_some_and(|t| {
                                matches!(
                                    t.folded.as_str(),
                                    "pokoju"
                                        | "sali"
                                        | "grupy"
                                        | "sklepu"
                                        | "domu"
                                        | "pracy"
                                        | "szkoly"
                                )
                            })
                });
            if bare_digit_safe
                && !has_bad_trailing_boundary(input, end_byte, false)
                && check_trailing_unit_guard(tokens, end_idx, input, excluded, a1.has_colon_minutes)
            {
                return Some((end_idx - idx, TimeSpec::single(a1.time)));
            }
        }
    }

    // 6. Semi-cued: "na", "ok." / "około", "po", "przed"
    let semi_cue_gap_ok = match w0 {
        "na" | "okolo" | "po" | "przed" => {
            gap_between(input, tokens, idx, idx + 1, excluded).is_some_and(is_h_space)
        }
        "ok" => gap_between(input, tokens, idx, idx + 1, excluded)
            .is_some_and(|g| g.starts_with('.') && is_dot_or_space(g)),
        _ => false,
    };
    if semi_cue_gap_ok {
        let a_idx = skip_optional_hour_word(tokens, idx + 1, input, excluded);
        let style = if a_idx > idx + 1 {
            AtomStyle::Cued
        } else {
            AtomStyle::SemiCued
        };
        if let Some((consumed, spec)) =
            parse_atom_or_dash_range(tokens, a_idx, input, excluded, style)
        {
            return Some((a_idx - idx + consumed, spec));
        }
    }

    // 7. Bare dash range: "16-18", "16:00-19:00", "16:30–18", "8 - 16", "ósma-szesnasta"
    if let Some(a1) = parse_time_atom(tokens, idx, input, excluded, AtomStyle::Cued, false) {
        let after_a1 = idx + a1.consumed;
        if gap_between(input, tokens, after_a1 - 1, after_a1, excluded).is_some_and(is_dash_gap)
            && let Some(a2) =
                parse_time_atom(tokens, after_a1, input, excluded, AtomStyle::Cued, true)
        {
            let end_idx = after_a1 + a2.consumed;
            let end_byte = tokens[end_idx - 1].end;
            let has_colon = a1.has_colon_minutes || a2.has_colon_minutes;
            let prev_bad = !has_colon
                && idx > 0
                && gap_between(input, tokens, idx - 1, idx, excluded).is_some_and(is_dot_or_space)
                && is_disallowed_preceding_word_for_bare_range(&tokens[idx - 1].folded);
            let distinct_if_bare = has_colon || a1.time != a2.time;
            if !prev_bad
                && distinct_if_bare
                && !has_bad_trailing_boundary(input, end_byte, false)
                && check_trailing_unit_guard(tokens, end_idx, input, excluded, has_colon)
            {
                return Some((end_idx - idx, resolve_range_times(a1, a2)));
            }
        }
    }

    // 8. Bare single time: "12:00", "21:37", "wpół do ósmej", "kwadrans po ósmej", "ósma trzydzieści", "ósma rano"
    if let Some(a1) = parse_time_atom(tokens, idx, input, excluded, AtomStyle::Bare, false) {
        let end_idx = idx + a1.consumed;
        let end_byte = tokens[end_idx - 1].end;
        if !has_bad_trailing_boundary(input, end_byte, false)
            && check_trailing_unit_guard(tokens, end_idx, input, excluded, a1.has_colon_minutes)
        {
            return Some((a1.consumed, TimeSpec::single(a1.time)));
        }
    }

    None
}

fn parse_atom_or_dash_range(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
    style: AtomStyle,
) -> Option<(usize, TimeSpec)> {
    // Try dash range first when cued (e.g. "o 16:00-19:00", "godz. 16-18", "na 16-18")
    if let Some(a1) = parse_time_atom(tokens, idx, input, excluded, AtomStyle::Cued, false) {
        let after_a1 = idx + a1.consumed;
        if gap_between(input, tokens, after_a1 - 1, after_a1, excluded).is_some_and(is_dash_gap)
            && let Some(a2) =
                parse_time_atom(tokens, after_a1, input, excluded, AtomStyle::Cued, true)
        {
            let end_idx = after_a1 + a2.consumed;
            let end_byte = tokens[end_idx - 1].end;
            let has_colon = a1.has_colon_minutes || a2.has_colon_minutes;
            if !has_bad_trailing_boundary(input, end_byte, false)
                && check_trailing_unit_guard(tokens, end_idx, input, excluded, has_colon)
            {
                return Some((end_idx - idx, resolve_range_times(a1, a2)));
            }
        }
    }
    let a1 = parse_time_atom(tokens, idx, input, excluded, style, false)?;
    let end_idx = idx + a1.consumed;
    let end_byte = tokens[end_idx - 1].end;
    if has_bad_trailing_boundary(input, end_byte, false)
        || !check_trailing_unit_guard(tokens, end_idx, input, excluded, a1.has_colon_minutes)
    {
        return None;
    }
    Some((a1.consumed, TimeSpec::single(a1.time)))
}

fn match_range_or_cued_after_prefix(
    tokens: &[Token<'_>],
    idx: usize,
    input: &str,
    excluded: &[Range<usize>],
) -> Option<(usize, TimeSpec)> {
    // Allow "w godzinach od 10 do 18"
    if tokens.get(idx).is_some_and(|t| t.folded == "od") {
        return match_time_at(tokens, idx, input, excluded);
    }
    // Allow "w godzinach 10-14", "w godz. 10:00-14:00", "w godzinach 10 do 14"
    if let Some((consumed, spec)) =
        parse_atom_or_dash_range(tokens, idx, input, excluded, AtomStyle::Cued)
    {
        return Some((consumed, spec));
    }
    None
}

/// Find all Polish time and time-range expressions in `line`, skipping any bytes inside `excluded`.
pub fn extract_times_skipping(line: &str, excluded: &[Range<usize>]) -> Vec<TimeMatch> {
    let tokens = tokenize(line, excluded);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if let Some((consumed, spec)) = match_time_at(&tokens, i, line, excluded) {
            let start_byte = tokens[i].start;
            let end_byte = tokens[i + consumed - 1].end;
            matches.push(TimeMatch {
                start_byte,
                end_byte,
                spec,
            });
            i += consumed;
        } else {
            i += 1;
        }
    }
    matches
}

fn has_clause_break(slice: &str) -> bool {
    slice
        .chars()
        .any(|c| matches!(c, '\n' | ',' | ';' | '!' | '?' | '|'))
}

/// Extract all Polish time expressions on a line that contains at least one date tag,
/// returning each match paired with the index of the date tag it belongs to.
///
/// If `date_ranges` is empty, returns an empty vector (time detection only activates on lines with a date tag).
pub fn extract_times_for_date_tags(
    line: &str,
    date_ranges: &[Range<usize>],
) -> Vec<(TimeMatch, usize)> {
    if date_ranges.is_empty() {
        return Vec::new();
    }
    let matches = extract_times_skipping(line, date_ranges);
    if date_ranges.len() == 1 {
        return matches.into_iter().map(|m| (m, 0)).collect();
    }
    matches
        .into_iter()
        .map(|m| {
            let prev = date_ranges
                .iter()
                .enumerate()
                .rev()
                .find(|(_, r)| r.end <= m.start_byte)
                .map(|(idx, _)| idx);
            let next = date_ranges
                .iter()
                .enumerate()
                .find(|(_, r)| r.start >= m.end_byte)
                .map(|(idx, _)| idx);
            let owner = match (prev, next) {
                (Some(p), Some(n)) => {
                    let prev_break = has_clause_break(&line[date_ranges[p].end..m.start_byte]);
                    let next_break = has_clause_break(&line[m.end_byte..date_ranges[n].start]);
                    if !prev_break && next_break {
                        p
                    } else if prev_break && !next_break {
                        n
                    } else {
                        p
                    }
                }
                (Some(p), None) => p,
                (None, Some(n)) => n,
                (None, None) => 0,
            };
            (m, owner)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels_and_spans(line: &str) -> Vec<(&str, String)> {
        extract_times_skipping(line, &[])
            .into_iter()
            .map(|m| (&line[m.start_byte..m.end_byte], m.spec.format_label()))
            .collect()
    }

    #[test]
    fn parses_all_user_requested_polish_formats() {
        assert_eq!(
            labels_and_spans("spotkanie o 12:00 @{2026-12-15}"),
            vec![("o 12:00", "12:00".into())]
        );
        assert_eq!(
            labels_and_spans("12:00 obiad @{2026-12-15}"),
            vec![("12:00", "12:00".into())]
        );
        assert_eq!(
            labels_and_spans("wyniesc smieci o 19 @{2026-12-15}"),
            vec![("o 19", "19:00".into())]
        );
        assert_eq!(
            labels_and_spans("praca od 10:00 do 18 @{2026-12-15}"),
            vec![("od 10:00 do 18", "10:00–18:00".into())]
        );
        assert_eq!(
            labels_and_spans("szkoła od ósmej do 21:37 @{2026-12-15}"),
            vec![("od ósmej do 21:37", "08:00–21:37".into())]
        );
        assert_eq!(
            labels_and_spans("wyjazd rodzinny 16-18 @{2026-12-15}"),
            vec![("16-18", "16:00–18:00".into())]
        );
        assert_eq!(
            labels_and_spans("16:00-19:00 trening @{2026-12-15}"),
            vec![("16:00-19:00", "16:00–19:00".into())]
        );
    }

    #[test]
    fn parses_rich_polish_spoken_and_idiomatic_times() {
        assert_eq!(
            labels_and_spans("pobudka o wpół do ósmej @{2026-12-15}"),
            vec![("o wpół do ósmej", "07:30".into())]
        );
        assert_eq!(
            labels_and_spans("pociąg kwadrans po ósmej @{2026-12-15}"),
            vec![("kwadrans po ósmej", "08:15".into())]
        );
        assert_eq!(
            labels_and_spans("autobus za kwadrans dziewiąta @{2026-12-15}"),
            vec![("za kwadrans dziewiąta", "08:45".into())]
        );
        assert_eq!(
            labels_and_spans("kolacja o 8 wieczorem @{2026-12-15}"),
            vec![("o 8 wieczorem", "20:00".into())]
        );
        assert_eq!(
            labels_and_spans("praca od ósmej do piątej @{2026-12-15}"),
            vec![("od ósmej do piątej", "08:00–17:00".into())]
        );
        assert_eq!(
            labels_and_spans("dyżur między 14 a 16:30 @{2026-12-15}"),
            vec![("między 14 a 16:30", "14:00–16:30".into())]
        );
        assert_eq!(
            labels_and_spans("konsultacje w godzinach 10-14 @{2026-12-15}"),
            vec![("w godzinach 10-14", "10:00–14:00".into())]
        );
        assert_eq!(
            labels_and_spans("wizyta o godz. 9.15 @{2026-12-15}"),
            vec![("o godz. 9.15", "09:15".into())]
        );
        assert_eq!(
            labels_and_spans("urodziny o 19-tej @{2026-12-15}"),
            vec![("o 19-tej", "19:00".into())]
        );
        assert_eq!(
            labels_and_spans("spotkanie o dwudziestej pierwszej trzydzieści @{2026-12-15}"),
            vec![("o dwudziestej pierwszej trzydzieści", "21:30".into())]
        );
        assert_eq!(
            labels_and_spans("w południe obiad @{2026-12-15}"),
            vec![("w południe", "12:00".into())]
        );
        assert_eq!(
            labels_and_spans("od 18 do północy @{2026-12-15}"),
            vec![("od 18 do północy", "18:00–24:00".into())]
        );
        assert_eq!(
            labels_and_spans("10:00 sala 204 @{2026-12-15}"),
            vec![("10:00", "10:00".into())]
        );
    }

    #[test]
    fn avoids_common_polish_false_positives() {
        assert!(labels_and_spans("kupić 2 chleby i 3 mleka @{2026-12-15}").is_empty());
        assert!(labels_and_spans("przeczytać str. 16-18 @{2026-12-15}").is_empty());
        assert!(labels_and_spans("zrobić zadania 4-8 @{2026-12-15}").is_empty());
        assert!(labels_and_spans("kupić 2-3 kg ziemniaków @{2026-12-15}").is_empty());
        assert!(labels_and_spans("urlop od 10 do 15 maja @{2026-12-15}").is_empty());
        assert!(labels_and_spans("spóźnić się o 2 godziny @{2026-12-15}").is_empty());
        assert!(labels_and_spans("pierwsza wizyta u lekarza @{2026-12-15}").is_empty());
        assert!(labels_and_spans("zadzwonić 501-12-14 @{2026-12-15}").is_empty());
        assert!(labels_and_spans("data 2026-12-15 @{2026-12-15}").is_empty());
        assert!(labels_and_spans("kupić 15.05.2026 @{2026-12-15}").is_empty());
        assert!(labels_and_spans("zapłacić 19,50 zł @{2026-12-15}").is_empty());
    }

    #[test]
    fn associates_times_only_when_date_tag_present_and_maps_multiple_tags() {
        assert!(extract_times_for_date_tags("wyniesc smieci o 19", &[]).is_empty());

        let line = "@{2026-12-15} praca 8-16, @{2026-12-16} szkoła od ósmej do 21:37";
        let t1 = line.find("@{2026-12-15}").unwrap();
        let t2 = line.find("@{2026-12-16}").unwrap();
        let ranges = [t1..t1 + 13, t2..t2 + 13];
        let paired = extract_times_for_date_tags(line, &ranges);
        assert_eq!(paired.len(), 2);
        assert_eq!(paired[0].1, 0);
        assert_eq!(paired[0].0.spec.format_label(), "08:00–16:00");
        assert_eq!(paired[1].1, 1);
        assert_eq!(paired[1].0.spec.format_label(), "08:00–21:37");

        let line2 = "praca 10-18 @{2026-12-15}, trening 19-21 @{2026-12-16}";
        let a1 = line2.find("@{2026-12-15}").unwrap();
        let a2 = line2.find("@{2026-12-16}").unwrap();
        let paired2 = extract_times_for_date_tags(line2, &[a1..a1 + 13, a2..a2 + 13]);
        assert_eq!(paired2.len(), 2);
        assert_eq!(paired2[0].1, 0);
        assert_eq!(paired2[0].0.spec.format_label(), "10:00–18:00");
        assert_eq!(paired2[1].1, 1);
        assert_eq!(paired2[1].0.spec.format_label(), "19:00–21:00");
    }
}
