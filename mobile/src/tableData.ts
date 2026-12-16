import { Buffer } from 'buffer';

export type ColumnKind = 'text' | 'select' | 'status' | 'date' | 'checkbox' | 'rating' | 'number';
export const summaries = ['sum', 'average', 'min', 'max', 'count'] as const;
export type Summary = typeof summaries[number];
export type Column = { id: string; title: string; kind: ColumnKind; options?: string[]; summary?: Summary | null };
export type TableRow = { id: string; cells: Record<string, string> };
export type Table = { columns: Column[]; rows: TableRow[] };

export const columnKinds: readonly ColumnKind[] = ['text', 'select', 'status', 'date', 'checkbox', 'rating', 'number'];
export const maxColumns = 32;
export const maxRows = 500;
export const maxLabel = 96;
export const maxCell = 500;
export const maxOptions = 16;
export const maxBytes = 2 * 1024 * 1024;

export const hasOptions = (kind: ColumnKind) => kind === 'select' || kind === 'status';
export const supportsSummary = (kind: ColumnKind) => kind === 'number' || kind === 'rating';
export const validLabel = (label: string) => !!label.trim() && Array.from(label).length <= maxLabel && !/[\r\n]/.test(label);
export const validId = (id: string) => typeof id === 'string' && /^[A-Za-z0-9_-]{1,128}$/.test(id);

function validDate(value: string) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || value.startsWith('0000')) return false;
  const date = new Date(value + 'T00:00:00Z');
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0, 10) === value;
}

export function normalizeInput(kind: ColumnKind, value: string) {
  return kind === 'number' ? value.trim().replaceAll(',', '.') : value;
}

export function validValue(kind: ColumnKind, value: string) {
  switch (kind) {
    case 'number': return value.length <= maxCell && !/\s/.test(value) && /^-?[0-9]+(?:\.[0-9]+)?$/.test(value);
    case 'checkbox': return value === 'true';
    case 'rating': return /^(?:[0-4]\.5|[1-5])$/.test(value);
    case 'date': return validDate(value);
    case 'select':
    case 'status': return validLabel(value);
    case 'text': return !/[\r\n]/.test(value) && Array.from(value).length <= maxCell;
  }
}

export function validTable(table: Table) {
  if (!table || !Array.isArray(table.columns) || !Array.isArray(table.rows) ||
      !table.columns.length || table.columns.length > maxColumns || table.rows.length > maxRows) return false;
  const kinds = new Map<string, ColumnKind>();
  for (const column of table.columns) {
    if (!column || !validId(column.id) || kinds.has(column.id) || !columnKinds.includes(column.kind) ||
        typeof column.title !== 'string' || !validLabel(column.title)) return false;
    if (column.summary != null && (!supportsSummary(column.kind) || !summaries.includes(column.summary))) return false;
    const options = column.options ?? [];
    if (!Array.isArray(options) || (options.length > 0 && !hasOptions(column.kind)) || options.length > maxOptions ||
        !options.every(option => typeof option === 'string' && validLabel(option)) ||
        new Set(options).size !== options.length) return false;
    kinds.set(column.id, column.kind);
  }
  const ids = new Set<string>();
  for (const row of table.rows) {
    if (!row || !validId(row.id) || ids.has(row.id) || !row.cells ||
        typeof row.cells !== 'object' || Array.isArray(row.cells)) return false;
    ids.add(row.id);
    for (const [id, value] of Object.entries(row.cells)) {
      const kind = kinds.get(id);
      if (!kind || typeof value !== 'string' || !value || !validValue(kind, value)) return false;
    }
  }
  return true;
}

export function readTable(text?: string): Table | undefined {
  if (!text || Buffer.byteLength(text, 'utf8') > maxBytes) return;
  try {
    const table = JSON.parse(text) as Table;
    if (validTable(table)) return table;
  } catch {
    // Invalid content can still be removed from the note.
  }
}

export function cellValue(row: TableRow | undefined, column: string) {
  return row && Object.hasOwn(row.cells, column) ? row.cells[column] : '';
}

export function summaryValue(column: Column, rows: readonly TableRow[]) {
  const summary = column.summary;
  if (!summary || !supportsSummary(column.kind)) return;
  const values = rows.map(row => cellValue(row, column.id)).filter(value => validValue(column.kind, value));
  if (summary === 'count') return String(values.length);
  if (!values.length) return;

  const decimalPlaces = (value: string) => value.split('.')[1]?.length ?? 0;
  const scale = Math.max(summary === 'average' ? 2 : 0, ...values.map(decimalPlaces));
  const scaled = values.map(value => BigInt(value.replace('.', '') + '0'.repeat(scale - decimalPlaces(value))));
  let result: bigint;
  if (summary === 'min') result = scaled.reduce((a, b) => a < b ? a : b);
  else if (summary === 'max') result = scaled.reduce((a, b) => a > b ? a : b);
  else {
    result = scaled.reduce((sum, value) => sum + value, 0n);
    if (summary === 'average') {
      const count = BigInt(scaled.length);
      const half = count / 2n;
      result = (result + (result < 0n ? -half : half)) / count;
    }
  }
  if (!scale) return String(result);
  const negative = result < 0n;
  const digits = String(negative ? -result : result).padStart(scale + 1, '0');
  return `${negative ? '-' : ''}${digits.slice(0, -scale)}.${digits.slice(-scale)}`;
}

export function setSummary(table: Table, id: string, summary?: Summary): Table {
  return {
    ...table,
    columns: table.columns.map(column => column.id === id && supportsSummary(column.kind)
      ? { ...column, summary } : column),
  };
}

export function setCell(table: Table, rowId: string, columnId: string, value: string): Table {
  const column = table.columns.find(item => item.id === columnId);
  if (!column) return table;
  value = normalizeInput(column.kind, value);
  if (value && (!validValue(column.kind, value) ||
      (hasOptions(column.kind) && !column.options?.includes(value)))) return table;
  return { ...table, rows: table.rows.map(row => {
    if (row.id !== rowId || cellValue(row, columnId) === value) return row;
    if (value) return { ...row, cells: { ...row.cells, [columnId]: value } };
    const cells = { ...row.cells };
    delete cells[columnId];
    return { ...row, cells };
  }) };
}

export function canReplaceColumn(table: Table, id: string, kind: ColumnKind) {
  const previous = table.columns.find(column => column.id === id);
  if (!previous) return false;
  if (previous.kind === kind) return true;
  const compatible = (previous.kind === 'text' || previous.kind === 'number') && (kind === 'text' || kind === 'number');
  return table.rows.every(row => {
    const value = cellValue(row, id);
    return !value || (compatible && validValue(kind, normalizeInput(kind, value)));
  });
}

export function replaceColumn(table: Table, column: Column): Table {
  if (!canReplaceColumn(table, column.id, column.kind)) return table;
  return {
    ...table,
    columns: table.columns.map(item => item.id === column.id
      ? { ...column, summary: supportsSummary(column.kind) ? item.summary : undefined } : item),
    rows: column.kind === 'number' ? table.rows.map(row => {
      const value = cellValue(row, column.id);
      return value ? { ...row, cells: { ...row.cells, [column.id]: normalizeInput('number', value) } } : row;
    }) : table.rows,
  };
}

export function removeColumn(table: Table, id: string): Table {
  if (table.columns.length <= 1) return table;
  return {
    columns: table.columns.filter(column => column.id !== id),
    rows: table.rows.map(row => {
      const cells = { ...row.cells };
      delete cells[id];
      return { ...row, cells };
    }),
  };
}
