// Deterministic Polish natural-language time & time-range extractor for lines with date tags.
// Mirrors core/src/time_nlp.rs so mobile highlighting matches calendar indexing identically.

export type ClockTime = { hour: number; minute: number };
export type TimeSpec = { start: ClockTime; end?: ClockTime };
export type TimeMatch = { start: number; end: number; spec: TimeSpec };

type SpanRange = { start: number; end: number };
type Token = { start: number; end: number; raw: string; folded: string };
type DayPeriod = 'morning' | 'afternoon' | 'evening' | 'night';
type AtomStyle = 'bare' | 'cued' | 'semi';
type ParsedAtom = {
  time: ClockTime;
  consumed: number;
  hasColonMinutes: boolean;
  hasExplicitPeriod: boolean;
  isSpoken12hWord: boolean;
  isMidnight: boolean;
};

const pad2 = (n: number) => String(n).padStart(2, '0');
export const formatClockTime = (t: ClockTime) => `${pad2(t.hour)}:${pad2(t.minute)}`;
export const formatTimeSpec = (s: TimeSpec) =>
  s.end ? `${formatClockTime(s.start)}–${formatClockTime(s.end)}` : formatClockTime(s.start);

function makeClock(hour: number, minute: number, allow24: boolean): ClockTime | undefined {
  if (!Number.isInteger(hour) || !Number.isInteger(minute) || minute < 0 || minute > 59 || hour < 0) return;
  if (hour < 24 || (allow24 && hour === 24 && minute === 0)) return { hour, minute };
}

function foldToken(s: string): string {
  return s
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/ł/g, 'l');
}

const isWordChar = (ch: string) => /[\p{L}\p{N}]/u.test(ch);

function indexInExcluded(pos: number, excluded: SpanRange[]): number | undefined {
  for (const r of excluded) {
    if (pos >= r.start && pos < r.end) return r.end;
  }
}

function overlapsExcluded(start: number, end: number, excluded: SpanRange[]): boolean {
  return excluded.some(r => r.start < end && r.end > start);
}

function tokenize(input: string, excluded: SpanRange[]): Token[] {
  const tokens: Token[] = [];
  let i = 0;
  while (i < input.length) {
    const jump = indexInExcluded(i, excluded);
    if (jump !== undefined) {
      i = jump;
      continue;
    }
    if (input.startsWith('@{', i)) {
      const close = input.indexOf('}', i + 2);
      if (close !== -1 && close - (i + 2) <= 18) {
        i = close + 1;
        continue;
      }
    }
    if (isWordChar(input[i])) {
      const start = i;
      i++;
      while (i < input.length && indexInExcluded(i, excluded) === undefined && isWordChar(input[i])) {
        i++;
      }
      const raw = input.slice(start, i);
      tokens.push({ start, end: i, raw, folded: foldToken(raw) });
    } else {
      i++;
    }
  }
  return tokens;
}

function gapBetween(input: string, tokens: Token[], a: number, b: number, excluded: SpanRange[]): string | undefined {
  const ta = tokens[a];
  const tb = tokens[b];
  if (!ta || !tb || ta.end > tb.start || overlapsExcluded(ta.end, tb.start, excluded)) return;
  const slice = input.slice(ta.end, tb.start);
  if (slice.includes('@{') || slice.includes('\n') || slice.includes('\r')) return;
  return slice;
}

const isHSpace = (s?: string) => !!s && /^[^\S\r\n]+$/.test(s);
const isDotOrSpace = (s?: string) => !!s && /^[.\s]+$/.test(s) && !/[\r\n]/.test(s);
const isDashGap = (s?: string) => {
  if (s === undefined) return false;
  const trimmed = s.replace(/^[^\S\r\n]+|[^\S\r\n]+$/g, '');
  return trimmed === '-' || trimmed === '–' || trimmed === '—';
};

const isHourKeyword = (w: string) => w === 'godz' || w === 'godzina' || w === 'godzinie' || w === 'g';
const isHoursPluralKeyword = (w: string) => w === 'godzinach' || w === 'godz';

