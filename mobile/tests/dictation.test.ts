import { test } from 'node:test';
import { deepEqual, equal } from 'node:assert/strict';
import { DictationChunks } from '../src/dictationAudio';
import { insertRichTextAt, parseBlockLine, serializeBlock } from '../src/richText';

test('dictation emits short phrases before stop and flushes the remaining speech once', () => {
  const audio = new DictationChunks();
  equal(audio.push(new Int16Array(32_000)).length, 0);
  equal(audio.push(new Int16Array(12_800).fill(2_000)).length, 0);
  const first = audio.push(new Int16Array(4_800)).map(chunk => new Float32Array(chunk));
  equal(first.length, 1);
  equal(first[0].filter(value => value === 2000 / 32768).length, 12_800);
  const tail = audio.push(new Int16Array(3_213).fill(1_000), true).map(chunk => new Float32Array(chunk));
  equal(tail.length, 1);
  equal(tail[0].length, 3_213);
  equal(audio.push(new Int16Array(), true).length, 0);
});

test('dictation inserts raw chunks in place, keeping punctuation and spacing', () => {
  const block = parseBlockLine('Początek koniec');
  if (block.type !== 'text') throw new Error('Expected a text block');
  const first = insertRichTextAt(block, { start: 8, end: 8 }, 'jeden', 'pl', true);
  const second = insertRichTextAt(first.block, { start: first.caretOffset, end: first.caretOffset }, ', dwa', 'pl', true);
  deepEqual(serializeBlock(second.block), 'Początek jeden, dwa koniec');
});
