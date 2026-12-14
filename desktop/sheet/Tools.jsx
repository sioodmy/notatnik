import React, { useEffect, useRef, useState } from 'react';
import { CaptureUpdateAction } from '@excalidraw/excalidraw';
import { observeHistoryState, triggerRedo, triggerUndo } from './pen.js';

const names = {
  selection: 'Zaznacz',
  freedraw: 'Pióro',
  eraser: 'Gumka',
  hand: 'Przesuń kartkę',
  rectangle: 'Prostokąt',
  ellipse: 'Elipsa',
  diamond: 'Romb',
  arrow: 'Strzałka',
  line: 'Linia',
  text: 'Tekst',
  image: 'Obraz',
};

const PEN_COLORS = [
  ['#262423', 'Grafit'],
  ['#b44635', 'Terakota'],
  ['#285d8f', 'Kobalt'],
  ['#356e4d', 'Las'],
  ['#754c91', 'Śliwka'],
  ['#7a726a', 'Szary'],
];

const HIGHLIGHT_COLORS = [
  ['#ebc242', 'Żółty'],
  ['#f09c8a', 'Koralowy'],
  ['#8cc5e8', 'Błękitny'],
  ['#96d1a4', 'Miętowy'],
];

const PEN_WIDTHS = [
  [1, 'Cienkie'],
  [2, 'Średnie'],
  [4, 'Grube'],
  [6, 'Bardzo grube'],
];

const ERASER_SIZES = [
  [10, 'Mała'],
  [18, 'Średnia'],
  [30, 'Duża'],
];

const PAPER_STYLES = [
  ['dots', 'Kropki'],
  ['grid', 'Kratka'],
  ['ruled', 'Linie'],
  ['blank', 'Czysta'],
];

const paths = {
  selection: 'm5 3 14 9-7 1-3 7Z',
  pen: 'm4 20 1-5L17 3l4 4L9 19Zm10-14 4 4',
  magicPen:
    'm4 20 1-4.8L15.4 4.8a1.8 1.8 0 0 1 2.55 0l1.25 1.25a1.8 1.8 0 0 1 0 2.55L8.8 19ZM13.5 6.7l3.8 3.8M5.5 4.2l.55 1.55 1.55.55-1.55.55-.55 1.55-.55-1.55-1.55-.55 1.55-.55zM18.6 14.5l.45 1.15 1.15.45-1.15.45-.45 1.15-.45-1.15-1.15-.45 1.15-.45z',
  eraser:
    'm4 13 8-8a2.2 2.2 0 0 1 3.1 0l4.9 4.9a2.2 2.2 0 0 1 0 3.1L13 20H8.5L4 15.5a2 2 0 0 1 0-2.5Zm4.5-4.5 8 8M12 20h8',
  plus: 'M12 5v14M5 12h14',
  undo: 'm9 6-5 5 5 5M4 11h10a5 5 0 0 1 0 10h-2',
  redo: 'm15 6 5 5-5 5m5-5H10a5 5 0 0 0 0 10h2',
};

function Icon({ name }) {
  return (
    <svg
      viewBox="0 0 24 24"
      width="18"
      height="18"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={paths[name]} />
    </svg>
  );
}

