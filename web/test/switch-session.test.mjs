import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  applySwitchedChatPane,
  carrySwitchedChat,
  replaceSwitchedChatView,
  switchedSessionId,
} = await import(new URL('../app-ui/screens/switchSession.ts', import.meta.url));
const { defaultLayout } = await import(new URL('../app-ui/ui/workspace-layout.ts', import.meta.url));

test('switchedSessionId extracts a non-empty target session id', () => {
  assert.equal(switchedSessionId(undefined), null);
  assert.equal(switchedSessionId({}), null);
  assert.equal(switchedSessionId({ sessionId: '  ' }), null);
  assert.equal(switchedSessionId({ sessionId: 'switch-42' }), 'switch-42');
});

test('replaceSwitchedChatView swaps the switched id in place without duplicates', () => {
  assert.deepEqual(replaceSwitchedChatView(['c1', 'c2'], 'c1', 'c3'), ['c3', 'c2']);
  assert.deepEqual(replaceSwitchedChatView(['c1', 'c2'], 'c1', 'c2'), ['c2']);
  assert.deepEqual(replaceSwitchedChatView(['c1'], 'missing', 'c3'), ['c1']);
});

test('applySwitchedChatPane renames the pane in the workspace grid to preserve placement', () => {
  const layout = {
    ...defaultLayout,
    grid: {
      rowWeights: [1, 1],
      rowColWeights: [[1, 1], [1, 1]],
      cells: [
        { row: 0, col: 0, tabs: ['chat'], active: 'chat' },
        { row: 0, col: 1, tabs: ['chat:old-1'], active: 'chat:old-1' },
        { row: 1, col: 1, tabs: ['git'], active: 'git' },
      ],
    },
  };

  const unchanged = applySwitchedChatPane({ fromId: 'old-1', toId: 'old-1', views: ['old-1'], layout });
  assert.equal(unchanged.changed, false);
  assert.equal(unchanged.layout, layout);

  const next = applySwitchedChatPane({ fromId: 'old-1', toId: 'new-1', views: ['old-1'], layout });
  assert.equal(next.changed, true);
  assert.deepEqual(next.views, ['new-1']);
  assert.deepEqual(next.layout.grid.cells.map((c) => c.tabs), [['chat'], ['chat:new-1'], ['git']]);
  assert.equal(next.layout.grid.cells[1].row, 0);
  assert.equal(next.layout.grid.cells[1].col, 1);
});

test('carrySwitchedChat keeps the active chat mounted across route transition before refresh', () => {
  const chat = { id: 'claude-1', agent: 'claude-code', title: 'Fix bug', project: 'noyce', state: 'idle', lastAt: '', subagents: [] };
  const carried = carrySwitchedChat(chat, 'switch-99');
  assert.equal(carried.route, 'switch-99');
  assert.equal(carried.misses, 0);
  assert.equal(carried.chat.id, 'switch-99');
  assert.equal(carried.chat.title, 'Fix bug');
});
