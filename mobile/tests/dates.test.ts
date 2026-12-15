import assert from 'node:assert/strict';
import test from 'node:test';
import { advance, formatDate, monthDays, nextDates, parseTag, tagText, today } from '../src/dates';
import { extractTimesForDateRanges, extractTimesSkipping, formatTimeSpec, splitTextByTimeMatches } from '../src/timeNlp';

test('calendar uses the local civil day and starts its rows on Monday', () => {
  assert.equal(today(new Date(2027, 3, 14, 0, 5)), '2027-04-14');
  assert.equal(monthDays('2021-02').length, 28);
  const august = monthDays('2026-08');
  assert.equal(august.length, 42);
  assert.equal(august[5], '2026-08-01');
  assert.equal(august[35], '2026-08-31');
  assert.equal(august.filter(Boolean).length, 31);
  assert.equal(monthDays('2028-02').filter(Boolean).length, 29);
});

test('month-end recurrence clamps February without changing the original anchor', () => {
  assert.deepEqual(nextDates('2027-01-31', { every: 1, unit: 'm' }, '2027-01-31'), [
    '2027-02-28', '2027-03-31', '2027-04-30',
  ]);
  assert.deepEqual(nextDates('2027-01-31', { every: 1, unit: 'm' }, '2028-02-29'), [
    '2028-02-29', '2028-03-31', '2028-04-30',
  ]);
  assert.equal(advance('2027-01-31', { every: 1, unit: 'm' }, -1), '2026-12-31');
});

test('daily and weekly recurrences survive daylight saving transitions', () => {
  assert.equal(advance('2027-03-27', { every: 3, unit: 'd' }), '2027-03-30');
  assert.equal(advance('2027-10-25', { every: 2, unit: 'w' }), '2027-11-08');
  assert.deepEqual(nextDates('2027-03-27', { every: 3, unit: 'd' }, '2027-04-02'), [
    '2027-04-02', '2027-04-05', '2027-04-08',
  ]);
  assert.match(formatDate('2027-03-28', 'pl'), /28/);
});

test('tag grammar round-trips all presets, single dates, and 365-unit intervals', () => {
  for (const repeat of ['', '|1d', '|3d', '|1w', '|2w', '|1m', '|365m']) {
    const input = `@{2028-02-29${repeat}}`;
    const parsed = parseTag(input);
    assert.ok(parsed);
    assert.equal(tagText(parsed), input);
  }
  for (const bad of ['@{2027-02-29}', '@{2027-04-31}', '@{2027-13-10}', '@{2027-04-14|0d}', '@{2027-04-14|366w}', '@{2027-04-14|4y}']) {
    assert.equal(parseTag(bad), undefined);
  }
});

test('Polish inline time parser extracts times and ranges only alongside date tags', () => {
  const cases: [string, [string, string][]][] = [
    ['spotkanie o 12:00 @{2026-12-15}', [['o 12:00', '12:00']]],
    ['12:00 obiad @{2026-12-15}', [['12:00', '12:00']]],
    ['wyniesc smieci o 19 @{2026-12-15}', [['o 19', '19:00']]],
    ['praca od 10:00 do 18 @{2026-12-15}', [['od 10:00 do 18', '10:00–18:00']]],
    ['szkoła od ósmej do 21:37 @{2026-12-15}', [['od ósmej do 21:37', '08:00–21:37']]],
    ['wyjazd rodzinny 16-18 @{2026-12-15}', [['16-18', '16:00–18:00']]],
    ['16:00-19:00 trening @{2026-12-15}', [['16:00-19:00', '16:00–19:00']]],
    ['pobudka o wpół do ósmej @{2026-12-15}', [['o wpół do ósmej', '07:30']]],
    ['urlop od 10 do 15 maja @{2026-12-15}', []],
    ['przeczytać str. 16-18 @{2026-12-15}', []],
    ['spóźnić się o 2 godziny @{2026-12-15}', []],
  ];
  for (const [line, expected] of cases) {
    const got = extractTimesSkipping(line).map(m => [line.slice(m.start, m.end), formatTimeSpec(m.spec)]);
    assert.deepEqual(got, expected, line);
  }
  assert.deepEqual(extractTimesForDateRanges('wyniesc smieci o 19', []), []);

  const line = 'wyniesc smieci o 19  15 gru ';
  const matches = extractTimesForDateRanges(line, [{ start: 20, end: line.length }]);
  const segs = splitTextByTimeMatches('wyniesc smieci o 19 ', 0, matches);
  assert.deepEqual(
    segs.map(s => [s.text, s.highlighted]),
    [['wyniesc smieci ', false], ['o 19', true], [' ', false]],
  );
});
