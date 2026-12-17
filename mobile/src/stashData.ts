import type { Media, Note } from './model';

export type StashItem = {
  id: string;
  text: string;
  createdAt: number;
  attachments?: string[];
  archived?: boolean;
};

export type Stash = { items: StashItem[] };

export function readStash(media: Media): Stash {
  return media.text ? JSON.parse(media.text) as Stash : { items: [] };
}

export function noteStashes(note: Note): Media[] {
  const stashes = new Map(note.media.filter(media => media.kind === 'stash').map(media => [media.id, media]));
  if (!stashes.size) return [];
  const result: Media[] = [];
  for (const line of note.body.split('\n')) {
    const id = /^!\{([\w-]+)\}$/.exec(line.trim())?.[1];
    if (!id) continue;
    const stash = stashes.get(id);
    if (stash) {
      stashes.delete(id);
      result.push(stash);
    }
  }
  return result;
}

export function stashAttachmentIds(media: Media): string[] {
  return media.kind === 'stash' ? readStash(media).items.flatMap(item => item.attachments ?? []) : [];
}
