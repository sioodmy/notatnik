// Exercise the packaged UI through Chromium's input pipeline inside a real Qt
// window. Run on a private X display, e.g. xvfb-run -a node test_window.mjs.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';
import { once } from 'node:events';
import net from 'node:net';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const server = net.createServer().listen(0, '127.0.0.1');
await once(server, 'listening');
const port = server.address().port;
await new Promise((resolve) => server.close(resolve));

async function until(test, what, timeout = 25000) {
  const end = Date.now() + timeout;
  do {
    const value = await test();
    if (value) return value;
    await delay(80);
  } while (Date.now() < end);
  throw Error('Timed out: ' + what);
}

async function windowTest(document, readOnly, run) {
  const binary = process.env.SHEET_TEST_BINARY;
  const child = spawn(
    binary || process.env.NOTATNIK_SHEET_PYTHON || 'python3',
    binary ? [] : [fileURLToPath(new URL('host.py', import.meta.url))],
    {
      stdio: ['pipe', 'pipe', 'inherit'],
      env: {
        ...process.env,
        QT_QPA_PLATFORM: 'xcb',
        QTWEBENGINE_REMOTE_DEBUGGING: '127.0.0.1:' + port,
        QTWEBENGINE_CHROMIUM_FLAGS: '--disable-gpu',
      },
    },
  );
  const packets = [];
  const stdout = createInterface({ input: child.stdout });
  stdout.on('line', (line) => {
    if (line !== 'ready') packets.push(JSON.parse(line));
  });
  const exit = once(child, 'exit');
  child.stdin.write(
    JSON.stringify({
      title: 'Zadanie RLC',
      document,
      readOnly,
      language: 'pl',
      byteLimit: 24 * 1024 * 1024,
      guardVault: false,
    }) + '\n',
  );
  let socket;
  try {
    const url = await until(async () => {
      if (child.exitCode !== null) throw Error('Sheet exited: ' + child.exitCode);
      try {
        const response = await fetch('http://127.0.0.1:' + port + '/json/list');
        return (await response.json())[0]?.webSocketDebuggerUrl;
      } catch {
        return false;
      }
    }, 'sheet window');
    socket = new WebSocket(url);
    await once(socket, 'open');
    let next = 0;
    const awaiting = new Map();
    socket.onmessage = ({ data }) => {
      const packet = JSON.parse(data),
        task = awaiting.get(packet.id);
      if (!task) return;
      awaiting.delete(packet.id);
      if (packet.error) task.reject(Error(packet.error.message));
      else task.resolve(packet.result);
    };
    function send(method, params = {}) {
      return new Promise((resolve, reject) => {
        awaiting.set(++next, { resolve, reject });
        socket.send(JSON.stringify({ id: next, method, params }));
      });
    }
    const evaluate = async (expression) => {
      const result = await send('Runtime.evaluate', {
        expression,
        returnByValue: true,
        awaitPromise: true,
      });
      if (result.exceptionDetails)
        throw Error(result.exceptionDetails.exception?.description || expression);
      return result.result.value;
    };
    await until(() => evaluate("!!document.querySelector('#done:enabled')"), 'editor ready');
    await run({ evaluate, send, packets });
    await evaluate("document.querySelector('#done').click()");
    const output = await until(() => packets.find((packet) => !packet.checkpoint), 'final scene');
    assert.equal(output.error, undefined);
    return output;
  } finally {
    socket?.close();
    stdout.close();
    child.kill();
    await exit;
  }
}

async function click(evaluate, text) {
  await until(
    () =>
      evaluate(
        `(()=>{const b=[...document.querySelectorAll('button')].find(e=>e.offsetWidth && (e.getAttribute('aria-label')===${JSON.stringify(text)} || e.textContent.trim()===${JSON.stringify(text)}));if(!b)return false;b.click();return true;})()`,
      ),
    text,
  );
}

async function drawPenStroke(send, x0, y0, x1, y1, opts = {}) {
  const steps = opts.steps || 12;
  const pen = {
    pointerType: 'pen',
    tiltX: opts.tiltX ?? 30,
    tiltY: opts.tiltY ?? -10,
    button: opts.button || 'left',
    clickCount: 1,
  };
  const buttons = opts.buttons ?? (pen.button === 'right' ? 2 : 1);
  await send('Input.dispatchMouseEvent', {
    ...pen,
    type: 'mousePressed',
    x: x0,
    y: y0,
    buttons,
    force: 0.15,
  });
  for (let i = 1; i <= steps; i++) {
    const f = i / steps;
    await send('Input.dispatchMouseEvent', {
      ...pen,
      type: 'mouseMoved',
      x: x0 + (x1 - x0) * f,
      y: y0 + (y1 - y0) * f,
      buttons,
      force: 0.12 + f * 0.78,
    });
  }
  await send('Input.dispatchMouseEvent', {
    ...pen,
    type: 'mouseReleased',
    x: x1,
    y: y1,
    buttons: 0,
  });
  await delay(80);
}

