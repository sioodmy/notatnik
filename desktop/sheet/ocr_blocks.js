// Spatial-temporal handwriting block clustering, smart canvas placement, and high-contrast crop rasterization.

export const SHEET_WIDTH = 794;
const PAPER_MARGIN = 20;

export function elementBounds(el) {
  if (!el) return { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, cx: 0, cy: 0 };
  if (el.type === 'freedraw' && Array.isArray(el.points) && el.points.length) {
    let minX = Infinity,
      minY = Infinity,
      maxX = -Infinity,
      maxY = -Infinity;
    for (const pt of el.points) {
      const wx = el.x + pt[0];
      const wy = el.y + pt[1];
      if (wx < minX) minX = wx;
      if (wy < minY) minY = wy;
      if (wx > maxX) maxX = wx;
      if (wy > maxY) maxY = wy;
    }
    const pad = Math.max(1, (el.strokeWidth || 2) * 0.6);
    const left = minX - pad;
    const top = minY - pad;
    const right = maxX + pad;
    const bottom = maxY + pad;
    return {
      left,
      top,
      right,
      bottom,
      width: Math.max(0.5, right - left),
      height: Math.max(0.5, bottom - top),
      cx: (left + right) / 2,
      cy: (top + bottom) / 2,
    };
  }
  const w = Math.max(0.5, Math.abs(el.width || 0));
  const h = Math.max(0.5, Math.abs(el.height || 0));
  const left = el.x || 0;
  const top = el.y || 0;
  return {
    left,
    top,
    right: left + w,
    bottom: top + h,
    width: w,
    height: h,
    cx: left + w / 2,
    cy: top + h / 2,
  };
}

export function mergeBounds(list) {
  let left = Infinity,
    top = Infinity,
    right = -Infinity,
    bottom = -Infinity;
  for (const b of list) {
    if (b.left < left) left = b.left;
    if (b.top < top) top = b.top;
    if (b.right > right) right = b.right;
    if (b.bottom > bottom) bottom = b.bottom;
  }
  if (!Number.isFinite(left)) {
    return { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, cx: 0, cy: 0 };
  }
  return {
    left,
    top,
    right,
    bottom,
    width: right - left,
    height: bottom - top,
    cx: (left + right) / 2,
    cy: (top + bottom) / 2,
  };
}

export function isHighlighterStroke(el) {
  if (!el || el.type !== 'freedraw') return false;
  return el.customData?.nib === 'highlighter' || (el.opacity ?? 100) < 60 || (el.strokeWidth || 2) >= 8;
}

export function isSnappedStroke(el) {
  return Boolean(el?.customData?.snapped);
}

export function isMagicStroke(el) {
  return Boolean(el?.customData?.magic);
}

export function isOcrCandidateStroke(el) {
  if (!el || el.type !== 'freedraw' || el.isDeleted || el.locked) return false;
  if (!isMagicStroke(el)) return false;
  if (isHighlighterStroke(el)) return false;
  if (isSnappedStroke(el)) return false;
  return true;
}

function horizontalGap(a, b) {
  if (a.right < b.left) return b.left - a.right;
  if (b.right < a.left) return a.left - b.right;
  return 0;
}

function verticalGap(a, b) {
  if (a.bottom < b.top) return b.top - a.bottom;
  if (b.bottom < a.top) return a.top - b.bottom;
  return 0;
}

function verticalOverlap(a, b) {
  return Math.max(0, Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top));
}

function horizontalOverlap(a, b) {
  return Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left));
}

function median(values, fallback = 28) {
  if (!values.length) return fallback;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function isHorizontalBar(b) {
  return b.width >= 16 && b.height <= Math.max(12, b.width * 0.28);
}

export function dominantStrokeColor(strokes) {
  const counts = new Map();
  for (const s of strokes) {
    const c = (s.strokeColor || '#262423').toLowerCase();
    const weight = Math.max(1, s.points?.length || 1);
    counts.set(c, (counts.get(c) || 0) + weight);
  }
  let best = '#262423',
    bestW = -1;
  for (const [c, w] of counts) {
    if (w > bestW) {
      bestW = w;
      best = c;
    }
  }
  return best;
}

export function estimateClusterLineHeight(strokeBoundsList) {
  if (!strokeBoundsList.length) return 28;
  // Filter out tiny dots/dashes and huge tall symbols
  const charHeights = strokeBoundsList
    .map((b) => b.height)
    .filter((h) => h >= 10 && h <= 85);
  if (!charHeights.length) {
    return Math.max(18, Math.min(64, median(strokeBoundsList.map((b) => b.height), 28)));
  }
  // Use ~70th percentile so lowercase + ascenders reflect true line height
  const sorted = [...charHeights].sort((a, b) => a - b);
  const p70 = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.7))];
  return Math.max(16, Math.min(68, p70));
}