const POLISH_ORDINALS: Record<string, number> = {
  pierwsza: 1, pierwszej: 1,
  druga: 2, drugiej: 2,
  trzecia: 3, trzeciej: 3,
  czwarta: 4, czwartej: 4,
  piata: 5, piatej: 5,
  szosta: 6, szostej: 6,
  siodma: 7, siodmej: 7,
  osma: 8, osmej: 8,
  dziewiata: 9, dziewiatej: 9,
  dziesiata: 10, dziesiatej: 10,
  jedenasta: 11, jedenastej: 11,
  dwunasta: 12, dwunastej: 12,
  trzynasta: 13, trzynastej: 13,
  czternasta: 14, czternastej: 14,
  pietnasta: 15, pietnastej: 15,
  szesnasta: 16, szesnastej: 16,
  siedemnasta: 17, siedemnastej: 17,
  osiemnasta: 18, osiemnastej: 18,
  dziewietnasta: 19, dziewietnastej: 19,
  dwudziesta: 20, dwudziestej: 20,
};

const UNIT_MINUTES: Record<string, number> = {
  jeden: 1, jedna: 1, dwa: 2, dwie: 2, trzy: 3, cztery: 4,
  piec: 5, szesc: 6, siedem: 7, osiem: 8, dziewiec: 9,
};

const TENS_MINUTES: Record<string, number> = {
  dwadziescia: 20, trzydziesci: 30, czterdziesci: 40, piecdziesiat: 50,
};

const SINGLE_MINUTES: Record<string, number> = {
  piec: 5, dziesiec: 10, jedenascie: 11, dwanascie: 12, trzynascie: 13,
  czternascie: 14, pietnascie: 15, szesnascie: 16, siedemnascie: 17,
  osiemnascie: 18, dziewietnascie: 19,
};

const DISALLOWED_FOLLOWING = new Set([
  'styczen', 'stycznia', 'styczniu', 'luty', 'lutego', 'lutym', 'marzec', 'marca', 'marcu',
  'kwiecien', 'kwietnia', 'kwietniu', 'maj', 'maja', 'maju', 'czerwiec', 'czerwca', 'czerwcu',
  'lipiec', 'lipca', 'lipcu', 'sierpien', 'sierpnia', 'sierpniu', 'wrzesien', 'wrzesnia', 'wrzesniu',
  'pazdziernik', 'pazdziernika', 'pazdzierniku', 'listopad', 'listopada', 'listopadzie',
  'grudzien', 'grudnia', 'grudniu',
  'zl', 'zloty', 'zlote', 'zlotych', 'pln', 'eur', 'euro', 'usd', 'dolarow',
  'kg', 'dag', 'g', 'gram', 'gramow', 'mg', 'km', 'm', 'cm', 'mm', 'l', 'litr', 'litrow', 'ml',
  'szt', 'sztuk', 'sztuki', 'osob', 'osoby', 'osobe', 'lat', 'lata', 'rok', 'roku',
  'dni', 'dzien', 'dnia', 'tyg', 'tygodni', 'tygodnie', 'tydzien', 'mies', 'miesiecy', 'miesiace', 'miesiac',
  'min', 'minut', 'minuty', 'minute', 'sek', 'sekund', 'sekundy', 'sekunde',
  'godz', 'godzin', 'godziny', 'godzine', 'h', 'hr', 'hrs',
  'proc', 'procent', 'stopni', 'stopnie', 'st', 'str', 'stron', 'strony', 'strona',
  'pkt', 'punktow', 'punkty', 'razy', 'raz', 'klasy', 'klasa', 'klasie', 'miejsc', 'miejsca',
  'pietro', 'pietrze', 'pietra',
]);

const DISALLOWED_PRECEDING_BARE_RANGE = new Set([
  'str', 'strona', 'strony', 'stron', 'zad', 'zadanie', 'zadania', 'zadan',
  'pkt', 'punkt', 'punkty', 'rozdz', 'rozdzial', 'rozdzialy', 'art', 'nr', 'numer',
  'tel', 'telefon', 'ul', 'ulica', 'pokoj', 'pokoje', 'sala', 'sale', 'klasa', 'klasy',
  'grupa', 'wiek', 'cena', 'kwota', 'dnia', 'dni', 'wersja', 'v', 'odc', 'odcinek', 'odcinki',
  'tom', 'cz', 'czesc', 'czesci', 'r', 'rok', 'lata', 'poz', 'pozycja', 'tab', 'tabela',
  'rys', 'rysunek', 'slajd', 'slajdy',
]);

const DO_NON_TIME_NOUNS = new Set(['pokoju', 'sali', 'grupy', 'sklepu', 'domu', 'pracy', 'szkoly']);

