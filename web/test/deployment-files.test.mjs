import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

test('deployment excludes engineering docs while retaining nested website guide routes', () => {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const ignore = fileURLToPath(new URL('../../.vercelignore', import.meta.url));
  const options = { cwd: root, encoding: 'utf8' };
  // A pattern without a leading slash also matches folders deeper down: workers/ once dropped web/app/docs/workers.
  // next build checks the types of every file it finds, and the tests use folders that do not go up.
  const left = ['docs/SPEC.md', ...['e2e', 'remote-e2e', 'web-e2e', 'readme-record', 'test'].map((folder) => `web/${folder}/any.ts`)];
  const paths = [...left, ...spawnSync('git', ['ls-files', 'web/app'], options).stdout.trim().split('\n')];
  const result = spawnSync('git', ['-c', `core.excludesFile=${ignore}`, 'check-ignore', '--no-index', '--stdin'], { ...options, input: paths.join('\n') });
  assert.ok([0, 1].includes(result.status), result.stderr);
  assert.deepEqual(result.stdout.trim().split(/\r?\n/), left);
});

test('a license the check allows is one the release notices accept', () => {
  const licenses = (file, key) => {
    const text = readFileSync(new URL(`../../${file}`, import.meta.url), 'utf8');
    const list = text.match(new RegExp(`^${key} = \\[([^\\]]*)\\]`, 'm'))[1].replace(/#.*$/gm, '');
    return [...list.matchAll(/"([^"]+)"/g)].map((it) => it[1]).sort();
  };
  assert.deepEqual(licenses('about.toml', 'accepted'), licenses('deny.toml', 'allow'));
});
