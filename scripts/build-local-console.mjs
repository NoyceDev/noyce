import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

process.env.NODE_ENV = 'production';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const { webpack } = require(path.join(root, 'web/node_modules/next/dist/compiled/webpack/bundle5'))();
const terser = require(path.join(root, 'web/node_modules/next/dist/compiled/terser'));

// Builds the shared app (web/app-ui) that desktop, web and phone all load. `--app` is accepted
// for older scripts and changes nothing.
const outDir = path.join(root, 'crates/daemon/src');
const loaderPath = path.join(root, 'scripts/local-console-loader.cjs');
const outputs = [
  { name: 'app-ui', destination: path.join(outDir, 'app-ui.js') },
  { name: 'monaco-editor-worker', destination: path.join(root, 'web/public/vendor/monaco-editor-worker.js') },
];

const config = {
  context: root,
  mode: 'production',
  devtool: false,
  entry: {
    'app-ui': path.join(root, 'web/app-ui/main.tsx'),
    'monaco-editor-worker': path.join(root, 'web/node_modules/monaco-editor/esm/vs/editor/editor.worker.js'),
  },
  plugins: [
    new webpack.DefinePlugin({
      'process.env.NODE_ENV': JSON.stringify('production'),
      // web/lib/supabase reads these; empty falls back to its built-in public values.
      'process.env.NEXT_PUBLIC_SUPABASE_URL': JSON.stringify(process.env.NEXT_PUBLIC_SUPABASE_URL || ''),
      'process.env.NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY': JSON.stringify(process.env.NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY || ''),
    }),
  ],
  output: {
    path: outDir,
    filename: '[name].js',
    charset: true,
  },
  resolve: {
    extensions: ['.tsx', '.ts', '.mjs', '.js', '.json'],
    modules: [path.join(root, 'web/node_modules'), 'node_modules'],
    // Worktrees often link web/node_modules to another checkout. Following that link would put
    // paths outside root into the deterministic module ids and change the bundle.
    symlinks: false,
  },
  module: {
    // One file is embedded, so what the site loads later is part of it here.
    parser: { javascript: { dynamicImportMode: 'eager' } },
    rules: [
      {
        test: /\.tsx?$/,
        exclude: /node_modules/,
        use: [{ loader: loaderPath }],
      },
      {
        test: /\.css$/,
        type: 'asset/source',
      },
    ],
  },
  optimization: {
    nodeEnv: 'production',
    minimize: false,
    moduleIds: 'deterministic',
    chunkIds: 'deterministic',
    splitChunks: false,
    runtimeChunk: false,
  },
};

const compiler = webpack(config);
const memfs = new Map();
compiler.outputFileSystem = {
  mkdir(_p, optsOrCb, maybeCb) {
    const cb = typeof optsOrCb === 'function' ? optsOrCb : maybeCb;
    cb?.(null);
  },
  writeFile(filePath, data, optsOrCb, maybeCb) {
    const cb = typeof optsOrCb === 'function' ? optsOrCb : maybeCb;
    memfs.set(path.resolve(filePath), Buffer.isBuffer(data) ? data.toString('utf8') : String(data));
    cb?.(null);
  },
  stat(filePath, cb) {
    if (memfs.has(path.resolve(filePath))) cb(null, { isFile: () => true, isDirectory: () => false });
    else cb(Object.assign(new Error('ENOENT'), { code: 'ENOENT' }));
  },
  readFile(filePath, cb) {
    const v = memfs.get(path.resolve(filePath));
    if (v !== undefined) cb(null, Buffer.from(v, 'utf8'));
    else cb(Object.assign(new Error('ENOENT'), { code: 'ENOENT' }));
  },
  join: path.join,
};

await new Promise((resolve, reject) => {
  compiler.run((err, stats) => {
    if (err) return reject(err);
    const info = stats.toJson({ errors: true, warnings: false });
    if (stats.hasErrors()) {
      return reject(new Error(info.errors.map(e => e.message).join('\n')));
    }
    compiler.close(closeErr => (closeErr ? reject(closeErr) : resolve()));
  });
});