function parseDayPeriod(tokens: Token[], idx: number, input: string, excluded: SpanRange[]): [DayPeriod, number] | undefined {
  const w0 = tokens[idx]?.folded;
  if (!w0) return;
  if (w0 === 'rano') return ['morning', 1];
  if (w0 === 'popoludniu') return ['afternoon', 1];
  if (w0 === 'wieczorem') return ['evening', 1];
  if (w0 === 'noca') return ['night', 1];
  if (isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const w1 = tokens[idx + 1]?.folded;
    if (w0 === 'nad' && w1 === 'ranem') return ['morning', 2];
    if (w0 === 'przed' && w1 === 'poludniem') return ['morning', 2];
    if (w0 === 'po' && w1 === 'poludniu') return ['afternoon', 2];
    if (w0 === 'w' && w1 === 'nocy') return ['night', 2];
  }
}

function applyDayPeriod(hour: number, period: DayPeriod): number {
  if (period === 'morning') return hour === 12 ? 0 : hour;
  if (period === 'afternoon' || period === 'evening') return hour >= 1 && hour <= 11 ? hour + 12 : hour;
  if (hour === 12) return 0;
  return hour >= 8 && hour <= 11 ? hour + 12 : hour;
}

function parsePolishOrdinalHour(tokens: Token[], idx: number, input: string, excluded: SpanRange[]): [number, number, boolean] | undefined {
  const w0 = tokens[idx]?.folded;
  if (!w0) return;
  if ((w0 === 'dwudziesta' || w0 === 'dwudziestej') && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const w1 = tokens[idx + 1]?.folded;
    if (w1 === 'pierwsza' || w1 === 'pierwszej') return [21, 2, false];
    if (w1 === 'druga' || w1 === 'drugiej') return [22, 2, false];
    if (w1 === 'trzecia' || w1 === 'trzeciej') return [23, 2, false];
  }
  if (w0 === 'polnoc' || w0 === 'polnocy' || w0 === 'polnoca') return [0, 1, true];
  if (w0 === 'poludnie' || w0 === 'poludnia' || w0 === 'poludniu') return [12, 1, false];
  const ord = POLISH_ORDINALS[w0];
  if (ord !== undefined) return [ord, 1, false];
}

function parseSpokenMinutes(tokens: Token[], idx: number, input: string, excluded: SpanRange[]): [number, number] | undefined {
  const w0 = tokens[idx]?.folded;
  if (!w0) return;
  if (w0 === 'zero' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const u = UNIT_MINUTES[tokens[idx + 1]?.folded ?? ''];
    if (u !== undefined) return [u, 2];
  }
  const tens = TENS_MINUTES[w0];
  if (tens !== undefined) {
    if (isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
      const u = UNIT_MINUTES[tokens[idx + 1]?.folded ?? ''];
      if (u !== undefined) return [tens + u, 2];
    }
    return [tens, 1];
  }
  const single = SINGLE_MINUTES[w0];
  if (single !== undefined) return [single, 1];
}

function parseAsciiInt(raw: string, maxLen: number): number | undefined {
  if (!raw || raw.length > maxLen || !/^\d+$/.test(raw)) return;
  return Number(raw);
}

function parseNumericHour(tokens: Token[], idx: number, input: string, excluded: SpanRange[], allow24: boolean): [number, number, boolean] | undefined {
  const tok = tokens[idx];
  if (!tok) return;
  const h = parseAsciiInt(tok.raw, 2);
  if (h !== undefined && (h < 24 || (allow24 && h === 24))) {
    if (gapBetween(input, tokens, idx, idx + 1, excluded) === '-') {
      const suf = tokens[idx + 1]?.folded;
      if (suf === 'tej' || suf === 'ej' || suf === 'ta' || suf === 'a') return [h, 2, true];
    }
    return [h, 1, false];
  }
  for (const suf of ['tej', 'ej']) {
    if (tok.folded.endsWith(suf)) {
      const num = parseAsciiInt(tok.folded.slice(0, -suf.length), 2);
      if (num !== undefined && (num < 24 || (allow24 && num === 24))) return [num, 1, true];
    }
  }
}

function hasBadLeadingBoundary(input: string, pos: number): boolean {
  if (pos <= 0) return false;
  const prev = input[pos - 1];
  return isWordChar(prev) || ':-–—/.@#_$€'.includes(prev);
}

