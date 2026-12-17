import { formulaMarkup, parseFormula } from './formulaMarkup';
import { parseQuery, queryMarkup, queryResult, type TableQuery } from './tableQuery';
import type { TableSource } from './formData';
import { linkMarkup, linkPill, parseNoteLink, webLink, type NoteLink } from './noteLinks';
import { socialPreviewSource } from './socialPreviews';
import { maskVariableSyntax } from './variables';
import { formatDate, parseTag, tagText, type Tag } from './dates';

export type Range = { start: number; end: number };
const mediaLinePattern = /^!\{([a-zA-Z0-9_-]+)\}$/;

export type Mark = 'bold' | 'italic' | 'strike';
export type Marks = {
  bold?: boolean;
  italic?: boolean;
  strike?: boolean;
};

export type InlineRun =
  | { type: 'text'; text: string; marks: Marks }
  | { type: 'query'; query: TableQuery; display?: string }
  | { type: 'formula'; text: string }
  | { type: 'date'; tag: Tag }
  | { type: 'link'; link: NoteLink };

export type TextBlockKind = 'paragraph' | 'heading' | 'bullet' | 'task';

export type TextBlock = {
  id: string;
  type: 'text';
  kind: TextBlockKind;
  checked?: boolean;
  level?: number;
  disclosure?: boolean;
  depth?: number;
  runs: InlineRun[];
};

export type MediaDocBlock = {
  id: string;
  type: 'media';
  mediaId: string;
  depth?: number;
};

export type RichBlock = TextBlock | MediaDocBlock;

export type VisibleSpan = {
  start: number;
  end: number;
  type: 'text' | 'date' | 'link' | 'query' | 'formula';
  query?: TableQuery;
  text: string;
  marks?: Marks;
  tag?: Tag;
  link?: NoteLink;
  runIndex: number;
};

let nextBlockSeq = 1;
export function newBlockId(): string {
  return `b${nextBlockSeq++}`;
}

export function cleanMarks(m?: Marks): Marks {
  const out: Marks = {};
  if (m?.bold) out.bold = true;
  if (m?.italic) out.italic = true;
  if (m?.strike) out.strike = true;
  return out;
}

export function marksEqual(a?: Marks, b?: Marks): boolean {
  return !!a?.bold === !!b?.bold && !!a?.italic === !!b?.italic && !!a?.strike === !!b?.strike;
}

export function normalizeRuns(runs: InlineRun[]): InlineRun[] {
  const out: InlineRun[] = [];
  for (const run of runs) {
    if (run.type !== 'text') {
      out.push(run);
      continue;
    }
    if (!run.text) continue;
    const marks = cleanMarks(run.marks);
    const prev = out[out.length - 1];
    if (prev && prev.type === 'text' && marksEqual(prev.marks, marks)) {
      prev.text += run.text;
    } else {
      out.push({ type: 'text', text: run.text, marks });
    }
  }
  return out;
}

function countStars(s: string, at: number): number {
  let n = 0;
  while (at + n < s.length && s[at + n] === '*') n++;
  return n;
}

function findClosingDoubleStar(s: string, from: number): number {
  let i = from;
  let innerItalic = false;
  while (i < s.length) {
    if (s[i] === '*') {
      const count = countStars(s, i);
      if (count >= 3) {
        if (innerItalic) {
          // One '*' closes inner italic, next two '**' close bold.
          return i + 1;
        }
        return i;
      }
      if (count === 2) {
        if (i > from) return i;
        i += 2;
        continue;
      }
      // Single '*'
      const surroundedBySpaces =
        (i > from && s[i - 1] === ' ') && (i + 1 < s.length && s[i + 1] === ' ');
      if (!surroundedBySpaces) innerItalic = !innerItalic;
      i += 1;
      continue;
    }
    i += 1;
  }
  return -1;
}

function findClosingSingleStar(s: string, from: number): number {
  let i = from;
  let innerBold = false;
  while (i < s.length) {
    if (s[i] === '*') {
      const count = countStars(s, i);
      if (count >= 3) {
        if (innerBold) {
          // Two '**' close inner bold, third '*' closes italic.
          return i + 2;
        }
        return i;
      }
      if (count === 2) {
        innerBold = !innerBold;
        i += 2;
        continue;
      }
      // Single '*'
      if (i > from) {
        const precededBySpace = s[i - 1] === ' ';
        const followedBySpace = i + 1 < s.length && s[i + 1] === ' ';
        if (!(precededBySpace && followedBySpace)) return i;
      }
      i += 1;
      continue;
    }
    i += 1;
  }
  return -1;
}

function findClosingTripleStar(s: string, from: number): number {
  let i = from;
  while (i < s.length) {
    if (s[i] === '*') {
      const count = countStars(s, i);
      if (count >= 3 && i > from) return i;
      i += count;
      continue;
    }
    i += 1;
  }
  return -1;
}

