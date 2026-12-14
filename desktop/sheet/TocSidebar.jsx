import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  MARKER_COLORS,
  flattenVisibleTree,
  foldText,
  matchesMarkerQuery,
} from './markers.js';

const PAGE = 1123;

function Chevron({ open }) {
  return (
    <svg
      viewBox="0 0 16 16"
      width="12"
      height="12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      style={{
        transform: open ? 'rotate(90deg)' : 'rotate(0deg)',
        transition: 'transform 140ms ease',
      }}
      aria-hidden="true"
    >
      <path d="M6 4l4 4-4 4" />
    </svg>
  );
}

function TocEditInput({ initialValue, onCommit, onCancel, onTab }) {
  const [value, setValue] = useState(initialValue);
  const inputRef = useRef(null);

  useLayoutEffect(() => {
    const el = inputRef.current;
    if (el) {
      el.focus();
      el.select();
    }
  }, []);

  return (
    <input
      ref={inputRef}
      autoFocus
      className="toc-edit-input"
      aria-label="Nazwa znacznika"
      value={value}
      maxLength={140}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => onCommit(value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Enter') {
          e.preventDefault();
          onCommit(value);
        } else if (e.key === 'Escape') {
          e.preventDefault();
          onCancel();
        } else if (e.key === 'Tab') {
          e.preventDefault();
          onTab(value, e.shiftKey);
        }
      }}
    />
  );
}

