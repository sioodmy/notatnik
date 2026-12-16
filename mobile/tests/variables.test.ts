import { test } from 'node:test';
import { deepEqual, equal } from 'node:assert/strict';
import { applyVisibleEdit, parseInlineRuns, serializeInlineRuns, type TextBlock } from '../src/richText';
import { completionAt, projectVariables, spaceVariableInsertion, variableDeclaration, variableOperationLabel } from '../src/variables';

test('guided variable entry preserves literal text and leaves a valid expression in prose', () => {
  const text = 'Opłacono "bilet" *na jutro* @{2030-01-01} [link] `kod` \\';
  const source = variableDeclaration('status_1', text, false)!;
  const inNote = 'Stan:' + spaceVariableInsertion(source, 'Stan:', '.') + '.';
  equal(inNote, 'Stan: ' + source + '.');
  equal(serializeInlineRuns(parseInlineRuns(inNote)), inNote);
  equal(JSON.parse(source.slice('$status_1 = '.length)), text);
  equal(variableDeclaration('budżet', '-120,50', true), '$budżet = -120,50');
  equal(variableDeclaration('budżet', '-120,50', true, true), '@budżet = -120,50');
  for (const invalid of ['', '12 zł', '1 + 2', '1,2.3', '1e10', '--4']) {
    equal(variableDeclaration('budżet', invalid, true), undefined);
  }
  equal(variableDeclaration('mój budżet', '100', true), undefined);
  equal(spaceVariableInsertion('$budżet', 'aż', 'albo'), ' $budżet ');
  equal(spaceVariableInsertion('$budżet', '(', ')'), '$budżet');
});

test('variable completions respect Unicode names, replace suffixes and skip escaped dollars', () => {
  deepEqual(completionAt('🌿 $wpływy', '🌿 $wpł'.length), { start: 3, end: 10, prefix: 'wpł' });
  equal(completionAt('Cena \\$wp', 'Cena \\$wp'.length), undefined);
  equal(completionAt('Cena $300', 'Cena $300'.length), undefined);
});

test('completing an adjacent reference leaves the first variable alone', () => {
  const text = '🌿 $zarobki$wydatki';
  deepEqual(completionAt(text, '🌿 $zarobki$wy'.length), { start: 11, end: 19, prefix: 'wy' });
  equal(completionAt('\\$zarobki$wy', 12), undefined);
});

test('markdown round-trips arithmetic and string values with formatting characters', () => {
  for (const raw of ['Saldo $w*$x*$y', '**$w*$x**', '$temat = "a *b* @{2030-01-01} ~~c~~"',
    '@temat = "a *b* @{2030-01-01} ~~c~~"', '**@budżet = $w*$x**', '@budżet']) {
    equal(serializeInlineRuns(parseInlineRuns(raw)), raw);
  }
  deepEqual(parseInlineRuns('Saldo $w*$x*$y'), [{ type: 'text', marks: {}, text: 'Saldo $w*$x*$y' }]);
});

test('typing multiplication keeps the expression and caret in source coordinates', () => {
  const source = '@wynik = $x*$y';
  const block: TextBlock = { id: 'test', type: 'text', kind: 'paragraph', runs: parseInlineRuns(source) };
  const edit = applyVisibleEdit(block, source + '*', 'pl');
  equal(edit.caretOffset, source.length + 1);
  equal(edit.transformed, false);
  deepEqual(edit.block.runs, [{ type: 'text', marks: {}, text: source + '*' }]);
});

test('compound assignment chips show the applied operation separately from the result', () => {
  const base = { start: 0, end: 0, source: '$cecylia+=111', names: ['cecylia'], operation: 'add' as const, value: 111, operand: 111 };
  equal(variableOperationLabel(base), '+111');
  equal(variableOperationLabel({ ...base, source: '$cecylia-=11', operation: 'subtract', operand: 11 }), '−11');
  equal(variableOperationLabel({ ...base, source: '$cecylia*=2', operation: 'multiply', operand: 2 }), '×2');
  equal(variableOperationLabel({ ...base, source: '$cecylia/=5', operation: 'divide', operand: 5 }), '÷5');
  equal(variableOperationLabel({ ...base, source: '$cecylia = 5', operation: 'set', operand: undefined }), undefined);
  equal(variableOperationLabel({ ...base, source: '$cecylia+=$zmienna', operand: undefined }), '+$zmienna');
});

test('inline annotations retain their source location after formatting markers are removed', () => {
  const raw = '🌿 **$wpływy**';
  const chip = { start: 5, end: 12, source: '$wpływy', names: ['wpływy'], value: 7 };
  deepEqual(projectVariables('🌿 $wpływy', [chip], raw), [{ ...chip, rawStart: 5, start: 3, end: 10 }]);
});