function parseInlineInner(input: string, active: Marks): InlineRun[] {
  const out: InlineRun[] = [];
  let buf = '';
  const flush = () => {
    if (buf) {
      out.push({ type: 'text', text: buf, marks: cleanMarks(active) });
      buf = '';
    }
  };
  const syntax = maskVariableSyntax(input);
  let i = 0;
  while (i < input.length) {
    if (syntax.startsWith('@![', i)) {
      const parsed = parseFormula(input.slice(i));
      if (parsed) {
        flush();
        out.push({ type: 'formula', text: parsed.text });
        i += parsed.length;
        continue;
      }
    }
    if (syntax.startsWith('@?{', i)) {
      const parsed = parseQuery(input.slice(i));
      if (parsed) {
        flush();
        out.push({ type: 'query', query: parsed.query });
        i += parsed.length;
        continue;
      }
    }
    if (syntax[i] === '@' && (syntax[i + 1] === '<' || syntax[i + 1] === '^')) {
      const parsed = parseNoteLink(input.slice(i));
      if (parsed) {
        flush();
        out.push({ type: 'link', link: parsed.link });
        i += parsed.length;
        continue;
      }
    }
    if (syntax[i] === '@' && syntax[i + 1] === '{') {
      const close = input.indexOf('}', i + 2);
      if (close !== -1 && close - i <= 20) {
        const tag = parseTag(input.slice(i, close + 1));
        if (tag) {
          flush();
          out.push({ type: 'date', tag });
          i = close + 1;
          continue;
        }
      }
    }
    if (!active.strike && syntax[i] === '~' && syntax[i + 1] === '~') {
      const end = syntax.indexOf('~~', i + 2);
      if (end > i + 2) {
        flush();
        out.push(...parseInlineInner(input.slice(i + 2, end), { ...active, strike: true }));
        i = end + 2;
        continue;
      }
    }
    if (syntax[i] === '*') {
      const stars = countStars(syntax, i);
      if (stars >= 3 && !active.bold && !active.italic) {
        const end = findClosingTripleStar(syntax, i + 3);
        if (end > i + 3) {
          flush();
          out.push(...parseInlineInner(input.slice(i + 3, end), { ...active, bold: true, italic: true }));
          i = end + 3;
          continue;
        }
      }
      if (stars >= 2 && !active.bold) {
        const end = findClosingDoubleStar(syntax, i + 2);
        if (end > i + 2) {
          flush();
          out.push(...parseInlineInner(input.slice(i + 2, end), { ...active, bold: true }));
          i = end + 2;
          continue;
        }
      }
      if (!active.italic && (stars === 1 || (stars >= 3 && active.bold))) {
        const precededBySpace = i > 0 && syntax[i - 1] === ' ';
        const followedBySpace = i + 1 < input.length && syntax[i + 1] === ' ';
        if (!(precededBySpace && followedBySpace)) {
          const end = findClosingSingleStar(syntax, i + 1);
          if (end > i + 1) {
            flush();
            out.push(...parseInlineInner(input.slice(i + 1, end), { ...active, italic: true }));
            i = end + 1;
            continue;
          }
        }
      }
    }
    buf += input[i];
    i += 1;
  }
  flush();
  return normalizeRuns(out);
}

export function parseInlineRuns(line: string): InlineRun[] {
  return parseInlineInner(line, {});
}

const MARK_ORDER: Mark[] = ['strike', 'bold', 'italic'];
const MARK_DELIM: Record<Mark, string> = { strike: '~~', bold: '**', italic: '*' };

export function serializeInlineRuns(runs: InlineRun[]): string {
  const normalized = normalizeRuns(runs);
  let out = '';
  const open: Mark[] = [];

  const closeUntil = (keep: Set<Mark>) => {
    while (open.length > 0 && !keep.has(open[open.length - 1])) {
      const m = open.pop()!;
      out += MARK_DELIM[m];
    }
    // If a mark deeper in the stack must close, pop back to it cleanly.
    const idx = open.findIndex(m => !keep.has(m));
    if (idx !== -1) {
      while (open.length > idx) {
        const m = open.pop()!;
        out += MARK_DELIM[m];
      }
    }
  };

  for (const run of normalized) {
    if (run.type !== 'text') {
      closeUntil(new Set());
      if (run.type === 'formula') out += formulaMarkup(run.text);
      else out += run.type === 'query' ? queryMarkup(run.query) : run.type === 'date' ? tagText(run.tag) : linkMarkup(run.link);
      continue;
    }
    const desired = new Set<Mark>();
    for (const m of MARK_ORDER) {
      if (run.marks[m]) desired.add(m);
    }
    closeUntil(desired);
    for (const m of MARK_ORDER) {
      if (desired.has(m) && !open.includes(m)) {
        open.push(m);
        out += MARK_DELIM[m];
      }
    }
    out += run.text;
  }
  closeUntil(new Set());
  return out;
}

const headingAnyPattern = /^#{1,3} /;
const taskLinePattern = /^- \[([ xX])\](?: |$)/;

function standaloneSocialLink(line: string): InlineRun[] | undefined {
  const link = webLink(line);
  if (!link || !socialPreviewSource(link)) return;
  const left = line.slice(0, line.length - line.trimStart().length);
  const right = line.slice(left.length + link.url.length);
  const runs: InlineRun[] = [];
  if (left) runs.push({ type: 'text', text: left, marks: {} });
  runs.push({ type: 'link', link });
  if (right) runs.push({ type: 'text', text: right, marks: {} });
  return runs;
}

function parseNoteLineRuns(line: string): InlineRun[] {
  return standaloneSocialLink(line) ?? parseInlineRuns(line);
}

function blockPrefix(line: string): { kind: TextBlockKind; length: number; level?: number; checked?: boolean; disclosure?: boolean } {
  const task = taskLinePattern.exec(line);
  if (task) return { kind: 'task', length: task[0].length, checked: task[1] !== ' ' };
  const heading = headingAnyPattern.exec(line);
  if (heading) {
    const prefix = heading[0].length;
    const disclosure = line.startsWith('[>] ', prefix);
    return { kind: 'heading', length: prefix + (disclosure ? 4 : 0), level: prefix - 1, disclosure: disclosure || undefined };
  }
  if (line.startsWith('- [>] ')) return { kind: 'bullet', length: 6, disclosure: true };
  if (line.startsWith('- ')) return { kind: 'bullet', length: 2 };
  return { kind: 'paragraph', length: 0 };
}

export function parseBlockLine(line: string, id = newBlockId()): RichBlock {
  const body = line.replace(/^\t+/, '');
  const depth = line.length - body.length || undefined;
  const mediaMatch = mediaLinePattern.exec(body);
  if (mediaMatch) return { id, type: 'media', mediaId: mediaMatch[1], depth };
  const { length, ...style } = blockPrefix(body);
  return { id, type: 'text', ...style, depth, runs: parseNoteLineRuns(body.slice(length)) };
}

