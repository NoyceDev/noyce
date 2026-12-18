import assert from 'node:assert/strict';
import { test } from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);
const { badgeLabel, badgeTitle, conflictIndex, describeKind, entriesOf, entryForChat, overlapsOf } = await import('../app-ui/ui/conflicts.ts');

const entry = (over = {}) => ({
  session_id: 's1', branch: 'noyce/s1', base_branch: 'main', uncommitted: 'none', status: 'conflicts', conflict_files: 2,
  collisions: [
    { with: 'base', branch: 'main', files: [{ path: 'a.rs', kind: 'content' }, { path: 'b.rs', kind: 'add/add' }], hint: 'rebase' },
    { with: 'worktree', session_id: 's2', branch: 'noyce/s2', files: [{ path: 'a.rs', kind: 'content' }], hint: 'merge one first' },
  ],
  ...over,
});

test('entriesOf drops malformed items and entryForChat matches either id', () => {
  const items = entriesOf({ report: { items: [entry(), { nope: 1 }, null] } });
  assert.equal(items.length, 1);
  assert.equal(entryForChat(items, { id: 'x', hostedId: 's1' })?.branch, 'noyce/s1');
  assert.equal(entryForChat(items, { id: 'zzz' }), null);
  assert.deepEqual(entriesOf(undefined), []);
});

test('badge text counts files and names who it collides with', () => {
  assert.equal(badgeLabel(entry()), '2 conflicts');
  assert.equal(badgeLabel(entry({ conflict_files: 1 })), '1 conflict');
  assert.match(badgeTitle(entry()), /main, noyce\/s2\. Nothing has been merged/);
});

test('conflictIndex keeps only entries with conflicts', () => {
  const idx = conflictIndex([entry(), entry({ session_id: 's3', status: 'clean', conflict_files: 0, collisions: [] })]);
  assert.deepEqual([...idx.keys()], ['s1']);
});

test('overlapsOf lists each file once with everything it collides with', () => {
  const rows = overlapsOf(entry());
  assert.deepEqual(rows.map((r) => r.path), ['a.rs', 'b.rs']);
  assert.equal(rows[0].with.length, 2);
  assert.equal(rows[1].with.length, 1);
  assert.equal(describeKind('content'), 'Both changed the same lines');
  assert.equal(describeKind('weird'), 'Cannot merge cleanly');
});
