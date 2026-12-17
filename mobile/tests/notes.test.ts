import assert from 'node:assert/strict';
import test from 'node:test';
import { formulaMarkup } from '../src/formulaMarkup';
import { expandSnapshot, isLocalAddress, mediaBytes, notesIn, redact, saveCommand, type Note, type Snapshot } from '../src/model';
import { caret, cleanWhisperTranscript, continueList, format, insert, insertBlock, mediaPattern, polishCountForm, snippet, spans, toggleTask } from '../src/text';
import {
  applyDateToBlock,
  applyMultilineChange,
  applyVisibleEdit,
  formatDatePill,
  insertRichTextAt,
  marksAtSelection,
  parseBlockLine,
  parseDocument,
  parseInlineRuns,
  projectBlock,
  serializeBlock,
  serializeDocument,
  serializeInlineRuns,
  splitBlockOnEnter,
  toggleBlockKind,
  toggleInlineMark,
  type TextBlock,
} from '../src/richText';
import {
  daysUntilCleanup,
  effectiveCleanupDays,
  findTextMatches,
  formatDuration,
  parseTranscriptSegments,
  previewExcerpt,
  wordCount,
} from '../src/transcript';

const note: Note = {
  id: 'original', bookId: 'travel', revision: 'pinned', modified: 2, hidden: true, title: 'Kioto',
  body: '- [ ] Wstać @{2027-04-14|2w}\n!{a}\n- [x] Spakować torbę', emoji: '🌿',
  media: [{ id: 'a', kind: 'album', title: 'Sakura', files: [{ data: 'YQ==', mime: 'image/jpeg' }] }],
};

test('accepting a date suggestion keeps punctuation and surrounding marks intact', () => {
  const block = parseBlockLine('**📌** (w przyszłą *środę*), rano.') as TextBlock;
  const text = projectBlock(block.runs, 'pl').text;
  const range = { start: text.indexOf('w przyszłą'), end: text.indexOf(')') };
  const result = applyDateToBlock(block, range, { date: '2026-12-23' }, 'pl', true);
  assert.equal(serializeInlineRuns(result.block.runs), '**📌** (@{2026-12-23}), rano.');
});

test('Polish media captions handle singular, few and teen plurals', () => {
  const counts = [0, 1, 2, 4, 5, 12, 14, 21, 22, 24, 112, 124];
  assert.deepEqual(counts.map(n => polishCountForm(n, 'zdjęcie', 'zdjęcia', 'zdjęć')), [
    'zdjęć', 'zdjęcie', 'zdjęcia', 'zdjęcia', 'zdjęć', 'zdjęć',
    'zdjęć', 'zdjęć', 'zdjęcia', 'zdjęcia', 'zdjęć', 'zdjęcia',
  ]);
});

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

