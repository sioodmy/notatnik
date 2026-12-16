import type { TableForm } from './formData';
import type { TableRow } from './tableData';
import type { VariableBook } from './variables';

export type Settings = {
  language: 'pl' | 'en';
  theme: string;
  sleepDays: 0 | 7 | 14 | 30 | 90;
  audioCleanupDays?: 0 | 7 | 14 | 30 | 90;
  audioCleanupMinMb?: 0 | 1 | 2 | 5 | 10;
};

export type AudioPolicy = 'keep' | 'auto7' | 'auto14' | 'auto30' | 'auto90';

export type PairedDevice = { id: string; name: string | null; readOnly: boolean; expiresAt: number | null };
export type Invitation = { id: string; code: string; qr: string; expiresAt: number };

export type Book = {
  id: string;
  name: string;
  color: string;
  connected: boolean;
  address?: string | null;
  listening?: boolean;
  devices?: PairedDevice[];
  unlocked: boolean;
  protected: boolean;
  readOnly: boolean;
};

export type Attachment = { mime: string; data: string; preview?: string; page?: number };
export type Media = {
  id: string;
  kind: 'album' | 'audio' | 'sheet' | 'pdf' | 'transcript' | 'kanban' | 'table' | 'flashcards' | 'routine' | 'form';
  title: string;
  files: Attachment[];
  peaks?: number[];
  pages?: number;
  text?: string;
  pdfAnnotations?: ({ page: number } & (
    | { kind: 'ink'; points: [number, number][] }
    | { kind: 'highlight'; rects: [number, number, number, number][] }
  ))[];
  transcript?: string;
  durationSecs?: number;
  recordedAt?: number;
  audioPolicy?: AudioPolicy;
};
export type Draft = {
  bookId: string;
  id?: string;
  revision?: string;
  title: string;
  emoji: string;
  body: string;
  media: Media[];
};
export type Note = Draft & { id: string; revision: string; modified: number; lastMediaUse?: number; conflictOf?: string | null; inbox?: boolean; hidden: boolean };
export type SubnoteDraft = { id: string; title: string };
export type Hit = { id: string; line: number; text: string };
export type Occurrence = Hit & { date: string; column: number; length: number; startTime?: string; endTime?: string; timeLabel?: string };
export type RoutineItem = { id: string; label: string; since: string; archivedOn?: string };
export type Routine = { id: string; title: string; items: RoutineItem[]; checks: Record<string, string[]> };
export type RoutineItemEdit = { id?: string; label: string };
export type Snapshot = { routines?: Routine[]; quickBook?: string | null; variables?: Record<string, VariableBook>; snapshotToken?: string; books: Book[]; notes: Note[]; settings: Settings; createdId?: string };
export type SnapshotUpdate = Omit<Snapshot,'notes'> & {notes:((Omit<Note,"media"> & {media:Media[] | number}) | number)[]};

export function expandSnapshot(update: SnapshotUpdate, base?: Snapshot): Snapshot {
  return {...update, notes:update.notes.map(row => {
    if (typeof row !== 'number') {
      const media = typeof row.media === 'number' ? base?.notes[row.media]?.media : row.media;
      if (!media) throw new Error('Missing snapshot media');
      return {...row, media};
    }
    const note = base?.notes[row];
    if (!note) throw new Error('Missing snapshot row');
    return note;
  })};
}