function hasBadTrailingBoundary(input: string, pos: number): boolean {
  if (pos >= input.length) return false;
  const next = input[pos];
  if (isWordChar(next) || '/%°_@'.includes(next)) return true;
  const after = input[pos + 1] ?? '';
  if ((next === ':' || next === '.' || next === ',' || next === '-' || next === '–' || next === '—') && /^\d$/.test(after)) {
    return true;
  }
  return false;
}

function checkTrailingUnitGuard(tokens: Token[], endIdx: number, input: string, excluded: SpanRange[], hasColonMinutes: boolean): boolean {
  if (hasColonMinutes) return true;
  if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
    const next = tokens[endIdx]?.folded;
    if (next && DISALLOWED_FOLLOWING.has(next)) return false;
  }
  return true;
}

function skipOptionalHourWord(tokens: Token[], idx: number, input: string, excluded: SpanRange[]): number {
  const tok = tokens[idx];
  if (tok && isHourKeyword(tok.folded) && isDotOrSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    return idx + 1;
  }
  return idx;
}

function parseTimeAtom(tokens: Token[], idx: number, input: string, excluded: SpanRange[], style: AtomStyle, allow24: boolean): ParsedAtom | undefined {
  const t0 = tokens[idx];
  if (!t0) return;
  const w0 = t0.folded;

  // 1. "wpół do <hour>" / "w pół do <hour>" / "pół do <hour>"
  let doIdx = -1;
  if ((w0 === 'wpol' || w0 === 'pol') && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) && tokens[idx + 1]?.folded === 'do') {
    doIdx = idx + 1;
  } else if (
    w0 === 'w' &&
    isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) &&
    tokens[idx + 1]?.folded === 'pol' &&
    isHSpace(gapBetween(input, tokens, idx + 1, idx + 2, excluded)) &&
    tokens[idx + 2]?.folded === 'do'
  ) {
    doIdx = idx + 2;
  }
  if (doIdx !== -1 && isHSpace(gapBetween(input, tokens, doIdx, doIdx + 1, excluded))) {
    const hIdx = doIdx + 1;
    const ord = parsePolishOrdinalHour(tokens, hIdx, input, excluded);
    const num = ord ? undefined : parseNumericHour(tokens, hIdx, input, excluded, true);
    const parsed = ord ? [ord[0], ord[1], true] as const : num ? [num[0], num[1], false] as const : undefined;
    if (parsed) {
      let endIdx = hIdx + parsed[1];
      let adjH = parsed[0];
      let hasPeriod = false;
      if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      const time = makeClock(adjH === 0 ? 23 : adjH - 1, 30, false);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: true, hasExplicitPeriod: hasPeriod, isSpoken12hWord: parsed[2] && parsed[0] <= 12, isMidnight: false };
    }
  }

  // 2. "kwadrans po <hour>"
  if (w0 === 'kwadrans' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) && tokens[idx + 1]?.folded === 'po' && isHSpace(gapBetween(input, tokens, idx + 1, idx + 2, excluded))) {
    const hIdx = idx + 2;
    const ord = parsePolishOrdinalHour(tokens, hIdx, input, excluded);
    const num = ord ? undefined : parseNumericHour(tokens, hIdx, input, excluded, false);
    const parsed = ord ? [ord[0], ord[1], true] as const : num ? [num[0], num[1], false] as const : undefined;
    if (parsed) {
      let endIdx = hIdx + parsed[1];
      let adjH = parsed[0];
      let hasPeriod = false;
      if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      const time = makeClock(adjH, 15, false);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: true, hasExplicitPeriod: hasPeriod, isSpoken12hWord: parsed[2] && parsed[0] <= 12, isMidnight: false };
    }
  }

  // 3. "za kwadrans <hour>"
  if (w0 === 'za' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) && tokens[idx + 1]?.folded === 'kwadrans' && isHSpace(gapBetween(input, tokens, idx + 1, idx + 2, excluded))) {
    const hIdx = idx + 2;
    const ord = parsePolishOrdinalHour(tokens, hIdx, input, excluded);
    const num = ord ? undefined : parseNumericHour(tokens, hIdx, input, excluded, true);
    const parsed = ord ? [ord[0], ord[1], true] as const : num ? [num[0], num[1], false] as const : undefined;
    if (parsed) {
      let endIdx = hIdx + parsed[1];
      let adjH = parsed[0];
      let hasPeriod = false;
      if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      const time = makeClock(adjH === 0 ? 23 : adjH - 1, 45, false);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: true, hasExplicitPeriod: hasPeriod, isSpoken12hWord: parsed[2] && parsed[0] <= 12, isMidnight: false };
    }
  }

  // 4. Digital HH:MM
  const hColon = parseAsciiInt(t0.raw, 2);
  if (hColon !== undefined && gapBetween(input, tokens, idx, idx + 1, excluded) === ':') {
    const t1 = tokens[idx + 1];
    const m = t1?.raw.length === 2 ? parseAsciiInt(t1.raw, 2) : undefined;
    if (m !== undefined && makeClock(hColon, m, allow24)) {
      let endIdx = idx + 2;
      let adjH = hColon;
      let hasPeriod = false;
      if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      const time = makeClock(adjH, m, allow24);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: true, hasExplicitPeriod: hasPeriod, isSpoken12hWord: false, isMidnight: false };
    }
  }

  // 5. Digital HH.MM (when cued or semi-cued)
  if (style !== 'bare' && hColon !== undefined && gapBetween(input, tokens, idx, idx + 1, excluded) === '.') {
    const t1 = tokens[idx + 1];
    const m = t1?.raw.length === 2 ? parseAsciiInt(t1.raw, 2) : undefined;
    if (m !== undefined && makeClock(hColon, m, allow24) && !input.startsWith('.', t1.end)) {
      let endIdx = idx + 2;
      let adjH = hColon;
      let hasPeriod = false;
      if (isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      const time = makeClock(adjH, m, allow24);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: true, hasExplicitPeriod: hasPeriod, isSpoken12hWord: false, isMidnight: false };
    }
  }

  // 6. Polish spoken ordinal hour
  const ord = parsePolishOrdinalHour(tokens, idx, input, excluded);
  if (ord) {
    const [rawH, hLen, isMidnight] = ord;
    let endIdx = idx + hLen;
    let minute = 0;
    let hasMinutes = false;
    if (!isMidnight && isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
      const sm = parseSpokenMinutes(tokens, endIdx, input, excluded);
      if (sm) {
        const afterM = endIdx + sm[1];
        const followedByUnit = isHSpace(gapBetween(input, tokens, afterM - 1, afterM, excluded)) && DISALLOWED_FOLLOWING.has(tokens[afterM]?.folded ?? '');
        if (!followedByUnit) {
          minute = sm[0];
          endIdx += sm[1];
          hasMinutes = true;
        }
      }
    }
    let adjH = rawH;
    let hasPeriod = false;
    if (!isMidnight && isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
      const dp = parseDayPeriod(tokens, endIdx, input, excluded);
      if (dp) {
        adjH = applyDayPeriod(adjH, dp[0]);
        endIdx += dp[1];
        hasPeriod = true;
      }
    }
    if (style !== 'bare' || hasMinutes || hasPeriod) {
      const time = makeClock(isMidnight && allow24 ? 24 : adjH, minute, allow24);
      if (time) return { time, consumed: endIdx - idx, hasColonMinutes: hasMinutes, hasExplicitPeriod: hasPeriod, isSpoken12hWord: !isMidnight && rawH <= 12, isMidnight };
    }
  }

  // 7. Numeric hour
  if (style !== 'bare') {
    const num = parseNumericHour(tokens, idx, input, excluded, allow24);
    if (num) {
      const [rawH, hLen, hasOrdSuffix] = num;
      let endIdx = idx + hLen;
      let minute = 0;
      let hasMinutes = false;
      if (rawH < 24 && isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const sm = parseSpokenMinutes(tokens, endIdx, input, excluded);
        if (sm) {
          const afterM = endIdx + sm[1];
          const followedByUnit = isHSpace(gapBetween(input, tokens, afterM - 1, afterM, excluded)) && DISALLOWED_FOLLOWING.has(tokens[afterM]?.folded ?? '');
          if (!followedByUnit) {
            minute = sm[0];
            endIdx += sm[1];
            hasMinutes = true;
          }
        }
      }
      let adjH = rawH;
      let hasPeriod = false;
      if (rawH < 24 && isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded))) {
        const dp = parseDayPeriod(tokens, endIdx, input, excluded);
        if (dp) {
          adjH = applyDayPeriod(adjH, dp[0]);
          endIdx += dp[1];
          hasPeriod = true;
        }
      }
      if (style === 'cued' || hasOrdSuffix || hasMinutes || hasPeriod) {
        const time = makeClock(adjH, minute, allow24);
        if (time) return { time, consumed: endIdx - idx, hasColonMinutes: hasMinutes, hasExplicitPeriod: hasPeriod, isSpoken12hWord: false, isMidnight: false };
      }
    }
  }
}