async function pressKey(send, key, code, modifiers = 0, windowsVirtualKeyCode = undefined) {
  await send('Input.dispatchKeyEvent', {
    type: 'keyDown',
    key,
    code,
    modifiers,
    ...(windowsVirtualKeyCode ? { windowsVirtualKeyCode } : {}),
  });
  await send('Input.dispatchKeyEvent', {
    type: 'keyUp',
    key,
    code,
    modifiers,
    ...(windowsVirtualKeyCode ? { windowsVirtualKeyCode } : {}),
  });
  await delay(100);
}

const shotDir = process.env.SHEET_SCREENSHOT_DIR;

const saved = await windowTest(null, false, async ({ evaluate, send, packets }) => {
  // 1. Zero-popup inline on-canvas math workflow with natural WolframAlpha syntax + Shift+Enter chaining!
  assert.equal(await evaluate("!!document.querySelector('dialog')"), false, 'must not have a modal dialog');
  // Icon-only dock: no redundant text labels on icon buttons
  assert.equal(
    await evaluate("[...document.querySelectorAll('.dock nav button')].every(b => b.textContent.trim().length <= 2)"),
    true,
    'dock buttons should be icon-only (less is more)',
  );

  await click(evaluate, 'Matematyka');
  await until(() => evaluate("!!document.querySelector('.inline-math input')"), 'inline math open');
  await evaluate("document.querySelector('.inline-math input').focus()");
  await send('Input.insertText', { text: 'R = 4 kOhm' });
  await delay(80);
  // Shift+Enter commits `R = 4 kOhm` AND opens the next inline line directly underneath!
  await pressKey(send, 'Enter', 'Enter', 8 /* Shift */, 13);
  await until(() => evaluate("document.querySelector('.inline-math input')?.value === ''"), 'chained line 2');

  await send('Input.insertText', { text: 'U = 12 V' });
  await pressKey(send, 'Enter', 'Enter', 8 /* Shift */, 13);
  await until(() => evaluate("document.querySelector('.inline-math input')?.value === ''"), 'chained line 3');

  // Verify previously defined variables show as clickable pills AND live preview works right on canvas!
  await send('Input.insertText', { text: 'U = I * R' });
  await delay(120);
  const inlineCheck = await evaluate(
    "({ hasPreview: !!document.querySelector('.inline-preview svg'), defsCount: document.querySelectorAll('.inline-defs button').length })",
  );
  assert(inlineCheck.hasPreview, 'expected live MathJax SVG preview inline on paper');
  assert(inlineCheck.defsCount >= 2, 'expected R and U in inline defs bar');
  if (shotDir) {
    const shot = await send('Page.captureScreenshot', { format: 'png' });
    await writeFile(`${shotDir}/sheet-inline-math.png`, Buffer.from(shot.data, 'base64'));
  }
  await pressKey(send, 'Enter', 'Enter', 8 /* Shift */, 13);
  await until(() => evaluate("document.querySelector('.inline-math input')?.value === ''"), 'chained line 4');

  // Natural equation solving + natural integral
  await send('Input.insertText', { text: 'x^2 - 5x + 6 = 0' });
  await pressKey(send, 'Enter', 'Enter', 8 /* Shift */, 13);
  await until(() => evaluate("document.querySelector('.inline-math input')?.value === ''"), 'chained line 5');

  await send('Input.insertText', { text: 'int_0^3 x^2 dx' });
  await pressKey(send, 'Enter', 'Enter', 0, 13); // plain Enter finishes inline math!
  await until(() => evaluate("!document.querySelector('.inline-math')"), 'inline math closed');

  // 2. Paste image via clipboard event
  const bounds = await evaluate("document.querySelector('.paper').getBoundingClientRect().toJSON()");
  const x = bounds.x + bounds.width * 0.25,
    y = bounds.y + bounds.height * 0.62;
  await evaluate(`(async()=>{const c=document.createElement('canvas');c.width=32;c.height=32;
    const ctx=c.getContext('2d');ctx.fillStyle='#ff7000';ctx.fillRect(0,0,32,32);
    const blob=await new Promise(r=>c.toBlob(r));const clipboard=new DataTransfer();
    clipboard.items.add(new File([blob],'test.png',{type:'image/png'}));
    document.dispatchEvent(new ClipboardEvent('paste',{clipboardData:clipboard,bubbles:true}));})()`);
  await delay(250);

  // 3. Draw two stylus pen strokes with real hardware pressure & tilt on page 1
  await click(evaluate, 'Pióro');
  await drawPenStroke(send, x, y, x + 220, y, { steps: 14, tiltX: 30, tiltY: -10 });
  await drawPenStroke(send, x, y + 60, x + 180, y + 70, { steps: 12, tiltX: 15, tiltY: 5 });

  // 4. Test Undo (Ctrl+Z right after stylus stroke!) & Redo (dock button + Ctrl+Y)
  assert.equal(
    await evaluate("!document.querySelector('button[aria-label=\"Cofnij\"]').disabled"),
    true,
    'Undo button should be enabled after strokes',
  );
  await pressKey(send, 'z', 'KeyZ', 2); // Ctrl+Z -> undo stroke 2
  assert.equal(
    await evaluate("!document.querySelector('button[aria-label=\"Ponów\"]').disabled"),
    true,
    'Redo button should be enabled after Undo',
  );
  await evaluate("document.querySelector('button[aria-label=\"Ponów\"]').click()");
  await delay(100);
  await evaluate("document.querySelector('button[aria-label=\"Cofnij\"]').click()");
  await delay(100);
  await pressKey(send, 'y', 'KeyY', 2); // Ctrl+Y -> redo stroke 2
  await delay(100);

  // 5. Test Rnote Precision Split-Path Eraser across middle of Stroke #1, then Undo & Redo!
  await click(evaluate, 'Gumka');
  await click(evaluate, 'Gumka'); // open eraser popover
  await click(evaluate, 'Precyzyjna');
  await pressKey(send, 'Escape', 'Escape', 0, 27); // Escape closes popover reliably!
  await until(() => evaluate("!document.querySelector('.palette')"), 'eraser palette closed');
  await drawPenStroke(send, x + 110, y - 35, x + 110, y + 35, { steps: 10 });
  await pressKey(send, 'z', 'KeyZ', 2); // undo split -> restores intact stroke 1
  await delay(80);
  await pressKey(send, 'z', 'KeyZ', 2 | 8); // Ctrl+Shift+Z -> reapplies split!

  // 6. Switch eraser back to whole-stroke mode, then test Stylus Barrel-Button Stroke Eraser while Pióro is active
  await click(evaluate, 'Gumka'); // open eraser popover (Gumka is still active after Esc!)
  await click(evaluate, 'Całe kreski');
  await pressKey(send, 'Escape', 'Escape', 0, 27);
  await click(evaluate, 'Pióro');
  await click(evaluate, 'Pióro'); // open pen popover
  await evaluate("document.querySelector('.palette .colors button[aria-label]')?.click()");
  if (shotDir) {
    const shot = await send('Page.captureScreenshot', { format: 'png' });
    await writeFile(`${shotDir}/sheet-popover.png`, Buffer.from(shot.data, 'base64'));
  }
  await pressKey(send, 'Escape', 'Escape', 0, 27);
  await until(() => evaluate("!document.querySelector('.palette')"), 'pen palette closed');
  await drawPenStroke(send, x + 90, y + 40, x + 90, y + 95, {
    button: 'right',
    buttons: 2,
    steps: 8,
  });

  if (shotDir) {
    const shot = await send('Page.captureScreenshot', { format: 'png' });
    await writeFile(`${shotDir}/sheet-main.png`, Buffer.from(shot.data, 'base64'));
  }

  // 7. Scroll to page 2 and draw another pen stroke (verifies infinite vertical scroll + multi-page export)
  await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY: 1800 });
  await delay(250);
  await drawPenStroke(send, x, y, x + 120, y + 40, { steps: 10, tiltX: 30, tiltY: -10 });
  await until(() => packets.some((p) => p.checkpoint && p.files.length >= 3), 'draft checkpoint');
});

