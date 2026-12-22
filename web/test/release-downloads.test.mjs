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
const platformVersions = JSON.parse(readFileSync(new URL('../platform-versions.json', import.meta.url)));
const unix = platformVersions.unix || version;
const armCli = platformVersions.windowsArm64Cli || version;
test('current desktop and CLI release downloads resolve to exact versioned assets', async () => {
  const expected = [
    ...['Noyce-Setup.exe', 'Noyce-Setup-arm64.exe', `Noyce-win32-arm64-${version}.zip`, `Noyce-v${version}-windows-x64.zip`, `noyce-android-${version}.apk`, `SHA256SUMS-v${version}.txt`].map((name) => [name, version]),
    [`Noyce-v${armCli}-windows-arm64-cli.zip`, armCli],
    ...[`Noyce-${unix}-arm64.dmg`, `Noyce-${unix}-x64.dmg`, `Noyce-darwin-arm64-${unix}.zip`, `Noyce-darwin-x64-${unix}.zip`, `Noyce-linux-x64-${unix}.zip`, `noyce-desktop_${unix}_amd64.deb`, `noyce-v${unix}-linux-aarch64.tar.gz`, `noyce-v${unix}-linux-x86_64-musl.tar.gz`, `SHA256SUMS-v${unix}.txt`].map((name) => [name, unix]),
  ];
  for (const [name, release] of expected) {
    const response = await get(name);
    assert.equal(response.status, 302, name);
    assert.equal(response.headers.get('location'), `https://github.com/NoyceDev/noyce/releases/download/v${release}/${name}`);
  }
});
test('a platform still on its last release does not offer the current version', async () => {
  if (unix === version) return;
  assert.equal((await get(`Noyce-${version}-arm64.dmg`)).status, 404);
  assert.equal((await get(`noyce-v${version}-linux-x86_64.tar.gz`)).status, 404);
});
test('command-line archives of an older release stay available, for a desktop not updated yet', async () => {
  for (const name of ['noyce-v2.4.1-linux-aarch64.tar.gz', 'noyce-v2.4.1-linux-x86_64-musl.tar.gz', 'noyce-v2.4.1-darwin-aarch64.tar.gz', 'Noyce-v2.4.1-windows-x64.zip', 'Noyce-v2.4.1-windows-arm64-cli.zip']) {
    const response = await get(name);
    assert.equal(response.status, 302, name);
    assert.equal(response.headers.get('location'), `https://github.com/NoyceDev/noyce/releases/download/v2.4.1/${name}`);
  }
  for (const name of ['noyce-v2.4.1-linux-riscv.tar.gz', 'noyce-v2.4.1/../x-linux-aarch64.tar.gz', 'Noyce-2.4.1-arm64.dmg']) assert.equal((await get(name)).status, 404, name);
});
test('unknown versions and paths cannot become arbitrary redirects', async () => {
  for (const name of ['../noyce.exe', 'https://example.com', 'Gnomcode-v0.0.0-windows-x64.zip']) assert.equal((await get(name)).status, 404);
});
test('automatic updates fail closed until a signed manifest is available', async () => {
  const response = await get('latest.json');
  assert.equal(response.status, 503);
  assert.match(await response.text(), /automatic update/i);
});
