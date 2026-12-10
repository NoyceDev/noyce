import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { slashQuery, filterSlash, slashOptions, commandsRecovery } = await import(new URL('../app-ui/shell/slash-menu.ts', import.meta.url));

const actions = [
  { id: 'continue', label: 'Continue', prompt: 'Continue from where you left off.' },
  { id: 'run-tests', label: 'Run tests', prompt: 'Run the relevant tests.' },
];
const cmd = (kind, name, description = '') => ({ kind, name, insert: `/${name} `, description, source: 'user' });
const commands = [
  cmd('command', 'pre-review'),
  cmd('skill', 'tools:review', 'Plugin skill'),
  cmd('command', 'review', 'Review the diff'),
  cmd('skill', 'deploy'),
  cmd('command', 'prompts:draft'),
];

test('the menu opens only while the box holds "/" and one word', () => {
  assert.equal(slashQuery('/'), '');
  assert.equal(slashQuery('/rev'), 'rev');
  assert.equal(slashQuery('/review '), null);
  assert.equal(slashQuery('hello /rev'), null);
  assert.equal(slashQuery(''), null);
});

test('an empty query lists everything, grouped, quick actions first', () => {
  const groups = filterSlash('', actions, commands);
  assert.deepEqual(groups.actions.map((a) => a.id), ['continue', 'run-tests']);
  assert.deepEqual(groups.skills.map((c) => c.name), ['tools:review', 'deploy']);
  assert.deepEqual(groups.commands.map((c) => c.name), ['pre-review', 'review', 'prompts:draft']);
  assert.deepEqual(slashOptions(groups), [
    'Continue from where you left off.', 'Run the relevant tests.',
    '/tools:review ', '/deploy ', '/pre-review ', '/review ', '/prompts:draft ',
  ]);
});

test('typing narrows every group case-insensitively and ranks prefix matches first', () => {
  const groups = filterSlash('REV', actions, commands);
  assert.deepEqual(groups.actions, []);
  // "tools:review" counts as a prefix match on its name after the namespace.
  assert.deepEqual(groups.skills.map((c) => c.name), ['tools:review']);
  assert.deepEqual(groups.commands.map((c) => c.name), ['review', 'pre-review']);
  assert.deepEqual(filterSlash('draft', actions, commands).commands.map((c) => c.insert), ['/prompts:draft ']);
  assert.deepEqual(filterSlash('run', actions, commands).actions.map((a) => a.id), ['run-tests']);
});

test('missing lists still give quick actions', () => {
  const groups = filterSlash('', actions, null);
  assert.equal(groups.actions.length, 2);
  assert.deepEqual(groups.skills, []);
  assert.deepEqual(filterSlash('', null, null), { actions: [], skills: [], commands: [] });
});

test('error recovery tells an old desktop to update and does not repeat the daemon\'s own advice', () => {
  assert.match(commandsRecovery('Unsupported remote command'), /Update Noyce/);
  assert.equal(commandsRecovery('WSL distribution Ubuntu is not running. Open a Ubuntu terminal, then retry.'), '');
  assert.match(commandsRecovery('the desktop did not answer'), /Quick actions still work/);
});

const { commandFor, planCommand } = await import(new URL('../app-ui/shell/slash-menu.ts', import.meta.url));

test('a sent message finds its listed command by exact name', () => {
  const list = [{ ...cmd('command', 'usage'), run: 'terminal' }, cmd('command', 'review')];
  assert.equal(commandFor('/usage', list)?.name, 'usage');
  assert.equal(commandFor('  /review the diff', list)?.name, 'review');
  assert.equal(commandFor('/use', list), null);
  assert.equal(commandFor('see /usage', list), null);
  assert.equal(commandFor('/usage', null), null);
});

test('every command has a plan, and none is dropped without a notice', () => {
  const terminal = { ...cmd('command', 'status'), run: 'terminal' };
  assert.deepEqual(planCommand(null, 'protocol'), { action: 'send' });
  assert.deepEqual(planCommand(cmd('command', 'review'), 'protocol'), { action: 'send' });
  const inTerminal = planCommand(terminal, 'terminal');
  assert.equal(inTerminal.action, 'send-and-open-terminal');
  assert.match(inTerminal.notice, /runs in the agent's terminal/);
  const protocol = planCommand(terminal, 'protocol');
  assert.equal(protocol.action, 'explain');
  assert.match(protocol.notice, /was not sent/);
  assert.match(protocol.notice, /Reopen in terminal/);
  assert.equal(planCommand({ ...terminal, run: 'limits' }, 'protocol').action, 'show-limits');
  for (const plan of [inTerminal, protocol]) assert.ok(!plan.notice.includes('—'));
});

const { shellQuery, shellCommand, planShell, shellModeSupported } = await import(new URL('../app-ui/shell/slash-menu.ts', import.meta.url));

test('shell mode activates on leading ! and routes by host', () => {
  assert.equal(shellQuery('!'), '');
  assert.equal(shellQuery('!git status'), 'git status');
  assert.equal(shellQuery('  ! ls'), 'ls');
  assert.equal(shellQuery('run !ls'), null);
  assert.equal(shellCommand('!'), null);
  assert.equal(shellCommand('!   '), null);
  assert.equal(shellCommand('!git status'), 'git status');

  // The UI never sends raw "!": it sends the command with an explicit shell flag.
  for (const host of ['protocol', 'terminal', null]) {
    assert.deepEqual(planShell('!git status', host, true), { action: 'send-shell', command: 'git status' });
    const refused = planShell('!git status', host, false);
    assert.equal(refused.action, 'explain');
    assert.doesNotMatch(refused.notice, /Runs in the agent's terminal|runs in the agent's terminal/);
    assert.ok(!refused.notice.includes('\u2014'));
    assert.deepEqual(planShell('hello', host, true), { action: 'send' });
    assert.deepEqual(planShell('!', host, true), { action: 'send' });
  }
});

test('Codex skills ($name) appear in the Skills group and are not matched as slash commands', () => {
  const codexSkill = { kind: 'skill', name: 'lint', insert: '$lint ', description: 'Lint repo', source: 'project' };
  const groups = filterSlash('li', actions, [codexSkill]);
  assert.deepEqual(groups.skills.map((s) => s.insert), ['$lint ']);
  assert.equal(commandFor('$lint ', [codexSkill]), null);
});

test('shell mode needs the shell_mode capability on a remote host, and is on for the local one', () => {
  assert.equal(shellModeSupported(undefined), true);
  assert.equal(shellModeSupported({ capabilities: null }), false);
  assert.equal(shellModeSupported({ capabilities: { features: { files: true } } }), false);
  assert.equal(shellModeSupported({ capabilities: { features: { shell_mode: true } } }), true);
});
