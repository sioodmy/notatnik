import { linkMarkup, parseNoteLink, positionLink, resolvePosition } from '../src/noteLinks';
import assert from 'node:assert/strict';
import test from 'node:test';
import { headingChoices, resolveHeading } from '../src/headingChoices';
import { headingMarkup } from '../src/headingLinks';
import { moveCard } from '../src/kanbanData';
import { readDeck } from '../src/flashcardData';
import type { Note } from '../src/model';
import { applyNoteLink, applyVisibleEdit, hiddenBlocks, moveWidget, parseBlockLine, parseDocument, projectBlock, revealBlock, serializeBlock, serializeDocument, shiftBlockDepth, splitBlockOnEnter, swapWidgets, toggleDisclosure, toggleDisclosureStyle } from '../src/richText';
import { readSocialPreview, socialPreviewSource } from '../src/socialPreviews';

const draft: Note = {
  id: 'one', bookId: 'space', title: 'Dziennik', revision: '1', modified: 0,
  body: '## Żółty plan\nPierwszy akapit.\n## Żółty plan\nDrugi akapit.', emoji: '', media: [], hidden: false,
};

test('cards round-trip and legacy subnote links become ordinary links', () => {
  const position = positionLink('two', 2, 'zadania', 'Łódź | 10%');
  for (const link of [position, { ...position, preview: true }]) {
    const markup = linkMarkup(link);
    assert.deepEqual(parseNoteLink(markup)?.link, link);
    assert.equal(serializeDocument(parseDocument(`Zobacz ${markup}.\n`)), `Zobacz ${markup}.\n`);
  }
  for (const suffix of ['', '-card']) {
    const body = `Zobacz @^<subnote${suffix}|three|0||Szczegóły>.`;
    assert.equal(serializeDocument(parseDocument(body)), `Zobacz @^<note${suffix}|three|0||Szczegóły>.`);
  }
});

test('heading suggestions search one notebook and preview matching headings in context', () => {
  const other = { ...draft, id: 'two', title: 'Zespół', body: '## Łódź i zadania\n**Kontekst**\nSzczegóły\n## Następny' };
  const privateOtherBook = { ...other, id: 'three', bookId: 'outside' };
  const local = headingChoices(draft, [other], undefined, 'zolty-plan', -1, 'Bez tytułu', 'pl');
  assert.deepEqual(local.map(choice => [choice.link.occurrence, choice.line]), [[0, 0], [1, 2]]);
  const found = headingChoices(draft, [other, privateOtherBook], 'zespol', 'lodz', -1, 'Bez tytułu', 'pl');
  assert.equal(found.length, 1);
  assert.equal(found[0].context, 'Kontekst Szczegóły');
  assert.deepEqual(resolveHeading(found[0].link, draft, [other], 'pl'), { local: false, line: 0 });
  assert.equal(resolveHeading(found[0].link, draft, [privateOtherBook], 'pl'), undefined);
});

test('toggle headings keep an indented scope and let a line leave it', () => {
  const body = '# Tytuł\n## Sekcja\n### Szczegóły\n- [>] Lista\n\t!{attachment}\n- Obok\n## Następna';
  const adoptedBody = '# Tytuł\n## [>] Sekcja\n\t### Szczegóły\n\t- [>] Lista\n\t\t!{attachment}\n\t- Obok\n## Następna';
  const blocks = parseDocument(body);
  const adopted = toggleDisclosure(blocks, 1);
  assert.equal(serializeDocument(adopted), adoptedBody);
  const closed = new Set([adopted[1].id, adopted[3].id]);
  assert.deepEqual(hiddenBlocks(adopted, closed), [undefined, undefined, adopted[1].id, adopted[1].id, adopted[1].id, adopted[1].id, undefined]);
  assert.equal(revealBlock(adopted, closed, 4).size, 0);
  assert.equal(serializeDocument(toggleDisclosure(adopted, 1)), body);
  const heading = adopted[2];
  if (heading.type !== 'text') throw new Error('Expected H3');
  assert.equal(serializeBlock(toggleDisclosureStyle(heading)), '\t### [>] Szczegóły');
  const flat = parseDocument('## [>] Sekcja\nAkapit\n## Dalej');
  assert.deepEqual(hiddenBlocks(flat, new Set([flat[0].id])), [undefined, undefined, undefined]);
  const toggle = flat[0];
  if (toggle.type !== 'text') throw new Error('Expected toggle');
  const { blocks: split } = splitBlockOnEnter(toggle, 6, 'pl');
  assert.equal(split[1].depth, 1);
  assert.equal(serializeDocument(shiftBlockDepth([split[0], split[1], ...flat.slice(1)], 1, true)),
    '## [>] Sekcja\n\nAkapit\n## Dalej');
  const note = { ...draft, body: adoptedBody };
  assert.deepEqual(headingChoices(note, [], undefined, 'sekcja', -1, 'Bez tytułu', 'pl').map(choice => choice.level), [2]);
});

