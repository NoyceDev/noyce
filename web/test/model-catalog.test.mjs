import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as source from '../app-ui/data/source.ts';

test('shared catalog carries optional native effort choices for any provider', () => {
  const effort = { levels: ['low', 'high'], default: 'low' };
  assert.deepEqual(source.catalogModels([
    { agent: 'codex', models: [{ model: 'gpt-6.2-sol', display_name: 'GPT-6.2 Sol', reasoning_effort: effort }] },
    { agent: 'claude', models: [{ model: '@default', display_name: 'Default' }, { model: 'example', display_name: 'Example', reasoning_effort: effort }] },
  ]), [
    { agent: 'codex', id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol', reasoningEffort: effort },
    { agent: 'claude-code', id: 'example', name: 'Example', reasoningEffort: effort },
  ]);
});

test('the picker lists only agents whose CLI is where the chat runs, and keeps an existing chat\'s own agent', () => {
  const agents = source.catalogAgents([
    { agent: 'claude', name: 'Claude Code', installed: false, install_command: 'curl -fsSL https://claude.ai/install.sh | bash', message: 'Claude Code is not installed in WSL: Ubuntu.' },
    { agent: 'codex', name: 'OpenAI Codex', installed: true, install_command: 'npm install -g @openai/codex' },
    // An older desktop, or a distro that did not answer: unknown.
    { agent: 'antigravity', name: 'Antigravity' },
  ]);
  assert.deepEqual(agents['claude-code'], { name: 'Claude Code', installed: false, install: 'curl -fsSL https://claude.ai/install.sh | bash', message: 'Claude Code is not installed in WSL: Ubuntu.' });
  assert.equal(agents.antigravity.installed, null);
  // New chat: a missing CLI is left out; installed and unknown are listed.
  assert.equal(source.pickerRow(agents['claude-code'].installed, true, false), 'hidden');
  assert.equal(source.pickerRow(agents.codex.installed, false, false), 'show');
  assert.equal(source.pickerRow(agents.antigravity.installed, false, false), 'show');
  // Existing chat: its own agent stays, disabled; other missing agents are left out.
  assert.equal(source.pickerRow(false, true, true), 'disabled');
  assert.equal(source.pickerRow(false, false, true), 'hidden');
  // "No agent here" is the desktop's word, never read from an empty or filtered list (issue #719):
  // an older desktop says nothing, which is not known; an installed agent in the list is found.
  assert.deepEqual(source.modelCatalogOf([]), { models: [], notes: {}, agents: {}, agentFound: null });
  assert.equal(source.modelCatalogOf([{ agent: 'codex', installed: false }], true).agentFound, true);
  assert.equal(source.modelCatalogOf([{ agent: 'codex', installed: false }], false).agentFound, false);
  assert.equal(source.modelCatalogOf([{ agent: 'codex', installed: true }], false).agentFound, true);
});

test('the agent picker lists catalog agents with no limit readings; limits only decorate them', () => {
  const catalog = source.catalogAgents([
    { agent: 'claude', name: 'Claude Code', installed: true, models: [] },
    { agent: 'codex', name: 'OpenAI Codex', installed: false, models: [] },
    { agent: 'opencode', name: 'OpenCode', installed: true, models: [] },
  ]);
  assert.deepEqual(source.agentRows(null, catalog), [{ provider: 'claude-code', name: 'Claude Code' }, { provider: 'codex', name: 'Codex' }]);
  assert.deepEqual(source.agentRows([{ provider: 'codex', name: 'Codex' }, { provider: 'codex', name: 'Codex' }], catalog).map((r) => r.provider), ['codex', 'claude-code']);
  assert.deepEqual(source.agentRows([], null), []);
});
