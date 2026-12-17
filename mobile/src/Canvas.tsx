import { Buffer } from 'buffer';
import { randomUUID } from 'expo-crypto';
import * as DocumentPicker from 'expo-document-picker';
import { ImageManipulator, SaveFormat } from 'expo-image-manipulator';
import { launchImageLibraryAsync } from 'expo-image-picker';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, Alert, Pressable, ScrollView, StyleSheet, View } from 'react-native';
import { CanvasPdf, type CanvasImage } from './CanvasPdf';
import { classifyOCR, correctOCRText, formulaCard, formulaContext, formulaGroups, updateFormulaCards, type OCRItem } from './canvasMath';
import { canvasNative, getCanvasView } from './canvasNative';
import {
  bounds, contains, enclosed, erase, hit, pageHeight, pointBounds, resizeByHandle, resizeElement, sceneMime,
  sceneForSave, sheetWidth, strokeGeometry, union, visible,
  type Element, type Marker, type Nib, type Paper, type Point, type Sample, type Scene, type Shape, type Tool,
} from './canvasScene';
import { readPdf, removeCached, sharePdf } from './files';
import type { Media } from './model';
import { Action, Button, Field, Layer, Row, Sheet, Txt, styles, useBack, useUI } from './ui';

export { editableScene } from './canvasScene';

type Icon = Parameters<typeof Action>[0]['icon'];
type Panel = 'brush' | 'paper' | 'markers' | 'insert' | 'ocr' | 'selection';
type Entry = { type: 'text' | 'formula' | 'pin'; point: Point; id?: string; ids?: string[]; latex?: boolean };
type StrokeStyle = NonNullable<Element['strokeStyle']>;
const colors = ['#262423', '#4b5e82', '#246bba', '#16764f', '#b03a4a', '#b96529', '#8a52a3', '#e7bf43'];
const shapes: Shape[] = ['rectangle', 'ellipse', 'diamond', 'line', 'arrow'];
const maxHistory = 60;
const id = () => randomUUID().replace(/-/g, '');

function textSize(text: string, size: number, x: number) {
  const maxWidth = Math.max(100, sheetWidth - x - 24);
  const approx = Math.floor(maxWidth / (size * 0.62));
  const lines = text.split('\n').flatMap(line => line.match(new RegExp(`.{1,${Math.max(1, approx)}}`, 'gu')) ?? ['']);
  return {
    width: Math.min(maxWidth, Math.max(48, ...lines.map(line => 12 + line.length * size * 0.62))),
    height: Math.max(size * 1.4, lines.length * size * 1.4 + 8),
  };
}

function formulaSource(item: Element) {
  if (item.customData?.formula) return { text: item.customData.formula, latex: false };
  const ocr = item.customData?.ocr as { sourceLatex?: string } | undefined;
  if (ocr?.sourceLatex) return { text: ocr.sourceLatex, latex: true };
  return undefined;
}

function withoutIds(items: Element[], ids: Set<string>) {
  return items.filter(item => !ids.has(item.id));
}

function mirroredSelection(scene: Scene, ids: string[], delta: Point) {
  const set = new Set(ids);
  return scene.elements.map(item => set.has(item.id) && !item.locked
    ? { ...item, x: item.x + delta[0], y: Math.max(0, item.y + delta[1]), version: (item.version ?? 1) + 1 }
    : item);
}

