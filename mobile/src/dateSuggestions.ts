import { useEffect, useMemo, useState } from 'react';
import { parseTag, today, type Tag } from './dates';
import { execute } from './native';
import type { projectBlock } from './richText';
import type { Range } from './text';

export type DateSuggestion = Range & { tag: Tag };
export type IgnoredDateSuggestions = { text: string; ranges: Range[] };
const empty: DateSuggestion[] = [];

export function useDateSuggestions(projection?: ReturnType<typeof projectBlock>) {
  // Keep the UTF-16 offsets of prose and separate it on either side of a chip.
  const text = useMemo(() => projection?.spans.map(span =>
    span.type !== 'text' ? '\n'.repeat(span.end - span.start) : span.text,
  ).join(''), [projection]);
  const anchorDate = today();
  const [result, setResult] = useState<{ text: string; anchorDate: string; matches: DateSuggestion[] }>();
  useEffect(() => {
    if (!text?.trim()) return;
    let active = true;
    const timer = setTimeout(() => {
      void execute({ op: 'dateSuggestions', text, anchorDate })
        .then((response: { matches: (Range & { tag: string })[] }) => {
          if (!active) return;
          const matches = response.matches.flatMap(({ start, end, tag: raw }) => {
            const tag = parseTag(raw);
            return tag ? [{ start, end, tag }] : [];
          });
          setResult({ text, anchorDate, matches });
        })
        .catch(() => {});
    }, 90);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [text, anchorDate]);
  return result && result.text === text && result.anchorDate === anchorDate ? result.matches : empty;
}

export function hideIgnoredDates(
  suggestions: DateSuggestion[],
  text: string | undefined,
  ignored?: IgnoredDateSuggestions,
) {
  const ranges = dateDismissalsAt(text, ignored);
  if (!ranges.length) return suggestions;
  return suggestions.filter(suggestion => !ranges.some(
    range => range.start === suggestion.start && range.end === suggestion.end,
  ));
}

export function dateDismissalsAt(text: string | undefined, ignored?: IgnoredDateSuggestions): Range[] {
  if (text === undefined || !ignored) return [];
  const { text: old, ranges } = ignored;
  if (text === old) return ranges;
  let start = 0;
  while (start < old.length && start < text.length && old[start] === text[start]) start++;
  let oldEnd = old.length;
  let newEnd = text.length;
  while (oldEnd > start && newEnd > start && old[oldEnd - 1] === text[newEnd - 1]) {
    oldEnd--;
    newEnd--;
  }
  const shift = newEnd - oldEnd;
  return ranges.flatMap(range => range.end <= start ? [range]
    : range.start >= oldEnd ? [{ start: range.start + shift, end: range.end + shift }] : []);
}
