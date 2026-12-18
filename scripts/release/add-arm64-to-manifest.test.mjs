import assert from 'node:assert/strict';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const root = fileURLToPath(new URL('../../', import.meta.url));
test('adds win32-arm64 over a part file a killed run left', () => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'noyce-arm64-manifest-'));
  try {
    const script = 'scripts/release/add-arm64-to-manifest.mjs';
    mkdirSync(path.join(fixture, 'scripts/release'), { recursive: true });
    mkdirSync(path.join(fixture, 'web'));
    cpSync(path.join(root, script), path.join(fixture, script));
    writeFileSync(path.join(fixture, 'web/package.json'), '{"version":"1.0.0"}');
    writeFileSync(path.join(fixture, 'web/branding.json'), '{"releasesRepository":"https://github.com/example/binaries"}');
    const bytes = Buffer.from('MZ-synthetic-arm64-installer');
    writeFileSync(path.join(fixture, 'Noyce-Setup-arm64.exe'), bytes);
    const manifest = path.join(fixture, 'latest.json');
    writeFileSync(manifest, JSON.stringify({ version: '1.0.0', version_signature: 'old', platforms: { 'win32-x64': { sha256: 'x', signature: 'old' } } }));
    writeFileSync(`${manifest}.arm64-part`, 'partial');
    const run = spawnSync(process.execPath, [path.join(fixture, script), fixture, manifest], { encoding: 'utf8' });
    assert.equal(run.status, 0, run.stderr);
    assert.equal(existsSync(`${manifest}.arm64-part`), false);
    const written = JSON.parse(readFileSync(manifest, 'utf8'));
    assert.deepEqual(written.platforms['win32-arm64'], {
      url: 'https://github.com/example/binaries/releases/download/v1.0.0/Noyce-Setup-arm64.exe',
      sha256: createHash('sha256').update(bytes).digest('hex'),
      file_name: 'Noyce-Setup-arm64.exe',
    });
    assert.equal(written.version_signature, undefined);
    assert.equal(written.platforms['win32-x64'].signature, undefined);
  } finally {
    rmSync(fixture, { recursive: true, force: true });
  }
});
