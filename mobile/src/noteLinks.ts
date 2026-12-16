import { headingMarkup, headingPill, parseHeadingLink, type HeadingLink } from './headingLinks';

export type PositionLink = {
  kind: 'position'; noteId: string; line: number; anchor: string; label: string; preview?: boolean; subnote?: boolean;
};
export type WebLink = { kind: 'web'; url: string; compact?: boolean };
export type FeedLink = { kind: 'feed'; url: string; compact?: boolean };
export type NoteLink = HeadingLink | PositionLink | WebLink | FeedLink;

export const draftSearchId = '00000000-0000-0000-0000-000000000000';

// React Native's URL implementation handles authorities differently from browsers.
export function webParts(value: string) {
  return /^(https?):\/\/(?:[^/?#@]+@)?(\[[\da-f:.]+\]|[\p{L}\p{N}\p{M}._~-]+)(:\d{1,5})?(\/[^?#]*)?(?:[?#].*)?$/iu.exec(value);
}

export function webLink(value: string): WebLink | undefined {
  const url = value.trim();
  if (url.length <= 8192 && !/[\s\p{Cc}\\]/u.test(url) && webParts(url)) return { kind: 'web', url };
}

function blockedHost(host: string) {
  const clean = host.replace(/^\[|\]$/g, '').replace(/\.$/, '').toLowerCase();
  if (clean === 'localhost' || clean.endsWith('.localhost') || clean.endsWith('.local') ||
    clean.endsWith('.internal') || clean.endsWith('.lan') || clean.endsWith('.home') ||
    clean === 'metadata.google.internal') return true;
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(clean)) {
    const parts = clean.split('.').map(Number);
    if (parts.some(part => part > 255)) return true;
    const [a, b, c] = parts;
    return a === 0 || a === 10 || a === 127 || (a === 100 && b >= 64 && b <= 127) ||
      (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 0 && (c === 0 || c === 2)) || (a === 192 && b === 168) ||
      (a === 198 && (b === 18 || b === 19)) || (a === 198 && b === 51 && c === 100) ||
      (a === 203 && b === 0 && c === 113) || a >= 224;
  }
  if (clean.includes(':')) {
    if (clean === '::' || clean === '::1') return true;
    const first = parseInt(clean.split(':')[0] || '0', 16);
    if (!Number.isFinite(first)) return true;
    return (first & 0xfe00) === 0xfc00 || (first & 0xffc0) === 0xfe80 ||
      (first & 0xff00) === 0xff00 || (first === 0x2001 && /^2001:0?db8:/i.test(clean)) ||
      /^::ffff:/i.test(clean);
  }
  return false;
}

export function validatePublicUrl(value: string): string | undefined {
  const raw = value.trim();
  if (!raw || raw.length > 8192 || /[\s\p{Cc}\\]/u.test(raw) || !webParts(raw)) return;
  if (/^https?:\/\/[^/?#]*@/i.test(raw)) return;
  const withoutHash = raw.replace(/#.*$/s, '');
  const match = /^(https?):\/\/(\[[\da-f:.]+\]|[\p{L}\p{N}\p{M}._~-]+)(?::(\d{1,5}))?(\/[^?#]*)?(\?[^#]*)?$/iu.exec(withoutHash);
  if (!match) return;
  const scheme = match[1].toLowerCase();
  const host = match[2].toLowerCase();
  const port = match[3];
  if (port !== undefined) {
    const number = Number(port);
    if (!Number.isSafeInteger(number) || number < 1 || number > 65535) return;
  }
  if (blockedHost(host)) return;
  const keepPort = port !== undefined && !((scheme === 'https' && Number(port) === 443) || (scheme === 'http' && Number(port) === 80));
  const path = match[4] || '/';
  const query = match[5] ?? '';
  return `${scheme}://${host}${keepPort ? `:${Number(port)}` : ''}${path}${query}`;
}

export function normalizeFeedUrl(value: string) {
  return validatePublicUrl(value);
}

export function feedLink(value: string): FeedLink | undefined {
  const url = normalizeFeedUrl(value);
  if (url) return { kind: 'feed', url };
}

export function faviconUrl(link: WebLink | FeedLink) {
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
  if (link.kind === 'feed' && link.url.length > 60) {
    const parts = webParts(link.url);
    const host = parts?.[2].toLowerCase().replace(/^www\./, '') ?? link.url.slice(0, 60);
    return host;
  }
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
  if (link.kind === 'feed') return `@^<${link.compact ? 'feed-chip' : 'feed'}|${encode(link.url)}>`;
  const kind = link.subnote ? 'subnote' : 'note';
  return `@^<${kind}${link.preview ? '-card' : ''}|${link.noteId}|${link.line}|${encode(link.anchor)}|${encode(link.label)}>`;
}

export function parseNoteLink(source: string): { link: NoteLink; length: number } | undefined {
  if (source.startsWith('@<')) return parseHeadingLink(source);
  const match = /^@\^<(web|web-chip|feed|feed-chip|note|note-card|subnote|subnote-card)\|([^>]*)>/.exec(source);
  if (!match) return;
  const [, kind, payload] = match;
  const length = match[0].length;
  try {
    if (kind === 'web' || kind === 'web-chip') {
      const link = webLink(decodeURIComponent(payload));
      if (link) return { link: kind === 'web-chip' ? { ...link, compact: true } : link, length };
    } else if (kind === 'feed' || kind === 'feed-chip') {
      const link = feedLink(decodeURIComponent(payload));
      if (link) return { link: kind === 'feed-chip' ? { ...link, compact: true } : link, length };
    } else {
      const fields = /^([\w-]*)\|(\d+)\|([^|]*)\|([^|]*)$/.exec(payload);
      if (!fields) return;
      const [, noteId, line, raw, text] = fields;
      const label = decodeURIComponent(text);
      const subnote = kind.startsWith('subnote');
      if (subnote && (!noteId || Number(line) !== 0)) return;
      if (label.trim() && !/[\r\n]/.test(label) && Number.isSafeInteger(Number(line))) {
        return { link: { kind: 'position', noteId, line: Number(line), anchor: decodeURIComponent(raw), label,
          ...(kind.endsWith('-card') ? { preview: true } : {}), ...(subnote ? { subnote: true } : {}),
        }, length };
      }
    }
  } catch {
    // Invalid escape sequences remain visible as text.
  }
}

export function subnoteLine(body: string, id: string) {
  if (!id || !body.includes(`subnote|${id}|`) && !body.includes(`subnote-card|${id}|`)) return;
  for (const match of body.matchAll(/@\^<subnote(?:-card)?\|[^>]*>/g)) {
    const parsed = parseNoteLink(match[0]);
    if (parsed && 'kind' in parsed.link && parsed.link.kind === 'position' && parsed.link.noteId === id) {
      return body.slice(0, match.index).split('\n').length;
    }
  }
}

export const linkPill = (link: NoteLink) => 'heading' in link
  ? headingPill(link)
  : `\u00a0↗ ${linkLabel(link)}\u00a0`;
