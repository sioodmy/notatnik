import assert from 'node:assert/strict';
import test from 'node:test';
import { newField, newForm, readForm, responseError, tableSources } from '../src/formData';
import type { Media, Note } from '../src/model';
import { normalizeInput, readTable, replaceColumn, setCell, setSummary, summaryValue, type Table } from '../src/tableData';

const table: Table = {
  columns: [
    { id: 'mood', title: 'Mood', kind: 'rating' },
    { id: 'cost', title: 'Cost', kind: 'number' },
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

  const withCost = setCell(parsed, 'entry', 'cost', ' -12345678901234567890,50 ');
  assert.equal(withCost.rows[0].cells.cost, '-12345678901234567890.50');
  assert.equal(setCell(withCost, 'entry', 'cost', '0').rows[0].cells.cost, '0');
  assert.equal(setCell(withCost, 'entry', 'cost', '10x').rows[0].cells.cost, '-12345678901234567890.50');
  const costColumn = parsed.columns.find(column => column.id === 'cost')!;
  const textTable = replaceColumn(withCost, { ...costColumn, kind: 'text' });
  assert.equal(replaceColumn(setCell(textTable, 'entry', 'cost', '15,25'), costColumn).rows[0].cells.cost, '15.25');
  const invalidTable = setCell(textTable, 'entry', 'cost', 'unpaid');
  assert.equal(replaceColumn(invalidTable, costColumn), invalidTable);

  const form = { ...newForm(), table: 'moods', fields: [
    { ...newField('mood'), required: true }, newField('day'), newField('status'), newField('cost'),
  ] };
  const media: Media = { id: 'form', kind: 'form', title: 'Mood check-in', files: [], text: JSON.stringify(form) };
  assert.deepEqual(readForm(media), form);
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { day: '2028-02-29' } }), 'required');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', status: 'Removed' } }), 'schema');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', day: '2027-02-29' } }), 'schema');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', cost: '1.2.3' } }), 'schema');
  const cost = normalizeInput('number', '-12,50');
  assert.equal(responseError(parsed, form, { id: 'reply', cells: { mood: '2.5', day: '2028-02-29', status: 'Rested', cost } }), undefined);
});

test('column summaries preserve exact decimals, omit blanks and include zero', () => {
  const cost = { id: 'cost', title: 'Cost', kind: 'number', summary: 'sum' } as const;
  const mood = { id: 'mood', title: 'Mood', kind: 'rating', summary: 'average' } as const;
  const items: Table = {
    columns: [cost, mood],
    rows: [
      { id: 'first', cells: { cost: '9007199254740993.10', mood: '2.5' } },
      { id: 'second', cells: { cost: '-9007199254740993.09', mood: '4' } },
      { id: 'blank', cells: {} },
      { id: 'zero', cells: { cost: '0' } },
    ],
  };
  assert.equal(summaryValue(cost, items.rows), '0.01');
  assert.equal(summaryValue(cost, items.rows.slice(0, 1)), '9007199254740993.10');
  assert.equal(summaryValue({ ...cost, summary: 'count' }, items.rows), '3');
  assert.equal(summaryValue({ ...cost, summary: 'min' }, items.rows), '-9007199254740993.09');
  assert.equal(summaryValue({ ...cost, summary: 'max' }, items.rows), '9007199254740993.10');
  assert.equal(summaryValue(mood, items.rows), '3.25');
  assert.equal(summaryValue(mood, items.rows.slice(2)), undefined);
  assert.equal(summaryValue({ ...mood, summary: 'count' }, items.rows.slice(2)), '0');
  const renamed = replaceColumn(items, { ...cost, title: 'Expenses', summary: undefined });
  assert.equal(renamed.columns[0].summary, 'sum');
  assert.equal(replaceColumn(renamed, { ...cost, kind: 'text' }).columns[0].summary, undefined);
  assert.equal(readTable(JSON.stringify(setSummary(items, 'cost', 'max')))?.columns[0].summary, 'max');
});
