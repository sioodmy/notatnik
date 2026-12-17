import { Buffer } from 'buffer';
import type { Media } from './model';

export const sheetWidth = 794;
export const pageHeight = 1123;
export const sceneMime = 'application/vnd.notatnik.sheet+json';
export type Paper = 'blank' | 'dots' | 'grid' | 'ruled';
export type Nib = 'pen' | 'fountain' | 'brush' | 'highlighter';
export type Shape = 'rectangle' | 'ellipse' | 'diamond' | 'line' | 'arrow';
export type Tool = 'hand' | 'select' | 'pen' | 'eraser' | 'lasso' | 'text' | 'formula' | 'pin' | Shape;
export type Point = [number, number];
export type Sample = [x: number, y: number, pressure: number];
export type Bounds = { x: number; y: number; width: number; height: number };
export type Marker = { id: string; title: string; x?: number; y?: number; parentId?: string | null; order?: number; color?: string | null; done?: boolean };
export type SceneFile = { id: string; dataURL: string; mimeType: string; created: number };
export type Element = {
  id: string;
  type: string;
  x: number;
  y: number;
  width?: number;
  height?: number;
  angle?: number;
  points?: Point[];
  pressures?: number[];
  strokeWidth?: number;
  strokeColor?: string;
  backgroundColor?: string;
  strokeStyle?: 'solid' | 'dashed' | 'dotted';
  opacity?: number;
  text?: string;
  fontSize?: number;
  fontFamily?: number;
  fileId?: string | null;
  isDeleted?: boolean;
  locked?: boolean;
  version?: number;
  customData?: { nib?: Nib; formula?: string; [key: string]: unknown } | null;
};
export type Scene = { version: 1; paper: Paper; markers: Marker[]; elements: Element[]; files: Record<string, SceneFile> };

export function editableScene(media?: Media): Scene | undefined {
  if (!media) return { version: 1, paper: 'dots', elements: [], markers: [], files: {} };
  try {
    const scene = JSON.parse(Buffer.from(media.files[0]?.data ?? '', 'base64').toString('utf8'));
    if (scene.version !== 1 || !Array.isArray(scene.elements) || !scene.files ||
      typeof scene.files !== 'object' || Array.isArray(scene.files) ||
      !scene.elements.every((item: Element) => item && typeof item.id === 'string' &&
        typeof item.type === 'string' && Number.isFinite(item.x ?? 0) && Number.isFinite(item.y ?? 0))) return;
    return {
      ...scene, paper: scene.paper ?? 'dots', markers: Array.isArray(scene.markers) ? scene.markers : [],
      elements: scene.elements.map((item: Element) => ({ ...item, x: item.x ?? 0, y: item.y ?? 0 })),
    };
  } catch {
    return undefined;
  }
}

export function visible(scene: Scene) {
  return scene.elements.filter(item => !item.isDeleted);
}

export function pointBounds(points: Point[]): Bounds {
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  for (const [x, y] of points) {
    left = Math.min(left, x); top = Math.min(top, y);
    right = Math.max(right, x); bottom = Math.max(bottom, y);
  }
  return points.length ? { x: left, y: top, width: right - left, height: bottom - top } : { x: 0, y: 0, width: 0, height: 0 };
}

export function rotate([x, y]: Point, cx: number, cy: number, angle: number): Point {
  const sin = Math.sin(angle), cos = Math.cos(angle);
  return [cx + (x - cx) * cos - (y - cy) * sin, cy + (x - cx) * sin + (y - cy) * cos];
}

export function scenePoints(item: Element): Point[] {
  const points = (item.points ?? []).map(([x, y]): Point => [x + (item.x ?? 0), y + (item.y ?? 0)]);
  if (!points.length || !item.angle) return points;
  const { x, y, width, height } = pointBounds(points);
  return points.map(point => rotate(point, x + width / 2, y + height / 2, item.angle!));
}

export function bounds(item: Element): Bounds {
  const points = scenePoints(item);
  if (points.length) {
    const b = pointBounds(points);
    const pad = Math.max(1, (item.strokeWidth ?? 2) * 0.55);
    return { x: b.x - pad, y: b.y - pad, width: b.width + pad * 2, height: b.height + pad * 2 };
  }
  const x = item.x ?? 0, y = item.y ?? 0;
  const w = Math.max(4, item.width ?? 0), h = Math.max(4, item.height ?? 0);
  const corners: Point[] = [[x, y], [x + w, y], [x, y + h], [x + w, y + h]];
  return item.angle ? pointBounds(corners.map(point => rotate(point, x + w / 2, y + h / 2, item.angle!)))
    : { x, y, width: w, height: h };
}

export function union(items: Element[]) {
  return pointBounds(items.flatMap(item => {
    const b = bounds(item);
    return [[b.x, b.y], [b.x + b.width, b.y + b.height]] as Point[];
  }));
}

