export type Unit = 'd' | 'w' | 'm';
export type Rhythm = { every: number; unit: Unit };
export type Tag = { date: string; rhythm?: Rhythm };

const pad = (n: number) => String(n).padStart(2, '0');
export function today(now = new Date()) {
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

// Use UTC only as a civil-day counter. Midnight in the device zone can move or vanish.
const day = (iso: string) => new Date(`${iso}T00:00:00Z`);
const iso = (d: Date) => d.toISOString().slice(0, 10);

export function formatDate(date: string, lang: 'pl' | 'en', options: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'short' }) {
  return day(date).toLocaleDateString(lang === 'pl' ? 'pl-PL' : 'en-GB', { ...options, timeZone: 'UTC' });
}

export function advance(date: string, { every, unit }: Rhythm, n = 1) {
  const d = day(date);
  if (unit === 'm') {
    const wanted = d.getUTCDate();
    d.setUTCMonth(d.getUTCMonth() + every * n + 1, 0);
    d.setUTCDate(Math.min(d.getUTCDate(), wanted));
  } else {
    d.setUTCDate(d.getUTCDate() + every * n * (unit === 'w' ? 7 : 1));
  }
  return iso(d);
}

export function nextDates(date: string, rhythm: Rhythm, from: string) {
  const a = day(date), b = day(from);
  const distance = rhythm.unit === 'm'
    ? 12 * (b.getUTCFullYear() - a.getUTCFullYear()) + b.getUTCMonth() - a.getUTCMonth()
    : (b.getTime() - a.getTime()) / 86400000 / (rhythm.unit === 'w' ? 7 : 1);
  let step = Math.max(1, Math.floor(distance / rhythm.every));
  if (advance(date, rhythm, step) < from) step++;
  // Never use the clamped February date as the base for March.
  return [0, 1, 2].map(i => advance(date, rhythm, step + i)).filter(d => !d.startsWith('+'));
}

export function monthDays(month: string) {
  const start = day(`${month}-01`);
  const gap = (start.getUTCDay() + 6) % 7;
  start.setUTCMonth(start.getUTCMonth() + 1, 0);
  return Array.from({ length: Math.ceil((gap + start.getUTCDate()) / 7) * 7 }, (_, i) =>
    i < gap || i >= gap + start.getUTCDate() ? '' : `${month}-${pad(i - gap + 1)}`);
}

export function parseTag(text: string): Tag | undefined {
  const m = /^@\{(\d{4}-\d{2}-\d{2})(?:\|([1-9]\d{0,2})([dwm]))?\}$/.exec(text);
  if (!m || m[1].startsWith('0000') || !Number.isFinite(+day(m[1])) || iso(day(m[1])) !== m[1] || +m[2] > 365) return;
  return { date: m[1], rhythm: m[2] ? { every: +m[2], unit: m[3] as Unit } : undefined };
}

export function tagText({ date, rhythm }: Tag) {
  return `@{${date}${rhythm ? `|${rhythm.every}${rhythm.unit}` : ''}}`;
}