export function fontSizeForHandwriting(lineHeight) {
  if (lineHeight <= 21) return 16;
  if (lineHeight <= 35) return 20;
  if (lineHeight <= 50) return 26;
  return 34;
}

export function isLikelySketchCluster(cluster) {
  const { strokes, bounds } = cluster;
  if (!strokes.length) return true;
  // Single stray tap / speck
  if (strokes.length === 1 && Math.hypot(bounds.width, bounds.height) < 9) return true;
  // Single long straight divider or underline (not a fraction bar since fraction bars merge with num/den)
  if (strokes.length === 1) {
    const ratio = Math.max(bounds.width, bounds.height) / Math.max(1, Math.min(bounds.width, bounds.height));
    if (Math.max(bounds.width, bounds.height) > 135 && ratio > 11) return true;
  }
  // Very large bounding box made of just 1-2 giant strokes (circle, box, diagram loop)
  if (strokes.length <= 2 && bounds.width > 175 && bounds.height > 115) return true;
  return false;
}

/**
 * Group candidate handwriting strokes into logical blocks (single lines, fractions, integrals, matrices)
 * while keeping distinct vertically separated lines independent so earlier lines convert seamlessly
 * even while the user keeps writing on the next line!
 */
export function clusterHandwritingStrokes(strokes, auxiliaryBars = []) {
  if (!strokes.length) return [];

  const items = strokes.map((el) => ({
    el,
    b: elementBounds(el),
    ts: Number(el.customData?.createdAt || el.updated || 0),
    isAux: false,
  }));

  const charH = estimateClusterLineHeight(items.map((x) => x.b));

  // Include auxiliary snapped bars ONLY if they act as a fraction/vinculum bar bridging strokes above & below
  for (const barEl of auxiliaryBars) {
    if (!barEl || barEl.isDeleted || barEl.locked || isHighlighterStroke(barEl)) continue;
    const bb = elementBounds(barEl);
    if (!isHorizontalBar(bb)) continue;
    let hasAbove = false,
      hasBelow = false;
    for (const it of items) {
      if (horizontalOverlap({ left: bb.left - 8, right: bb.right + 8 }, it.b) <= 0) continue;
      if (it.b.bottom <= bb.bottom + 6 && bb.top - it.b.bottom <= Math.max(26, 1.15 * charH)) hasAbove = true;
      if (it.b.top >= bb.top - 6 && it.b.top - bb.bottom <= Math.max(26, 1.15 * charH)) hasBelow = true;
    }
    if (hasAbove && hasBelow) {
      items.push({
        el: barEl,
        b: bb,
        ts: Number(barEl.customData?.createdAt || barEl.updated || 0),
        isAux: true,
      });
    }
  }

  const n = items.length;
  const parent = Array.from({ length: n }, (_, i) => i);
  const find = (i) => {
    while (parent[i] !== i) {
      parent[i] = parent[parent[i]];
      i = parent[i];
    }
    return i;
  };
  const union = (a, b) => {
    const ra = find(a),
      rb = find(b);
    if (ra !== rb) parent[ra] = rb;
  };

  // Pre-detect fraction bars among normal strokes too
  const fractionBarIndices = new Set();
  for (let i = 0; i < n; i++) {
    const bi = items[i].b;
    if (!isHorizontalBar(bi)) continue;
    let above = [],
      below = [];
    for (let j = 0; j < n; j++) {
      if (i === j) continue;
      const bj = items[j].b;
      const hOv = horizontalOverlap({ left: bi.left - 10, right: bi.right + 10 }, bj);
      if (hOv <= 0) continue;
      if (bj.cy < bi.cy && bi.top - bj.bottom <= Math.max(28, 1.2 * charH) && bj.height < bi.width * 2.2) {
        above.push(j);
      } else if (bj.cy > bi.cy && bj.top - bi.bottom <= Math.max(28, 1.2 * charH) && bj.height < bi.width * 2.2) {
        below.push(j);
      }
    }
    if (above.length && below.length) {
      fractionBarIndices.add(i);
      for (const j of above) union(i, j);
      for (const j of below) union(i, j);
    }
  }

  // Pairwise spatial-temporal merge rules
  for (let i = 0; i < n; i++) {
    const ai = items[i];
    for (let j = i + 1; j < n; j++) {
      const aj = items[j];
      if (find(i) === find(j)) continue;
      const a = ai.b,
        b = aj.b;
      const hGap = horizontalGap(a, b);
      const vGap = verticalGap(a, b);
      const vOv = verticalOverlap(a, b);
      const hOv = horizontalOverlap(a, b);
      const dt = ai.ts && aj.ts ? Math.abs(ai.ts - aj.ts) : Infinity;

      // 1. Direct overlap or touching strokes (crossbars of t/f/+, multi-stroke letters)
      if (hGap <= 4 && vGap <= 4) {
        union(i, j);
        continue;
      }

      // 2. Same-line horizontal proximity (characters & words on one line)
      const maxH = Math.max(a.height, b.height, charH);
      const minH = Math.min(a.height, b.height);
      const sameRow =
        vOv >= Math.min(minH * 0.25, 6) ||
        Math.abs(a.cy - b.cy) <= Math.max(15, maxH * 0.62);
      const maxWordGap = Math.max(32, (dt < 1400 ? 1.75 : 1.45) * charH);
      if (sameRow && hGap <= maxWordGap) {
        union(i, j);
        continue;
      }

      // 3. Diacritics, dots (i, j, ą, ć, ó, ż), equals (=), exponents (x²), subscripts (R₁)
      const smallA = a.height <= charH * 0.72 || a.width <= charH * 1.15;
      const smallB = b.height <= charH * 0.72 || b.width <= charH * 1.15;
      if ((smallA || smallB) && (hOv > 0 || hGap <= 13) && vGap <= Math.max(18, charH * 0.74)) {
        union(i, j);
        continue;
      }

      // 4. Tall mathematical symbol / delimiter bridging (∫ bounds, ∑ limits, √, matrices, { systems)
      const tallThreshold = Math.max(42, charH * 1.65);
      if (a.height >= tallThreshold && b.top >= a.top - 14 && b.bottom <= a.bottom + 14 && hGap <= Math.max(38, charH * 1.6)) {
        union(i, j);
        continue;
      }
      if (b.height >= tallThreshold && a.top >= b.top - 14 && a.bottom <= b.bottom + 14 && hGap <= Math.max(38, charH * 1.6)) {
        union(i, j);
        continue;
      }
    }
  }

  // Build initial clusters
  const groups = new Map();
  for (let i = 0; i < n; i++) {
    const r = find(i);
    if (!groups.has(r)) groups.set(r, []);
    groups.get(r).push(items[i]);
  }

  // Second pass: merge horizontally adjacent sub-clusters on the SAME horizontal row
  // (e.g. `12V / 4kΩ` fraction on the left + `= ?` on the right, or a tall `∫` cluster + `x² dx` to its right!)
  let clusterList = [...groups.values()].map((members) => ({
    members,
    bounds: mergeBounds(members.map((m) => m.b)),
  }));

  let mergedAny = true;
  while (mergedAny) {
    mergedAny = false;
    for (let i = 0; i < clusterList.length; i++) {
      for (let j = i + 1; j < clusterList.length; j++) {
        const a = clusterList[i].bounds;
        const b = clusterList[j].bounds;
        const hGap = horizontalGap(a, b);
        const vOv = verticalOverlap(a, b);
        const minH = Math.min(a.height, b.height);
        const alignedRow = vOv >= minH * 0.35 || Math.abs(a.cy - b.cy) <= Math.max(16, charH * 0.65);
        if (alignedRow && hGap <= Math.max(42, charH * 1.65)) {
          clusterList[i] = {
            members: [...clusterList[i].members, ...clusterList[j].members],
            bounds: mergeBounds([a, b]),
          };
          clusterList.splice(j, 1);
          mergedAny = true;
          break;
        }
      }
      if (mergedAny) break;
    }
  }

  // Finalize cluster descriptors sorted top-to-bottom, left-to-right
  const result = clusterList
    .map(({ members, bounds }) => {
      const sortedMembers = [...members].sort((a, b) => a.ts - b.ts || a.b.left - b.b.left);
      const strokeEls = sortedMembers.map((m) => m.el);
      const strokeIds = strokeEls.map((el) => el.id).sort();
      const firstTs = sortedMembers.reduce((m, x) => (x.ts ? Math.min(m, x.ts) : m), Infinity);
      const lastTs = sortedMembers.reduce((m, x) => Math.max(m, x.ts), 0);
      return {
        key: strokeIds.join(','),
        strokeIds,
        strokes: strokeEls,
        bounds,
        estimatedLineHeight: estimateClusterLineHeight(sortedMembers.map((m) => m.b)),
        dominantColor: dominantStrokeColor(strokeEls),
        firstStrokeAt: Number.isFinite(firstTs) ? firstTs : 0,
        lastStrokeAt: lastTs,
      };
    })
    .sort((a, b) => a.bounds.top - b.bounds.top || a.bounds.left - b.bounds.left);

  return result;
}