const scene = JSON.parse(Buffer.from(saved.files[0].data, 'base64'));
assert.equal(scene.paper, 'dots');
assert(scene.elements.some((el) => el.customData?.signature?.includes('3*milliampere')));
assert(scene.elements.some((el) => el.customData?.signature?.includes('"value":"2, 3"')));
assert(scene.elements.some((el) => el.customData?.signature?.includes('"value":"9"')));
assert(Object.values(scene.files).some((file) => file.mimeType === 'image/png'));

const activeStrokes = scene.elements.filter((el) => el.type === 'freedraw' && !el.isDeleted);
assert.equal(
  activeStrokes.length,
  3,
  `expected 3 surviving strokes (2 split halves + 1 page-2 stroke), got ${activeStrokes.length}`,
);
const page2Stroke = activeStrokes.find((s) => s.y > 1000);
assert(page2Stroke, 'expected stroke on page 2');
assert(page2Stroke.pressures.some((p) => p < 0.3) && page2Stroke.pressures.some((p) => p > 0.7));
assert(page2Stroke.customData.tilt.some(([tx, ty]) => tx === 30 && ty === -10));
assert(page2Stroke.lastCommittedPoint, 'expected lastCommittedPoint on committed pen stroke');

assert(saved.files.length >= 3 && saved.files[1].page === 0 && saved.files.at(-1).page > 0);
for (const page of saved.files.slice(1))
  assert.equal(Buffer.from(page.data, 'base64').readUInt16BE(0), 0xffd8);

