import assert from 'node:assert/strict';
import { test } from 'node:test';

const store = new Map();
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
const { claudeModelName, claudeAliasOf, claudeAliasLabel, rememberClaudeModel } = await import('../app-ui/ui/format.ts');

test('full Claude model IDs read as family and version', () => {
  assert.equal(claudeModelName('claude-opus-5-5'), 'Opus 5.5');
  assert.equal(claudeModelName('claude-opus-5'), 'Opus 5');
  assert.equal(claudeModelName('claude-sonnet-5-5-20261001'), 'Sonnet 5.5');
  assert.equal(claudeModelName('claude-opus-5-5[1m]'), 'Opus 5.5 (1M context)');
  assert.equal(claudeModelName('gpt-6.1-sol'), '');
  assert.equal(claudeAliasOf('claude-opus-5[1m]'), 'opus[1m]');
});

test('an alias without a version shows the version its family last ran on', () => {
  assert.equal(claudeAliasLabel('opus', 'Opus'), 'Opus');
  rememberClaudeModel('claude-opus-5-5');
  rememberClaudeModel('claude-fable-5-2');
  assert.equal(claudeAliasLabel('opus', 'Opus'), 'Opus 5.5');
  assert.equal(claudeAliasLabel('opus[1m]', 'Opus (1M context)'), 'Opus 5.5 (1M context)');
  assert.equal(claudeAliasLabel('fable', 'Fable'), 'Fable 5.2');
  assert.equal(claudeAliasLabel('sonnet', 'Sonnet'), 'Sonnet');
  assert.equal(claudeAliasLabel('opus', 'Opus 6'), 'Opus 6');
});