test('richText round-trips nested bold, italic, strikethrough, dates, lists and media without raw syntax', () => {
  const doc = [
    '## **Plan** na *wakacje* ~~2026~~',
    '- ***Pogrubiona kursywa*** i **część *kursywą***',
    '- [ ] Zarezerwować lot @{2027-04-14|2w} wcześnie',
    '- [x] Spakować **~~stary~~** paszport',
    '!{album-1}',
    'Równanie 2 * 3 + 4 * 5 = 26',
  ].join('\n');
  const blocks = parseDocument(doc);
  assert.equal(blocks.length, 6);
  assert.equal(blocks[0].type, 'text');
  assert.equal((blocks[0] as TextBlock).kind, 'heading');
  assert.equal((blocks[1] as TextBlock).kind, 'bullet');
  assert.equal((blocks[2] as TextBlock).kind, 'task');
  assert.equal((blocks[2] as TextBlock).checked, false);
  assert.equal((blocks[3] as TextBlock).checked, true);
  assert.equal(blocks[4].type, 'media');
  assert.equal(projectBlock((blocks[5] as TextBlock).runs, 'pl').text, 'Równanie 2 * 3 + 4 * 5 = 26');

  // Re-serialize and re-parse must produce identical semantic runs
  const serialized = serializeDocument(blocks);
  const reparsed = parseDocument(serialized);
  assert.deepEqual(
    reparsed.map(b => (b.type === 'text' ? { kind: b.kind, checked: b.checked, runs: b.runs } : { mediaId: b.mediaId })),
    blocks.map(b => (b.type === 'text' ? { kind: b.kind, checked: b.checked, runs: b.runs } : { mediaId: b.mediaId })),
  );

  // Every combination of adjacent marks round-trips losslessly
  const combos = [
    [
      { type: 'text' as const, text: 'a', marks: { bold: true } },
      { type: 'text' as const, text: 'b', marks: { italic: true } },
    ],
    [
      { type: 'text' as const, text: 'a', marks: { italic: true } },
      { type: 'text' as const, text: 'b', marks: { bold: true } },
    ],
    [
      { type: 'text' as const, text: 'a', marks: { bold: true, italic: true } },
      { type: 'text' as const, text: 'b', marks: { italic: true } },
    ],
    [
      { type: 'text' as const, text: 'a', marks: { italic: true } },
      { type: 'text' as const, text: 'b', marks: { bold: true, italic: true } },
    ],
    [
      { type: 'text' as const, text: 'a', marks: { bold: true, strike: true } },
      { type: 'text' as const, text: 'b', marks: { bold: true } },
    ],
    [
      { type: 'text' as const, text: 'a', marks: { bold: true } },
      { type: 'text' as const, text: 'b', marks: { bold: true, strike: true } },
    ],
  ];
  for (const runs of combos) {
    const md = serializeInlineRuns(runs);
    assert.deepEqual(parseInlineRuns(md), runs, `round-trip failed for ${md}`);
  }
});

test('richText editing converts typed markdown shortcuts, protects atomic dates, and toggles marks cleanly', () => {
  // Block prefix shortcuts
  let block = parseBlockLine('') as TextBlock;
  let edit = applyVisibleEdit(block, '## ', 'pl', caret(0));
  assert.equal(edit.block.kind, 'heading');
  assert.equal(projectBlock(edit.block.runs, 'pl').text, '');

  block = parseBlockLine('') as TextBlock;
  edit = applyVisibleEdit(block, '- [ ] ', 'pl', caret(0));
  assert.equal(edit.block.kind, 'task');
  assert.equal(edit.block.checked, false);

  block = parseBlockLine('') as TextBlock;
  edit = applyVisibleEdit(block, '- ', 'pl', caret(0));
  assert.equal(edit.block.kind, 'bullet');

  // Inline auto-conversion: typing final '*' of **ważne** converts immediately without raw asterisks
  block = parseBlockLine('To jest **ważne*') as TextBlock;
  edit = applyVisibleEdit(block, 'To jest **ważne**', 'pl', caret(16));
  assert.equal(projectBlock(edit.block.runs, 'pl').text, 'To jest ważne');
  assert.equal(serializeInlineRuns(edit.block.runs), 'To jest **ważne**');
  assert.equal(edit.clearPending, true);

  // Single-line paste of markdown also converts cleanly
  block = parseBlockLine('To jest ') as TextBlock;
  edit = applyVisibleEdit(block, 'To jest **ważne**', 'pl', caret(8));
  assert.equal(projectBlock(edit.block.runs, 'pl').text, 'To jest ważne');
  assert.equal(serializeInlineRuns(edit.block.runs), 'To jest **ważne**');
  assert.equal(edit.clearPending, true);

  // Toggling bold + italic on a selection
  let styled = toggleInlineMark(parseBlockLine('Hello world') as TextBlock, { start: 0, end: 5 }, 'bold', 'en');
  styled = toggleInlineMark(styled, { start: 0, end: 5 }, 'italic', 'en');
  assert.equal(serializeInlineRuns(styled.runs), '***Hello*** world');
  assert.deepEqual(marksAtSelection(styled.runs, { start: 0, end: 5 }, 'en'), { bold: true, italic: true });
  styled = toggleInlineMark(styled, { start: 0, end: 5 }, 'bold', 'en');
  assert.equal(serializeInlineRuns(styled.runs), '*Hello* world');

  // Toggle block kinds cleanly
  const h = toggleBlockKind(styled, 'heading');
  assert.equal(h.kind, 'heading');
  assert.equal(toggleBlockKind(h, 'heading').kind, 'paragraph');

  // Atomic date insertion, editing, and deletion
  const dateBlock = parseBlockLine('Spotkanie') as TextBlock;
  const withDate = applyDateToBlock(dateBlock, caret(9), { date: '2027-04-14', rhythm: { every: 2, unit: 'w' } }, 'en');
  const pill = formatDatePill({ date: '2027-04-14', rhythm: { every: 2, unit: 'w' } }, 'en');
  const visibleWithDate = projectBlock(withDate.block.runs, 'en').text;
  assert.ok(visibleWithDate.includes(pill));
  assert.ok(!visibleWithDate.includes('@{'));
  // Backspace touching the last char of the date pill removes the ENTIRE date pill atomically
  const pillStart = visibleWithDate.indexOf(pill);
  const afterDel = applyVisibleEdit(
    withDate.block,
    visibleWithDate.slice(0, pillStart + pill.length - 1) + visibleWithDate.slice(pillStart + pill.length),
    'en',
    caret(pillStart + pill.length),
  );
  assert.equal(afterDel.block.runs.some(r => r.type === 'date'), false);
});

