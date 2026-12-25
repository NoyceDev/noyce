import assert from 'node:assert/strict';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { updateFiles } from './update-files.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const START = { '.exe': 'MZ', '.zip': 'PK', '.apk': 'PK', '.deb': '!<arch>', '.gz': '\x1f\x8b' };

function fixtureRun(change = () => {}) {
  const fixture = mkdtempSync(path.join(tmpdir(), 'noyce-manifest-'));
  try {
    const script = 'scripts/release/add-packages-to-manifest.mjs';
    mkdirSync(path.join(fixture, 'scripts/release'), { recursive: true });
    mkdirSync(path.join(fixture, 'web'));
    for (const file of [script, 'scripts/release/update-files.mjs']) cpSync(path.join(root, file), path.join(fixture, file));
    writeFileSync(path.join(fixture, 'web/package.json'), '{"version":"1.0.0"}');
    writeFileSync(path.join(fixture, 'web/branding.json'), '{"releasesRepository":"https://github.com/example/binaries"}');
    for (const { name } of [...Object.values(updateFiles('1.0.0')), { name: 'noyce-android-1.0.0.apk' }]) writeFileSync(path.join(fixture, name), Buffer.from(`${START[path.extname(name)]} ${name}`, 'latin1'));
    change(fixture);
    const manifest = path.join(fixture, 'latest.json');
    writeFileSync(manifest, JSON.stringify({ version: '1.0.0', version_signature: 'old', platforms: { 'win32-x64': { sha256: 'x', signature: 'old' } } }));
    writeFileSync(`${manifest}.packages-part`, 'partial');
    const run = spawnSync(process.execPath, [path.join(fixture, script), fixture, manifest], { encoding: 'utf8' });
    return { run, written: JSON.parse(readFileSync(manifest, 'utf8')), left: existsSync(`${manifest}.packages-part`) };
  } finally {
    rmSync(fixture, { recursive: true, force: true });
  }
}

test('adds every package Noyce updates itself from, over a part file a killed run left', () => {
  const { run, written, left } = fixtureRun();
  assert.equal(run.status, 0, run.stderr);
  assert.equal(left, false);
  assert.deepEqual(Object.keys(written.platforms).sort(), ['win32-x64', 'android', ...Object.keys(updateFiles('1.0.0'))].sort());
  assert.deepEqual(written.platforms['linux-x64-deb'], {
    url: 'https://github.com/example/binaries/releases/download/v1.0.0/noyce-desktop_1.0.0_amd64.deb',
    sha256: createHash('sha256').update('!<arch> noyce-desktop_1.0.0_amd64.deb').digest('hex'),
    file_name: 'noyce-desktop_1.0.0_amd64.deb',
  });
  assert.equal(written.version_signature, undefined);
  assert.equal(written.platforms['win32-x64'].signature, undefined);
});

test('a missing or wrong package stops the release; a missing Android app only says so', () => {
  const zip = updateFiles('1.0.0')['darwin-arm64'].name;
  assert.equal(fixtureRun((dir) => rmSync(path.join(dir, zip))).run.status, 1);
  assert.match(fixtureRun((dir) => writeFileSync(path.join(dir, zip), '<html>')).run.stderr, /is not a \.zip file/);
  const phone = fixtureRun((dir) => rmSync(path.join(dir, 'noyce-android-1.0.0.apk')));
  assert.equal(phone.run.status, 0);
  assert.equal(phone.written.platforms.android, undefined);
  assert.match(phone.run.stderr, /will not be offered/);
});