const oldCard = scene.elements.find((el) => el.customData?.formula);
const oldFile = scene.files[oldCard.fileId];
const [svgType, svgBytes] = oldFile.dataURL.split(',');
const legacyStrip = '<rect x="0.75" y="9" width="3.5" height="28" rx="1.75" fill="#b44635"/>';
const oldSvg = Buffer.from(svgBytes, 'base64').toString('utf8').replace('</svg>', legacyStrip + '</svg>');
oldFile.dataURL = svgType + ',' + Buffer.from(oldSvg).toString('base64');
const legacyDocument = Buffer.from(JSON.stringify(scene)).toString('base64');
const reopened = await windowTest(legacyDocument, true, async ({ evaluate }) => {
  assert(
    await evaluate("document.querySelector('header input').readOnly && !document.querySelector('.dock')"),
  );
  const svg = await evaluate(`atob(window.__sheetApi.getFiles()[${JSON.stringify(oldCard.fileId)}].dataURL.split(',')[1])`);
  assert(!svg.includes(legacyStrip), 'Opening an existing math card must remove the old accent strip');
});
assert.equal(reopened.files, undefined);
const migrated = await windowTest(legacyDocument, false, async () => {});
const migratedScene = JSON.parse(Buffer.from(migrated.files[0].data, 'base64'));
const migratedId = migratedScene.elements.find((el) => el.id === oldCard.id).fileId;
const migratedSvg = Buffer.from(migratedScene.files[migratedId].dataURL.split(',')[1], 'base64').toString('utf8');
assert(!migratedSvg.includes(legacyStrip), 'Saving an existing math card must refresh its stored image');

