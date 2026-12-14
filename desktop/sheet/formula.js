import { mathjax } from 'mathjax-full/js/mathjax.js';
import { TeX } from 'mathjax-full/js/input/tex.js';
import { SVG } from 'mathjax-full/js/output/svg.js';
import { liteAdaptor } from 'mathjax-full/js/adaptors/liteAdaptor.js';
import { RegisterHTMLHandler } from 'mathjax-full/js/handlers/html.js';
import 'mathjax-full/js/input/tex/ams/AmsConfiguration.js';
import 'mathjax-full/js/input/tex/boldsymbol/BoldsymbolConfiguration.js';
import 'mathjax-full/js/input/tex/color/ColorConfiguration.js';
import 'mathjax-full/js/input/tex/mathtools/MathtoolsConfiguration.js';
import 'mathjax-full/js/input/tex/textmacros/TextMacrosConfiguration.js';
import 'mathjax-full/js/input/tex/upgreek/UpgreekConfiguration.js';
import 'mathjax-full/js/input/tex/noerrors/NoErrorsConfiguration.js';
import 'mathjax-full/js/input/tex/noundefined/NoUndefinedConfiguration.js';

const adaptor = liteAdaptor();
RegisterHTMLHandler(adaptor);
const renderer = mathjax.document('', {
  InputJax: new TeX({
    packages: [
      'base',
      'ams',
      'boldsymbol',
      'color',
      'mathtools',
      'textmacros',
      'upgreek',
      'noerrors',
      'noundefined',
    ],
  }),
  OutputJax: new SVG({ fontCache: 'none' }),
});

const escapeXml = (text) =>
  String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');

const PLOT_COLORS = ['#b44635', '#2c6693', '#3b7a54', '#7a4e96', '#c17a26', '#4c5664'];

function renderTex(tex, maxWidth = 620, baseScale = 0.0195) {
  const safeTex = (tex || '').trim() || '\\,';
  const wrapper = renderer.convert(safeTex, { display: true });
  const svg = adaptor.firstChild(wrapper);
  const rawBox = svg ? adaptor.getAttribute(svg, 'viewBox') : '';
  const box = rawBox ? rawBox.trim().split(/\s+/).map(Number) : [];
  if (box.length !== 4 || box.some((n) => !Number.isFinite(n))) {
    return {
      width: 220,
      height: 22,
      naturalWidth: 220,
      markup: `<text y="16" font-family="system-ui, sans-serif" font-size="14" fill="#23201e">${escapeXml(safeTex.slice(0, 64))}</text>`,
    };
  }
  const vbW = Math.max(1, box[2]);
  const vbH = Math.max(1, box[3]);
  const naturalWidth = vbW * baseScale;
  const scale = Math.min(baseScale, maxWidth / vbW);
  const width = Math.max(1, vbW * scale);
  const height = Math.max(1, vbH * scale);
  adaptor.setAttribute(svg, 'width', width.toFixed(2));
  adaptor.setAttribute(svg, 'height', height.toFixed(2));
  adaptor.removeAttribute(svg, 'style');
  return { width, height, naturalWidth, markup: adaptor.outerHTML(svg) };
}

function niceTicks(min, max, count = 4) {
  const span = max - min;
  if (!Number.isFinite(span) || span <= 0) return [min];
  const rawStep = span / count;
  const mag = 10 ** Math.floor(Math.log10(rawStep));
  const norm = rawStep / mag;
  const step = (norm <= 1.5 ? 1 : norm <= 3 ? 2 : norm <= 7 ? 5 : 10) * mag;
  const start = Math.ceil(min / step) * step;
  const ticks = [];
  for (let v = start; v <= max + step * 1e-6; v += step) {
    ticks.push(Math.abs(v) < step * 1e-9 ? 0 : v);
  }
  return ticks;
}

function fmtTick(t) {
  if (Math.abs(t) < 1e-10) return '0';
  if (Math.abs(t) >= 1000 || Math.abs(t) < 0.01) return t.toExponential(1);
  return Number(t.toPrecision(3)).toString();
}

