import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, verify } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const script = new URL('./sign-update-manifest.mjs', import.meta.url);
test('signer refuses absent or conflicting key inputs without changing manifest', () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'noyce-sign-test-'));
  try {
    const manifest = path.join(dir, 'latest.json');
    const original = '{"version":"1.0.0","platforms":{}}\n';
    writeFileSync(manifest, original);
    const env = { ...process.env };
    delete env.NOYCE_UPDATE_PRIVATE_KEY;
    delete env.NOYCE_UPDATE_PRIVATE_KEY_FILE;
    const run = extra => spawnSync(process.execPath, [fileURLToPath(script), manifest, dir], { env: { ...env, ...extra }, encoding: 'utf8' });
    const absent = run({});
    assert.equal(absent.status, 1);
    assert.match(absent.stderr, /Provide exactly one private-key source/);
    const conflict = run({ NOYCE_UPDATE_PRIVATE_KEY: 'SECRET-MUST-NOT-PRINT', NOYCE_UPDATE_PRIVATE_KEY_FILE: 'missing.pem' });
    assert.equal(conflict.status, 1);
    assert.doesNotMatch(conflict.stderr, /SECRET-MUST-NOT-PRINT/);
    assert.equal(readFileSync(manifest, 'utf8'), original);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('signer signs both asset bytes and manifest.version', () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'noyce-sign-ver-'));
  try {
    const { publicKey, privateKey } = generateKeyPairSync('ed25519');
    const pubHex = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex');
    const privPem = privateKey.export({ format: 'pem', type: 'pkcs8' });
    const bytes = Buffer.from('MZfake-installer');
    const sha256 = createHash('sha256').update(bytes).digest('hex');
    writeFileSync(path.join(dir, 'Noyce-Setup.exe'), bytes);
    const manifestPath = path.join(dir, 'latest.json');
    writeFileSync(manifestPath, JSON.stringify({
      version: '2.1.2',
      platforms: { 'win32-x64': { url: 'https://noyce.dev/downloads/Noyce-Setup.exe', sha256, file_name: 'Noyce-Setup.exe' } },
    }));
    const res = spawnSync(process.execPath, [fileURLToPath(script), manifestPath, dir], {
      env: { ...process.env, NOYCE_UPDATE_PRIVATE_KEY: privPem, NOYCE_UPDATE_PUBLIC_KEY: pubHex },
      encoding: 'utf8',
    });
    assert.equal(res.status, 0, res.stderr);
    const signed = JSON.parse(readFileSync(manifestPath, 'utf8'));
    assert.equal(typeof signed.version_signature, 'string');
    assert.equal(
      verify(null, Buffer.from('noyce-update-version:2.1.2'), publicKey, Buffer.from(signed.version_signature, 'hex')),
      true,
    );
    const winAsset = signed.platforms['win32-x64'];
    assert.equal(typeof winAsset.asset_signature, 'string');
    assert.equal(
      verify(
        null,
        Buffer.from(`noyce-update-asset:v1\n2.1.2\nwin32-x64\n${sha256}`),
        publicKey,
        Buffer.from(winAsset.asset_signature, 'hex'),
      ),
      true,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