// Magic Pencil live handwriting conversion (deterministic mock backend, real Qt window + real SymPy)
process.env.NOTATNIK_OCR_MOCK = '1';
process.env.NOTATNIK_OCR_MOCK_TEXT = '/int_0^3 x^2 dx';
process.env.NOTATNIK_OCR_MOCK_DELAY_MS = '900';
const ocrSaved = await windowTest(null, false, async ({ evaluate, send }) => {
  const scene = () =>
    evaluate(`(()=>{const els=window.__sheetApi.getSceneElements().filter(e=>!e.isDeleted);
      return {ink: els.filter(e=>e.type==='freedraw').length, math: els.filter(e=>e.customData?.formula).map(e=>e.customData.formula)};})()`);
  const bounds = await evaluate("document.querySelector('.paper').getBoundingClientRect().toJSON()");
  const writeWord = async (x0, y0) => {
    for (let i = 0; i < 3; i++) {
      await drawPenStroke(send, x0 + i * 26, y0, x0 + i * 26 + 16, y0 + 24, { steps: 6 });
    }
  };

  // Select Magic Pencil: zero popup menu opens!
  await click(evaluate, 'Magiczny ołówek');
  assert.equal(await evaluate("!!document.querySelector('.palette')"), false, 'Magic Pencil must never open a popup');
  await until(() => evaluate("document.querySelector('.paper')?.dataset.magicMode === 'true'"), 'magic pencil active');

  // 0. Regular Pióro strokes are NEVER sent to OCR even after Magic Pencil warmed up the engine
  await click(evaluate, 'Pióro');
  await writeWord(bounds.x + 320, bounds.y + 120);
  await delay(2000);
  let s = await scene();
  assert.equal(s.ink, 3, 'regular pen strokes must stay ink');
  assert.equal(s.math.length, 0, 'regular pen strokes must never trigger OCR');

  // Switch back to Magic Pencil
  await click(evaluate, 'Magiczny ołówek');

  // 1. Esc interrupts an in-flight recognition and keeps the ink untouched
  await writeWord(bounds.x + 80, bounds.y + 120);
  await until(() => evaluate("!!document.querySelector('.magic-btn.busy')"), 'magic pencil scanning', 6000);
  await pressKey(send, 'Escape', 'Escape', 0, 27);
  await delay(1600);
  s = await scene();
  assert.equal(s.ink, 6, 'Esc must keep handwritten strokes');
  assert.equal(s.math.length, 0, 'Esc must prevent conversion');

  // 2. Fresh magic handwriting auto-converts into a live SymPy block after a pause
  await writeWord(bounds.x + 80, bounds.y + 260);
  await until(async () => (await scene()).math.length === 1, 'auto conversion', 12000);
  s = await scene();
  assert.equal(s.ink, 6, 'converted strokes replaced, regular + cancelled ones kept');
  assert.equal(s.math[0], 'int_0^3 x^2 dx');
  const svg = await evaluate(`(() => {
    const api = window.__sheetApi;
    const { fileId } = api.getSceneElements().find(e => e.customData?.formula);
    return atob(api.getFiles()[fileId].dataURL.split(',')[1]);
  })()`);
  assert.match(svg, /data-c="222B"/, 'The integral must be a MathJax glyph');
  assert.doesNotMatch(svg, /width="3\.5"/, 'The math card must have no accent strip');

  // 3. One Ctrl+Z restores all handwriting and removes the block, without re-converting
  await pressKey(send, 'z', 'KeyZ', 2);
  await delay(300);
  s = await scene();
  assert.equal(s.math.length, 0, 'undo removes OCR block');
  assert.equal(s.ink, 9, 'undo restores handwriting');
  await delay(3000);
  assert.equal((await scene()).math.length, 0, 'undone handwriting must not be re-converted');

  // 4. Esc during the quiet pause after writing cancels the queued conversion too
  await writeWord(bounds.x + 80, bounds.y + 400);
  await pressKey(send, 'Escape', 'Escape', 0, 27);
  await delay(2400);
  s = await scene();
  assert.equal(s.ink, 12, 'Esc during pause must keep new handwriting');
  assert.equal(s.math.length, 0, 'Esc during pause must prevent conversion');
});
const ocrScene = JSON.parse(Buffer.from(ocrSaved.files[0].data, 'base64'));
assert.equal(ocrScene.elements.filter((el) => el.type === 'freedraw' && !el.isDeleted).length, 12);

process.env.NOTATNIK_OCR_MOCK_TEXT = '/int';
await windowTest(null, false, async ({ evaluate, send }) => {
  await click(evaluate, 'Magiczny ołówek');
  await until(() => evaluate("document.querySelector('.paper')?.dataset.magicMode === 'true'"), 'magic pencil active');
  const { x, y } = await evaluate("document.querySelector('.paper').getBoundingClientRect().toJSON()");
  for (let i = 0; i < 3; i++) {
    await drawPenStroke(send, x + 80 + i * 26, y + 120, x + 96 + i * 26, y + 144, { steps: 6 });
  }
  await until(() => evaluate("document.querySelector('.ocr-toast')?.textContent.includes('Nie udało się odczytać wzoru')"), 'incomplete integral');
  const types = await evaluate("window.__sheetApi.getSceneElements().filter(e => !e.isDeleted).map(e => e.type)");
  assert.deepEqual(types, ['freedraw', 'freedraw', 'freedraw']);
  await delay(1900);
  assert.equal(await evaluate("!!document.querySelector('.magic-btn.busy')"), false);
});

// Nested markers TOC sidebar, Ctrl+K quick jump, persistence, and PDF drawer snip-to-canvas
const samplePdfB64 = Buffer.from(
  `%PDF-1.4
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >> endobj
4 0 obj << /Length 28 >> stream
0 0 1 rg 20 50 160 200 re f
endstream endobj
xref
0 5
0000000000 65535 f 
0000000009 00000 n 
0000000058 00000 n 
0000000115 00000 n 
0000000202 00000 n 
trailer << /Size 5 /Root 1 0 R >>
startxref
280
%%EOF`,
).toString('base64');