function plotSvg(plot) {
  const series = plot.series?.length ? plot.series : [{ label: '', points: plot.points }];
  const w = 446,
    h = 196,
    x0 = 52,
    y0 = 14;
  const [xmin, xmax, ymin, ymax] = plot.range;
  const x = (t) => x0 + ((t - xmin) / (xmax - xmin)) * w;
  const y = (t) => y0 + ((ymax - t) / (ymax - ymin)) * h;

  const xTicks = niceTicks(xmin, xmax, 4);
  const yTicks = niceTicks(ymin, ymax, 4);
  const gridX = xTicks
    .map((t) => {
      const px = x(t).toFixed(1);
      return `<line x1="${px}" y1="${y0}" x2="${px}" y2="${y0 + h}" stroke="#ebe6df" stroke-width="1"/><text x="${px}" y="${y0 + h + 17}" text-anchor="middle">${fmtTick(t)}</text>`;
    })
    .join('');
  const gridY = yTicks
    .map((t) => {
      const py = y(t).toFixed(1);
      return `<line x1="${x0}" y1="${py}" x2="${x0 + w}" y2="${py}" stroke="#ebe6df" stroke-width="1"/><text x="${x0 - 8}" y="${(Number(py) + 4).toFixed(1)}" text-anchor="end">${fmtTick(t)}</text>`;
    })
    .join('');

  const axes = [];
  if (ymin <= 0 && ymax >= 0) {
    axes.push(`<line x1="${x0}" y1="${y(0).toFixed(1)}" x2="${x0 + w}" y2="${y(0).toFixed(1)}" stroke="#b8b0a7" stroke-width="1.25"/>`);
  }
  if (xmin <= 0 && xmax >= 0) {
    axes.push(`<line x1="${x(0).toFixed(1)}" y1="${y0}" x2="${x(0).toFixed(1)}" y2="${y0 + h}" stroke="#b8b0a7" stroke-width="1.25"/>`);
  }

  const paths = series
    .map((s, idx) => {
      let previous = null;
      let path = '';
      for (const point of s.points) {
        if (!point) {
          previous = null;
          continue;
        }
        const px = x(point[0]);
        const py = y(point[1]);
        const jump = !previous || Math.abs(py - y(previous[1])) > h * 0.72;
        path += (jump ? 'M' : 'L') + px.toFixed(2) + ' ' + py.toFixed(2);
        previous = point;
      }
      const color = PLOT_COLORS[idx % PLOT_COLORS.length];
      return `<path d="${path}" fill="none" stroke="${color}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>`;
    })
    .join('');

  let legendHeight = 0;
  let legend = '';
  if (series.length > 1) {
    legendHeight = 24;
    let lx = x0;
    const ly = y0 + h + 38;
    legend = series
      .map((s, idx) => {
        const color = PLOT_COLORS[idx % PLOT_COLORS.length];
        const label = s.label.slice(0, 18);
        const item = `<g transform="translate(${lx},${ly})"><rect y="-4" width="14" height="3" rx="1.5" fill="${color}"/><text x="20" y="1" font-size="11.5" fill="#4f4944">${escapeXml(label)}</text></g>`;
        lx += Math.max(76, label.length * 7.2 + 34);
        return item;
      })
      .join('');
  }

  const totalH = y0 + h + 28 + legendHeight;
  const clipId = 'plot-clip-' + Math.random().toString(36).slice(2, 8);
  return {
    width: x0 + w + 16,
    height: totalH,
    markup: `<defs><clipPath id="${clipId}"><rect x="${x0}" y="${y0}" width="${w}" height="${h}"/></clipPath></defs>
      <g font-family="-apple-system, BlinkMacSystemFont, system-ui, sans-serif" font-size="11" fill="#6b645d">
        <rect x="${x0}" y="${y0}" width="${w}" height="${h}" rx="4" fill="#ffffff" stroke="#e4ddd5"/>
        ${gridX}${gridY}${axes.join('')}
        <g clip-path="url(#${clipId})">${paths}</g>
        ${legend}
      </g>`,
  };
}

