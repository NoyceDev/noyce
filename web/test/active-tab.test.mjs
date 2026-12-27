import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { activeTab } = await import(new URL('../app-ui/shell/active-tab.ts', import.meta.url));

test('the phone tab bar marks exactly one tab', () => {
  assert.equal(activeTab('tasks', true, false), 'home', 'Home open over Tasks is the Home tab only');
  assert.equal(activeTab('chat', false, true), 'settings');
  assert.equal(activeTab('tasks', false, false), 'tasks');
  assert.equal(activeTab('jake', false, false), 'jake');
  for (const view of ['home', 'chat', 'insights', 'hosts', 'running', 'pulls', 'automations', 'browser']) {
    assert.equal(activeTab(view, false, false), 'home', `${view} is opened from Home`);
  }
});
