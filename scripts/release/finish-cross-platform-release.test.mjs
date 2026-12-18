import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { generateKeyPairSync, sign } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';

const { assertManifestInstallers, assertManifestSignatures, assertNpmUnchanged, assertSignedManifest } = await import('./finish-cross-platform-release.mjs');
const { consoleBundle, consoleBundleAt } = await import('./android-console-bundle.mjs');

test('assertSignedManifest requires version_signature plus signature and asset_signature on every platform', () => {
  const valid = {
    version: '2.1.2',
    version_signature: 'aa'.repeat(64),
    platforms: {
      'win32-x64': { url: 'https://noyce.dev/downloads/Noyce-Setup.exe', sha256: 'bb'.repeat(32), signature: 'cc'.repeat(64), asset_signature: 'dd'.repeat(64) },
      'android-console': { url: 'https://noyce.dev/downloads/noyce-android-console-2.1.2.json', sha256: 'ee'.repeat(32), signature: 'ff'.repeat(64), asset_signature: '11'.repeat(64) },
    },
  };
  assert.doesNotThrow(() => assertSignedManifest(valid, '2.1.2'));

  assert.throws(() => assertSignedManifest({ ...valid, version: '2.1.1' }, '2.1.2'));
  assert.throws(() => assertSignedManifest({ ...valid, version_signature: '' }, '2.1.2'));
  assert.throws(() => assertSignedManifest({
    ...valid,
    platforms: {
      ...valid.platforms,
      'android-console': { ...valid.platforms['android-console'], asset_signature: '' },
    },
  }, '2.1.2'));
  assert.throws(() => assertSignedManifest({
    ...valid,
    platforms: {
      ...valid.platforms,
      'win32-x64': { ...valid.platforms['win32-x64'], signature: '' },
    },
  }, '2.1.2'));
});

test('assertManifestInstallers requires the signed installers to be the ones from the CI run', () => {
  const manifest = {
    platforms: {
      'win32-x64': { sha256: 'aa'.repeat(32) },
      'win32-arm64': { sha256: 'bb'.repeat(32) },
      'android-console': { sha256: 'dd'.repeat(32) },
    },
  };
  assert.doesNotThrow(() => assertManifestInstallers(manifest, { 'win32-x64': 'aa'.repeat(32), 'win32-arm64': 'bb'.repeat(32), 'android-console': 'dd'.repeat(32) }));
  assert.throws(() => assertManifestInstallers(manifest, { 'android-console': 'ee'.repeat(32) }), /android-console entry is not the file this release ships/);
  assert.throws(() => assertManifestInstallers(manifest, { 'win32-x64': 'cc'.repeat(32), 'win32-arm64': 'bb'.repeat(32) }), /win32-x64/);
  assert.throws(() => assertManifestInstallers({ platforms: { 'win32-x64': manifest.platforms['win32-x64'] } }, { 'win32-arm64': 'bb'.repeat(32) }), /win32-arm64/);
});

test('assertNpmUnchanged refuses an npm/ that changed after the tag', () => {
  const repo = mkdtempSync(path.join(tmpdir(), 'noyce-npm-tag-'));
  try {
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
    git('init', '-q');
    mkdirSync(path.join(repo, 'npm'));
    writeFileSync(path.join(repo, 'npm', 'package.json'), '{"version":"1.0.0"}');
    git('add', '-A');
    git('commit', '-q', '-m', 'release');
    const tag = git('rev-parse', 'HEAD');
    writeFileSync(path.join(repo, 'README'), 'later, outside npm/');
    git('add', '-A');
    git('commit', '-q', '-m', 'docs');
    assert.doesNotThrow(() => assertNpmUnchanged(tag, repo));
    // The checksums PR commits the shim's notices after the tag.
    mkdirSync(path.join(repo, 'npm', 'noyce'));
    writeFileSync(path.join(repo, 'npm', 'noyce', 'THIRD_PARTY_NOTICES.html'), 'notices');
    git('add', '-A');
    git('commit', '-q', '-m', 'checksums');
    assert.doesNotThrow(() => assertNpmUnchanged(tag, repo));
    writeFileSync(path.join(repo, 'npm', 'package.json'), '{"version":"1.0.1"}');
    git('commit', '-q', '-am', 'npm');
    assert.throws(() => assertNpmUnchanged(tag, repo), /npm\/ changed after the tag/);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

test('consoleBundleAt rebuilds the bundle prepare wrote from the tag commit', () => {
  const repo = mkdtempSync(path.join(tmpdir(), 'noyce-console-'));
  try {
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
    git('init', '-q');
    mkdirSync(path.join(repo, 'crates/daemon/src'), { recursive: true });
    mkdirSync(path.join(repo, 'web/app-ui'), { recursive: true });
    writeFileSync(path.join(repo, 'crates/daemon/src/app-ui.js'), 'console.log("Böhm");\n');
    writeFileSync(path.join(repo, 'web/app-ui/app.css'), 'body{}\n');
    git('add', '-A');
    git('commit', '-q', '-m', 'release');
    const tag = git('rev-parse', 'HEAD');
    const prepared = consoleBundle('2.3.3', readFileSync(path.join(repo, 'crates/daemon/src/app-ui.js'), 'utf8'), readFileSync(path.join(repo, 'web/app-ui/app.css'), 'utf8'));
    writeFileSync(path.join(repo, 'web/app-ui/app.css'), 'body{color:red}\n');
    git('commit', '-q', '-am', 'later');
    assert.deepEqual(consoleBundleAt(tag, '2.3.3', repo), prepared);
    assert.notDeepEqual(consoleBundleAt('HEAD', '2.3.3', repo), prepared);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

test('assertManifestSignatures accepts only a manifest signed with the update public key', () => {
  const pair = () => {
    const { publicKey, privateKey } = generateKeyPairSync('ed25519');
    return { privateKey, hex: Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex') };
  };
  const release = pair();
  const other = pair();
  const signed = (key) => {
    const manifest = { version: '2.3.3', platforms: { 'win32-x64': { sha256: 'ab'.repeat(32) }, 'android-console': { sha256: 'cd'.repeat(32) } } };
    for (const [platform, asset] of Object.entries(manifest.platforms)) {
      asset.signature = 'ee'.repeat(64);
      asset.asset_signature = sign(null, Buffer.from(`noyce-update-asset:v1\n2.3.3\n${platform}\n${asset.sha256}`), key).toString('hex');
    }
    manifest.version_signature = sign(null, Buffer.from('noyce-update-version:2.3.3'), key).toString('hex');
    return manifest;
  };
  assert.doesNotThrow(() => assertManifestSignatures(signed(release.privateKey), release.hex));
  // Signed with another key, unsigned, or changed after signing: never deployed.
  assert.throws(() => assertManifestSignatures(signed(other.privateKey), release.hex), /version_signature, win32-x64, android-console/);
  const unsigned = signed(release.privateKey);
  delete unsigned.version_signature;
  delete unsigned.platforms['win32-x64'].asset_signature;
  assert.throws(() => assertManifestSignatures(unsigned, release.hex), /\(version_signature, win32-x64\)/);
  const swapped = signed(release.privateKey);
  swapped.platforms['android-console'].sha256 = 'ff'.repeat(32);
  assert.throws(() => assertManifestSignatures(swapped, release.hex), /\(android-console\)/);
  const bumped = signed(release.privateKey);
  bumped.version = '2.3.4';
  assert.throws(() => assertManifestSignatures(bumped, release.hex), /version_signature, win32-x64, android-console/);
});
