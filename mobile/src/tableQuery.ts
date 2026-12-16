import { Buffer } from 'buffer';
import { cellValue, columnKinds, hasOptions, maxCell, maxLabel, summaries, summaryValue, supportsSummary, validValue,
  type ColumnKind, type Summary, type Table } from './tableData';

export type Operator = 'is' | 'is_not' | 'contains' | 'from' | 'until' | 'between' | 'empty' | 'filled';
export type Filter = { column: string; kind: ColumnKind; op: Operator; value: string; end: string };
export type TableQuery = {
  table: string; summary: Summary; column: string; filters: Filter[];
  prefix: string; suffix: string; size: 'small' | 'normal' | 'large'; highlight: boolean;
};
export const querySizes = { small: 13, normal: 16, large: 23 };

export function operators(kind: ColumnKind): Operator[] {
  switch (kind) {
    case 'date': return ['between', 'from', 'until', 'is', 'empty', 'filled'];
    case 'number': case 'rating': return ['is', 'from', 'until', 'between', 'empty', 'filled'];
    case 'checkbox': return ['filled', 'empty'];
    case 'text': return ['contains', 'is', 'is_not', 'empty', 'filled'];
    default: return ['is', 'is_not', 'empty', 'filled'];
  }
}

export function queryMarkup(query: TableQuery) {
  const encoded = Buffer.from(JSON.stringify(query)).toString('base64').replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
  return '@?{' + encoded + '}';
}

export function parseQuery(text: string) {
  const match = /^@\?\{([a-zA-Z0-9_-]+)\}/.exec(text.slice(0, 65540));
  if (!match) return;
  try {
    const q: TableQuery = JSON.parse(Buffer.from(match[1], 'base64').toString('utf8'));
    if (typeof q.table === 'string' && typeof q.column === 'string' && summaries.includes(q.summary)
        && ['small', 'normal', 'large'].includes(q.size) && typeof q.highlight === 'boolean'
        && [q.prefix, q.suffix].every(v => typeof v === 'string' && Array.from(v).length <= maxLabel && !/\p{Cc}/u.test(v))
        && Array.isArray(q.filters) && q.filters.length <= 8 && q.filters.every(f => typeof f.column === 'string'
          && columnKinds.includes(f.kind) && operators(f.kind).includes(f.op)
          && [f.value, f.end].every(v => typeof v === 'string' && Array.from(v).length <= maxCell))) {
      return { query: q, length: match[0].length };
    }
  } catch { /* Leave unrecognized syntax as ordinary text. */ }
}

function compare(kind: ColumnKind, a: string, b: string) {
  if (!supportsSummary(kind)) return a === b ? 0 : a < b ? -1 : 1;
  const places = (s: string) => s.split('.')[1]?.length ?? 0;
  const scale = Math.max(places(a), places(b));
  const scaled = (s: string) => BigInt(s.replace('.', '') + '0'.repeat(scale - places(s)));
  return Math.sign(Number(scaled(a) - scaled(b)));
}

function matches(f: Filter, value: string) {
  if (f.op === 'empty') return !value;
  if (!value) return false;
  switch (f.op) {
    case 'filled': return true;
    case 'contains': return value.toLowerCase().includes(f.value.toLowerCase());
    case 'is': return compare(f.kind, value, f.value) === 0;
    case 'is_not': return value !== f.value;
    case 'from': return compare(f.kind, value, f.value) >= 0;
    case 'until': return compare(f.kind, value, f.value) <= 0;
    case 'between': return compare(f.kind, value, f.value) >= 0 && compare(f.kind, value, f.end) <= 0;
  }
}

export function queryResult(q: TableQuery, table: Table | undefined, lang: 'pl' | 'en') {
  if (!table || !q.filters.every(f => {
    const col = table.columns.find(c => c.id === f.column && c.kind === f.kind);
    const valid = (v: string) => !!v && validValue(f.kind, v) && (!hasOptions(f.kind) || col?.options?.includes(v));
    return col && operators(f.kind).includes(f.op) && (['empty', 'filled'].includes(f.op) || valid(f.value))
      && (f.op !== 'between' || valid(f.end) && compare(f.kind, f.value, f.end) <= 0);
  })) return;
  const rows = table.rows.filter(r => q.filters.every(f => matches(f, cellValue(r, f.column))));
  const column = table.columns.find(c => c.id === q.column && supportsSummary(c.kind));
  if (q.summary !== 'count' && !column) return;
  const value = q.summary === 'count' ? String(rows.length)
    : summaryValue({ ...column!, summary: q.summary }, rows) ?? (q.summary === 'sum' ? '0' : '—');
  const label = [q.prefix.trim(), lang === 'pl' ? value.replace('.', ',') : value, q.suffix.trim()].filter(Boolean).join(' ');
  return { label, count: rows.length };
}
