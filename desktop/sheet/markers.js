// Nested canvas markers (table of contents) tree & search helpers.

export const MARKER_COLORS = [
  ['#b44635', 'Terakota'],
  ['#285d8f', 'Kobalt'],
  ['#356e4d', 'Las'],
  ['#754c91', 'Śliwka'],
  ['#c48a28', 'Bursztyn'],
  ['#6c655f', 'Grafit'],
];

export function foldText(input) {
  return String(input || '')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/ł/g, 'l');
}

export function normalizeMarkers(raw) {
  if (!Array.isArray(raw)) return [];
  const seen = new Set();
  const out = [];
  for (let i = 0; i < raw.length; i++) {
    const m = raw[i];
    if (!m || typeof m !== 'object') continue;
    const id = typeof m.id === 'string' && m.id.trim() ? m.id.trim() : null;
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const title = typeof m.title === 'string' ? m.title.slice(0, 200) : '';
    const parentId =
      typeof m.parentId === 'string' && m.parentId.trim() && m.parentId.trim() !== id
        ? m.parentId.trim()
        : null;
    const order = Number.isFinite(Number(m.order)) ? Number(m.order) : i;
    const y = Number.isFinite(Number(m.y)) ? Math.max(0, Number(m.y)) : 0;
    const x = Number.isFinite(Number(m.x)) ? Number(m.x) : 24;
    const color = typeof m.color === 'string' && /^#[0-9a-fA-F]{6}$/.test(m.color) ? m.color : null;
    const done = Boolean(m.done);
    out.push({ id, title: title || 'Bez nazwy', parentId, order, y, x, color, done });
  }
  // Break dangling parent references or cycles safely.
  const byId = new Map(out.map((m) => [m.id, m]));
  for (const m of out) {
    if (m.parentId && !byId.has(m.parentId)) {
      m.parentId = null;
      continue;
    }
    const visited = new Set([m.id]);
    let cur = m.parentId;
    while (cur) {
      if (visited.has(cur)) {
        m.parentId = null;
        break;
      }
      visited.add(cur);
      cur = byId.get(cur)?.parentId || null;
    }
  }
  return out;
}

export function buildMarkerTree(markers) {
  const list = normalizeMarkers(markers);
  const childrenMap = new Map([[null, []]]);
  for (const m of list) {
    if (!childrenMap.has(m.id)) childrenMap.set(m.id, []);
  }
  for (const m of list) {
    const pid = m.parentId && childrenMap.has(m.parentId) ? m.parentId : null;
    childrenMap.get(pid).push(m);
  }
  for (const arr of childrenMap.values()) {
    arr.sort((a, b) => a.order - b.order || a.y - b.y || a.id.localeCompare(b.id));
  }

  const byId = new Map();
  const orderedFlat = [];

  function visit(marker, depth, ancestors, inheritedColor) {
    const breadcrumbParts = [...ancestors, marker.title];
    const effectiveColor = marker.color || inheritedColor || MARKER_COLORS[0][0];
    const node = {
      ...marker,
      depth,
      breadcrumb: breadcrumbParts.join(' › '),
      effectiveColor,
      children: [],
      stats: { total: 0, done: 0 },
    };
    byId.set(node.id, node);
    orderedFlat.push(node);

    const kids = childrenMap.get(marker.id) || [];
    for (const child of kids) {
      const childNode = visit(child, depth + 1, breadcrumbParts, effectiveColor);
      node.children.push(childNode);
      node.stats.total += 1 + childNode.stats.total;
      node.stats.done += (childNode.done ? 1 : 0) + childNode.stats.done;
    }
    return node;
  }

  const roots = (childrenMap.get(null) || []).map((m) => visit(m, 0, [], null));
  return { roots, byId, orderedFlat };
}

export function matchesMarkerQuery(node, rawQuery) {
  const q = foldText(rawQuery).trim();
  if (!q) return true;
  const hayTitle = foldText(node.title);
  const hayCrumb = foldText(node.breadcrumb);
  if (hayTitle.includes(q) || hayCrumb.includes(q)) return true;
  const tokens = q.split(/\s+/).filter(Boolean);
  if (tokens.length > 1 && tokens.every((t) => hayCrumb.includes(t))) return true;
  // Subsequence fuzzy match on title
  let qi = 0;
  for (let i = 0; i < hayTitle.length && qi < q.length; i++) {
    if (hayTitle[i] === q[qi]) qi++;
  }
  return qi === q.length;
}

