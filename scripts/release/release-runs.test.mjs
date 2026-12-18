import assert from 'node:assert/strict';
import test from 'node:test';
import { assertBuiltCommit, failedPackagingJobs, newRun } from './release-runs.mjs';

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
