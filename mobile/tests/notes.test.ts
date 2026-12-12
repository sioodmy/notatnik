import assert from 'node:assert/strict';
import test from 'node:test';
import { expandSnapshot, isLocalAddress, mediaBytes, notesIn, redact, saveCommand, type Note, type Snapshot } from '../src/model';
import { caret, continueList, format, insert, insertBlock, mediaPattern, snippet, spans, toggleTask } from '../src/text';

const note: Note = {
  id: 'original', bookId: 'travel', revision: 'pinned', modified: 2, hidden: true, title: 'Kioto',
  body: '- [ ] Wstać @{2027-04-14|2w}\n!{a}\n- [x] Spakować torbę', emoji: '🌿',
  media: [{ id: 'a', kind: 'album', title: 'Sakura', files: [{ data: 'YQ==', mime: 'image/jpeg' }] }],
};

test('pairing accepts LAN and Tailscale addresses, not public hosts, URLs or privileged ports', () => {
  for (const value of ['192.168.1.2:43797', '10.0.0.4:1024', '172.31.4.2:65535', '100.64.0.12:43797', '[fd7a:115c:a1e0::1]:43797', '[fd12:3456:789a::2]:43797']) {
    assert.equal(isLocalAddress(value), true, value);
  }
  for (const value of ['10.0.0.1:80', '10.0.0.1:65536', '10.1.0.267:43797', '100.128.1.5:43797', '8.8.8.8:43797', 'localhost:43797', 'https://192.168.1.1:43797', '[fdab:::2]:43797', '[fd12::1:]:43797']) {
    assert.equal(isLocalAddress(value), false, value);
  }
});

test('preview checks modify one row, retaining anchors, revision and media', () => {
  const body = toggleTask(note.body, 0);
  assert.equal(body, '- [x] Wstać @{2027-04-14|2w}\n!{a}\n- [x] Spakować torbę');
  assert.equal(toggleTask(body, 0), note.body);
  assert.equal(toggleTask(body, 1), body);
  const command = saveCommand({ ...note, body });
  assert.deepEqual(command, {
    op: 'saveNote', bookId: 'travel', id: 'original', revision: 'pinned', body, title: 'Kioto', emoji: '🌿', media: note.media,
  });
  assert.ok(!('hidden' in command));
  assert.ok(!('modified' in command));
});

test('enter continues lists without propagating checked state and exits empty items', () => {
  assert.equal(continueList('- [x] Start', '- [x] Start\n'), '- [x] Start\n- [ ] ');
  assert.equal(continueList('A\n- ', 'A\n- \n'), 'A\n');
  assert.equal(continueList('## Title', '## Title\n'), '## Title\n');
  assert.equal(continueList('- Row', '- Row\nDwie\n'), '- Row\nDwie\n');
});

test('agenda and search labels strip markup without altering source text', () => {
  const source = '- [ ] **Kioto** @{2027-04-14|2w}';
  assert.equal(snippet(source, 'pl', true), '○ Kioto ↻ 2w');
  assert.match(snippet(source, 'en'), /Kioto 14 Apr ↻ 2w/);
});

test('new notes omit update-only IDs and preserve zero-length input', () => {
  assert.deepEqual(saveCommand({ bookId: 'b', body: '', media: [], title: '', emoji: '' }), {
    op: 'saveNote', bookId: 'b', body: '', media: [], title: '', emoji: '',
  });
});

test('manual book order is independent of All and locking instantly redacts hidden rows', () => {
  const other = { ...note, hidden: false, bookId: 'other', id: 'other' };
  const recent = { ...note, hidden: false, id: 'recent', modified: 10 };
  const snapshot: Snapshot = {
    settings: { language: 'pl', theme: 'light', sleepDays: 30 },
    books: [{ id: 'travel', color: '#123456', name: 'Travel', connected: true, protected: true, unlocked: true, readOnly: false }],
    notes: [note, other, recent],
  };
  assert.deepEqual(notesIn(snapshot.notes), [recent, note, other]);
  assert.deepEqual(notesIn(snapshot.notes, 'travel'), [note, recent]);
  const locked = redact(snapshot);
  assert.equal(locked.books[0].unlocked, false);
  assert.deepEqual(locked.notes, [other, recent]);
  assert.equal(snapshot.books[0].unlocked, true);
});

test('formatting toggles inline and block styles at UTF-16 selection offsets', () => {
  const line = '🌿 Plan';
  const range = { start: 3, end: line.length };
  const changed = format(line, range, '**');
  assert.equal(changed.text, '🌿 **Plan**');
  assert.deepEqual(format(changed.text, changed.selection, '**'), { text: line, selection: range });
  assert.deepEqual(format('A\n- [x] task', caret(8), '## '), { text: 'A\n## task', selection: caret(5) });
  assert.deepEqual(format('', caret(0), '~~'), { text: '~~~~', selection: caret(2) });
  assert.equal(format('## Water', caret(4), '- [ ] ').text, '- [ ] Water');
});

test('date editing targets the chosen occurrence rather than textually identical tags', () => {
  const line = '**A** @{2027-04-14} *B* ~~C~~ @{2027-04-14}';
  const tokens = spans(line);
  assert.deepEqual(tokens.filter(item => item.style).map(item => item.style), ['bold', 'italic', 'strike']);
  const dates = tokens.filter(item => item.tag);
  assert.equal(dates.length, 2);
  assert.equal(insert(line, dates[1], '@{2027-05-01|3d}').text, '**A** @{2027-04-14} *B* ~~C~~ @{2027-05-01|3d}');
  assert.equal(spans('@{2027-02-29}')[0].tag, undefined);
});

test('media are standalone blocks and size estimates count decoded bytes', () => {
  const value = insertBlock('ab', caret(1), 'photo-1');
  assert.equal(value.text, 'a\n!{photo-1}\nb');
  assert.equal(mediaPattern.exec(value.text.split('\n')[1])?.[1], 'photo-1');
  assert.equal(insertBlock('a\nb', caret(2), 'abc').text, 'a\n!{abc}\nb');
  assert.equal(mediaBytes(note.media), 1);
  assert.equal(mediaBytes([{ ...note.media[0], files: ['YWI=', 'YWJj'].map(data => ({ data, mime: 'image/jpeg' })) }]), 5);
});

test('incremental hydration keeps note and attachment identities and accounts for thumbnail storage', () => {
  const snapshot: Snapshot = {settings:{language:'pl',theme:'light',sleepDays:7},books:[],notes:[note]};
  const update = expandSnapshot({...snapshot, notes:[0,{...note,id:'edited',media:0}]},snapshot);
  assert.equal(update.notes[0], note);
  assert.equal(update.notes[1].media, note.media);
  assert.equal(mediaBytes([{...note.media[0],files:[{mime:'image/jpeg',data:'YQ==',preview:'YQ=='}]}]),2);
  assert.throws(() => expandSnapshot({...snapshot,notes:[4]},snapshot));
});
