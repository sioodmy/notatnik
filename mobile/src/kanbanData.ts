import type { HeadingLink } from './headingLinks';
import type { Media } from './model';

export type Card = { id: string; text: string; links: HeadingLink[]; canvasId?: string | null; dateTag?: string };
export type Column = { id: string; title: string; cards: Card[] };
export type Board = { columns: Column[] };

export function readBoard(media: Media): Board {
  try {
    const value = JSON.parse(media.text ?? '') as Board;
    if (Array.isArray(value.columns)) return value;
  } catch {
    // Invalid content can still be removed from the note.
  }
  return { columns: [] };
}

export function moveCard(board: Board, source: string, id: string, destination: string, index?: number): Board {
  const card = board.columns.find(c => c.id === source)?.cards.find(c => c.id === id);
  if (!card || !board.columns.some(c => c.id === destination)) return board;
  return { columns: board.columns.map(column => {
    if (column.id !== source && column.id !== destination) return column;
    const cards = column.cards.filter(item => item.id !== id);
    if (column.id === destination) cards.splice(index ?? cards.length, 0, card);
    return { ...column, cards };
  }) };
}

export function canvasIds(board: Board) {
  return new Set(board.columns.flatMap(column => column.cards.flatMap(card => card.canvasId ? [card.canvasId] : [])));
}