export function serializeBlock(block: RichBlock): string {
  const indent = '\t'.repeat(block.depth ?? 0);
  if (block.type === 'media') return `${indent}!{${block.mediaId}}`;
  const prefix =
    block.kind === 'heading' ? '#'.repeat(block.level ?? 2) + ' '
      : block.kind === 'bullet' ? '- '
      : block.kind === 'task' ? (block.checked ? '- [x] ' : '- [ ] ')
      : '';
  return indent + prefix + (block.disclosure ? '[>] ' : '') + serializeInlineRuns(block.runs);
}

export function headingLevel(block: RichBlock): number | undefined {
  return block.type === 'text' && block.kind === 'heading' ? block.level ?? 2 : undefined;
}

// A toggle owns the following run of blocks indented deeper than it.
export function toggleParents(blocks: RichBlock[]): Array<number | undefined> {
  const stack: { index: number; depth: number }[] = [];
  return blocks.map((block, index) => {
    const depth = block.depth ?? 0;
    while (stack.length > 0 && stack[stack.length - 1].depth >= depth) stack.pop();
    const parent = stack.length ? stack[stack.length - 1].index : undefined;
    if (block.type === 'text' && block.disclosure) stack.push({ index, depth });
    return parent;
  });
}

// A child points to the outermost closed block that hides it.
export function hiddenBlocks(blocks: RichBlock[], closed: ReadonlySet<string>) {
  const parents = toggleParents(blocks);
  return parents.map(start => {
    let owner = start;
    let outermost: string | undefined;
    while (owner !== undefined) {
      const parent = blocks[owner];
      if (parent?.type === 'text' && parent.disclosure && closed.has(parent.id)) outermost = parent.id;
      owner = parents[owner];
    }
    return outermost;
  });
}

function headingSectionEnd(blocks: RichBlock[], index: number): number {
  const parent = blocks[index];
  const depth = parent?.depth ?? 0;
  const level = parent ? headingLevel(parent) : undefined;
  if (level === undefined) return index + 1;
  let end = index + 1;
  while (end < blocks.length) {
    const block = blocks[end];
    const blockDepth = block.depth ?? 0;
    if (blockDepth > depth) {
      end += 1;
      continue;
    }
    const next = headingLevel(block);
    if (blockDepth < depth || (next !== undefined && next <= level)) break;
    end += 1;
  }
  return end;
}

function indentedChildEnd(blocks: RichBlock[], index: number): number {
  const depth = blocks[index]?.depth ?? 0;
  let end = index + 1;
  while (end < blocks.length && (blocks[end].depth ?? 0) > depth) end += 1;
  return end;
}

function withDepth(block: RichBlock, depth: number): RichBlock {
  const next = depth > 0 ? depth : undefined;
  return block.depth === next ? block : { ...block, depth: next };
}

export function revealBlock(blocks: RichBlock[], closed: ReadonlySet<string>, index: number): ReadonlySet<string> {
  if (!closed.size) return closed;
  let next: Set<string> | undefined;
  for (let parent = hiddenBlocks(blocks, closed)[index]; parent; parent = hiddenBlocks(blocks, next!)[index]) {
    next ??= new Set(closed);
    next.delete(parent);
  }
  return next ?? closed;
}

export function parseDocument(body: string, reuse?: RichBlock[]): RichBlock[] {
  const rawLines = body.split('\n');
  const prevLines = reuse?.map(serializeBlock);
  return rawLines.map((line, i) => {
    if (reuse && prevLines && prevLines[i] === line) {
      return reuse[i];
    }
    const existingId = reuse?.[i]?.id;
    return parseBlockLine(line, existingId ?? newBlockId());
  });
}

export function serializeDocument(blocks: RichBlock[]): string {
  return blocks.map(serializeBlock).join('\n');
}

export function formatDatePill(tag: Tag, language: 'pl' | 'en'): string {
  const label = formatDate(tag.date, language, { day: 'numeric', month: 'short', year: 'numeric' });
  const rhythm = tag.rhythm ? ` ↻ ${tag.rhythm.every}${tag.rhythm.unit}` : '';
  return `\u00A0${label}${rhythm}\u00A0`;
}

// The native text input and its selection must use the same visible result.
// Only the query itself is serialized, so refreshing a result never dirties a note.
export function resolveQueries(block: RichBlock, sources: TableSource[], language: 'pl' | 'en'): RichBlock {
  if (block.type !== 'text' || !block.runs.some(run => run.type === 'query')) return block;
  let changed = false;
  const runs = block.runs.map(run => {
    if (run.type !== 'query') return run;
    const source = sources.find(s => s.media.id === run.query.table);
    const display = queryResult(run.query, source?.table, language)?.label ?? (language === 'pl' ? 'Brak danych' : 'Unavailable');
    if (run.display === display) return run;
    changed = true;
    return { ...run, display };
  });
  return changed ? { ...block, runs } : block;
}

export function projectBlock(runs: InlineRun[], language: 'pl' | 'en'): {
  text: string;
  spans: VisibleSpan[];
} {
  let text = '';
  const spans: VisibleSpan[] = [];
  for (let i = 0; i < runs.length; i++) {
    const run = runs[i];
    const start = text.length;
    if (run.type === 'date') {
      const pill = formatDatePill(run.tag, language);
      text += pill;
      spans.push({ start, end: text.length, type: 'date', text: pill, tag: run.tag, runIndex: i });
    } else if (run.type === 'query') {
      const pill = run.display ?? '▦';
      text += pill;
      spans.push({ start, end: text.length, type: 'query', text: pill, query: run.query, runIndex: i });
    } else if (run.type === 'link') {
      const pill = linkPill(run.link);
      text += pill;
      spans.push({ start, end: text.length, type: 'link', text: pill, link: run.link, runIndex: i });
    } else if (run.text) {
      text += run.text;
      spans.push({ start, end: text.length, type: run.type, text: run.text, marks: run.type === 'text' ? run.marks : undefined, runIndex: i });
    }
  }
  return { text, spans };
}

export function withoutLinkLabels(projection: ReturnType<typeof projectBlock>) {
  return projection.spans.map(span => span.type === 'link' || span.type === 'query' || span.type === 'formula' ? ' '.repeat(span.text.length) : span.text).join('');
}

