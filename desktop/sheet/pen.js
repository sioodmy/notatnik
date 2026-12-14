// Rnote-grade stylus & handwriting engine:
// - Pixel-identical live ink via Excalidraw's getFreeDrawSvgPath (zero lift-off jump)
// - Coalesced + predicted hardware samples, pressure + tilt nib profiles, optional stabilizer
// - Hold-to-straighten lines (and Shift straight lines)
// - Dual-mode eraser (whole-stroke with live dim preview + precision split-path eraser)
// - Palm rejection, hover cursor ring/nib dot, 2-finger Undo / 3-finger Redo
// - Tombstone-preserving updateScene calls for rock-solid Undo/Redo history

import {
  CaptureUpdateAction,
  getCommonBounds,
  getFreeDrawSvgPath,
  newElementWith,
  restoreElements,
  viewportCoordsToSceneCoords,
} from '@excalidraw/excalidraw';

const IS_MAC = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/i.test(navigator.platform || '');

function span(points, axis) {
  let min = 0,
    max = 0;
  for (const point of points) {
    if (point[axis] < min) min = point[axis];
    if (point[axis] > max) max = point[axis];
  }
  return max - min;
}

function focusCanvas() {
  const el = document.querySelector('.excalidraw');
  if (el && document.activeElement !== el) {
    el.focus({ preventScroll: true });
  }
}

export function triggerUndo() {
  const btn = document.querySelector('.excalidraw [data-testid="button-undo"]');
  if (btn) {
    if (!btn.disabled) btn.click();
    focusCanvas();
    return;
  }
  const el = document.querySelector('.excalidraw');
  if (!el) return;
  focusCanvas();
  el.dispatchEvent(
    new KeyboardEvent('keydown', {
      key: 'z',
      code: 'KeyZ',
      ctrlKey: !IS_MAC,
      metaKey: IS_MAC,
      bubbles: true,
      cancelable: true,
    }),
  );
}

export function triggerRedo() {
  const btn = document.querySelector('.excalidraw [data-testid="button-redo"]');
  if (btn) {
    if (!btn.disabled) btn.click();
    focusCanvas();
    return;
  }
  const el = document.querySelector('.excalidraw');
  if (!el) return;
  focusCanvas();
  el.dispatchEvent(
    new KeyboardEvent('keydown', {
      key: 'z',
      code: 'KeyZ',
      ctrlKey: !IS_MAC,
      metaKey: IS_MAC,
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    }),
  );
}

export function observeHistoryState(onChange) {
  let undoBtn = null,
    redoBtn = null;
  let last = '';
  const read = () => {
    undoBtn = document.querySelector('.excalidraw [data-testid="button-undo"]');
    redoBtn = document.querySelector('.excalidraw [data-testid="button-redo"]');
    const next = {
      canUndo: undoBtn ? !undoBtn.disabled : true,
      canRedo: redoBtn ? !redoBtn.disabled : false,
    };
    // The observer sees every canvas DOM mutation; don't re-render the dock
    // when neither history state actually changed.
    const signature = next.canUndo + ':' + next.canRedo;
    if (signature === last) return;
    last = signature;
    onChange(next);
  };
  read();
  const root = document.querySelector('.excalidraw') || document.body;
  const observer = new MutationObserver(read);
  observer.observe(root, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['disabled'],
  });
  return () => observer.disconnect();
}

// Segment-to-point squared distance
function distPointToSegSq(px, py, ax, ay, bx, by) {
  const vx = bx - ax,
    vy = by - ay;
  const lenSq = vx * vx + vy * vy;
  if (lenSq < 1e-9) {
    const dx = px - ax,
      dy = py - ay;
    return dx * dx + dy * dy;
  }
  const t = Math.max(0, Math.min(1, ((px - ax) * vx + (py - ay) * vy) / lenSq));
  const dx = px - (ax + t * vx),
    dy = py - (ay + t * vy);
  return dx * dx + dy * dy;
}

// Segment-to-segment minimum distance (prevents fast eraser sweeps from skipping thin strokes)
function orient(ax, ay, bx, by, cx, cy) {
  return (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
}

function segmentsIntersect(ax, ay, bx, by, cx, cy, dx, dy) {
  const o1 = orient(ax, ay, bx, by, cx, cy);
  const o2 = orient(ax, ay, bx, by, dx, dy);
  const o3 = orient(cx, cy, dx, dy, ax, ay);
  const o4 = orient(cx, cy, dx, dy, bx, by);
  return ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0));
}