function resolveRangeTimes(start: ParsedAtom, end: ParsedAtom): TimeSpec {
  let endTime = end.time;
  if (!end.hasExplicitPeriod && end.isSpoken12hWord && endTime.hour < 12 && start.time.hour < 12 && endTime.hour < start.time.hour) {
    const pm = makeClock(endTime.hour + 12, endTime.minute, false);
    if (pm) endTime = pm;
  }
  return { start: start.time, end: endTime };
}

function parseAtomOrDashRange(tokens: Token[], idx: number, input: string, excluded: SpanRange[], style: AtomStyle): [number, TimeSpec] | undefined {
  const a1Dash = parseTimeAtom(tokens, idx, input, excluded, 'cued', false);
  if (a1Dash) {
    const afterA1 = idx + a1Dash.consumed;
    if (isDashGap(gapBetween(input, tokens, afterA1 - 1, afterA1, excluded))) {
      const a2 = parseTimeAtom(tokens, afterA1, input, excluded, 'cued', true);
      if (a2) {
        const endIdx = afterA1 + a2.consumed;
        const endByte = tokens[endIdx - 1].end;
        const hasColon = a1Dash.hasColonMinutes || a2.hasColonMinutes;
        if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, hasColon)) {
          return [endIdx - idx, resolveRangeTimes(a1Dash, a2)];
        }
      }
    }
  }
  const a1 = parseTimeAtom(tokens, idx, input, excluded, style, false);
  if (!a1) return;
  const endIdx = idx + a1.consumed;
  const endByte = tokens[endIdx - 1].end;
  if (hasBadTrailingBoundary(input, endByte) || !checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1.hasColonMinutes)) return;
  return [a1.consumed, { start: a1.time }];
}

