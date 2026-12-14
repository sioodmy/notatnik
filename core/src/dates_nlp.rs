//! Natural-language date & recurrence tagger for spoken voice notes and dictation.
//! Converts spoken Polish and English date expressions (e.g. "jutro trzeba kupić masło",
//! "w czwartek jechać z kotem", "co tydzień w poniedziałek", "next Friday", "15 maja")
//! into canonical Notatnik inline date tags (`@{YYYY-MM-DD}` / `@{YYYY-MM-DD|Nr}`).

use chrono::{Datelike, Duration, Months, NaiveDate, Weekday};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn fold_token(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ł' { 'l' } else { c })
        .collect()
}

struct Token {
    start: usize, // byte offset in input
    end: usize,   // byte offset in input
    raw: String,
    folded: String,
}

fn tokenize(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        // Skip existing `@{...}` tags atomically so we never double-tag.
        if input[i..].starts_with("@{")
            && let Some(close) = input[i + 2..].find('}')
        {
            i = i + 2 + close + 1;
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if ch.is_alphanumeric() {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let Some(next) = input[i..].chars().next() else {
                    break;
                };
                if next.is_alphanumeric() || next == '-' || next == '.' {
                    // Keep internal dots/dashes only if surrounded by digits (e.g. 15.05.2027, 2027-05-15)
                    if (next == '.' || next == '-')
                        && (!input[start..i]
                            .chars()
                            .next_back()
                            .is_some_and(|p| p.is_ascii_digit())
                            || !input[i + next.len_utf8()..]
                                .chars()
                                .next()
                                .is_some_and(|n| n.is_ascii_digit()))
                    {
                        break;
                    }
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            let raw = input[start..i].to_owned();
            let folded = fold_token(&raw);
            tokens.push(Token {
                start,
                end: i,
                raw,
                folded,
            });
        } else {
            i += ch.len_utf8();
        }
    }
    tokens
}

fn has_sentence_break_between(input: &str, a_end: usize, b_start: usize) -> bool {
    let between = &input[a_end..b_start];
    between.contains('\n')
        || between.contains('.')
        || between.contains('!')
        || between.contains('?')
        || between.contains(';')
        || between.contains(':')
        || between.contains(',')
}

fn parse_weekday(word: &str) -> Option<Weekday> {
    match word {
        "poniedzialek" | "poniedzialku" | "monday" | "mon" => Some(Weekday::Mon),
        "wtorek" | "wtorku" | "tuesday" | "tue" | "tues" => Some(Weekday::Tue),
        "sroda" | "srode" | "srody" | "wednesday" | "wed" => Some(Weekday::Wed),
        "czwartek" | "czwartku" | "thursday" | "thu" | "thur" | "thurs" => Some(Weekday::Thu),
        "piatek" | "piatku" | "friday" | "fri" => Some(Weekday::Fri),
        "sobota" | "sobote" | "soboty" | "saturday" | "sat" => Some(Weekday::Sat),
        "niedziela" | "niedziele" | "niedzieli" | "sunday" | "sun" => Some(Weekday::Sun),
        _ => None,
    }
}

fn parse_month(word: &str) -> Option<u32> {
    match word {
        "styczen" | "stycznia" | "styczniu" | "january" | "jan" => Some(1),
        "luty" | "lutego" | "lutym" | "february" | "feb" => Some(2),
        "marzec" | "marca" | "marcu" | "march" | "mar" => Some(3),
        "kwiecien" | "kwietnia" | "kwietniu" | "april" | "apr" => Some(4),
        "maj" | "maja" | "maju" | "may" => Some(5),
        "czerwiec" | "czerwca" | "czerwcu" | "june" | "jun" => Some(6),
        "lipiec" | "lipca" | "lipcu" | "july" | "jul" => Some(7),
        "sierpien" | "sierpnia" | "sierpniu" | "august" | "aug" => Some(8),
        "wrzesien" | "wrzesnia" | "wrzesniu" | "september" | "sep" | "sept" => Some(9),
        "pazdziernik" | "pazdziernika" | "pazdzierniku" | "october" | "oct" => Some(10),
        "listopad" | "listopada" | "listopadzie" | "november" | "nov" => Some(11),
        "grudzien" | "grudnia" | "grudniu" | "december" | "dec" => Some(12),
        _ => None,
    }
}

fn parse_small_number(word: &str) -> Option<u32> {
    let trimmed = word
        .trim_end_matches("st")
        .trim_end_matches("nd")
        .trim_end_matches("rd")
        .trim_end_matches("th")
        .trim_end_matches("go");
    if let Ok(n) = trimmed.parse::<u32>() {
        return Some(n);
    }
    match word {
        "jeden" | "jedna" | "jedno" | "jednego" | "pierwszego" | "pierwszy" | "one" | "a"
        | "an" | "first" => Some(1),
        "dwa" | "dwie" | "dwoch" | "drugiego" | "drugi" | "two" | "second" => Some(2),
        "trzy" | "trzech" | "trzeciego" | "trzeci" | "three" | "third" => Some(3),
        "cztery" | "czterech" | "czwartego" | "czwarty" | "four" | "fourth" => Some(4),
        "piec" | "pieciu" | "piatego" | "piaty" | "five" | "fifth" => Some(5),
        "szesc" | "szesciu" | "szostego" | "szosty" | "six" | "sixth" => Some(6),
        "siedem" | "siedmiu" | "siodmego" | "siodmy" | "seven" | "seventh" => Some(7),
        "osiem" | "osmiu" | "osmego" | "osmy" | "eight" | "eighth" => Some(8),
        "dziewiec" | "dziewieciu" | "dziewiatego" | "dziewiaty" | "nine" | "ninth" => Some(9),
        "dziesiec" | "dziesieciu" | "dziesiatego" | "dziesiaty" | "ten" | "tenth" => Some(10),
        "jedenascie" | "jedenastego" | "eleven" => Some(11),
        "dwanascie" | "dwunastego" | "twelve" => Some(12),
        "trzynascie" | "trzynastego" | "thirteen" => Some(13),
        "czternascie" | "czternastego" | "fourteen" => Some(14),
        "pietnascie" | "pietnastego" | "fifteen" => Some(15),
        "szesnascie" | "szesnastego" | "sixteen" => Some(16),
        "siedemnascie" | "siedemnastego" | "seventeen" => Some(17),
        "osiemnascie" | "osiemnastego" | "eighteen" => Some(18),
        "dziewietnascie" | "dziewietnastego" | "nineteen" => Some(19),
        "dwadziescia" | "dwudziestego" | "twenty" => Some(20),
        "trzydziesci" | "trzydziestego" | "thirty" => Some(30),
        _ => None,
    }
}

fn parse_day_number(tokens: &[Token], idx: usize, input: &str) -> Option<(u32, usize)> {
    let w = tokens.get(idx)?.folded.as_str();
    // Compound Polish ordinals: "dwudziestego trzeciego" -> 23, "trzydziestego pierwszego" -> 31
    if matches!(w, "dwudziestego" | "dwudziesty" | "dwadziescia" | "twenty")
        && let Some(next) = tokens.get(idx + 1)
        && !has_sentence_break_between(input, tokens[idx].end, next.start)
        && let Some(unit) = parse_small_number(&next.folded)
        && (1..=9).contains(&unit)
    {
        return Some((20 + unit, 2));
    }
    if matches!(
        w,
        "trzydziestego" | "trzydziesty" | "trzydziesci" | "thirty"
    ) && let Some(next) = tokens.get(idx + 1)
        && !has_sentence_break_between(input, tokens[idx].end, next.start)
        && let Some(unit) = parse_small_number(&next.folded)
        && unit == 1
    {
        return Some((31, 2));
    }
    let n = parse_small_number(w)?;
    if (1..=31).contains(&n) {
        Some((n, 1))
    } else {
        None
    }
}

fn next_weekday(anchor: NaiveDate, target: Weekday, force_next_week: bool) -> NaiveDate {
    let cur = anchor.weekday().num_days_from_monday() as i64;
    let want = target.num_days_from_monday() as i64;
    let mut delta = (want - cur + 7) % 7;
    if delta == 0 {
        delta = 7;
    }
    if force_next_week {
        // "w przyszły czwartek": if the target weekday is still later in the current Mon..Sun week,
        // advance by another 7 days into next calendar week.
        if want > cur {
            delta += 7;
        }
    }
    anchor + Duration::days(delta)
}

fn resolve_month_day(
    anchor: NaiveDate,
    month: u32,
    day: u32,
    explicit_year: Option<i32>,
) -> Option<NaiveDate> {
    if let Some(y) = explicit_year {
        return NaiveDate::from_ymd_opt(y, month, day);
    }
    let year = anchor.year();
    if let Some(d) = NaiveDate::from_ymd_opt(year, month, day)
        && d >= anchor
    {
        return Some(d);
    }
    NaiveDate::from_ymd_opt(year + 1, month, day)
        .or_else(|| NaiveDate::from_ymd_opt(year + 4, month, day)) // Feb 29
}

fn format_tag(date: NaiveDate, repeat: Option<(u32, char)>) -> String {
    let base = date.format("%Y-%m-%d");
    match repeat {
        Some((every, unit)) if (1..=365).contains(&every) => format!("@{{{base}|{every}{unit}}}"),
        _ => format!("@{{{base}}}"),
    }
}

fn is_day_unit(w: &str) -> bool {
    matches!(w, "dzien" | "dni" | "dnia" | "day" | "days")
}
fn is_week_unit(w: &str) -> bool {
    matches!(w, "tydzien" | "tygodnie" | "tygodni" | "week" | "weeks")
}
fn is_month_unit(w: &str) -> bool {
    matches!(w, "miesiac" | "miesiace" | "miesiecy" | "month" | "months")
}

fn parse_numeric_date(raw: &str, anchor: NaiveDate) -> Option<NaiveDate> {
    // ISO YYYY-MM-DD
    if raw.len() == 10 && raw.as_bytes()[4] == b'-' && raw.as_bytes()[7] == b'-' {
        return NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok();
    }
    // DD.MM.YYYY or DD.MM
    let parts: Vec<&str> = raw.split('.').collect();
    match parts.as_slice() {
        [d, m, y] => {
            let d: u32 = d.parse().ok()?;
            let m: u32 = m.parse().ok()?;
            let y: i32 = y.parse().ok()?;
            if !(1970..=2200).contains(&y) {
                return None;
            }
            NaiveDate::from_ymd_opt(y, m, d)
        }
        [d, m] => {
            if d.len() > 2 || m.len() != 2 {
                return None;
            }
            let d: u32 = d.parse().ok()?;
            let m: u32 = m.parse().ok()?;
            if !(1..=31).contains(&d) || !(1..=12).contains(&m) {
                return None;
            }
            resolve_month_day(anchor, m, d, None)
        }
        _ => None,
    }
}

/// Try to match a natural-language date or recurrence starting at `tokens[idx]`.
/// Returns `(tokens_consumed, canonical_tag)`.
fn match_at(
    tokens: &[Token],
    idx: usize,
    input: &str,
    anchor: NaiveDate,
    allow_bare_today: bool,
) -> Option<(usize, String)> {
    let t0 = tokens.get(idx)?;
    let w0 = t0.folded.as_str();

    let adjacent = |a: usize, b: usize| -> bool {
        if let (Some(ta), Some(tb)) = (tokens.get(a), tokens.get(b)) {
            !has_sentence_break_between(input, ta.end, tb.start)
        } else {
            false
        }
    };

    // 1. Numeric dates like 2027-05-15 or 15.05.2027 or 15.05
    if (t0.raw.contains('-') || t0.raw.contains('.'))
        && let Some(date) = parse_numeric_date(&t0.raw, anchor)
    {
        // Include optional leading "dnia" / "na" / "on"
        return Some((1, format_tag(date, None)));
    }

    // 2. Recurrence: "codziennie" / "daily" / "weekly" / "monthly"
    match w0 {
        "codziennie" | "daily" => return Some((1, format_tag(anchor, Some((1, 'd'))))),
        "cotygodniowo" | "weekly" => return Some((1, format_tag(anchor, Some((1, 'w'))))),
        "comiesiecznie" | "monthly" => return Some((1, format_tag(anchor, Some((1, 'm'))))),
        _ => {}
    }

    // 3. Recurrence: "co ..." / "every ..."
    if matches!(w0, "co" | "every") && adjacent(idx, idx + 1) {
        let w1 = tokens[idx + 1].folded.as_str();
        // "co poniedziałek" / "every monday"
        if let Some(wd) = parse_weekday(w1) {
            return Some((
                2,
                format_tag(next_weekday(anchor, wd, false), Some((1, 'w'))),
            ));
        }
        // "co dzień" / "every day"
        if is_day_unit(w1) {
            return Some((2, format_tag(anchor, Some((1, 'd')))));
        }
        // "co tydzień [w czwartek]" / "every week [on thursday]"
        if is_week_unit(w1) {
            if adjacent(idx + 1, idx + 2) {
                let w2 = tokens[idx + 2].folded.as_str();
                if matches!(w2, "w" | "we" | "on")
                    && adjacent(idx + 2, idx + 3)
                    && let Some(wd) = parse_weekday(&tokens[idx + 3].folded)
                {
                    return Some((
                        4,
                        format_tag(next_weekday(anchor, wd, false), Some((1, 'w'))),
                    ));
                }
                if let Some(wd) = parse_weekday(w2) {
                    return Some((
                        3,
                        format_tag(next_weekday(anchor, wd, false), Some((1, 'w'))),
                    ));
                }
            }
            return Some((2, format_tag(anchor, Some((1, 'w')))));
        }
        // "co miesiąc" / "every month"
        if is_month_unit(w1) {
            return Some((2, format_tag(anchor, Some((1, 'm')))));
        }
        // "co <N> dni/tygodnie/miesiące" / "every <N> days/weeks/months"
        if let Some(n) = parse_small_number(w1)
            && (1..=365).contains(&n)
            && adjacent(idx + 1, idx + 2)
        {
            let w2 = tokens[idx + 2].folded.as_str();
            if is_day_unit(w2) {
                return Some((3, format_tag(anchor, Some((n, 'd')))));
            }
            if is_week_unit(w2) {
                return Some((3, format_tag(anchor, Some((n, 'w')))));
            }
            if is_month_unit(w2) {
                return Some((3, format_tag(anchor, Some((n, 'm')))));
            }
        }
    }

    // 4. Relative offsets: "za <N> dni/tygodnie/miesiące" / "in <N> days/weeks/months"
    if matches!(w0, "za" | "in") && adjacent(idx, idx + 1) {
        let w1 = tokens[idx + 1].folded.as_str();
        if is_day_unit(w1) {
            return Some((2, format_tag(anchor + Duration::days(1), None)));
        }
        if is_week_unit(w1) {
            return Some((2, format_tag(anchor + Duration::days(7), None)));
        }
        if is_month_unit(w1)
            && let Some(d) = anchor.checked_add_months(Months::new(1))
        {
            return Some((2, format_tag(d, None)));
        }
        if let Some(n) = parse_small_number(w1)
            && (1..=365).contains(&n)
            && adjacent(idx + 1, idx + 2)
        {
            let w2 = tokens[idx + 2].folded.as_str();
            if is_day_unit(w2) {
                return Some((3, format_tag(anchor + Duration::days(i64::from(n)), None)));
            }
            if is_week_unit(w2) {
                return Some((
                    3,
                    format_tag(anchor + Duration::days(i64::from(n) * 7), None),
                ));
            }
            if is_month_unit(w2)
                && let Some(d) = anchor.checked_add_months(Months::new(n))
            {
                return Some((3, format_tag(d, None)));
            }
        }
    }

    // 5. Relative single days: dzisiaj / dziś / jutro / pojutrze / today / tomorrow / day after tomorrow
    match w0 {
        "dzisiaj" | "dzis" | "today" if allow_bare_today => {
            return Some((1, format_tag(anchor, None)));
        }
        "jutro" | "tomorrow" => {
            return Some((1, format_tag(anchor + Duration::days(1), None)));
        }
        "pojutrze" => {
            return Some((1, format_tag(anchor + Duration::days(2), None)));
        }
        "day"
            if adjacent(idx, idx + 1)
                && adjacent(idx + 1, idx + 2)
                && tokens[idx + 1].folded == "after"
                && tokens[idx + 2].folded == "tomorrow" =>
        {
            return Some((3, format_tag(anchor + Duration::days(2), None)));
        }
        "the"
            if adjacent(idx, idx + 1)
                && adjacent(idx + 1, idx + 2)
                && adjacent(idx + 2, idx + 3)
                && tokens[idx + 1].folded == "day"
                && tokens[idx + 2].folded == "after"
                && tokens[idx + 3].folded == "tomorrow" =>
        {
            return Some((4, format_tag(anchor + Duration::days(2), None)));
        }
        _ => {}
    }

    // 6. Weekdays with optional preposition & modifier:
    //    "w czwartek", "we wtorek", "na piątek", "w przyszły poniedziałek", "next friday", "on tuesday"
    if matches!(
        w0,
        "w" | "we"
            | "na"
            | "on"
            | "przyszly"
            | "przyszla"
            | "nastepny"
            | "nastepna"
            | "najblizszy"
            | "najblizsza"
            | "next"
            | "this"
    ) {
        let mut cursor = idx;
        let mut has_prep = false;
        let mut force_next = false;
        let mut has_mod = false;
        if matches!(tokens[cursor].folded.as_str(), "w" | "we" | "na" | "on") {
            has_prep = true;
            if adjacent(cursor, cursor + 1) {
                cursor += 1;
            } else {
                cursor = usize::MAX;
            }
        }
        if cursor != usize::MAX
            && let Some(tok) = tokens.get(cursor)
            && matches!(
                tok.folded.as_str(),
                "przyszly"
                    | "przyszla"
                    | "przyszlym"
                    | "nastepny"
                    | "nastepna"
                    | "najblizszy"
                    | "najblizsza"
                    | "ten"
                    | "te"
                    | "next"
                    | "this"
            )
        {
            has_mod = true;
            force_next = matches!(
                tok.folded.as_str(),
                "przyszly" | "przyszla" | "przyszlym" | "nastepny" | "nastepna" | "next"
            );
            if adjacent(cursor, cursor + 1) {
                cursor += 1;
            } else {
                cursor = usize::MAX;
            }
        }
        if cursor != usize::MAX
            && (has_prep || has_mod)
            && let Some(tok) = tokens.get(cursor)
            && let Some(wd) = parse_weekday(&tok.folded)
        {
            let date = next_weekday(anchor, wd, force_next);
            return Some((cursor - idx + 1, format_tag(date, None)));
        }
    }
    // Bare weekday in Polish/English ("czwartek", "piątek", "friday") ONLY when it's accusative/clear or standalone
    if let Some(wd) = parse_weekday(w0)
        && allow_bare_today
    {
        return Some((1, format_tag(next_weekday(anchor, wd, false), None)));
    }

    // 7. Explicit "dnia? <day> <month> [year]" (Polish & English: "15 maja", "na 3 kwietnia 2027", "dwudziestego trzeciego marca", "15th of May")
    {
        let mut cursor = idx;
        if matches!(w0, "dnia" | "na" | "on") && adjacent(cursor, cursor + 1) {
            cursor += 1;
        }
        if let Some((day, day_len)) = parse_day_number(tokens, cursor, input) {
            let mut m_idx = cursor + day_len;
            if adjacent(m_idx - 1, m_idx) {
                if tokens.get(m_idx).is_some_and(|t| t.folded == "of") && adjacent(m_idx, m_idx + 1)
                {
                    m_idx += 1;
                }
                if let Some(mtok) = tokens.get(m_idx)
                    && let Some(month) = parse_month(&mtok.folded)
                {
                    let mut consumed_end = m_idx + 1;
                    let mut explicit_year = None;
                    if adjacent(m_idx, m_idx + 1)
                        && let Some(ytok) = tokens.get(m_idx + 1)
                        && ytok.raw.len() == 4
                        && let Ok(y) = ytok.raw.parse::<i32>()
                        && (1970..=2200).contains(&y)
                    {
                        explicit_year = Some(y);
                        consumed_end = m_idx + 2;
                    }
                    if let Some(date) = resolve_month_day(anchor, month, day, explicit_year) {
                        return Some((consumed_end - idx, format_tag(date, None)));
                    }
                }
            }
        }
    }

    // 8. English "on? <month> <day> [year]" (e.g. "May 15", "on December 20, 2027")
    {
        let mut cursor = idx;
        if matches!(w0, "on") && adjacent(cursor, cursor + 1) {
            cursor += 1;
        }
        if let Some(mtok) = tokens.get(cursor)
            && let Some(month) = parse_month(&mtok.folded)
            && adjacent(cursor, cursor + 1)
            && let Some((day, day_len)) = parse_day_number(tokens, cursor + 1, input)
        {
            let mut consumed_end = cursor + 1 + day_len;
            let mut explicit_year = None;
            if let Some(ytok) = tokens.get(consumed_end)
                && !input[tokens[consumed_end - 1].end..ytok.start].contains('\n')
                && ytok.raw.len() == 4
                && let Ok(y) = ytok.raw.parse::<i32>()
                && (1970..=2200).contains(&y)
            {
                explicit_year = Some(y);
                consumed_end += 1;
            }
            if let Some(date) = resolve_month_day(anchor, month, day, explicit_year) {
                return Some((consumed_end - idx, format_tag(date, None)));
            }
        }
    }

    None
}

/// Replace spoken natural-language dates & recurrences with canonical `@{YYYY-MM-DD}` tags.
/// When `is_long_transcript` is true (> ~500 chars lecture), skips bare "dzisiaj"/"today" to avoid
/// false positives on lecture filler ("Dzisiaj omówimy..."), while still catching concrete dates,
/// "jutro", "w czwartek", "za 3 dni", and recurrences.
pub fn apply_date_tags(input: &str, anchor: NaiveDate, is_long_transcript: bool) -> String {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        return input.to_owned();
    }
    let allow_bare_today = !is_long_transcript;
    let mut out = String::with_capacity(input.len() + 32);
    let mut last_byte = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        if let Some((consumed, tag)) = match_at(&tokens, i, input, anchor, allow_bare_today) {
            let span_start = tokens[i].start;
            let span_end = tokens[i + consumed - 1].end;
            out.push_str(&input[last_byte..span_start]);
            out.push_str(&tag);
            last_byte = span_end;
            i += consumed;
        } else {
            i += 1;
        }
    }
    out.push_str(&input[last_byte..]);
    out
}