export function marksAtSelection(
  runs: InlineRun[],
  selection: Range,
  language: 'pl' | 'en',
  pending?: Marks,
): Marks {
  if (selection.start === selection.end) {
    if (pending) return cleanMarks(pending);
    const { spans } = projectBlock(runs, language);
    if (!spans.length) return {};
    // Inherit from character immediately to the left (or right if at 0).
    const pos = selection.start;
    if (pos > 0) {
      const left = spans.find(s => s.start < pos && pos <= s.end);
      if (left?.type === 'text') return cleanMarks(left.marks);
    } else {
      const right = spans.find(s => s.start === 0 && s.end > 0);
      if (right?.type === 'text') return cleanMarks(right.marks);
    }
    return {};
  }
  const { spans } = projectBlock(runs, language);
  let hasText = false;
  let bold = true;
  let italic = true;
  let strike = true;
  for (const s of spans) {
    if (s.type !== 'text') continue;
    const lo = Math.max(s.start, selection.start);
    const hi = Math.min(s.end, selection.end);
    if (lo < hi) {
      hasText = true;
      if (!s.marks?.bold) bold = false;
      if (!s.marks?.italic) italic = false;
      if (!s.marks?.strike) strike = false;
    }
  }
  if (!hasText) return {};
  return cleanMarks({ bold, italic, strike });
}

export function dateAtSelection(
  runs: InlineRun[],
  selection: Range,
  language: 'pl' | 'en',
): VisibleSpan | undefined {
  const { spans } = projectBlock(runs, language);
  return spans.find(
    s =>
      s.type === 'date' &&
      ((selection.start >= s.start && selection.end <= s.end) ||
        (selection.start < s.end && selection.end > s.start)),
  );
}

export function computeDiff(
  prev: string,
  next: string,
  selectionHint?: Range,
): { start: number; oldEnd: number; inserted: string } {
  if (prev === next) {
    const pos = selectionHint ? Math.min(selectionHint.start, prev.length) : prev.length;
    return { start: pos, oldEnd: pos, inserted: '' };
  }
  const minLen = Math.min(prev.length, next.length);
  let maxPrefix = minLen;
  if (selectionHint) {
    const hintStart = Math.max(0, Math.min(selectionHint.start, prev.length));
    if (next.length >= prev.length) {
      maxPrefix = Math.min(minLen, hintStart);
    } else {
      maxPrefix = Math.min(minLen, hintStart);
    }
  }
  let prefix = 0;
  while (prefix < maxPrefix && prev[prefix] === next[prefix]) {
    prefix++;
  }
  // If hint was stale and prev/next differ before hint, expand prefix naturally.
  while (prefix < minLen && prev[prefix] === next[prefix]) {
    // Only stop at hint if the remaining suffix after hint also matches!
    if (selectionHint && prefix === maxPrefix) {
      const remPrev = prev.length - prefix;
      const remNext = next.length - prefix;
      const delta = remNext - remPrev;
      if (delta >= 0) {
        if (prev.slice(prefix) === next.slice(prefix + delta)) break;
      } else {
        if (prev.slice(prefix - delta) === next.slice(prefix)) break;
      }
    }
    prefix++;
  }
  let suffix = 0;
  const maxSuffix = minLen - prefix;
  while (
    suffix < maxSuffix &&
    prev[prev.length - 1 - suffix] === next[next.length - 1 - suffix]
  ) {
    suffix++;
  }
  return {
    start: prefix,
    oldEnd: prev.length - suffix,
    inserted: next.slice(prefix, next.length - suffix),
  };
}

function tryInlineShortcut(
  runs: InlineRun[],
  caretOffset: number,
  language: 'pl' | 'en',
): { runs: InlineRun[]; caretOffset: number; matched: boolean } {
  const projection = projectBlock(runs, language);
  const { spans } = projection;
  const activeSpan = spans.find(s => s.type === 'text' && s.start < caretOffset && caretOffset <= s.end);
  if (!activeSpan || activeSpan.type !== 'text') {
    return { runs, caretOffset, matched: false };
  }
  const localPos = caretOffset - activeSpan.start;
  const before = activeSpan.text.slice(0, localPos);
  const after = activeSpan.text.slice(localPos);

  const patterns: { re: RegExp; mark: Mark }[] = [
    { re: /\*\*([^*\n]+)\*\*$/, mark: 'bold' },
    { re: /~~([^~\n]+)~~$/, mark: 'strike' },
    { re: /(?:^|[^*])\*([^*\s](?:[^*\n]*[^*\s])?)\*$/, mark: 'italic' },
  ];

  for (const { re, mark } of patterns) {
    const m = re.exec(before);
    if (!m) continue;
    const inner = m[1];
    const delim = MARK_DELIM[mark];
    const fullLen = inner.length + delim.length * 2;
    const matchStart = before.length - fullLen;
    if (matchStart < 0) continue;
    const syntax = maskVariableSyntax(withoutLinkLabels(projection));
    const opening = activeSpan.start + matchStart;
    if (syntax[opening] !== delim[0] || syntax[caretOffset - 1] !== delim[0]) continue;
    const leftText = before.slice(0, matchStart);
    const nextRuns: InlineRun[] = [];
    for (let i = 0; i < runs.length; i++) {
      if (i !== activeSpan.runIndex) {
        nextRuns.push(runs[i]);
        continue;
      }
      const baseMarks = cleanMarks(activeSpan.marks);
      if (leftText) nextRuns.push({ type: 'text', text: leftText, marks: baseMarks });
      nextRuns.push({ type: 'text', text: inner, marks: { ...baseMarks, [mark]: true } });
      if (after) nextRuns.push({ type: 'text', text: after, marks: baseMarks });
    }
    const newCaret = activeSpan.start + leftText.length + inner.length;
    return { runs: normalizeRuns(nextRuns), caretOffset: newCaret, matched: true };
  }
  return { runs, caretOffset, matched: false };
}

