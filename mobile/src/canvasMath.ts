import { Buffer } from 'buffer';
import { canvasNative } from './canvasNative';
import { type Element, type Scene, visible } from './canvasScene';
import { execute } from './native';

type Pair = [number, number];
type Plot = {
  range: [number, number, number, number];
  points: (Pair | null)[];
  series?: { label?: string; points: (Pair | null)[] }[];
};
type MathValue = {
  value?: string; inputLatex?: string; latex?: string; approxLatex?: string;
  polarLatex?: string; isDefinition?: boolean; plot?: Plot; error?: string;
};
type FormulaGroup = { id: string; formula: string }[];
export type OCRItem = {
  kind: 'text' | 'math' | 'latex' | 'unit_suffix';
  text?: string; formula?: string; sourceLatex?: string; suffix?: string;
};

async function mathCall<T>(request: Record<string, unknown>): Promise<T> {
  return JSON.parse(await canvasNative().canvasMath(JSON.stringify(request))) as T;
}

function scopeBoundaries(scene: Scene) {
  const sorted = scene.markers.map(marker => Math.max(0, marker.y ?? 0)).filter(Number.isFinite).sort((a, b) => a - b);
  return sorted.reduce<number[]>((positions, y) => {
    if (!positions.length || y - positions.at(-1)! >= 0.5) positions.push(y);
    return positions;
  }, []);
}

function markerScope(boundaries: number[], y: number) {
  const firstAbove = boundaries.findIndex(boundary => boundary > y + 0.5);
  return firstAbove < 0 ? boundaries.length : firstAbove;
}

export function formulaGroups(scene: Scene): FormulaGroup[] {
  const groups = new Map<number, FormulaGroup>();
  const boundaries = scopeBoundaries(scene);
  for (const cell of visible(scene).sort((a, b) => a.y - b.y || a.x - b.x)) {
    const formula = cell.customData?.formula;
    if (!formula?.trim()) continue;
    const scope = markerScope(boundaries, cell.y);
    const group = groups.get(scope) ?? [];
    group.push({ id: cell.id, formula });
    groups.set(scope, group);
  }
  return [...groups.values()];
}

export function formulaContext(scene: Scene, y: number) {
  const boundaries = scopeBoundaries(scene);
  const scope = markerScope(boundaries, y);
  return visible(scene).filter(item => item.y <= y + 8 && markerScope(boundaries, item.y) === scope)
    .sort((a, b) => a.y - b.y || a.x - b.x)
    .filter(item => !!item.customData?.formula?.trim());
}

export async function classifyOCR(text: string, formula: string, definitions: string[]) {
  const result = await mathCall<{ items: OCRItem[] }>({ mode: 'ocr', text, formula, definitions });
  return result.items;
}

export function correctOCRText(text: string) {
  return mathCall<string>({ mode: 'polish', text });
}

export async function resolveFormulas(groups: FormulaGroup[]) {
  if (!groups.length) return new Map<string, MathValue>();
  const values = await mathCall<MathValue[][]>({ groups: groups.map(group => group.map(cell => cell.formula)) });
  return new Map(groups.flatMap((group, i) => group.map((cell, j) => [cell.id, values[i][j]] as const)));
}