function distSegToSegSq(ax, ay, bx, by, cx, cy, dx, dy) {
  if (segmentsIntersect(ax, ay, bx, by, cx, cy, dx, dy)) return 0;
  return Math.min(
    distPointToSegSq(ax, ay, cx, cy, dx, dy),
    distPointToSegSq(bx, by, cx, cy, dx, dy),
    distPointToSegSq(cx, cy, ax, ay, bx, by),
    distPointToSegSq(dx, dy, ax, ay, bx, by),
  );
}

function scenePointsOfFreedraw(el) {
  const [left, top, right, bottom] = getCommonBounds([el]);
  const cx = (left + right) / 2,
    cy = (top + bottom) / 2;
  const c = Math.cos(el.angle || 0),
    s = Math.sin(el.angle || 0);
  return el.points.map(([px, py]) => {
    const wx = el.x + px,
      wy = el.y + py;
    if (!el.angle) return [wx, wy];
    const dx = wx - cx,
      dy = wy - cy;
    return [cx + dx * c - dy * s, cy + dx * s + dy * c];
  });
}

function segmentTouchesElement(el, p0, p1, radius) {
  const [left, top, right, bottom] = getCommonBounds([el]);
  const minX = Math.min(p0.x, p1.x) - radius,
    maxX = Math.max(p0.x, p1.x) + radius;
  const minY = Math.min(p0.y, p1.y) - radius,
    maxY = Math.max(p0.y, p1.y) + radius;
  if (maxX < left || minX > right || maxY < top || minY > bottom) return false;
  if (el.type === 'freedraw') {
    const pts = scenePointsOfFreedraw(el);
    const r = radius + Math.max(1.5, el.strokeWidth * 0.75);
    const rSq = r * r;
    for (let i = 0; i < pts.length; i++) {
      const a = pts[Math.max(0, i - 1)],
        b = pts[i];
      if (distSegToSegSq(a[0], a[1], b[0], b[1], p0.x, p0.y, p1.x, p1.y) <= rSq) return true;
    }
    return false;
  }
  // For non-freedraw shapes (when ink-only is off), check bounding box intersection
  return true;
}

// Precision split-path eraser: cuts freedraw strokes cleanly along the eraser polyline
// while preserving exact original pressure & tilt samples on every surviving segment.
function splitFreedrawElement(el, eraserPts, radius) {
  if (el.type !== 'freedraw' || !eraserPts.length) return null;
  const [left, top, right, bottom] = getCommonBounds([el]);
  let eMinX = Infinity,
    eMinY = Infinity,
    eMaxX = -Infinity,
    eMaxY = -Infinity;
  for (const pt of eraserPts) {
    if (pt.x < eMinX) eMinX = pt.x;
    if (pt.y < eMinY) eMinY = pt.y;
    if (pt.x > eMaxX) eMaxX = pt.x;
    if (pt.y > eMaxY) eMaxY = pt.y;
  }
  const thresh = radius + Math.max(1.5, el.strokeWidth * 0.65);
  if (eMaxX + thresh < left || eMinX - thresh > right || eMaxY + thresh < top || eMinY - thresh > bottom)
    return null;

  const scenePts = scenePointsOfFreedraw(el);
  const pressures = el.pressures || [];
  const tilts = el.customData?.tilt || [];
  const maxStep = Math.max(2, radius * 0.38);

  // Densify long segments so fast pen strokes split crisply at the eraser boundary
  const dense = [];
  for (let i = 0; i < scenePts.length; i++) {
    const cur = scenePts[i];
    const pCur = pressures[i] ?? 0.5;
    const tCur = tilts[i] || [0, 0];
    if (i > 0) {
      const prev = scenePts[i - 1];
      const pPrev = pressures[i - 1] ?? 0.5;
      const tPrev = tilts[i - 1] || [0, 0];
      const dist = Math.hypot(cur[0] - prev[0], cur[1] - prev[1]);
      if (dist > maxStep) {
        const steps = Math.ceil(dist / maxStep);
        for (let k = 1; k < steps; k++) {
          const f = k / steps;
          dense.push({
            x: prev[0] + (cur[0] - prev[0]) * f,
            y: prev[1] + (cur[1] - prev[1]) * f,
            p: pPrev + (pCur - pPrev) * f,
            tx: tPrev[0] + (tCur[0] - tPrev[0]) * f,
            ty: tPrev[1] + (tCur[1] - tPrev[1]) * f,
          });
        }
      }
    }
    dense.push({ x: cur[0], y: cur[1], p: pCur, tx: tCur[0], ty: tCur[1] });
  }

  const threshSq = thresh * thresh;
  let anyErased = false;
  const keep = dense.map((v) => {
    for (let i = 0; i < eraserPts.length; i++) {
      const a = eraserPts[Math.max(0, i - 1)],
        b = eraserPts[i];
      if (distPointToSegSq(v.x, v.y, a.x, a.y, b.x, b.y) <= threshSq) {
        anyErased = true;
        return false;
      }
    }
    return true;
  });

  if (!anyErased) return null;

  const runs = [];
  let current = [];
  for (let i = 0; i < dense.length; i++) {
    if (keep[i]) {
      current.push(dense[i]);
    } else if (current.length) {
      runs.push(current);
      current = [];
    }
  }
  if (current.length) runs.push(current);

  const pieces = [];
  for (const run of runs) {
    if (run.length < 2) continue;
    const x0 = run[0].x,
      y0 = run[0].y;
    const pts = run.map((v) => [v.x - x0, v.y - y0]);
    const w = span(pts, 0),
      h = span(pts, 1);
    if (Math.hypot(w, h) < 0.75) continue;
    const pres = run.map((v) => v.p);
    const tlt = run.map((v) => [Math.round(v.tx), Math.round(v.ty)]);
    pieces.push({
      type: 'freedraw',
      id: crypto.randomUUID(),
      x: x0,
      y: y0,
      points: pts,
      pressures: pres,
      lastCommittedPoint: pts[pts.length - 1],
      width: Math.max(0.01, w),
      height: Math.max(0.01, h),
      angle: 0,
      simulatePressure: el.simulatePressure,
      strokeColor: el.strokeColor,
      strokeWidth: el.strokeWidth,
      opacity: el.opacity,
      roughness: el.roughness ?? 0,
      groupIds: el.groupIds || [],
      customData: { ...(el.customData || {}), tilt: tlt },
    });
  }
  if (!pieces.length) return [];
  const restored = restoreElements(pieces, null);
  for (let i = 0; i < restored.length; i++) {
    restored[i].lastCommittedPoint = pieces[i].lastCommittedPoint;
  }
  return restored;
}