const markersSaved = await windowTest(null, false, async ({ evaluate, send }) => {
  // Open TOC sidebar and add root + nested marker
  await click(evaluate, 'Spis treści');
  await until(() => evaluate("!!document.querySelector('.toc-sidebar')"), 'TOC sidebar open');
  await evaluate("document.querySelector('.toc-add-root').click()");
  await until(() => evaluate("!!document.querySelector('.toc-edit-input')"), 'marker rename input');
  await send('Input.insertText', { text: 'Dział 1: Mechanika' });
  await pressKey(send, 'Enter', 'Enter', 0, 13);
  await until(() => evaluate("!document.querySelector('.toc-edit-input')"), 'marker committed');

  // Add nested child marker
  await evaluate("document.querySelector('.toc-row-actions button[aria-label^=\"Dodaj podznacznik\"]').click()");
  await until(() => evaluate("!!document.querySelector('.toc-edit-input')"), 'child rename input');
  await send('Input.insertText', { text: 'Zadanie 4' });
  await pressKey(send, 'Enter', 'Enter', 0, 13);
  await until(() => evaluate("!document.querySelector('.toc-edit-input')"), 'child committed');

  // Test Ctrl+K quick jump inside canvas
  await pressKey(send, 'k', 'KeyK', 2);
  await until(() => evaluate("!!document.querySelector('.quick-jump input')"), 'quick jump open');
  await send('Input.insertText', { text: 'Zadanie 4' });
  await delay(80);
  assert.equal(
    await evaluate("document.querySelector('.quick-jump-item')?.textContent.includes('Dział 1: Mechanika › Zadanie 4')"),
    true,
    'quick jump should show nested breadcrumb',
  );
  await pressKey(send, 'Enter', 'Enter', 0, 13);
  await until(() => evaluate("!document.querySelector('.quick-jump')"), 'quick jump closed');

  // Open PDF drawer, load in-memory PDF, select crop box, and paste onto canvas
  await click(evaluate, 'Lista zadań PDF');
  await until(() => evaluate("!!document.querySelector('.pdf-drawer')"), 'PDF drawer open');
  await evaluate(`(() => {
    const dt = new DataTransfer();
    const bin = Uint8Array.from(atob(${JSON.stringify(samplePdfB64)}), c => c.charCodeAt(0));
    dt.items.add(new File([bin], 'lista_zadan.pdf', { type: 'application/pdf' }));
    const ev = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt });
    document.querySelector('.pdf-drawer').dispatchEvent(ev);
  })()`);
  await until(() => evaluate("!!document.querySelector('.pdf-page-frame img')"), 'PDF page rendered', 10000);
  const frame = await evaluate("document.querySelector('.pdf-page-frame').getBoundingClientRect().toJSON()");
  await drawPenStroke(
    send,
    frame.x + frame.width * 0.15,
    frame.y + frame.height * 0.15,
    frame.x + frame.width * 0.8,
    frame.y + frame.height * 0.55,
    { steps: 6 },
  );
  await until(() => evaluate("!!document.querySelector('.pdf-snip-actions')"), 'PDF snip action bar');
  await click(evaluate, 'Wklej na kartkę');
  await until(
    () => evaluate("window.__sheetApi.getSceneElements().filter(e => !e.isDeleted && e.type === 'image').length === 1"),
    'pasted cropped PDF image onto canvas',
    8000,
  );
});
const markersScene = JSON.parse(Buffer.from(markersSaved.files[0].data, 'base64'));
assert.equal(markersScene.markers.length, 2, 'expected 2 persisted markers');
assert.equal(markersScene.markers[1].parentId, markersScene.markers[0].id, 'child marker should be nested under parent');
assert.equal(
  markersScene.elements.filter((el) => !el.isDeleted && el.type === 'image').length,
  1,
  'expected cropped PDF exercise image persisted on canvas',
);

console.log(
  'Inline zero-popup math, WolframAlpha syntax, equation solving, precision split eraser, barrel eraser, undo/redo, pasted image, pen samples, checkpoints, page previews, read-only reopen, Magic Pencil live conversion, nested markers TOC, Ctrl+K quick jump, and PDF snip-to-canvas passed.',
);