for (const output of outputs) {
  const fileName = `${output.name}.js`;
  const raw = memfs.get(path.resolve(outDir, fileName));
  assert.ok(raw && raw.length > 0, `Compiled ${fileName} must not be empty`);
  const minified = await terser.minify(raw, {
    compress: true,
    mangle: true,
    sourceMap: false,
    format: { ascii_only: true, comments: false },
  });
  assert.ok(minified.code && minified.code.length > 0, `Minified ${fileName} must not be empty`);
  const normalized = minified.code.replace(/\r\n/g, '\n').replace(/^\s*\/\/# sourceMappingURL=.*$/gm, '').trimEnd() + '\n';
  assert.doesNotMatch(normalized, /sourceMappingURL/i, 'Built bundles must never contain sourceMappingURL');
  if (process.argv.includes('--check')) {
    const existing = (await readFile(output.destination, 'utf8')).replace(/\r\n/g, '\n');
    assert.equal(existing, normalized, `Stale ${path.relative(root, output.destination)}; run node scripts/build-local-console.mjs`);
  } else {
    await writeFile(output.destination, normalized, 'utf8');
    console.log(`WROTE ${path.relative(root, output.destination)} (${normalized.length} bytes)`);
  }
}
// pdf.js, KaTeX and Mermaid come ready to use; Noyce serves them from /vendor, and the console loads
// each only when a file or a reply needs it.
const lf = async (file) => (await readFile(path.join(root, file), 'utf8')).replace(/\r\n/g, '\n');
const pdfjs = 'web/node_modules/pdfjs-dist';
const katex = 'web/node_modules/katex';
const mermaid = 'web/node_modules/mermaid';
const vendor = [
  ['pdf.min.mjs', await lf(`${pdfjs}/legacy/build/pdf.min.mjs`)],
  ['pdf.worker.min.mjs', await lf(`${pdfjs}/legacy/build/pdf.worker.min.mjs`)],
  ['PDFJS-LICENSE.txt', await lf(`${pdfjs}/LICENSE`)],
  ['katex.min.js', await lf(`${katex}/dist/katex.min.js`)],
  // The fonts go into the style sheet, so a formula needs no further files (woff2 only).
  ['katex.min.css', (await lf(`${katex}/dist/katex.min.css`)).replace(/src:url\(fonts\/([\w-]+)\.woff2\) format\("woff2"\)[^;}]*/g,
    (_, name) => `src:url(data:font/woff2;base64,${readFileSync(path.join(root, katex, 'dist/fonts', `${name}.woff2`)).toString('base64')}) format("woff2")`)],
  ['KATEX-LICENSE.txt', await lf(`${katex}/LICENSE`)],
  // Mermaid runs in a worker: its own file, then Noyce's few lines that take a diagram and answer.
  ['mermaid-worker.js', `${(await lf(`${mermaid}/dist/mermaid.min.js`)).trimEnd()}\n${await lf('scripts/mermaid-worker-shim.js')}`],
  ['MERMAID-LICENSE.txt', `${await lf(`${mermaid}/LICENSE`)}\n${await lf(`${mermaid}/THIRD_PARTY_NOTICES`)}\n${await lf('web/node_modules/@mermaid-js/core/THIRD_PARTY_NOTICES')}`],
];
assert.doesNotMatch(vendor.find(([name]) => name === 'katex.min.css')[1], /url\(fonts\//, 'Every KaTeX font must be inside the style sheet');
for (const [to, text] of vendor) {
  const destination = path.join(root, 'web/public/vendor', to);
  if (process.argv.includes('--check')) assert.equal((await readFile(destination, 'utf8')).replace(/\r\n/g, '\n'), text, `Stale ${path.relative(root, destination)}; run node scripts/build-local-console.mjs`);
  else await writeFile(destination, text, 'utf8');
}
if (process.argv.includes('--check')) {
  console.log('PASS: local console, Monaco worker and vendor files match their sources');
}
