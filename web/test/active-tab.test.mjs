import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { activeTab } = await import(new URL('../app-ui/shell/active-tab.ts', import.meta.url));

test('the phone tab bar marks exactly one tab', () => {
  assert.equal(activeTab('insights', true, false), 'chats', 'the chat list open over Insights is the Chats tab only');
  assert.equal(activeTab('insights', false, false), 'settings');
  assert.equal(activeTab('chat', false, true), 'settings');
  assert.equal(activeTab('tasks', true, false), 'chats');
  assert.equal(activeTab('tasks', false, false), 'tasks');
  assert.equal(activeTab('hosts', false, false), 'hosts');
  assert.equal(activeTab('home', false, false), 'chats');
});