export function TocSidebar({
  tree,
  markers,
  activeMarkerId,
  collapsedIds,
  onToggleCollapse,
  editingId,
  setEditingId,
  readOnly,
  pinMode,
  onTogglePinMode,
  onAddMarker,
  onJumpMarker,
  onRenameMarker,
  onDeleteMarker,
  onIndentMarker,
  onOutdentMarker,
  onCycleColor,
  onToggleDone,
  onMoveRelative,
  onOpenQuickJump,
  onClose,
}) {
  const [filter, setFilter] = useState('');
  const [dragId, setDragId] = useState(null);
  const [dropState, setDropState] = useState(null); // { id, pos: 'before'|'inside'|'after' }

  const visibleRows = useMemo(
    () => flattenVisibleTree(tree, collapsedIds, filter),
    [tree, collapsedIds, filter],
  );

  function commitRename(id, rawValue) {
    const trimmed = String(rawValue || '').trim();
    if (trimmed) onRenameMarker(id, trimmed);
    setEditingId(null);
  }

  function handleDragOver(e, nodeId) {
    if (readOnly || !dragId || dragId === nodeId) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'move';
    const rect = e.currentTarget.getBoundingClientRect();
    const rel = (e.clientY - rect.top) / Math.max(1, rect.height);
    const pos = rel < 0.28 ? 'before' : rel > 0.72 ? 'after' : 'inside';
    setDropState((cur) => (cur?.id === nodeId && cur?.pos === pos ? cur : { id: nodeId, pos }));
  }

  function handleDrop(e, nodeId) {
    e.preventDefault();
    const pos = dropState?.id === nodeId ? dropState.pos : 'inside';
    if (dragId && dragId !== nodeId) {
      onMoveRelative(dragId, nodeId, pos);
    }
    setDragId(null);
    setDropState(null);
  }

  return (
    <aside className="toc-sidebar" aria-label="Spis treści kartki">
      <div className="toc-head">
        <div className="toc-head-title">
          <span>Spis treści</span>
          {markers.length > 0 && <span className="toc-count">{markers.length}</span>}
        </div>
        <div className="toc-head-actions">
          <button
            type="button"
            className="toc-icon-btn"
            title="Szybki skok (Ctrl+K)"
            aria-label="Szybki skok"
            onClick={onOpenQuickJump}
          >
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.9">
              <circle cx="11" cy="11" r="7" />
              <path d="m20 20-3.5-3.5" strokeLinecap="round" />
            </svg>
          </button>
          {!readOnly && (
            <button
              type="button"
              className="toc-icon-btn"
              aria-pressed={pinMode}
              title="Wstaw znacznik w klikniętym miejscu na kartce (B)"
              aria-label="Przypnij znacznik na kartce"
              onClick={onTogglePinMode}
            >
              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
                <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
              </svg>
            </button>
          )}
          <button
            type="button"
            className="toc-icon-btn"
            title="Ukryj spis treści"
            aria-label="Ukryj spis treści"
            onClick={onClose}
          >
            ×
          </button>
        </div>
      </div>

      <div className="toc-controls">
        <input
          type="search"
          className="toc-search"
          aria-label="Filtruj znaczniki"
          placeholder="Filtruj działy i zadania…"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              if (filter) setFilter('');
              else e.currentTarget.blur();
            } else if (e.key === 'Enter' && visibleRows.length) {
              const target = visibleRows.find((r) => r.matched !== false) || visibleRows[0];
              if (target) onJumpMarker(target.id);
            }
          }}
        />
        {!readOnly && (
          <button
            type="button"
            className="toc-add-root"
            title="Dodaj nowy znacznik w bieżącym widoku"
            onClick={() => onAddMarker(null)}
          >
            + Znacznik
          </button>
        )}
      </div>

      <div
        className="toc-tree"
        role="tree"
        aria-label="Lista znaczników"
        onDragLeave={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget)) setDropState(null);
        }}
      >
        {visibleRows.length === 0 ? (
          <div className="toc-empty">
            {markers.length === 0 ? (
              <>
                <p>Podziel kartkę na działy, tematy i zadania.</p>
                {!readOnly && (
                  <div className="toc-empty-actions">
                    <button type="button" onClick={() => onAddMarker(null, 'Dział 1')}>
                      + Dodaj dział
                    </button>
                    <button type="button" onClick={onTogglePinMode}>
                      Przypnij na kartce
                    </button>
                  </div>
                )}
              </>
            ) : (
              <p>Brak pasujących znaczników.</p>
            )}
          </div>
        ) : (
          visibleRows.map((node) => {
            const hasChildren = node.children.length > 0;
            const isCollapsed = collapsedIds.has(node.id) && !filter.trim();
            const isActive = node.id === activeMarkerId;
            const isEditing = node.id === editingId;
            const pageNum = Math.max(1, Math.floor(node.y / PAGE) + 1);
            const dropClass =
              dropState?.id === node.id ? ` drop-${dropState.pos}` : '';
            const dimmed = filter.trim() && node.matched === false;

            return (
              <div
                key={node.id}
                role="treeitem"
                aria-level={node.depth + 1}
                aria-expanded={hasChildren ? !isCollapsed : undefined}
                aria-selected={isActive}
                draggable={!readOnly && !isEditing}
                onDragStart={(e) => {
                  setDragId(node.id);
                  e.dataTransfer.effectAllowed = 'move';
                  e.dataTransfer.setData('text/plain', node.id);
                }}
                onDragEnd={() => {
                  setDragId(null);
                  setDropState(null);
                }}
                onDragOver={(e) => handleDragOver(e, node.id)}
                onDrop={(e) => handleDrop(e, node.id)}
                className={
                  `toc-row depth-${Math.min(node.depth, 4)}` +
                  (isActive ? ' active' : '') +
                  (node.done ? ' done' : '') +
                  (dimmed ? ' dimmed' : '') +
                  dropClass
                }
                style={{ '--depth': node.depth, '--marker-color': node.effectiveColor }}
              >
                <button
                  type="button"
                  className={`toc-chevron${hasChildren ? '' : ' leaf'}`}
                  tabIndex={hasChildren ? 0 : -1}
                  aria-label={isCollapsed ? 'Rozwiń' : 'Zwiń'}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (hasChildren) onToggleCollapse(node.id);
                  }}
                >
                  {hasChildren ? <Chevron open={!isCollapsed} /> : <span className="toc-dot" />}
                </button>

                {!readOnly && (
                  <button
                    type="button"
                    className={`toc-check${node.done ? ' checked' : ''}`}
                    title={node.done ? 'Oznacz jako niezrobione' : 'Oznacz jako zrobione'}
                    aria-label={node.done ? 'Oznacz jako niezrobione' : 'Oznacz jako zrobione'}
                    aria-pressed={node.done}
                    onClick={(e) => {
                      e.stopPropagation();
                      onToggleDone(node.id);
                    }}
                  >
                    {node.done ? '✓' : ''}
                  </button>
                )}

                {isEditing ? (
                  <TocEditInput
                    key={node.id}
                    initialValue={node.title}
                    onCommit={(val) => commitRename(node.id, val)}
                    onCancel={() => setEditingId(null)}
                    onTab={(val, shift) => {
                      commitRename(node.id, val);
                      if (shift) onOutdentMarker(node.id);
                      else onIndentMarker(node.id);
                    }}
                  />
                ) : (
                  <button
                    type="button"
                    className="toc-label"
                    title={`${node.breadcrumb} · str. ${pageNum}`}
                    onClick={() => onJumpMarker(node.id)}
                    onDoubleClick={() => !readOnly && setEditingId(node.id)}
                  >
                    <span className="toc-title">{node.title}</span>
                    {node.stats.total > 0 && (
                      <span className="toc-progress">
                        {node.stats.done}/{node.stats.total}
                      </span>
                    )}
                    <span className="toc-page">s.{pageNum}</span>
                  </button>
                )}

                {!readOnly && !isEditing && (
                  <div className="toc-row-actions">
                    <button
                      type="button"
                      title="Dodaj podznacznik (zagnieżdżony)"
                      aria-label={`Dodaj podznacznik w ${node.title}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        onAddMarker(node.id);
                      }}
                    >
                      +
                    </button>
                    <button
                      type="button"
                      title="Zmniejsz wcięcie"
                      aria-label="Zmniejsz wcięcie"
                      disabled={node.depth === 0}
                      onClick={(e) => {
                        e.stopPropagation();
                        onOutdentMarker(node.id);
                      }}
                    >
                      ←
                    </button>
                    <button
                      type="button"
                      title="Zagnieźdź pod poprzednim"
                      aria-label="Zagnieźdź"
                      onClick={(e) => {
                        e.stopPropagation();
                        onIndentMarker(node.id);
                      }}
                    >
                      →
                    </button>
                    <button
                      type="button"
                      title="Zmień kolor znacznika"
                      aria-label="Zmień kolor"
                      onClick={(e) => {
                        e.stopPropagation();
                        onCycleColor(node.id);
                      }}
                    >
                      <span className="toc-color-pip" style={{ background: node.effectiveColor }} />
                    </button>
                    <button
                      type="button"
                      className="toc-del"
                      title="Usuń znacznik"
                      aria-label={`Usuń ${node.title}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        onDeleteMarker(node.id);
                      }}
                    >
                      ×
                    </button>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>

      <div className="toc-foot">
        <span>Ctrl+K szukaj · przeciągnij aby zagnieździć</span>
      </div>
    </aside>
  );
}

export function CanvasMarkerPins({
  tree,
  view,
  hostHeight,
  activeMarkerId,
  flashMarkerId,
  readOnly,
  onSelectMarker,
  onRenameStart,
  onDragY,
}) {
  const dragRef = useRef(null);

  useEffect(() => {
    function onMove(e) {
      const drag = dragRef.current;
      if (!drag) return;
      const dy = (e.clientY - drag.startClientY) / drag.zoom;
      const nextY = Math.max(0, Math.round(drag.startY + dy));
      if (Math.abs(e.clientY - drag.startClientY) > 3) drag.moved = true;
      onDragY(drag.id, nextY);
    }
    function onUp() {
      dragRef.current = null;
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
    };
  }, [onDragY]);

  if (!tree.orderedFlat.length) return null;

  return (
    <div className="marker-pins-layer" aria-hidden="false">
      {tree.orderedFlat.map((node) => {
        const top = (node.y + view.scrollY) * view.zoom;
        if (top < -44 || top > (hostHeight || 1200) + 44) return null;
        const isRoot = node.depth === 0;
        const isFlash = node.id === flashMarkerId;
        const isActive = node.id === activeMarkerId;
        return (
          <div
            key={node.id}
            className={
              `canvas-marker-pin${isRoot ? ' root' : ''}` +
              (isActive ? ' active' : '') +
              (isFlash ? ' flash' : '') +
              (node.done ? ' done' : '')
            }
            style={{ top, '--marker-color': node.effectiveColor }}
          >
            {isRoot && <span className="canvas-marker-rule" aria-hidden="true" />}
            <button
              type="button"
              className="canvas-marker-pill"
              title={`${node.breadcrumb}${readOnly ? '' : ' · przeciągnij góra/dół lub kliknij dwukrotnie aby zmienić nazwę'}`}
              onPointerDown={(e) => {
                e.stopPropagation();
                if (readOnly || e.button !== 0) return;
                dragRef.current = {
                  id: node.id,
                  startClientY: e.clientY,
                  startY: node.y,
                  zoom: view.zoom || 1,
                  moved: false,
                };
              }}
              onClick={(e) => {
                e.stopPropagation();
                if (dragRef.current?.moved) return;
                onSelectMarker(node.id);
              }}
              onDoubleClick={(e) => {
                e.stopPropagation();
                if (!readOnly) onRenameStart(node.id);
              }}
            >
              <span className="pin-dot" />
              <span className="pin-text">{node.title}</span>
            </button>
          </div>
        );
      })}
    </div>
  );
}

export function MarkerQuickJump({
  tree,
  elements,
  readOnly,
  onJumpMarker,
  onJumpElement,
  onCreateMarker,
  onClose,
}) {
  const [query, setQuery] = useState('');
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const items = useMemo(() => {
    const out = [];
    const q = foldText(query).trim();

    for (const node of tree.orderedFlat) {
      if (!q || matchesMarkerQuery(node, query)) {
        out.push({
          kind: 'marker',
          id: node.id,
          title: node.title,
          subtitle: node.breadcrumb,
          color: node.effectiveColor,
          page: Math.max(1, Math.floor(node.y / PAGE) + 1),
          done: node.done,
          y: node.y,
        });
      }
    }

    if (q) {
      for (const el of elements || []) {
        if (el.isDeleted) continue;
        const rawText =
          typeof el.customData?.formula === 'string'
            ? el.customData.formula
            : el.type === 'text'
              ? el.text
              : null;
        if (!rawText || !rawText.trim()) continue;
        const folded = foldText(rawText);
        if (folded.includes(q)) {
          out.push({
            kind: el.customData?.formula ? 'formula' : 'text',
            id: el.id,
            title: rawText.trim().split('\n')[0].slice(0, 80),
            subtitle: el.customData?.formula ? 'Wzór matematyczny' : 'Tekst na kartce',
            page: Math.max(1, Math.floor(Math.max(0, el.y) / PAGE) + 1),
            y: Math.max(0, el.y),
          });
        }
      }
    }
    return out.slice(0, 60);
  }, [tree, elements, query]);

  useEffect(() => {
    setCursor(0);
  }, [query]);

  const canCreate = !readOnly && query.trim().length > 0;
  const totalCount = items.length + (canCreate ? 1 : 0);

  function activate(idx) {
    if (idx < items.length) {
      const item = items[idx];
      if (item.kind === 'marker') onJumpMarker(item.id);
      else onJumpElement(item.y);
      onClose();
    } else if (canCreate) {
      onCreateMarker(query.trim());
      onClose();
    }
  }

  return (
    <div
      className="quick-jump-backdrop"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="quick-jump" role="region" aria-label="Szybkie wyszukiwanie znaczników">
        <div className="quick-jump-input-row">
          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2">
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.5-3.5" strokeLinecap="round" />
          </svg>
          <input
            ref={inputRef}
            autoFocus
            aria-label="Szukaj znaczników i treści na kartce"
            placeholder="Szukaj działu, tematu, zadania lub wzoru…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === 'Escape') {
                e.preventDefault();
                onClose();
              } else if (e.key === 'ArrowDown') {
                e.preventDefault();
                if (totalCount > 0) setCursor((c) => (c + 1) % totalCount);
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                if (totalCount > 0) setCursor((c) => (c - 1 + totalCount) % totalCount);
              } else if (e.key === 'Enter') {
                e.preventDefault();
                if (totalCount > 0) activate(Math.min(cursor, totalCount - 1));
              }
            }}
          />
          <kbd>Esc</kbd>
        </div>

        <div className="quick-jump-list">
          {items.map((item, idx) => (
            <button
              key={`${item.kind}-${item.id}`}
              type="button"
              className={`quick-jump-item${idx === cursor ? ' selected' : ''}`}
              onMouseEnter={() => setCursor(idx)}
              onClick={() => activate(idx)}
            >
              <span
                className={`qj-badge kind-${item.kind}`}
                style={item.color ? { background: item.color } : undefined}
              >
                {item.kind === 'marker' ? '' : item.kind === 'formula' ? 'ƒ' : 'T'}
              </span>
              <span className="qj-main">
                <span className="qj-title">{item.title}</span>
                <span className="qj-sub">{item.subtitle}</span>
              </span>
              <span className="qj-page">str. {item.page}</span>
            </button>
          ))}
          {canCreate && (
            <button
              type="button"
              className={`quick-jump-item create${cursor === items.length ? ' selected' : ''}`}
              onMouseEnter={() => setCursor(items.length)}
              onClick={() => activate(items.length)}
            >
              <span className="qj-badge kind-create">+</span>
              <span className="qj-main">
                <span className="qj-title">Utwórz znacznik „{query.trim()}” tutaj</span>
                <span className="qj-sub">Dodaj do spisu treści w bieżącym miejscu kartki</span>
              </span>
            </button>
          )}
          {totalCount === 0 && (
            <div className="quick-jump-empty">
              Brak znaczników. Wpisz nazwę, aby dodać pierwszy znacznik.
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