const escaped = (value: string) => value.replace(/[&<>"']/g, ch =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&apos;' })[ch]!);

function plotSvg(plot: Plot) {
  const width = 324, height = 184, pad = 15;
  const [x0, x1, y0, y1] = plot.range;
  const x = (n: number) => pad + (n - x0) / (x1 - x0) * (width - 2 * pad);
  const y = (n: number) => height - pad - (n - y0) / (y1 - y0) * (height - 2 * pad);
  const series = plot.series?.length ? plot.series : [{ points: plot.points }];
  const curves = series.map(({ points }, index) => {
    let writing = false;
    const path = points.map(point => {
      if (!point) { writing = false; return ''; }
      const command = writing ? 'L' : 'M';
      writing = true;
      return `${command}${x(point[0]).toFixed(2)} ${y(point[1]).toFixed(2)}`;
    }).join(' ');
    const color = ['#4063a7', '#b03a4a', '#16764f', '#b96529', '#8a52a3', '#507a84'][index % 6];
    return `<path d="${path}" fill="none" stroke="${color}" stroke-width="1.8"/>`;
  }).join('');
  const axes = `<path d="M${pad} ${y(Math.min(y1, Math.max(y0, 0)))}H${width - pad} M${x(Math.min(x1, Math.max(x0, 0)))} ${pad}V${height - pad}" fill="none" stroke="#dedad1"/>`;
  return { content: axes + curves, width, height };
}

export async function formulaCard(source: string, result?: MathValue, latexOnly = false) {
  const color = 0x262423;
  const render = (text: string, latex: boolean) => execute({
    op: latex ? 'renderCanvasLatex' : 'renderInlineMath', source: text, color,
  }) as Promise<{ svg: string; width: number; height: number } | null>;
  const parts: { content: string; width: number; height: number }[] = [];
  const append = (svg: Awaited<ReturnType<typeof render>>) => {
    if (svg) parts.push({ content: svg.svg.replace(/^<\?xml[^>]*>\s*/, ''), width: svg.width, height: svg.height });
  };
  if (result?.inputLatex) append(await render(result.inputLatex, true));
  else append(await render(source, latexOnly));
  if (!parts.length) {
    parts.push({ content: `<text x="0" y="16" font-family="Inter" font-size="16" fill="#262423">${escaped(source.slice(0, 512))}</text>`,
      width: Math.min(560, Math.max(100, source.length * 9)), height: 23 });
  }
  if (result?.plot) parts.push(plotSvg(result.plot));
  else if (result && !result.isDefinition) {
    if (result.latex && result.latex !== result.inputLatex) append(await render(result.latex, true));
    if (result.approxLatex) append(await render(`\\approx ${result.approxLatex}`, true));
    if (result.polarLatex) append(await render(result.polarLatex, true));
  }
  if (result?.error) {
    parts.push({ content: `<text x="0" y="14" font-family="Inter" font-size="12" fill="#b03a4a">${escaped(result.error.slice(0, 100))}</text>`,
      width: Math.max(110, result.error.slice(0, 100).length * 7), height: 19 });
  }
  const padding = 12;
  const width = Math.ceil(Math.max(80, ...parts.map(part => part.width)) + 2 * padding);
  let y = padding;
  const contents = parts.map(part => {
    const offset = y;
    y += part.height + 5;
    return `<g transform="translate(${padding} ${offset})">${part.content}</g>`;
  }).join('');
  const height = Math.ceil(y + padding - 5);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><rect x=".5" y=".5" width="${width - 1}" height="${height - 1}" rx="8" fill="#fffdf8" stroke="#e8e2d7"/>${contents}</svg>`;
  return { width, height, dataURL: `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}` };
}

export async function updateFormulaCards(scene: Scene, only?: string) {
  const groups = formulaGroups(scene);
  const values = await resolveFormulas(only ? groups.filter(group => group.some(cell => cell.id === only)) : groups);
  const files = { ...scene.files };
  let changed = false;
  const elements = await Promise.all(scene.elements.map(async (item): Promise<Element> => {
    const computed = values.get(item.id);
    const source = item.customData?.formula;
    if (!computed || !source || (only && item.id !== only)) return item;
    const signature = JSON.stringify(computed);
    if (item.fileId && files[item.fileId] && item.customData?.signature === signature) return item;
    const card = await formulaCard(source, computed);
    const fileId = item.id + '-math';
    const previousScale = typeof item.customData?.cardScale === 'number' ? item.customData.cardScale : 1;
    const scale = Math.min(previousScale, (794 - Math.min(600, item.x) - 16) / card.width);
    files[fileId] = { id: fileId, mimeType: 'image/svg+xml', created: Date.now(), dataURL: card.dataURL };
    changed = true;
    return { ...item, type: 'image', fileId, width: card.width * scale, height: card.height * scale,
      customData: { ...item.customData, formula: source, renderedSource: source, cardScale: scale, signature } };
  }));
  return changed ? { ...scene, elements, files } : scene;
}