export function flattenVisibleTree(tree, collapsedIds, query = '') {
  const trimmed = (query || '').trim();
  const rows = [];
  if (!trimmed) {
    function walk(nodes) {
      for (const n of nodes) {
        rows.push(n);
        if (n.children.length && !collapsedIds.has(n.id)) {
          walk(n.children);
        }
      }
    }
    walk(tree.roots);
    return rows;
  }

  function walkFiltered(nodes) {
    let any = false;
    for (const n of nodes) {
      const selfMatch = matchesMarkerQuery(n, trimmed);
      const startLen = rows.length;
      rows.push({ ...n, matched: selfMatch });
      const childMatch = walkFiltered(n.children);
      if (!selfMatch && !childMatch) {
        rows.length = startLen;
      } else {
        any = true;
      }
    }
    return any;
  }
  walkFiltered(tree.roots);
  return rows;
}

export function ancestorIds(markers, targetId) {
  const byId = new Map(markers.map((m) => [m.id, m]));
  const ids = new Set();
  let cur = byId.get(targetId)?.parentId || null;
  while (cur && !ids.has(cur)) {
    ids.add(cur);
    cur = byId.get(cur)?.parentId || null;
  }
  return ids;
}

export function isDescendant(markers, potentialAncestorId, nodeId) {
  if (!potentialAncestorId || !nodeId) return false;
  if (potentialAncestorId === nodeId) return true;
  return ancestorIds(markers, nodeId).has(potentialAncestorId);
}

function reindexSiblings(markers, parentId) {
  const sibs = markers
    .filter((m) => (m.parentId || null) === (parentId || null))
    .sort((a, b) => a.order - b.order || a.y - b.y);
  const orderById = new Map(sibs.map((m, idx) => [m.id, idx]));
  return markers.map((m) => (orderById.has(m.id) ? { ...m, order: orderById.get(m.id) } : m));
}

export function createMarker(markers, { id, title, parentId = null, y = 0, x = 24, color = null }) {
  const normalizedParent =
    parentId && markers.some((m) => m.id === parentId) ? parentId : null;
  const siblings = markers.filter((m) => (m.parentId || null) === normalizedParent);
  const nextOrder = siblings.length ? Math.max(...siblings.map((s) => s.order)) + 1 : 0;
  const marker = {
    id: id || crypto.randomUUID(),
    title: (title || '').trim() || 'Nowy znacznik',
    parentId: normalizedParent,
    order: nextOrder,
    y: Math.max(0, Math.round(Number(y) || 0)),
    x: Math.round(Number(x) || 24),
    color: color || null,
    done: false,
  };
  return { marker, markers: [...markers, marker] };
}

export function updateMarker(markers, id, patch) {
  return markers.map((m) => (m.id === id ? { ...m, ...patch } : m));
}

export function deleteMarker(markers, id, promoteChildren = true) {
  const target = markers.find((m) => m.id === id);
  if (!target) return markers;
  if (promoteChildren) {
    const next = markers
      .filter((m) => m.id !== id)
      .map((m) => (m.parentId === id ? { ...m, parentId: target.parentId } : m));
    return reindexSiblings(next, target.parentId);
  }
  const drop = new Set([id]);
  let changed = true;
  while (changed) {
    changed = false;
    for (const m of markers) {
      if (m.parentId && drop.has(m.parentId) && !drop.has(m.id)) {
        drop.add(m.id);
        changed = true;
      }
    }
  }
  return reindexSiblings(
    markers.filter((m) => !drop.has(m.id)),
    target.parentId,
  );
}

