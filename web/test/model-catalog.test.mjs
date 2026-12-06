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
