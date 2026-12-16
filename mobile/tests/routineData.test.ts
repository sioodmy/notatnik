import assert from 'node:assert/strict';
import test from 'node:test';
import type { Media, Note, Routine } from '../src/model';
import { placedRoutines } from '../src/routineData';

test('Today includes placed routines from every visible notebook and ignores detached media', () => {
  const routine: Routine = {
    id: 'routine', title: 'Rano', items: [{ id: 'item', since: '2026-12-01', label: 'Woda' }],
    checks: { '2026-12-16': ['item'] },
  };
  const media: Media = { id: 'widget', title: routine.title, kind: 'routine', files: [], text: JSON.stringify(routine) };
  const note: Note = {
    id: 'first', bookId: 'personal', revision: 'r1', title: 'Poranek', emoji: '',
    modified: 0, hidden: false, body: 'Plan\n\t!{widget}', media: [media],
  };
  const rows = placedRoutines([
    note,
    { ...note, id: 'second', bookId: 'work', body: '!{widget}' },
    { ...note, id: 'detached', body: 'Bez widgetu' },
  ]);
  assert.deepEqual(rows.map(row => [row.note.bookId, row.line]), [['personal', 2], ['work', 1]]);
  assert.deepEqual(rows[1].routine.checks, routine.checks);
});
