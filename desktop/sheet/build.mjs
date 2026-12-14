import { build } from 'esbuild';
import { cp, mkdir } from 'node:fs/promises';

await mkdir('dist', { recursive: true });
await build({
  entryPoints: ['sheet.jsx'],
  banner: {
    js:
      "window.EXCALIDRAW_ASSET_PATH = new URL('./', location.href).href;" +
      "(() => {" +
      "const NativeFontFace = window.FontFace;" +
      "if (typeof NativeFontFace !== 'function') return;" +
      "window.FontFace = function FontFace(family, source, descriptors) {" +
      "if (typeof source === 'string') {" +
      "source = source.split(/,\\s*(?=url\\(|local\\()/).filter((part) => !/url\\(\\s*['\"]?https?:/i.test(part)).join(', ');" +
      "}" +
      "return new NativeFontFace(family, source, descriptors);" +
      "};" +
      "window.FontFace.prototype = NativeFontFace.prototype;" +
      "})();",
  },
  outfile: 'dist/app.js',
  bundle: true,
  minify: true,
  conditions: ['production'],
  define: { 'process.env.NODE_ENV': '"production"' },
  loader: { '.woff2': 'file', '.woff': 'file' },
  legalComments: 'eof',
});
await cp('node_modules/@excalidraw/excalidraw/dist/prod/fonts', 'dist/fonts', { recursive: true });
await cp('index.html', 'dist/index.html');
