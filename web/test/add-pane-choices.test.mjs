import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { addPaneChoices } = await import(new URL('../app-ui/screens/addPaneChoices.ts', import.meta.url));

const chat = (id, over = {}) => ({ id, title: id, agent: 'codex', project: 'p', state: 'idle', lastAt: '2026-01-01T00:00:00Z', subagents: [], ...over });

test('the attach list is exactly the running chats, newest first, without the current chat', () => {
  const list = [
    chat('old', { managed: true, state: 'idle' }),
    chat('a', { managed: true, state: 'running', lastAt: '2026-02-01T00:00:00Z' }),
    chat('b', { hostedId: 'h-b', state: 'running', lastAt: '2026-03-01T00:00:00Z' }),
    chat('w', { managed: true, state: 'waiting', lastAt: '2026-04-01T00:00:00Z' }),
    chat('cur', { managed: true, state: 'running' }),
    chat('ended', { managed: true, state: 'idle' }),
    chat('outside', { managed: false, state: 'running' }),
    chat('outside-idle', { managed: false, state: 'idle' }),
  ];
  const { attachable, outside } = addPaneChoices(list, 'cur');
  assert.deepEqual(attachable.map((c) => c.id), ['w', 'b', 'a']);
  assert.deepEqual(outside.map((c) => c.id), ['outside']);
});

test('running subagents are included and nothing running gives empty groups', () => {
  const parent = chat('p', { state: 'idle', managed: true, subagents: [chat('s', { managed: true, state: 'running' })] });
  assert.deepEqual(addPaneChoices([parent], 'x').attachable.map((c) => c.id), ['s']);
  assert.deepEqual(addPaneChoices([chat('i', { managed: true })], 'x'), { attachable: [], outside: [] });
});

const { isActive, ACTIVE_WINDOW_MS, dotState } = await import(new URL('../app-ui/data/activity.ts', import.meta.url));

test('the shared 15-minute active window decides the dot and the attach list together', () => {
  const now = Date.parse('2026-12-03T12:00:00Z');
  const ago = (min) => new Date(now - min * 60000).toISOString();
  assert.equal(ACTIVE_WINDOW_MS, 15 * 60 * 1000);
  const ten = chat('ten', { managed: true, lastAt: ago(10) });
  const twenty = chat('twenty', { managed: true, lastAt: ago(20) });
  assert.equal(isActive(ten, now), true);
  assert.equal(isActive(twenty, now), false);
  assert.equal(dotState(ten, now), 'running');
  assert.equal(dotState(twenty, now), 'none');
  assert.equal(dotState(chat('w', { state: 'waiting', lastAt: ago(99) }), now), 'waiting');
  assert.deepEqual(addPaneChoices([ten, twenty], 'x', now).attachable.map((c) => c.id), ['ten']);
});
