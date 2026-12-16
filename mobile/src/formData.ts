import { Buffer } from 'buffer';
import type { Draft, Media, Note } from './model';
import { hasOptions, maxBytes, maxCell, maxColumns, maxRows, readTable, validId, validLabel, validValue, type Table, type TableRow } from './tableData';

export const accents = ['theme', 'blue', 'green', 'purple'] as const;
export type FormField = { column: string; label: string; hint: string; required: boolean; today: boolean };
export type TableForm = { table?: string | null; description: string; button: string; accent: typeof accents[number]; fields: FormField[] };
export type TableSource = { media: Media; table: Table; noteId?: string; noteTitle: string; local: boolean };

export const newField = (column: string): FormField => ({ column, label: '', hint: '', required: false, today: false });
export const newForm = (): TableForm => ({ description: '', button: '', accent: 'theme', fields: [] });

export function readForm(media: Media) {
  try {
    const form: TableForm = { ...newForm(), ...JSON.parse(media.text ?? '{}') };
    if (validForm(form)) return form;
  } catch {
    // The block can still be removed.
  }
}

export function validForm(form: TableForm) {
  return (form.table == null ? form.fields?.length === 0 : validId(form.table))
    && typeof form.button === 'string' && (!form.button || validLabel(form.button))
    && typeof form.description === 'string' && Array.from(form.description).length <= maxCell
    && accents.includes(form.accent) && Array.isArray(form.fields) && form.fields.length <= maxColumns
    && new Set(form.fields.map(field => field?.column)).size === form.fields.length
    && form.fields.every(field => field && validId(field.column) && typeof field.label === 'string'
      && (!field.label || validLabel(field.label)) && typeof field.hint === 'string' && validValue('text', field.hint)
      && typeof field.required === 'boolean' && typeof field.today === 'boolean');
}

export function tableSources(draft: Draft, notes: Note[], hidden: boolean): TableSource[] {
  const sources: TableSource[] = [];
  const add = (note: Draft, local: boolean) => {
    const markers = new Set(note.body.split('\n').map(line => line.trim()));
    for (const media of note.media) {
      if (media.kind !== 'table' || !markers.has(`!{${media.id}}`)) continue;
      const table = readTable(media.text);
      if (table) sources.push({ media, table, noteId: note.id, noteTitle: note.title, local });
    }
  };
  add(draft, true);
  notes.forEach(note => {
    if (draft.id !== note.id && draft.bookId === note.bookId && hidden === note.hidden && !note.inbox && !note.conflictOf) add(note, false);
  });
  const counts = new Map<string, number>();
  sources.forEach(({ media }) => counts.set(media.id, (counts.get(media.id) ?? 0) + 1));
  return sources.filter(({ media }) => counts.get(media.id) === 1);
}

export function responseError(table: Table, form: TableForm, row: TableRow) {
  if (table.rows.length >= maxRows) return 'full';
  const columns = new Map(table.columns.map(column => [column.id, column]));
  if (form.fields.some(field => field.required && !columns.has(field.column))) return 'schema';
  if (form.fields.some(field => field.required && !row.cells[field.column])) return 'required';
  if (!Object.keys(row.cells).length) return 'empty';
  if (Object.entries(row.cells).some(([id, value]) => {
    const column = columns.get(id);
    return !column || !form.fields.some(field => field.column === id) || !validValue(column.kind, value)
      || (hasOptions(column.kind) && !column.options?.includes(value));
  })) return 'schema';
  if (Buffer.byteLength(JSON.stringify({ ...table, rows: [...table.rows, row] }), 'utf8') > maxBytes) return 'full';
}
