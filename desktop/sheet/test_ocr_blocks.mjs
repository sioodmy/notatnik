import assert from 'node:assert/strict';
import {
  clusterHandwritingStrokes,
  isLikelySketchCluster,
  isOcrCandidateStroke,
  planBlockPlacement,
} from './ocr_blocks.js';

let seq = 0;
function stroke(x, y, pts, opts = {}) {
  return {
    id: opts.id || `s${++seq}`,
    type: 'freedraw',
    x,
    y,
    points: pts,
    strokeWidth: opts.strokeWidth ?? 2,
    strokeColor: opts.strokeColor ?? '#262423',
    opacity: opts.opacity ?? 100,
    isDeleted: false,
    locked: false,
    customData: {
      createdAt: opts.ts ?? seq * 120,
      nib: opts.nib ?? 'pen',
      snapped: Boolean(opts.snapped),
      magic: opts.magic ?? true,
    },
  };
}

// 1. Regular pen strokes, highlighters, and standalone snapped lines are excluded from Magic Pencil OCR
const regularPen = stroke(50, 20, [[0, 0], [40, 20]], { magic: false });
const hl = stroke(50, 50, [[0, 0], [100, 0]], { nib: 'highlighter', opacity: 36, strokeWidth: 9 });
const line = stroke(50, 100, [[0, 0], [220, 0]], { snapped: true });
assert.equal(isOcrCandidateStroke(regularPen), false);
assert.equal(isOcrCandidateStroke(hl), false);
assert.equal(isOcrCandidateStroke(line), false);

// 2. Two distinct vertical lines (`R = 4 kΩ` on y=80 and `U = 12 V` on y=155) become 2 separate clusters!
// That lets Line 1 convert seamlessly WHILE the user is writing Line 2!
const line1 = [
  stroke(60, 80, [[0, 0], [0, 26], [14, 12], [14, 26]], { ts: 1000 }), // R
  stroke(92, 90, [[0, 0], [14, 0]], { ts: 1100 }), // = top
  stroke(92, 98, [[0, 0], [14, 0]], { ts: 1180 }), // = bottom
  stroke(120, 80, [[0, 0], [0, 14], [14, 14], [14, 26]], { ts: 1300 }), // 4
];
const line2 = [
  stroke(62, 155, [[0, 0], [0, 26], [16, 26], [16, 0]], { ts: 2800 }), // U
  stroke(94, 165, [[0, 0], [14, 0]], { ts: 2900 }),
  stroke(94, 173, [[0, 0], [14, 0]], { ts: 2980 }),
  stroke(122, 155, [[0, 0], [0, 26]], { ts: 3100 }), // 1
  stroke(136, 155, [[0, 0], [14, 0], [0, 26], [14, 26]], { ts: 3200 }), // 2
];
const clusters = clusterHandwritingStrokes([...line1, ...line2]);
assert.equal(clusters.length, 2, `expected 2 independent line clusters, got ${clusters.length}`);
assert.equal(clusters[0].strokes.length, 4);
assert.equal(clusters[1].strokes.length, 5);

// 3. Fraction (numerator + horizontal fraction bar + denominator) merges into ONE single math cluster!
const frac = [
  stroke(220, 260, [[0, 0], [0, 22]], { ts: 4000 }), // numerator '1'
  stroke(236, 260, [[0, 0], [12, 0], [0, 22], [12, 22]], { ts: 4100 }), // numerator '2'
  stroke(212, 292, [[0, 0], [46, 0]], { ts: 4200, snapped: true }), // snapped fraction bar!
  stroke(224, 304, [[0, 0], [0, 12], [12, 12], [12, 24]], { ts: 4300 }), // denominator '4'
];
const fracClusters = clusterHandwritingStrokes(
  frac.filter(isOcrCandidateStroke),
  frac.filter((s) => s.customData.snapped),
);
assert.equal(fracClusters.length, 1, 'fraction numerator, snapped bar, and denominator must merge into 1 cluster');
assert.equal(fracClusters[0].strokes.length, 4);

// 4. Tall integral symbol merges its lower & upper bounds and integrand into ONE cluster!
const integral = [
  stroke(80, 380, [[10, 0], [4, 30], [0, 62]], { ts: 5000 }), // tall ∫
  stroke(94, 430, [[0, 0], [10, 0], [10, 12], [0, 12]], { ts: 5100 }), // lower 0
  stroke(96, 376, [[0, 0], [10, 6], [0, 12]], { ts: 5200 }), // upper 3
  stroke(118, 400, [[0, 0], [14, 22]], { ts: 5300 }), // x
  stroke(136, 392, [[0, 0], [8, 0], [0, 10], [8, 10]], { ts: 5400 }), // ^2
];
const intClusters = clusterHandwritingStrokes(integral);
assert.equal(intClusters.length, 1, 'integral symbol + limits + integrand must merge into 1 cluster');

