import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { chatFromRow, changesFromStatus } = await import(new URL('../app-ui/data/local.ts', import.meta.url));

test('omitted diff counts stay unknown rather than claiming zero lines changed', async () => {
  const { changesFromFiles } = await import(new URL('../app-ui/data/local.ts', import.meta.url));
  const file = { path: 'large.txt', state: 'modified', staged: false, unstaged: true, added: 0, removed: 0, binary: false, counted: false };
  assert.equal(changesFromFiles([file], '', true)[0].countsKnown, false);
  assert.equal(changesFromStatus(' M large.txt')[0].countsKnown, false);
  assert.notEqual(changesFromFiles([{ ...file, added: 5, counted: true }], '', true)[0].countsKnown, false);
});

test('a chat row names its project, falling back to the folder for older desktops', () => {
  const row = { id: 'claude-code:1', agent: 'claude-code', title: 'Fix it', last_event_at: '2026-11-29T10:00:00Z' };
  assert.equal(chatFromRow({ ...row, project_name: 'noyce' }).project, 'noyce');
  assert.equal(chatFromRow({ ...row, repo_path: String.raw`C:\Users\Wahaj\Documents\GitHub\noyce` }).project, 'noyce');
  assert.equal(chatFromRow({ ...row, repo_path: '/home/wahaj/work/storefront/' }).project, 'storefront');
  assert.equal(chatFromRow({ ...row, project_name: 'Named', repo_path: '/x/other' }).project, 'Named');
  assert.equal(chatFromRow(row).project, 'No project');
});

test('a chat row and its subagents say when they began, not only when they last did something', () => {
  const row = { id: 'claude-code:1', agent: 'claude-code', title: 'Fix it', started_at: '2026-11-29T09:00:00Z', last_event_at: '2026-11-29T10:00:00Z' };
  const chat = chatFromRow({ ...row, subagents: [{ ...row, id: 'claude-code:2', started_at: '2026-11-29T09:47:00Z' }] });
  assert.deepEqual([chat.startedAt, chat.subagents[0].startedAt], ['2026-11-29T09:00:00Z', '2026-11-29T09:47:00Z']);
  assert.equal('startedAt' in chatFromRow({ ...row, started_at: undefined }), false);
});

test('a chat row carries whether Noyce can send to it and where it runs', () => {
  const row = { id: 'codex:1', agent: 'codex', title: 'x' };
  assert.equal(chatFromRow({ ...row, managed: false, surface_label: 'Codex desktop app' }).managed, false);
  assert.equal(chatFromRow({ ...row, managed: false, surface_label: 'Codex desktop app' }).surface, 'Codex desktop app');
  assert.equal(chatFromRow({ ...row, managed: true }).managed, true);
  assert.equal(chatFromRow(row).managed, undefined);
});

test('changed files are listed from git status when the whole diff was too big to send', () => {
  const status = [' M crates/a.rs', '?? web/new.ts', 'D  gone.md', 'R  old.txt -> renamed.txt'].join(String.fromCharCode(10));
  const files = changesFromStatus(status);
  assert.deepEqual(files.map((f) => [f.file, f.state]), [['crates/a.rs', 'changed'], ['web/new.ts', 'new'], ['gone.md', 'deleted'], ['renamed.txt', 'renamed']]);
  assert.ok(files.every((f) => f.pending && f.patch === ''));
  assert.deepEqual(changesFromStatus(''), []);
});


