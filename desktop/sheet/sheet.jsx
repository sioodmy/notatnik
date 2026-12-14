import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Excalidraw,
  MainMenu,
  CaptureUpdateAction,
  convertToExcalidrawElements,
  newElementWith,
  hashElementsVersion,
  viewportCoordsToSceneCoords,
  getCommonBounds,
  exportToCanvas,
} from '@excalidraw/excalidraw';
import '@excalidraw/excalidraw/index.css';
import './sheet.css';
import { Tools } from './Tools.jsx';
import { TocSidebar, CanvasMarkerPins, MarkerQuickJump } from './TocSidebar.jsx';
import { PdfDrawer } from './PdfDrawer.jsx';
import {
  MARKER_COLORS,
  ancestorIds,
  buildMarkerTree,
  createMarker,
  deleteMarker,
  findActiveMarkerId,
  indentMarker,
  moveMarkerRelative,
  normalizeMarkers,
  outdentMarker,
  updateMarker,
} from './markers.js';
import { formulaImage, previewSourceSvg, refreshMathCardFiles } from './formula.js';
import { attachPen, triggerRedo, triggerUndo } from './pen.js';
import { createOcrAnimator } from './ocr_animator.js';
import { createOcrController } from './ocr_controller.js';

const WIDTH = 794,
  PAGE = 1123;

const rejectEmbeddable = () => false;
const blockLinkOpen = (_, e) => e.preventDefault();

const STARTER_EXAMPLES = [
  ['R = 4 kOhm', 'R = 4 kOhm'],
  ['12V / 4kOhm', '12V / 4kOhm'],
  ['RLC', '47Ω + j*(2π*1kHz*10mH - 1/(2π*1kHz*1uF))'],
  ['R1 || R2', '1kΩ || 500Ω'],
  ['x² − 5x + 6 = 0', 'x^2 - 5x + 6 = 0'],
  ['Układ równań', '2x + y = 5, x - y = 1'],
  ["y' = -2y", "y' = -2y"],
  ['∫₀³ x² dx', 'int_0^3 x^2 dx'],
  ['d/dx sin²(x)', 'd/dx sin(x)^2'],
  ['lim x→0', 'lim x->0 sin(x)/x'],
  ['Macierz⁻¹', '[[2, 1], [1, 2]]^-1'],
  ['Wykres', 'plot sin(x), cos(x) from -pi to pi'],
];

function naturalHint(source) {
  const s = (source || '').trim();
  if (!s) return '';
  if (/^(int|∫|całka|calka)/i.test(s)) return 'Całka: int_0^3 x^2 dx · int sin(x) dx · int x^2 from 0 to 3';
  if (/^(d\/|d\^|diff|pochodna)/i.test(s)) return 'Pochodna: d/dx sin(x)^2 · d^2/dx^2 x^4';
  if (/^(lim|limit|granica)/i.test(s)) return 'Granica: lim x->0 sin(x)/x · lim x->oo (1+1/x)^x';
  if (/^(sum|Σ|suma|prod)/i.test(s)) return 'Szereg: sum k=1..oo 1/k^2 · prod k=1..5 k';
  if (/^(plot|wykres)/i.test(s)) return 'Wykres: plot sin(x) · plot sin(x), cos(x) from -pi to pi';
  if (/^(laplace|ilaplace)/i.test(s)) return 'Laplace: laplace exp(-2t) · ilaplace 1/(s+2)';
  if (/^(solve|rozwiąż|rozwiaz)/i.test(s)) return 'Równanie: x^2 - 4 = 0 · 2x + y = 5, x - y = 1 · solve a*x+b=0 for x';
  if (s.includes('||')) return 'Równoległe: 1kΩ || 500Ω · R1 || R2';
  if (s.includes('∠') || s.includes('@')) return 'Fazor: 230 ∠ 30° · 230 @ 30 · polar(3 + 4j)';
  if (s.startsWith('[[')) return 'Macierz: [[2,1],[1,2]]^-1 · [[1,2],[3,4]]^T · det [[2,1],[1,2]]';
  if (/\s+in\s*$/i.test(s) || /\s+->\s*$/.test(s)) return 'Konwersja: … in mA · … in m/s · … in ohm · … in deg';
  if (s.includes("'") && s.includes('=')) return "Równanie różniczkowe: y' = -2y · y'' + y = 0";
  if (s.includes('=') && !s.includes(':='))
    return 'Zmienna: R = 4 kOhm · Funkcja: f(x) = 2x^2 · Równanie: x^2 - 4 = 0 · Układ: 2x+y=5, x-y=1';
  return '';
}

const activeScene = (api) => api.getSceneElements().filter((el) => !el.isDeleted);
const atomic = CaptureUpdateAction.IMMEDIATELY;

function orderedCells(elements) {
  return elements
    .filter((el) => !el.isDeleted && typeof el.customData?.formula === 'string')
    .sort((a, b) => a.y - b.y || a.x - b.x);
}

const dependencies = (elements) =>
  JSON.stringify(orderedCells(elements).map((el) => [el.id, el.customData.formula]));

function extractDefinitions(elements, excludeId, aboveY = Infinity) {
  const defs = [];
  for (const el of orderedCells(elements)) {
    if (el.id === excludeId || el.y > aboveY + 2) continue;
    const f = el.customData.formula.trim();
    const m = f.match(/^([A-Za-z_]\w*(?:\([^)]+\))?)\s*(?::=|=)(?!=)/);
    if (m) {
      const lhs = m[1].trim();
      if (lhs && !defs.includes(lhs)) defs.push(lhs);
    }
  }
  return defs;
}

