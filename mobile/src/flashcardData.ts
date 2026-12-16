import { Buffer } from 'buffer';

export const tones = ['neutral', 'blue', 'mint', 'lilac'] as const;
export type Tone = typeof tones[number];
export type Card = { id: string; front: string; back: string };
export type Deck = { tone: Tone; cards: Card[] };

export const maxCards = 64;
export const maxSide = 1024;
export const maxTitle = 120;
const maxBytes = 256 * 1024;

export function validSide(side: string) {
  return !!side.trim() && Buffer.byteLength(side) <= maxSide && !/[\x00-\x08\x0b-\x1f\x7f-\x9f]/.test(side);
}

export function validTitle(title: string) {
  return Buffer.byteLength(title) <= maxTitle && !/[\x00-\x1f\x7f-\x9f]/.test(title);
}

export function readDeck(text?: string): Deck | undefined {
  if (!text || Buffer.byteLength(text) > maxBytes) return;
  try {
    const deck = JSON.parse(text);
    if (!deck || Object.keys(deck).length !== 2 || !tones.includes(deck.tone)
      || !Array.isArray(deck.cards) || deck.cards.length > maxCards) return;
    const ids = new Set<string>();
    for (const card of deck.cards) {
      if (!card || Object.keys(card).length !== 3 || typeof card.id !== 'string'
        || card.id.length < 1 || card.id.length > 128 || /[^a-zA-Z0-9_-]/.test(card.id)
        || ids.has(card.id) || typeof card.front !== 'string' || typeof card.back !== 'string'
        || !validSide(card.front) || !validSide(card.back)) return;
      ids.add(card.id);
    }
    return deck;
  } catch {
    return;
  }
}