test('the git file list joins each file with its own hunks, renames under the new name', async () => {
  const { changesFromFiles } = await import(new URL('../app-ui/data/local.ts', import.meta.url));
  const diff = ['diff --git a/a.rs b/a.rs', '--- a/a.rs', '+++ b/a.rs', '@@ -1 +1 @@', '-x', '+y', 'diff --git a/old.rs b/new.rs', 'rename from old.rs', 'rename to new.rs', '@@ -1 +1,2 @@', ' k', '+z', ''].join(String.fromCharCode(10));
  const files = [
    { path: 'a.rs', state: 'modified', staged: true, unstaged: false, added: 1, removed: 1, binary: false },
    { path: 'new.rs', old_path: 'old.rs', state: 'renamed', staged: true, unstaged: false, added: 1, removed: 0, binary: false },
    { path: 'big.bin', state: 'untracked', staged: false, unstaged: true, added: 0, removed: 0, binary: true, counted: false },
    { path: 'huge.ts', state: 'modified', staged: false, unstaged: true, added: 0, removed: 0, binary: false, counted: false },
  ];
  const out = changesFromFiles(files, diff, false);
  assert.ok(out[0].patch.includes('+y') && !out[0].patch.includes('+z'));
  assert.ok(out[1].patch.includes('+z'));
  assert.equal(out[1].git.oldPath, 'old.rs');
  assert.equal(out[2].pending, undefined, 'a binary file has nothing to load');
  assert.equal(out[3].pending, true, 'a file whose diff was left out loads when opened');
  assert.equal(out[0].git.staged, true);
});

test('nested chat rows inherit their parent project and retain their task description', () => {
  const parent = chatFromRow({
    id: 'parent', title: 'Parent plan', agent: 'codex', project_name: 'Project',
    subagents: [{ id: 'child', title: 'Review tests', project_name: 'Other' }],
  });
  const [child] = parent.subagents;
  assert.equal(child.project, 'Project');
  assert.equal(child.agent, 'codex');
  assert.equal(child.subagentDescription, 'Review tests');
  assert.deepEqual(child.parent, { id: 'parent', title: 'Parent plan' });
  assert.equal(chatFromRow({ id: 'orphan', parent_session_id: 'missing' }).parentSessionId, 'missing');
});

test('subagents preserve live working state, status fallback, and real name over Subagent placeholder', () => {
  const parent = chatFromRow({
    id: 'parent',
    title: 'Parent',
    agent: 'claude-code',
    project_name: 'noyce',
    subagents: [
      { id: 's1', title: 'Subagent', name: 'Codebase Researcher', live: { state: 'working' } },
      { id: 's2', title: 'Subagent', name: 'Test Runner', status: 'working' },
      { id: 's3', title: 'Investigate auth', status: 'idle' },
    ],
  });
  const [s1, s2, s3] = parent.subagents;
  assert.equal(s1.state, 'running');
  assert.equal(s1.title, 'Codebase Researcher');
  assert.equal(s2.state, 'running');
  assert.equal(s2.title, 'Test Runner');
  assert.equal(s3.state, 'idle');
  assert.equal(s3.title, 'Investigate auth');
});

test('chatFromRow preserves profile_id and profile_label when present', () => {
  const work = chatFromRow({
    id: 'w1',
    title: 'Work chat',
    agent: 'codex',
    profile_id: 'work',
    profile_label: 'Work',
  });
  assert.equal(work.profileId, 'work');
  assert.equal(work.profileLabel, 'Work');

  const plain = chatFromRow({ id: 'p1', title: 'Plain', agent: 'codex' });
  assert.equal(plain.profileId, undefined);
  assert.equal(plain.profileLabel, undefined);
});

test('a worker chat row marks isWorker and prefers worker_label over title', () => {
  const wkr = chatFromRow({
    id: 'w1',
    agent: 'codex',
    title: 'Long plan title · Fix #766',
    is_worker: true,
    worker_label: 'Fix #766 remote_exposed',
  });
  assert.equal(wkr.isWorker, true);
  assert.equal(wkr.workerLabel, 'Fix #766 remote_exposed');
  assert.equal(wkr.title, 'Fix #766 remote_exposed');

  const plain = chatFromRow({ id: 'c1', agent: 'codex', title: 'Normal chat' });
  assert.equal(plain.isWorker, undefined);
  assert.equal(plain.workerLabel, undefined);
});
