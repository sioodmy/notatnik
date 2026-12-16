export type VariableValue = number | string;
export type VariableOperation = 'set' | 'add' | 'subtract' | 'multiply' | 'divide';
export type VariableProblem = 'undefined' | 'numberRequired' | 'divisionByZero' | 'overflow';

export type VariableChip = {
  start: number;
  end: number;
  source: string;
  names: string[];
  groupNames?: string[];
  occurrences?: { start: number; end: number; name: string }[];
  operation?: VariableOperation | null;
  operand?: VariableValue | null;
  value?: VariableValue | null;
  problem?: VariableProblem | null;
};

export type VariableChange = {
  noteId: string;
  title: string;
  line: number;
  before: string;
  context: string;
  after: string;
  modified: number;
  chip: VariableChip;
  previous?: VariableValue | null;
};

export type VariableBook = {
  values: Record<string, VariableValue>;
  history: Record<string, VariableChange[]>;
  notes: Record<string, Record<number, VariableChip[]>>;
};

export function valueLabel(value: VariableValue) {
  if (typeof value === 'number') return String(Number(value.toPrecision(14)));
  const text = value.replace(/[\u0000-\u001f\u007f]/g, ' ');
  const chars = Array.from(text);
  return chars.length > 32 ? chars.slice(0, 31).join('') + '…' : text || '“”';
}

const nameCharacter = /[\p{L}\p{N}\p{M}_]/u;

export function validVariableName(name: string) {
  return /^[\p{L}_][\p{L}\p{N}\p{M}_]*$/u.test(name);
}

export function variableDeclaration(name: string, value: string, numeric: boolean, initialize = false) {
  value = value.trim();
  if (!validVariableName(name) || !value) return;
  if (numeric && (!/^[+-]?(?:\d+(?:[.,]\d+)?|[.,]\d+)$/u.test(value) || !Number.isFinite(Number(value.replace(',', '.'))))) return;
  // Protect note markup inside the JSON string while preserving its decoded value.
  const literal = numeric ? value : JSON.stringify(value).replace(/[*~@\[\]`]/g,
    char => '\\u' + char.charCodeAt(0).toString(16).padStart(4, '0'));
  return (initialize ? '@' : '$') + name + ' = ' + literal;
}

export function mayContainVariableSyntax(text: string) {
  return /[$@]/.test(text);
}

export function spaceVariableInsertion(source: string, before: string, after: string) {
  const previous = Array.from(before.slice(-2)).at(-1) ?? '';
  const next = Array.from(after.slice(0, 2))[0] ?? '';
  const leading = !!previous && (nameCharacter.test(previous) || '$@\\:;,'.includes(previous));
  const trailing = nameCharacter.test(next) || next === '$' || next === '@';
  return (leading ? ' ' : '') + source + (trailing ? ' ' : '');
}

export function completionAt(text: string, offset: number) {
  const match = /(?:^|[^\p{L}\p{N}\p{M}_$\\])(?:\$[\p{L}_][\p{L}\p{N}\p{M}_]*)*\$([\p{L}_][\p{L}\p{N}\p{M}_]*|)$/u.exec(text.slice(0, offset));
  if (!match) return;
  const prefix = match[1];
  const start = offset - prefix.length - 1;
  if ((text.slice(0, start).match(/`/g)?.length ?? 0) % 2) return;
  const end = offset + (/^[\p{L}\p{N}\p{M}_]*/u.exec(text.slice(offset))?.[0].length ?? 0);
  return { start, end, prefix };
}

export function variableNameLabel(chip: VariableChip) {
  if (chip.occurrences?.length) return chip.source;
  return chip.operation ? chip.names[0] : Array.from(chip.source.replaceAll('$', '')).slice(0, 64).join('');
}

export function variableOperationLabel(chip: VariableChip) {
  const operation = chip.operation;
  if (!operation || operation === 'set') return;
  const [sign, marker] = operation === 'add' ? ['+', '+=']
    : operation === 'subtract' ? ['−', '-=']
    : operation === 'multiply' ? ['×', '*=']
    : ['÷', '/='];
  let operand = chip.operand != null ? valueLabel(chip.operand) : undefined;
  if (operand === undefined) {
    const source = chip.source.startsWith('$' + chip.names[0]) ? chip.source.slice((chip.names[0]?.length ?? 0) + 1).trimStart() : '';
    operand = source.startsWith(marker) ? source.slice(marker.length).trim() : '';
  }
  const chars = Array.from(operand);
  if (chars.length > 18) operand = chars.slice(0, 18).join('') + '…';
  return sign + operand;
}

export function projectVariables(text: string, chips: readonly VariableChip[] = [], rawLine = text) {
  let offset = 0;
  let rawOffset = 0;
  return chips.flatMap(chip => {
    if (rawLine.slice(chip.start, chip.end) !== chip.source) return [];
    // Account for an identical expression earlier in prose or in a code span.
    const before = rawLine.slice(rawOffset, chip.start);
    let start = text.indexOf(chip.source, offset);
    for (let duplicate = before.indexOf(chip.source); start >= 0 && duplicate >= 0;
      duplicate = before.indexOf(chip.source, duplicate + chip.source.length)) {
      start = text.indexOf(chip.source, start + chip.source.length);
    }
    if (start < 0) return [];
    offset = start + chip.source.length;
    rawOffset = chip.end;
    return [{ ...chip, rawStart: chip.start, start, end: offset }];
  });
}

// Keep Markdown delimiters inside numeric expressions and quoted values literal.
// Evaluation and the actual chip ranges come from the Rust engine.
const identifier = '[\\p{L}_][\\p{L}\\p{N}\\p{M}_]*';
const variableName = '\\$' + identifier;
const quoted = '"(?:\\\\.|[^"\\\\])*"|[“„][^”]*[”]';
const operand = '(?:' + variableName + '|(?:\\d+(?:[.,]\\d+)?|[.,]\\d+)|' + quoted + ')';
const binary = '\\s*[+*/-]\\s*[+(-]*\\s*' + operand + '\\)*';
const expression = '[+(-]*\\s*' + operand + '\\)*(?:' + binary + ')*';
const variableSyntax = new RegExp(
  variableName + '(?:\\s*[-+*/]?=\\s*' + expression + '|(?:' + binary + ')*)'
  + '|@' + identifier + '(?:\\s*=\\s*' + expression + ')?',
  'gu',
);

export function maskVariableSyntax(source: string) {
  if (!mayContainVariableSyntax(source)) return source;
  return source.replace(variableSyntax, (match, index: number) => {
    const before = Array.from(source.slice(Math.max(0, index - 2), index)).at(-1) ?? '';
    const invalidBoundary = /[\\\p{L}\p{N}\p{M}_$]/u.test(before) || (before === '@' && match.startsWith('@'));
    return invalidBoundary ? match : match.replace(/[*~@]/g, ' ');
  });
}