/**
 * Check if a point/stroke is close enough to an existing cluster to mean the user is still editing it.
 */
export function pointNearBounds(x, y, bounds, pad = 28) {
  return (
    x >= bounds.left - pad &&
    x <= bounds.right + pad &&
    y >= bounds.top - pad &&
    y <= bounds.bottom + pad
  );
}

export function boundsNearBounds(a, b, padX = 36, padY = 22) {
  return (
    a.right + padX >= b.left &&
    a.left - padX <= b.right &&
    a.bottom + padY >= b.top &&
    a.top - padY <= b.bottom
  );
}

function findEnclosingContainer(bounds, existingElements) {
  const containers = existingElements.filter(
    (el) =>
      !el.isDeleted &&
      (el.type === 'rectangle' || el.type === 'ellipse' || el.type === 'diamond') &&
      el.width >= 48 &&
      el.height >= 32,
  );
  let best = null;
  let bestArea = Infinity;
  const clusterArea = Math.max(1, bounds.width * bounds.height);
  for (const el of containers) {
    const cb = elementBounds(el);
    const ix = horizontalOverlap(bounds, cb);
    const iy = verticalOverlap(bounds, cb);
    const inter = ix * iy;
    if (inter / clusterArea >= 0.72) {
      const area = cb.width * cb.height;
      if (area < bestArea) {
        bestArea = area;
        best = { element: el, bounds: cb };
      }
    }
  }
  return best;
}

