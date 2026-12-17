import assert from 'node:assert/strict';
import test from 'node:test';
import { Buffer } from 'buffer';
import { bounds, editableScene, erase, resizeByHandle, resizeElement, sceneForSave, sceneMime, type Element } from '../src/canvasScene';
import type { Media } from '../src/model';

test('desktop scenes remain editable across pages with the original objects and assets', () => {
  const serialized = {
    version: 1, paper: 'ruled',
    markers: [{ id: 'm', title: 'Zadanie', x: 24, y: 1123, color: '#b03a4a' }],
    elements: [
      { id: 'ink', type: 'freedraw', x: 80, y: 2200, angle: 0.1, points: [[0, 0], [20, 22]],
        pressures: [0.2, 0.8], customData: { nib: 'fountain' }, groupIds: ['g'] },
      { id: 'card', type: 'image', x: 20, y: 2500, fileId: 'math', width: 130, height: 50,
        customData: { formula: 'a^2', signature: '{"value":"9"}' } },
    ],
    files: { math: { id: 'math', dataURL: 'data:image/svg+xml;base64,PHN2Zy8+', mimeType: 'image/svg+xml', created: 0 } },
  };
  const media: Media = {
    id: 'sheet', kind: 'sheet', title: 'Kartka', files: [
      { mime: sceneMime, data: Buffer.from(JSON.stringify(serialized)).toString('base64') },
      { mime: 'image/jpeg', data: '/9j/', page: 0 },
      { mime: 'image/jpeg', data: '/9j/', page: 2 },
    ],
  };
  const scene = editableScene(media);
  assert.ok(scene);
  assert.deepEqual(sceneForSave(scene), serialized);
});

test('precision erasing splits sparse paths and preserves pressure and protected strokes', () => {
  const stroke: Element = {
    id: 'ink', type: 'freedraw', x: 0, y: 0, points: [[0, 0], [100, 0]],
    pressures: [0.1, 0.9], strokeWidth: 3, customData: { nib: 'fountain' },
  };
  const locked = { ...stroke, id: 'locked', locked: true };
  const [left, right, retained] = erase([stroke, locked], [[50, -12], [50, 12]], 6, true, () => 'split');
  assert.equal(left.id, 'ink');
  assert.equal(right.id, 'split');
  assert.equal(retained, locked);
  assert.ok(bounds(left).width < 50);
  assert.ok(right.x > 50);
  assert.equal(left.pressures?.[0], 0.1);
  assert.ok((right.pressures?.at(-1) ?? 0) > 0.85);
  assert.deepEqual(erase([stroke, locked], [[50, -12], [50, 12]], 6, false, () => 'unused'), [locked]);
});

test('edge handles resize one dimension and keep the opposite edge fixed', () => {
  const box = { x: 100, y: 100, width: 100, height: 60 };
  const resized = resizeByHandle(box, [100, 130], [-25, 4], 10);
  assert.deepEqual(resized, { x: 75, y: 100, width: 125, height: 60 });
  assert.deepEqual(resizeElement({ id: 'box', type: 'rectangle', ...box }, box, resized!), {
    id: 'box', type: 'rectangle', ...resized, strokeWidth: 2 * Math.sqrt(1.25), fontSize: 20 * Math.sqrt(1.25),
    points: undefined, customData: undefined, version: 2,
  });
});
