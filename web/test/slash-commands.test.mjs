import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  normalizeSlashProvider,
  providerSlashCommands,
  filterProviderSlashCommands,
  mergeProviderCommands,
  shouldSendSlashOnEnter,
} = await import(new URL('../app-ui/ui/slash-commands.ts', import.meta.url));

test('normalizes provider ids across aliases and generic CLIs', () => {
  assert.equal(normalizeSlashProvider('claude'), 'claude-code');
  assert.equal(normalizeSlashProvider('claude-code'), 'claude-code');
  assert.equal(normalizeSlashProvider('codex'), 'codex');
  assert.equal(normalizeSlashProvider('agy'), 'antigravity');
  assert.equal(normalizeSlashProvider('antigravity'), 'antigravity');
  assert.equal(normalizeSlashProvider('opencode'), 'opencode');
  assert.equal(normalizeSlashProvider('generic-cli'), 'generic-cli');
  assert.equal(normalizeSlashProvider('generic-cli:aider'), 'generic-cli');
});

test('each provider exposes its expected slash commands including /btw', () => {
  const names = (provider) => providerSlashCommands(provider).map((c) => c.name);

  assert.deepEqual(names('claude-code'), ['btw', 'compact', 'clear', 'plan', 'cost', 'model', 'status', 'review']);
  assert.deepEqual(names('codex'), ['btw', 'compact', 'clear', 'plan', 'review', 'status', 'model', 'diff']);
  assert.deepEqual(names('antigravity'), ['btw', 'compact', 'plan', 'goal', 'schedule', 'browser', 'grill-me', 'teamwork', 'learn', 'boost']);
  assert.deepEqual(names('opencode'), ['btw', 'help']);
  assert.deepEqual(names('generic-cli:aider'), ['btw']);
});

test('prefix matching finds /btw on Claude Code, Codex, and Antigravity', () => {
  for (const provider of ['claude-code', 'codex', 'antigravity', 'opencode', 'generic-cli']) {
    const matches = filterProviderSlashCommands(provider, 'bt');
    assert.equal(matches[0]?.name, 'btw');
    assert.equal(matches[0]?.insert, '/btw ');
  }
  assert.equal(filterProviderSlashCommands('claude-code', 'diff').length, 0);
  assert.equal(filterProviderSlashCommands('codex', 'diff')[0]?.name, 'diff');
  assert.equal(filterProviderSlashCommands('antigravity', 'gr')[0]?.name, 'grill-me');
});

test('merges daemon commands without duplicating built-in names and works when daemon list is null', () => {
  const offline = mergeProviderCommands('claude-code', null);
  assert.ok(offline.some((c) => c.name === 'btw'));

  const daemon = [
    { kind: 'command', name: 'compact', insert: '/compact ', description: 'Daemon compact', source: 'agent', run: 'terminal' },
    { kind: 'skill', name: 'custom-skill', insert: '/custom-skill ', description: 'Project skill', source: 'project' },
  ];
  const merged = mergeProviderCommands('claude-code', daemon);
  const compacts = merged.filter((c) => c.name === 'compact');
  assert.equal(compacts.length, 1);
  assert.equal(compacts[0].source, 'agent');
  assert.equal(compacts[0].run, 'terminal');
  assert.ok(merged.some((c) => c.name === 'btw' && c.source === 'builtin'));
  assert.ok(merged.some((c) => c.name === 'custom-skill'));
  // Only what the agent reported (and /btw): no catalog command it did not list.
  assert.ok(!merged.some((c) => c.name === 'cost' || c.name === 'review'));
});

test('a generic CLI is offered no agent commands it may not have', () => {
  assert.deepEqual(mergeProviderCommands('generic-cli:aider', null).map((c) => c.name), ['btw']);
});

test('Enter completes partial slash input and sends exact slash commands cleanly', () => {
  assert.equal(shouldSendSlashOnEnter('/b', ['/btw '], -1), false);
  assert.equal(shouldSendSlashOnEnter('/btw', ['/btw '], -1), true);
  assert.equal(shouldSendSlashOnEnter('/compact', ['/compact '], 0), true);
  assert.equal(shouldSendSlashOnEnter('/c', ['/compact ', '/clear '], 0), false);
  assert.equal(shouldSendSlashOnEnter('/c', ['/compact ', '/clear '], -1), true);
});
