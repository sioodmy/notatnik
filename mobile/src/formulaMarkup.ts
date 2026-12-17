import { Buffer } from 'buffer';

export const maxFormulaBytes = 512;

export function formulaMarkup(text: string) {
  const value = JSON.stringify(text).replace(/[*~@$`]/g, ch =>
    '\\u' + ch.charCodeAt(0).toString(16).padStart(4, '0'));
  return `@![${value}]`;
}

export function parseFormula(input: string): { text: string; length: number } | undefined {
  const match = /^@!\[("(?:[^"\\\u0000-\u001f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4})){1,3072}")\]/.exec(input);
  if (!match) return;
  const text: string = JSON.parse(match[1]);
  if (Buffer.byteLength(text, 'utf8') <= maxFormulaBytes) return { text, length: match[0].length };
}
