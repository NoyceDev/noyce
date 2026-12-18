import assert from 'node:assert/strict';
import test from 'node:test';
import { failedPackagingJobs } from './release-runs.mjs';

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
