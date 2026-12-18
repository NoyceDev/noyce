import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, cpSync, rmSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const root = fileURLToPath(new URL('../../', import.meta.url));
test('manifest uses package version, actual installer hash, Windows x64, and android-console', () => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'noyce-manifest-'));
  try {
    const script = 'scripts/release/prepare-update-manifest.mjs';
    mkdirSync(path.join(fixture, 'scripts/release'), { recursive: true });
    mkdirSync(path.join(fixture, 'web/app-ui'), { recursive: true });
    mkdirSync(path.join(fixture, 'crates/daemon/src'), { recursive: true });
    cpSync(path.join(root, script), path.join(fixture, script));
    cpSync(path.join(root, 'scripts/release/android-console-bundle.mjs'), path.join(fixture, 'scripts/release/android-console-bundle.mjs'));
    writeFileSync(path.join(fixture, 'web/package.json'), '{"version":"1.0.0"}');
    writeFileSync(
      path.join(fixture, 'web/branding.json'),
      '{"baseUrl":"https://noyce.dev","releasesRepository":"https://github.com/example/binaries","remoteRelayUrl":"wss://relay.example/relay"}',
    );
    writeFileSync(path.join(fixture, 'crates/daemon/src/app-ui.js'), '/* app-ui */');
    writeFileSync(path.join(fixture, 'web/app-ui/app.css'), '/* app-css */');
    const bytes = Buffer.from('MZ-synthetic-reviewed-installer');
    const sha = createHash('sha256').update(bytes).digest('hex');
    writeFileSync(path.join(fixture, 'Noyce-Setup.exe'), bytes);
    writeFileSync(path.join(fixture, 'SHA256SUMS-v1.0.0.txt'), `${sha}  Noyce-Setup.exe\n`);
    const output = path.join(fixture, 'latest.json');
    const run = () => spawnSync(process.execPath, [path.join(fixture, script), fixture, output], { encoding: 'utf8' });
    // A killed earlier run left its partial writes behind.
    for (const part of [`${output}.prepared-part`, path.join(fixture, 'noyce-android-console-v1.0.0.json.prepared-part')]) writeFileSync(part, 'partial');
    const first = run();
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /macOS, Linux and npm installs are told v1\.0\.0 is available/);
    assert.equal(existsSync(`${output}.prepared-part`), false);
    const manifest = JSON.parse(readFileSync(output, 'utf8'));
    assert.equal(manifest.version, '1.0.0');
    assert.equal(manifest.remote_relay_url, 'wss://relay.example/relay');
    // Only an installer the desktop can run (plus android-console for the mobile WebView):
    // macOS, Linux and npm read `version` and are sent to the downloads page or npm.
    assert.deepEqual(Object.keys(manifest.platforms), ['win32-x64', 'android-console']);
    assert.equal(manifest.platforms['win32-x64'].url, 'https://github.com/example/binaries/releases/download/v1.0.0/Noyce-Setup.exe');
    assert.equal(manifest.platforms['win32-x64'].sha256, sha);
    assert.equal(manifest.platforms['win32-x64'].file_name, 'Noyce-Setup.exe');
    assert.equal(manifest.platforms['win32-x64'].signature, undefined);

    const androidConsole = manifest.platforms['android-console'];
    assert.equal(androidConsole.url, 'https://noyce.dev/downloads/noyce-android-console-v1.0.0.json');
    assert.equal(androidConsole.file_name, 'noyce-android-console-v1.0.0.json');
    const consoleBytes = readFileSync(path.join(fixture, 'noyce-android-console-v1.0.0.json'));
    const consoleSha = createHash('sha256').update(consoleBytes).digest('hex');
    assert.equal(androidConsole.sha256, consoleSha);
    assert.deepEqual(JSON.parse(consoleBytes.toString('utf8')), {
      version: '1.0.0',
      js: '/* app-ui */',
      css: '/* app-css */',
    });
    writeFileSync(path.join(fixture, 'Noyce-Setup.exe'), 'MZ-tampered');
    assert.notEqual(run().status, 0);
    assert.equal(JSON.parse(readFileSync(output, 'utf8')).platforms['win32-x64'].sha256, sha);
  } finally {
    rmSync(fixture, { recursive: true, force: true });
  }
});