export function Canvas({ media, scene, close, save, limit, pdfs, remove }: {
  media?: Media; scene: Scene; close: () => void; save: (media: Media) => boolean; limit: number; pdfs: Media[]; remove?: () => void;
}) {
  const { c, t } = useUI();
  const Stage = getCanvasView();
  const [value, setValue] = useState(scene);
  const latest = useRef(scene);
  const [history, setHistory] = useState({ undo: 0, redo: 0 });
  const snapshots = useRef({ undo: [] as Scene[], redo: [] as Scene[] });
  const [title, setTitle] = useState(media?.title || 'Canvas');
  const [renaming, setRenaming] = useState(false);
  const [tool, setTool] = useState<Tool>('pen');
  const previousTool = useRef<Tool>('pen');
  const [nib, setNib] = useState<Nib>('pen');
  const [color, setColor] = useState(colors[0]);
  const [width, setWidth] = useState(3);
  const [fill, setFill] = useState(false);
  const [lineStyle, setLineStyle] = useState<StrokeStyle>('solid');
  const [stabilizer, setStabilizer] = useState('light');
  const [holdSnap, setHoldSnap] = useState(true);
  const [fingerInk, setFingerInk] = useState(false);
  const [eraserRadius, setEraserRadius] = useState(12);
  const [precision, setPrecision] = useState(true);
  const [shape, setShape] = useState<Shape>('rectangle');
  const [selection, setSelection] = useState<string[]>([]);
  const [navigation, setNavigation] = useState<{ key: number; y?: number }>({ key: 0 });
  const [palette, setPalette] = useState<Point>();
  const [stageSize, setStageSize] = useState({ width: 0, height: 0 });
  const [panel, setPanel] = useState<Panel>();
  const [review, setReview] = useState<{ items: OCRItem[]; ids: string[]; point: Point }>();
  const [entry, setEntry] = useState<Entry>();
  const [draft, setDraft] = useState('');
  const [font, setFont] = useState(2);
  const [parent, setParent] = useState<string>();
  const [markerQuery, setMarkerQuery] = useState('');
  const [pdf, setPdf] = useState<string>();
  const [working, setWorking] = useState<string>();
  const [ocrRunning, setOCRRunning] = useState(false);
  const cancelOCR = useRef(false);
  const busy = useRef(false);
  const lastPoint = useRef<Point>([48, 62]);
  const clipboard = useRef<{ scene: Scene; ids: string[] } | undefined>(undefined);
  const serialized = useMemo(() => JSON.stringify({
    version: 1, paper: value.paper, elements: value.elements, markers: value.markers, files: {},
  }), [value.paper, value.elements, value.markers]);
  const files = useMemo(() => JSON.stringify(value.files), [value.files]);
  const active = useMemo(() => visible(value).filter(item => selection.includes(item.id)), [value, selection]);
  const mathKey = JSON.stringify(formulaGroups(value));
  const previousMathKey = useRef(mathKey);
  const changed = value !== scene || title !== (media?.title || 'Canvas');

  useEffect(() => {
    const subscription = canvasNative().addListener('onCanvasOCRProgress', ({ phase, fraction }) => {
      if (!busy.current || cancelOCR.current) return;
      if (phase === 'checking') setWorking(t('Sprawdzanie plików GLM-OCR…', 'Verifying GLM-OCR files…'));
      else if (phase === 'loading') setWorking(t('Ładowanie GLM-OCR w MLX…', 'Loading GLM-OCR in MLX…'));
      else if (phase === 'recognizing') setWorking(t('Rozpoznawanie pisma…', 'Recognizing handwriting…'));
      else setWorking(t('Pobieranie GLM-OCR', 'Downloading GLM-OCR') + ` · ${Math.round(fraction * 100)}%`);
    });
    return () => subscription.remove();
  }, [t]);

  useEffect(() => {
    if (previousMathKey.current === mathKey) return;
    previousMathKey.current = mathKey;
    let active = true;
    const timer = setTimeout(() => {
      const current = latest.current;
      updateFormulaCards(current).then(result => {
        if (!active || result === current || busy.current || JSON.stringify(formulaGroups(latest.current)) !== mathKey) return;
        const byId = new Map(result.elements.map(item => [item.id, item]));
        const elements = latest.current.elements.map(item => {
          const updated = byId.get(item.id);
          if (!updated || item.customData?.formula !== updated.customData?.formula || item === updated ||
              item.customData?.signature === updated.customData?.signature) return item;
          return { ...item, type: updated.type, fileId: updated.fileId, width: updated.width, height: updated.height,
            customData: updated.customData };
        });
        // Merge presentation updates into the current scene. Pencil strokes
        // made while SymPy was running still belong to the same draft.
        const files = { ...latest.current.files };
        for (const item of elements) {
          if (item.fileId && result.files[item.fileId]) files[item.fileId] = result.files[item.fileId];
        }
        latest.current = { ...latest.current, elements, files };
        setValue(latest.current);
      }).catch(() => undefined);
    }, 240);
    return () => { active = false; clearTimeout(timer); };
  }, [mathKey]);

  const updateHistory = () => setHistory({ undo: snapshots.current.undo.length, redo: snapshots.current.redo.length });
  const display = (next: Scene) => {
    latest.current = next;
    setValue(next);
  };
  const change = (next: Scene) => {
    if (latest.current === next) return;
    snapshots.current.undo.push(latest.current);
    if (snapshots.current.undo.length > maxHistory) snapshots.current.undo.shift();
    snapshots.current.redo = [];
    display(next);
    updateHistory();
  };
  const travel = (direction: 'undo' | 'redo') => {
    if (busy.current) return;
    const next = snapshots.current[direction].pop();
    if (!next) return;
    snapshots.current[direction === 'undo' ? 'redo' : 'undo'].push(latest.current);
    display(next);
    setSelection([]);
    updateHistory();
  };
  const selectTool = (next: Tool) => {
    if (tool !== next) previousTool.current = tool;
    setTool(next);
    if (next !== 'select' && next !== 'lasso') setSelection([]);
  };
  const select = (items: string[]) => { selectTool('select'); setSelection(items); };
  const jump = (y?: number) => setNavigation(n => ({ key: n.key + 1, ...(y === undefined ? {} : { y }) }));
  const exit = () => {
    if (busy.current) return;
    if (!changed) return close();
    Alert.alert(t('Odrzucić zmiany na kartce?', 'Discard canvas changes?'), undefined, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      { text: t('Odrzuć', 'Discard'), style: 'destructive', onPress: close },
    ]);
  };
  useBack(exit);

  const run = async (label: string, fn: () => Promise<void>) => {
    if (busy.current) return;
    busy.current = true;
    setWorking(label);
    try {
      await fn();
    } catch (error) {
      if (!cancelOCR.current) Alert.alert(label, error instanceof Error ? error.message : String(error));
    } finally {
      busy.current = false;
      cancelOCR.current = false;
      setOCRRunning(false);
      setWorking(undefined);
    }
  };

  const persist = () => void run(t('Zapisywanie kartki…', 'Saving canvas…'), async () => {
    if (media && !changed) return close();
    const current = latest.current;
    const ready = mathKey === JSON.stringify(formulaGroups(scene)) ? current : await updateFormulaCards(current);
    if (ready !== current) display(ready);
    const raw = JSON.stringify(sceneForSave(ready));
    if (Buffer.byteLength(raw, 'utf8') >= limit) throw new Error(t('Brak miejsca na canvas.', 'Canvas storage limit reached.'));
    const pages = await canvasNative().canvasPreviews(raw, limit);
    if (save({ ...media, id: media?.id ?? randomUUID(), kind: 'sheet', title: title.trim() || 'Canvas', files: [
      { mime: sceneMime, data: Buffer.from(raw, 'utf8').toString('base64') }, ...pages,
    ] })) close();
  });

  const openEntry = (next: Entry, initial = '') => {
    setPanel(undefined);
    setDraft(initial);
    setParent(next.id ? latest.current.markers.find(marker => marker.id === next.id)?.parentId ?? undefined : undefined);
    setEntry(next);
  };
  const openElement = (item: Element) => {
    if (item.locked) return;
    const point: Point = [item.x, item.y];
    const math = formulaSource(item);
    if (math) {
      openEntry({ type: 'formula', point, id: item.id, latex: math.latex }, math.text);
    } else if (item.type === 'text') {
      setFont(item.fontFamily ?? 2);
      openEntry({ type: 'text', point, id: item.id }, item.text);
    }
  };

  const options = useMemo(() => ({
    tool, fingerInk, holdSnap, strokeColor: color, backgroundColor: fill && shapes.includes(tool as Shape) ? color : 'transparent',
    strokeWidth: nib === 'highlighter' && tool === 'pen' ? Math.max(9, width * 4) : width,
    opacity: nib === 'highlighter' && tool === 'pen' ? 38 : 100, strokeStyle: lineStyle,
    customData: { nib: tool === 'pen' ? nib : 'pen' }, eraserRadius, stabilizer,
  }), [tool, fingerInk, holdSnap, color, width, nib, lineStyle, eraserRadius, stabilizer, fill]);

  const handleGesture = ({ tool: gesture, samples, zoom, taps, style }: {
    tool: Tool; samples: Sample[]; zoom: number; taps: number; style: Partial<Element>;
  }) => {
    if (busy.current || !samples.length) return;
    const s = latest.current;
    const path = samples.map(([x, y]): Point => [x, y]);
    const start = path[0], end = path[path.length - 1];
    lastPoint.current = end;
    const delta: Point = [end[0] - start[0], end[1] - start[1]];
    const drag = Math.hypot(...delta) > 5 / zoom;
    if (gesture === 'pen') {
      const { strokeColor, strokeWidth, opacity, customData } = style;
      change({ ...s, elements: [...s.elements, { id: id(), type: 'freedraw', ...strokeGeometry(samples),
        strokeColor, strokeWidth, opacity, customData }] });
    } else if (shapes.includes(gesture as Shape)) {
      if (!drag) return;
      const b = pointBounds([start, end]);
      const shapeGeometry = gesture === 'line' || gesture === 'arrow'
        ? { x: start[0], y: start[1], width: b.width, height: b.height, points: [[0, 0], delta] as Point[] } : b;
      change({ ...s, elements: [...s.elements, { id: id(), type: gesture, ...shapeGeometry,
        strokeColor: color, strokeWidth: width, backgroundColor: fill ? color : 'transparent', strokeStyle: lineStyle }] });
    } else if (gesture === 'eraser') {
      const elements = erase(s.elements, path, eraserRadius, precision, id);
      if (elements.length !== s.elements.length || elements.some((item, index) => item !== s.elements[index])) change({ ...s, elements });
    } else if (gesture === 'lasso') {
      const found = path.length > 2 ? visible(s).filter(item => item.type === 'freedraw' &&
        !item.locked && enclosed(item, path)).map(item => item.id) : [];
      setSelection(found);
      if (found.length) setPanel('ocr');
    } else if (gesture === 'select') {
      const items = visible(s);
      const selected = items.filter(item => selection.includes(item.id) && !item.locked);
      const hitItem = items.findLast(item => hit(item, start, 8 / zoom));
      const group = selected.length ? union(selected) : undefined;
      const resized = drag && group ? resizeByHandle(group, start, delta, 14 / zoom) : undefined;
      if (resized && group) {
        change({ ...s, elements: s.elements.map(item => selected.includes(item) ? resizeElement(item, group, resized) : item) });
      } else if (drag && group && contains(group, start, 8 / zoom)) {
        change({ ...s, elements: mirroredSelection(s, selected.map(item => item.id), delta) });
      } else if (drag && hitItem && !hitItem.locked) {
        setSelection([hitItem.id]);
        change({ ...s, elements: mirroredSelection(s, [hitItem.id], delta) });
      } else if (drag) {
        const rect = pointBounds([start, end]);
        setSelection(items.filter(item => {
          const b = bounds(item);
          return !item.locked && contains(rect, [b.x + b.width / 2, b.y + b.height / 2]);
        }).map(item => item.id));
      } else if (hitItem) {
        setSelection([hitItem.id]);
        if (taps > 1) openElement(hitItem);
      } else {
        setSelection([]);
      }
    } else if (gesture === 'text' || gesture === 'formula' || gesture === 'pin') {
      if (gesture === 'pin') {
        const marker = s.markers.find(pin => Math.abs((pin.y ?? 0) - start[1]) < 12 && start[0] >= (pin.x ?? 24)
          && start[0] <= (pin.x ?? 24) + 160);
        openEntry({ type: 'pin', point: start, id: marker?.id }, marker?.title);
      } else {
        const item = visible(s).findLast(item => (gesture === 'text' ? item.type === 'text' : !!formulaSource(item)) && hit(item, start, 5));
        if (item) openElement(item);
        else openEntry({ type: gesture, point: start });
      }
    }
  };

  const applyEntry = () => {
    const source = draft.trim();
    if (!source || !entry) return;
    void run(t('Wstawianie', 'Insert'), async () => {
      const s = latest.current;
      const [x, y] = entry.point;
      if (entry.type === 'pin') {
        const target = s.markers.find(item => item.id === entry.id);
        const marker = { ...target, id: target?.id ?? id(), x: target?.x ?? x, y: target?.y ?? y,
          title: source, parentId: parent ?? null, color: target?.color ?? color, order: target?.order ?? s.markers.length };
        change({ ...s, markers: target ? s.markers.map(item => item.id === target.id ? marker : item) : [...s.markers, marker] });
      } else {
        const target = s.elements.find(item => item.id === entry.id);
        const base = { x, y, ...target, id: target?.id ?? id(), strokeColor: target?.strokeColor ?? color,
          version: (target?.version ?? 0) + 1 };
        let item: Element;
        let files = s.files;
        if (entry.type === 'formula') {
          if (entry.latex) {
            const card = await formulaCard(source, undefined, true);
            const fileId = id();
            files = { ...files, [fileId]: { id: fileId, dataURL: card.dataURL, mimeType: 'image/svg+xml', created: Date.now() } };
            item = { ...base, type: 'image', fileId, width: card.width, height: card.height,
              customData: { ocr: { sourceLatex: source } } };
          } else {
            item = { ...base, type: 'image', customData: { formula: source, renderedSource: source } };
          }
        } else {
          const size = target?.fontSize ?? 21;
          item = { ...base, type: 'text', text: source, fontSize: size, fontFamily: font, ...textSize(source, size, base.x) };
        }
        const removed = new Set(entry.ids ?? []);
        const elements = withoutIds(s.elements, removed);
        const next = { ...s, files, elements: target ? elements.map(el => el.id === item.id ? item : el) : [...elements, item] };
        change(entry.type === 'formula' && !entry.latex ? await updateFormulaCards(next) : next);
        select([item.id]);
      }
      setEntry(undefined);
    });
  };

  const imageFrom = (image: CanvasImage, marker = false) => {
    const s = latest.current;
    const [pointX, y] = lastPoint.current;
    const x = Math.min(120, pointX);
    const scale = Math.min(1, (sheetWidth - x - 24) / image.width, (pageHeight * 0.85) / image.height);
    const fileId = id();
    const item: Element = { id: id(), type: 'image', x, y, width: image.width * scale, height: image.height * scale, fileId,
      customData: pdf ? { pdfCrop: true } : undefined };
    const markers = marker ? [...s.markers, { id: id(), x, y: Math.max(0, y - 16), title: 'PDF', order: s.markers.length }] : s.markers;
    change({ ...s, markers, elements: [...s.elements, item], files: { ...s.files, [fileId]: {
      id: fileId, mimeType: image.mime, dataURL: `data:${image.mime};base64,${image.data}`, created: Date.now(),
    } } });
    select([item.id]);
    setPdf(undefined);
  };
  const pickImage = () => {
    setPanel(undefined);
    void run(t('Otwieranie zdjęcia…', 'Opening photo…'), async () => {
      const pick = await launchImageLibraryAsync({ mediaTypes: ['images'], quality: 1 });
      if (pick.canceled) return;
      const asset = pick.assets[0];
      const ctx = ImageManipulator.manipulate(asset.uri);
      try {
        if (Math.max(asset.width, asset.height) > 2200) ctx.resize(asset.width > asset.height ? { width: 2200 } : { height: 2200 });
        const image = await ctx.renderAsync();
        try {
          const result = await image.saveAsync({ format: SaveFormat.JPEG, compress: 0.87, base64: true });
          removeCached(result.uri);
          if (result.base64) imageFrom({ data: result.base64, width: result.width, height: result.height, mime: 'image/jpeg' });
        } finally { image.release(); }
      } finally { ctx.release(); }
    });
  };
  const pickPdf = () => {
    setPanel(undefined);
    void run(t('Otwieranie PDF…', 'Opening PDF…'), async () => {
      const pick = await DocumentPicker.getDocumentAsync({ type: 'application/pdf', copyToCacheDirectory: true });
      if (!pick.canceled) setPdf(await readPdf(pick.assets[0].uri, 24 * 1024 * 1024));
    });
  };
  const exportPdf = () => {
    setPanel(undefined);
    void run(t('Tworzenie PDF…', 'Creating PDF…'), async () =>
      sharePdf(title, { mime: 'application/pdf', data: await canvasNative().canvasPDF(JSON.stringify(latest.current)) }));
  };
  const recognize = (mode: 'formula' | 'text' | 'auto') => {
    const s = latest.current;
    const strokes = visible(s).filter(item => selection.includes(item.id) && item.type === 'freedraw');
    if (!strokes.length || busy.current) return;
    setPanel(undefined);
    cancelOCR.current = false;
    setOCRRunning(true);
    const region = union(strokes);
    void run('GLM-OCR', async () => {
      const ids = strokes.map(item => item.id);
      const point: Point = [Math.max(0, region.x), Math.max(0, region.y)];
      const raw = JSON.stringify({ ...s, elements: strokes, files: {} });
      if (mode === 'text') {
        const result = await canvasNative().recognizeCanvas(raw, ids, 'text');
        if (cancelOCR.current) return;
        const cleaned = await correctOCRText(result).catch(() => result);
        if (!cancelOCR.current) openEntry({ type: 'text', point, ids }, cleaned);
        return;
      }
      const text = mode === 'auto' ? await canvasNative().recognizeCanvas(raw, ids, 'text') : '';
      if (cancelOCR.current) return;
      const formula = await canvasNative().recognizeCanvas(raw, ids, 'formula');
      if (cancelOCR.current) return;
      const context = formulaContext(s, point[1]);
      const items = await classifyOCR(text, formula, context.map(item => item.customData!.formula!));
      if (cancelOCR.current) return;
      if (!items.length) throw new Error(t('Nie rozpoznano pisma w zaznaczeniu.', 'No handwriting was recognized in the selection.'));
      if (items.length === 1) {
        const item = items[0];
        if (item.kind === 'unit_suffix') {
          const prior = context.at(-1);
          if (prior) {
            openEntry({ type: 'formula', point: [prior.x, prior.y], id: prior.id, ids },
              `${prior.customData?.formula} ${item.suffix}`);
            return;
          }
        }
        const text = item.kind === 'text' || item.kind === 'unit_suffix';
        const content = item.formula || item.sourceLatex || item.text || '';
        const normalized = text ? await correctOCRText(content).catch(() => content) : content;
        if (!cancelOCR.current) openEntry({ type: text ? 'text' : 'formula', point, ids, latex: item.kind === 'latex' }, normalized);
      } else {
        const corrected = await Promise.all(items.map(async item => item.kind === 'text' && item.text
          ? { ...item, text: await correctOCRText(item.text).catch(() => item.text) } : item));
        if (!cancelOCR.current) setReview({ items: corrected, ids, point });
      }
    });
  };

  const applyReview = () => {
    if (!review) return;
    void run('GLM-OCR', async () => {
      const scene = latest.current;
      const [x, top] = review.point;
      let y = top;
      const objects: Element[] = [];
      const files = { ...scene.files };
      for (const recognized of review.items) {
        const source = (recognized.formula || recognized.sourceLatex || recognized.text || '').trim();
        if (!source) continue;
        const base = { id: id(), x, y };
        if (recognized.kind === 'text' || recognized.kind === 'unit_suffix') {
          const size = textSize(source, 21, x);
          objects.push({ ...base, type: 'text', text: source, fontSize: 21, strokeColor: color, ...size });
          y += size.height + 8;
        } else {
          const card = await formulaCard(source, undefined, recognized.kind === 'latex');
          const fileId = id();
          files[fileId] = { id: fileId, dataURL: card.dataURL, mimeType: 'image/svg+xml', created: Date.now() };
          const customData = recognized.kind === 'latex'
            ? { ocr: { sourceLatex: source } } : { formula: source, renderedSource: source };
          objects.push({ ...base, type: 'image', fileId, width: card.width, height: card.height, customData });
          y += card.height + 16;
        }
      }
      let next = await updateFormulaCards({ ...scene, files,
        elements: [...withoutIds(scene.elements, new Set(review.ids)), ...objects] });
      y = top;
      const byId = new Map(objects.map((item, index) => [item.id, index]));
      const corrected = [...next.elements];
      const ordered = corrected.filter(item => byId.has(item.id)).sort((a, b) => byId.get(a.id)! - byId.get(b.id)!);
      const positions = new Map(ordered.map(item => {
        const previous = y;
        y += (item.height ?? 38) + 10;
        return [item.id, previous];
      }));
      next = { ...next, elements: corrected.map(item =>
        positions.has(item.id) ? { ...item, y: positions.get(item.id)! } : item) };
      change(next);
      select(objects.map(item => item.id));
      setReview(undefined);
    });
  };

  const modifySelected = (apply: (item: Element) => Element, includeLocked = false) => {
    const s = latest.current;
    const ids = new Set(selection);
    change({ ...s, elements: s.elements.map(item => ids.has(item.id) && (includeLocked || !item.locked)
      ? { ...apply(item), version: (item.version ?? 1) + 1 } : item) });
  };
  const deleteSelected = () => {
    setPanel(undefined);
    const s = latest.current;
    const ids = new Set(active.filter(item => !item.locked).map(item => item.id));
    if (ids.size) change({ ...s, elements: withoutIds(s.elements, ids) });
    setSelection([]);
  };
  const duplicate = (from: Scene, ids: string[]) => {
    const s = latest.current;
    const selected = new Set(ids);
    const copies = visible(from).filter(item => selected.has(item.id))
      .map(item => ({ ...item, id: id(), x: item.x + 24, y: item.y + 24, locked: false, version: 1 }));
    const files = { ...s.files };
    for (const item of copies) {
      const file = item.fileId && from.files[item.fileId];
      if (file) files[file.id] = file;
    }
    change({ ...s, files, elements: [...s.elements, ...copies] });
    select(copies.map(item => item.id));
    setPanel(undefined);
  };
  const copy = () => {
    if (!active.length) return;
    clipboard.current = { scene: latest.current, ids: selection };
    const text = active.map(item => formulaSource(item)?.text || item.text || '').filter(Boolean).join('\n');
    if (text) void canvasNative().copyCanvasText(text).catch(() => undefined);
    setPanel(undefined);
  };
  const paste = (system = false) => {
    const saved = clipboard.current;
    if (saved && !system) return duplicate(saved.scene, saved.ids);
    setPanel(undefined);
    void run(t('Wklej', 'Paste'), async () => {
      const item = await canvasNative().canvasPasteboard();
      if (!item) return;
      if ('text' in item) openEntry({ type: 'text', point: lastPoint.current }, item.text.slice(0, 8192));
      else imageFrom(item);
    });
  };
  const orderSelected = (forward: boolean) => {
    const s = latest.current;
    const picked = new Set(active.filter(item => !item.locked).map(item => item.id));
    const selected = s.elements.filter(item => picked.has(item.id));
    const rest = withoutIds(s.elements, picked);
    change({ ...s, elements: forward ? [...rest, ...selected] : [...selected, ...rest] });
  };

  const markerEntries = useMemo(() => {
    const ids = new Set(value.markers.map(marker => marker.id));
    const sorted = [...value.markers].sort((a, b) => (a.order ?? 0) - (b.order ?? 0) || (a.y ?? 0) - (b.y ?? 0));
    const seen = new Set<string>();
    const list: { marker: Marker; depth: number }[] = [];
    const visit = (marker: Marker, depth: number) => {
      if (seen.has(marker.id)) return;
      seen.add(marker.id);
      list.push({ marker, depth });
      sorted.filter(item => item.parentId === marker.id).forEach(item => visit(item, depth + 1));
    };
    sorted.filter(item => !ids.has(item.parentId ?? '')).forEach(item => visit(item, 0));
    sorted.forEach(item => visit(item, 0));
    return list;
  }, [value.markers]);
  const editMarker = (marker: Marker) => openEntry({
    type: 'pin', point: [marker.x ?? 24, marker.y ?? 0], id: marker.id,
  }, marker.title);
  const setMarker = (marker: Marker, patch: Partial<Marker>) => {
    const s = latest.current;
    change({ ...s, markers: s.markers.map(item => item.id === marker.id ? { ...item, ...patch } : item) });
  };
  const deleteMarker = (markerId: string) => {
    const s = latest.current;
    const marker = s.markers.find(item => item.id === markerId);
    change({ ...s, markers: s.markers.filter(item => item.id !== markerId)
      .map(item => item.parentId === markerId ? { ...item, parentId: marker?.parentId } : item) });
    setEntry(undefined);
  };
  const validParents = entry?.type === 'pin' ? markerEntries.filter(({ marker }) => {
    let candidate: Marker | undefined = marker;
    const seen = new Set<string>();
    while (candidate && !seen.has(candidate.id)) {
      if (candidate.id === entry.id) return false;
      seen.add(candidate.id);
      candidate = value.markers.find(item => item.id === candidate?.parentId);
    }
    return true;
  }) : [];

  const tools: [Tool, Icon, string][] = [
    ['hand', 'hand-left-outline', t('Przesuwanie kartki', 'Pan')],
    ['select', 'scan-outline', t('Zaznaczanie', 'Selection')],
    ['pen', 'pencil-outline', t('Pióro', 'Pen')],
    ['eraser', 'backspace-outline', t('Gumka', 'Eraser')],
    ['lasso', 'sparkles-outline', t('Magiczne lasso', 'Magic lasso')],
    ['text', 'text-outline', t('Tekst', 'Text')],
    ['formula', 'calculator-outline', t('Wzór', 'Formula')],
    ['pin', 'bookmark-outline', t('Znacznik', 'Marker')],
  ];
  const shapeLabels: Record<Shape, string> = {
    rectangle: t('Prostokąt', 'Rectangle'), ellipse: t('Elipsa', 'Ellipse'), diamond: t('Romb', 'Diamond'),
    line: t('Linia', 'Line'), arrow: t('Strzałka', 'Arrow'),
  };
  const paperLabels: Record<Paper, string> = {
    dots: t('Kropki', 'Dots'), grid: t('Kratka', 'Grid'), ruled: t('Linie', 'Ruled'), blank: t('Gładka', 'Blank'),
  };
  const panelTitle: Record<Panel, string> = {
    brush: t('Narzędzia', 'Tools'), paper: t('Papier', 'Paper'), markers: t('Znaczniki i wyszukiwanie', 'Markers and search'),
    insert: t('Wstaw i eksportuj', 'Insert and export'), ocr: 'GLM-OCR', selection: t('Zaznaczenie', 'Selection'),
  };
  const setInkColor = (next: string) => {
    setColor(next);
    if (active.length && tool === 'select') modifySelected(item => ({ ...item, strokeColor: next }));
  };

  return <Layer>
    <View style={[styles.top, { paddingHorizontal: 10 }]}>
      <Action icon="close" label={t('Zamknij', 'Close')} onPress={exit} disabled={!!working} />
      <Pressable onPress={() => setRenaming(true)} accessibilityRole="button" disabled={!!working} style={styles.grow}>
        <Txt numberOfLines={1} style={{ fontWeight: '700' }}>{title}</Txt>
      </Pressable>
      <Action icon="arrow-undo-outline" label={t('Cofnij', 'Undo')} disabled={!history.undo || !!working} onPress={() => travel('undo')} />
      <Action icon="arrow-redo-outline" label={t('Ponów', 'Redo')} disabled={!history.redo || !!working} onPress={() => travel('redo')} />
      <Button solid label={t('Gotowe', 'Done')} onPress={persist} disabled={!!working} />
    </View>
    <View style={{ borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
      <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={{ alignItems: 'center', paddingHorizontal: 8 }} keyboardShouldPersistTaps="handled">
        {tools.map(([key, icon, label]) => <Action key={key} icon={icon} label={label} active={tool === key}
          onPress={() => tool === key && (key === 'pen' || key === 'eraser') ? setPanel('brush') : selectTool(key)} />)}
        <Action icon="shapes-outline" label={t('Kształty', 'Shapes')} active={shapes.includes(tool as Shape)} onPress={() => {
          selectTool(shape); setPanel('brush');
        }} />
        <Action icon="options-outline" label={t('Ustawienia narzędzi', 'Tool settings')} onPress={() => setPanel('brush')} />
        <Action icon="grid-outline" label={panelTitle.paper} onPress={() => setPanel('paper')} />
        <Action icon="list-outline" label={panelTitle.markers} onPress={() => setPanel('markers')} />
        <Action icon="add-circle-outline" label={panelTitle.insert} onPress={() => setPanel('insert')} />
        <Action icon="contract-outline" label={t('Dopasuj szerokość', 'Fit to width')} onPress={() => jump()} />
      </ScrollView>
    </View>
    {!!active.length && <View style={[styles.row, { paddingHorizontal: 12, justifyContent: 'space-between' }]}>
      <Txt muted>{active.length} · {t('Zaznaczenie', 'Selection')}</Txt>
      <View style={styles.row}>
        {active.some(item => item.type === 'freedraw') && <Action icon="sparkles-outline" label="GLM-OCR" onPress={() => setPanel('ocr')} />}
        <Action icon="ellipsis-horizontal" label={panelTitle.selection} onPress={() => setPanel('selection')} />
        <Action icon="trash-outline" label={t('Usuń zaznaczenie', 'Delete selection')}
          disabled={active.every(item => !!item.locked)} onPress={deleteSelected} />
      </View>
    </View>}
    <View style={[styles.grow, { backgroundColor: c.wash }]} onLayout={e => setStageSize(e.nativeEvent.layout)}>
      <Stage style={StyleSheet.absoluteFill} scene={serialized} files={files} options={options} selection={selection} navigation={navigation}
        pointerEvents={working || panel || palette || entry || review || pdf || renaming ? 'none' : 'auto'}
        onCanvasGesture={e => handleGesture(e.nativeEvent)}
        onCanvasAction={e => {
          if (busy.current || panel || entry || review || pdf || renaming) return;
          switch (e.nativeEvent.action) {
            case 'eraser': selectTool(tool === 'eraser' ? previousTool.current : 'eraser'); break;
            case 'previous': selectTool(previousTool.current); break;
            case 'palette': {
              const { x, y } = e.nativeEvent;
              if (x !== undefined && y !== undefined) setPalette(current => current ? undefined : [x, y]);
              else setPanel('brush');
              break;
            }
            case 'undo': travel('undo'); break;
            case 'redo': travel('redo'); break;
            case 'copy': copy(); break;
            case 'paste': paste(); break;
            case 'all': select(visible(latest.current).map(item => item.id)); break;
            case 'duplicate': if (selection.length) duplicate(latest.current, selection); break;
            case 'delete': deleteSelected(); break;
            case 'escape': if (palette) setPalette(undefined); else if (selection.length) setSelection([]); else exit(); break;
          }
        }} />
      {palette && <View style={StyleSheet.absoluteFill} accessibilityViewIsModal>
        <Pressable style={StyleSheet.absoluteFill} onPress={() => setPalette(undefined)} accessibilityRole="button"
          accessibilityLabel={t('Zamknij paletę', 'Close palette')} />
        <View style={[styles.row, { position: 'absolute', maxWidth: 292, flexWrap: 'wrap',
          left: Math.max(8, Math.min(stageSize.width - 300, palette[0] - 140)),
          top: Math.max(8, Math.min(stageSize.height - 106, palette[1] - 110)),
          padding: 8, gap: 6, backgroundColor: c.paper, borderColor: c.line, borderWidth: 1,
          borderRadius: 16, shadowColor: '#000', shadowOpacity: 0.18, shadowRadius: 14 }]}>
          {colors.map(next => <Pressable key={next} accessibilityRole="button" accessibilityLabel={next}
            accessibilityState={{ selected: next === color }}
            onPress={() => { setInkColor(next); selectTool('pen'); setPalette(undefined); }}
            style={{ width: 28, height: 28, borderRadius: 14, backgroundColor: next }} />)}
          <Action icon="pencil-outline" label={t('Pióro', 'Pen')} onPress={() => { selectTool('pen'); setPalette(undefined); }} />
          <Action icon="backspace-outline" label={t('Gumka', 'Eraser')} onPress={() => { selectTool('eraser'); setPalette(undefined); }} />
          <Action icon="arrow-undo-outline" label={t('Cofnij', 'Undo')} disabled={!history.undo}
            onPress={() => { travel('undo'); setPalette(undefined); }} />
          <Action icon="options-outline" label={panelTitle.brush} onPress={() => { setPalette(undefined); setPanel('brush'); }} />
        </View>
      </View>}
      {!!working && <View accessibilityLiveRegion="polite" style={[StyleSheet.absoluteFill, styles.center, { backgroundColor: '#17171636' }]}>
        <View style={[styles.row, { backgroundColor: c.paper, padding: 14, gap: 10, borderRadius: 16 }]}>
          <ActivityIndicator color={c.accent} />
          <Txt>{working}</Txt>
          {ocrRunning && <Button quiet label={t('Anuluj', 'Cancel')} onPress={() => {
            cancelOCR.current = true;
            setOCRRunning(false);
            setWorking(t('Anulowanie…', 'Cancelling…'));
            void canvasNative().cancelCanvasOCR().catch(() => undefined);
          }} />}
        </View>
      </View>}
    </View>

    {panel && <Sheet title={panelTitle[panel]} close={() => setPanel(undefined)}>
      {panel === 'brush' && <>
        <View style={[styles.row, { flexWrap: 'wrap' }]}>
          {colors.map(next => <Pressable key={next} accessibilityRole="button" accessibilityLabel={next}
            accessibilityState={{ selected: next === color }} onPress={() => setInkColor(next)}
            style={{ width: 38, height: 38, padding: 5, borderColor: c.ink, borderWidth: color === next ? 1 : 0, borderRadius: 20 }}>
            <View style={[styles.grow, { backgroundColor: next, borderRadius: 20 }]} />
          </Pressable>)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          {([
            ['pen', t('Pióro', 'Pen')], ['fountain', t('Stalówka', 'Fountain pen')],
            ['brush', t('Pędzel', 'Brush')], ['highlighter', t('Zakreślacz', 'Highlighter')],
          ] as [Nib, string][]).map(([key, label]) => <Button key={key} label={label} active={tool === 'pen' && nib === key}
            onPress={() => { setNib(key); selectTool('pen'); }} />)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          {shapes.map(key => <Button key={key} label={shapeLabels[key]} active={tool === key}
            onPress={() => { setShape(key); selectTool(key); }} />)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          {([
            ['solid', t('Ciągła', 'Solid')], ['dashed', t('Kreskowana', 'Dashed')], ['dotted', t('Kropkowana', 'Dotted')],
          ] as [StrokeStyle, string][]).map(([key, label]) => <Button key={key} label={label} active={lineStyle === key} onPress={() => setLineStyle(key)} />)}
          <Button label={t('Wypełnienie', 'Fill')} active={fill} onPress={() => setFill(!fill)} />
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          <Txt muted>{t('Grubość', 'Width')}</Txt>
          {[1.5, 3, 5, 7].map(size => <Button key={size} label={String(size)} active={width === size} onPress={() => setWidth(size)} />)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          <Txt muted>{t('Gumka', 'Eraser')}</Txt>
          <Button label={t('Precyzyjna', 'Precision')} active={precision} onPress={() => { selectTool('eraser'); setPrecision(true); }} />
          <Button label={t('Całe pociągnięcie', 'Whole stroke')} active={!precision} onPress={() => { selectTool('eraser'); setPrecision(false); }} />
          {[6, 12, 24].map(size => <Button key={size} label={String(size)} active={eraserRadius === size} onPress={() => setEraserRadius(size)} />)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          <Txt muted>{t('Stabilizacja', 'Stabilization')}</Txt>
          {[
            ['none', t('Brak', 'Off')], ['light', t('Lekka', 'Light')], ['strong', t('Mocna', 'Strong')],
          ].map(([key, label]) => <Button key={key} label={label} active={stabilizer === key} onPress={() => setStabilizer(key)} />)}
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          <Button label={t('Rysowanie palcem', 'Draw with finger')} active={fingerInk} onPress={() => setFingerInk(!fingerInk)} />
          <Button label={t('Przytrzymaj, by wyprostować', 'Hold to straighten')} active={holdSnap} onPress={() => setHoldSnap(!holdSnap)} />
        </View>
      </>}
      {panel === 'paper' && <>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 8 }]}>
          {(Object.keys(paperLabels) as Paper[]).map(key => <Button key={key} label={paperLabels[key]} active={value.paper === key}
            onPress={() => change({ ...latest.current, paper: key })} />)}
        </View>
        <Button label={t('Następna strona', 'Next page')} icon="add-outline" onPress={() => {
          const y = Math.max(lastPoint.current[1], ...visible(latest.current).map(item => bounds(item).y + bounds(item).height));
          const next = (Math.floor(y / pageHeight) + 1) * pageHeight;
          lastPoint.current = [48, next + 62];
          jump(next);
          setPanel(undefined);
        }} />
        {remove && <Row icon="trash-outline" label={t('Usuń kartkę', 'Delete canvas')} onPress={() =>
          Alert.alert(t('Usunąć kartkę?', 'Delete canvas?'), undefined, [
            { text: t('Anuluj', 'Cancel'), style: 'cancel' },
            { text: t('Usuń', 'Delete'), style: 'destructive', onPress: remove },
          ])} />}
        <Row icon="trash-outline" label={t('Wyczyść kartkę', 'Clear canvas')} onPress={() =>
          Alert.alert(t('Wyczyścić kartkę?', 'Clear canvas?'), undefined, [
            { text: t('Anuluj', 'Cancel'), style: 'cancel' },
            { text: t('Wyczyść', 'Clear'), style: 'destructive', onPress: () => {
              change({ ...latest.current, elements: [], markers: [], files: {} }); setSelection([]); setPanel(undefined);
            } },
          ])} />
      </>}
      {panel === 'markers' && <>
        <Field value={markerQuery} onChangeText={setMarkerQuery} placeholder={t('Szukaj znacznika, wzoru lub tekstu', 'Find a marker, formula or text')} />
        <Button label={t('Dodaj znacznik', 'Add marker')} icon="add-outline"
          onPress={() => openEntry({ type: 'pin', point: lastPoint.current })} />
        {markerEntries.filter(({ marker }) => marker.title.toLocaleLowerCase().includes(markerQuery.trim().toLocaleLowerCase()))
          .map(({ marker, depth }) => <View key={marker.id} style={[styles.row, { paddingLeft: Math.min(6, depth) * 12 }]}>
            <Action icon={marker.done ? 'checkbox-outline' : 'square-outline'} label={t('Zmień status', 'Toggle completion')}
              color={marker.color ?? undefined} onPress={() => setMarker(marker, { done: !marker.done })} />
            <Pressable accessibilityRole="button" style={styles.grow} onPress={() => { jump(marker.y ?? 0); setPanel(undefined); }}>
              <Txt>{marker.title}</Txt>
            </Pressable>
            <Action icon="pencil-outline" label={t('Edytuj znacznik', 'Edit marker')} onPress={() => editMarker(marker)} />
          </View>)}
        {!!markerQuery.trim() && visible(value).filter(item =>
          (formulaSource(item)?.text || item.text || '').toLocaleLowerCase().includes(markerQuery.trim().toLocaleLowerCase()))
          .map(item => <Row key={item.id} icon={item.type === 'text' ? 'text-outline' : 'calculator-outline'}
            label={formulaSource(item)?.text || item.text || ''}
            onPress={() => { jump(item.y); select([item.id]); setPanel(undefined); }} />)}
      </>}
      {panel === 'insert' && <>
        <Row icon="image-outline" label={t('Dodaj zdjęcie', 'Add photo')} onPress={pickImage} />
        <Row icon="document-text-outline" label={t('Otwórz PDF', 'Open PDF')} onPress={pickPdf} />
        {pdfs.map(item => <Row key={item.id} icon="document-text-outline" label={item.title || 'PDF'}
          onPress={() => { setPanel(undefined); setPdf(item.files[0]?.data); }} />)}
        <Row icon="share-outline" label={t('Udostępnij jako PDF', 'Share as PDF')} onPress={exportPdf} />
        {!!clipboard.current && <Row icon="clipboard-outline" label={t('Wklej zaznaczenie', 'Paste selection')} onPress={() => paste()} />}
        <Row icon="clipboard-outline" label={t('Wklej ze schowka', 'Paste from clipboard')} onPress={() => paste(true)} />
      </>}
      {panel === 'ocr' && <>
        <Row icon="sparkles-outline" label={t('Rozpoznaj automatycznie', 'Recognize automatically')} onPress={() => recognize('auto')} />
        <Row icon="text-outline" label={t('Rozpoznaj tekst', 'Recognize text')} onPress={() => recognize('text')} />
        <Row icon="calculator-outline" label={t('Rozpoznaj wzór', 'Recognize formula')} onPress={() => recognize('formula')} />
      </>}
      {panel === 'selection' && <>
        {active.length === 1 && (active[0].type === 'text' || formulaSource(active[0])) && !active[0].locked &&
          <Row icon="pencil-outline" label={t('Edytuj', 'Edit')} onPress={() => openElement(active[0])} />}
        <Row icon="copy-outline" label={t('Kopiuj', 'Copy')} onPress={copy} />
        <Row icon="duplicate-outline" label={t('Powiel', 'Duplicate')} onPress={() => duplicate(latest.current, selection)} />
        <Row icon="color-palette-outline" label={t('Zmień kolor', 'Change color')} onPress={() => setPanel('brush')} />
        <Row icon="arrow-up-outline" label={t('Na wierzch', 'Bring to front')} onPress={() => orderSelected(true)} />
        <Row icon="arrow-down-outline" label={t('Na spód', 'Send to back')} onPress={() => orderSelected(false)} />
        <Row icon="refresh-outline" label={t('Obróć o 15°', 'Rotate 15°')} onPress={() =>
          modifySelected(item => ({ ...item, angle: (item.angle ?? 0) + Math.PI / 12 }))} />
        <Row icon={active.every(item => !!item.locked) ? 'lock-open-outline' : 'lock-closed-outline'}
          label={active.every(item => !!item.locked) ? t('Odblokuj', 'Unlock') : t('Zablokuj', 'Lock')}
          onPress={() => modifySelected(item => ({ ...item, locked: !active.every(el => !!el.locked) }), true)} />
      </>}
    </Sheet>}

    {review && <Sheet title="GLM-OCR" close={() => setReview(undefined)}
      footer={<Button solid label={t('Zastosuj', 'Apply')} onPress={applyReview} disabled={!!working} />}>
      {review.items.map((item, index) => <Field key={index} multiline value={item.formula || item.sourceLatex || item.text || ''}
        accessibilityLabel={item.kind === 'text' ? t('Tekst', 'Text') : t('Wzór', 'Formula')}
        onChangeText={content => setReview(current => current && ({ ...current, items: current.items.map((row, i) => i !== index ? row :
          row.kind === 'math' ? { ...row, formula: content } : row.kind === 'latex' ? { ...row, sourceLatex: content } : { ...row, text: content }) }))} />)}
    </Sheet>}
    {entry && <Sheet title={tools.find(([key]) => key === entry.type)?.[2]} close={() => setEntry(undefined)}
      footer={<Button solid label={t('Zastosuj', 'Apply')} disabled={!draft.trim() || !!working} onPress={applyEntry} />}>
      <Field autoFocus value={draft} onChangeText={setDraft} maxLength={8192} autoCorrect={entry.type === 'text'}
        multiline={entry.type !== 'pin'} accessibilityLabel={t('Treść', 'Content')} />
      {entry.type === 'text' && <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
        {[t('Odręczne', 'Handwritten'), t('Bezszeryfowe', 'Sans serif'), t('Monospace', 'Monospace')]
          .map((label, index) => <Button key={label} label={label} active={font === index + 1} onPress={() => setFont(index + 1)} />)}
      </View>}
      {entry.type === 'pin' && <>
        {validParents.length > 0 && <Button label={t('Poziom główny', 'Top level')} active={!parent} onPress={() => setParent(undefined)} />}
        {validParents.map(({ marker }) =>
          <Button key={marker.id} label={marker.title} active={parent === marker.id} onPress={() => setParent(marker.id)} />)}
        {!!entry.id && <Row icon="trash-outline" label={t('Usuń znacznik', 'Delete marker')} onPress={() => deleteMarker(entry.id!)} />}
      </>}
    </Sheet>}
    {pdf && <CanvasPdf pdf={pdf} close={() => setPdf(undefined)} insert={imageFrom} />}
    {renaming && <Sheet title={t('Nazwa kartki', 'Canvas title')} close={() => setRenaming(false)}
      footer={<Button label={t('Gotowe', 'Done')} onPress={() => setRenaming(false)} />}>
      <Field autoFocus value={title} onChangeText={setTitle} maxLength={160} onSubmitEditing={() => setRenaming(false)} />
    </Sheet>}
  </Layer>;
}