export function indentMarker(markers, id) {
  const target = markers.find((m) => m.id === id);
  if (!target) return markers;
  const siblings = markers
    .filter((m) => (m.parentId || null) === (target.parentId || null))
    .sort((a, b) => a.order - b.order || a.y - b.y);
  const idx = siblings.findIndex((m) => m.id === id);
  if (idx <= 0) return markers;
  const newParent = siblings[idx - 1];
  const newSibs = markers.filter((m) => m.parentId === newParent.id);
  const nextOrder = newSibs.length ? Math.max(...newSibs.map((s) => s.order)) + 1 : 0;
  let next = markers.map((m) =>
    m.id === id ? { ...m, parentId: newParent.id, order: nextOrder } : m,
  );
  next = reindexSiblings(next, target.parentId);
  return reindexSiblings(next, newParent.id);
}

export function outdentMarker(markers, id) {
  const target = markers.find((m) => m.id === id);
  if (!target || !target.parentId) return markers;
  const parent = markers.find((m) => m.id === target.parentId);
  if (!parent) return markers;
  const grandParentId = parent.parentId || null;
  const oldParentId = target.parentId;

  const gpSibs = markers
    .filter((m) => (m.parentId || null) === grandParentId && m.id !== id)
    .sort((a, b) => a.order - b.order || a.y - b.y);
  const parentIdx = gpSibs.findIndex((m) => m.id === parent.id);
  const insertAt = parentIdx >= 0 ? parentIdx + 1 : gpSibs.length;

  const moved = { ...target, parentId: grandParentId };
  const newOrder = [...gpSibs.slice(0, insertAt), moved, ...gpSibs.slice(insertAt)];
  const orderMap = new Map(newOrder.map((m, i) => [m.id, i]));

  let next = markers.map((m) => {
    if (m.id === id) return { ...m, parentId: grandParentId, order: orderMap.get(id) };
    if (orderMap.has(m.id)) return { ...m, order: orderMap.get(m.id) };
    return m;
  });
  return reindexSiblings(next, oldParentId);
}

export function moveMarkerRelative(markers, draggedId, targetId, position) {
  if (!draggedId || !targetId || draggedId === targetId) return markers;
  if (isDescendant(markers, draggedId, targetId)) return markers;
  const dragged = markers.find((m) => m.id === draggedId);
  const target = markers.find((m) => m.id === targetId);
  if (!dragged || !target) return markers;

  const oldParentId = dragged.parentId || null;
  if (position === 'inside') {
    const destSibs = markers
      .filter((m) => m.parentId === target.id && m.id !== draggedId)
      .sort((a, b) => a.order - b.order || a.y - b.y);
    const nextOrder = destSibs.length ? destSibs[destSibs.length - 1].order + 1 : 0;
    let next = markers.map((m) =>
      m.id === draggedId ? { ...m, parentId: target.id, order: nextOrder } : m,
    );
    next = reindexSiblings(next, oldParentId);
    return reindexSiblings(next, target.id);
  }

  const destParentId = target.parentId || null;
  const destSibs = markers
    .filter((m) => (m.parentId || null) === destParentId && m.id !== draggedId)
    .sort((a, b) => a.order - b.order || a.y - b.y);
  const idx = destSibs.findIndex((m) => m.id === targetId);
  const insertIdx = position === 'before' ? Math.max(0, idx) : idx + 1;
  const updated = { ...dragged, parentId: destParentId };
  const arranged = [...destSibs.slice(0, insertIdx), updated, ...destSibs.slice(insertIdx)];
  const orderMap = new Map(arranged.map((m, i) => [m.id, i]));

  let next = markers.map((m) => {
    if (m.id === draggedId) return { ...m, parentId: destParentId, order: orderMap.get(draggedId) };
    if (orderMap.has(m.id)) return { ...m, order: orderMap.get(m.id) };
    return m;
  });
  if (oldParentId !== destParentId) {
    next = reindexSiblings(next, oldParentId);
  }
  return next;
}

export function findActiveMarkerId(markers, scrollY) {
  if (!markers.length) return null;
  const viewTop = -scrollY + 90;
  let best = null;
  for (const m of markers) {
    if (m.y <= viewTop) {
      if (!best || m.y >= best.y) best = m;
    }
  }
  if (!best) {
    best = markers.reduce((a, b) => (a.y <= b.y ? a : b));
  }
  return best?.id || null;
}
