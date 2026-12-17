import { linkLabel } from './noteLinks';
import type { Draft, Note } from './model';
import { matchRank, type HeadingLink } from './headingLinks';
import { tagText } from './dates';
import { headingLevel, parseBlockLine, projectBlock } from './richText';

export type HeadingChoice = { link: HeadingLink; title: string; line: number; level: number; context: string };

export function headings(body: string, noteId: string, title: string, language: 'pl' | 'en'): HeadingChoice[] {
  const lines = body.split('\n');
  const seen = new Map<string, number>();
  return lines.flatMap((raw, line) => {
    if (!/^\t*#{1,3} /.test(raw)) return [];
    const block = parseBlockLine(raw, 'heading');
    if (block.type !== 'text') return [];
    const level = headingLevel(block);
    if (level === undefined) return [];
    const heading = block.runs.map(run => (run.type === 'text' || run.type === 'formula') ? run.text : run.type === 'link' ? linkLabel(run.link) : run.type === 'query' ? [run.query.prefix, '…', run.query.suffix].filter(Boolean).join(' ') : tagText(run.tag)).join('').trim();
    if (!heading || heading.length > 1024) return [];
    const occurrence = seen.get(heading) ?? 0;
    seen.set(heading, occurrence + 1);
    const context: string[] = [];
    for (let i = line + 1; i < Math.min(line + 7, lines.length) && context.length < 2; i++) {
      const row = parseBlockLine(lines[i], 'context');
      if (row.type === 'text' && row.kind === 'heading') break;
      if (row.type === 'text') {
        const label = projectBlock(row.runs, language).text.trim();
        if (label) context.push(label);
      }
    }
    return [{ link: { noteId, occurrence, heading }, title, line, level, context: context.join(' ').slice(0, 180) }];
  });
}

export function headingChoices(draft: Draft, notes: Note[], note: string | undefined, heading: string, skip: number,
  untitled: string, language: 'pl' | 'en') {
  const sources = [draft, ...(note === undefined ? [] : notes.filter(item => item.bookId === draft.bookId && item.id !== draft.id))];
  return sources.flatMap((source, index) => {
    const title = source.title.trim() || untitled;
    const noteRank = matchRank(title, note ?? '');
    if (noteRank === undefined) return [];
    return headings(source.body, index ? source.id! : '', title, language).flatMap(choice => {
      const rank = matchRank(choice.link.heading, heading);
      return rank === undefined || (!index && choice.line === skip) ? [] : [{ choice, rank: noteRank * 3 + rank }];
    });
  }).sort((a, b) => a.rank - b.rank).slice(0, 6).map(({ choice }) => choice);
}

export function resolveHeading(link: HeadingLink, draft: Draft, notes: Note[], language: 'pl' | 'en') {
  const local = !link.noteId || link.noteId === draft.id;
  const note = local ? draft : notes.find(item => item.id === link.noteId && item.bookId === draft.bookId);
  const line = note && headings(note.body, link.noteId, '', language)
    .find(choice => choice.link.heading === link.heading && choice.link.occurrence === link.occurrence)?.line;
  return line === undefined ? undefined : { local, line };
}
