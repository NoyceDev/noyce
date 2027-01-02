// What /downloads answers, and that the host answers it from its routing table and its files: no
// request for an installer, an archive or the update manifest runs code.
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import nextConfig from '../next.config.mjs';
import { assertUpdateManifest, downloadRedirects } from '../static-downloads.mjs';

const require = createRequire(import.meta.url);
// How Next matches a redirect's `source` and fills in its `destination`.
const { getPathMatch } = require('next/dist/shared/lib/router/utils/path-match.js');
const { prepareDestination } = require('next/dist/shared/lib/router/utils/prepare-destination.js');
const { getRedirectStatus } = require('next/dist/lib/redirect-status.js');
const { PHASE_PRODUCTION_BUILD, PHASE_PRODUCTION_SERVER } = require('next/constants.js');

const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url)));
const platformVersions = JSON.parse(readFileSync(new URL('../platform-versions.json', import.meta.url)));
const unix = platformVersions.unix || version;
const armCli = platformVersions.windowsArm64Cli || version;
const site = nextConfig(PHASE_PRODUCTION_SERVER);
const redirects = await site.redirects();
const everywhere = downloadRedirects({ served: () => false });

/** Where noyce.dev sends `path`: the first redirect that matches, or undefined when none does. */
function redirect(path, rules = redirects) {
  for (const rule of rules) {
    if (rule.has) continue; // the old host's rule
    const params = getPathMatch(rule.source, { removeUnnamedParams: true, strict: true, sensitive: false })(path);
    if (!params) continue;
    const { parsedDestination: to } = prepareDestination({ appendParamsToQuery: false, destination: rule.destination, params, query: {} });
    return { status: getRedirectStatus(rule), location: to.protocol ? `${to.protocol}//${to.hostname}${to.pathname}` : to.pathname };
  }
  return undefined;
}
const get = (asset, rules) => redirect(`/downloads/${asset}`, rules);
const released = (name, release) => ({ status: 302, location: `https://github.com/NoyceDev/noyce/releases/download/v${release}/${name}` });

test('current desktop and CLI release downloads resolve to exact versioned assets', () => {
  const expected = [
    ...['Noyce-Setup.exe', 'Noyce-Setup-arm64.exe', `Noyce-win32-arm64-${version}.zip`, 'noyce.exe', `Noyce-v${version}-windows-x64.zip`, `noyce-android-${version}.apk`].map((name) => [name, version]),
    [`Noyce-v${armCli}-windows-arm64-cli.zip`, armCli],
    ...[`Noyce-${unix}-arm64.dmg`, `Noyce-${unix}-x64.dmg`, `Noyce-darwin-arm64-${unix}.zip`, `Noyce-darwin-x64-${unix}.zip`, `Noyce-linux-x64-${unix}.zip`, `noyce-desktop_${unix}_amd64.deb`,
      `noyce-v${unix}-darwin-aarch64.tar.gz`, `noyce-v${unix}-darwin-x86_64.tar.gz`, `noyce-v${unix}-linux-aarch64.tar.gz`, `noyce-v${unix}-linux-x86_64.tar.gz`, `noyce-v${unix}-linux-x86_64-musl.tar.gz`].map((name) => [name, unix]),
  ];
  for (const [name, release] of expected) assert.deepEqual(get(name), released(name, release), name);
  assert.deepEqual(redirect('/download'), released('Noyce-Setup.exe', version));
});

test('a file in public/downloads is sent as it is, and is on the release when the site does not hold it', () => {
  // Redirects are matched before files, so a name with both would never send the file.
  const held = readdirSync(new URL('../public/downloads/', import.meta.url));
  for (const name of ['LICENSE', 'THIRD_PARTY_NOTICES.html', 'SHA256SUMS', 'install.sh', 'install.ps1']) assert.ok(held.includes(name), `${name} is in public/downloads`);
  for (const name of held.filter((name) => /^(LICENSE|THIRD_PARTY_NOTICES\.html|SHA256SUMS.*|install\..*|.*\.ico|.*\.json)$/.test(name))) assert.equal(get(name), undefined, name);
  // An installer is never sent from here, also when the checkout a site is built from holds it.
  for (const name of ['Noyce-Setup.exe', `noyce-v${unix}-linux-x86_64.tar.gz`]) assert.deepEqual(get(name, downloadRedirects({ served: () => true })), released(name, name.endsWith('.exe') ? version : unix), name);
  for (const [name, release] of [['LICENSE', version], ['THIRD_PARTY_NOTICES.html', version], ['SHA256SUMS', version], [`SHA256SUMS-v${version}.txt`, version], [`SHA256SUMS-v${unix}.txt`, unix], [`SHA256SUMS-v${armCli}.txt`, armCli]]) {
    assert.deepEqual(get(name, everywhere), released(name, release), name);
  }
});

test('a platform still on its last release does not offer the current version', () => {
  const rules = downloadRedirects({ version: '9.9.9', platforms: { unix: '9.9.8', windowsArm64Cli: '9.9.8' }, served: () => false });
  for (const name of ['Noyce-9.9.9-arm64.dmg', 'noyce-v9.9.9-linux-x86_64.tar.gz', 'Noyce-v9.9.9-windows-arm64-cli.zip', 'noyce-desktop_9.9.9_amd64.deb']) assert.equal(get(name, rules), undefined, name);
  for (const name of ['Noyce-9.9.8-arm64.dmg', 'noyce-v9.9.8-linux-x86_64.tar.gz', 'Noyce-v9.9.8-windows-arm64-cli.zip', 'SHA256SUMS-v9.9.8.txt']) assert.deepEqual(get(name, rules), released(name, '9.9.8'), name);
  for (const name of ['Noyce-Setup.exe', 'Noyce-v9.9.9-windows-x64.zip', 'noyce-android-9.9.9.apk']) assert.deepEqual(get(name, rules), released(name, '9.9.9'), name);
  // A later version that starts with this one is another release.
  assert.deepEqual(get('noyce-v9.9.90-linux-aarch64.tar.gz', rules), released('noyce-v9.9.90-linux-aarch64.tar.gz', '9.9.90'));
});

