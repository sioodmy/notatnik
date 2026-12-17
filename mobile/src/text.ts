import { linkLabel } from './noteLinks';
import { formatDate, parseTag, type Tag } from './dates';
import { parseBlockLine } from './richText';

export type Range = { start: number; end: number };
export const caret = (start: number): Range => ({ start, end: start });
export const taskPattern = /^- \[([ xX])\](?: |$)/;
export const mediaPattern = /^\t*!\{([a-zA-Z0-9_-]+)\}$/;
export const prefixPattern = /^(?:## |- \[[ xX]\](?: |$)|- )/;

export function polishCountForm(count: number, one: string, few: string, many: string) {
  if (count === 1) return one;
  const last = count % 10;
  const lastTwo = count % 100;
  return Number.isInteger(count) && last >= 2 && last <= 4 && (lastTwo < 12 || lastTwo > 14) ? few : many;
}

export function toggleTask(body: string, index: number) {
  const lines = body.split('\n');
  if (!lines[index] || !taskPattern.test(lines[index].trimStart())) return body;
  lines[index] = lines[index].replace(/^\t*- \[([ xX])\](?: |$)/, (all, mark) => all.replace(`[${mark}]`, mark === ' ' ? '[x]' : '[ ]'));
  return lines.join('\n');
}

export function continueList(previous: string, text: string) {
  if (!text.endsWith('\n') || text.slice(0, -1) !== previous) return text;
  const offset = previous.lastIndexOf('\n') + 1;
  const line = previous.slice(offset);
  const prefix = prefixPattern.exec(line)?.[0];
  if (!prefix || prefix === '## ') return text;
  if (!line.slice(prefix.length).trim()) return previous.slice(0, offset);
  return text + (prefix === '- ' ? '- ' : '- [ ] ');
}

export type Span = Range & {
  value: string;
  tag?: Tag;
  style?: 'bold' | 'italic' | 'strike';
};

export function spans(line: string): Span[] {
  const tokens = /@\{\d{4}-\d\d-\d\d(?:\|\d{1,3}[dwm])?\}|\*\*[^*]+\*\*|~~[^~]+~~|\*[^*]+\*/g;
  let pos = 0;
  const result: Span[] = [];
  for (const match of line.matchAll(tokens)) {
    const value = match[0], start = match.index, end = start + value.length;
    if (start > pos) result.push({ value: line.slice(pos, start), start: pos, end: start });
    const style = value.startsWith('**') ? 'bold' : value.startsWith('~~') ? 'strike' : value.startsWith('*') ? 'italic' : undefined;
    const width = style === 'italic' ? 1 : 2;
    result.push({ start, end, style, value: style ? value.slice(width, -width) : value, tag: parseTag(value) });
    pos = end;
  }
  if (pos < line.length) result.push({ value: line.slice(pos), start: pos, end: line.length });
  return result;
}

export function snippet(line: string, language: 'pl' | 'en', agenda = false) {
  const block = parseBlockLine(line, 'snippet');
  if (block.type === 'media') return '';
  const prefix = block.kind === 'task' ? (block.checked ? '✓ ' : '○ ') : '';
  const parts = block.runs.map(run => {
    if ((run.type === 'text' || run.type === 'formula')) return run.text;
    if (run.type === 'query') return [run.query.prefix, '…', run.query.suffix].filter(Boolean).join(' ');
    if (run.type === 'link') return linkLabel(run.link);
    const { tag } = run;
    const rhythm = tag.rhythm ? `↻ ${tag.rhythm.every}${tag.rhythm.unit}` : '';
    return agenda ? rhythm : `${formatDate(tag.date, language)} ${rhythm}`;
  });
  return (prefix + parts.join('')).trim().slice(0, 600);
}

export function insert(text: string, { start, end }: Range, value: string) {
  return { text: text.slice(0, start) + value + text.slice(end), selection: caret(start + value.length) };
}

export type Format = '*' | '**' | '~~' | '## ' | '- ' | '- [ ] ';
export function format(text: string, range: Range, mark: Format) {
  const { start, end } = range;
  if (mark.endsWith(' ')) {
    const offset = text.slice(0, start).lastIndexOf('\n') + 1;
    const old = prefixPattern.exec(text.slice(offset))?.[0] ?? '';
    const next = old === mark || (mark === '- [ ] ' && taskPattern.test(old)) ? '' : mark;
    const change = next.length - old.length;
    return {
      text: text.slice(0, offset) + next + text.slice(offset + old.length),
      selection: { start: Math.max(offset + next.length, start + change), end: Math.max(offset + next.length, end + change) },
    };
  }
  const selected = text.slice(start, end);
  const width = mark.length;
  const surrounded = text.slice(0, start).endsWith(mark) && text.slice(end).startsWith(mark);
  if (surrounded) {
    return {
      text: text.slice(0, start - width) + selected + text.slice(end + width),
      selection: { start: start - width, end: end - width },
    };
  }
  return {
    text: insert(text, range, mark + selected + mark).text,
    selection: { start: start + width, end: end + width },
  };
}

export function insertBlock(text: string, range: Range, id: string) {
  const left = text.slice(0, range.start), right = text.slice(range.end);
  const before = left && !left.endsWith('\n') ? '\n' : '';
  const after = right.startsWith('\n') ? '' : '\n';
  return insert(text, range, `${before}!{${id}}${after}`);
}

export function cleanWhisperTranscript(raw: string): string {
  return raw
    .split('\n')
    .map(line => line.replace(/^\[[^\]]*-->[^\]]*\]\s*/, '').trim())
    .filter(line => line && !/^[\[(](?:BLANK_AUDIO|SILENCE)[\])]$/i.test(line))
    .join(' ')
    .trim();
}
