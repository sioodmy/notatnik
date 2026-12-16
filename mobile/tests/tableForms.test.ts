import assert from 'node:assert/strict';
import test from 'node:test';
import { newField, newForm, readForm, responseError, tableSources } from '../src/formData';
import type { Media, Note } from '../src/model';
import { readTable, setCell, type Table } from '../src/tableData';

const table: Table = {
  columns: [
    { id: 'mood', title: 'Mood', kind: 'rating' },
    { id: 'day', title: 'Day', kind: 'date' },
    { id: 'status', title: 'Status', kind: 'status', options: ['Rested'] },
  ],
  rows: [{ id: 'entry', cells: { mood: '2.5', day: '2028-02-29' } }],
};
const tableMedia: Media = { id: 'moods', kind: 'table', title: 'Mood log', files: [], text: JSON.stringify(table) };
const note: Note = {
  id: 'data', bookId: 'journal', revision: 'one', title: 'Data', body: 'Data\n\t!{moods}', emoji: '',
  hidden: false, modified: 0, media: [tableMedia],
};

test('a form discovers placed tables in its own notebook and vault scope', () => {
  const draft = { ...note, id: 'form-note', body: '!{form}', media: [] };
  const notes = [
    note, { ...note, id: 'other', bookId: 'outside' },
    { ...note, id: 'unplaced', body: '' }, { ...note, id: 'conflict', conflictOf: note.id },
    { ...note, id: 'hidden', hidden: true },
  ];
  assert.deepEqual(tableSources(draft, notes, false).map(source => source.noteId), ['data']);
  assert.deepEqual(tableSources(draft, notes, true).map(source => source.noteId), ['hidden']);
});

test('half-star values round trip and forms reject stale choices and missing required answers', () => {
  const parsed = readTable(tableMedia.text)!;
  assert.equal(parsed.rows[0].cells.mood, '2.5');
  assert.equal(setCell(parsed, 'entry', 'mood', '2.25').rows[0].cells.mood, '2.5');
  assert.equal(setCell(parsed, 'entry', 'mood', '3.5').rows[0].cells.mood, '3.5');

  const form = { ...newForm(), table: 'moods', fields: [
    { ...newField('mood'), required: true }, newField('day'), newField('status'),
  ] };
  const media: Media = { id: 'form', kind: 'form', title: 'Mood check-in', files: [], text: JSON.stringify(form) };
  assert.deepEqual(readForm(media), form);
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { day: '2028-02-29' } }), 'required');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', status: 'Removed' } }), 'schema');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', day: '2027-02-29' } }), 'schema');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', day: '2028-02-29', status: 'Rested' } }), undefined);
});