function cardWrap(width, height, content, bg = '#faf7f2', border = '#e6dfd7') {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <rect x="0.75" y="0.75" width="${width - 1.5}" height="${height - 1.5}" rx="11" fill="${bg}" stroke="${border}" stroke-width="1.2"/>
    ${content}
  </svg>`;
}

export function refreshMathCardFiles({ elements, files }) {
  let refreshed = files;
  const prefix = 'data:image/svg+xml;base64,';
  const legacyAccent = /<rect x="0\.75" y="9" width="3\.5" height="[\d.]+" rx="1\.75" fill="#(?:b44635|c23a2b|2f6593)"\/>/;
  for (const el of elements) {
    if (el.type !== 'image' || typeof el.customData?.formula !== 'string') continue;
    const file = refreshed?.[el.fileId];
    if (!file?.dataURL?.startsWith(prefix)) continue;
    try {
      const svg = atob(file.dataURL.slice(prefix.length));
      const updated = svg.replace(legacyAccent, '');
      if (updated !== svg) {
        if (refreshed === files) refreshed = { ...files };
        refreshed[el.fileId] = { ...file, dataURL: prefix + btoa(updated) };
      }
    } catch {
      // Excalidraw handles invalid image data.
    }
  }
  return refreshed;
}

function encodeSvg(svg) {
  return (
    'data:image/svg+xml;base64,' +
    btoa(Array.from(new TextEncoder().encode(svg), (b) => String.fromCharCode(b)).join(''))
  );
}

export function formulaImage(source, value) {
  const padX = 18,
    padY = 13,
    maxContentW = 636;

  // Error card
  if (value.error) {
    const lines = (source || '').match(/.{1,62}/gu) || [''];
    const errLines = String(value.error).match(/.{1,62}/gu) || ['Błąd'];
    const srcMarkup = lines
      .map(
        (l, i) =>
          `<text x="${padX}" y="${padY + 14 + i * 18}" font-family="ui-monospace, monospace" font-size="13" fill="#6e655e">${escapeXml(l)}</text>`,
      )
      .join('');
    const errTop = padY + lines.length * 18 + 10;
    const errMarkup = errLines
      .map(
        (l, i) =>
          `<text x="${padX}" y="${errTop + 14 + i * 18}" font-family="-apple-system, BlinkMacSystemFont, system-ui, sans-serif" font-size="13.5" font-weight="500" fill="#a83226">${escapeXml(l)}</text>`,
      )
      .join('');
    const maxChars = Math.max(...lines.map((s) => s.length), ...errLines.map((s) => s.length));
    const width = Math.min(672, Math.max(220, Math.ceil(maxChars * 8.2 + padX * 2)));
    const height = Math.ceil(errTop + errLines.length * 18 + padY);
    const svg = cardWrap(width, height, srcMarkup + errMarkup, '#fdf4f2', '#eccbc3');
    return {
      width,
      height,
      file: { id: crypto.randomUUID(), created: Date.now(), mimeType: 'image/svg+xml', dataURL: encodeSvg(svg) },
    };
  }

  // Plot card
  if (value.plot) {
    const header = value.inputLatex ? renderTex(value.inputLatex, maxContentW, 0.0165) : null;
    const graph = plotSvg(value.plot);
    const headerH = header ? header.height + 10 : 0;
    const width = Math.ceil(Math.max(graph.width, header?.width || 0) + padX * 2);
    const height = Math.ceil(padY + headerH + graph.height + padY);
    const body =
      (header
        ? `<g transform="translate(${padX},${padY})" fill="#5c554e" color="#5c554e">${header.markup}</g>`
        : '') + `<g transform="translate(${padX - 6},${padY + headerH})">${graph.markup}</g>`;
    const svg = cardWrap(width, height, body);
    return {
      width,
      height,
      file: { id: crypto.randomUUID(), created: Date.now(), mimeType: 'image/svg+xml', dataURL: encodeSvg(svg) },
    };
  }

  const inputTex = value.inputLatex || '';
  const resultTex = value.latex || '';
  const approxTex = value.approxLatex || '';
  const polarTex = value.polarLatex || '';

  // Simple definition card (e.g. R := 47 Ω, f(x) := 2x^2 + 3x)
  if (value.isDefinition && inputTex) {
    const def = renderTex(inputTex, maxContentW, 0.0195);
    const width = Math.ceil(Math.max(120, def.width + padX * 2));
    const height = Math.ceil(def.height + padY * 2);
    const body = `<g transform="translate(${padX},${padY})" fill="#23201e" color="#23201e">${def.markup}</g>`;
    const svg = cardWrap(width, height, body, '#f7f8fa', '#dde3ea');
    return {
      width,
      height,
      file: { id: crypto.randomUUID(), created: Date.now(), mimeType: 'image/svg+xml', dataURL: encodeSvg(svg) },
    };
  }

  // Build equation card: try unified single-line MathJax equation first for exact baseline alignment
  const relOp = /(^|[^<>!:=])=([^=]|$)/.test(resultTex) ? '\\Rightarrow' : '=';
  const coloredOp = `{\\color{#b44635}${relOp}}`;
  const approxSuffix = approxTex ? `\\;{\\color{#8c8178}\\approx}\\;{\\color{#585049}${approxTex}}` : '';
  const inlineFullTex = inputTex
    ? `${inputTex} \\;${coloredOp}\\; ${resultTex}${approxSuffix}`
    : `${resultTex}${approxSuffix}`;

  const tryFull = renderTex(inlineFullTex, maxContentW, 0.0195);
  const rows = [];
  let extraSecondary = polarTex ? `{\\color{#8c8178}\\equiv}\\;{\\color{#585049}${polarTex}}` : '';

  if (tryFull.naturalWidth <= maxContentW) {
    rows.push({ render: tryFull, color: '#23201e' });
  } else {
    // Try inline without approx, putting approx + polar cleanly on a secondary line
    const inlineCoreTex = inputTex ? `${inputTex} \\;${coloredOp}\\; ${resultTex}` : resultTex;
    const tryCore = renderTex(inlineCoreTex, maxContentW, 0.0195);
    if (tryCore.naturalWidth <= maxContentW) {
      rows.push({ render: tryCore, color: '#23201e' });
      const parts = [];
      if (approxTex) parts.push(`{\\color{#8c8178}\\approx}\\;{\\color{#585049}${approxTex}}`);
      if (polarTex) parts.push(`{\\color{#8c8178}\\equiv}\\;{\\color{#585049}${polarTex}}`);
      extraSecondary = parts.join('\\qquad ');
    } else {
      // Stacked layout: typeset input on top, crisp = result below
      if (inputTex) {
        rows.push({ render: renderTex(inputTex, maxContentW, 0.0165), color: '#615a53', dividerAfter: true });
      }
      rows.push({
        render: renderTex(`${coloredOp}\\; ${resultTex}`, maxContentW, 0.0195),
        color: '#23201e',
      });
      const parts = [];
      if (approxTex) parts.push(`{\\color{#8c8178}\\approx}\\;{\\color{#585049}${approxTex}}`);
      if (polarTex) parts.push(`{\\color{#8c8178}\\equiv}\\;{\\color{#585049}${polarTex}}`);
      extraSecondary = parts.join('\\qquad ');
    }
  }

  if (extraSecondary) {
    rows.push({ render: renderTex(extraSecondary, maxContentW, 0.0165), color: '#544d47', secondary: true });
  }

  const contentW = Math.max(120, ...rows.map((r) => r.render.width));
  const width = Math.min(672, Math.ceil(contentW + padX * 2));
  let cursorY = padY;
  const fragments = [];
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    if (i > 0) cursorY += row.secondary ? 8 : 10;
    fragments.push(
      `<g transform="translate(${padX},${cursorY.toFixed(1)})" fill="${row.color}" color="${row.color}">${row.render.markup}</g>`,
    );
    cursorY += row.render.height;
    if (row.dividerAfter) {
      cursorY += 8;
      fragments.push(
        `<line x1="${padX}" y1="${cursorY.toFixed(1)}" x2="${width - padX}" y2="${cursorY.toFixed(1)}" stroke="#e9e2da" stroke-width="1"/>`,
      );
      cursorY += 2;
    }
  }
  const height = Math.ceil(cursorY + padY);
  const svg = cardWrap(width, height, fragments.join(''));
  return {
    width,
    height,
    file: { id: crypto.randomUUID(), created: Date.now(), mimeType: 'image/svg+xml', dataURL: encodeSvg(svg) },
  };
}

// Fast client-side expression -> LaTeX converter for instant live preview inside the math dialog.
const PREVIEW_UNITS = {
  ohm: '\\Omega',
  mOhm: '\\text{m}\\Omega',
  kOhm: '\\text{k}\\Omega',
  MOhm: '\\text{M}\\Omega',
  GOhm: '\\text{G}\\Omega',
  volt: '\\text{V}',
  uV: '\\mu\\text{V}',
  mV: '\\text{mV}',
  kV: '\\text{kV}',
  ampere: '\\text{A}',
  uA: '\\mu\\text{A}',
  mA: '\\text{mA}',
  kA: '\\text{kA}',
  farad: '\\text{F}',
  mF: '\\text{mF}',
  uF: '\\mu\\text{F}',
  nF: '\\text{nF}',
  pF: '\\text{pF}',
  henry: '\\text{H}',
  mH: '\\text{mH}',
  uH: '\\mu\\text{H}',
  nH: '\\text{nH}',
  Hz: '\\text{Hz}',
  kHz: '\\text{kHz}',
  MHz: '\\text{MHz}',
  GHz: '\\text{GHz}',
  watt: '\\text{W}',
  mW: '\\text{mW}',
  kW: '\\text{kW}',
  MW: '\\text{MW}',
  meter: '\\text{m}',
  km: '\\text{km}',
  cm: '\\text{cm}',
  mm: '\\text{mm}',
  um: '\\mu\\text{m}',
  nm: '\\text{nm}',
  kg: '\\text{kg}',
  second: '\\text{s}',
  ms: '\\text{ms}',
  us: '\\mu\\text{s}',
  ns: '\\text{ns}',
  hour: '\\text{h}',
  newton: '\\text{N}',
  pascal: '\\text{Pa}',
  joule: '\\text{J}',
  coulomb: '\\text{C}',
  tesla: '\\text{T}',
  degree: '^{\\circ}',
  deg: '^{\\circ}',
  rad: '\\text{rad}',
  pi: '\\pi',
  oo: '\\infty',
  alpha: '\\alpha',
  beta: '\\beta',
  gamma: '\\gamma',
  delta: '\\delta',
  Delta: '\\Delta',
  epsilon: '\\varepsilon',
  theta: '\\theta',
  lambda: '\\lambda',
  mu: '\\mu',
  rho: '\\rho',
  sigma: '\\sigma',
  tau: '\\tau',
  phi: '\\varphi',
  omega: '\\omega',
  Omega: '\\Omega',
};

function splitTopLevel(str, sep = ',') {
  const parts = [];
  let depth = 0,
    start = 0;
  for (let i = 0; i < str.length; i++) {
    const ch = str[i];
    if (ch === '(' || ch === '[') depth++;
    else if (ch === ')' || ch === ']') depth = Math.max(0, depth - 1);
    else if (ch === sep && depth === 0) {
      parts.push(str.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(str.slice(start).trim());
  return parts.filter(Boolean);
}

function quickExprToLatex(src) {
  let trimmed = (src || '').trim();
  if (!trimmed) return '';

  // Handle `solve ...` prefix cleanly
  const solveM = trimmed.match(/^(?:solve|rozwiąż|rozwiaz)\s+(.+)$/i);
  if (solveM && !/^solve\(/i.test(trimmed)) {
    return quickExprToLatex(solveM[1].replace(/\s+(?:for|dla)\s+[A-Za-z_,\s]+$/i, ''));
  }

  // Handle trailing `in unit` / `-> unit` (outside lim)
  if (!/^(?:lim|limit|granica)\b/i.test(trimmed)) {
    const inM = trimmed.match(/^(.+?)\s+(?:in|w|->|→)\s+([A-Za-zΩµμ°0-9/*^ ]+)$/);
    if (inM) {
      return `\\left[${quickExprToLatex(inM[1])}\\right]_{${quickExprToLatex(inM[2])}}`;
    }
  }

  // Natural WolframAlpha commands
  const dM = trimmed.match(/^d(?:\^?(\d+))?\s*\/\s*d([A-Za-z_]\w*)(?:\^?\d+)?\s+(.+)$/);
  if (dM) {
    const ord = dM[1] ? `^{${dM[1]}}` : '';
    return `\\frac{d${ord}}{d${dM[2]}${ord}}\\left(${quickExprToLatex(dM[3])}\\right)`;
  }

  const intM = trimmed.match(/^(?:int|integral|∫|całka|calka)\s*(?:_\s*([^\s^]+)\s*\^\s*([^\s]+))?\s+(.+)$/i);
  if (intM && !/^integrate\(/i.test(trimmed)) {
    let lo = intM[1]?.replace(/^\{|\}$/g, '') || null;
    let hi = intM[2]?.replace(/^\{|\}$/g, '') || null;
    let rest = intM[3].trim();
    const bm = rest.match(/\s+(?:from|od)\s+(.+?)\s+(?:to|do)\s+(.+)$/i);
    if (bm) {
      lo = bm[1].trim();
      hi = bm[2].trim();
      rest = rest.slice(0, bm.index).trim();
    }
    const dx = rest.match(/\s*d([A-Za-z])\s*$/);
    const v = dx ? dx[1] : 'x';
    if (dx) rest = rest.slice(0, dx.index).trim();
    return lo !== null && hi !== null
      ? `\\int_{${quickExprToLatex(lo)}}^{${quickExprToLatex(hi)}} ${quickExprToLatex(rest)}\\,d${v}`
      : `\\int ${quickExprToLatex(rest)}\\,d${v}`;
  }

  const limM = trimmed.match(/^(?:lim|limit|granica)\s*\{?\s*([A-Za-z_]\w*)\s*(?:->|→)\s*([^\s}]+)\s*\}?\s+(.+)$/i);
  if (limM) {
    return `\\lim_{${limM[1]} \\to ${quickExprToLatex(limM[2])}} ${quickExprToLatex(limM[3])}`;
  }

  const sumM = trimmed.match(/^(sum|Σ|suma|prod|Π|iloczyn)\s+([A-Za-z_]\w*)\s*=\s*([^\s.]+?)\s*(?:\.\.|to|do)\s*([^\s]+)\s+(.+)$/i);
  if (sumM) {
    const op = /^(sum|σ|suma)$/i.test(sumM[1]) ? '\\sum' : '\\prod';
    return `${op}_{${sumM[2]}=${quickExprToLatex(sumM[3])}}^{${quickExprToLatex(sumM[4])}} ${quickExprToLatex(sumM[5])}`;
  }

  const plotM = trimmed.match(/^(?:plot|wykres)\s+(.+)$/i);
  if (plotM && !/^plot\(/i.test(trimmed)) {
    return quickExprToLatex(plotM[1].replace(/\s+(?:from|od)\s+.+$/i, ''));
  }

  const assignIdx = trimmed.indexOf(':=');
  if (assignIdx !== -1) {
    const lhs = trimmed.slice(0, assignIdx).trim();
    const rhs = trimmed.slice(assignIdx + 2).trim();
    return `${quickExprToLatex(lhs)} := ${quickExprToLatex(rhs)}`;
  }

  // System of comma/semicolon equations or single `=`
  const eqParts = splitTopLevel(trimmed.replace(/;/g, ','), ',');
  if (eqParts.length > 1 && eqParts.every((p) => p.includes('='))) {
    return eqParts.map(quickExprToLatex).join(',\\quad ');
  }
  const eqIdx = trimmed.search(/(?<![:=<>!])=(?!=)/);
  if (eqIdx > 0) {
    return `${quickExprToLatex(trimmed.slice(0, eqIdx))} = ${quickExprToLatex(trimmed.slice(eqIdx + 1))}`;
  }

  // Parallel `||`
  if (trimmed.includes('||')) {
    const par = trimmed.split('||').map((p) => quickExprToLatex(p.trim()));
    return par.join(' \\parallel ');
  }

  // Phasor `230 ∠ 30°` or `230 @ 30`
  const phM = trimmed.match(/^(.+?)\s*(?:∠|@)\s*(.+)$/);
  if (phM) {
    return `${quickExprToLatex(phM[1])}\\angle ${quickExprToLatex(phM[2].replace(/°/g, ''))}^{\\circ}`;
  }

  // Bare 2D matrix `[[...]]` with optional ^-1 or ^T
  const matM = trimmed.match(/^(\[\[[\s\S]*\]\])(?:\s*\^\s*(-1|T))?$/);
  if (matM) {
    const rows = splitTopLevel(matM[1].slice(1, -1))
      .map((r) => splitTopLevel(r.replace(/^\[|\]$/g, '')).map(quickExprToLatex).join(' & '))
      .join(' \\\\ ');
    const suf = matM[2] ? `^{${matM[2]}}` : '';
    return `\\begin{bmatrix}${rows}\\end{bmatrix}${suf}`;
  }

  // Match balanced top-level calls for common math constructs
  const callMatch = trimmed.match(/^([A-Za-z_]\w*)\(([\s\S]*)\)$/);
  if (callMatch) {
    let depth = 0,
      balanced = true;
    const inner = callMatch[2];
    for (let i = 0; i < inner.length; i++) {
      if (inner[i] === '(') depth++;
      else if (inner[i] === ')') {
        depth--;
        if (depth < 0) {
          balanced = false;
          break;
        }
      }
    }
    if (balanced && depth === 0) {
      const fn = callMatch[1];
      const args = splitTopLevel(inner);
      if (fn === 'integrate' && args.length === 2) {
        const bound = args[1].match(/^\((.*)\)$/);
        if (bound) {
          const b = splitTopLevel(bound[1]);
          if (b.length === 3) {
            return `\\int_{${quickExprToLatex(b[1])}}^{${quickExprToLatex(b[2])}} ${quickExprToLatex(args[0])}\\,d${quickExprToLatex(b[0])}`;
          }
        }
        return `\\int ${quickExprToLatex(args[0])}\\,d${quickExprToLatex(args[1])}`;
      }
      if (fn === 'diff' && args.length >= 2) {
        const order = args[2] ? `^{${quickExprToLatex(args[2])}}` : '';
        return `\\frac{d${order}}{d${quickExprToLatex(args[1])}${order}}\\left(${quickExprToLatex(args[0])}\\right)`;
      }
      if (fn === 'limit' && args.length >= 3) {
        return `\\lim_{${quickExprToLatex(args[1])} \\to ${quickExprToLatex(args[2])}} ${quickExprToLatex(args[0])}`;
      }
      if ((fn === 'summation' || fn === 'product') && args.length === 2) {
        const op = fn === 'summation' ? '\\sum' : '\\prod';
        const bound = args[1].match(/^\((.*)\)$/);
        if (bound) {
          const b = splitTopLevel(bound[1]);
          if (b.length === 3) {
            return `${op}_{${quickExprToLatex(b[0])}=${quickExprToLatex(b[1])}}^{${quickExprToLatex(b[2])}} ${quickExprToLatex(args[0])}`;
          }
        }
      }
      if (fn === 'sqrt' && args.length === 1) return `\\sqrt{${quickExprToLatex(args[0])}}`;
      if ((fn === 'abs' || fn === 'Abs') && args.length === 1) return `\\left|${quickExprToLatex(args[0])}\\right|`;
      if (fn === 'Eq' && args.length === 2) return `${quickExprToLatex(args[0])} = ${quickExprToLatex(args[1])}`;
      if (fn === 'parallel' && args.length >= 2) return args.map(quickExprToLatex).join(' \\parallel ');
      if (fn === 'phasor' && args.length === 2)
        return `${quickExprToLatex(args[0])}\\angle ${quickExprToLatex(args[1])}^{\\circ}`;
      if (fn === 'laplace' && args.length >= 1)
        return `\\mathcal{L}\\left\\{${quickExprToLatex(args[0])}\\right\\}(${args[2] ? quickExprToLatex(args[2]) : 's'})`;
      if (fn === 'ilaplace' && args.length >= 1)
        return `\\mathcal{L}^{-1}\\left\\{${quickExprToLatex(args[0])}\\right\\}(${args[2] ? quickExprToLatex(args[2]) : 't'})`;
      if (fn === 'to' && args.length === 2)
        return `\\left[${quickExprToLatex(args[0])}\\right]_{${quickExprToLatex(args[1])}}`;
      if (fn === 'inv' && args.length === 1) return `${quickExprToLatex(args[0])}^{-1}`;
      if (fn === 'Matrix' && args.length === 1 && args[0].startsWith('[[') && args[0].endsWith(']]')) {
        const rows = splitTopLevel(args[0].slice(1, -1))
          .map((r) => splitTopLevel(r.replace(/^\[|\]$/g, '')).map(quickExprToLatex).join(' & '))
          .join(' \\\\ ');
        return `\\begin{bmatrix}${rows}\\end{bmatrix}`;
      }
    }
  }

  // Clean lightweight token replacement for arbitrary expressions while typing
  const atoms = trimmed
    .replaceAll('**', '^')
    .replaceAll('×', '*')
    .replaceAll('÷', '/')
    .replaceAll('−', '-')
    .replaceAll('π', 'pi')
    .replaceAll('∞', 'oo')
    .replaceAll('kΩ', 'kOhm')
    .replaceAll('MΩ', 'MOhm')
    .replaceAll('mΩ', 'mOhm')
    .replaceAll('Ω', 'ohm')
    .replaceAll('µ', 'u')
    .replaceAll('μ', 'u')
    .replace(/\|([^|]+)\|/g, '\\left|$1\\right|');

  // Convert simple top-level division a/b into \frac{a}{b}
  let slashDepth = 0,
    slashIdx = -1;
  for (let i = 0; i < atoms.length; i++) {
    const ch = atoms[i];
    if (ch === '(' || ch === '[') slashDepth++;
    else if (ch === ')' || ch === ']') slashDepth = Math.max(0, slashDepth - 1);
    else if (ch === '/' && slashDepth === 0) {
      slashIdx = i;
      break;
    }
  }
  if (slashIdx > 0 && slashIdx < atoms.length - 1) {
    const lhs = atoms.slice(0, slashIdx).trim();
    const rhs = atoms.slice(slashIdx + 1).trim();
    const stripParens = (s) => {
      if (!(s.startsWith('(') && s.endsWith(')'))) return s;
      let d = 0;
      for (let i = 0; i < s.length - 1; i++) {
        if (s[i] === '(') d++;
        else if (s[i] === ')') d--;
        if (d === 0) return s;
      }
      return s.slice(1, -1);
    };
    if (!/[+-]/.test(lhs.replace(/\([^)]*\)/g, '')) && !/[+-]/.test(rhs.replace(/\([^)]*\)/g, ''))) {
      return `\\frac{${quickExprToLatex(stripParens(lhs))}}{${quickExprToLatex(stripParens(rhs))}}`;
    }
  }

  const SHORT_PREVIEW = {
    V: '\\text{V}',
    A: '\\text{A}',
    W: '\\text{W}',
    J: '\\text{J}',
    N: '\\text{N}',
    s: '\\text{s}',
    h: '\\text{h}',
  };
  let out = atoms
    .replace(/°/g, '^{\\circ}')
    .replace(/(\d+(?:\.\d+)?)([A-Za-z]+)\b|\b([A-Za-z])_([A-Za-z0-9]+)\b|(?<![\\A-Za-z_])([A-Za-z]+)\b/g, (full, num, numUnit, subBase, subTail, word) => {
      if (num !== undefined) {
        const mapped = PREVIEW_UNITS[numUnit] || SHORT_PREVIEW[numUnit];
        return mapped ? `${num}\\,${mapped}` : `${num}${numUnit}`;
      }
      if (subBase !== undefined) return `${subBase}_{${subTail}}`;
      if (word !== undefined) {
        if (/^(sin|cos|tan|cot|sec|csc|sinh|cosh|tanh|ln|log|exp|det)$/.test(word)) return `\\${word}`;
        return PREVIEW_UNITS[word] || (word.length > 2 ? `\\text{${word}}` : word);
      }
      return full;
    })
    .replace(/\^([A-Za-z0-9-]+)/g, '^{$1}')
    .replace(/\s*\*\s*(\\(?:Omega|text|mu|pi))/g, '\\,$1')
    .replace(/\s*\*\s*/g, ' \\cdot ');
  return out;
}

export function previewSourceSvg(source) {
  if (!source || !source.trim()) return '';
  try {
    const tex = quickExprToLatex(source);
    const rendered = renderTex(tex, 440, 0.0175);
    return rendered.markup;
  } catch {
    return '';
  }
}