function estimateTextDimensions(text, fontSize, maxWidth = 680) {
  const lines = String(text || '').split('\n');
  const charW = fontSize * 0.56;
  const lineH = fontSize * 1.32;
  let longest = 0;
  let totalLines = 0;
  for (const ln of lines) {
    const w = Math.max(1, ln.length) * charW;
    if (w > maxWidth) {
      longest = Math.max(longest, maxWidth);
      totalLines += Math.ceil(w / maxWidth);
    } else {
      longest = Math.max(longest, w);
      totalLines += 1;
    }
  }
  return {
    width: Math.max(24, Math.min(maxWidth, Math.ceil(longest + 8))),
    height: Math.max(lineH, Math.ceil(totalLines * lineH)),
  };
}

function colorsCompatible(c1, c2) {
  return (c1 || '#262423').toLowerCase() === (c2 || '#262423').toLowerCase();
}

function resolveVerticalCollisions(placedBox, obstacles) {
  let { x, y, width, height } = placedBox;
  for (let pass = 0; pass < 6; pass++) {
    let moved = false;
    for (const obs of obstacles) {
      const cur = { left: x, top: y, right: x + width, bottom: y + height };
      const hOv = horizontalOverlap(cur, obs);
      const vOv = verticalOverlap(cur, obs);
      if (hOv > 6 && vOv > 6) {
        // Nudge downward just below the colliding obstacle
        y = obs.bottom + 10;
        moved = true;
      }
    }
    if (!moved) break;
  }
  return { x, y, width, height };
}

/**
 * Understand existing blocks on the canvas and compute the smartest, cleanest placement plan
 * for recognized OCR items (`math`, `text`, `mixed`, or `unit_suffix`).
 */
