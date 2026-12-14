import assert from 'node:assert/strict';
import {
  ancestorIds,
  buildMarkerTree,
  createMarker,
  deleteMarker,
  findActiveMarkerId,
  flattenVisibleTree,
  indentMarker,
  moveMarkerRelative,
  normalizeMarkers,
  outdentMarker,
} from './markers.js';

// 1. Nested tree building, breadcrumbs, and completion stats
let list = [];
({ markers: list } = createMarker(list, { id: 'ch1', title: 'Dział 1: Elektrostatyka', y: 40 }));
({ markers: list } = createMarker(list, { id: 't1', title: 'Prawo Gaussa', parentId: 'ch1', y: 200 }));
({ markers: list } = createMarker(list, { id: 'z1', title: 'Zadanie 1', parentId: 't1', y: 350 }));
({ markers: list } = createMarker(list, { id: 'z2', title: 'Zadanie 2', parentId: 't1', y: 900 }));
list = list.map((m) => (m.id === 'z1' ? { ...m, done: true } : m));

const tree = buildMarkerTree(list);
assert.equal(tree.roots.length, 1);
assert.equal(tree.byId.get('z2').depth, 2);
assert.equal(tree.byId.get('z2').breadcrumb, 'Dział 1: Elektrostatyka › Prawo Gaussa › Zadanie 2');
assert.deepEqual(tree.byId.get('t1').stats, { total: 2, done: 1 });
assert.deepEqual(tree.byId.get('ch1').stats, { total: 3, done: 1 });

// 2. Collapse & Polish diacritic-insensitive filter auto-expanding ancestors
const collapsed = new Set(['ch1']);
assert.equal(flattenVisibleTree(tree, collapsed, '').length, 1);
const filtered = flattenVisibleTree(tree, collapsed, 'dzial zadanie 2');
assert.deepEqual(
  filtered.map((n) => n.id),
  ['ch1', 't1', 'z2'],
);
assert.deepEqual([...ancestorIds(list, 'z2')], ['t1', 'ch1']);

// 3. Indent & outdent
({ markers: list } = createMarker(list, { id: 'ch2', title: 'Dział 2', y: 1500 }));
list = indentMarker(list, 'ch2');
assert.equal(list.find((m) => m.id === 'ch2').parentId, 'ch1');
list = outdentMarker(list, 'ch2');
assert.equal(list.find((m) => m.id === 'ch2').parentId, null);

// 4. Drag reparenting & cycle guard
list = moveMarkerRelative(list, 'ch1', 'z1', 'inside'); // cyclic move must be ignored!
assert.equal(list.find((m) => m.id === 'ch1').parentId, null);
list = moveMarkerRelative(list, 'z2', 'ch2', 'inside');
assert.equal(list.find((m) => m.id === 'z2').parentId, 'ch2');

// 5. Delete promoting children
list = deleteMarker(list, 't1', true);
assert.equal(list.find((m) => m.id === 'z1').parentId, 'ch1');

// 6. Active scroll tracking & cycle normalization
assert.equal(findActiveMarkerId(list, -300), 'z1');
assert.equal(findActiveMarkerId(list, -1480), 'ch2');

const cyclic = normalizeMarkers([
  { id: 'a', title: 'A', parentId: 'b', y: 10 },
  { id: 'b', title: 'B', parentId: 'a', y: 20 },
]);
assert.equal(buildMarkerTree(cyclic).orderedFlat.length, 2);

console.log('markers.js tests passed');
