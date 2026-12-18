import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { assertBuiltCommit, assertEmbedsKey, failedPackagingJobs, newRun, pollForRun, tagCommitFromLsRemote, updatePublicKey } from './release-runs.mjs';

test('failedPackagingJobs gates only on packaging jobs', () => {
  const passed = { conclusion: 'success' };
  assert.deepEqual(failedPackagingJobs([
    { name: 'desktop package (windows-latest / x64)', ...passed },
    { name: 'native archive (x86_64-unknown-linux-gnu)', ...passed },
    { name: 'packaged smoke (ubuntu-22.04)', ...passed },
    { name: 'desktop smoke (macOS arm64)', ...passed },
    { name: 'device e2e (ios simulator)', conclusion: 'failure' },
  ]), []);
  assert.deepEqual(failedPackagingJobs([
    { name: 'desktop package (windows-11-arm / arm64)', conclusion: 'failure' },
    { name: 'native archive (aarch64-apple-darwin)', conclusion: 'cancelled' },
  ]), ['desktop package (windows-11-arm / arm64) (failure)', 'native archive (aarch64-apple-darwin) (cancelled)']);
  assert.deepEqual(failedPackagingJobs([{ name: 'rustfmt', ...passed }]), ['no packaging jobs found']);
});

test('assertBuiltCommit accepts only a run that built the release commit', () => {
  const release = 'a'.repeat(40);
  assert.doesNotThrow(() => assertBuiltCommit({ databaseId: 7, headSha: release }, release));
  // main moved on after the release commit: the run built something else.
  assert.throws(() => assertBuiltCommit({ databaseId: 7, headSha: 'b'.repeat(40) }, release), /Run 7 built b{40}, not the release commit a{40}/);
  assert.throws(() => assertBuiltCommit({ databaseId: 7 }, release), /not the release commit/);
  assert.throws(() => assertBuiltCommit({ databaseId: 7, headSha: 'v2.3.2' }, 'v2.3.2'), /full commit id/);
});

test('newRun finds the run a dispatch added', () => {
  const before = [{ databaseId: 2 }, { databaseId: 1 }];
  assert.deepEqual(newRun(before, [{ databaseId: 3, headSha: 'x' }, ...before]), { databaseId: 3, headSha: 'x' });
  assert.equal(newRun(before, before), undefined);
});

test('updatePublicKey requires 64 hex characters and lowercases them', () => {
  assert.equal(updatePublicKey(` ${'AB'.repeat(32)}\n`), 'ab'.repeat(32));
  assert.throws(() => updatePublicKey(undefined), /NOYCE_UPDATE_PUBLIC_KEY/);
  assert.throws(() => updatePublicKey('ab'.repeat(31)), /64-hex/);
});

test('assertEmbedsKey finds the key in a binary in either case', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-key-'));
  try {
    const key = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a';
    const binary = path.join(dir, 'noyce.exe');
    writeFileSync(binary, Buffer.concat([Buffer.from([0x4d, 0x5a, 0, 0xff]), Buffer.from(key.toUpperCase()), Buffer.from([0])]));
    assert.doesNotThrow(() => assertEmbedsKey(binary, key));
    assert.throws(() => assertEmbedsKey(binary, 'ab'.repeat(32)), /does not embed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('pollForRun throws when no run appears, so nothing merges unwatched', () => {
  let tries = 0;
  const waits = [];
  assert.throws(() => pollForRun(() => { tries++; return undefined; }, 'ci.yml on chore/v9.9.9-checksums', 150, (ms) => waits.push(ms)), /No run appeared for ci\.yml on chore\/v9\.9\.9-checksums/);
  assert.equal(tries, 150);
  assert.ok(waits.every((ms) => ms === 2000));
  let calls = 0;
  assert.deepEqual(pollForRun(() => (++calls === 3 ? { databaseId: 5 } : undefined), 'x', 30, () => {}), { databaseId: 5 });
});

test('tagCommitFromLsRemote returns the commit for lightweight, annotated and absent tags', () => {
  const tagObject = '9077ae889f4f8f1678c643f60690f6cc2ac621ef';
  const commit = '613d45b4bd99522e0b72b19f609d99c8a803d230';
  assert.equal(tagCommitFromLsRemote(`${commit}\trefs/tags/v1.0.1\n`), commit);
  assert.equal(tagCommitFromLsRemote(`${tagObject}\trefs/tags/v1.0.1\n${commit}\trefs/tags/v1.0.1^{}\n`), commit);
  assert.equal(tagCommitFromLsRemote(''), '');
});