export function planBlockPlacement(cluster, ocrItems, existingElements, sheetWidth = SHEET_WIDTH) {
  const active = (existingElements || []).filter((el) => !el.isDeleted);
  const cb = cluster.bounds;
  const color = cluster.dominantColor || '#262423';
  const baseFontSize = fontSizeForHandwriting(cluster.estimatedLineHeight || 28);

  if (!ocrItems || !ocrItems.length) {
    return { action: 'none', placements: [] };
  }

  const container = findEnclosingContainer(cb, active);

  // 1. Standalone unit conversion suffix (`in mA`, `-> m/s`) written right beside an existing math block!
  if (ocrItems.length === 1 && ocrItems[0].kind === 'unit_suffix') {
    const suffix = ocrItems[0].suffix;
    const mathBlocks = active.filter((el) => typeof el.customData?.formula === 'string');
    let neighbor = null;
    let bestGap = Infinity;
    for (const el of mathBlocks) {
      const mb = elementBounds(el);
      const vOv = verticalOverlap(cb, mb);
      const hDist = cb.left - mb.right;
      if (
        vOv >= Math.min(cb.height, mb.height) * 0.3 &&
        hDist >= -14 &&
        hDist <= 72 &&
        hDist < bestGap &&
        !/\s+(?:in|w|->|→)\s+/i.test(el.customData.formula)
      ) {
        bestGap = hDist;
        neighbor = el;
      }
    }
    if (neighbor) {
      return {
        action: 'update_math_suffix',
        targetId: neighbor.id,
        nextFormula: `${neighbor.customData.formula.trim()} ${suffix}`,
      };
    }
    // Fall back to regular text if not placed next to a math block
    ocrItems = [{ kind: 'text', text: ocrItems[0].text || suffix }];
  }

  // 2. Continuation of an existing plain text block (inline right OR next-line paragraph continuation!)
  if (ocrItems.length === 1 && ocrItems[0].kind === 'text' && !container) {
    const newText = ocrItems[0].text.trim();
    const textBlocks = active.filter((el) => el.type === 'text' && !el.customData?.formula && !el.containerId);

    // 2a. Inline right continuation on the same row
    let inlineTarget = null;
    let bestInlineGap = Infinity;
    for (const el of textBlocks) {
      const tb = elementBounds(el);
      const lineH = (el.fontSize || 20) * 1.35;
      const lastLineTop = tb.bottom - lineH;
      const lastLineBox = { left: tb.left, top: Math.max(tb.top, lastLineTop), right: tb.right, bottom: tb.bottom, height: lineH };
      const vOv = verticalOverlap(cb, lastLineBox);
      const hDist = cb.left - tb.right;
      const sizeRatio = Math.max(baseFontSize, el.fontSize || 20) / Math.max(1, Math.min(baseFontSize, el.fontSize || 20));
      if (
        !newText.includes('\n') &&
        vOv >= Math.min(cb.height, lineH) * 0.35 &&
        hDist >= -14 &&
        hDist <= 64 &&
        sizeRatio <= 1.45 &&
        colorsCompatible(el.strokeColor, color) &&
        hDist < bestInlineGap
      ) {
        bestInlineGap = hDist;
        inlineTarget = el;
      }
    }
    if (inlineTarget) {
      const sep = /^[,.;:!?)]/.test(newText) ? '' : ' ';
      return {
        action: 'append_text',
        mode: 'inline',
        targetId: inlineTarget.id,
        nextText: `${inlineTarget.text}${sep}${newText}`,
        targetElement: inlineTarget,
      };
    }

    // 2b. Paragraph continuation directly below an existing text block
    let paraTarget = null;
    let bestParaGap = Infinity;
    for (const el of textBlocks) {
      const tb = elementBounds(el);
      const lineH = (el.fontSize || 20) * 1.35;
      const vDist = cb.top - tb.bottom;
      const leftDiff = Math.abs(cb.left - tb.left);
      const sizeRatio = Math.max(baseFontSize, el.fontSize || 20) / Math.max(1, Math.min(baseFontSize, el.fontSize || 20));
      if (
        (el.fontSize || 20) <= 24 &&
        vDist >= -4 &&
        vDist <= Math.max(26, lineH * 1.05) &&
        leftDiff <= 36 &&
        sizeRatio <= 1.35 &&
        colorsCompatible(el.strokeColor, color) &&
        vDist < bestParaGap
      ) {
        bestParaGap = vDist;
        paraTarget = el;
      }
    }
    if (paraTarget) {
      return {
        action: 'append_text',
        mode: 'newline',
        targetId: paraTarget.id,
        nextText: `${paraTarget.text}\n${newText}`,
        targetElement: paraTarget,
      };
    }
  }

  // 3. Column alignment snapping (snap new math block to math column above, or text block to text column above!)
  const firstKind = ocrItems[0].kind;
  let anchorX = cb.left;
  let snappedColumn = false;

  if (!container) {
    const peers = active.filter((el) =>
      firstKind === 'math'
        ? typeof el.customData?.formula === 'string'
        : el.type === 'text' && !el.customData?.formula,
    );
    let closestAbove = null;
    let bestV = Infinity;
    const maxV = firstKind === 'math' ? 128 : 96;
    const maxX = firstKind === 'math' ? 54 : 42;
    for (const el of peers) {
      const pb = elementBounds(el);
      const vDist = cb.top - pb.bottom;
      if (vDist >= -6 && vDist <= maxV && Math.abs(cb.left - pb.left) <= maxX && vDist < bestV) {
        bestV = vDist;
        closestAbove = pb;
      }
    }
    if (closestAbove) {
      anchorX = closestAbove.left;
      snappedColumn = true;
    }
  }

  const obstacles = active
    .filter(
      (el) =>
        el.type === 'image' ||
        el.type === 'text' ||
        typeof el.customData?.formula === 'string',
    )
    .map(elementBounds);

  // 4. Build concrete placements
  const placements = [];

  // Special case: inline mixed row (`Label:` + `Math`)
  if (ocrItems.length === 2 && ocrItems[0].kind === 'text' && ocrItems[1].kind === 'math' && !ocrItems[0].text.includes('\n')) {
    const labelText = ocrItems[0].text.trim();
    const labelDim = estimateTextDimensions(labelText, baseFontSize, sheetWidth - PAPER_MARGIN * 2);
    const mathW = ocrItems[1].cardWidth || 240;
    const mathH = ocrItems[1].cardHeight || 48;
    const labelX = Math.max(PAPER_MARGIN, Math.min(sheetWidth - labelDim.width - PAPER_MARGIN, anchorX));
    const rowMidY = cb.cy;
    const labelY = Math.max(PAPER_MARGIN, rowMidY - labelDim.height / 2);

    const sideBySide = labelX + labelDim.width + 14 + mathW <= sheetWidth - PAPER_MARGIN;
    let mathX = sideBySide ? labelX + labelDim.width + 14 : labelX;
    let mathY = sideBySide ? Math.max(PAPER_MARGIN, rowMidY - mathH / 2) : labelY + labelDim.height + 10;
    mathX = Math.max(PAPER_MARGIN, Math.min(sheetWidth - mathW - PAPER_MARGIN, mathX));
    const resolvedMath = resolveVerticalCollisions({ x: mathX, y: mathY, width: mathW, height: mathH }, obstacles);

    placements.push({
      kind: 'text',
      text: labelText,
      x: labelX,
      y: labelY,
      width: labelDim.width,
      height: labelDim.height,
      fontSize: baseFontSize,
      strokeColor: color,
    });
    placements.push({
      kind: 'math',
      formula: ocrItems[1].formula,
      computed: ocrItems[1].computed,
      x: resolvedMath.x,
      y: resolvedMath.y,
      width: mathW,
      height: mathH,
    });
    return { action: 'create', placements, snappedColumn, containerId: container?.element.id || null };
  }

  // General case: 1 or more stacked items (math cells, text blocks, or mixed stacked lines)
  let cursorY = cb.top;
  const maxContentW = container ? Math.max(80, container.bounds.width - 24) : sheetWidth - PAPER_MARGIN * 2;

  for (let i = 0; i < ocrItems.length; i++) {
    const item = ocrItems[i];
    if (item.kind === 'math') {
      const w = item.cardWidth || 240;
      const h = item.cardHeight || 48;
      let x = container
        ? container.bounds.cx - w / 2
        : anchorX;
      let y = container && ocrItems.length === 1
        ? container.bounds.cy - h / 2
        : cursorY;
      x = Math.max(PAPER_MARGIN, Math.min(sheetWidth - w - PAPER_MARGIN, x));
      y = Math.max(PAPER_MARGIN, y);
      if (!container) {
        const res = resolveVerticalCollisions({ x, y, width: w, height: h }, obstacles);
        x = res.x;
        y = res.y;
      }
      placements.push({
        kind: 'math',
        formula: item.formula,
        computed: item.computed,
        x,
        y,
        width: w,
        height: h,
      });
      obstacles.push({ left: x, top: y, right: x + w, bottom: y + h });
      cursorY = y + h + 12;
    } else if (item.kind === 'text') {
      const txt = (item.text || '').trim();
      if (!txt) continue;
      const dim = estimateTextDimensions(txt, baseFontSize, maxContentW);
      let x = container ? container.bounds.cx - dim.width / 2 : anchorX;
      let y = container && ocrItems.length === 1 ? container.bounds.cy - dim.height / 2 : cursorY;
      x = Math.max(PAPER_MARGIN, Math.min(sheetWidth - dim.width - PAPER_MARGIN, x));
      y = Math.max(PAPER_MARGIN, y);
      placements.push({
        kind: 'text',
        text: txt,
        x,
        y,
        width: dim.width,
        height: dim.height,
        fontSize: baseFontSize,
        strokeColor: color,
      });
      obstacles.push({ left: x, top: y, right: x + dim.width, bottom: y + dim.height });
      cursorY = y + dim.height + 10;
    }
  }

  return {
    action: placements.length ? 'create' : 'none',
    placements,
    snappedColumn,
    containerId: container?.element.id || null,
  };
}

