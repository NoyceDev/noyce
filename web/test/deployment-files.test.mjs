import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

test('deployment excludes engineering docs while retaining nested website guide routes', () => {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const ignore = fileURLToPath(new URL('../../.vercelignore', import.meta.url));
  const options = { cwd: root, encoding: 'utf8' };
  // A pattern without a leading slash also matches folders deeper down: workers/ once dropped web/app/docs/workers.
  const paths = ['docs/SPEC.md', ...spawnSync('git', ['ls-files', 'web/app'], options).stdout.trim().split('\n')];
  const result = spawnSync('git', ['-c', `core.excludesFile=${ignore}`, 'check-ignore', '--no-index', '--stdin'], { ...options, input: paths.join('\n') });
  assert.ok([0, 1].includes(result.status), result.stderr);
  assert.deepEqual(result.stdout.trim().split(/\r?\n/), ['docs/SPEC.md']);
});