function nibPressure(nib, rawPressure, tiltX, tiltY) {
  const p = Number.isFinite(rawPressure) ? rawPressure : 0.5;
  if (nib === 'highlighter') return 0.5;
  if (nib === 'brush') return Math.min(1, Math.max(0.08, p + Math.hypot(tiltX || 0, tiltY || 0) / 155));
  if (nib === 'fountain') {
    const tiltFactor = 0.85 + Math.abs(Math.cos(((tiltX || 0) * Math.PI) / 180 - 0.6)) * 0.28;
    return Math.min(1, Math.max(0.08, Math.pow(Math.max(0.01, p), 0.78) * tiltFactor));
  }
  // Default 'pen': preserve full dynamic range for real styluses (so light < 0.3 & heavy > 0.7)
  return Math.min(1, Math.max(0.02, p));
}

function isNearlyStraight(samples) {
  if (samples.length < 5) return false;
  const first = samples[0],
    last = samples[samples.length - 1];
  const len = Math.hypot(last.x - first.x, last.y - first.y);
  if (len < 36) return false;
  let maxDev = 0;
  for (const s of samples) {
    const d = Math.sqrt(distPointToSegSq(s.x, s.y, first.x, first.y, last.x, last.y));
    if (d > maxDev) maxDev = d;
  }
  return maxDev <= Math.max(12, len * 0.14);
}

function straightSamples(first, last) {
  const steps = Math.max(8, Math.min(32, Math.ceil(Math.hypot(last.x - first.x, last.y - first.y) / 14)));
  const out = [];
  for (let i = 0; i <= steps; i++) {
    const f = i / steps;
    out.push({
      x: first.x + (last.x - first.x) * f,
      y: first.y + (last.y - first.y) * f,
      pressure: first.pressure + (last.pressure - first.pressure) * f,
      tiltX: last.tiltX || 0,
      tiltY: last.tiltY || 0,
    });
  }
  return out;
}

