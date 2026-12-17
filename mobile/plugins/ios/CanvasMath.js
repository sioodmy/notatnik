/* global loadPyodide, canvasMathAssets, canvasMathLock, canvasMathSource */
'use strict';

// WebKit does not fetch file: URLs from WASM. Serve only the assets that were
// embedded at build time, without an HTTP listener or runtime CDN dependency.
globalThis.fetch = async input => {
  const name = new URL(typeof input === 'string' || input instanceof URL ? input : input.url).pathname.split('/').pop();
  const encoded = Object.hasOwn(canvasMathAssets, name) ? canvasMathAssets[name] : undefined;
  if (!encoded) return new Response(null, { status: 404 });
  const raw = atob(encoded);
  const bytes = Uint8Array.from(raw, value => value.charCodeAt(0));
  return new Response(bytes, { headers: {
    'Content-Type': name.endsWith('.wasm') ? 'application/wasm' : 'application/octet-stream',
  } });
};

const baseURL = 'https://canvas-math.invalid/';
let mathRuntime;

async function startMath() {
  const runtime = await loadPyodide({
    indexURL: baseURL,
    packageBaseUrl: baseURL,
    lockFileContents: canvasMathLock,
    stdout: () => undefined,
    stderr: () => undefined,
  });
  await runtime.loadPackage(['sympy'], { checkIntegrity: true });

  runtime.FS.mkdir('/canvas');
  runtime.FS.mkdir('/canvas/ocr_data');
  for (const [file, text] of Object.entries(canvasMathSource)) {
    if (file.endsWith('.py')) runtime.FS.writeFile('/canvas/' + file, text, { encoding: 'utf8' });
    else runtime.FS.writeFile('/canvas/' + file, Uint8Array.from(atob(text), value => value.charCodeAt(0)));
  }
  runtime.runPython(`
import sys
import json
sys.path.insert(0, "/canvas")
from math_engine import calculate_scoped
from latex_to_math import classify_and_parse
from polish_ocr import correct_polish

def run_canvas(source):
    request = json.loads(source)
    mode = request.get("mode")
    if mode == "polish":
        result = correct_polish(request["text"])
    elif mode == "ocr":
        result = classify_and_parse(request["text"], request["formula"], existing_formulas=request.get("definitions", []))
    else:
        result = calculate_scoped(request["groups"])
    return json.dumps(result, ensure_ascii=False)
`);
  for (const key of Object.keys(canvasMathAssets)) delete canvasMathAssets[key];
  return runtime;
}

globalThis.evaluateCanvasMath = async source => {
  mathRuntime ??= startMath();
  const runtime = await mathRuntime;
  const run = runtime.globals.get('run_canvas');
  try {
    return run(source);
  } finally {
    run.destroy();
  }
};
