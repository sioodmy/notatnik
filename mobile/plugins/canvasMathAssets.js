const fs = require('node:fs/promises');
const path = require('node:path');
const { createHash } = require('node:crypto');

const wheels = {
  sympy: {
    name: 'sympy-1.14.0-py3-none-any.whl',
    url: 'https://files.pythonhosted.org/packages/a2/09/77d55d46fd61b4a135c444fc97158ef34a095e5681d0a6c10b75bf356191/sympy-1.14.0-py3-none-any.whl',
    sha256: 'e091cc3e99d2141a0ba2847328f5479b05d94a6635cb96148ccb3f34671bd8f5',
    version: '1.14.0',
  },
  mpmath: {
    name: 'mpmath-1.3.0-py3-none-any.whl',
    url: 'https://files.pythonhosted.org/packages/43/e3/7d92a15f894aa0c9c4b49b8ee9ac9850d6e63b03c9c32c0367a13ae62209/mpmath-1.3.0-py3-none-any.whl',
    sha256: 'a0b2b9fe80bbcd81a6647ff13108738cfb482d481d826cc0e02f5b35e5c88d2c',
    version: '1.3.0',
  },
};

const sha = data => createHash('sha256').update(data).digest('hex');

async function cachedWheel(directory, wheel) {
  const target = path.join(directory, wheel.name);
  const current = await fs.readFile(target).catch(() => undefined);
  if (current && sha(current) === wheel.sha256) return current;

  let lastError;
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      const response = await fetch(wheel.url, { signal: AbortSignal.timeout(30_000) });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const bytes = Buffer.from(await response.arrayBuffer());
      if (sha(bytes) !== wheel.sha256) throw new Error('SHA-256 mismatch');
      const temporary = `${target}.${process.pid}.part`;
      await fs.writeFile(temporary, bytes);
      await fs.rename(temporary, target);
      return bytes;
    } catch (error) {
      lastError = error;
    }
  }
  throw new Error(`Could not package canvas math dependency ${wheel.name}`, { cause: lastError });
}

module.exports = async function buildCanvasMathAssets(destination) {
  const pyodide = path.dirname(require.resolve('pyodide/package.json'));
  const desktop = path.resolve(__dirname, '..', '..', 'desktop', 'sheet');
  const cache = path.join(path.dirname(pyodide), '.cache', 'notatnik', 'canvas-math');
  await Promise.all([fs.mkdir(destination, { recursive: true }), fs.mkdir(cache, { recursive: true })]);
  const lock = JSON.parse(await fs.readFile(path.join(pyodide, 'pyodide-lock.json'), 'utf8'));
  const wasmFiles = ['pyodide.asm.wasm', 'python_stdlib.zip'];
  const sources = ['math_engine.py', 'latex_to_math.py', 'polish_ocr.py', 'ocr_data/kwjp-words.tsv.gz'];

  const binaries = Object.fromEntries(await Promise.all(wasmFiles.map(async file =>
    [file, (await fs.readFile(path.join(pyodide, file))).toString('base64')])));
  const python = Object.fromEntries(await Promise.all(sources.map(async file =>
    [file, (await fs.readFile(path.join(desktop, file))).toString(file.endsWith('.py') ? 'utf8' : 'base64')])));
  const packages = Object.fromEntries(await Promise.all(Object.entries(wheels).map(async ([name, wheel]) => {
    binaries[wheel.name] = (await cachedWheel(cache, wheel)).toString('base64');
    return [name, { ...lock.packages[name], file_name: wheel.name, version: wheel.version, sha256: wheel.sha256 }];
  })));

  const payload = `const canvasMathAssets = ${JSON.stringify(binaries)};\n`
    + `const canvasMathSource = ${JSON.stringify(python)};\n`
    + `const canvasMathLock = ${JSON.stringify({ ...lock, packages })};\n`;
  await Promise.all([
    fs.writeFile(path.join(destination, 'payload.js'), payload),
    ...['pyodide.js', 'pyodide.asm.js'].map(file => fs.copyFile(path.join(pyodide, file), path.join(destination, file))),
    ...['CanvasMath.html', 'CanvasMath.js'].map(file =>
      fs.copyFile(path.join(__dirname, 'ios', file), path.join(destination, file))),
    fs.copyFile(path.join(desktop, 'ocr_data', 'README.md'), path.join(destination, 'Dictionary-attribution.md')),
  ]);
};
