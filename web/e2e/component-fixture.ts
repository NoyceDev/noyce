import { createRequire } from 'node:module';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

/** Compile a real React component fixture without exposing test entry points in the product. */
export async function componentFixture(entry: string) {
  const root = path.resolve(__dirname, '../..');
  const require = createRequire(path.join(root, 'web/package.json'));
  const { webpack } = require('next/dist/compiled/webpack/bundle5')();
  const directory = await mkdtemp(path.join(tmpdir(), 'noyce-component-'));
  const compiler = webpack({
    mode: 'development', devtool: false, context: root,
    entry: path.resolve(__dirname, entry),
    output: { path: directory, filename: 'fixture.js' },
    resolve: { extensions: ['.tsx', '.ts', '.mjs', '.js'], modules: [path.join(root, 'web/node_modules'), 'node_modules'] },
    module: { rules: [{ test: /\.tsx?$/, exclude: /node_modules/, use: [{ loader: path.join(root, 'scripts/local-console-loader.cjs') }] }, { test: /\.css$/, type: 'asset/source' }] },
  });
  try {
    await new Promise<void>((resolve, reject) => compiler.run((error: Error | null, stats: { hasErrors(): boolean; toString(): string }) => {
      if (error || stats.hasErrors()) reject(error || new Error(stats.toString())); else resolve();
    }));
  } finally {
    await new Promise<void>((resolve) => compiler.close(resolve));
  }
  return { script: path.join(directory, 'fixture.js'), dispose: () => rm(directory, { recursive: true, force: true }) };
}
