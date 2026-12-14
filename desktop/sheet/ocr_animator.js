import { getFreeDrawSvgPath } from '@excalidraw/excalidraw';

const easeOut = (t) => 1 - (1 - t) ** 3;

function handwritingPath(strokes) {
  const path = new Path2D();
  for (const stroke of strokes) {
    const data = getFreeDrawSvgPath(stroke);
    if (data) {
      path.addPath(new Path2D(data), new DOMMatrix().translate(stroke.x, stroke.y));
    }
  }
  return path;
}

function loadSvgImage(dataURL) {
  return new Promise((resolve) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => resolve(null);
    image.src = dataURL;
  });
}

export function createOcrAnimator(host, api) {
  const canvas = document.createElement('canvas');
  canvas.className = 'ocr-overlay';
  canvas.setAttribute('aria-hidden', 'true');
  Object.assign(canvas.style, {
    position: 'absolute',
    inset: 0,
    pointerEvents: 'none',
    zIndex: 4,
  });
  host.append(canvas);
  const ctx = canvas.getContext('2d');
  const scans = new Map();
  const morphs = new Map();
  const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
  const paperColor = getComputedStyle(host).backgroundColor;

  let raf = 0;
  let disposed = false;

  function clearCanvas() {
    const rect = host.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(rect.width * dpr));
    const h = Math.max(1, Math.round(rect.height * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      canvas.style.width = rect.width + 'px';
      canvas.style.height = rect.height + 'px';
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, rect.width, rect.height);
  }

  function ensureLoop() {
    if (!raf && !disposed && (scans.size || morphs.size)) {
      raf = requestAnimationFrame(tick);
    }
  }

  function drawScan({ bounds, ink, startedAt }, now) {
    const progress = motion.matches ? 0.5 : ((now - startedAt) % 1150) / 1150;
    const beam = Math.max(38, bounds.width * 0.62);
    const x = bounds.left - beam + progress * (bounds.width + beam);
    const gradient = ctx.createLinearGradient(x, bounds.top, x + beam, bounds.bottom);
    gradient.addColorStop(0, 'rgba(180, 70, 53, 0)');
    gradient.addColorStop(0.32, 'rgba(198, 122, 74, 0.72)');
    gradient.addColorStop(0.55, 'rgba(232, 182, 126, 0.88)');
    gradient.addColorStop(0.76, 'rgba(180, 70, 53, 0.62)');
    gradient.addColorStop(1, 'rgba(180, 70, 53, 0)');
    ctx.globalAlpha = motion.matches ? 0.62 : Math.min(1, (now - startedAt) / 140);
    ctx.fillStyle = gradient;
    ctx.fill(ink);
    ctx.globalAlpha = 1;
  }

  function drawMorph(entry, now) {
    const t = Math.min(1, (now - entry.startedAt) / 230);
    ctx.fillStyle = paperColor;
    ctx.globalAlpha = easeOut(t);
    ctx.fill(entry.ink);

    const reveal = easeOut(Math.max(0, (t - 0.12) / 0.88));
    ctx.globalAlpha = reveal;
    for (const target of entry.targets) {
      const y = target.y + (1 - reveal) * 4;
      if (target.kind === 'math' && target.image) {
        ctx.drawImage(target.image, target.x, y, target.width, target.height);
      } else if (target.kind === 'text') {
        ctx.fillStyle = target.strokeColor || '#262423';
        ctx.font = `${target.fontSize || 20}px Helvetica, -apple-system, BlinkMacSystemFont, system-ui, sans-serif`;
        ctx.textBaseline = 'top';
        const lineHeight = (target.fontSize || 20) * 1.25;
        String(target.text || '').split('\n').forEach((line, i) => {
          ctx.fillText(line, target.x, y + i * lineHeight);
        });
      }
    }
    ctx.globalAlpha = 1;

    if (t >= 1 && !entry.finished) {
      entry.finished = true;
      entry.onDone();
    }
  }

  function tick(now) {
    raf = 0;
    if (disposed) return;
    clearCanvas();
    const state = api.getAppState();
    const zoom = state.zoom?.value || 1;
    ctx.save();
    ctx.scale(zoom, zoom);
    ctx.translate(state.scrollX || 0, state.scrollY || 0);

    for (const scan of scans.values()) drawScan(scan, now);
    for (const morph of morphs.values()) {
      if (morph.targets) drawMorph(morph, now);
    }

    ctx.restore();
    ensureLoop();
  }

  function cancel(jobId) {
    scans.delete(jobId);
    morphs.delete(jobId);
    if (!scans.size && !morphs.size) clearCanvas();
  }

  function cancelAll() {
    scans.clear();
    morphs.clear();
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
    clearCanvas();
  }

  return {
    startScan(jobId, { bounds, strokes }) {
      scans.set(jobId, { bounds, ink: handwritingPath(strokes), startedAt: performance.now() });
      ensureLoop();
    },

    stopScan(jobId) {
      scans.delete(jobId);
      if (!scans.size && !morphs.size) clearCanvas();
    },

    async startMorph(jobId, { strokes, targets, onDone }) {
      if (motion.matches) {
        onDone();
        return;
      }

      const entry = { ink: handwritingPath(strokes), onDone, finished: false };
      morphs.set(jobId, entry);
      const decoded = await Promise.all(
        targets.map(async (target) =>
          target.kind === 'math' ? { ...target, image: await loadSvgImage(target.dataURL) } : target,
        ),
      );
      if (morphs.get(jobId) !== entry) return;
      entry.targets = decoded;
      entry.startedAt = performance.now();
      ensureLoop();
    },

    cancel,
    cancelAll,

    dispose() {
      disposed = true;
      cancelAll();
      canvas.remove();
    },
  };
}
