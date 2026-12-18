import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
test('version bump synchronizes desktop lock metadata and workspace lock packages', () => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'noyce-version-test-'));
  try {
    for (const rel of ['.agents/skills/cut-release/scripts/bump-version.mjs', 'Cargo.toml', 'Cargo.lock', 'apps/desktop/package.json', 'apps/desktop/package-lock.json', 'npm/noyce/package.json', 'npm/platform', 'web/package.json', 'web/platform-versions.json']) {
      mkdirSync(path.dirname(path.join(fixture, rel)), { recursive: true });
      cpSync(path.join(root, rel), path.join(fixture, rel), { recursive: true });
    }
    const result = spawnSync(process.execPath, [path.join(fixture, '.agents/skills/cut-release/scripts/bump-version.mjs'), '1.0.0'], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    const lock = JSON.parse(readFileSync(path.join(fixture, 'apps/desktop/package-lock.json'), 'utf8'));
    assert.equal(lock.version, '1.0.0');
    assert.equal(lock.packages[''].version, '1.0.0');
    const cargo = readFileSync(path.join(fixture, 'Cargo.lock'), 'utf8');
    const packages = [...cargo.matchAll(/name = "(noyce(?:-[^"]+)?)"\nversion = "([^"]+)"/g)];
    assert.ok(packages.length >= 8);
    for (const [, name, version] of packages) assert.equal(version, '1.0.0', name);
    // check-release-versions.mjs requires install.sh to serve the unix version, so every platform moves together.
    const { _comment, ...platforms } = JSON.parse(readFileSync(path.join(fixture, 'web/platform-versions.json'), 'utf8'));
    assert.ok(_comment && Object.keys(platforms).length >= 2);
    for (const [platform, version] of Object.entries(platforms)) assert.equal(version, '1.0.0', platform);
  } finally {
    rmSync(fixture, { recursive: true, force: true });
  }
});

test('a pre-release bump leaves install.sh and the platform versions at the last stable release', () => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'noyce-version-test-'));
  try {
    for (const rel of ['.agents/skills/cut-release/scripts/bump-version.mjs', 'Cargo.toml', 'apps/desktop/package.json', 'npm/noyce/package.json', 'web/package.json', 'web/platform-versions.json', 'scripts/install.sh', 'web/public/downloads/install.sh']) {
      mkdirSync(path.dirname(path.join(fixture, rel)), { recursive: true });
      cpSync(path.join(root, rel), path.join(fixture, rel));
    }
    mkdirSync(path.join(fixture, 'npm/platform'), { recursive: true });
    const before = ['web/platform-versions.json', 'scripts/install.sh', 'web/public/downloads/install.sh'].map((rel) => readFileSync(path.join(fixture, rel), 'utf8'));
    const result = spawnSync(process.execPath, [path.join(fixture, '.agents/skills/cut-release/scripts/bump-version.mjs'), '9.9.9', '--pre-release'], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(JSON.parse(readFileSync(path.join(fixture, 'web/package.json'), 'utf8')).version, '9.9.9');
    assert.deepEqual(['web/platform-versions.json', 'scripts/install.sh', 'web/public/downloads/install.sh'].map((rel) => readFileSync(path.join(fixture, rel), 'utf8')), before);
  } finally {
    rmSync(fixture, { recursive: true, force: true });
  }
});