test('richText Enter splitting and multiline paste never expose raw markdown', () => {
  const task = parseBlockLine('- [x] **Pierwsze** drugie') as TextBlock;
  const split = splitBlockOnEnter(task, 9, 'pl');
  assert.equal(split.blocks.length, 2);
  assert.equal(split.blocks[0].checked, true);
  assert.equal(split.blocks[1].kind, 'task');
  assert.equal(split.blocks[1].checked, false);
  assert.equal(projectBlock(split.blocks[0].runs, 'pl').text, 'Pierwsze ');
  assert.equal(projectBlock(split.blocks[1].runs, 'pl').text, 'drugie');

  // Enter on empty bullet exits list
  const emptyBullet = parseBlockLine('- ') as TextBlock;
  const exited = splitBlockOnEnter(emptyBullet, 0, 'pl');
  assert.equal(exited.blocks.length, 1);
  assert.equal(exited.blocks[0].kind, 'paragraph');

  // Multiline paste parses markdown into clean blocks
  const base = parseBlockLine('') as TextBlock;
  const pasted = applyMultilineChange(base, '## Tytuł\n- **Punkt**', 'pl', caret(0));
  assert.equal(pasted.blocks.length, 2);
  assert.equal((pasted.blocks[0] as TextBlock).kind, 'heading');
  assert.equal(projectBlock((pasted.blocks[0] as TextBlock).runs, 'pl').text, 'Tytuł');
  assert.equal((pasted.blocks[1] as TextBlock).kind, 'bullet');
  assert.equal(projectBlock((pasted.blocks[1] as TextBlock).runs, 'pl').text, 'Punkt');
});

test('Whisper transcript cleaner removes timestamps and blank audio markers', () => {
  const raw = '[00:00:00.000 --> 00:00:02.000]  Pamiętaj o spotkaniu.\n[BLANK_AUDIO]\n[00:00:02.000 --> 00:00:04.000] O 15 w czwartek.';
  assert.equal(cleanWhisperTranscript(raw), 'Pamiętaj o spotkaniu. O 15 w czwartek.');
});