test('widgets can be dropped into a new place or swapped', () => {
  const blocks = parseDocument('Akapit\n!{one}\nDalej\n!{two}');
  const moved = moveWidget(blocks, 'one', 0);
  assert.equal(serializeDocument(moved), '!{one}\nAkapit\nDalej\n!{two}');
  assert.equal(moveWidget(moved, 'one', 0), moved);
  assert.equal(serializeDocument(swapWidgets(moved, 'one', 'two')), '!{two}\nAkapit\nDalej\n!{one}');
  const nested = parseDocument('## [>] Sekcja\n\t!{one}\nPoza');
  assert.equal(serializeDocument(moveWidget(nested, 'one', 2)), '## [>] Sekcja\n!{one}\nPoza');
  assert.equal(serializeDocument(swapWidgets(parseDocument('!{one}\n\t!{two}'), 'one', 'two')), '!{two}\n\t!{one}');
});

test('Enter in a toggle list creates a child and outdent keeps its siblings in the list', () => {
  const [toggle, sibling] = parseDocument('- [>] Punkt\n- Obok');
  if (toggle.type !== 'text') throw new Error('Expected toggle list');
  const { blocks: split } = splitBlockOnEnter(toggle, 5, 'pl');
  assert.equal(split[1].depth, 1);
  const children = parseDocument('\tPierwszy\n\tDrugi');
  assert.equal(serializeDocument(shiftBlockDepth([toggle, ...children, sibling], 1, true)),
    '- [>] Punkt\n\tDrugi\nPierwszy\n- Obok');
});

test('clickable heading chips share a lossless spelling and edit atomically', () => {
  const link = { noteId: 'two', occurrence: 1, heading: 'Łódź | 50% *@ <r> ~$ 🐈' };
  const block = parseBlockLine('Patrz #lodz, proszę @{2026-12-28}.');
  assert.equal(block.type, 'text');
  if (block.type !== 'text') return;
  const inserted = applyNoteLink(block, { start: 6, end: 11 }, link, 'pl').block;
  const saved = serializeBlock(inserted);
  assert.equal(saved, `Patrz ${headingMarkup(link)}, proszę @{2026-12-28}.`);
  const restored = parseBlockLine(saved, block.id);
  assert.deepEqual(restored, inserted);
  const projection = projectBlock(inserted.runs, 'pl');
  const chip = projection.spans.find(span => span.type === 'link')!;
  const result = applyVisibleEdit(inserted, projection.text.slice(0, chip.end - 1) + projection.text.slice(chip.end),
    'pl', { start: chip.end, end: chip.end }, undefined);
  assert.equal(result.block.runs.some(run => run.type === 'link'), false);
  assert.equal(result.block.runs.some(run => run.type === 'date'), true);
});

test('moving a card preserves its canvas, date tag and heading links', () => {
  const card = { id: 'card', text: 'Sprawdź szkic', canvasId: 'canvas',
    dateTag: '@{2026-12-15|1w}',
    links: [{ noteId: 'two', occurrence: 0, heading: 'Plan' }] };
  const board = { columns: [{ id: 'a', title: 'Do zrobienia', cards: [card] }, { id: 'b', title: 'Gotowe', cards: [] }] };
  const moved = moveCard(board, 'a', 'card', 'b', 0);
  assert.deepEqual(moved.columns[0].cards, []);
  assert.equal(moved.columns[1].cards[0], card);
  assert.equal(board.columns[0].cards[0], card);
});