export function resizeByHandle(group: Bounds, start: Point, delta: Point, tolerance: number): Bounds | undefined {
  const horizontal = [group.x, group.x + group.width / 2, group.x + group.width];
  const vertical = [group.y, group.y + group.height / 2, group.y + group.height];
  for (let row = 0; row < 3; row++) {
    for (let col = 0; col < 3; col++) {
      if ((row === 1 && col === 1) || Math.hypot(start[0] - horizontal[col], start[1] - vertical[row]) > tolerance) continue;
      const left = col === 0 ? Math.min(horizontal[2] - 4, horizontal[0] + delta[0]) : horizontal[0];
      const right = col === 2 ? Math.max(horizontal[0] + 4, horizontal[2] + delta[0]) : horizontal[2];
      const top = row === 0 ? Math.max(0, Math.min(vertical[2] - 4, vertical[0] + delta[1])) : vertical[0];
      const bottom = row === 2 ? Math.max(vertical[0] + 4, vertical[2] + delta[1]) : vertical[2];
      return { x: left, y: top, width: right - left, height: bottom - top };
    }
  }
  return undefined;
}

export function resizeElement(item: Element, from: Bounds, to: Bounds): Element {
  const sx = to.width / Math.max(1, from.width);
  const sy = to.height / Math.max(1, from.height);
  const scale = Math.sqrt(sx * sy);
  return {
    ...item, x: to.x + (item.x - from.x) * sx, y: to.y + (item.y - from.y) * sy,
    width: (item.width ?? 0) * sx, height: (item.height ?? 0) * sy,
    points: item.points?.map(([x, y]) => [x * sx, y * sy]),
    strokeWidth: (item.strokeWidth ?? 2) * scale, fontSize: (item.fontSize ?? 20) * scale,
    customData: item.customData?.formula ? {
      ...item.customData, cardScale: (Number(item.customData.cardScale) || 1) * scale,
    } : item.customData,
    version: (item.version ?? 1) + 1,
  };
}

export function contains(b: Bounds, [x, y]: Point, padding = 0) {
  return x >= b.x - padding && y >= b.y - padding && x <= b.x + b.width + padding && y <= b.y + b.height + padding;
}

export function distanceToSegment(p: Point, a: Point, b: Point) {
  const dx = b[0] - a[0], dy = b[1] - a[1];
  const t = Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy || 1)));
  return Math.hypot(p[0] - a[0] - dx * t, p[1] - a[1] - dy * t);
}

export function hit(item: Element, point: Point, tolerance: number) {
  if (!contains(bounds(item), point, tolerance)) return false;
  const points = scenePoints(item);
  return !points.length || points.some((p, index) =>
    distanceToSegment(point, points[index - 1] ?? p, p) <= tolerance + (item.strokeWidth ?? 2) / 2);
}

function inside([x, y]: Point, polygon: Point[]) {
  let result = false;
  for (let i = 0, previous = polygon.length - 1; i < polygon.length; previous = i++) {
    const [ax, ay] = polygon[i], [bx, by] = polygon[previous];
    if ((ay > y) !== (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax) result = !result;
  }
  return result;
}

export function enclosed(item: Element, polygon: Point[]) {
  const b = bounds(item);
  const points = scenePoints(item);
  return points.length ? points.some(point => inside(point, polygon)) : inside([b.x + b.width / 2, b.y + b.height / 2], polygon);
}

export function erase(items: Element[], path: Point[], radius: number, split: boolean, id: () => string) {
  const area = pointBounds(path);
  const near = (point: Point, size: number) => path.some((p, i) => distanceToSegment(point, path[i - 1] ?? p, p) <= size);
  return items.flatMap(item => {
    if (item.isDeleted || item.locked) return [item];
    const b = bounds(item);
    if (b.x > area.x + area.width + radius || b.x + b.width < area.x - radius ||
        b.y > area.y + area.height + radius || b.y + b.height < area.y - radius) return [item];
    const points = scenePoints(item);
    if (!points.length) return path.some(p => hit(item, p, radius)) ? [] : [item];
    const size = radius + (item.strokeWidth ?? 2) / 2;
    const runs: Sample[][] = [[]];
    let removed = false;
    const visit = (point: Point, pressure: number) => {
      if (near(point, size)) {
        removed = true;
        if (runs.at(-1)!.length) runs.push([]);
      } else {
        runs.at(-1)!.push([...point, pressure]);
      }
    };
    visit(points[0], item.pressures?.[0] ?? 0.5);
    for (let i = 1; i < points.length; i++) {
      const [x, y] = points[i - 1], [xx, yy] = points[i];
      const p = item.pressures?.[i - 1] ?? 0.5, q = item.pressures?.[i] ?? 0.5;
      const steps = Math.min(500, Math.max(1, Math.ceil(Math.hypot(xx - x, yy - y) / (radius / 2))));
      for (let step = 1; step <= steps; step++) {
        const f = step / steps;
        visit([x + (xx - x) * f, y + (yy - y) * f], p + (q - p) * f);
      }
    }
    if (!removed) return [item];
    if (!split || item.type !== 'freedraw') return [];
    return runs.filter(run => run.length).map((run, i) => ({
      ...item, ...strokeGeometry(run), id: i === 0 ? item.id : id(), angle: 0, version: (item.version ?? 1) + 1,
    }));
  });
}

export function strokeGeometry(samples: Sample[]) {
  const [x, y] = samples[0];
  const points = samples.map(([xx, yy]): Point => [xx - x, yy - y]);
  const { width, height } = pointBounds(points);
  return { x, y, points, width, height, pressures: samples.map(sample => sample[2]) };
}

export function sceneForSave(scene: Scene): Scene {
  const elements = visible(scene);
  const used = new Set(elements.map(item => item.fileId));
  return { ...scene, elements, files: Object.fromEntries(Object.entries(scene.files).filter(([id]) => used.has(id))) };
}
