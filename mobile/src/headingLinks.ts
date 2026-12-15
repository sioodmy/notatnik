export type HeadingLink = { noteId: string; occurrence: number; heading: string };

export function parseHeadingLink(source: string): { link: HeadingLink; length: number } | undefined {
  const match = /^@<([\w-]*)\|(\d+)\|([^>]*)>/.exec(source);
  if (!match) return;
  try {
    const heading = decodeURIComponent(match[3]);
    const occurrence = Number(match[2]);
    if (heading.trim() && !/[\r\n]/.test(heading) && Number.isSafeInteger(occurrence)) {
      return { link: { noteId: match[1], occurrence, heading }, length: match[0].length };
    }
  } catch {
    // Invalid escape sequences remain visible as text.
  }
}

export function headingMarkup(link: HeadingLink) {
  const label = link.heading.replace(/[%|<>*@~$]/g, ch => '%' + ch.charCodeAt(0).toString(16).toUpperCase());
  return `@<${link.noteId}|${link.occurrence}|${label}>`;
}

export const headingPill = (link: HeadingLink) => `\u00a0↗ ${link.heading}\u00a0`;

function searchKey(value: string) {
  return value.normalize('NFD').toLowerCase().replace(/\p{M}/gu, '').replace(/ł/g, 'l').replace(/[-_]/g, ' ');
}

export function matchRank(value: string, query: string) {
  const haystack = searchKey(value);
  const needle = searchKey(query).trim();
  if (!needle || haystack === needle) return 0;
  if (haystack.startsWith(needle)) return 1;
  return needle.split(/\s+/).every(word => haystack.includes(word)) ? 2 : undefined;
}
