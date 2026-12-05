import test from 'node:test';
import assert from 'node:assert/strict';
import {
  authorshipText, conflictHeading, conflictPrompt, discardFileText, discardLinesText, forcePushText, hookPrompt,
  isNewFile, lineKey, lineLabel, picksFromSelection, toggleHunkLines, toggleLine,
} from '../app-ui/ui/git-actions.ts';

const hunk = (kinds) => ({ header: '@@ -1,3 +1,3 @@', old_start: 1, old_lines: 3, new_start: 1, new_lines: 3, lines: kinds.map((kind, i) => ({ kind, text: `l${i}`, old: kind === 'add' ? null : i + 1, new: kind === 'del' ? null : i + 1 })) });

test('line selection becomes ordered hunk picks for the desktop', () => {
  let s = new Set();
  s = toggleLine(s, 1, 4);
  s = toggleLine(s, 0, 2);
  s = toggleLine(s, 1, 1);
  assert.deepEqual(picksFromSelection(s), [{ index: 0, lines: [2] }, { index: 1, lines: [1, 4] }]);
  s = toggleLine(s, 1, 4);
  assert.deepEqual(picksFromSelection(s), [{ index: 0, lines: [2] }, { index: 1, lines: [1] }]);
  assert.deepEqual(picksFromSelection(new Set(['x:y'])), []);
});

test('selecting a hunk takes only its changed lines, and a second toggle clears them', () => {
  const hunks = [hunk(['ctx', 'del', 'add', 'ctx'])];
  let s = toggleHunkLines(new Set(), hunks, 0);
  assert.deepEqual([...s].sort(), [lineKey(0, 1), lineKey(0, 2)]);
  s = toggleHunkLines(s, hunks, 0);
  assert.equal(s.size, 0);
  s = toggleHunkLines(new Set([lineKey(0, 1)]), hunks, 0);
  assert.equal(s.size, 2, 'a partly selected hunk becomes fully selected');
});

test('discard confirmations say what is lost in plain words', () => {
  const fresh = discardFileText({ file: 'src/new.ts', git: { state: 'untracked' } });
  assert.equal(fresh.action, 'Delete file');
  assert.match(fresh.body, /never committed/);
  const edited = discardFileText({ file: 'src/a.ts', git: { state: 'modified' } });
  assert.equal(edited.action, 'Discard changes');
  assert.match(edited.body, /staged and not staged/);
  assert.match(edited.body, /cannot undo/);
  const renamed = discardFileText({ file: 'b.ts', git: { state: 'renamed', oldPath: 'a.ts' } });
  assert.match(renamed.body, /rename from a\.ts/);
  assert.equal(discardLinesText('a.ts', 1, false).title, 'Discard 1 selected line?');
  assert.equal(discardLinesText('a.ts', 4, true).action, 'Discard hunk');
  assert.ok(isNewFile({ state: 'new' }));
  assert.ok(!isNewFile({ git: { state: 'modified' } }));
});

test('UI text has no em dashes', () => {
  const texts = [
    discardFileText({ file: 'a', git: { state: 'modified' } }).body,
    discardLinesText('a', 2, false).body,
    hookPrompt({ hook: 'pre-commit', output: 'x', message: 'm' }),
    forcePushText({ branch: 'main', upstream: 'origin/main', expected: 'a'.repeat(40), local: 'b', replaced_count: 2, replaced: [], adding_count: 1 }),
    conflictHeading({ operation: 'rebase', conflicted: ['a'], repo: '/r', branch: 'main' }),
  ];
  for (const text of texts) assert.ok(!text.includes('—'), text);
});

test('the conflict prompt lists files, markers and says not to continue on its own', () => {
  const state = { operation: 'merge', conflicted: ['a.txt', 'b.txt'], repo: '/code/app', branch: 'main', incoming: "Merge branch 'feature'" };
  const prompt = conflictPrompt(state, [{ path: 'a.txt', regions: 2, excerpt: '    1 | <<<<<<< HEAD\n    2 | ours\n', truncated: true }]);
  assert.match(prompt, /Resolve the merge conflicts in \/code\/app on branch main/);
  assert.match(prompt, /- a\.txt \(2 conflict regions\)/);
  assert.match(prompt, /<<<<<<< HEAD/);
  assert.match(prompt, /Do not run git add, git commit or git merge --continue/);
  assert.match(prompt, /Cut short/);
  assert.equal(conflictHeading(state), 'Merge stopped on 2 conflicts');
  assert.equal(conflictHeading({ ...state, conflicted: [] }), 'Merge paused. No conflicts are left.');
  const noExcerpts = conflictPrompt({ ...state, operation: 'rebase' }, []);
  assert.match(noExcerpts, /- b\.txt/);
  assert.match(noExcerpts, /git rebase --continue/);
});

test('the hook prompt carries the output and keeps the hook on', () => {
  const prompt = hookPrompt({ hook: 'pre-commit', output: 'lint: bad.rs:3 tab\n', message: 'stopped' });
  assert.match(prompt, /The pre-commit hook stopped my commit/);
  assert.match(prompt, /lint: bad\.rs:3 tab/);
  assert.match(prompt, /do not skip or turn off the hook/);
  const long = hookPrompt({ hook: 'commit-msg', output: 'x'.repeat(20000) + 'END', message: '' });
  assert.ok(long.length < 9000);
  assert.ok(long.includes('END'), 'the end of long output is kept');
});

test('authorship is labelled honestly', () => {
  assert.deepEqual(authorshipText({ source: 'agent', agent: 'Claude Code', note: null }, true), { tag: 'Claude Code', text: 'Written from the staged changes. Read it before you commit.' });
  const handed = authorshipText({ source: 'agent', agent: 'Codex', note: 'Written by Codex because Aider has no one-shot mode.' }, false, 'use it');
  assert.equal(handed.tag, 'Codex');
  assert.equal(handed.text, 'Written by Codex because Aider has no one-shot mode. Read it before you use it.');
  const t = authorshipText({ source: 'template', agent: null, note: 'Template: Codex could not write it because it did not answer within 45 seconds.' }, false);
  assert.equal(t.tag, 'Template');
  assert.match(t.text, /^Codex could not write it/);
});

test('force push text names what is replaced, and lines get readable labels', () => {
  const body = forcePushText({ branch: 'main', upstream: 'origin/main', expected: 'a'.repeat(40), local: 'b', replaced_count: 1, replaced: [], adding_count: 1 });
  assert.match(body, /1 commit on origin\/main will no longer be on the branch/);
  assert.match(body, /overwrites nothing/);
  const nothing = forcePushText({ branch: 'main', upstream: 'origin/main', expected: 'a'.repeat(40), local: 'b', replaced_count: 0, replaced: [], adding_count: 2 });
  assert.match(nothing, /normal Push is enough/);
  assert.equal(lineLabel({ kind: 'add', text: '  x = 1', old: null, new: 7 }), 'Added line 7: x = 1');
  assert.equal(lineLabel({ kind: 'del', text: '', old: 3, new: null }), 'Removed line 3: (blank)');
});
