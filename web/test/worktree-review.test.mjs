import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { deletion, holds, lossOf } = await import('../app-ui/ui/worktree-review.ts');

const row = (over) => ({ session_id: 'a', title: 'A', worker: false, branch: 'noyce/a', base_branch: 'main', path: '/a', asleep: false, exists: true, made: 2, commits: 0, files: 0, safe: true, seen: { session_id: 'a', commit: 'c', changes: 'd' }, ...over });

test('each row says in plain words what is in it', () => {
  assert.equal(holds(row({})), 'Merged');
  assert.equal(holds(row({ made: 0 })), 'No work in it');
  assert.equal(holds(row({ commits: 3, safe: false })), '3 commits that are not merged');
  assert.equal(holds(row({ files: 5, safe: false })), '5 changed files not committed');
  assert.equal(holds(row({ commits: 1, files: 1, safe: false })), '1 commit that is not merged, 1 changed file not committed');
  assert.equal(holds(row({ commits: null, files: null, safe: false, seen: null })), 'Could not be checked');
  assert.match(holds(row({ asleep: true, commits: null, files: null, safe: false, seen: null })), /^WSL is not running/);
  assert.match(holds(row({ exists: false })), /folder is already gone$/);
});

test('the confirmation names only what is lost, and its button says so', () => {
  const lost = row({ session_id: 'b', commits: 3, files: 5, safe: false });
  const both = deletion([row({}), lost]);
  assert.equal(both.action, 'Delete 2 worktrees and their unfinished work');
  assert.deepEqual(both.lost, [lost]);
  assert.match(both.body, /not committed cannot be brought back/);
  assert.equal(lossOf(lost), '3 commits that are not merged and 5 changed or new files');
  const safe = deletion([row({})]);
  assert.equal(safe.action, 'Delete 1 worktree');
  assert.deepEqual(safe.lost, []);
  assert.doesNotMatch(safe.body, /lost for good/);
});
