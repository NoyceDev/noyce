import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  TRUST_OPTIONS,
  folderName,
  parseTrust,
  restartRows,
  trustBadge,
  approvalHelp, trustTitle,
  trustUnsupported,
} from '../app-ui/ui/project-trust.ts';

test('the four levels read plainly, Trust edits is recommended and Trust fully / Skip all warn', () => {
  assert.deepEqual(TRUST_OPTIONS.map((o) => o.level), ['ask', 'edits', 'full', 'skip_all']);
  assert.deepEqual(TRUST_OPTIONS.map((o) => o.title), ['Ask', 'Trust edits', 'Trust fully', 'Skip all permissions']);
  assert.deepEqual(TRUST_OPTIONS.filter((o) => o.recommended).map((o) => o.level), ['edits']);
  assert.deepEqual(TRUST_OPTIONS.filter((o) => o.warning).map((o) => o.level), ['full', 'skip_all']);
  const full = TRUST_OPTIONS.find((o) => o.level === 'full');
  assert.match(full.warning, /this computer, not just this project/);
  assert.match(full.warning, /Worktrees only protect your code from edits/);
  for (const option of TRUST_OPTIONS) {
    for (const text of [option.title, option.description, option.recommended ?? '', option.warning ?? '']) {
      assert.ok(!text.includes('\u2014'), `no em dash in "${text}"`);
    }
  }
});

test('a never-chosen folder reads as null so the first chat asks; a saved level reads back', () => {
  const fresh = parseTrust({ type: 'project_trust', folder: 'C:\\code\\app', project_folder: 'C:\\code\\app', level: null, running: [] });
  assert.equal(fresh.level, null);
  const sub = parseTrust({ type: 'project_trust', folder: 'C:\\code\\app\\src', project_folder: 'C:\\code\\app', level: 'edits' });
  assert.equal(sub.level, 'edits');
  assert.equal(sub.projectFolder, 'C:\\code\\app', 'a subfolder or worktree changes its project');
  assert.deepEqual(sub.running, []);
  // Anything unexpected never reads as trusted.
  assert.equal(parseTrust({ level: 'yolo' }).level, null);
  assert.equal(parseTrust({ folder: '/x' }).projectFolder, '/x');
});

test('where Antigravity has no command sandbox, the reply says so in plain words', () => {
  const note = 'Antigravity cannot use its command sandbox on this computer, so at Trust fully it still asks before every command it runs there, and a scheduled task stops at the first one until you answer.';
  assert.equal(parseTrust({ level: 'full', agy_sandbox: note }).agySandbox, note);
  assert.equal(parseTrust({ level: 'full', agy_sandbox: null }).agySandbox, '');
  assert.equal(parseTrust({ level: 'full' }).agySandbox, '');
});

test('the chat of a scheduled task or bot run names what that run may do, not the level of the project', () => {
  const run = (run_access) => parseTrust({ level: 'skip_all', run_access }).runAccess;
  assert.equal(run('commands'), 'commands');
  assert.equal(run(null), null);
  assert.equal(run('everything'), null);
  assert.equal(parseTrust({ level: 'skip_all' }).runAccess, null);
  assert.equal(trustBadge('skip_all', 'commands'), 'Run: edits and commands');
  assert.equal(trustBadge('skip_all', 'edits'), 'Run: edits only');
  assert.equal(trustBadge('ask', 'ask'), 'Run: asks');
  assert.equal(trustBadge('full', 'read'), 'Run: read only');
  assert.equal(trustBadge('skip_all', null), 'Skip all');
});

test('the header label names the level', () => {
  assert.equal(trustBadge('edits'), 'Trusted: edits');
  assert.equal(trustBadge('full'), 'Trusted: fully');
  assert.equal(trustBadge('ask'), 'Trust: ask');
  assert.equal(trustBadge(null), 'Trust: ask');
  assert.equal(trustTitle(null), 'Ask');
  assert.equal(trustTitle('full'), 'Trust fully');
  // The approval menu never talks of asking where agents do not ask.
  for (const level of [null, 'ask', 'edits', 'full']) assert.equal(approvalHelp(level).title, 'When an agent asks');
  assert.equal(approvalHelp('skip_all').title, 'Agents do not ask here');
  assert.doesNotMatch(approvalHelp('skip_all').text, /Allow once/);
  assert.match(approvalHelp('skip_all').text, /Scheduled tasks/);
});

test('running agents on the old level are named by their chat, matched by either id', () => {
  const state = parseTrust({
    level: 'full',
    running: [
      { host: 'h1', chat: 'claude-code:abc', agent: 'claude-code', launched: 'edits' },
      { host: 'resume-9', chat: 'c2', agent: 'codex', launched: 'ask' },
      { host: 'bad', launched: 'nope' },
    ],
  });
  assert.equal(state.running.length, 2, 'a malformed row is dropped');
  const rows = restartRows(state.running, [
    { id: 'claude-code:abc', title: 'Fix checkout' },
    { id: 'other', title: 'Docs', hostedId: 'resume-9' },
  ]);
  assert.deepEqual(rows, [
    { chat: 'claude-code:abc', label: 'Fix checkout (Claude Code)', launched: 'Trust edits' },
    { chat: 'other', label: 'Docs (Codex)', launched: 'Ask' },
  ]);
  assert.deepEqual(restartRows(state.running.slice(0, 1), []), [{ chat: 'claude-code:abc', label: 'Claude Code', launched: 'Trust edits' }]);
});

test('an older desktop that does not know project trust starts chats as before', () => {
  assert.ok(trustUnsupported(new Error('Unsupported remote command')));
  assert.ok(trustUnsupported(new Error('Your desktop answered unexpectedly. Update Noyce.')));
  assert.ok(!trustUnsupported(new Error('Noyce could not save project trust.')));
  assert.equal(folderName('C:\\code\\storefront\\'), 'storefront');
  assert.equal(folderName('/home/me/app'), 'app');
});
