import { linkLabel } from './noteLinks';
import { formatDate, parseTag } from './dates';
import { parseInlineRuns } from './richText';
import type { AudioPolicy } from './model';

export type TranscriptSegment = {
  timeSecs: number | null;
  timeLabel: string | null;
  text: string;
};

export type TextMatch = { start: number; end: number };

export function formatDuration(secs: number): string {
  const total = Math.max(0, Math.floor(secs));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

export function formatTimestampTag(secs: number, useHours = false): string {
  const total = Math.max(0, Math.floor(secs));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (useHours || h > 0) {
    return `[${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}]`;
  }
  return `[${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}]`;
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

export function localYmd(ms?: number): string {
  const d = ms ? new Date(ms) : new Date();
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

export function foldText(input: string): string {
  return input
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/ł/g, 'l');
}

export function findTextMatches(source: string, query: string): TextMatch[] {
  const raw = query.trim();
  if (!raw || !source) return [];
  if (raw.startsWith('re:')) {
    const pattern = raw.slice(3);
    if (!pattern) return [];
    try {
      const rx = new RegExp(pattern, 'giu');
      const hits: TextMatch[] = [];
      let m: RegExpExecArray | null;
      while ((m = rx.exec(source)) !== null && hits.length < 512) {
        if (m[0].length === 0) {
          rx.lastIndex += 1;
          continue;
        }
        hits.push({ start: m.index, end: m.index + m[0].length });
      }
      return hits;
    } catch {
      return [];
    }
  }
  const needle = foldText(raw);
  if (!needle) return [];

  // Map folded indices back to exact UTF-16 offsets in source.
  let folded = '';
  const mapStart: number[] = [];
  const mapEnd: number[] = [];
  for (let i = 0; i < source.length; ) {
    const cp = source.codePointAt(i)!;
    const step = cp > 0xffff ? 2 : 1;
    const ch = source.slice(i, i + step);
    const f = foldText(ch);
    for (let k = 0; k < f.length; k++) {
      folded += f[k];
      mapStart.push(i);
      mapEnd.push(i + step);
    }
    i += step;
  }
  const hits: TextMatch[] = [];
  let pos = 0;
  while (pos < folded.length && hits.length < 512) {
    const idx = folded.indexOf(needle, pos);
    if (idx === -1) break;
    const endIdx = idx + needle.length - 1;
    hits.push({ start: mapStart[idx], end: mapEnd[endIdx] });
    pos = idx + needle.length;
  }
  return hits;
}

const TIMESTAMP_LINE = /^\[(\d{1,2}):(\d{2})(?::(\d{2}))?\]\s*(.*)$/;

export function transcriptParagraphs(transcript: string): string[] {
  return transcript.split('\n').map(raw => {
    const line = raw.trim();
    return TIMESTAMP_LINE.exec(line)?.[4] ?? line;
  }).filter(Boolean);
}

function splitLongParagraph(text: string, maxChars = 320): string[] {
  if (text.length <= maxChars) return [text];
  const sentences = text.match(/[^.!?]+[.!?]*/g) ?? [text];
  const out: string[] = [];
  let cur = '';
  for (const s of sentences) {
    const piece = s.trim();
    if (!piece) continue;
    if (cur && cur.length + piece.length + 1 > maxChars) {
      out.push(cur);
      cur = piece;
    } else {
      cur = cur ? `${cur} ${piece}` : piece;
    }
  }
  if (cur) out.push(cur);
  return out.length ? out : [text];
}

export function parseTranscriptSegments(transcript: string): TranscriptSegment[] {
  const trimmed = transcript.trim();
  if (!trimmed) return [];
  const rawSegments: TranscriptSegment[] = [];
  let hasTimestamps = false;
  for (const rawLine of trimmed.split('\n')) {
    const line = rawLine.trim();
    if (!line) continue;
    const m = TIMESTAMP_LINE.exec(line);
    if (m) {
      hasTimestamps = true;
      const secs = m[3] !== undefined
        ? Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3])
        : Number(m[1]) * 60 + Number(m[2]);
      const text = m[4].trim();
      if (text) {
        rawSegments.push({ timeSecs: secs, timeLabel: formatDuration(secs), text });
      }
    } else {
      rawSegments.push({ timeSecs: null, timeLabel: null, text: line });
    }
  }
  if (hasTimestamps) return rawSegments;
  const broken: TranscriptSegment[] = [];
  for (const seg of rawSegments) {
    for (const para of splitLongParagraph(seg.text)) {
      broken.push({ timeSecs: null, timeLabel: null, text: para });
    }
  }
  return broken;
}

export function renderPlainTranscriptSegment(text: string, language: 'pl' | 'en'): string {
  return parseInlineRuns(text)
    .map(run => {
      if ((run.type === 'text' || run.type === 'formula')) return run.text;
      if (run.type === 'link') return linkLabel(run.link);
      if (run.type === 'query') return [run.query.prefix, '…', run.query.suffix].filter(Boolean).join(' ');
      const rhythm = run.tag.rhythm ? ` ↻ ${run.tag.rhythm.every}${run.tag.rhythm.unit}` : '';
      return `${formatDate(run.tag.date, language)}${rhythm}`;
    })
    .join('');
}

export function wordCount(transcript: string): number {
  return parseTranscriptSegments(transcript).reduce(
    (sum, seg) => sum + seg.text.split(/\s+/).filter(Boolean).length,
    0,
  );
}

export function previewExcerpt(transcript: string, language: 'pl' | 'en', maxChars = 165): string {
  let joined = '';
  for (const seg of parseTranscriptSegments(transcript)) {
    const piece = renderPlainTranscriptSegment(seg.text, language);
    if (!piece) continue;
    joined = joined ? `${joined} ${piece}` : piece;
    if (joined.length >= maxChars) break;
  }
  if (joined.length > maxChars) return `${joined.slice(0, maxChars).trimEnd()}…`;
  return joined;
}

export function extractDateTagsFromTranscript(transcript: string): string[] {
  const matches = transcript.match(/@\{\d{4}-\d\d-\d\d(?:\|\d{1,3}[dwm])?\}/g) ?? [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of matches) {
    if (!seen.has(raw) && parseTag(raw)) {
      seen.add(raw);
      out.push(raw);
    }
  }
  return out;
}

export function effectiveCleanupDays(
  audioPolicy: AudioPolicy | undefined,
  globalDays: number | undefined,
  globalMinMb: number | undefined,
  audioBytes: number,
): number | null {
  switch (audioPolicy) {
    case 'keep':
      return null;
    case 'auto7':
      return 7;
    case 'auto14':
      return 14;
    case 'auto30':
      return 30;
    case 'auto90':
      return 90;
    default: {
      const days = globalDays ?? 0;
      if (days <= 0) return null;
      const minBytes = Math.max(0, globalMinMb ?? 5) * 1024 * 1024;
      if (minBytes > 0 && audioBytes < minBytes) return null;
      return days;
    }
  }
}

export function daysUntilCleanup(
  recordedAt: number | undefined,
  noteModified: number | undefined,
  cleanupDays: number,
  nowMs = Date.now(),
): number {
  const anchor = recordedAt ?? noteModified ?? nowMs;
  const elapsed = Math.floor(Math.max(0, nowMs - anchor) / 86_400_000);
  return Math.max(0, cleanupDays - elapsed);
}