export function Tools({
  api,
  onMath,
  onAddMarker,
  mathMode,
  setMathMode,
  magicMode,
  setMagicMode,
  advanced,
  setAdvanced,
  paperStyle,
  setPaperStyle,
  ocrUi,
  ocrActions,
}) {
  const [menu, open] = useState(null);
  const [active, setActive] = useState('freedraw');
  const [nib, setNib] = useState('pen');
  const [color, setColor] = useState('#262423');
  const [width, setWidth] = useState(2);
  const [stabilizer, setStabilizer] = useState('light');
  const [holdSnap, setHoldSnap] = useState(true);
  const [palmReject, setPalmReject] = useState('auto');
  const [eraserMode, setEraserMode] = useState('stroke');
  const [eraserSize, setEraserSize] = useState(18);
  const [eraserInkOnly, setEraserInkOnly] = useState(true);
  const [history, setHistory] = useState({ canUndo: false, canRedo: false });
  const dock = useRef();
  const menuRef = useRef(null);
  menuRef.current = menu;

  function syncDataset(patch) {
    const paper = dock.current?.closest('.paper');
    if (!paper) return;
    Object.assign(paper.dataset, patch);
  }

  useEffect(() => {
    syncDataset({
      nib,
      stabilizer,
      holdSnap: String(holdSnap),
      palmReject,
      eraserMode,
      eraserSize: String(eraserSize),
      eraserInkOnly: String(eraserInkOnly),
      tool: mathMode ? 'math' : magicMode ? 'magic' : active,
      mathMode: String(Boolean(mathMode)),
      magicMode: String(Boolean(magicMode && !mathMode && active === 'freedraw')),
    });
  }, [nib, stabilizer, holdSnap, palmReject, eraserMode, eraserSize, eraserInkOnly, active, mathMode, magicMode]);

  useEffect(() => {
    const outside = (e) => {
      if (!dock.current?.contains(e.target)) open(null);
    };
    const esc = (e) => {
      if (e.key === 'Escape' && menuRef.current) {
        e.preventDefault();
        e.stopImmediatePropagation();
        open(null);
      }
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('keydown', esc, true);
    const off = api.onChange((_, state) => {
      setActive(state.activeTool.type);
      setColor(state.currentItemStrokeColor);
      setWidth(state.currentItemStrokeWidth);
    });
    const offHistory = observeHistoryState(setHistory);
    return () => {
      off();
      offHistory();
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('keydown', esc, true);
    };
  }, [api]);

  function focusCanvas() {
    document.querySelector('.excalidraw')?.focus({ preventScroll: true });
  }

  function tool(type) {
    setMathMode(false);
    setMagicMode(false);
    api.setActiveTool({ type });
    open(null);
    focusCanvas();
  }

  function selectMagicPencil() {
    setMathMode(false);
    open(null);
    if (nib === 'highlighter') {
      const penColor = PEN_COLORS.some(([c]) => c === color) ? color : '#262423';
      setNib('pen');
      setColor(penColor);
      setWidth(2);
      syncDataset({ nib: 'pen' });
      api.updateScene({
        appState: {
          currentItemStrokeColor: penColor,
          currentItemStrokeWidth: 2,
          currentItemOpacity: 100,
        },
        captureUpdate: CaptureUpdateAction.NEVER,
      });
    }
    setMagicMode(true);
    api.setActiveTool({ type: 'freedraw' });
    focusCanvas();
  }

  function applyInk(nextColor, nextWidth, nextOpacity, nextNib = nib) {
    setMathMode(false);
    setMagicMode(false);
    setNib(nextNib);
    setColor(nextColor);
    setWidth(nextWidth);
    syncDataset({ nib: nextNib });
    api.updateScene({
      appState: {
        currentItemStrokeColor: nextColor,
        currentItemStrokeWidth: nextWidth,
        currentItemOpacity: nextOpacity,
      },
      captureUpdate: CaptureUpdateAction.NEVER,
    });
    api.setActiveTool({ type: 'freedraw' });
    focusCanvas();
  }

  function chooseNib(nextNib) {
    if (nextNib === 'highlighter') {
      const hlColor = HIGHLIGHT_COLORS.some(([c]) => c === color) ? color : '#ebc242';
      applyInk(hlColor, 9, 36, 'highlighter');
    } else {
      const penColor = PEN_COLORS.some(([c]) => c === color) ? color : '#262423';
      const penWidth = nextNib === 'brush' ? Math.max(3, Math.min(6, width)) : width > 6 ? 2 : width;
      applyInk(penColor, penWidth, 100, nextNib);
    }
  }

  const swatches = nib === 'highlighter' ? HIGHLIGHT_COLORS : PEN_COLORS;

  return (
    <div ref={dock} className="dock">
      {menu && (
        <div className="palette" role="dialog" aria-label="Opcje narzędzia">
          {menu === 'pen' && (
            <>
              <div className="palette-label">Końcówka</div>
              <div className="segmented">
                {[
                  ['pen', 'Pióro'],
                  ['fountain', 'Wieczne'],
                  ['brush', 'Pędzel'],
                  ['highlighter', 'Zakreślacz'],
                ].map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={nib === id}
                    onClick={() => chooseNib(id)}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div className="palette-label">Kolor</div>
              <div className="colors">
                {swatches.map(([c, name]) => (
                  <button
                    key={c}
                    type="button"
                    title={name}
                    aria-label={'Kolor ' + name}
                    aria-pressed={color.toLowerCase() === c.toLowerCase()}
                    style={{ '--swatch': c }}
                    onClick={() =>
                      applyInk(c, nib === 'highlighter' ? 9 : width, nib === 'highlighter' ? 36 : 100, nib)
                    }
                  />
                ))}
              </div>
              {nib !== 'highlighter' && (
                <>
                  <div className="palette-label">Grubość</div>
                  <div className="widths">
                    {PEN_WIDTHS.map(([w, label]) => (
                      <button
                        key={w}
                        type="button"
                        title={label}
                        aria-label={label}
                        aria-pressed={width === w}
                        onClick={() => applyInk(color, w, 100, nib)}
                      >
                        <span className="width-dot" style={{ width: 4 + w * 2, height: 4 + w * 2 }} />
                      </button>
                    ))}
                  </div>
                </>
              )}
              <div className="palette-label">Stabilizacja pisma</div>
              <div className="segmented">
                {[
                  ['off', 'Wył.'],
                  ['light', 'Lekka'],
                  ['strong', 'Mocna'],
                ].map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={stabilizer === id}
                    onClick={() => setStabilizer(id)}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div className="toggles">
                <button
                  type="button"
                  className="toggle-row"
                  aria-pressed={holdSnap}
                  onClick={() => setHoldSnap((v) => !v)}
                >
                  <span>Prostuj linię po przytrzymaniu</span>
                  <span className="pill">{holdSnap ? 'Wł.' : 'Wył.'}</span>
                </button>
                <button
                  type="button"
                  className="toggle-row"
                  aria-pressed={palmReject !== 'off'}
                  onClick={() => {
                    const next = palmReject === 'off' ? 'on' : palmReject === 'on' ? 'auto' : 'off';
                    setPalmReject(next);
                    api.updateScene({
                      appState: { penMode: next === 'on' },
                      captureUpdate: CaptureUpdateAction.NEVER,
                    });
                  }}
                >
                  <span>Odrzucanie dłoni</span>
                  <span className="pill">
                    {palmReject === 'auto' ? 'Auto' : palmReject === 'on' ? 'Wł.' : 'Wył.'}
                  </span>
                </button>
              </div>
            </>
          )}

          {menu === 'eraser' && (
            <>
              <div className="palette-label">Tryb gumki</div>
              <div className="segmented">
                <button
                  type="button"
                  aria-pressed={eraserMode === 'stroke'}
                  title="Usuwa całą dotkniętą kreskę z podglądem na żywo"
                  onClick={() => {
                    setMathMode(false);
                    setEraserMode('stroke');
                    api.setActiveTool({ type: 'eraser' });
                  }}
                >
                  Całe kreski
                </button>
                <button
                  type="button"
                  aria-pressed={eraserMode === 'split'}
                  title="Rozcina kreski dokładnie w miejscu przejścia gumki (jak w Rnote)"
                  onClick={() => {
                    setMathMode(false);
                    setEraserMode('split');
                    api.setActiveTool({ type: 'eraser' });
                  }}
                >
                  Precyzyjna
                </button>
              </div>
              <div className="palette-label">Rozmiar gumki</div>
              <div className="widths">
                {ERASER_SIZES.map(([size, label]) => (
                  <button
                    key={size}
                    type="button"
                    title={label}
                    aria-label={'Gumka ' + label}
                    aria-pressed={eraserSize === size}
                    onClick={() => {
                      setMathMode(false);
                      setEraserSize(size);
                      api.setActiveTool({ type: 'eraser' });
                    }}
                  >
                    <span className="eraser-dot" style={{ width: size * 0.65, height: size * 0.65 }} />
                  </button>
                ))}
              </div>
              <div className="toggles">
                <button
                  type="button"
                  className="toggle-row"
                  aria-pressed={eraserInkOnly}
                  title="Chroni wzory matematyczne i wklejone obrazy przed przypadkowym zmazaniem"
                  onClick={() => setEraserInkOnly((v) => !v)}
                >
                  <span>Tylko pismo odręczne</span>
                  <span className="pill">{eraserInkOnly ? 'Wł.' : 'Wszystko'}</span>
                </button>
              </div>
              <small className="palette-tip">
                Wskazówka: tylna końcówka lub przycisk rysika Wacom automatycznie aktywuje gumkę.
              </small>
            </>
          )}

          {menu === 'add' && (
            <>
              <button
                type="button"
                onClick={() => {
                  open(null);
                  onMath();
                }}
              >
                ƒ Obliczenie…
              </button>
              {onAddMarker && (
                <button
                  type="button"
                  onClick={() => {
                    open(null);
                    onAddMarker();
                  }}
                >
                  § Znacznik w spisie treści (B)
                </button>
              )}
              <button type="button" onClick={() => tool('text')}>
                Tekst
              </button>
              <button
                type="button"
                onClick={() => {
                  setMathMode(false);
                  open(null);
                  api.setActiveTool({ type: 'image', insertOnCanvasDirectly: true });
                }}
              >
                Obraz…
              </button>
              <div className="palette-label">Kształty</div>
              <div className="shapes">
                {['rectangle', 'ellipse', 'diamond', 'arrow', 'line'].map((shape, i) => (
                  <button
                    key={shape}
                    type="button"
                    title={names[shape]}
                    aria-label={names[shape]}
                    onClick={() => tool(shape)}
                  >
                    {['▭', '○', '◇', '↗', '╱'][i]}
                  </button>
                ))}
              </div>
              <div className="palette-label">Tło kartki A4</div>
              <div className="segmented">
                {PAPER_STYLES.map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={paperStyle === id}
                    onClick={() => setPaperStyle(id)}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <button
                type="button"
                className="subtle-action"
                onClick={() => {
                  setAdvanced(!advanced);
                  open(null);
                }}
              >
                {advanced ? 'Ukryj pełny pasek' : 'Wszystkie narzędzia'}
              </button>
            </>
          )}
        </div>
      )}

      <nav aria-label="Narzędzia kartki">
        <button
          type="button"
          title="Zaznacz (V)"
          aria-label="Zaznacz"
          aria-pressed={!mathMode && active === 'selection'}
          onClick={() => tool('selection')}
        >
          <Icon name="selection" />
        </button>

        <button
          type="button"
          className="pen-btn"
          title="Pióro (P) · kliknij ponownie dla opcji"
          aria-label="Pióro"
          aria-pressed={!mathMode && !magicMode && active === 'freedraw'}
          aria-expanded={menu === 'pen'}
          onClick={() => {
            if (!mathMode && !magicMode && active === 'freedraw') open(menu === 'pen' ? null : 'pen');
            else tool('freedraw');
          }}
        >
          <Icon name="pen" />
          <span className="ink-dot" style={{ background: color }} aria-hidden="true" />
        </button>

        {ocrUi && (
          <button
            type="button"
            className={
              'magic-btn' +
              (ocrUi.phase === 'recognizing' || ocrUi.phase === 'morphing' ? ' busy' : '') +
              (ocrUi.backend.status === 'downloading' || ocrUi.backend.status === 'loading' ? ' warming' : '')
            }
            title="Magiczny ołówek (K)"
            aria-label="Magiczny ołówek"
            aria-pressed={!mathMode && magicMode && active === 'freedraw'}
            onClick={selectMagicPencil}
          >
            <Icon name="magicPen" />
            <span
              className={`magic-dot status-${ocrUi.backend.status}${
                ocrUi.phase === 'recognizing' || ocrUi.phase === 'morphing' ? ' active' : ''
              }`}
              aria-hidden="true"
            />
          </button>
        )}

        <button
          type="button"
          title="Gumka (E) · kliknij ponownie dla opcji"
          aria-label="Gumka"
          aria-pressed={!mathMode && active === 'eraser'}
          aria-expanded={menu === 'eraser'}
          onClick={() => {
            if (!mathMode && active === 'eraser') open(menu === 'eraser' ? null : 'eraser');
            else tool('eraser');
          }}
        >
          <Icon name="eraser" />
        </button>

        <button
          type="button"
          title="Matematyka (M lub =)"
          aria-label="Matematyka"
          aria-pressed={mathMode}
          onClick={() => {
            open(null);
            setMagicMode(false);
            onMath();
          }}
        >
          <span className="fx-glyph" aria-hidden="true">
            ƒx
          </span>
        </button>

        <span className="dock-sep" aria-hidden="true" />

        <button
          type="button"
          aria-label="Dodaj"
          aria-expanded={menu === 'add'}
          title="Dodaj obraz, tekst, kształt lub tło kartki"
          onClick={() => open(menu === 'add' ? null : 'add')}
        >
          <Icon name="plus" />
        </button>

        <span className="dock-sep" aria-hidden="true" />

        <button
          type="button"
          title="Cofnij (Ctrl+Z)"
          aria-label="Cofnij"
          disabled={!history.canUndo}
          onClick={() => triggerUndo()}
        >
          <Icon name="undo" />
        </button>

        <button
          type="button"
          title="Ponów (Ctrl+Shift+Z)"
          aria-label="Ponów"
          disabled={!history.canRedo}
          onClick={() => triggerRedo()}
        >
          <Icon name="redo" />
        </button>
      </nav>
    </div>
  );
}