function matchTimeAt(tokens: Token[], idx: number, input: string, excluded: SpanRange[]): [number, TimeSpec] | undefined {
  const t0 = tokens[idx];
  if (!t0 || hasBadLeadingBoundary(input, t0.start)) return;
  const w0 = t0.folded;

  // "w godzinach ..." / "w godz. ..."
  if (w0 === 'w' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) && isHoursPluralKeyword(tokens[idx + 1]?.folded ?? '') && isDotOrSpace(gapBetween(input, tokens, idx + 1, idx + 2, excluded))) {
    const after = idx + 2;
    const res = tokens[after]?.folded === 'od'
      ? matchTimeAt(tokens, after, input, excluded)
      : parseAtomOrDashRange(tokens, after, input, excluded, 'cued');
    if (res) return [after - idx + res[0], res[1]];
  }

  // 1. "od [godz.] <T1> (do | - | – | —) [godz.] <T2>" or single "od <T1>"
  if (w0 === 'od' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const aIdx = skipOptionalHourWord(tokens, idx + 1, input, excluded);
    const a1 = parseTimeAtom(tokens, aIdx, input, excluded, 'cued', false);
    if (a1) {
      const afterA1 = aIdx + a1.consumed;
      if (isHSpace(gapBetween(input, tokens, afterA1 - 1, afterA1, excluded)) && tokens[afterA1]?.folded === 'do') {
        if (isHSpace(gapBetween(input, tokens, afterA1, afterA1 + 1, excluded))) {
          const bIdx = skipOptionalHourWord(tokens, afterA1 + 1, input, excluded);
          const a2 = parseTimeAtom(tokens, bIdx, input, excluded, 'cued', true);
          if (a2) {
            const endIdx = bIdx + a2.consumed;
            const endByte = tokens[endIdx - 1].end;
            if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1.hasColonMinutes || a2.hasColonMinutes)) {
              return [endIdx - idx, resolveRangeTimes(a1, a2)];
            }
          }
        }
        return;
      }
      if (isDashGap(gapBetween(input, tokens, afterA1 - 1, afterA1, excluded))) {
        const a2 = parseTimeAtom(tokens, afterA1, input, excluded, 'cued', true);
        if (a2) {
          const endIdx = afterA1 + a2.consumed;
          const endByte = tokens[endIdx - 1].end;
          if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1.hasColonMinutes || a2.hasColonMinutes)) {
            return [endIdx - idx, resolveRangeTimes(a1, a2)];
          }
        }
        return;
      }
      const endByte = tokens[afterA1 - 1].end;
      if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, afterA1, input, excluded, a1.hasColonMinutes)) {
        return [afterA1 - idx, { start: a1.time }];
      }
    }
  }

  // 2. "między / pomiędzy <T1> a <T2>"
  if ((w0 === 'miedzy' || w0 === 'pomiedzy') && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const aIdx = skipOptionalHourWord(tokens, idx + 1, input, excluded);
    const a1 = parseTimeAtom(tokens, aIdx, input, excluded, 'cued', false);
    if (a1) {
      const afterA1 = aIdx + a1.consumed;
      if (isHSpace(gapBetween(input, tokens, afterA1 - 1, afterA1, excluded)) && tokens[afterA1]?.folded === 'a' && isHSpace(gapBetween(input, tokens, afterA1, afterA1 + 1, excluded))) {
        const bIdx = skipOptionalHourWord(tokens, afterA1 + 1, input, excluded);
        const a2 = parseTimeAtom(tokens, bIdx, input, excluded, 'cued', true);
        if (a2) {
          const endIdx = bIdx + a2.consumed;
          const endByte = tokens[endIdx - 1].end;
          if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1.hasColonMinutes || a2.hasColonMinutes)) {
            return [endIdx - idx, resolveRangeTimes(a1, a2)];
          }
        }
      }
    }
  }

  // 3. "w południe"
  if (w0 === 'w' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded)) && (tokens[idx + 1]?.folded === 'poludnie' || tokens[idx + 1]?.folded === 'poludniu')) {
    if (!hasBadTrailingBoundary(input, tokens[idx + 1].end)) return [2, { start: { hour: 12, minute: 0 } }];
  }

  // 4. "o ...", "godz. ...", "godzina ...", "godzinie ...", "g. ..."
  if (w0 === 'o' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const aIdx = skipOptionalHourWord(tokens, idx + 1, input, excluded);
    const res = parseAtomOrDashRange(tokens, aIdx, input, excluded, 'cued');
    if (res) return [aIdx - idx + res[0], res[1]];
  }
  if (isHourKeyword(w0) && w0 !== 'g' && isDotOrSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const res = parseAtomOrDashRange(tokens, idx + 1, input, excluded, 'cued');
    if (res) return [1 + res[0], res[1]];
  }
  if (w0 === 'g') {
    const g = gapBetween(input, tokens, idx, idx + 1, excluded);
    if (g?.startsWith('.') && isDotOrSpace(g)) {
      const res = parseAtomOrDashRange(tokens, idx + 1, input, excluded, 'cued');
      if (res) return [1 + res[0], res[1]];
    }
  }

  // 5. "do [godz.] <T>"
  if (w0 === 'do' && isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))) {
    const aIdx = skipOptionalHourWord(tokens, idx + 1, input, excluded);
    const hasHourWord = aIdx > idx + 1;
    const a1 = parseTimeAtom(tokens, aIdx, input, excluded, 'cued', true);
    if (a1) {
      const endIdx = aIdx + a1.consumed;
      const endByte = tokens[endIdx - 1].end;
      const nextIsNonTime = isHSpace(gapBetween(input, tokens, endIdx - 1, endIdx, excluded)) && DO_NON_TIME_NOUNS.has(tokens[endIdx]?.folded ?? '');
      const bareSafe = a1.hasColonMinutes || a1.hasExplicitPeriod || a1.isSpoken12hWord || a1.isMidnight || hasHourWord || (a1.time.hour >= 6 && !nextIsNonTime);
      if (bareSafe && !hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1.hasColonMinutes)) {
        return [endIdx - idx, { start: a1.time }];
      }
    }
  }

  // 6. Semi-cued: "na", "ok.", "około", "po", "przed"
  const semiGapOk =
    (w0 === 'na' || w0 === 'okolo' || w0 === 'po' || w0 === 'przed')
      ? isHSpace(gapBetween(input, tokens, idx, idx + 1, excluded))
      : w0 === 'ok'
        ? (() => { const g = gapBetween(input, tokens, idx, idx + 1, excluded); return !!g && g.startsWith('.') && isDotOrSpace(g); })()
        : false;
  if (semiGapOk) {
    const aIdx = skipOptionalHourWord(tokens, idx + 1, input, excluded);
    const style: AtomStyle = aIdx > idx + 1 ? 'cued' : 'semi';
    const res = parseAtomOrDashRange(tokens, aIdx, input, excluded, style);
    if (res) return [aIdx - idx + res[0], res[1]];
  }

  // 7. Bare dash range: "16-18", "16:00-19:00", "8 - 16", "ósma-szesnasta"
  const a1Dash = parseTimeAtom(tokens, idx, input, excluded, 'cued', false);
  if (a1Dash) {
    const afterA1 = idx + a1Dash.consumed;
    if (isDashGap(gapBetween(input, tokens, afterA1 - 1, afterA1, excluded))) {
      const a2 = parseTimeAtom(tokens, afterA1, input, excluded, 'cued', true);
      if (a2) {
        const endIdx = afterA1 + a2.consumed;
        const endByte = tokens[endIdx - 1].end;
        const hasColon = a1Dash.hasColonMinutes || a2.hasColonMinutes;
        const prevBad = !hasColon && idx > 0 && isDotOrSpace(gapBetween(input, tokens, idx - 1, idx, excluded)) && DISALLOWED_PRECEDING_BARE_RANGE.has(tokens[idx - 1].folded);
        const distinctIfBare = hasColon || a1Dash.time.hour !== a2.time.hour || a1Dash.time.minute !== a2.time.minute;
        if (!prevBad && distinctIfBare && !hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, hasColon)) {
          return [endIdx - idx, resolveRangeTimes(a1Dash, a2)];
        }
      }
    }
  }

  // 8. Bare single time
  const a1Bare = parseTimeAtom(tokens, idx, input, excluded, 'bare', false);
  if (a1Bare) {
    const endIdx = idx + a1Bare.consumed;
    const endByte = tokens[endIdx - 1].end;
    if (!hasBadTrailingBoundary(input, endByte) && checkTrailingUnitGuard(tokens, endIdx, input, excluded, a1Bare.hasColonMinutes)) {
      return [a1Bare.consumed, { start: a1Bare.time }];
    }
  }
}