test('transcript parser, Polish/regex grep, preview excerpt and retention helpers work on long lectures', () => {
  const lecture = [
    '[00:00] Dzisiaj omawiamy drzewa czerwono-czarne i żółte liście.',
    '[04:15] Egzamin odbędzie się @{2027-06-18} w auli B.',
    '[1:05:30] Podsumowanie algorytmu Dijkstry w Łodzi.',
  ].join('\n');

  const segs = parseTranscriptSegments(lecture);
  assert.equal(segs.length, 3);
  assert.equal(segs[0].timeSecs, 0);
  assert.equal(segs[1].timeSecs, 255);
  assert.equal(segs[1].timeLabel, '4:15');
  assert.equal(segs[2].timeSecs, 3930);
  assert.equal(segs[2].timeLabel, '1:05:30');
  assert.equal(formatDuration(3930), '1:05:30');

  // Polish diacritic folding matches 'zolte' -> 'żółte' and 'lodzi' -> 'Łodzi'
  const hit1 = findTextMatches(segs[0].text, 'zolte');
  assert.equal(hit1.length, 1);
  assert.equal(segs[0].text.slice(hit1[0].start, hit1[0].end), 'żółte');

  const hit2 = findTextMatches(segs[2].text, 'lodzi');
  assert.equal(hit2.length, 1);
  assert.equal(segs[2].text.slice(hit2[0].start, hit2[0].end), 'Łodzi');

  // Regex grep mode
  const reHits = findTextMatches(segs[0].text, 're:czerwono-[a-z]+');
  assert.equal(reHits.length, 1);
  assert.equal(segs[0].text.slice(reHits[0].start, reHits[0].end), 'czerwono-czarne');
  assert.deepEqual(findTextMatches(segs[0].text, 're:[invalid'), []);

  // Preview strips raw @[...] and [MM:SS]
  const excerpt = previewExcerpt(lecture, 'pl', 180);
  assert.ok(!excerpt.includes('[00:00]'));
  assert.ok(!excerpt.includes('@{'));
  assert.ok(wordCount(lecture) >= 15);

  // Retention rules
  const mb = 1024 * 1024;
  assert.equal(effectiveCleanupDays('keep', 30, 5, 10 * mb), null);
  assert.equal(effectiveCleanupDays('auto7', 0, 5, 100), 7);
  assert.equal(effectiveCleanupDays(undefined, 30, 5, 2 * mb), null);
  assert.equal(effectiveCleanupDays(undefined, 30, 5, 6 * mb), 30);
  assert.equal(daysUntilCleanup(0, 0, 30, 12 * 86_400_000), 18);
});

test('insertRichTextAt turns pasted date tags into live Date Pills with smart spacing', () => {
  const base = parseBlockLine('Lista:') as TextBlock;
  const { block, caretOffset } = insertRichTextAt(
    base,
    caret(6),
    '@{2026-12-15} trzeba kupić masło',
    'pl',
  );
  const projected = projectBlock(block.runs, 'pl');
  assert.ok(!projected.text.includes('@{'));
  assert.equal(block.runs.some(r => r.type === 'date' && r.tag.date === '2026-12-15'), true);
  assert.equal(serializeInlineRuns(block.runs), 'Lista: @{2026-12-15} trzeba kupić masło');
  assert.equal(caretOffset, projected.text.length);
});

test('inline formulas keep the original text and survive editing around them', () => {
  const expression = 'Sum[2*n^2, {n, 1, 3}] + \\[Alpha]';
  const first = parseBlockLine(`Pole ${formulaMarkup(expression)} jest stałe.`);
  assert.equal(first.type, 'text');
  if (first.type !== 'text') return;
  const { text, spans } = projectBlock(first.runs, 'pl');
  const formula = spans.find(span => span.type === 'formula')!;
  assert.equal(formula.text, expression);
  const updated = applyVisibleEdit(first, 'To ' + text, 'pl', { start: 0, end: 0 }).block;
  assert.equal(serializeBlock(updated), `To Pole ${formulaMarkup(expression)} jest stałe.`);
});
