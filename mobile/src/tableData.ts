import { Buffer } from 'buffer';

export type ColumnKind = 'text' | 'select' | 'status' | 'date' | 'checkbox' | 'rating';
export type Column = { id: string; title: string; kind: ColumnKind; options?: string[] };
export type TableRow = { id: string; cells: Record<string, string> };
export type Table = { columns: Column[]; rows: TableRow[] };

export const columnKinds: readonly ColumnKind[] = ['text', 'select', 'status', 'date', 'checkbox', 'rating'];
export const maxColumns = 32;
export const maxRows = 500;
export const maxLabel = 96;
export const maxCell = 500;
export const maxOptions = 16;
export const maxBytes = 2 * 1024 * 1024;

export const hasOptions = (kind: ColumnKind) => kind === 'select' || kind === 'status';
export const validLabel = (label: string) => !!label.trim() && Array.from(label).length <= maxLabel && !/[\r\n]/.test(label);
export const validId = (id: string) => typeof id === 'string' && /^[A-Za-z0-9_-]{1,128}$/.test(id);

function validDate(value: string) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || value.startsWith('0000')) return false;
  const date = new Date(value + 'T00:00:00Z');
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0, 10) === value;
}

export function validValue(kind: ColumnKind, value: string) {
  switch (kind) {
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

export function setCell(table: Table, rowId: string, columnId: string, value: string): Table {
  const column = table.columns.find(item => item.id === columnId);
  if (!column || (value && (!validValue(column.kind, value) ||
      (hasOptions(column.kind) && !column.options?.includes(value))))) return table;
  return { ...table, rows: table.rows.map(row => {
    if (row.id !== rowId || cellValue(row, columnId) === value) return row;
    if (value) return { ...row, cells: { ...row.cells, [columnId]: value } };
    const cells = { ...row.cells };
    delete cells[columnId];
    return { ...row, cells };
  }) };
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
