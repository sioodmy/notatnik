import assert from 'node:assert/strict';
import test from 'node:test';
import {
  buildSystemPrompt,
  cleanForSpeech,
  cleanWhisperTranscript,
  computeEnvelope,
  humanToolLabel,
  normalizeGemma3Messages,
  parseGemmaFallback,
  splitSpeechChunks,
} from '../src/aiHelpers';

test('Piper speech cleaner strips Markdown and splits responsive sentence chunks', () => {
  const md = '### Czwartek\n- [ ] **Dentysta** o 14:00\n- Kupić `mleko` i [chleb](https://example.com)!\n```ts\nconst x = 1;\n```\nGotowe.';
  const clean = cleanForSpeech(md);
  assert.ok(clean.includes('Dentysta o 14:00'));
  assert.ok(!clean.includes('**'));
  assert.ok(!clean.includes('const x'));
  const chunks = splitSpeechChunks(md);
  assert.ok(chunks.length >= 2);
});

test('Whisper transcript cleaner removes timestamps and blank audio markers', () => {
  const raw = '[00:00:00.000 --> 00:00:02.000]  Pamiętaj o spotkaniu.\n[BLANK_AUDIO]\n[00:00:02.000 --> 00:00:04.000] O 15 w czwartek.';
  assert.equal(cleanWhisperTranscript(raw), 'Pamiętaj o spotkaniu. O 15 w czwartek.');
});

test('Audio RMS envelope extracts 30Hz amplitude frames and accurate duration', () => {
  const rate = 22050;
  const samples = Array.from({ length: rate }, (_, i) => Math.sin((i / rate) * Math.PI * 2 * 440) * 0.4);
  const { envelope, durationSecs } = computeEnvelope(samples, rate);
  assert.ok(durationSecs > 0.99 && durationSecs < 1.01);
  assert.ok(envelope.length >= 28 && envelope.length <= 32);
  assert.ok(envelope.every(v => v > 0.3 && v <= 1));
});

test('Gemma 3 parser extracts thoughts, JSON tool calls, and legacy tags', () => {
  const g3 = '<thought>Sprawdzam kalendarz.</thought><tool_call>{"name":"get_calendar_events","arguments":{"from_date":"2026-12-17","to_date":"2026-12-17"}}</tool_call>';
  const parsedG3 = parseGemmaFallback(g3);
  assert.equal(parsedG3.text, '');
  assert.equal(parsedG3.reasoning, 'Sprawdzam kalendarz.');
  assert.equal(parsedG3.toolCalls.length, 1);
  assert.equal(parsedG3.toolCalls[0].function.name, 'get_calendar_events');
  assert.deepEqual(JSON.parse(parsedG3.toolCalls[0].function.arguments), {
    from_date: '2026-12-17',
    to_date: '2026-12-17',
  });

  const legacy = '<|thought|>Szukam zdjęć z Krakowa.<|/thought|><|tool_call>call:find_media{kind:<|"|>album<|"|>,query:<|"|>Kraków<|"|>}<tool_call|>';
  const parsed = parseGemmaFallback(legacy);
  assert.equal(parsed.text, '');
  assert.equal(parsed.reasoning, 'Szukam zdjęć z Krakowa.');
  assert.equal(parsed.toolCalls.length, 1);
  assert.equal(parsed.toolCalls[0].function.name, 'find_media');
  assert.deepEqual(JSON.parse(parsed.toolCalls[0].function.arguments), { kind: 'album', query: 'Kraków' });
});

test('Gemma 3 message normalizer enforces strict user/assistant alternation', () => {
  const norm = normalizeGemma3Messages([
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'co w czwartek?' },
    { role: 'assistant', content: '<tool_call>{"name":"get_calendar_events","arguments":{}}</tool_call>' },
    { role: 'tool', name: 'get_calendar_events', content: '{"events":[]}' },
    { role: 'tool', name: 'search_notes', content: '{"notes":[]}' },
  ]);
  assert.equal(norm.length, 4);
  assert.equal(norm[0].role, 'system');
  assert.equal(norm[1].role, 'user');
  assert.equal(norm[2].role, 'assistant');
  assert.equal(norm[3].role, 'user');
  assert.ok(norm[3].content.includes('<tool_response name="get_calendar_events">'));
  assert.ok(norm[3].content.includes('<tool_response name="search_notes">'));
});

test('System prompt anchors 14 calendar days and switches cleanly into Sputnik voice mode', () => {
  const textPrompt = buildSystemPrompt('2026-12-14', 'Studia', false, false);
  assert.ok(textPrompt.includes('2026-12-14: poniedziałek (dziś)'));
  assert.ok(textPrompt.includes('2026-12-17: czwartek'));
  assert.ok(!textPrompt.includes('TRYB GŁOSOWY'));

  const voicePrompt = buildSystemPrompt('2026-12-14', undefined, false, true);
  assert.ok(voicePrompt.includes('TRYB GŁOSOWY (Sputnik)'));
  assert.ok(humanToolLabel('search_pdf', { query: 'umowa' }, false).includes('umowa'));
});