export type Command =
  | { op: 'snapshot'; changesOnly?: boolean }
  | { op: 'saveRoutine'; id?: string; title: string; items: RoutineItemEdit[]; day: string }
  | { op: 'checkRoutine'; id: string; noteId?: string; mediaId?: string; itemId: string; day: string; checked: boolean }
  | { op: 'submitTableForm'; bookId: string; sourceNoteId?: string; targetNoteId: string; form: TableForm; row: TableRow }
  | { op: 'deleteRoutine'; id: string }
  | { op: 'captureQuickNote'; bookId: string; text: string; audio?: Media }
  | { op: 'fileQuickNote'; id: string; revision: string; targetId?: string; targetRevision?: string }
  | { op: 'import'; json: string }
  | { op: 'createBook'; name: string; color: string }
  | { op: 'renameBook'; name: string; color: string; bookId: string }
  | { op: 'saveNote'; base?: Pick<Draft,'title'|'emoji'|'body'|'media'>; wasHidden?: boolean; bookId: string; title: string; body: string; emoji: string; media: Media[]; id?: string; revision?: string; subnote?: SubnoteDraft }
  | { op: 'resolveConflict'; id: string; revision: string; originalRevision: string; keepVariant: boolean }
  | { op: 'deleteNote'; id: string; revision: string }
  | { op: 'move'; id: string; direction: 1 | -1 }
  | { op: 'protect'; id: string; revision: string; hidden: boolean }
  | { op: 'lock'; bookId?: string }
  | { op: 'unlock'; bookId: string; password: string }
  | ({ op: 'settings' } & Settings)
  | { op: 'connect'; bookId: string; address: string }
  | { op: 'invite'; bookId: string; readOnly: boolean; address?: string }
  | { op: 'revokeDevice'; bookId: string; deviceId: string }
  | { op: 'sync' | 'disconnect'; bookId: string; changesOnly?: boolean }
  | { op: 'join'; invite: string; name?: string }
  | { op: 'convertAudioToText'; noteId: string; mediaId: string; plain?: boolean }
  | { op: 'setAudioPolicy'; noteId: string; mediaId: string; policy: AudioPolicy | null }
  | { op: 'sweepAudioCleanup'; nowMs?: number };
export type Mutate = (command: Command, quiet?: boolean) => Promise<(Snapshot & { invitation?: Invitation }) | undefined>;

// Input feedback only: the native engine validates the socket and binds it.
export function isLocalAddress(value: string) {
  const match = /^(\d{1,3}(?:\.\d{1,3}){3}|\[f[cd][0-9a-f]{2}:[0-9a-f:]+\]):(\d{4,5})$/i.exec(value.trim());
  if (!match || +match[2] < 1024 || +match[2] > 65535) return false;
  if (match[1].startsWith('[')) {
    const literal = match[1].slice(1, -1);
    const halves = literal.split('::');
    const groups = halves.flatMap(half => half ? half.split(':') : []);
    if (halves.length > 2 || groups.some(group => !/^[a-f0-9]{1,4}$/i.test(group))) return false;
    return halves.length === 2 ? groups.length < 8 : groups.length === 8;
  }
  const octets = match[1].split('.').map(Number);
  if (octets.some(o => o > 255)) return false;
  const [a, b] = octets;
  return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127);
}

export function notesIn(notes: Note[], bookId?: string) {
  return bookId ? notes.filter(n => n.bookId === bookId) : [...notes].sort((a, b) => b.modified - a.modified);
}

export function redact(snapshot: Snapshot): Snapshot {
  return {
    ...snapshot,
    snapshotToken: undefined,
    variables: undefined,
    books: snapshot.books.map(book => ({ ...book, unlocked: false })),
    notes: snapshot.notes.filter(n => !n.hidden),
  };
}

export function saveCommand({ id, revision, title, emoji, body, media, bookId }: Draft, original?: Note, subnote?: SubnoteDraft): Command {
  return {
    op: 'saveNote', bookId, title, emoji, body, media,
    ...(id ? { id, revision } : {}),
    ...(subnote ? { subnote } : {}),
    ...(id && original ? {base:{title:original.title,emoji:original.emoji,body:original.body,media:original.media},wasHidden:original.hidden} : {}),
  };
}

export const maxBytes = 24 * 1024 * 1024;
export function mediaBytes(media: Media[]) {
  const bytes = (data: string) => data.length / 4 * 3 - (data.endsWith('==') ? 2 : data.endsWith('=') ? 1 : 0);
  return media.reduce((sum, block) => sum + block.files.reduce((n, file) =>
    n + bytes(file.data) + (file.preview ? bytes(file.preview) : 0), 0), 0);
}
