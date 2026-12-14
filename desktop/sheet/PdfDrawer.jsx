import React, { useEffect, useRef, useState } from 'react';

export function PdfDrawer({
  bridge,
  notePdfs,
  pdfDoc,
  pdfBusy,
  pdfError,
  pageIndex,
  setPageIndex,
  pageCache,
  onRequestPage,
  onOpenDialog,
  onOpenNotePdf,
  onLoadFile,
  onClearPdf,
  onCropToCanvas,
  onClose,
  readOnly,
  autoCollapse,
  setAutoCollapse,
  width,
  setWidth,
}) {
  const [zoom, setZoom] = useState(1);
  const [snipMode, setSnipMode] = useState(true);
  const [selection, setSelection] = useState(null); // normalized { x, y, w, h }
  const [draggingSel, setDraggingSel] = useState(false);
  const [cropping, setCropping] = useState(false);
  const [dropActive, setDropActive] = useState(false);
  const [pageInput, setPageInput] = useState('1');

  const pageBoxRef = useRef(null);
  const startPtRef = useRef(null);
  const resizeRef = useRef(null);
  const pendingCropMetaRef = useRef(null);

  useEffect(() => {
    setPageInput(String(pageIndex + 1));
    setSelection(null);
  }, [pageIndex, pdfDoc?.title]);

  // Listen for crop completion from Qt PdfSession
  useEffect(() => {
    if (!bridge?.pdfCropResult) return;
    const onCrop = (raw) => {
      setCropping(false);
      const meta = pendingCropMetaRef.current;
      pendingCropMetaRef.current = null;
      try {
        const res = JSON.parse(raw);
        if (!res.ok) {
          return;
        }
        onCropToCanvas(res, meta || { withMarker: false });
        setSelection(null);
        if (autoCollapse) {
          onClose();
        }
      } catch {
        // handled via error state in parent
      }
    };
    bridge.pdfCropResult.connect(onCrop);
    return () => bridge.pdfCropResult.disconnect(onCrop);
  }, [bridge, onCropToCanvas, autoCollapse, onClose]);

  // Request current & neighbor pages whenever page/zoom/width changes
  useEffect(() => {
    if (!pdfDoc) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const renderW = Math.round(Math.max(420, Math.min(1600, (width - 36) * zoom * dpr)));
    onRequestPage(pageIndex, renderW);
    if (pageIndex + 1 < pdfDoc.pageCount) {
      onRequestPage(pageIndex + 1, Math.min(900, renderW));
    }
  }, [pdfDoc, pageIndex, zoom, width, onRequestPage]);

  // Horizontal drawer resize handle
  useEffect(() => {
    function onMove(e) {
      if (!resizeRef.current) return;
      const dx = resizeRef.current.startX - e.clientX;
      const next = Math.max(310, Math.min(760, Math.round(resizeRef.current.startW + dx)));
      setWidth(next);
    }
    function onUp() {
      resizeRef.current = null;
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
    };
  }, [setWidth]);

  // Keyboard shortcuts when selection is active
  useEffect(() => {
    if (!selection) return;
    function onKey(e) {
      if (e.target?.closest?.('input, textarea')) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setSelection(null);
      } else if (e.key === 'Enter' && !cropping && !readOnly) {
        e.preventDefault();
        e.stopPropagation();
        triggerCrop(e.shiftKey);
      }
    }
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [selection, cropping, readOnly, pageIndex]);

  function triggerCrop(withMarker = false) {
    if (!selection || !pdfDoc || cropping || readOnly || !bridge?.pdfCropRegion) return;
    if (selection.w < 0.015 || selection.h < 0.015) return;
    setCropping(true);
    pendingCropMetaRef.current = {
      withMarker,
      pageNumber: pageIndex + 1,
      pdfTitle: pdfDoc.title,
    };
    bridge.pdfCropRegion(pageIndex, selection.x, selection.y, selection.w, selection.h);
  }

  function normPoint(e) {
    const rect = pageBoxRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return null;
    return {
      x: Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)),
      y: Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height)),
    };
  }

  function onPagePointerDown(e) {
    if (!snipMode || readOnly || e.button !== 0 || cropping) return;
    if (e.target.closest?.('.pdf-snip-actions')) return;
    const pt = normPoint(e);
    if (!pt) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    startPtRef.current = { ...pt, shift: e.shiftKey };
    setDraggingSel(true);
    setSelection({ x: pt.x, y: pt.y, w: 0, h: 0 });
  }

  function onPagePointerMove(e) {
    if (!draggingSel || !startPtRef.current) return;
    const pt = normPoint(e);
    if (!pt) return;
    const s = startPtRef.current;
    const x = Math.min(s.x, pt.x);
    const y = Math.min(s.y, pt.y);
    const w = Math.abs(pt.x - s.x);
    const h = Math.abs(pt.y - s.y);
    setSelection({ x, y, w, h });
  }

  function onPagePointerUp(e) {
    if (!draggingSel || !startPtRef.current) return;
    const pt = normPoint(e);
    const s = startPtRef.current;
    startPtRef.current = null;
    setDraggingSel(false);
    if (!pt) {
      setSelection(null);
      return;
    }
    const x = Math.min(s.x, pt.x);
    const y = Math.min(s.y, pt.y);
    const w = Math.abs(pt.x - s.x);
    const h = Math.abs(pt.y - s.y);
    if (w < 0.02 || h < 0.015) {
      setSelection(null);
      return;
    }
    const nextSel = { x, y, w, h };
    setSelection(nextSel);
    // Shift-drag pastes immediately without an extra click!
    if (e.shiftKey || s.shift) {
      setCropping(true);
      pendingCropMetaRef.current = {
        withMarker: false,
        pageNumber: pageIndex + 1,
        pdfTitle: pdfDoc?.title || '',
      };
      bridge?.pdfCropRegion?.(pageIndex, nextSel.x, nextSel.y, nextSel.w, nextSel.h);
    }
  }

  function handleFileDrop(e) {
    e.preventDefault();
    setDropActive(false);
    const file = [...(e.dataTransfer?.files || [])].find(
      (f) => f.type === 'application/pdf' || f.name.toLowerCase().endsWith('.pdf'),
    );
    if (file) onLoadFile(file);
  }

  const currentPage = pageCache.get(pageIndex);
  const pageMeta = pdfDoc?.pages?.[pageIndex];
  const aspectRatio = pageMeta ? `${pageMeta.w} / ${pageMeta.h}` : '210 / 297';
  const displayWidth = Math.max(260, Math.round((width - 34) * zoom));

  return (
    <aside
      className={`pdf-drawer${dropActive ? ' drop-active' : ''}`}
      style={{ width }}
      aria-label="Lista zadań PDF"
      onDragOver={(e) => {
        if ([...(e.dataTransfer?.types || [])].includes('Files')) {
          e.preventDefault();
          setDropActive(true);
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setDropActive(false);
      }}
      onDrop={handleFileDrop}
    >
      <div
        className="pdf-resize-handle"
        title="Przeciągnij, aby zmienić szerokość panelu PDF"
        onPointerDown={(e) => {
          e.preventDefault();
          resizeRef.current = { startX: e.clientX, startW: width };
        }}
      />

      <div className="pdf-drawer-head">
        <div className="pdf-drawer-title" title={pdfDoc?.title || 'Lista zadań PDF'}>
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
            <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
            <polyline points="14 2 14 8 20 8" />
          </svg>
          <span>{pdfDoc ? pdfDoc.title : 'Lista zadań PDF'}</span>
        </div>
        <div className="pdf-drawer-head-actions">
          {pdfDoc && (
            <button
              type="button"
              className="pdf-mini-btn"
              title="Wybierz inny plik PDF"
              onClick={onClearPdf}
            >
              Zmień
            </button>
          )}
          <button
            type="button"
            className="pdf-mini-btn"
            title="Zwiń panel PDF (Ctrl+Shift+P)"
            aria-label="Zwiń panel PDF"
            onClick={onClose}
          >
            »
          </button>
        </div>
      </div>

      {pdfError && (
        <div className="pdf-error" role="alert">
          {pdfError}
        </div>
      )}

      {!pdfDoc ? (
        <div className="pdf-picker">
          <div className="pdf-drop-card">
            <svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
              <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
              <polyline points="14 2 14 8 20 8" />
              <line x1="9" y1="15" x2="15" y2="15" />
              <line x1="12" y1="12" x2="12" y2="18" />
            </svg>
            <strong>Załaduj PDF z listą zadań</strong>
            <p>Zaznacz prostokątem dowolne zadanie i wklej je prosto na kartkę.</p>
            <button
              type="button"
              className="primary"
              disabled={pdfBusy}
              onClick={onOpenDialog}
            >
              {pdfBusy ? 'Wczytywanie…' : 'Otwórz plik PDF…'}
            </button>
            <small>lub przeciągnij plik .pdf tutaj</small>
          </div>

          {notePdfs?.length > 0 && (
            <div className="pdf-note-list">
              <div className="palette-label">Pliki PDF z tej notatki</div>
              {notePdfs.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className="pdf-note-item"
                  disabled={pdfBusy}
                  onClick={() => onOpenNotePdf(item.id)}
                >
                  <span className="pdf-note-name">{item.title}</span>
                  <span className="pdf-note-pages">
                    {item.pages} {item.pages === 1 ? 'str.' : 'str.'}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      ) : (
        <>
          <div className="pdf-toolbar">
            <div className="pdf-nav">
              <button
                type="button"
                aria-label="Poprzednia strona PDF"
                disabled={pageIndex <= 0}
                onClick={() => setPageIndex(Math.max(0, pageIndex - 1))}
              >
                ‹
              </button>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const num = parseInt(pageInput, 10);
                  if (Number.isFinite(num)) {
                    setPageIndex(Math.max(0, Math.min(pdfDoc.pageCount - 1, num - 1)));
                  }
                }}
              >
                <input
                  className="pdf-page-input"
                  aria-label="Numer strony PDF"
                  value={pageInput}
                  onChange={(e) => setPageInput(e.target.value)}
                  onBlur={() => setPageInput(String(pageIndex + 1))}
                />
              </form>
              <span className="pdf-page-total">/ {pdfDoc.pageCount}</span>
              <button
                type="button"
                aria-label="Następna strona PDF"
                disabled={pageIndex >= pdfDoc.pageCount - 1}
                onClick={() => setPageIndex(Math.min(pdfDoc.pageCount - 1, pageIndex + 1))}
              >
                ›
              </button>
            </div>

            <div className="pdf-zoom">
              <button
                type="button"
                aria-label="Pomniejsz PDF"
                onClick={() => setZoom((z) => Math.max(0.6, +(z - 0.15).toFixed(2)))}
              >
                −
              </button>
              <button
                type="button"
                className="pdf-zoom-val"
                title="Dopasuj szerokość"
                onClick={() => setZoom(1)}
              >
                {Math.round(zoom * 100)}%
              </button>
              <button
                type="button"
                aria-label="Powiększ PDF"
                onClick={() => setZoom((z) => Math.min(2.4, +(z + 0.15).toFixed(2)))}
              >
                +
              </button>
            </div>
          </div>

          <div className="pdf-mode-bar">
            {!readOnly && (
              <div className="segmented">
                <button
                  type="button"
                  aria-pressed={snipMode}
                  title="Zaznacz prostokątem zadanie do wycięcia"
                  onClick={() => setSnipMode(true)}
                >
                  ✂ Wytnij zadanie
                </button>
                <button
                  type="button"
                  aria-pressed={!snipMode}
                  title="Przewijaj dokument"
                  onClick={() => {
                    setSnipMode(false);
                    setSelection(null);
                  }}
                >
                  Przewiń
                </button>
              </div>
            )}
            <label className="pdf-auto-collapse" title="Automatycznie zwiń panel PDF po wklejeniu zadania">
              <input
                type="checkbox"
                checked={autoCollapse}
                onChange={(e) => setAutoCollapse(e.target.checked)}
              />
              <span>Zwiń po wklejeniu</span>
            </label>
          </div>

          <div className="pdf-stage">
            <div
              ref={pageBoxRef}
              className={`pdf-page-frame${snipMode && !readOnly ? ' snip-cursor' : ''}`}
              style={{ width: displayWidth, aspectRatio }}
              onPointerDown={onPagePointerDown}
              onPointerMove={onPagePointerMove}
              onPointerUp={onPagePointerUp}
              onDoubleClick={() => {
                if (selection && !draggingSel) triggerCrop(false);
              }}
            >
              {currentPage ? (
                <img
                  src={currentPage.dataURL}
                  alt={`Strona ${pageIndex + 1}`}
                  draggable={false}
                />
              ) : (
                <div className="pdf-loading">Renderowanie strony {pageIndex + 1}…</div>
              )}

              {selection && selection.w > 0.005 && selection.h > 0.005 && (
                <div
                  className="pdf-snip-box"
                  style={{
                    left: `${selection.x * 100}%`,
                    top: `${selection.y * 100}%`,
                    width: `${selection.w * 100}%`,
                    height: `${selection.h * 100}%`,
                  }}
                >
                  {!draggingSel && selection.w >= 0.02 && selection.h >= 0.015 && (
                    <div
                      className={`pdf-snip-actions${selection.y + selection.h > 0.84 ? ' above' : ''}`}
                      onPointerDown={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        className="primary"
                        disabled={cropping}
                        onClick={() => triggerCrop(false)}
                      >
                        {cropping ? 'Wycinanie…' : 'Wklej na kartkę'}
                      </button>
                      <button
                        type="button"
                        disabled={cropping}
                        title="Wklej zadanie i dodaj znacznik w spisie treści"
                        onClick={() => triggerCrop(true)}
                      >
                        + Znacznik
                      </button>
                      <button
                        type="button"
                        aria-label="Anuluj zaznaczenie"
                        onClick={() => setSelection(null)}
                      >
                        ×
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>

          <div className="pdf-foot">
            <span>
              {snipMode
                ? 'Zaznacz prostokąt z zadaniem · Shift+przeciągnij wkleja od razu'
                : 'Tryb przewijania · kliknij „Wytnij zadanie”, aby zaznaczyć fragment'}
            </span>
          </div>
        </>
      )}
    </aside>
  );
}
