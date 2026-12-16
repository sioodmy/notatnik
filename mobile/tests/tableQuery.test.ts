import test from 'node:test';
import assert from 'node:assert/strict';
import { applyVisibleEdit, parseBlockLine, projectBlock, resolveQueries, serializeBlock } from '../src/richText';
import { parseQuery, queryMarkup, queryResult, type TableQuery } from '../src/tableQuery';
import type { Table } from '../src/tableData';

const table: Table = {
  columns: [
    { id: 'amount', title: 'Kwota', kind: 'number' },
    { id: 'who', title: 'Kto', kind: 'select', options: ['Cecylia', 'Antek'] },
    { id: 'date', title: 'Data', kind: 'date' },
  ],
  rows: [
    { id: 'a', cells: { amount: '111', who: 'Cecylia', date: '2026-12-15' } },
    { id: 'b', cells: { amount: '20', who: 'Antek', date: '2026-12-09' } },
    { id: 'c', cells: { amount: '0.05', who: 'Cecylia', date: '2026-12-09' } },
    { id: 'd', cells: { amount: '40', who: 'Cecylia', date: '2026-12-08' } },
  ],
};
const q: TableQuery = {
  table: 'expenses', summary: 'sum', column: 'amount',
  filters: [
    { column: 'who', kind: 'select', op: 'is', value: 'Cecylia', end: '' },
    { column: 'date', kind: 'date', op: 'between', value: '2026-12-09', end: '2026-12-15' },
  ],
  prefix: 'Łącznie', suffix: 'zł', size: 'large', highlight: true,
};

test('live result filters the person and both inclusive calendar boundaries', () => {
  assert.deepEqual(queryResult(q, table, 'pl'), { label: 'Łącznie 111,05 zł', count: 2 });
  assert.equal(queryResult({ ...q, column: 'gone' }, table, 'pl'), undefined);
  assert.equal(queryResult(q, undefined, 'pl'), undefined);
  assert.equal(queryResult({ ...q, filters: [{ ...q.filters[1], end: '2026-12-01' }] }, table, 'pl'), undefined);
  assert.equal(queryResult({ ...q, summary: 'count' }, table, 'en')?.label, 'Łącznie 2 zł');
});

test('one atomic inline object survives serialization alongside markdown and can be deleted', () => {
  const token = queryMarkup(q);
  assert.deepEqual(parseQuery(token + ' more'), { query: q, length: token.length });
  assert.equal(parseQuery('@?{broken}'), undefined);
  const line = '**Razem** ' + token + '.';
  const block = parseBlockLine(line, 'row');
  assert.equal(block.type, 'text');
  assert.equal(serializeBlock(block), line);
  assert.equal(projectBlock(block.runs, 'pl').text, 'Razem ▦.');
  const result = applyVisibleEdit(block, 'Razem .', 'pl', { start: 7, end: 7 });
  assert.equal(serializeBlock(result.block), '**Razem** .');
});

test('a changing inline result never writes its value to the note', () => {
  const token = queryMarkup(q);
  const block = parseBlockLine(token, 'row');
  const media = { id: 'expenses', title: 'Wydatki', kind: 'table' as const, files: [] };
  const resolved = resolveQueries(block, [{ media, table, noteTitle: 'Dom', local: true }], 'pl');
  assert.equal(resolved.type, 'text');
  const { text } = projectBlock(resolved.runs, 'pl');
  assert.equal(text, 'Łącznie 111,05 zł');
  assert.equal(serializeBlock(resolved), token);
  const deleted = applyVisibleEdit(resolved, text.slice(0, -1), 'pl', { start: text.length, end: text.length });
  assert.equal(serializeBlock(deleted.block), '');
});