test('position links follow a paragraph that has moved and survive rich-text serialization', () => {
  const link = positionLink('two', 2, 'Łódź 🦊', 'Łódź | 50% *@ <r>');
  assert.equal(link.anchor, 'b91cb1fd');
  const source = parseBlockLine('Patrz tutaj.');
  assert.equal(source.type, 'text');
  if (source.type !== 'text') return;
  const { block } = applyNoteLink(source, { start: 6, end: 11 }, link, 'pl');
  const restored = parseBlockLine(serializeBlock(block), block.id);
  assert.deepEqual(restored, block);
  assert.equal(resolvePosition(link, `Wstęp\nNowy wiersz\nŁódź 🦊 ${linkMarkup(link)}`), 3);
});

test('pasting a URL creates an atomic chip with a short label and preserves its full destination', () => {
  const url = 'https://www.example.org/w%C4%99ze%C5%82/detail?a=1&b=%40#item';
  const empty = parseBlockLine('');
  if (empty.type !== 'text') return;
  const { block } = applyVisibleEdit(empty, url, 'pl');
  const run = block.runs[0];
  assert.deepEqual(run, { type: 'link', link: { kind: 'web', url } });
  assert.equal(projectBlock(block.runs, 'pl').text.trim(), '↗ example.org/węzeł');
  assert.deepEqual(parseBlockLine(serializeBlock(block), block.id), block);
});

test('social link mode round-trips independently of the visible text and URL', () => {
  const url = 'https://x.com/NASA/status/1546877352243859458?s=20';
  const expanded = { kind: 'web', url } as const;
  const compact = { ...expanded, compact: true };
  assert.equal(serializeBlock(parseBlockLine(`  ${url} `)), `  ${linkMarkup(expanded)} `);
  const body = `Przeczytaj ${linkMarkup(compact)} jutro.`;
  const saved = parseBlockLine(body);
  assert.equal(serializeBlock(saved), body);
  assert.equal(saved.type, 'text');
  if (saved.type !== 'text') return;
  assert.deepEqual(saved.runs[1], { type: 'link', link: compact });
  assert.equal(
    projectBlock(saved.runs, 'pl').text,
    projectBlock(saved.runs.map(run => run.type === 'link' ? { ...run, link: expanded } : run), 'pl').text,
  );
  assert.deepEqual(socialPreviewSource(compact), {
    provider: 'X / Twitter',
    endpoint: 'https://api.fxtwitter.com/2/status/1546877352243859458',
  });
  assert.equal(socialPreviewSource({ ...expanded, url: url.replace('x.com', 'x.com.example') }), undefined);
  assert.equal(readSocialPreview('X / Twitter', { status: {
    type: 'status', author: { name: 'NASA' },
    media: { photos: [
      { url: 'https://127.0.0.1/image.jpg' },
      { url: 'https://pbs.twimg.com/media/photo.jpg?name=orig' },
    ] },
  } })?.image, 'https://pbs.twimg.com/media/photo.jpg?name=medium');
});

test('flashcards load multiline text and reject duplicate or oversized cards', () => {
  const card = { id: 'one', front: 'Jak jest «źródło» po angielsku?', back: 'Source\n/soʊrs/' };
  const deck = { tone: 'mint', cards: [card] };
  assert.deepEqual(readDeck(JSON.stringify(deck)), deck);
  assert.deepEqual(readDeck('{"tone":"neutral","cards":[]}'), { tone: 'neutral', cards: [] });
  assert.equal(readDeck(JSON.stringify({ ...deck, cards: [card, card] })), undefined);
  assert.equal(readDeck(JSON.stringify({ ...deck, cards: [{ ...card, front: 'ą'.repeat(513) }] })), undefined);
  assert.equal(readDeck(JSON.stringify({ ...deck, cards: [{ ...card, back: ' \n ' }] })), undefined);
});
