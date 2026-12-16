import type { Media, Note, Routine } from './model';
import { mediaPattern } from './text';

export function readRoutine(media?: Media): Routine | undefined {
  if (media?.kind !== 'routine' || !media.text) return;
  try {
    const data = JSON.parse(media.text) as Routine;
    if (typeof data.id === 'string' && data.title === media.title && Array.isArray(data.items)
      && data.checks && typeof data.checks === 'object') return data;
  } catch {
    // Invalid widget content is ignored.
  }
}

export function placedRoutines(notes: Note[]) {
  return notes.flatMap(note => {
    if (note.inbox || note.conflictOf || !note.media.some(media => media.kind === 'routine')) return [];
    const positions = new Map<string, number>();
    note.body.split('\n').forEach((line, index) => {
      const id = mediaPattern.exec(line.trim())?.[1];
      if (id && !positions.has(id)) positions.set(id, index + 1);
    });
    return note.media.flatMap(media => {
      const line = positions.get(media.id);
      const routine = line && readRoutine(media);
      return routine && line ? [{ routine, line, mediaId: media.id, note }] : [];
    });
  });
}