export function attachPen(host, api, { onUndo, onRedo, onStrokeStart, onStrokeEnd } = {}) {
  const overlay = document.createElement('canvas');
  Object.assign(overlay.style, {
    position: 'absolute',
    inset: 0,
    pointerEvents: 'none',
    zIndex: 3,
  });
  host.append(overlay);
  const ctx = overlay.getContext('2d');

  let stroke = null,
    hover = null,
    frame = 0,
    lastPenUp = 0,
    holdTimer = 0;

  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  // Subtle ephemeral shimmer motes trailing the Magic Pencil nib while writing.
  let magicMotes = [];
  let lastMoteAt = 0;

  // Multi-finger tap undo/redo state
  const touches = new Map();
  let tapPeak = 0,
    tapStart = 0,
    tapMoved = false;

  const listeners = new AbortController();
  const on = (name, fn, target = host) =>
    target.addEventListener(name, fn, { capture: true, signal: listeners.signal });

  function syncOverlaySize() {
    const bounds = host.getBoundingClientRect();
    const ratio = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(bounds.width * ratio));
    const h = Math.max(1, Math.round(bounds.height * ratio));
    if (overlay.width !== w || overlay.height !== h) {
      overlay.width = w;
      overlay.height = h;
      overlay.style.width = bounds.width + 'px';
      overlay.style.height = bounds.height + 'px';
    }
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    return bounds;
  }

  function eraserRadiusPx() {
    return Math.max(6, Number(host.dataset.eraserSize) || 18);
  }

  function stabilizerAlpha() {
    const mode = host.dataset.stabilizer || 'light';
    if (mode === 'off') return 0;
    if (mode === 'strong') return 0.55;
    return 0.25;
  }

  function renderCursor(bounds) {
    if (!hover) return;
    const state = api.getAppState();
    const x = hover.x - bounds.left,
      y = hover.y - bounds.top;
    const showEraser =
      stroke?.erasing ||
      hover.isEraser ||
      state.activeTool.type === 'eraser';
    if (showEraser) {
      const r = eraserRadiusPx();
      ctx.save();
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fillStyle = stroke?.erasing ? 'rgba(180, 70, 53, 0.11)' : 'rgba(255, 254, 250, 0.45)';
      ctx.fill();
      ctx.lineWidth = 2.5;
      ctx.strokeStyle = 'rgba(255, 254, 250, 0.9)';
      ctx.stroke();
      ctx.lineWidth = 1.4;
      ctx.strokeStyle = stroke?.erasing ? '#b44635' : 'rgba(80, 72, 66, 0.72)';
      ctx.stroke();
      ctx.restore();
      return;
    }
    if (hover.pointerType === 'pen' && state.activeTool.type === 'freedraw' && !stroke) {
      const r = Math.max(2, state.currentItemStrokeWidth * state.zoom.value * 1.15);
      ctx.save();
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(255, 254, 250, 0.9)';
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.strokeStyle = state.currentItemStrokeColor;
      ctx.lineWidth = 1.1;
      ctx.stroke();
      ctx.restore();
    }
  }

  function paint() {
    frame = 0;
    const bounds = syncOverlaySize();
    ctx.clearRect(0, 0, bounds.width, bounds.height);

    if (stroke) {
      const { style } = stroke;
      const zoom = style.zoom.value;
      const scrollX = style.scrollX;
      const scrollY = style.scrollY;

      if (stroke.erasing) {
        if (stroke.eraserMode === 'split') {
          // Live precision eraser trail mask in paper color so cuts feel instantaneous at 120fps
          const pts = stroke.samples;
          if (pts.length) {
            ctx.save();
            ctx.lineCap = 'round';
            ctx.lineJoin = 'round';
            ctx.lineWidth = stroke.radiusPx * 2;
            ctx.strokeStyle = 'rgba(255, 254, 250, 0.88)';
            ctx.beginPath();
            ctx.moveTo(pts[0].x - bounds.left, pts[0].y - bounds.top);
            for (let i = 1; i < pts.length; i++) {
              ctx.lineTo(pts[i].x - bounds.left, pts[i].y - bounds.top);
            }
            if (pts.length === 1) ctx.lineTo(pts[0].x - bounds.left + 0.1, pts[0].y - bounds.top);
            ctx.stroke();
            ctx.restore();
          }
        } else {
          // Live whole-stroke dim preview: visually fades every touched stroke immediately!
          ctx.save();
          ctx.scale(zoom, zoom);
          ctx.translate(scrollX, scrollY);
          for (const el of stroke.candidates) {
            if (!stroke.erasing.has(el.id)) continue;
            if (el.type === 'freedraw') {
              const path = new Path2D(getFreeDrawSvgPath(el));
              const [left, top, right, bottom] = getCommonBounds([el]);
              ctx.save();
              if (el.angle) {
                const cx = (left + right) / 2,
                  cy = (top + bottom) / 2;
                ctx.translate(cx, cy);
                ctx.rotate(el.angle);
                ctx.translate(-cx, -cy);
              }
              ctx.translate(el.x, el.y);
              ctx.fillStyle = 'rgba(255, 254, 250, 0.76)';
              ctx.fill(path);
              ctx.restore();
            } else {
              const [l, t, r, b] = getCommonBounds([el]);
              ctx.fillStyle = 'rgba(255, 254, 250, 0.72)';
              ctx.fillRect(l - 2, t - 2, r - l + 4, b - t + 4);
              ctx.strokeStyle = 'rgba(180, 70, 53, 0.55)';
              ctx.lineWidth = 1.5 / zoom;
              ctx.strokeRect(l - 2, t - 2, r - l + 4, b - t + 4);
            }
          }
          ctx.restore();
        }
      } else if (stroke.samples.length) {
        // Pixel-identical live ink preview via Excalidraw's exact getFreeDrawSvgPath!
        const allSamples = stroke.snapped
          ? straightSamples(stroke.samples[0], stroke.samples[stroke.samples.length - 1])
          : stroke.predicted.length
            ? [...stroke.samples, ...stroke.predicted]
            : stroke.samples;
        const coords = allSamples.map((p) =>
          viewportCoordsToSceneCoords({ clientX: p.x, clientY: p.y }, style),
        );
        const x0 = coords[0].x,
          y0 = coords[0].y;
        const pts = coords.map((c) => [c.x - x0, c.y - y0]);
        const pres = allSamples.map((p) => p.pressure);
        if (pts.length === 1) {
          pts.push([0.01, 0.01]);
          pres.push(pres[0]);
        }
        const pathData = getFreeDrawSvgPath({
          points: pts,
          pressures: pres,
          simulatePressure: false,
          strokeWidth: style.currentItemStrokeWidth,
          lastCommittedPoint: stroke.snapped ? pts[pts.length - 1] : null,
        });
        if (pathData) {
          const path = new Path2D(pathData);
          ctx.save();
          ctx.globalAlpha = style.currentItemOpacity / 100;
          ctx.scale(zoom, zoom);
          ctx.translate(scrollX + x0, scrollY + y0);
          ctx.fillStyle = style.currentItemStrokeColor;
          ctx.fill(path);
          // Subtle warm-luminous sheen trailing the Magic Pencil nib while writing.
          if (stroke.magic && !reducedMotion.matches) {
            const tip = coords[coords.length - 1];
            const tipLocalX = tip.x - x0;
            const tipLocalY = tip.y - y0;
            const glowR = Math.max(26, Math.min(72, style.currentItemStrokeWidth * 22));
            const grad = ctx.createRadialGradient(tipLocalX, tipLocalY, 0, tipLocalX, tipLocalY, glowR);
            grad.addColorStop(0, 'rgba(236, 178, 120, 0.88)');
            grad.addColorStop(0.45, 'rgba(180, 70, 53, 0.52)');
            grad.addColorStop(1, 'rgba(180, 70, 53, 0)');
            ctx.fillStyle = grad;
            ctx.fill(path);
          }
          ctx.restore();
        }
      }
    }

    // Render delicate fading Magic Pencil micro-motes in viewport space.
    if (magicMotes.length && !reducedMotion.matches) {
      const now = performance.now();
      const alive = [];
      ctx.save();
      for (const m of magicMotes) {
        const age = (now - m.born) / m.life;
        if (age >= 1) continue;
        alive.push(m);
        const alpha = Math.sin(age * Math.PI) * 0.62;
        const px = m.x - bounds.left + m.vx * age;
        const py = m.y - bounds.top + m.vy * age;
        const r = m.r * (1 - age * 0.45);
        ctx.fillStyle = m.warm
          ? `rgba(214, 144, 86, ${alpha.toFixed(3)})`
          : `rgba(180, 70, 53, ${(alpha * 0.85).toFixed(3)})`;
        ctx.beginPath();
        ctx.arc(px, py, Math.max(0.4, r), 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
      magicMotes = alive;
      if (magicMotes.length) schedulePaint();
    }

    renderCursor(bounds);
  }

  function schedulePaint() {
    if (!frame) frame = requestAnimationFrame(paint);
  }

  function clearHoldTimer() {
    if (holdTimer) {
      clearTimeout(holdTimer);
      holdTimer = 0;
    }
  }

  function resetHoldTimer() {
    clearHoldTimer();
    if (!stroke || stroke.erasing || stroke.snapped || host.dataset.holdSnap === 'false') return;
    if (stroke.samples.length < 5) return;
    const anchor = stroke.samples[stroke.samples.length - 1];
    const started = performance.now();
    holdTimer = window.setTimeout(() => {
      holdTimer = 0;
      if (!stroke || stroke.erasing || stroke.snapped) return;
      if (performance.now() - stroke.lastMoveAt < 380 || performance.now() - started < 380) return;
      const cur = stroke.samples[stroke.samples.length - 1];
      if (Math.hypot(cur.x - anchor.x, cur.y - anchor.y) <= 3.5 && isNearlyStraight(stroke.samples)) {
        stroke.snapped = true;
        schedulePaint();
      }
    }, 440);
  }

  function sample(event) {
    const coalesced = event.getCoalescedEvents?.();
    const list = coalesced?.length ? coalesced : [event];
    const nib = host.dataset.nib || 'pen';
    const alpha = stroke.erasing ? 0 : stabilizerAlpha();

    for (const p of list) {
      const pressure = nibPressure(nib, p.pressure, p.tiltX, p.tiltY);
      let sx = p.clientX,
        sy = p.clientY;
      if (alpha > 0 && stroke.samples.length > 0 && !stroke.snapped) {
        const prev = stroke.samples[stroke.samples.length - 1];
        sx = prev.x + (1 - alpha) * (sx - prev.x);
        sy = prev.y + (1 - alpha) * (sy - prev.y);
      }
      stroke.lastMoveAt = performance.now();
      stroke.rawLast = { x: p.clientX, y: p.clientY, pressure, tiltX: p.tiltX || 0, tiltY: p.tiltY || 0 };
      stroke.samples.push({ x: sx, y: sy, pressure, tiltX: p.tiltX || 0, tiltY: p.tiltY || 0 });
      if (stroke.magic && !reducedMotion.matches) {
        const now = performance.now();
        if (now - lastMoteAt >= 42 && magicMotes.length < 10) {
          lastMoteAt = now;
          const angle = Math.random() * Math.PI * 2;
          const dist = 2.5 + Math.random() * 4.5;
          magicMotes.push({
            x: sx + (Math.random() - 0.5) * 4,
            y: sy + (Math.random() - 0.5) * 4,
            vx: Math.cos(angle) * dist,
            vy: Math.sin(angle) * dist - 2.5,
            r: 1.15 + Math.random() * 0.85,
            born: now,
            life: 280 + Math.random() * 140,
            warm: Math.random() > 0.42,
          });
        }
      }
      if (event.shiftKey && !stroke.erasing) stroke.snapped = true;

      if (stroke.erasing) {
        const curPt = viewportCoordsToSceneCoords({ clientX: p.clientX, clientY: p.clientY }, stroke.style);
        const prevPt = stroke.eraserScenePts[stroke.eraserScenePts.length - 1] || curPt;
        stroke.eraserScenePts.push(curPt);
        if (stroke.eraserMode === 'stroke') {
          const sceneR = stroke.radiusPx / stroke.style.zoom.value;
          for (const el of stroke.candidates) {
            if (!stroke.erasing.has(el.id) && segmentTouchesElement(el, prevPt, curPt, sceneR)) {
              stroke.erasing.add(el.id);
            }
          }
        }
      }
    }

    // Grab predicted events for ultra-low-latency live preview (never committed to scene!)
    if (!stroke.erasing && !stroke.snapped) {
      const predicted = event.getPredictedEvents?.();
      stroke.predicted = predicted?.length
        ? predicted.slice(0, 3).map((p) => ({
            x: p.clientX,
            y: p.clientY,
            pressure: nibPressure(nib, p.pressure, p.tiltX, p.tiltY),
            tiltX: p.tiltX || 0,
            tiltY: p.tiltY || 0,
          }))
        : [];
      resetHoldTimer();
    } else {
      stroke.predicted = [];
    }

    hover = {
      x: event.clientX,
      y: event.clientY,
      pointerType: event.pointerType,
      isEraser: Boolean(stroke.erasing),
    };
    schedulePaint();
  }

  on('contextmenu', (e) => {
    if (stroke?.erasing || e.pointerType === 'pen') {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  });

  on('pointerdown', (e) => {
    // Track touch fingers for 2-finger Undo / 3-finger Redo AND palm rejection
    if (e.pointerType === 'touch') {
      if (e.target.matches('canvas')) {
        touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (touches.size === 1) {
          tapStart = Date.now();
          tapPeak = 1;
          tapMoved = false;
        } else {
          tapPeak = Math.max(tapPeak, touches.size);
        }
      }
      const style = api.getAppState();
      const palmActive =
        Boolean(stroke) ||
        Date.now() - lastPenUp < 280 ||
        (host.dataset.palmReject === 'on' &&
          (style.activeTool.type === 'freedraw' || style.activeTool.type === 'eraser'));
      if (palmActive && touches.size <= 1) {
        e.stopImmediatePropagation();
        e.preventDefault();
      }
      return;
    }

    if (!e.target.matches('canvas') || stroke || host.dataset.mathMode === 'true') return;
    const style = api.getAppState();
    const isPen = e.pointerType === 'pen';
    const isMouse = e.pointerType === 'mouse';
    const stylusEraser = isPen && (e.button === 5 || e.button === 2 || (e.buttons & 32) !== 0 || (e.buttons & 2) !== 0);
    const toolEraser = style.activeTool.type === 'eraser' && e.button === 0 && (isPen || isMouse);
    const erasing = stylusEraser || toolEraser;

    const isMagic = host.dataset.magicMode === 'true' && !erasing;

    if (
      !erasing &&
      (style.activeTool.type !== 'freedraw' || e.button !== 0 || (!isPen && !(isMagic && isMouse)))
    )
      return;

    focusCanvas();
    if (isPen && !style.penMode && host.dataset.palmReject !== 'off') {
      api.updateScene({
        appState: { penMode: true, penDetected: true },
        captureUpdate: CaptureUpdateAction.NEVER,
      });
    }

    const inkOnly = stylusEraser ? true : host.dataset.eraserInkOnly !== 'false';
    const eraserMode = host.dataset.eraserMode === 'split' ? 'split' : 'stroke';
    const radiusPx = eraserRadiusPx();
    const candidates = erasing
      ? api
          .getSceneElements()
          .filter((el) => !el.locked && (inkOnly ? el.type === 'freedraw' : !el.customData?.formula || !stylusEraser))
      : [];

    stroke = {
      id: e.pointerId,
      pointerType: e.pointerType,
      magic: isMagic,
      samples: [],
      predicted: [],
      rawLast: null,
      snapped: Boolean(e.shiftKey),
      style: api.getAppState(),
      erasing: erasing ? new Set() : null,
      eraserMode,
      radiusPx,
      eraserScenePts: [],
      candidates,
    };

    try {
      host.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic CDP events may not support pointer capture
    }
    sample(e);
    if (!erasing && onStrokeStart) {
      const pt = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, stroke.style);
      onStrokeStart({ x: pt.x, y: pt.y, pointerType: e.pointerType });
    }
    e.stopImmediatePropagation();
    e.preventDefault();
  });

  on('pointermove', (e) => {
    if (e.pointerType === 'touch') {
      const start = touches.get(e.pointerId);
      if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) > 14) tapMoved = true;
      return;
    }

    if (stroke && stroke.id === e.pointerId) {
      sample(e);
      e.stopImmediatePropagation();
      e.preventDefault();
      return;
    }

    // Hover feedback (pen nib dot or eraser circle) + auto-enable penMode on stylus hover
    if (e.target.matches('canvas')) {
      if (e.pointerType === 'pen' && host.dataset.palmReject !== 'off') {
        const st = api.getAppState();
        if (!st.penMode || !st.penDetected) {
          api.updateScene({
            appState: { penMode: true, penDetected: true },
            captureUpdate: CaptureUpdateAction.NEVER,
          });
        }
      }
      hover = {
        x: e.clientX,
        y: e.clientY,
        pointerType: e.pointerType,
        isEraser: e.pointerType === 'pen' && ((e.buttons & 32) !== 0 || (e.buttons & 2) !== 0),
      };
      schedulePaint();
    } else if (hover) {
      hover = null;
      schedulePaint();
    }
  });

  on('pointerleave', () => {
    if (!stroke && hover) {
      hover = null;
      schedulePaint();
    }
  });

  function cancelActiveStroke() {
    if (!stroke) return;
    const wasDrawing = !stroke.erasing;
    clearHoldTimer();
    stroke = null;
    schedulePaint();
    if (wasDrawing && onStrokeEnd) onStrokeEnd(null);
  }

  function finish(e) {
    if (e.pointerType === 'touch') {
      touches.delete(e.pointerId);
      if (touches.size === 0 && !tapMoved && Date.now() - tapStart < 280) {
        if (tapPeak === 2 && onUndo) onUndo();
        else if (tapPeak === 3 && onRedo) onRedo();
      }
      if (touches.size === 0) tapPeak = 0;
      return;
    }

    if (stroke?.id !== e.pointerId) return;
    const active = stroke;
    stroke = null;
    if (hover) hover.isEraser = false;
    clearHoldTimer();
    if (active.pointerType === 'pen') lastPenUp = Date.now();

    const { samples, style, erasing, eraserMode, radiusPx, eraserScenePts, candidates, snapped, rawLast } = active;
    if (e.type === 'pointercancel') {
      schedulePaint();
      if (!erasing && onStrokeEnd) onStrokeEnd(null);
      e.stopImmediatePropagation();
      e.preventDefault();
      return;
    }

    if (erasing) {
      const all = api.getSceneElementsIncludingDeleted();
      if (eraserMode === 'split') {
        const sceneR = radiusPx / style.zoom.value;
        const deletedIds = new Set();
        const additions = [];
        for (const el of candidates) {
          if (el.type === 'freedraw') {
            const pieces = splitFreedrawElement(el, eraserScenePts, sceneR);
            if (pieces !== null) {
              deletedIds.add(el.id);
              additions.push(...pieces);
            }
          } else {
            // Non-freedraw shape touched while ink-only is off: remove whole object
            for (let i = 0; i < eraserScenePts.length; i++) {
              const a = eraserScenePts[Math.max(0, i - 1)],
                b = eraserScenePts[i];
              if (segmentTouchesElement(el, a, b, sceneR)) {
                deletedIds.add(el.id);
                break;
              }
            }
          }
        }
        if (deletedIds.size) {
          const next = all.map((el) => (deletedIds.has(el.id) ? newElementWith(el, { isDeleted: true }) : el));
          api.updateScene({
            elements: [...next, ...additions],
            captureUpdate: CaptureUpdateAction.IMMEDIATELY,
          });
        }
      } else if (erasing.size) {
        api.updateScene({
          elements: all.map((el) => (erasing.has(el.id) ? newElementWith(el, { isDeleted: true }) : el)),
          captureUpdate: CaptureUpdateAction.IMMEDIATELY,
        });
      }
      schedulePaint();
      e.stopImmediatePropagation();
      e.preventDefault();
      return;
    }

    // Finalize ink stroke — catch up stabilizer endpoint to true pen-up coordinate
    let finalSamples = samples;
    if (snapped && samples.length >= 2) {
      finalSamples = straightSamples(samples[0], rawLast || samples[samples.length - 1]);
    } else if (rawLast && samples.length > 0) {
      const last = samples[samples.length - 1];
      if (Math.hypot(rawLast.x - last.x, rawLast.y - last.y) > 0.5) {
        finalSamples = [...samples, rawLast];
      }
    }

    const coords = finalSamples.map((p) =>
      viewportCoordsToSceneCoords({ clientX: p.x, clientY: p.y }, style),
    );
    const { x, y } = coords[0];
    const points = coords.map((p) => [p.x - x, p.y - y]);
    const pressures = finalSamples.map((p) => p.pressure);
    if (points.length === 1) {
      points.push([0.01, 0.01]);
      pressures.push(pressures[0]);
    }
    const restored = restoreElements(
      [
        {
          type: 'freedraw',
          id: crypto.randomUUID(),
          x,
          y,
          points,
          pressures,
          width: Math.max(0.01, span(points, 0)),
          height: Math.max(0.01, span(points, 1)),
          simulatePressure: false,
          strokeColor: style.currentItemStrokeColor,
          strokeWidth: style.currentItemStrokeWidth,
          opacity: style.currentItemOpacity,
          roughness: 0,
          customData: {
            tilt: finalSamples.map((p) => [p.tiltX, p.tiltY]),
            createdAt: Date.now(),
            nib: host.dataset.nib || 'pen',
            snapped: Boolean(snapped),
            magic: Boolean(active.magic),
          },
        },
      ],
      null,
    );
    restored[0].lastCommittedPoint = points[points.length - 1];
    // Preserve all deleted tombstones so Excalidraw Undo/Redo stays 100% consistent!
    api.updateScene({
      elements: [...api.getSceneElementsIncludingDeleted(), ...restored],
      captureUpdate: CaptureUpdateAction.IMMEDIATELY,
    });
    if (onStrokeEnd) onStrokeEnd(restored[0]);
    schedulePaint();
    e.stopImmediatePropagation();
    e.preventDefault();
  }

  on('pointerup', finish);
  on('pointercancel', finish);
  on('lostpointercapture', finish);
  on('blur', cancelActiveStroke, window);

  const resizeObserver = new ResizeObserver(() => schedulePaint());
  resizeObserver.observe(host);

  return () => {
    clearHoldTimer();
    resizeObserver.disconnect();
    listeners.abort();
    cancelAnimationFrame(frame);
    overlay.remove();
  };
}