pub fn anchor_date(anchor_date: Option<&str>, anchor_ms: Option<u64>) -> NaiveDate {
    if let Some(s) = anchor_date
        && let Ok(d) = NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
    {
        return d;
    }
    let ms = anchor_ms.unwrap_or_else(crate::archive::now);
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn converts_polish_spoken_examples_accurately() {
        // Monday 2026-12-14
        let mon = d(2026, 12, 14);
        assert_eq!(
            apply_date_tags("jutro trzeba kupić masło", mon, false),
            "@{2026-12-15} trzeba kupić masło"
        );
        assert_eq!(
            apply_date_tags("w czwartek jechać z kotem gdzieś tam", mon, false),
            "@{2026-12-17} jechać z kotem gdzieś tam"
        );
        assert_eq!(
            apply_date_tags("pojutrze oddać książki do biblioteki", mon, false),
            "@{2026-12-16} oddać książki do biblioteki"
        );
        assert_eq!(
            apply_date_tags("spotkanie za trzy dni o piętnastej", mon, false),
            "spotkanie @{2026-12-17} o piętnastej"
        );
        assert_eq!(
            apply_date_tags("w przyszły czwartek kolokwium", mon, false),
            "@{2026-12-24} kolokwium"
        );
        assert_eq!(
            apply_date_tags("co tydzień w poniedziałek podlać kwiatki", mon, false),
            "@{2026-12-21|1w} podlać kwiatki"
        );
        assert_eq!(
            apply_date_tags("codziennie brać witaminę D", mon, false),
            "@{2026-12-14|1d} brać witaminę D"
        );
        assert_eq!(
            apply_date_tags("dwudziestego trzeciego marca egzamin", mon, false),
            "@{2027-03-23} egzamin"
        );
        assert_eq!(
            apply_date_tags("15 maja 2027 obrona pracy", mon, false),
            "@{2027-05-15} obrona pracy"
        );
    }

    #[test]
    fn converts_english_spoken_phrases_and_preserves_existing_tags() {
        let mon = d(2026, 12, 14);
        assert_eq!(
            apply_date_tags("tomorrow buy butter and on Friday call vet", mon, false),
            "@{2026-12-15} buy butter and @{2026-12-18} call vet"
        );
        assert_eq!(
            apply_date_tags("every 2 weeks water plants", mon, false),
            "@{2026-12-14|2w} water plants"
        );
        // Never double-tags existing canonical tags
        let already = "@{2026-12-15} kupić masło";
        assert_eq!(apply_date_tags(already, mon, false), already);
    }

    #[test]
    fn long_lecture_skips_bare_today_filler_but_keeps_concrete_deadlines() {
        let mon = d(2026, 12, 14);
        assert_eq!(
            apply_date_tags(
                "Dzisiaj omówimy algorytmy, a w czwartek jest kolokwium.",
                mon,
                true
            ),
            "Dzisiaj omówimy algorytmy, a @{2026-12-17} jest kolokwium."
        );
    }
}