function tryBlockPrefixShortcut(
  block: TextBlock,
  caretOffset: number,
  language: 'pl' | 'en',
): { block: TextBlock; caretOffset: number; matched: boolean } {
  if (block.kind !== 'paragraph') return { block, caretOffset, matched: false };
  const first = block.runs[0];
  if (!first || first.type !== 'text') return { block, caretOffset, matched: false };

  const checks: { re: RegExp; kind: TextBlockKind; checked?: boolean; disclosure?: boolean }[] = [
    { re: /^> /, kind: 'bullet', disclosure: true },
    { re: /^#{1,3} /, kind: 'heading' },
    { re: /^(?:- \[\s?\] |\[\s?\] )/, kind: 'task', checked: false },
    { re: /^(?:- \[[xX]\] |\[[xX]\] )/, kind: 'task', checked: true },
    { re: /^(?:[-*•] )/, kind: 'bullet' },
  ];
  for (const { re, kind, checked, disclosure } of checks) {
    const m = re.exec(first.text);
    if (!m) continue;
    const cut = m[0].length;
    const rest = first.text.slice(cut);
    const runs = normalizeRuns([
      ...(rest ? [{ ...first, text: rest }] : []),
      ...block.runs.slice(1),
    ]);
    const level = kind === 'heading' ? m[0].trim().length : undefined;
    return {
      block: { ...block, kind, checked, level, disclosure, runs },
      caretOffset: Math.max(0, caretOffset - cut),
      matched: true,
    };
  }
  // Ensure language param keeps signature uniform if extended later.
  void language;
  return { block, caretOffset, matched: false };
}

export function applyVisibleEdit(
  block: TextBlock,
  nextText: string,
  language: 'pl' | 'en',
  selectionHint?: Range,
  pendingMarks?: Marks,
): {
  block: TextBlock;
  caretOffset: number;
  transformed: boolean;
  clearPending: boolean;
} {
  const { text: prevText, spans } = projectBlock(block.runs, language);
  const { start, oldEnd, inserted } = computeDiff(prevText, nextText, selectionHint);

  let insertMarks: Marks;
  if (pendingMarks) {
    insertMarks = cleanMarks(pendingMarks);
  } else if (start > 0) {
    const leftSpan = spans.find(s => s.start < start && start <= s.end);
    insertMarks = leftSpan?.type === 'text' ? cleanMarks(leftSpan.marks) : {};
  } else {
    insertMarks = {};
  }

  const nextRuns: InlineRun[] = [];
  let insertedDone = false;
  let caretOffset = start + inserted.length;
  let transformed = false;
  let clearPending = false;

  const emitInserted = () => {
    if (!insertedDone) {
      if (inserted) {
        if (inserted.length > 2) {
          const web = webLink(inserted);
          const parsed: InlineRun[] = web ? [{ type: 'link', link: web }] : parseInlineRuns(inserted);
          const isPlainSame =
            parsed.length === 1 &&
            parsed[0].type === 'text' &&
            parsed[0].text === inserted &&
            !parsed[0].marks.bold &&
            !parsed[0].marks.italic &&
            !parsed[0].marks.strike;
          if (!isPlainSame) {
            for (const run of parsed) {
              if (run.type === 'text') {
                nextRuns.push({
                  type: 'text',
                  text: run.text,
                  marks: cleanMarks({
                    bold: run.marks.bold || insertMarks.bold,
                    italic: run.marks.italic || insertMarks.italic,
                    strike: run.marks.strike || insertMarks.strike,
                  }),
                });
              } else {
                nextRuns.push(run);
              }
            }
            const visibleLen = projectBlock(parsed, language).text.length;
            caretOffset = start + visibleLen;
            transformed = true;
            clearPending = true;
            insertedDone = true;
            return;
          }
        }
        nextRuns.push({ type: 'text', text: inserted, marks: insertMarks });
      }
      insertedDone = true;
    }
  };

  for (const span of spans) {
    if (span.end <= start) {
      // Strictly before edit
      nextRuns.push(block.runs[span.runIndex]);
      continue;
    }
    if (span.start >= oldEnd) {
      // Strictly after edit
      emitInserted();
      nextRuns.push(block.runs[span.runIndex]);
      continue;
    }
    // Overlaps edit
    if (span.type !== 'text') {
      if (start === oldEnd && start > span.start && start < span.end) {
        // Pure insertion attempted inside date pill -> preserve pill, insert after it.
        nextRuns.push(block.runs[span.runIndex]);
        emitInserted();
        caretOffset = span.end + inserted.length;
        transformed = true;
      } else {
        // Deletion or replacement touched the date pill -> remove pill atomically!
        const removedBefore = start - span.start;
        emitInserted();
        caretOffset = Math.max(0, start - removedBefore) + inserted.length;
        transformed = true;
      }
      continue;
    }
    // Text span overlaps [start, oldEnd)
    const keepLeft = start > span.start ? span.text.slice(0, start - span.start) : '';
    const keepRight = oldEnd < span.end ? span.text.slice(oldEnd - span.start) : '';
    if (keepLeft) {
      nextRuns.push({ type: 'text', text: keepLeft, marks: cleanMarks(span.marks) });
    }
    emitInserted();
    if (keepRight) {
      nextRuns.push({ type: 'text', text: keepRight, marks: cleanMarks(span.marks) });
    }
  }
  emitInserted();

  let updated: TextBlock = { ...block, runs: normalizeRuns(nextRuns) };

  // Try block-level shortcut if user typed a space at start of paragraph
  if (inserted.includes(' ')) {
    const prefixRes = tryBlockPrefixShortcut(updated, caretOffset, language);
    if (prefixRes.matched) {
      updated = prefixRes.block;
      caretOffset = prefixRes.caretOffset;
      transformed = true;
    }
  }

  // Try inline markdown auto-conversion if user typed '*' or '~'
  if (inserted.endsWith('*') || inserted.endsWith('~')) {
    const inlineRes = tryInlineShortcut(updated.runs, caretOffset, language);
    if (inlineRes.matched) {
      updated = { ...updated, runs: inlineRes.runs };
      caretOffset = inlineRes.caretOffset;
      transformed = true;
      clearPending = true;
    }
  }

  return { block: updated, caretOffset, transformed, clearPending };
}

export function toggleInlineMark(
  block: TextBlock,
  selection: Range,
  mark: Mark,
  language: 'pl' | 'en',
): TextBlock {
  const start = Math.min(selection.start, selection.end);
  const end = Math.max(selection.start, selection.end);
  if (start === end) return block;
  const { spans } = projectBlock(block.runs, language);
  let allActive = true;
  let anyText = false;
  for (const s of spans) {
    if (s.type !== 'text') continue;
    if (Math.max(s.start, start) < Math.min(s.end, end)) {
      anyText = true;
      if (!s.marks?.[mark]) allActive = false;
    }
  }
  if (!anyText) return block;
  const nextVal = !allActive;
  const nextRuns: InlineRun[] = [];
  for (const s of spans) {
    if (s.type !== 'text' || s.end <= start || s.start >= end) {
      nextRuns.push(block.runs[s.runIndex]);
      continue;
    }
    const base = cleanMarks(s.marks);
    const left = start > s.start ? s.text.slice(0, start - s.start) : '';
    const midStart = Math.max(0, start - s.start);
    const midEnd = Math.min(s.text.length, end - s.start);
    const mid = s.text.slice(midStart, midEnd);
    const right = end < s.end ? s.text.slice(end - s.start) : '';
    if (left) nextRuns.push({ type: 'text', text: left, marks: base });
    if (mid) nextRuns.push({ type: 'text', text: mid, marks: cleanMarks({ ...base, [mark]: nextVal }) });
    if (right) nextRuns.push({ type: 'text', text: right, marks: base });
  }
  return { ...block, runs: normalizeRuns(nextRuns) };
}

export function toggleBlockKind(block: TextBlock, kind: 'heading' | 'bullet' | 'task', level?: number): TextBlock {
  const nextLevel = kind === 'heading' ? (level ?? block.level ?? 2) : undefined;
  if (!block.disclosure && block.kind === kind && (kind !== 'heading' || level === undefined || block.level === level)) {
    return { ...block, kind: 'paragraph', checked: undefined, level: undefined };
  }
  return { ...block, kind, checked: kind === 'task' ? false : undefined, level: nextLevel, disclosure: undefined };
}

export function toggleDisclosureStyle(block: TextBlock): TextBlock {
  return {
    ...block,
    kind: block.kind === 'heading' ? 'heading' : 'bullet',
    checked: undefined,
    disclosure: !block.disclosure || undefined,
  };
}

export function toggleDisclosure(blocks: RichBlock[], index: number): RichBlock[] {
  const block = blocks[index];
  if (block?.type !== 'text') return blocks;
  const opening = block.kind === 'heading' && !block.disclosure;
  const closing = block.kind === 'heading' && !!block.disclosure;
  let next = blocks;
  if (opening) {
    const end = headingSectionEnd(blocks, index);
    if (end > index + 1) {
      next = blocks.map((item, itemIndex) => itemIndex > index && itemIndex < end
        ? { ...item, depth: (item.depth ?? 0) + 1 }
        : item);
    }
  } else if (closing) {
    const end = indentedChildEnd(blocks, index);
    if (end > index + 1) {
      next = blocks.map((item, itemIndex) => itemIndex > index && itemIndex < end
        ? withDepth(item, (item.depth ?? 0) - 1)
        : item);
    }
  }
  if (next === blocks) next = blocks.slice();
  const current = next[index];
  if (current?.type !== 'text') return blocks;
  next[index] = toggleDisclosureStyle(current);
  return next;
}

export function moveWidget(blocks: RichBlock[], mediaId: string, before: number): RichBlock[] {
  const from = blocks.findIndex(block => block.type === 'media' && block.mediaId === mediaId);
  if (from < 0) return blocks;
  const index = Math.max(0, Math.min(before, blocks.length));
  const landing = blocks[index]?.depth ?? 0;
  if (from === index || (from + 1 === index && (blocks[from].depth ?? 0) === landing)) return blocks;
  const next = blocks.slice();
  const [block] = next.splice(from, 1);
  const insertAt = index > from ? index - 1 : index;
  const depth = next[insertAt]?.depth ?? 0;
  next.splice(insertAt, 0, (block.depth ?? 0) === depth ? block : { ...block, depth: depth || undefined });
  return next;
}

export function swapWidgets(blocks: RichBlock[], mediaId: string, otherId: string): RichBlock[] {
  if (!mediaId || mediaId === otherId) return blocks;
  const from = blocks.findIndex(block => block.type === 'media' && block.mediaId === mediaId);
  const to = blocks.findIndex(block => block.type === 'media' && block.mediaId === otherId);
  if (from < 0 || to < 0) return blocks;
  const next = blocks.slice();
  const left = next[from];
  const right = next[to];
  next[from] = { ...right, depth: left.depth };
  next[to] = { ...left, depth: right.depth };
  return next;
}

export function shiftBlockDepth(blocks: RichBlock[], index: number, outdent: boolean, replacement = blocks[index]): RichBlock[] {
  const block = blocks[index];
  if (!block) return blocks;
  const depth = block.depth ?? 0;
  const previous = blocks[index - 1];
  const canIndent = previous && ((previous.depth ?? 0) > depth
    || ((previous.depth ?? 0) === depth && previous.type === 'text' && !!previous.disclosure));
  if (outdent ? depth === 0 : !canIndent) return blocks;

  let end = index + 1;
  while (end < blocks.length && (blocks[end].depth ?? 0) > depth) end++;
  const moved = [replacement, ...blocks.slice(index + 1, end)].map(item => ({
    ...item, depth: (item.depth ?? 0) + (outdent ? -1 : 1),
  }));
  let insertBefore = end;
  if (outdent) {
    while (insertBefore < blocks.length && (blocks[insertBefore].depth ?? 0) >= depth) insertBefore++;
  }
  return [...blocks.slice(0, index), ...blocks.slice(end, insertBefore), ...moved, ...blocks.slice(insertBefore)];
}

export function replaceBlockWithSplit(blocks: RichBlock[], index: number, parts: RichBlock[]): RichBlock[] {
  if (parts.length === 1 && (parts[0].depth ?? 0) < (blocks[index].depth ?? 0)) {
    return shiftBlockDepth(blocks, index, true, { ...parts[0], depth: blocks[index].depth });
  }
  return [...blocks.slice(0, index), ...parts, ...blocks.slice(index + 1)];
}

export function splitRunsAt(
  runs: InlineRun[],
  offset: number,
  language: 'pl' | 'en',
): [InlineRun[], InlineRun[]] {
  const { spans } = projectBlock(runs, language);
  const left: InlineRun[] = [];
  const right: InlineRun[] = [];
  for (const s of spans) {
    if (s.end <= offset) {
      left.push(runs[s.runIndex]);
    } else if (s.start >= offset) {
      right.push(runs[s.runIndex]);
    } else if (s.type !== 'text') {
      // Keep date intact on the side with more characters
      if (offset - s.start >= s.end - offset) left.push(runs[s.runIndex]);
      else right.push(runs[s.runIndex]);
    } else {
      const cut = offset - s.start;
      const a = s.text.slice(0, cut);
      const b = s.text.slice(cut);
      if (a) left.push({ type: 'text', text: a, marks: cleanMarks(s.marks) });
      if (b) right.push({ type: 'text', text: b, marks: cleanMarks(s.marks) });
    }
  }
  return [normalizeRuns(left), normalizeRuns(right)];
}

export function splitBlockOnEnter(
  block: TextBlock,
  offset: number,
  language: 'pl' | 'en',
): { blocks: TextBlock[]; focusIndex: number; caretOffset: number } {
  const { text } = projectBlock(block.runs, language);
  if (!block.disclosure && block.kind !== 'heading' && !text.trim() && (block.depth ?? 0) > 0) {
    return { blocks: [{ ...block, depth: (block.depth ?? 1) - 1 }], focusIndex: 0, caretOffset: 0 };
  }
  if (!block.disclosure && (block.kind === 'bullet' || block.kind === 'task') && !text.trim()) {
    return {
      blocks: [{ ...block, kind: 'paragraph', checked: undefined, runs: [] }],
      focusIndex: 0,
      caretOffset: 0,
    };
  }
  const clamped = Math.max(0, Math.min(offset, text.length));
  const [leftRuns, rightRuns] = splitRunsAt(block.runs, clamped, language);
  const nextKind: TextBlockKind =
    block.disclosure ? 'paragraph' : block.kind === 'bullet' || block.kind === 'task' ? block.kind : 'paragraph';
  const first = leftRuns[0];
  const standalone = !rightRuns.length && leftRuns.length === 1 && first?.type === 'text' &&
    !first.marks.bold && !first.marks.italic && !first.marks.strike
    ? standaloneSocialLink(first.text) : undefined;
  const leftBlock: TextBlock = { ...block, runs: standalone ?? leftRuns, level: block.kind === 'heading' ? block.level : undefined };
  const rightBlock: TextBlock = {
    id: newBlockId(),
    type: 'text',
    kind: nextKind,
    checked: nextKind === 'task' ? false : undefined,
    depth: (block.depth ?? 0) + (block.disclosure ? 1 : 0) || undefined,
    runs: rightRuns,
  };
  return { blocks: [leftBlock, rightBlock], focusIndex: 1, caretOffset: 0 };
}

export function applyMultilineChange(
  block: TextBlock,
  nextText: string,
  language: 'pl' | 'en',
  selectionHint?: Range,
  pendingMarks?: Marks,
): { blocks: RichBlock[]; focusIndex: number; caretOffset: number } {
  const { text: prevText } = projectBlock(block.runs, language);
  const { start, oldEnd, inserted } = computeDiff(prevText, nextText, selectionHint);
  const parts = inserted.replace(/\r\n?/g, '\n').split('\n');
  if (parts.length === 1) {
    const res = applyVisibleEdit(block, nextText, language, selectionHint, pendingMarks);
    return { blocks: [res.block], focusIndex: 0, caretOffset: res.caretOffset };
  }
  // Pure newline press (inserted === '\n' or only empty lines) -> use smart list continuation!
  if (parts.length === 2 && parts[0] === '' && parts[1] === '') {
    // Delete selected range first if non-empty
    const cleaned =
      start < oldEnd
        ? applyVisibleEdit(
            block,
            prevText.slice(0, start) + prevText.slice(oldEnd),
            language,
            selectionHint,
            pendingMarks,
          ).block
        : block;
    return splitBlockOnEnter(cleaned, start, language);
  }
  // Multi-line paste: split current block at [start, oldEnd], parse pasted lines cleanly without raw markdown
  const [leftRuns] = splitRunsAt(block.runs, start, language);
  const [, rightRuns] = splitRunsAt(block.runs, oldEnd, language);
  const sourceDepth = parts.reduce((min, line) => Math.min(min, line.length - line.replace(/^\t+/, '').length), Infinity);
  const shift = Math.max(0, (block.depth ?? 0) - sourceDepth);
  const atDepth = (item: RichBlock): RichBlock => shift ? { ...item, depth: (item.depth ?? 0) + shift } : item;
  let firstBlock: RichBlock;
  if (leftRuns.length === 0 && block.kind === 'paragraph') {
    firstBlock = atDepth(parseBlockLine(parts[0], block.id));
  } else {
    firstBlock = {
      ...block,
      runs: normalizeRuns([...leftRuns, ...parseInlineRuns(parts[0])]),
    };
  }
  const middleBlocks: RichBlock[] = parts.slice(1, -1).map(line => atDepth(parseBlockLine(line)));
  const lastRaw = parts[parts.length - 1];
  const lastParsedBlock = atDepth(parseBlockLine(lastRaw));
  let lastBlock: RichBlock;
  let caretOffset = 0;
  if (lastParsedBlock.type === 'text') {
    const lastRunsLen = projectBlock(lastParsedBlock.runs, language).text.length;
    lastBlock = {
      ...lastParsedBlock,
      runs: normalizeRuns([...lastParsedBlock.runs, ...rightRuns]),
    };
    caretOffset = lastRunsLen;
  } else {
    lastBlock = lastParsedBlock;
    if (rightRuns.length > 0) {
      const tail: TextBlock = { id: newBlockId(), type: 'text', kind: 'paragraph', depth: block.depth, runs: rightRuns };
      return {
        blocks: [firstBlock, ...middleBlocks, lastBlock, tail],
        focusIndex: middleBlocks.length + 2,
        caretOffset: 0,
      };
    }
  }
  const all = [firstBlock, ...middleBlocks, lastBlock];
  return { blocks: all, focusIndex: all.length - 1, caretOffset };
}

export function applyDateToBlock(
  block: TextBlock,
  selection: Range,
  tag: Tag | undefined,
  language: 'pl' | 'en',
  replaceSuggestion = false,
): { block: TextBlock; caretOffset: number } {
  const existing = dateAtSelection(block.runs, selection, language);
  if (existing) {
    const nextRuns: InlineRun[] = [];
    let caret = existing.start;
    for (let i = 0; i < block.runs.length; i++) {
      if (i === existing.runIndex) {
        if (tag) {
          nextRuns.push({ type: 'date', tag });
          caret = existing.start + formatDatePill(tag, language).length;
        }
      } else {
        nextRuns.push(block.runs[i]);
      }
    }
    return { block: { ...block, runs: normalizeRuns(nextRuns) }, caretOffset: caret };
  }
  if (!tag) return { block, caretOffset: selection.start };
  const start = Math.min(selection.start, selection.end);
  const end = Math.max(selection.start, selection.end);
  const [left] = splitRunsAt(block.runs, start, language);
  const [, right] = splitRunsAt(block.runs, end, language);
  const leftText = projectBlock(left, language).text;
  const rightText = projectBlock(right, language).text;
  const needSpaceBefore = !replaceSuggestion && !!leftText && !/\s$/.test(leftText);
  const needSpaceAfter = !replaceSuggestion && (!rightText || !/^\s/.test(rightText));
  const inserted: InlineRun[] = [
    ...(needSpaceBefore ? [{ type: 'text' as const, text: ' ', marks: {} }] : []),
    { type: 'date' as const, tag },
    ...(needSpaceAfter ? [{ type: 'text' as const, text: ' ', marks: {} }] : []),
  ];
  const nextRuns = normalizeRuns([...left, ...inserted, ...right]);
  const pillLen = formatDatePill(tag, language).length;
  const caret = leftText.length + (needSpaceBefore ? 1 : 0) + pillLen + (needSpaceAfter ? 1 : 0);
  return { block: { ...block, runs: nextRuns }, caretOffset: caret };
}

export function insertRichTextAt(
  block: TextBlock,
  selection: Range,
  markdown: string,
  language: 'pl' | 'en',
): { block: TextBlock; caretOffset: number } {
  const cleaned = markdown.trim();
  if (!cleaned) return { block, caretOffset: selection.start };
  const start = Math.min(selection.start, selection.end);
  const end = Math.max(selection.start, selection.end);
  const [left] = splitRunsAt(block.runs, start, language);
  const [, right] = splitRunsAt(block.runs, end, language);
  const leftText = projectBlock(left, language).text;
  const rightText = projectBlock(right, language).text;
  const needSpaceBefore = !!leftText && !/[\s(\["']$/.test(leftText);
  const needSpaceAfter = !!rightText && !/^[\s.,!?;:)\]"']/.test(rightText);
  const parsed: InlineRun[] = parseInlineRuns(cleaned);
  const inserted: InlineRun[] = [
    ...(needSpaceBefore ? [{ type: 'text' as const, text: ' ', marks: {} }] : []),
    ...parsed,
    ...(needSpaceAfter ? [{ type: 'text' as const, text: ' ', marks: {} }] : []),
  ];
  const nextRuns = normalizeRuns([...left, ...inserted, ...right]);
  const insertedVisible = projectBlock(inserted, language).text.length;
  return {
    block: { ...block, runs: nextRuns },
    caretOffset: leftText.length + insertedVisible,
  };
}

export function mapRawColumnToVisible(
  rawLine: string,
  rawColumn: number,
  language: 'pl' | 'en',
): number {
  const block = parseBlockLine(rawLine);
  if (block.type !== 'text') return 0;
  // Find which date tag starts at rawColumn in rawLine (for Calendar jump highlight)
  const body = rawLine.replace(/^\t+/, '');
  const prefixLen = rawLine.length - body.length + blockPrefix(body).length;
  const rawBody = rawLine.slice(prefixLen);
  const targetInBody = Math.max(0, rawColumn - prefixLen);
  const tagMatches = [...rawBody.matchAll(/@\{\d{4}-\d\d-\d\d(?:\|\d{1,3}[dwm])?\}/g)];
  const hitIndex = tagMatches.findIndex(m => m.index === targetInBody);
  if (hitIndex !== -1) {
    const { spans } = projectBlock(block.runs, language);
    const dateSpans = spans.filter(s => s.type === 'date');
    if (dateSpans[hitIndex]) return dateSpans[hitIndex].start;
  }
  return projectBlock(block.runs, language).text.length;
}

export function applyNoteLink(block: TextBlock, range: Range, link: NoteLink, language: 'pl' | 'en') {
  const [left] = splitRunsAt(block.runs, range.start, language);
  const [, right] = splitRunsAt(block.runs, range.end, language);
  const following = projectBlock(right, language).text;
  const space = !following || /^[\p{L}\p{N}#@]/u.test(following);
  const inserted: InlineRun[] = [{ type: 'link', link }];
  if (space) inserted.push({ type: 'text', text: ' ', marks: {} });
  return {
    block: { ...block, runs: normalizeRuns([...left, ...inserted, ...right]) },
    caretOffset: range.start + linkPill(link).length + Number(space),
  };
}
