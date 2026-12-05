import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';
import ts from 'typescript';
const route = new URL('../app/downloads/[asset]/route.ts', import.meta.url);
const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url)));
const compiled = ts.transpileModule(readFileSync(route, 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, esModuleInterop: true } }).outputText;
const exported = {};
vm.runInNewContext(compiled, { exports: exported, require: createRequire(route), Response });
const get = asset => exported.GET(new Request('https://noyce.dev/downloads/' + asset), { params: Promise.resolve({ asset }) });
test('current desktop and CLI release downloads resolve to exact versioned assets', async () => {
  for (const name of ['Noyce-Setup.exe', `Noyce-v${version}-windows-x64.zip`, `Noyce-${version}-arm64.dmg`, `Noyce-${version}-x64.dmg`, `Noyce-darwin-arm64-${version}.zip`, `Noyce-darwin-x64-${version}.zip`, `Noyce-linux-x64-${version}.zip`, `noyce-desktop_${version}_amd64.deb`, `noyce-v${version}-linux-aarch64.tar.gz`, `noyce-v${version}-linux-x86_64-musl.tar.gz`, `Noyce-v${version}-windows-arm64-cli.zip`, `SHA256SUMS-v${version}.txt`]) {
    const response = await get(name);
    assert.equal(response.status, 302, name);
    assert.equal(response.headers.get('location'), `https://github.com/NoyceDev/noyce/releases/download/v${version}/${name}`);
  }
});
test('unknown versions and paths cannot become arbitrary redirects', async () => {
  for (const name of ['../noyce.exe', 'https://example.com', 'Gnomcode-v0.0.0-windows-x64.zip']) assert.equal((await get(name)).status, 404);
});
test('automatic updates fail closed until a signed manifest is available', async () => {
  const response = await get('latest.json');
  assert.equal(response.status, 503);
  assert.match(await response.text(), /automatic update/i);
});
