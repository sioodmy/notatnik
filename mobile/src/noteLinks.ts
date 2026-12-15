import { headingMarkup, headingPill, parseHeadingLink, type HeadingLink } from './headingLinks';

export type PositionLink = { kind: 'position'; noteId: string; line: number; anchor: string; label: string };
export type WebLink = { kind: 'web'; url: string; compact?: boolean };
export type NoteLink = HeadingLink | PositionLink | WebLink;

export const draftSearchId = '00000000-0000-0000-0000-000000000000';

// React Native's URL implementation handles authorities differently from browsers.
export function webParts(value: string) {
  return /^(https?):\/\/(?:[^/?#@]+@)?(\[[\da-f:.]+\]|[\p{L}\p{N}\p{M}._~-]+)(:\d{1,5})?(\/[^?#]*)?(?:[?#].*)?$/iu.exec(value);
}

export function webLink(value: string): WebLink | undefined {
  const url = value.trim();
  if (url.length <= 8192 && !/[\s\p{Cc}\\]/u.test(url) && webParts(url)) return { kind: 'web', url };
}

export function faviconUrl(link: WebLink) {
  const parts = webParts(link.url);
  if (!parts) return;
  const [, scheme, hostname, port = ''] = parts;
  if (scheme.toLowerCase() === 'https' && hostname.includes('.') && !hostname.startsWith('[')
    && !/^[\d.]+$/.test(hostname) && !/\.local\.?$/i.test(hostname)) {
    return `https://${hostname.toLowerCase()}${port}/favicon.ico`;
  }
}

function shortLabel(text: string) {
  const chars = Array.from(text.trim().replace(/\s+/gu, ' '));
  return chars.length > 32 ? chars.slice(0, 32).join('') + '…' : chars.join('');
}

function decodePart(value: string) {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function linkLabel(link: NoteLink) {
  if ('heading' in link) return link.heading;
  if (link.kind === 'position') return link.label;
  const parts = webParts(link.url);
  if (!parts) return link.url;
  const host = parts[2].toLowerCase().replace(/^www\./, '');
  const part = parts[4]?.split('/').find(Boolean);
  return shortLabel((part ? `${host}/${decodePart(part)}` : host).replace(/\p{Cc}/gu, ''));
}

const encode = (value: string) => value.replace(/[%|<>*@~$\r\n]/g, ch => '%' + ch.charCodeAt(0).toString(16).padStart(2, '0').toUpperCase());
function anchor(line: string) {
  const text = line.replace(/@\^?<[^>]*>/g, '').trim().replace(/\s+/gu, ' ');
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) hash = Math.imul(hash ^ text.charCodeAt(i), 0x01000193);
  return (hash >>> 0).toString(16).padStart(8, '0');
}

export function positionLink(noteId: string, line: number, raw: string, label: string): PositionLink {
  return { kind: 'position', noteId, line, anchor: anchor(raw), label: shortLabel(label) };
}

export function resolvePosition(link: PositionLink, body: string) {
  if (link.line === 0) return 0;
  const lines = body.split('\n');
  if (!link.anchor) return Math.min(lines.length, link.line);
  if (lines[link.line - 1] !== undefined && anchor(lines[link.line - 1]) === link.anchor) return link.line;
  let closest: number | undefined;
  lines.forEach((raw, index) => {
    const line = index + 1;
    if (anchor(raw) === link.anchor && (closest === undefined || Math.abs(line - link.line) < Math.abs(closest - link.line))) {
      closest = line;
    }
  });
  return closest ?? Math.min(lines.length, link.line);
}

export function linkMarkup(link: NoteLink) {
  if ('heading' in link) return headingMarkup(link);
  if (link.kind === 'web') return `@^<${link.compact ? 'web-chip' : 'web'}|${encode(link.url)}>`;
  return `@^<note|${link.noteId}|${link.line}|${encode(link.anchor)}|${encode(link.label)}>`;
}

export function parseNoteLink(source: string): { link: NoteLink; length: number } | undefined {
  if (source.startsWith('@<')) return parseHeadingLink(source);
  const match = /^@\^<(web|web-chip|note)\|([^>]*)>/.exec(source);
  if (!match) return;
  const [, kind, payload] = match;
  const length = match[0].length;
  try {
    if (kind === 'web' || kind === 'web-chip') {
      const link = webLink(decodeURIComponent(payload));
      if (link) return { link: kind === 'web-chip' ? { ...link, compact: true } : link, length };
    } else {
      const fields = /^([\w-]*)\|(\d+)\|([^|]*)\|([^|]*)$/.exec(payload);
      if (!fields) return;
      const [, noteId, line, raw, text] = fields;
      const label = decodeURIComponent(text);
      if (label.trim() && !/[\r\n]/.test(label) && Number.isSafeInteger(Number(line))) {
        return { link: { kind: 'position', noteId, line: Number(line), anchor: decodeURIComponent(raw), label }, length };
      }
    }
  } catch {
    // Invalid escape sequences remain visible as text.
  }
}

export const linkPill = (link: NoteLink) => 'heading' in link
  ? headingPill(link)
  : `\u00a0↗ ${linkLabel(link)}\u00a0`;
