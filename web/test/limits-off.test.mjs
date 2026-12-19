import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { limitsFromViews } = await import(new URL('../app-ui/data/local.ts', import.meta.url));

const row = (provider, extra) => ({ provider, display_name: provider, plan: null, windows: [], headline_window: null, enable_hint: null, ...extra });

test('a provider with exact limits off says so and can be turned on, never a zero', () => {
  const [agy] = limitsFromViews([row('antigravity', { enable_hint: 'Limits are off for Antigravity.', enable_command: 'noyce limits enable antigravity' })]);
  assert.equal(agy.note, 'Limits are off for Antigravity.');
  assert.equal(agy.limitsOff, true);
  assert.equal(agy.headline, null);
  assert.deepEqual(agy.windows, []);
});

test('a provider waiting for its first reading is not called off', () => {
  const [claude] = limitsFromViews([row('claude-code', { enable_hint: 'Waiting for the first Claude reading.' })]);
  assert.equal(claude.note, 'Waiting for the first Claude reading.');
  assert.equal(claude.limitsOff, undefined);
  const [other] = limitsFromViews([row('gemini')]);
  assert.equal(other.note, 'No reading yet');
});
