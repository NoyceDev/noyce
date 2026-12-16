import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cloneUrlProblem, hostOf, nameOf, prepSummary, stepWord } from '../app-ui/ui/repo-prep.ts';

test('typed clone addresses are checked before they are sent', () => {
  assert.equal(cloneUrlProblem('https://github.com/acme/widgets.git'), '');
  assert.equal(cloneUrlProblem('git@gitlab.example.com:group/app.git'), '');
  assert.equal(cloneUrlProblem('ssh://git@git.corp:2222/team/app'), '');
  assert.match(cloneUrlProblem(''), /Enter the clone URL/);
  assert.match(cloneUrlProblem('http://github.com/a/b'), /https:\/\//);
  assert.match(cloneUrlProblem('https://me:tok@github.com/a/b'), /password or token/);
  assert.match(cloneUrlProblem('https://me@github.com/a/b'), /user name/);
  assert.match(cloneUrlProblem('ext::sh -c x'), /Git address/);
  assert.match(cloneUrlProblem('https://github.com/'), /owner\/name/);
  assert.match(cloneUrlProblem('C:/repo'), /https:\/\//);
});

test('host and name come from the address', () => {
  assert.equal(hostOf('https://github.com/acme/widgets.git'), 'github.com');
  assert.equal(hostOf('git@bitbucket.org:team/app.git'), 'bitbucket.org');
  assert.equal(nameOf('https://gitlab.com/group/sub/app.git'), 'sub/app');
  assert.equal(nameOf('git@github.com:acme/widgets.git'), 'acme/widgets');
});

test('progress reads as one plain line', () => {
  const steps = ['Reach the machine', 'Check the agent', 'Clone or find the repository'].map((label, i) => ({ id: String(i), label, state: i === 0 ? 'done' : i === 1 ? 'running' : 'pending', detail: '', output: '' }));
  const prep = { id: 'p', phase: 'running', steps, error: null, repo: { provider: 'github', display: 'acme/widgets', clone_url: '' }, machine: 'This computer', branch: null, clone_path: null, worktree_path: null, session_id: null, attempts: 1 };
  assert.equal(prepSummary(prep), 'Step 2 of 3: Check the agent');
  assert.equal(prepSummary({ ...prep, phase: 'failed', error: 'Git is not installed on This computer. Install Git, then press Retry.' }), 'Git is not installed on This computer. Install Git, then press Retry.');
  assert.equal(prepSummary({ ...prep, phase: 'done' }), 'acme/widgets is ready. Starting the chat.');
  assert.equal(stepWord('canceled'), 'Cancelled');
});

test('the repository copy follows the writing rules', async () => {
  const { readFile } = await import('node:fs/promises');
  const source = await readFile(new URL('../app-ui/screens/RepoSource.tsx', import.meta.url), 'utf8')
    + await readFile(new URL('../app-ui/ui/repo-prep.ts', import.meta.url), 'utf8');
  assert.ok(!source.includes('\u2014'), 'no em dashes');
  assert.ok(!/gnomcode/i.test(source));
  assert.ok(source.includes('Edits that were not committed and pushed'), 'says what cloning does not bring');
});