// 5. Sketch protection: single giant loop is flagged as sketch, normal handwriting is not
const bigLoop = clusterHandwritingStrokes([
  stroke(100, 500, [[0, 0], [220, 0], [220, 160], [0, 160], [0, 0]], { ts: 6000 }),
]);
assert.equal(isLikelySketchCluster(bigLoop[0]), true);
assert.equal(isLikelySketchCluster(clusters[0]), false);

// 6. Smart block placement: math column snapping!
const existingMath = {
  id: 'm1',
  type: 'image',
  x: 56,
  y: 80,
  width: 140,
  height: 48,
  isDeleted: false,
  customData: { formula: 'R = 4 kOhm' },
};
const mathPlan = planBlockPlacement(
  clusters[1], // written at x=62, y=155 (6px off from existingMath.x=56)
  [{ kind: 'math', formula: 'U = 12 V', computed: { isDefinition: true }, cardWidth: 130, cardHeight: 48 }],
  [existingMath],
);
assert.equal(mathPlan.action, 'create');
assert.equal(mathPlan.snappedColumn, true);
assert.equal(mathPlan.placements[0].x, 56, 'math block should snap left margin to math column above');

// 7. Smart block placement: inline text continuation appends to existing text block!
const existingText = {
  id: 't1',
  type: 'text',
  x: 60,
  y: 200,
  width: 120,
  height: 28,
  fontSize: 20,
  strokeColor: '#262423',
  text: 'Prawo Ohma',
  isDeleted: false,
};
const inlineCluster = {
  bounds: { left: 196, top: 202, right: 310, bottom: 226, width: 114, height: 24, cx: 253, cy: 214 },
  estimatedLineHeight: 24,
  dominantColor: '#262423',
};
const appendPlan = planBlockPlacement(inlineCluster, [{ kind: 'text', text: 'dla obwodu' }], [existingText]);
assert.equal(appendPlan.action, 'append_text');
assert.equal(appendPlan.mode, 'inline');
assert.equal(appendPlan.nextText, 'Prawo Ohma dla obwodu');

// 8. Smart block placement: writing inside a rectangle centers cleanly inside the box!
const box = { id: 'rect1', type: 'rectangle', x: 300, y: 300, width: 220, height: 120, isDeleted: false };
const insideCluster = {
  bounds: { left: 340, top: 340, right: 440, bottom: 370, width: 100, height: 30, cx: 390, cy: 355 },
  estimatedLineHeight: 26,
  dominantColor: '#285d8f',
};
const boxPlan = planBlockPlacement(insideCluster, [{ kind: 'text', text: 'Węzeł A' }], [box]);
assert.equal(boxPlan.action, 'create');
assert.equal(boxPlan.containerId, 'rect1');
assert(
  Math.abs(boxPlan.placements[0].x + boxPlan.placements[0].width / 2 - 410) < 2,
  'text inside box should center horizontally inside container',
);

// 9. Smart block placement: unit conversion suffix written next to math block updates that math block!
const suffixCluster = {
  bounds: { left: 218, top: 90, right: 278, bottom: 116, width: 60, height: 26, cx: 248, cy: 103 },
  estimatedLineHeight: 24,
  dominantColor: '#262423',
};
const suffixPlan = planBlockPlacement(
  suffixCluster,
  [{ kind: 'unit_suffix', suffix: 'in ohm', text: 'in ohm' }],
  [existingMath],
);
assert.equal(suffixPlan.action, 'update_math_suffix');
assert.equal(suffixPlan.targetId, 'm1');
assert.equal(suffixPlan.nextFormula, 'R = 4 kOhm in ohm');

// 10. Mixed label + math splits into side-by-side label + SymPy card!
const mixedPlan = planBlockPlacement(
  {
    bounds: { left: 60, top: 500, right: 320, bottom: 530, width: 260, height: 30, cx: 190, cy: 515 },
    estimatedLineHeight: 26,
    dominantColor: '#262423',
  },
  [
    { kind: 'text', text: 'Prąd:' },
    { kind: 'math', formula: '12V / 4kOhm', computed: { value: '3*milliampere' }, cardWidth: 190, cardHeight: 48 },
  ],
  [],
);
assert.equal(mixedPlan.action, 'create');
assert.equal(mixedPlan.placements.length, 2);
assert.equal(mixedPlan.placements[0].kind, 'text');
assert.equal(mixedPlan.placements[1].kind, 'math');
assert(mixedPlan.placements[1].x > mixedPlan.placements[0].x + mixedPlan.placements[0].width);

console.log('All ocr_blocks spatial clustering and smart block placement tests passed!');