export function extractTimesSkipping(line: string, excluded: SpanRange[] = []): TimeMatch[] {
  const tokens = tokenize(line, excluded);
  if (!tokens.length) return [];
  const matches: TimeMatch[] = [];
  let i = 0;
  while (i < tokens.length) {
    const res = matchTimeAt(tokens, i, line, excluded);
    if (res) {
      matches.push({ start: tokens[i].start, end: tokens[i + res[0] - 1].end, spec: res[1] });
      i += res[0];
    } else {
      i++;
    }
  }
  return matches;
}

export function extractTimesForDateRanges(line: string, dateRanges: SpanRange[]): TimeMatch[] {
  if (!dateRanges.length) return [];
  return extractTimesSkipping(line, dateRanges);
}

/** Split a text span `[spanStart, spanEnd)` into sub-segments marking which ones overlap `timeMatches`. */
export function splitTextByTimeMatches(
  text: string,
  spanStart: number,
  timeMatches: (SpanRange & { backgroundColor?: string; underlineColor?: string })[],
): { text: string; highlighted: boolean; key: string; backgroundColor?: string; underlineColor?: string }[] {
  if (!timeMatches.length || !text.length) return [{ text, highlighted: false, key: `${spanStart}` }];
  const spanEnd = spanStart + text.length;
  const out: ReturnType<typeof splitTextByTimeMatches> = [];
  let cursor = spanStart;
  for (const m of timeMatches) {
    if (m.end <= spanStart || m.start >= spanEnd) continue;
    const lo = Math.max(m.start, cursor);
    const hi = Math.min(m.end, spanEnd);
    if (cursor < lo) {
      out.push({ text: text.slice(cursor - spanStart, lo - spanStart), highlighted: false, key: `${cursor}` });
    }
    if (lo < hi) {
      out.push({ text: text.slice(lo - spanStart, hi - spanStart), highlighted: true, key: `${lo}h`, backgroundColor: m.backgroundColor, underlineColor: m.underlineColor });
    }
    cursor = Math.max(cursor, hi);
  }
  if (cursor < spanEnd) {
    out.push({ text: text.slice(cursor - spanStart), highlighted: false, key: `${cursor}` });
  }
  return out;
}