function drawPaperPattern(ctx, cssW, cssH, scrollX, scrollY, zoom, paperStyle, showPageBreaks, clear = true) {
  if (clear) ctx.clearRect(0, 0, cssW, cssH);
  if (paperStyle === 'dots') {
    const step = 20;
    const startX = Math.floor(-scrollX / step) * step;
    const endX = -scrollX + cssW / zoom;
    const startY = Math.max(0, Math.floor(-scrollY / step) * step);
    const endY = -scrollY + cssH / zoom;
    const r = Math.max(0.75, Math.min(1.4, 0.9 * zoom));
    ctx.fillStyle = '#cfc7bc';
    for (let sy = startY; sy <= endY; sy += step) {
      const py = (sy + scrollY) * zoom;
      if (py < -2 || py > cssH + 2) continue;
      for (let sx = startX; sx <= endX; sx += step) {
        if (sx < 6 || sx > WIDTH - 6) continue;
        const px = (sx + scrollX) * zoom;
        if (px < -2 || px > cssW + 2) continue;
        ctx.beginPath();
        ctx.arc(px, py, r, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  } else if (paperStyle === 'grid') {
    const step = 20;
    const startX = Math.max(0, Math.floor(-scrollX / step) * step);
    const endX = Math.min(WIDTH, -scrollX + cssW / zoom);
    const startY = Math.max(0, Math.floor(-scrollY / step) * step);
    const endY = -scrollY + cssH / zoom;
    ctx.lineWidth = 1;
    for (let sx = startX; sx <= endX; sx += step) {
      const px = Math.round((sx + scrollX) * zoom) + 0.5;
      ctx.strokeStyle = sx % 100 === 0 ? '#e3dcd3' : '#f1ece5';
      ctx.beginPath();
      ctx.moveTo(px, 0);
      ctx.lineTo(px, cssH);
      ctx.stroke();
    }
    for (let sy = startY; sy <= endY; sy += step) {
      const py = Math.round((sy + scrollY) * zoom) + 0.5;
      ctx.strokeStyle = sy % 100 === 0 ? '#e3dcd3' : '#f1ece5';
      ctx.beginPath();
      ctx.moveTo(0, py);
      ctx.lineTo(cssW, py);
      ctx.stroke();
    }
  } else if (paperStyle === 'ruled') {
    const step = 28;
    const startY = Math.max(step, Math.floor(-scrollY / step) * step);
    const endY = -scrollY + cssH / zoom;
    ctx.lineWidth = 1;
    ctx.strokeStyle = '#ece6de';
    for (let sy = startY; sy <= endY; sy += step) {
      const py = Math.round((sy + scrollY) * zoom) + 0.5;
      ctx.beginPath();
      ctx.moveTo(0, py);
      ctx.lineTo(cssW, py);
      ctx.stroke();
    }
    const marginX = Math.round((64 + scrollX) * zoom) + 0.5;
    if (marginX >= 0 && marginX <= cssW) {
      ctx.strokeStyle = '#ebd7d1';
      ctx.beginPath();
      ctx.moveTo(marginX, 0);
      ctx.lineTo(marginX, cssH);
      ctx.stroke();
    }
  }

  if (showPageBreaks) {
    const firstPage = Math.max(1, Math.floor(-scrollY / PAGE));
    const lastPage = Math.max(firstPage, Math.ceil((-scrollY + cssH / zoom) / PAGE));
    ctx.save();
    ctx.setLineDash([5, 6]);
    ctx.strokeStyle = '#dcd4ca';
    ctx.lineWidth = 1;
    ctx.font = '500 11px -apple-system, BlinkMacSystemFont, system-ui, sans-serif';
    ctx.fillStyle = '#a0968c';
    ctx.textAlign = 'right';
    for (let p = firstPage; p <= lastPage; p++) {
      const py = Math.round((p * PAGE + scrollY) * zoom) + 0.5;
      if (py < -20 || py > cssH + 20) continue;
      ctx.beginPath();
      ctx.moveTo(14, py);
      ctx.lineTo(cssW - 14, py);
      ctx.stroke();
      ctx.fillText(`Strona ${p + 1}`, cssW - 14, py + 15);
    }
    ctx.restore();
  }
}

async function renderPage(elements, files, page, paperStyle) {
  const box = { x: 0, y: page * PAGE, width: WIDTH, height: PAGE };
  const [frame] = convertToExcalidrawElements([{ type: 'frame', children: [], name: '', ...box }]);
  Object.assign(frame, box);
  const fg = await exportToCanvas({
    elements,
    files,
    exportingFrame: frame,
    exportPadding: 0,
    appState: { exportBackground: false, viewBackgroundColor: 'transparent', exportWithDarkMode: false },
  });
  const out = document.createElement('canvas');
  out.width = fg.width || WIDTH;
  out.height = fg.height || PAGE;
  const ctx = out.getContext('2d');
  ctx.fillStyle = '#fffefa';
  ctx.fillRect(0, 0, out.width, out.height);
  const scale = out.width / WIDTH;
  ctx.save();
  ctx.scale(scale, scale);
  drawPaperPattern(ctx, WIDTH, PAGE, 0, -page * PAGE, 1, paperStyle, false, false);
  ctx.restore();
  ctx.drawImage(fg, 0, 0);
  const jpeg = out.toDataURL('image/jpeg', 0.9).split(',')[1];
  fg.width = fg.height = out.width = out.height = 0;
  if (!jpeg) throw Error('Nie udało się utworzyć podglądu.');
  return jpeg;
}

async function previews(elements, files, byteLimit, cache, paperStyle) {
  const pages = new Map([[0, []]]);
  for (const el of elements) {
    const [, top, , bottom] = getCommonBounds([el]);
    if (!Number.isFinite(top + bottom) || bottom / PAGE > 0xffffffff)
      throw Error('Nieprawidłowe współrzędne obiektu.');
    const first = Math.max(0, Math.floor((top - 2) / PAGE)),
      last = Math.max(0, Math.floor((bottom + 2) / PAGE));
    if (last - first > byteLimit / 512) throw Error('Kartka przekracza limit miejsca w notatniku.');
    for (let page = first; page <= last; page++) {
      if (!pages.has(page)) pages.set(page, []);
      pages.get(page).push(el);
    }
  }
  for (const old of cache.keys()) if (!pages.has(old)) cache.delete(old);
  const result = [];
  let bytes = 0;
  for (const page of [...pages.keys()].sort((a, b) => a - b)) {
    const stamp =
      paperStyle +
      ':' +
      JSON.stringify(pages.get(page).map((el) => [el.id, el.version, el.versionNonce, el.fileId]));
    let entry = cache.get(page);
    if (entry?.stamp !== stamp) {
      entry = { stamp, data: await renderPage(elements, files, page, paperStyle) };
      cache.set(page, entry);
    }
    bytes += entry.data.length * 0.75;
    if (bytes > byteLimit) throw Error('Kartka przekracza limit miejsca w notatniku.');
    result.push({ page, data: entry.data });
  }
  return result;
}

async function pasteImages(api, images, byteLimit) {
  const elements = [],
    files = [];
  const state = api.getAppState();
  let top = Math.max(24, -state.scrollY + 65);
  let bytes = 0;
  for (const file of images) {
    bytes += (file.size * 4) / 3;
    if (bytes > byteLimit) throw Error('Obrazy przekraczają limit miejsca w notatniku.');
    const dataURL = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.onerror = () => reject(Error('Nie udało się odczytać obrazu.'));
      reader.readAsDataURL(file);
    });
    const img = new Image();
    img.src = dataURL;
    await img.decode();
    const scale = Math.min(1, (WIDTH - 72) / img.naturalWidth, 560 / img.naturalHeight);
    const id = crypto.randomUUID();
    files.push({ id, dataURL, mimeType: file.type, created: Date.now() });
    const [element] = convertToExcalidrawElements([
      {
        type: 'image',
        fileId: id,
        x: 36,
        y: top,
        width: img.naturalWidth * scale,
        height: img.naturalHeight * scale,
        status: 'saved',
      },
    ]);
    elements.push(element);
    top += element.height + 16;
  }
  api.addFiles(files);
  api.updateScene({
    elements: [...api.getSceneElementsIncludingDeleted(), ...elements],
    appState: {
      selectedElementIds: Object.fromEntries(elements.map((el) => [el.id, true])),
    },
    captureUpdate: atomic,
  });
  api.setActiveTool({ type: 'selection' });
}

function Worksheet({ bridge, initial }) {
  const initialMarkers = useMemo(() => normalizeMarkers(initial.scene.markers), [initial.scene]);
  const [advanced, setAdvanced] = useState(false);
  const [api, setApi] = useState(null);
  const [title, setTitle] = useState(initial.title);
  const [paperStyle, setPaperStyle] = useState(initial.scene.paper || 'dots');
  const [markers, setMarkers] = useState(initialMarkers);
  const [tocOpen, setTocOpen] = useState(
    () => initialMarkers.length > 0 || Boolean(initial.focusMarkerId),
  );
  const [collapsedIds, setCollapsedIds] = useState(() => new Set());
  const [editingMarkerId, setEditingMarkerId] = useState(null);
  const [pinMode, setPinMode] = useState(false);
  const [flashMarkerId, setFlashMarkerId] = useState(null);
  const [quickJumpOpen, setQuickJumpOpen] = useState(false);
  const [pdfOpen, setPdfOpen] = useState(false);
  const [pdfDoc, setPdfDoc] = useState(null);
  const [pdfBusy, setPdfBusy] = useState(false);
  const [pdfError, setPdfError] = useState('');
  const [pdfPageIndex, setPdfPageIndex] = useState(0);
  const [pdfPageCache, setPdfPageCache] = useState(() => new Map());
  const [pdfAutoCollapse, setPdfAutoCollapse] = useState(false);
  const [pdfWidth, setPdfWidth] = useState(430);
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const [mathMode, setMathMode] = useState(false);
  const [magicMode, setMagicMode] = useState(false);
  const [inlineMath, setInlineMath] = useState(null);
  const [mathBusy, setMathBusy] = useState(false);
  const [view, setView] = useState({ scrollX: 0, scrollY: 0, zoom: 1, page: 1 });
  const [selectedMath, setSelectedMath] = useState(null);
  const [ocrUi, setOcrUi] = useState(null);

  const inlineRef = useRef(null),
    inlineInputRef = useRef(null),
    inlineMathRef = useRef(null),
    mathModeRef = useRef(false),
    magicModeRef = useRef(false),
    pinModeRef = useRef(false),
    quickJumpRef = useRef(false),
    markersRef = useRef(markers),
    flashTimerRef = useRef(null),
    pdfRequestedRef = useRef(new Map()),
    paper = useRef(null),
    bgCanvas = useRef(null),
    saving = useRef(false),
    job = useRef(null),
    ocrRef = useRef(null),
    ocrUiRef = useRef(null),
    paperStyleRef = useRef(paperStyle);

  ocrUiRef.current = ocrUi;

  inlineMathRef.current = inlineMath;
  mathModeRef.current = mathMode;
  magicModeRef.current = magicMode;
  pinModeRef.current = pinMode;
  quickJumpRef.current = quickJumpOpen;
  markersRef.current = markers;
  paperStyleRef.current = paperStyle;

  const markerTree = useMemo(() => buildMarkerTree(markers), [markers]);
  const activeMarkerId = useMemo(() => findActiveMarkerId(markers, view.scrollY), [markers, view.scrollY]);

  const makeSignature = (t, paperKind, els, mks) =>
    t + ':' + paperKind + ':' + hashElementsVersion(els) + ':' + JSON.stringify(mks);

  const original = useRef(
    makeSignature(initial.title, initial.scene.paper || 'dots', initial.scene.elements, initialMarkers),
  );
  const lastMath = useRef(null);
  const previewCache = useRef(new Map());
  const didCheckpoint = useRef(false);
  const packed = useRef(original.current),
    packing = useRef(null),
    checkpointRef = useRef(null);
  const readOnly = initial.readOnly;

  const initialData = useMemo(() => ({
    elements: initial.scene.elements,
    files: refreshMathCardFiles(initial.scene),
    appState: {
      viewBackgroundColor: 'transparent',
      currentItemFontFamily: 2,
      currentItemRoughness: 0,
      currentItemStrokeColor: '#262423',
      currentItemStrokeWidth: 2,
      scrollX: 0,
      scrollY: 0,
    },
  }), [initial.scene]);

  const paintPaperBg = useRef(() => {});
  paintPaperBg.current = (sx, sy, z) => {
    const canvas = bgCanvas.current;
    const host = paper.current;
    if (!canvas || !host) return;
    const rect = host.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(rect.width * dpr));
    const h = Math.max(1, Math.round(rect.height * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawPaperPattern(ctx, rect.width, rect.height, sx, sy, z, paperStyleRef.current, true);
  };

  useEffect(() => {
    if (!api) return;
    const st = api.getAppState();
    paintPaperBg.current(st.scrollX, st.scrollY, st.zoom.value);
  }, [api, paperStyle]);

  useEffect(() => {
    const done = (raw) => {
      if (!job.current) return;
      const { resolve, reject } = job.current;
      job.current = null;
      try {
        const result = JSON.parse(raw);
        result.error ? reject(Error(result.error)) : resolve(result);
      } catch (err) {
        reject(err);
      }
    };
    bridge.mathResult.connect(done);
    return () => bridge.mathResult.disconnect(done);
  }, []);

  function compute(lines) {
    const key = JSON.stringify(lines);
    if (lastMath.current?.key === key) return Promise.resolve(lastMath.current.values);
    if (job.current) {
      if (job.current.key === key) return job.current.promise;
      return job.current.promise.catch(() => {}).then(() => compute(lines));
    }
    const pending = { key };
    pending.promise = new Promise((resolve, reject) => {
      pending.resolve = (values) => {
        lastMath.current = { key, values };
        resolve(values);
      };
      pending.reject = reject;
    });
    job.current = pending;
    bridge.calculate(JSON.stringify(lines));
    return pending.promise;
  }

  async function recalculate(elements, strictId) {
    const cells = orderedCells(elements);
    if (!cells.length) return elements;
    const values = await compute(cells.map((el) => el.customData.formula));
    const replacements = new Map();
    for (const [i, el] of cells.entries()) {
      if (el.id === strictId && values[i].error)
        throw Error(values[i].error);
      const value = values[i];
      const signature = JSON.stringify(value);
      if (
        el.type === 'image' &&
        el.customData.signature === signature &&
        el.customData.renderedSource === el.customData.formula &&
        el.customData.renderVersion === 3
      )
        continue;
      const image = formulaImage(el.customData.formula, value);
      api.addFiles([image.file]);
      const customData = {
        formula: el.customData.formula,
        renderedSource: el.customData.formula,
        renderVersion: 3,
        signature,
      };
      const [replacement] = convertToExcalidrawElements(
        [
          {
            type: 'image',
            id: el.id,
            x: el.x,
            y: el.y,
            width: image.width,
            height: image.height,
            fileId: image.file.id,
            status: 'saved',
            customData,
          },
        ],
        { regenerateIds: false },
      );
      Object.assign(replacement, {
        customData,
        angle: el.angle,
        index: el.index,
        groupIds: el.groupIds,
        version: el.version + 1,
      });
      replacements.set(el.id, replacement);
    }
    return elements.map((el) => replacements.get(el.id) || el);
  }

  function focusCanvas() {
    document.querySelector('.excalidraw')?.focus({ preventScroll: true });
  }

  function nextNaturalSpot() {
    if (!api) return { x: 52, y: 64 };
    const state = api.getAppState();
    const viewTop = -state.scrollY;
    const viewBottom = viewTop + (paper.current?.clientHeight || 800) / state.zoom.value;
    const active = activeScene(api);
    const visibleMath = active.filter(
      (el) => el.customData?.formula && el.y + el.height >= viewTop && el.y <= viewBottom,
    );
    if (visibleMath.length) {
      const last = visibleMath.reduce((best, el) => (el.y + el.height > best.y + best.height ? el : best));
      return { x: last.x, y: last.y + last.height + 16 };
    }
    return { x: 52, y: Math.max(40, viewTop + 64) };
  }

  function openInlineMath(target, coords) {
    if (!api || readOnly) return;
    let element = target?.customData?.formula ? target : null;
    if (!element && !coords) {
      const selectedIds = Object.keys(api.getAppState().selectedElementIds || {});
      if (selectedIds.length === 1) {
        const hit = activeScene(api).find((el) => el.id === selectedIds[0] && el.customData?.formula);
        if (hit) element = hit;
      }
    }
    const pos = element
      ? { x: element.x, y: element.y }
      : coords || nextNaturalSpot();
    const x = Math.max(20, Math.min(WIDTH - 140, pos.x));
    const y = Math.max(20, pos.y);
    const initialSource = element?.customData.formula || '';
    const defs = extractDefinitions(activeScene(api), element?.id, y);
    setMathMode(true);
    setInlineMath({
      id: element?.id || null,
      x,
      y,
      source: initialSource,
      error: '',
      showTips: false,
      defs,
    });
    requestAnimationFrame(() => {
      const inp = inlineInputRef.current;
      if (inp) {
        inp.focus();
        inp.setSelectionRange(initialSource.length, initialSource.length);
      }
    });
  }
  const openInlineMathRef = useRef(openInlineMath);
  openInlineMathRef.current = openInlineMath;

  function closeInlineMath() {
    setInlineMath(null);
    setMathMode(false);
    focusCanvas();
  }

  async function commitInlineMath(continueBelow = false) {
    const draft = inlineMathRef.current;
    if (!draft || mathBusy || !api) return;
    const trimmed = draft.source.trim();
    if (!trimmed) {
      if (draft.id) {
        // Clearing an existing math cell removes it cleanly (with Undo!)
        api.updateScene({
          elements: api
            .getSceneElementsIncludingDeleted()
            .map((el) => (el.id === draft.id ? newElementWith(el, { isDeleted: true }) : el)),
          captureUpdate: atomic,
        });
      }
      closeInlineMath();
      return;
    }
    setMathBusy(true);
    setInlineMath((cur) => (cur ? { ...cur, error: '' } : null));
    try {
      const all = api.getSceneElementsIncludingDeleted();
      const old = all.find((el) => !el.isDeleted && el.id === draft.id);
      const [entry] = convertToExcalidrawElements([
        {
          type: 'text',
          x: draft.x,
          y: draft.y,
          text: trimmed,
          fontSize: 20,
          fontFamily: 3,
          customData: { formula: trimmed },
        },
      ]);
      entry.customData = { formula: trimmed };
      const next = old
        ? all.map((el) => (el.id === old.id ? newElementWith(old, { customData: entry.customData }) : el))
        : [...all, entry];
      const updated = await recalculate(next, old?.id || entry.id);
      api.updateScene({ elements: updated, captureUpdate: atomic });
      const placed = updated.find((el) => el.id === (old?.id || entry.id));

      if (continueBelow && placed) {
        const nextY = placed.y + placed.height + 14;
        const defs = extractDefinitions(updated.filter((e) => !e.isDeleted), null, nextY);
        setInlineMath({
          id: null,
          x: placed.x,
          y: nextY,
          source: '',
          error: '',
          showTips: false,
          defs,
        });
        requestAnimationFrame(() => inlineInputRef.current?.focus());
      } else {
        setInlineMath(null);
        setMathMode(false);
        focusCanvas();
      }
    } catch (err) {
      setInlineMath((cur) => (cur ? { ...cur, error: err.message } : null));
      requestAnimationFrame(() => inlineInputRef.current?.focus());
    } finally {
      setMathBusy(false);
    }
  }
  const commitInlineMathRef = useRef(commitInlineMath);
  commitInlineMathRef.current = commitInlineMath;

  async function pack(elements) {
    const used = new Set(elements.filter((el) => el.type === 'image').map((el) => el.fileId));
    const files = Object.fromEntries(Object.entries(api.getFiles()).filter(([id]) => used.has(id)));
    const scene = {
      version: 1,
      paper: paperStyleRef.current,
      markers: markersRef.current,
      elements,
      files,
    };
    const remaining = initial.byteLimit - new Blob([JSON.stringify(scene)]).size;
    if (remaining <= 0) throw Error('Kartka przekracza limit miejsca w notatniku.');
    const pages = await previews(elements, files, remaining, previewCache.current, paperStyleRef.current);
    return JSON.stringify({ title: title.trim() || 'Kartka', scene, pages });
  }

  checkpointRef.current = async () => {
    if (readOnly || !api || busy || mathBusy || saving.current || packing.current || job.current) return;
    const elements = activeScene(api);
    const signature = makeSignature(title, paperStyleRef.current, elements, markersRef.current);
    if (packed.current === signature) return;
    try {
      packing.current = pack(structuredClone(elements));
      const raw = await packing.current;
      if (!saving.current) {
        bridge.checkpoint(raw);
        didCheckpoint.current = true;
        packed.current = signature;
      }
    } catch (err) {
      setMessage(err.message);
    } finally {
      packing.current = null;
    }
  };

  async function finish(lock = false) {
    if (saving.current) return;
    ocrRef.current?.cancelAll();
    if (inlineMathRef.current?.source?.trim()) {
      await commitInlineMathRef.current(false);
    }
    if (
      readOnly ||
      (!initial.isNew &&
        !didCheckpoint.current &&
        initialData.files === initial.scene.files &&
        makeSignature(title, paperStyleRef.current, activeScene(api), markersRef.current) === original.current)
    ) {
      bridge.finish('', lock);
      return;
    }
    saving.current = true;
    setBusy(true);
    setMessage('');
    try {
      await packing.current?.catch(() => {});
      const elements = await recalculate(activeScene(api), false);
      bridge.finish(await pack(elements), lock);
    } catch (err) {
      setMessage(err.message);
      saving.current = false;
      setBusy(false);
      if (lock) bridge.lockFailed(err.message);
    }
  }
  const finishRef = useRef(null);
  finishRef.current = finish;

  const scrollToSceneY = useCallback(
    (sceneY) => {
      if (!api || !paper.current) return;
      const st = api.getAppState();
      const targetScrollY = Math.min(0, -(Math.max(0, Number(sceneY) || 0) - 52));
      api.updateScene({
        appState: { scrollY: targetScrollY },
        captureUpdate: CaptureUpdateAction.NEVER,
      });
      paintPaperBg.current(st.scrollX, targetScrollY, st.zoom.value);
      setView({
        scrollX: st.scrollX,
        scrollY: targetScrollY,
        zoom: st.zoom.value,
        page: Math.max(1, Math.floor(-targetScrollY / PAGE) + 1),
      });
    },
    [api],
  );

  const flashMarker = useCallback((id) => {
    setFlashMarkerId(id);
    clearTimeout(flashTimerRef.current);
    flashTimerRef.current = setTimeout(() => setFlashMarkerId(null), 1500);
  }, []);

  const jumpToMarker = useCallback(
    (id) => {
      const m = markersRef.current.find((item) => item.id === id);
      if (!m) return;
      const anc = ancestorIds(markersRef.current, id);
      if (anc.size) {
        setCollapsedIds((prev) => {
          const next = new Set(prev);
          let changed = false;
          for (const a of anc) {
            if (next.delete(a)) changed = true;
          }
          return changed ? next : prev;
        });
      }
      scrollToSceneY(m.y);
      flashMarker(id);
    },
    [scrollToSceneY, flashMarker],
  );

  const addMarkerAt = useCallback(
    (parentId = null, suggestedTitle = '', coords = null) => {
      if (readOnly) return null;
      const st = api?.getAppState();
      const y =
        coords && Number.isFinite(coords.y)
          ? Math.max(0, coords.y)
          : Math.max(24, -(st?.scrollY || 0) + 64);
      const x = coords && Number.isFinite(coords.x) ? coords.x : 24;
      const parent = parentId ? markersRef.current.find((m) => m.id === parentId) : null;
      const fallbackTitle =
        suggestedTitle ||
        (parent
          ? `Zadanie ${markersRef.current.filter((m) => m.parentId === parent.id).length + 1}`
          : `Dział ${markersRef.current.filter((m) => !m.parentId).length + 1}`);
      const color = parent ? null : MARKER_COLORS[markersRef.current.length % MARKER_COLORS.length][0];
      const { marker, markers: next } = createMarker(markersRef.current, {
        title: fallbackTitle,
        parentId,
        y,
        x,
        color,
      });
      setMarkers(next);
      setTocOpen(true);
      if (parentId) {
        setCollapsedIds((prev) => {
          if (!prev.has(parentId)) return prev;
          const copy = new Set(prev);
          copy.delete(parentId);
          return copy;
        });
      }
      setEditingMarkerId(marker.id);
      setPinMode(false);
      flashMarker(marker.id);
      return marker;
    },
    [api, readOnly, flashMarker],
  );
  const addMarkerAtRef = useRef(addMarkerAt);
  addMarkerAtRef.current = addMarkerAt;

  const handleToggleCollapse = useCallback((id) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const handleRenameMarker = useCallback((id, nextTitle) => {
    setMarkers((cur) => updateMarker(cur, id, { title: nextTitle }));
  }, []);

  const handleDeleteMarker = useCallback((id) => {
    setMarkers((cur) => deleteMarker(cur, id, true));
    setEditingMarkerId((cur) => (cur === id ? null : cur));
  }, []);

  const handleIndentMarker = useCallback((id) => {
    setMarkers((cur) => indentMarker(cur, id));
  }, []);

  const handleOutdentMarker = useCallback((id) => {
    setMarkers((cur) => outdentMarker(cur, id));
  }, []);

  const handleCycleColor = useCallback((id) => {
    setMarkers((cur) => {
      const target = cur.find((m) => m.id === id);
      if (!target) return cur;
      const idx = MARKER_COLORS.findIndex(([hex]) => hex === target.color);
      const nextColor = MARKER_COLORS[(idx + 1) % MARKER_COLORS.length][0];
      return updateMarker(cur, id, { color: nextColor });
    });
  }, []);

  const handleToggleDone = useCallback((id) => {
    setMarkers((cur) => {
      const target = cur.find((m) => m.id === id);
      if (!target) return cur;
      return updateMarker(cur, id, { done: !target.done });
    });
  }, []);

  const handleDragMarkerY = useCallback((id, nextY) => {
    setMarkers((cur) => updateMarker(cur, id, { y: nextY }));
  }, []);

  const handleMoveMarkerRelative = useCallback((draggedId, targetId, pos) => {
    setMarkers((cur) => moveMarkerRelative(cur, draggedId, targetId, pos));
    if (pos === 'inside') {
      setCollapsedIds((prev) => {
        if (!prev.has(targetId)) return prev;
        const copy = new Set(prev);
        copy.delete(targetId);
        return copy;
      });
    }
  }, []);

  // PDF Exercise Drawer bridge handlers
  useEffect(() => {
    if (!bridge?.pdfLoaded || !bridge?.pdfPageRendered) return;
    const onLoaded = (raw) => {
      setPdfBusy(false);
      try {
        const res = JSON.parse(raw);
        if (res.cancelled) return;
        if (!res.ok) {
          setPdfError(res.error || 'Nie udało się wczytać pliku PDF.');
          return;
        }
        setPdfError('');
        setPdfDoc({ title: res.title, pageCount: res.pageCount, pages: res.pages || [] });
        setPdfPageIndex(0);
        setPdfPageCache(new Map());
        pdfRequestedRef.current.clear();
      } catch (err) {
        setPdfError(err.message);
      }
    };
    const onRendered = (raw) => {
      try {
        const res = JSON.parse(raw);
        if (!res.ok) {
          setPdfError(res.error || 'Błąd renderowania strony PDF.');
          return;
        }
        setPdfPageCache((prev) => {
          const next = new Map(prev);
          next.set(res.pageIndex, {
            dataURL: res.dataURL,
            width: res.width,
            height: res.height,
          });
          if (next.size > 14) {
            const firstKey = next.keys().next().value;
            if (firstKey !== res.pageIndex) next.delete(firstKey);
          }
          return next;
        });
      } catch {
        // ignore malformed page packet
      }
    };
    bridge.pdfLoaded.connect(onLoaded);
    bridge.pdfPageRendered.connect(onRendered);
    return () => {
      bridge.pdfLoaded.disconnect(onLoaded);
      bridge.pdfPageRendered.disconnect(onRendered);
    };
  }, [bridge]);

  const requestPdfPage = useCallback(
    (idx, targetW) => {
      if (!bridge?.pdfRenderPage) return;
      const bucket = Math.round(targetW / 120) * 120;
      if (pdfRequestedRef.current.get(idx) === bucket) return;
      pdfRequestedRef.current.set(idx, bucket);
      bridge.pdfRenderPage(idx, bucket);
    },
    [bridge],
  );

  const openPdfDialog = useCallback(() => {
    if (!bridge?.pdfOpenDialog) return;
    setPdfError('');
    setPdfBusy(true);
    bridge.pdfOpenDialog();
  }, [bridge]);

  const openNotePdf = useCallback(
    (mediaId) => {
      if (!bridge?.pdfOpenNoteAttachment) return;
      setPdfError('');
      setPdfBusy(true);
      bridge.pdfOpenNoteAttachment(mediaId);
    },
    [bridge],
  );

  const loadDroppedPdfFile = useCallback(
    (file) => {
      if (!bridge?.pdfLoadBase64) return;
      setPdfError('');
      setPdfBusy(true);
      const reader = new FileReader();
      reader.onload = () => {
        const result = String(reader.result || '');
        const b64 = result.includes(',') ? result.split(',')[1] : '';
        if (!b64) {
          setPdfBusy(false);
          setPdfError('Nie udało się odczytać pliku PDF.');
          return;
        }
        bridge.pdfLoadBase64(file.name, b64);
      };
      reader.onerror = () => {
        setPdfBusy(false);
        setPdfError('Nie udało się odczytać pliku PDF.');
      };
      reader.readAsDataURL(file);
    },
    [bridge],
  );

  const clearPdf = useCallback(() => {
    bridge?.pdfClose?.();
    setPdfDoc(null);
    setPdfError('');
    setPdfPageIndex(0);
    setPdfPageCache(new Map());
    pdfRequestedRef.current.clear();
  }, [bridge]);

  const pastePdfCrop = useCallback(
    (res, meta) => {
      if (!api || readOnly || !res?.dataURL) return;
      const b64 = res.dataURL.split(',')[1] || '';
      const approxBytes = (b64.length * 3) / 4;
      if (approxBytes > initial.byteLimit) {
        setMessage('Wycinek PDF przekracza limit miejsca w notatniku.');
        return;
      }
      const st = api.getAppState();
      const viewTop = Math.max(0, -st.scrollY);
      const viewBottom = viewTop + (paper.current?.clientHeight || 800) / (st.zoom.value || 1);
      const active = activeScene(api);
      const visible = active.filter((el) => el.y + el.height >= viewTop && el.y <= viewBottom);
      const placeY = visible.length
        ? Math.max(
            viewTop + 28,
            Math.min(
              viewBottom - 120,
              visible.reduce((maxB, el) => Math.max(maxB, el.y + el.height), viewTop) + 20,
            ),
          )
        : Math.max(36, viewTop + 48);

      // Display cleanly at 1/2.2 of crisp rendered pixel size, bounded to A4 width
      const maxDisplayW = WIDTH - 72;
      const naturalW = Math.max(40, res.width / 2.2);
      const naturalH = Math.max(24, res.height / 2.2);
      const fit = Math.min(1, maxDisplayW / naturalW, 560 / naturalH);
      const w = Math.round(naturalW * fit);
      const h = Math.round(naturalH * fit);
      const fileId = crypto.randomUUID();

      api.addFiles([
        {
          id: fileId,
          dataURL: res.dataURL,
          mimeType: res.mimeType || 'image/png',
          created: Date.now(),
        },
      ]);
      const [element] = convertToExcalidrawElements([
        {
          type: 'image',
          fileId,
          x: 36,
          y: Math.round(placeY),
          width: w,
          height: h,
          status: 'saved',
        },
      ]);
      api.updateScene({
        elements: [...api.getSceneElementsIncludingDeleted(), element],
        appState: {
          selectedElementIds: { [element.id]: true },
        },
        captureUpdate: atomic,
      });
      api.setActiveTool({ type: 'selection' });

      if (meta?.withMarker) {
        const activeM = activeMarkerId
          ? markersRef.current.find((m) => m.id === activeMarkerId)
          : null;
        const targetParent = activeM ? activeM.parentId || activeM.id : null;
        const siblingCount = markersRef.current.filter((m) => (m.parentId || null) === targetParent).length;
        addMarkerAt(targetParent, `Zadanie ${siblingCount + 1}`, { x: 24, y: Math.max(0, placeY - 10) });
      }
    },
    [api, readOnly, initial.byteLimit, activeMarkerId, addMarkerAt],
  );

  function setZoomLevel(nextZoom) {
    if (!api || !paper.current) return;
    const minZoom = Math.min(1, paper.current.clientWidth / WIDTH);
    const z = Math.max(minZoom, Math.min(3, nextZoom));
    const st = api.getAppState();
    const maxLeft = Math.max(0, WIDTH - paper.current.clientWidth / z);
    const nx = Math.min(0, Math.max(-maxLeft, st.scrollX));
    api.updateScene({
      appState: { zoom: { value: z }, scrollX: nx },
      captureUpdate: CaptureUpdateAction.NEVER,
    });
    paintPaperBg.current(nx, st.scrollY, z);
    setView({ scrollX: nx, scrollY: st.scrollY, zoom: z, page: Math.max(1, Math.floor(-st.scrollY / PAGE) + 1) });
  }

  useEffect(() => {
    ocrRef.current?.setMagicToolActive(magicMode);
  }, [magicMode]);

  useEffect(() => {
    if (!api) return;
    const close = (lock) => finishRef.current(lock);
    bridge.requestClose.connect(close);
    window.__sheetApi = api;

    let ocrAnimator = null;
    let ocrController = null;
    if (!readOnly && bridge.ocrQueryState) {
      ocrAnimator = createOcrAnimator(paper.current, api);
      ocrController = createOcrController({
        api,
        bridge,
        host: paper.current,
        animator: ocrAnimator,
        computeMath: compute,
        onUiUpdate: setOcrUi,
      });
      ocrRef.current = ocrController;
    }

    const cleanup = readOnly
      ? () => {}
      : attachPen(paper.current, api, {
          onUndo: triggerUndo,
          onRedo: triggerRedo,
          onStrokeStart: (pt) => ocrController?.onStrokeStart(pt),
          onStrokeEnd: (el) => ocrController?.onStrokeEnd(el),
        });
    const fitZoom = Math.min(1, paper.current.clientWidth / WIDTH);
    const focusMarker = initial.focusMarkerId
      ? markersRef.current.find((m) => m.id === initial.focusMarkerId)
      : null;
    const startY = focusMarker
      ? focusMarker.y
      : Number.isFinite(initial.focusY)
        ? initial.focusY
        : 0;
    const initialScrollY = startY > 0 ? Math.min(0, -(startY - 52)) : 0;
    api.updateScene({
      appState: {
        viewBackgroundColor: 'transparent',
        zoom: { value: fitZoom },
        scrollX: 0,
        scrollY: initialScrollY,
      },
      captureUpdate: CaptureUpdateAction.NEVER,
    });
    paintPaperBg.current(0, initialScrollY, fitZoom);
    setView({
      scrollX: 0,
      scrollY: initialScrollY,
      zoom: fitZoom,
      page: Math.max(1, Math.floor(-initialScrollY / PAGE) + 1),
    });
    if (focusMarker) {
      const anc = ancestorIds(markersRef.current, focusMarker.id);
      if (anc.size) {
        setCollapsedIds((prev) => {
          const copy = new Set(prev);
          for (const a of anc) copy.delete(a);
          return copy;
        });
      }
      flashMarker(focusMarker.id);
    }
    if (!readOnly) api.setActiveTool({ type: 'freedraw' });
    focusCanvas();

    const ro = new ResizeObserver(() => {
      const st = api.getAppState();
      paintPaperBg.current(st.scrollX, st.scrollY, st.zoom.value);
    });
    ro.observe(paper.current);

    function keys(e) {
      const mod = e.ctrlKey || e.metaKey;
      const lower = e.key.toLowerCase();
      if (mod && lower === 's') {
        e.preventDefault();
        finishRef.current(false);
        return;
      }
      if (mod && lower === 'k') {
        e.preventDefault();
        e.stopPropagation();
        setQuickJumpOpen((v) => !v);
        return;
      }
      if (mod && (lower === 'b' || e.key === '\\')) {
        e.preventDefault();
        e.stopPropagation();
        setTocOpen((v) => !v);
        return;
      }
      if (mod && e.shiftKey && lower === 'p') {
        e.preventDefault();
        e.stopPropagation();
        setPdfOpen((v) => !v);
        return;
      }
      if (readOnly) return;
      if (
        quickJumpRef.current ||
        inlineMathRef.current ||
        e.target?.closest?.('input, textarea, select, [contenteditable=true]') ||
        e.target?.dataset?.type === 'wysiwyg'
      ) {
        return;
      }
      if (mod && lower === 'z') {
        e.preventDefault();
        e.stopPropagation();
        if (e.shiftKey) triggerRedo();
        else triggerUndo();
        return;
      }
      if (mod && lower === 'y') {
        e.preventDefault();
        e.stopPropagation();
        triggerRedo();
        return;
      }
      if (mod && lower === 'm') {
        e.preventDefault();
        e.stopPropagation();
        openInlineMathRef.current();
        return;
      }
      if (mod && e.shiftKey && lower === 'o' && ocrController) {
        e.preventDefault();
        e.stopPropagation();
        setMathMode(false);
        setMagicMode((v) => {
          const next = !v;
          api.setActiveTool({ type: 'freedraw' });
          return next;
        });
        return;
      }
      if (!mod && !e.altKey) {
        if (lower === 'v') {
          e.preventDefault();
          setMathMode(false);
          setMagicMode(false);
          setPinMode(false);
          api.setActiveTool({ type: 'selection' });
        } else if (lower === 'p') {
          e.preventDefault();
          setMathMode(false);
          setMagicMode(false);
          setPinMode(false);
          api.setActiveTool({ type: 'freedraw' });
        } else if (lower === 'k' && ocrController) {
          e.preventDefault();
          setMathMode(false);
          setPinMode(false);
          setMagicMode(true);
          api.setActiveTool({ type: 'freedraw' });
        } else if (lower === 'e') {
          e.preventDefault();
          setMathMode(false);
          setMagicMode(false);
          setPinMode(false);
          api.setActiveTool({ type: 'eraser' });
        } else if (lower === 'h') {
          e.preventDefault();
          setMathMode(false);
          setMagicMode(false);
          setPinMode(false);
          api.setActiveTool({ type: 'hand' });
        } else if (lower === 'b') {
          e.preventDefault();
          setMathMode(false);
          setMagicMode(false);
          setPinMode((v) => !v);
        } else if (lower === 'm' || e.key === '=') {
          e.preventDefault();
          setMagicMode(false);
          setPinMode(false);
          openInlineMathRef.current();
        } else if (e.key === 'Enter') {
          const selIds = Object.keys(api.getAppState().selectedElementIds || {});
          if (selIds.length === 1) {
            const hit = activeScene(api).find((el) => el.id === selIds[0] && el.customData?.formula);
            if (hit) {
              e.preventDefault();
              e.stopPropagation();
              openInlineMathRef.current(hit);
            }
          }
        } else if (e.key === 'Escape') {
          // Let an open tool palette consume Esc first (close the popover);
          // otherwise Esc interrupts recognition, the pending pause or a morph.
          if (pinModeRef.current) {
            e.preventDefault();
            e.stopPropagation();
            setPinMode(false);
          } else if (ocrController?.isActive() && !document.querySelector('.palette')) {
            e.preventDefault();
            e.stopPropagation();
            ocrController.cancelAll();
          } else if (mathModeRef.current) {
            setMathMode(false);
          }
        }
      }
    }

    let lastActivity = 0;
    function activity(event) {
      if (event.isTrusted && Date.now() - lastActivity > 1000) {
        lastActivity = Date.now();
        bridge.activity();
      }
    }
    function paste(event) {
      if (
        readOnly ||
        inlineMathRef.current ||
        event.target.closest?.('input,textarea,[contenteditable=true]')
      )
        return;
      const images = [...event.clipboardData.files].filter((f) => f.type.startsWith('image/'));
      if (images.length) {
        event.preventDefault();
        event.stopImmediatePropagation();
        pasteImages(api, images, initial.byteLimit).catch((err) => setMessage(err.message));
      }
    }

    const host = paper.current;
    function canvasPointerDown(e) {
      if (readOnly) return;
      // In Pin placement mode (`B`), clicking anywhere on the paper drops a new marker there!
      if (pinModeRef.current && e.target.matches('canvas') && e.button === 0) {
        e.preventDefault();
        e.stopImmediatePropagation();
        const p = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, api.getAppState());
        addMarkerAtRef.current(null, '', { x: Math.max(12, p.x), y: Math.max(0, p.y) });
        return;
      }
      // Clicking outside the inline editor:
      // - if empty and clicked on canvas while in mathMode, relocate inline editor right to clicked spot!
      // - if non-empty, auto-commit cleanly!
      if (inlineMathRef.current && !inlineRef.current?.contains(e.target)) {
        if (inlineMathRef.current.source.trim()) {
          commitInlineMathRef.current(false);
        } else if (mathModeRef.current && e.target.matches('canvas') && e.button === 0) {
          e.preventDefault();
          e.stopImmediatePropagation();
          const p = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, api.getAppState());
          openInlineMathRef.current(null, { x: p.x, y: p.y - 16 });
        } else {
          setInlineMath(null);
          setMathMode(false);
        }
        return;
      }
      // In Math placement mode (`ƒx`), clicking anywhere on the paper places an inline math input right there!
      if (mathModeRef.current && e.target.matches('canvas') && e.button === 0) {
        e.preventDefault();
        e.stopImmediatePropagation();
        const p = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, api.getAppState());
        const hit = activeScene(api)
          .slice()
          .reverse()
          .find((el) => {
            if (!el.customData?.formula) return false;
            const [x, y, right, bottom] = getCommonBounds([el]);
            return p.x >= x && p.x <= right && p.y >= y && p.y <= bottom;
          });
        if (hit) openInlineMathRef.current(hit);
        else openInlineMathRef.current(null, { x: p.x, y: p.y - 16 });
      }
    }

    function doubleClick(e) {
      if (readOnly || !e.target.matches('canvas') || inlineMathRef.current) return;
      const p = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, api.getAppState());
      const target = activeScene(api)
        .slice()
        .reverse()
        .find((el) => {
          if (!el.customData?.formula) return false;
          const [x, y, right, bottom] = getCommonBounds([el]);
          return p.x >= x && p.x <= right && p.y >= y && p.y <= bottom;
        });
      if (target) {
        e.stopImmediatePropagation();
        e.preventDefault();
        openInlineMathRef.current(target);
      }
    }

    document.addEventListener('paste', paste, true);
    const inputEvents = ['pointerdown', 'pointermove', 'wheel', 'keydown'];
    inputEvents.forEach((name) => window.addEventListener(name, activity, true));
    window.addEventListener('keydown', keys, true);
    host.addEventListener('pointerdown', canvasPointerDown, true);
    host.addEventListener('dblclick', doubleClick, true);

    let signature = dependencies(activeScene(api)),
      debounce;
    const unsubscribe = api.onChange((elements, appState) => {
      if (readOnly || saving.current) return;
      const selIds = Object.keys(appState.selectedElementIds || {});
      const hit =
        selIds.length === 1
          ? elements.find((el) => !el.isDeleted && el.id === selIds[0] && el.customData?.formula)
          : null;
      setSelectedMath(hit || null);

      ocrController?.onSceneChange(elements);

      clearTimeout(debounce);
      debounce = setTimeout(async () => {
        const before = activeScene(api);
        const next = dependencies(before);
        if (next === signature) return;
        signature = next;
        try {
          const updated = await recalculate(before, false);
          const currentAll = api.getSceneElementsIncludingDeleted();
          const currentActive = currentAll.filter((el) => !el.isDeleted);
          if (dependencies(currentActive) !== next || saving.current) return;
          const byId = new Map(updated.filter((el, i) => el !== before[i]).map((el) => [el.id, el]));
          if (byId.size) {
            api.updateScene({
              elements: currentAll.map((el) => {
                if (el.isDeleted) return el;
                const fresh = byId.get(el.id);
                return fresh ? { ...fresh, x: el.x, y: el.y, angle: el.angle, index: el.index } : el;
              }),
              captureUpdate: CaptureUpdateAction.NEVER,
            });
          }
        } catch (err) {
          setMessage(err.message);
        }
      }, 450);
    });

    const checkpoint = setInterval(() => checkpointRef.current(), 5000);
    bridge.ready();
    return () => {
      ro.disconnect();
      document.removeEventListener('paste', paste, true);
      unsubscribe();
      clearTimeout(debounce);
      clearInterval(checkpoint);
      host.removeEventListener('pointerdown', canvasPointerDown, true);
      host.removeEventListener('dblclick', doubleClick, true);
      inputEvents.forEach((name) => window.removeEventListener(name, activity, true));
      cleanup();
      ocrController?.dispose();
      ocrAnimator?.dispose();
      ocrRef.current = null;
      bridge.requestClose.disconnect(close);
      window.removeEventListener('keydown', keys, true);
    };
  }, [api]);

  const constrain = useCallback(
    (x, y, zoom) => {
      if (!api || !paper.current) return;
      const minZoom = Math.min(1, paper.current.clientWidth / WIDTH);
      const z = Math.max(minZoom, zoom.value);
      const maxLeft = Math.max(0, WIDTH - paper.current.clientWidth / z);
      const nx = Math.min(0, Math.max(-maxLeft, x)),
        ny = Math.min(0, y);
      if (nx !== x || ny !== y || z !== zoom.value) {
        api.updateScene({
          appState: { scrollX: nx, scrollY: ny, zoom: { value: z } },
          captureUpdate: CaptureUpdateAction.NEVER,
        });
      }
      paintPaperBg.current(nx, ny, z);
      const nextPage = Math.max(1, Math.floor(-ny / PAGE) + 1);
      setView((prev) =>
        prev.page === nextPage &&
        Math.abs(prev.zoom - z) < 0.004 &&
        Math.abs(prev.scrollX - nx) < 0.5 &&
        Math.abs(prev.scrollY - ny) < 0.5
          ? prev
          : { scrollX: nx, scrollY: ny, zoom: z, page: nextPage },
      );
    },
    [api],
  );

  const inlinePreview = useMemo(
    () => (inlineMath?.source ? previewSourceSvg(inlineMath.source) : ''),
    [inlineMath?.source],
  );
  const inlineHintText = inlineMath ? naturalHint(inlineMath.source) : '';

  const ocrActions = useMemo(
    () => ({
      enable: (p) => ocrRef.current?.enable(p),
      disable: () => ocrRef.current?.disable(),
      setMagicToolActive: (active) => ocrRef.current?.setMagicToolActive(active),
      cancelAll: () => ocrRef.current?.cancelAll(),
      dismissRecent: () => ocrRef.current?.dismissRecent(),
    }),
    [],
  );

  // Tunnel-based menu replaces its children when their identity changes, so keep
  // the element stable instead of recreating it on every sheet re-render.
  const menuItems = useMemo(() => <MainMenu.DefaultItems.ClearCanvas />, []);

  const inlinePos = useMemo(() => {
    if (!inlineMath) return null;
    const hostW = paper.current?.clientWidth || WIDTH;
    const hostH = paper.current?.clientHeight || 700;
    const cardW = Math.min(540, hostW - 24);
    const rawLeft = (inlineMath.x + view.scrollX) * view.zoom;
    const rawTop = (inlineMath.y + view.scrollY) * view.zoom;
    return {
      left: Math.max(12, Math.min(hostW - cardW - 12, rawLeft)),
      top: Math.max(12, Math.min(hostH - 180, rawTop)),
      width: cardW,
    };
  }, [inlineMath?.x, inlineMath?.y, view.scrollX, view.scrollY, view.zoom]);

  return (
    <main className="sheet-shell">
      <header>
        <button
          type="button"
          className={`header-tool-btn${tocOpen ? ' active' : ''}`}
          title="Spis treści i znaczniki (Ctrl+B)"
          aria-label="Spis treści"
          aria-pressed={tocOpen}
          onClick={() => setTocOpen((v) => !v)}
        >
          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
            <rect x="3" y="4" width="18" height="16" rx="2.5" />
            <line x1="9" y1="4" x2="9" y2="20" />
          </svg>
          <span className="header-tool-label">Spis</span>
          {markers.length > 0 && <span className="header-badge">{markers.length}</span>}
        </button>

        <input
          aria-label="Nazwa kartki"
          value={title}
          readOnly={readOnly}
          maxLength={100}
          onChange={(e) => setTitle(e.target.value)}
        />

        <button
          type="button"
          className="header-search-btn"
          title="Szukaj znaczników i wzorów (Ctrl+K)"
          aria-label="Szukaj na kartce"
          onClick={() => setQuickJumpOpen(true)}
        >
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2">
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.5-3.5" strokeLinecap="round" />
          </svg>
          <span>Ctrl+K</span>
        </button>

        <div className="meta-controls" aria-label="Nawigacja strony i powiększenie">
          {view.page > 1 && <span className="page-pill">Str. {view.page}</span>}
          <div className="zoom-pill">
            <button
              type="button"
              aria-label="Pomniejsz"
              title="Pomniejsz"
              onClick={() => setZoomLevel(view.zoom - 0.15)}
            >
              −
            </button>
            <button
              type="button"
              className="zoom-val"
              title="Dopasuj szerokość A4"
              onClick={() => setZoomLevel(Math.min(1, (paper.current?.clientWidth || WIDTH) / WIDTH))}
            >
              {Math.round(view.zoom * 100)}%
            </button>
            <button
              type="button"
              aria-label="Powiększ"
              title="Powiększ"
              onClick={() => setZoomLevel(view.zoom + 0.15)}
            >
              +
            </button>
          </div>
        </div>

        <button
          type="button"
          className={`header-tool-btn${pdfOpen ? ' active' : ''}${pdfDoc ? ' has-pdf' : ''}`}
          title="Lista zadań PDF — rozwiń, wytnij zadanie i wklej na kartkę (Ctrl+Shift+P)"
          aria-label="Lista zadań PDF"
          aria-pressed={pdfOpen}
          onClick={() => setPdfOpen((v) => !v)}
        >
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
            <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
            <polyline points="14 2 14 8 20 8" />
          </svg>
          <span className="header-tool-label">PDF</span>
        </button>

        {message && (
          <span role="alert" className="status">
            {message}
          </span>
        )}
        <button id="done" type="button" disabled={!api || busy} onClick={() => finish()}>
          {busy ? 'Chwila…' : readOnly ? 'Wróć' : 'Gotowe'}
        </button>
      </header>

      <div className="workspace" inert={busy ? '' : undefined}>
        {tocOpen && (
          <TocSidebar
            tree={markerTree}
            markers={markers}
            activeMarkerId={activeMarkerId}
            collapsedIds={collapsedIds}
            onToggleCollapse={handleToggleCollapse}
            editingId={editingMarkerId}
            setEditingId={setEditingMarkerId}
            readOnly={readOnly}
            pinMode={pinMode}
            onTogglePinMode={() => {
              setMathMode(false);
              setMagicMode(false);
              setPinMode((v) => !v);
            }}
            onAddMarker={(parentId, suggestedTitle) => addMarkerAt(parentId, suggestedTitle)}
            onJumpMarker={jumpToMarker}
            onRenameMarker={handleRenameMarker}
            onDeleteMarker={handleDeleteMarker}
            onIndentMarker={handleIndentMarker}
            onOutdentMarker={handleOutdentMarker}
            onCycleColor={handleCycleColor}
            onToggleDone={handleToggleDone}
            onMoveRelative={handleMoveMarkerRelative}
            onOpenQuickJump={() => setQuickJumpOpen(true)}
            onClose={() => setTocOpen(false)}
          />
        )}

        <div className="paper-stage">
          <div
            className={
              (advanced ? 'paper' : 'paper compact') +
              (pinMode ? ' pin-mode' : '')
            }
            ref={paper}
          >
            <canvas className="paper-bg" ref={bgCanvas} aria-hidden="true" />
            <Excalidraw
              theme="light"
              initialData={initialData}
              excalidrawAPI={setApi}
              langCode={initial.language === 'en' ? 'en' : 'pl-PL'}
              viewModeEnabled={readOnly}
              handleKeyboardGlobally={false}
              onScrollChange={constrain}
              validateEmbeddable={rejectEmbeddable}
              onLinkOpen={blockLinkOpen}
              UIOptions={{
                canvasActions: { loadScene: false, saveToActiveFile: false, export: false, saveAsImage: false },
              }}
            >
              <MainMenu>
                {menuItems}
              </MainMenu>
            </Excalidraw>

            <CanvasMarkerPins
              tree={markerTree}
              view={view}
              hostHeight={paper.current?.clientHeight || 1200}
              activeMarkerId={activeMarkerId}
              flashMarkerId={flashMarkerId}
              readOnly={readOnly}
              onSelectMarker={(id) => {
                setTocOpen(true);
                jumpToMarker(id);
              }}
              onRenameStart={(id) => {
                setTocOpen(true);
                setEditingMarkerId(id);
              }}
              onDragY={handleDragMarkerY}
            />

            {pinMode && !readOnly && (
              <div className="math-banner" role="status">
                Kliknij w wybrane miejsce na kartce, aby przypiąć znacznik · Esc anuluje
              </div>
            )}

            {mathMode && !inlineMath && !pinMode && !readOnly && (
              <div className="math-banner" role="status">
                Kliknij w dowolne miejsce na kartce, aby wpisać wzór · Esc anuluje
              </div>
            )}

            {inlineMath && inlinePos && !readOnly && (
              <div
                ref={inlineRef}
                className="inline-math"
                style={{ left: inlinePos.left, top: inlinePos.top, width: inlinePos.width }}
                onPointerDown={(e) => e.stopPropagation()}
              >
                <div className="inline-math-row">
                  <span className="inline-fx" aria-hidden="true">
                    ƒ
                  </span>
                  <input
                    ref={inlineInputRef}
                    aria-label="Wyrażenie matematyczne"
                    value={inlineMath.source}
                    maxLength={2048}
                    disabled={mathBusy}
                    placeholder="R = 4 kOhm  ·  x^2 - 4 = 0  ·  12V / 4kOhm  ·  int_0^3 x^2 dx"
                    onChange={(e) =>
                      setInlineMath((cur) => (cur ? { ...cur, source: e.target.value, error: '' } : null))
                    }
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        commitInlineMath(e.shiftKey);
                      } else if (e.key === 'Escape') {
                        e.preventDefault();
                        closeInlineMath();
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="inline-icon"
                    title="Przykłady i podpowiedzi"
                    aria-label="Przykłady"
                    aria-expanded={inlineMath.showTips}
                    onClick={() => setInlineMath((cur) => (cur ? { ...cur, showTips: !cur.showTips } : null))}
                  >
                    ?
                  </button>
                  <button
                    type="button"
                    className="inline-go"
                    title="Oblicz (Enter · Shift+Enter dodaje kolejny wiersz)"
                    aria-label="Oblicz"
                    disabled={mathBusy}
                    onClick={() => commitInlineMath(false)}
                  >
                    {mathBusy ? '…' : '↵'}
                  </button>
                </div>

                {inlinePreview && (
                  <div
                    className="inline-preview"
                    aria-label="Podgląd wzoru"
                    dangerouslySetInnerHTML={{ __html: inlinePreview }}
                  />
                )}

                {inlineMath.error && (
                  <div className="inline-error" role="alert">
                    {inlineMath.error}
                  </div>
                )}

                {inlineHintText && !inlineMath.error && (
                  <div className="inline-hint" role="status">
                    {inlineHintText}
                  </div>
                )}

                {inlineMath.defs?.length > 0 && (
                  <div className="inline-defs">
                    <span>Dostępne:</span>
                    {inlineMath.defs.map((d) => (
                      <button
                        key={d}
                        type="button"
                        onClick={() => {
                          setInlineMath((cur) =>
                            cur ? { ...cur, source: (cur.source ? cur.source + ' ' : '') + d } : null,
                          );
                          inlineInputRef.current?.focus();
                        }}
                      >
                        {d}
                      </button>
                    ))}
                  </div>
                )}

                {inlineMath.showTips && (
                  <div className="inline-tips">
                    {STARTER_EXAMPLES.map(([label, expr]) => (
                      <button
                        key={label}
                        type="button"
                        onClick={() => {
                          setInlineMath((cur) => (cur ? { ...cur, source: expr, error: '', showTips: false } : null));
                          inlineInputRef.current?.focus();
                        }}
                      >
                        {label}
                      </button>
                    ))}
                    <small>
                      Enter liczy · Shift+Enter kolejny wiersz · <code>R = 4 kOhm</code> zmienna ·{' '}
                      <code>x^2 - 4 = 0</code> równanie · <code>… in mA</code> jednostki
                    </small>
                  </div>
                )}
              </div>
            )}

            {api && !readOnly && (
              <Tools
                api={api}
                advanced={advanced}
                setAdvanced={setAdvanced}
                mathMode={mathMode}
                setMathMode={setMathMode}
                magicMode={magicMode}
                setMagicMode={setMagicMode}
                onMath={() => openInlineMath(selectedMath)}
                onAddMarker={() => {
                  setMathMode(false);
                  setMagicMode(false);
                  setPinMode(true);
                }}
                paperStyle={paperStyle}
                setPaperStyle={setPaperStyle}
                ocrUi={ocrUi}
                ocrActions={ocrActions}
              />
            )}

            {magicMode &&
              !readOnly &&
              ocrUi &&
              (ocrUi.backend.status === 'downloading' ||
                ocrUi.backend.status === 'loading' ||
                ocrUi.backend.status === 'error') && (
                <div className="magic-status-pill" role="status">
                  <span className={`magic-status-dot status-${ocrUi.backend.status}`} aria-hidden="true" />
                  <span className="magic-status-text">
                    {ocrUi.backend.status === 'downloading'
                      ? `Przygotowywanie magicznego ołówka · ${ocrUi.backend.progress}%`
                      : ocrUi.backend.status === 'loading'
                        ? 'Uruchamianie magicznego ołówka…'
                        : ocrUi.backend.error || 'Nie udało się uruchomić magicznego ołówka'}
                  </span>
                  {ocrUi.backend.status === 'downloading' && (
                    <span className="magic-status-rail" aria-hidden="true">
                      <span style={{ width: `${Math.max(5, ocrUi.backend.progress)}%` }} />
                    </span>
                  )}
                </div>
              )}

            {ocrUi?.recentConversion && !readOnly && (
              <div className="ocr-toast" role="status">
                <span className="ocr-toast-label">{ocrUi.recentConversion.label}</span>
                {ocrUi.recentConversion.summary && (
                  <span className="ocr-toast-summary">{ocrUi.recentConversion.summary}</span>
                )}
                {ocrUi.recentConversion.canUndo && (
                  <button
                    type="button"
                    onClick={() => {
                      ocrActions.dismissRecent();
                      triggerUndo();
                    }}
                  >
                    Cofnij
                  </button>
                )}
              </div>
            )}
          </div>
        </div>

        {pdfOpen && (
          <PdfDrawer
            bridge={bridge}
            notePdfs={initial.notePdfs || []}
            pdfDoc={pdfDoc}
            pdfBusy={pdfBusy}
            pdfError={pdfError}
            pageIndex={pdfPageIndex}
            setPageIndex={setPdfPageIndex}
            pageCache={pdfPageCache}
            onRequestPage={requestPdfPage}
            onOpenDialog={openPdfDialog}
            onOpenNotePdf={openNotePdf}
            onLoadFile={loadDroppedPdfFile}
            onClearPdf={clearPdf}
            onCropToCanvas={pastePdfCrop}
            onClose={() => setPdfOpen(false)}
            readOnly={readOnly}
            autoCollapse={pdfAutoCollapse}
            setAutoCollapse={setPdfAutoCollapse}
            width={pdfWidth}
            setWidth={setPdfWidth}
          />
        )}

        {!pdfOpen && pdfDoc && (
          <button
            type="button"
            className="pdf-edge-tab"
            title={`Rozwiń PDF: ${pdfDoc.title} (Ctrl+Shift+P)`}
            onClick={() => setPdfOpen(true)}
          >
            <span>PDF</span>
            <small>{pdfPageIndex + 1}/{pdfDoc.pageCount}</small>
          </button>
        )}
      </div>

      {quickJumpOpen && (
        <MarkerQuickJump
          tree={markerTree}
          elements={api ? activeScene(api) : initial.scene.elements}
          readOnly={readOnly}
          onJumpMarker={(id) => {
            setTocOpen(true);
            jumpToMarker(id);
          }}
          onJumpElement={(y) => scrollToSceneY(y)}
          onCreateMarker={(name) => addMarkerAt(null, name)}
          onClose={() => {
            setQuickJumpOpen(false);
            focusCanvas();
          }}
        />
      )}
    </main>
  );
}

new QWebChannel(qt.webChannelTransport, (channel) => {
  const bridge = channel.objects.sheet;
  bridge.initial((raw) =>
    createRoot(document.getElementById('root')).render(
      <Worksheet bridge={bridge} initial={JSON.parse(raw)} />,
    ),
  );
});