/**
 * Render a cluster of Excalidraw freedraw strokes onto a tight, high-contrast white PNG
 * sized right in GLM-OCR's optimal resolution & speed sweet spot (~400-750ms on M1 CPU).
 */
export function rasterizeCluster(cluster, getFreeDrawSvgPathFn) {
  const { strokes, bounds, estimatedLineHeight } = cluster;
  const srcW = Math.max(12, bounds.width);
  const srcH = Math.max(12, bounds.height);

  // Target ~76px per handwriting line for crisp symbol/diacritic/Omega recognition while keeping vision tokens fast!
  const lineTarget = 76;
  const idealScale = lineTarget / Math.max(18, estimatedLineHeight || 28);
  const maxW = srcW > 4 * srcH ? 768 : 512,
    maxH = 384;
  const pad = 22;
  const scale = Math.min(2.6, idealScale, (maxW - pad * 2) / srcW, (maxH - pad * 2) / srcH);

  const canvasW = Math.max(96, Math.min(maxW, Math.ceil(srcW * scale + pad * 2)));
  const canvasH = Math.max(60, Math.min(maxH, Math.ceil(srcH * scale + pad * 2)));

  const canvas = document.createElement('canvas');
  canvas.width = canvasW;
  canvas.height = canvasH;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, canvasW, canvasH);

  const offsetX = (canvasW - srcW * scale) / 2 - bounds.left * scale;
  const offsetY = (canvasH - srcH * scale) / 2 - bounds.top * scale;

  ctx.save();
  ctx.translate(offsetX, offsetY);
  ctx.scale(scale, scale);

  for (const el of strokes) {
    if (!el.points?.length) continue;
    // Slightly boost ultra-thin strokes so CogViT sees crisp dark ink on pure white
    const boostStroke = {
      ...el,
      strokeWidth: Math.max(2.1, el.strokeWidth || 2),
    };
    const pathData = getFreeDrawSvgPathFn ? getFreeDrawSvgPathFn(boostStroke) : '';
    ctx.save();
    ctx.translate(el.x, el.y);
    if (pathData) {
      ctx.fillStyle = '#141312';
      ctx.fill(new Path2D(pathData));
    } else {
      ctx.strokeStyle = '#141312';
      ctx.lineWidth = Math.max(2.2, el.strokeWidth || 2);
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.beginPath();
      ctx.moveTo(el.points[0][0], el.points[0][1]);
      for (let i = 1; i < el.points.length; i++) {
        ctx.lineTo(el.points[i][0], el.points[i][1]);
      }
      ctx.stroke();
    }
    ctx.restore();
  }
  ctx.restore();

  const dataUrl = canvas.toDataURL('image/png');
  canvas.width = canvas.height = 0;
  return {
    base64: dataUrl.split(',')[1] || '',
    width: canvasW,
    height: canvasH,
  };
}