test('command-line archives of an older release stay available, for a desktop not updated yet', () => {
  for (const name of ['noyce-v2.4.1-linux-aarch64.tar.gz', 'noyce-v2.4.1-linux-x86_64.tar.gz', 'noyce-v2.4.1-linux-x86_64-musl.tar.gz', 'noyce-v2.4.1-darwin-aarch64.tar.gz', 'noyce-v2.4.1-darwin-x86_64.tar.gz', 'Noyce-v2.4.1-windows-x64.zip', 'Noyce-v2.4.1-windows-arm64-cli.zip']) {
    assert.deepEqual(get(name), released(name, '2.4.1'), name);
  }
  for (const name of ['noyce-v2.4.1-linux-riscv.tar.gz', 'noyce-v2.4.1/../x-linux-aarch64.tar.gz', 'Noyce-2.4.1-arm64.dmg', `noyce-v${version}-linux-riscv.tar.gz`, `Noyce-v${version}-windows-other.zip`]) assert.equal(get(name), undefined, name);
});

test('unknown versions and paths cannot become arbitrary redirects', () => {
  for (const name of ['../noyce.exe', 'https://example.com', 'Gnomcode-v0.0.0-windows-x64.zip', 'noyce-v2.4.1-linux-aarch64.tar.gz/extra', 'noyce-v2.4-linux-aarch64.tar.gz', 'Noyce-v2.4.1-windows-x64.zip.exe', 'Noyce-v2.4.1-windows-a.b.zip']) {
    assert.equal(get(name), undefined, name);
    assert.equal(get(name, everywhere), undefined, name);
  }
  for (const rule of everywhere) {
    assert.match(rule.destination, /^https:\/\/github\.com\/NoyceDev\/noyce\/releases\/download\/v/, rule.source);
    assert.equal(rule.statusCode, 302, rule.source);
  }
});

test('no request under /downloads runs code: the page is the only thing the app builds there', async () => {
  const files = readdirSync(new URL('../app/', import.meta.url), { recursive: true }).map((file) => file.split(path.sep).join('/'));
  const app = files.filter((file) => /^downloads?\//.test(file));
  assert.deepEqual(app.filter((file) => /(^|\/)(route|page|default|layout|template)\.[jt]sx?$/.test(file)), ['downloads/page.tsx']);
  assert.deepEqual(app.filter((file) => file.includes('[')), [], 'no dynamic segment under /downloads');
  // A dynamic segment at the top of the app would take every name nothing else answers, these included.
  assert.deepEqual(files.filter((file) => /^(\([^/]*\)\/)*\[/.test(file)), [], 'no dynamic segment at the top of the app');
  // A rewrite could hand one of these addresses to a function elsewhere: the short install addresses go to files.
  for (const rule of await site.rewrites()) {
    assert.doesNotMatch(rule.source, /^\/downloads?(\/|$)/, `${rule.source} is rewritten`);
    if (rule.destination.startsWith('/')) assert.ok(existsSync(new URL(`../public${rule.destination}`, import.meta.url)), `${rule.source} goes to a file`);
  }
});

test('the update manifest is a file or nothing: no redirect or code answers for it', () => {
  assert.equal(get('latest.json'), undefined);
  assert.equal(get('latest.json', everywhere), undefined);
});

test('the production site is not built without a signed update manifest', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-manifest-'));
  const file = pathToFileURL(path.join(dir, 'latest.json'));
  try {
    assert.throws(() => assertUpdateManifest(file), /is missing/);
    writeFileSync(file, '{ "version": "1.2.3", "platforms": {');
    assert.throws(() => assertUpdateManifest(file), /is not JSON/);
    // What prepare-windows-release.mjs writes, before the owner signs it.
    writeFileSync(file, JSON.stringify({ version: '1.2.3', platforms: { 'win32-x64': { url: 'https://example.com/Noyce-Setup.exe', sha256: 'a'.repeat(64) } } }));
    assert.throws(() => assertUpdateManifest(file), /is not signed/);
    writeFileSync(file, JSON.stringify({ version: '1.2.3', platforms: {}, version_signature: 'placeholder' }));
    assert.throws(() => assertUpdateManifest(file), /is not signed/);
    writeFileSync(file, JSON.stringify({ version: '1.2.3', platforms: {}, version_signature: 'ab'.repeat(64) }));
    assert.doesNotThrow(() => assertUpdateManifest(file));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  // The manifest is git-ignored, so this checkout may or may not hold one: the build does what the check does.
  const holds = (() => { try { assertUpdateManifest(); return true; } catch { return false; } })();
  const builds = (env) => {
    const before = process.env.VERCEL_ENV;
    if (env === undefined) delete process.env.VERCEL_ENV; else process.env.VERCEL_ENV = env;
    try { nextConfig(PHASE_PRODUCTION_BUILD); return true; } catch { return false; } finally {
      if (before === undefined) delete process.env.VERCEL_ENV; else process.env.VERCEL_ENV = before;
    }
  };
  assert.equal(builds('production'), holds);
  // A preview, CI and a local build need none.
  assert.equal(builds('preview'), true);
  assert.equal(builds(undefined), true);
});
