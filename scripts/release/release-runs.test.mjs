import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { assertBuiltCommit, assertEmbedsKey, newRun, pollForRun, releaseRunState, RunFailedError, runIdFromDispatch, tagCommitFromLsRemote, updatePublicKey, waitForReleaseRun } from './release-runs.mjs';

const job = (name, status = 'completed', conclusion = 'success') => ({ name, status, conclusion });
const packaged = [
  job('desktop package (windows-latest / x64)'),
  job('native archive (x86_64-unknown-linux-gnu)'),
  job('clippy + test (ubuntu-latest)'),
  job('device e2e (android emulator)'),
  job('packaged smoke (ubuntu-22.04)'),
  job('desktop smoke (macOS arm64)'),
];

test('releaseRunState waits for the whole run and every package job', () => {
  assert.equal(releaseRunState({ status: 'completed', jobs: packaged }), 'done');
  // A report-only job (continue-on-error) cannot hold up or fail a release.
  assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job('handoff evals (report)', 'completed', 'failure')] }), 'done');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged, job('device e2e (ios simulator)', 'in_progress', '')] }), 'pending');
  // The smoke jobs are not listed until the packages they need are built.
  assert.equal(releaseRunState({ status: 'in_progress', jobs: packaged.slice(0, 4) }), 'pending');
  assert.equal(releaseRunState({ status: 'queued', jobs: [job('detect changed paths')] }), 'pending');
});

test('releaseRunState fails on any failed gating job or a run without the package jobs', () => {
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [job('native archive (aarch64-apple-darwin)', 'completed', 'failure'), job('desktop package (macos-15 / arm64)', 'in_progress', '')] }), 'failed');
  // Test jobs on the release commit gate too, not only packaging.
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('clippy + test (windows-latest)', 'completed', 'failure')] }), 'failed');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('device e2e (android emulator)', 'completed', 'failure')] }), 'failed');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('desktop package (windows-11-arm / arm64)', 'completed', 'cancelled')] }), 'failed');
  // package=false: the package jobs are skipped.
  assert.equal(releaseRunState({ status: 'completed', jobs: [job('rustfmt'), job('native archive (${{ matrix.target }})', 'completed', 'skipped')] }), 'failed');
  assert.equal(releaseRunState({ status: 'completed', jobs: [job('rustfmt')] }), 'failed');
});

test('waitForReleaseRun polls until done and names the failed job', () => {
  const views = [{ status: 'in_progress', jobs: packaged.slice(0, 4) }, { status: 'completed', jobs: packaged }];
  let waits = 0;
  waitForReleaseRun(1, 5, () => waits++, () => views.shift());
  assert.equal(waits, 1);
  const failed = { status: 'in_progress', conclusion: '', jobs: [job('web lint, typecheck and tests', 'completed', 'failure'), job('native archive (x86_64-apple-darwin)', 'in_progress', '')] };
  assert.throws(() => waitForReleaseRun(2, 5, () => {}, () => failed), (error) => error instanceof RunFailedError && error.runId === '2' && /Run 2 did not pass: web lint, typecheck and tests \(failure\)$/.test(error.message));
  assert.throws(() => waitForReleaseRun(3, 5, () => {}, () => ({ status: 'completed', conclusion: 'success', jobs: [job('rustfmt')] })), (error) => !(error instanceof RunFailedError) && /ended as success without the package jobs/.test(error.message));
  assert.throws(() => waitForReleaseRun(4, 2, () => {}, () => ({ status: 'in_progress', jobs: packaged.slice(0, 4) })), /had not finished after 2 hours; check it with: gh run view 4/);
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

test('runIdFromDispatch reads the run gh workflow run printed', () => {
  assert.equal(runIdFromDispatch('https://github.com/NoyceDev/noyce/actions/runs/50229968867\n'), '50229968867');
  assert.equal(runIdFromDispatch('Created workflow_dispatch event for ci.yml at main\nhttps://github.com/NoyceDev/noyce/actions/runs/7\n'), '7');
  // GitHub can still answer 204 with no run details; gh then prints nothing.
  assert.equal(runIdFromDispatch(''), '');
});
