import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildPaletteItems, createFileSearcher, shortcutAction } from '../app-ui/shell/quick-open.ts';

test('shortcutAction maps Ctrl/Cmd+K, P, and Shift+P without colliding', () => {
  assert.equal(shortcutAction({ ctrlKey: true, metaKey: false, shiftKey: false, altKey: false, key: 'k' }), 'search');
  assert.equal(shortcutAction({ ctrlKey: false, metaKey: true, shiftKey: false, altKey: false, key: 'p' }), 'quick-open');
  assert.equal(shortcutAction({ ctrlKey: true, metaKey: false, shiftKey: true, altKey: false, key: 'P' }), 'commands');
  assert.equal(shortcutAction({ ctrlKey: true, metaKey: false, shiftKey: false, altKey: true, key: 'p' }), null);
});

test('buildPaletteItems filters commands on > prefix and ranks tabs/panes/files/chats/workspaces in quick open', () => {
  const items = buildPaletteItems({
    query: '>reset',
    mode: 'quick-open',
    tabs: [{ path: 'src/reset.ts', name: 'reset.ts', activate: () => {} }],
    panes: [{ id: 'chat', title: 'Chat', activate: () => {} }],
    workspaces: [{ id: 'ws-1', name: 'gnomcode', activate: () => {} }],
    chats: [{ id: 'c-1', title: 'Fix reset', project: 'gnomcode', lastAt: '2026-12-01T10:00:00Z', activate: () => {} }],
    files: [{ path: 'src/reset.ts', name: 'reset.ts', activate: () => {} }],
    commands: [
      { id: 'reset-layout', title: 'Reset layout', detail: 'Layout', activate: () => {} },
      { id: 'toggle-sidebar', title: 'Hide sidebar', detail: 'Navigation', activate: () => {} },
    ],
  });
  assert.equal(items.length, 1);
  assert.equal(items[0].id, 'reset-layout');

  const all = buildPaletteItems({
    query: 'chat',
    mode: 'quick-open',
    tabs: [{ path: 'src/Chat.tsx', name: 'Chat.tsx', activate: () => {} }],
    panes: [{ id: 'chat', title: 'Chat', activate: () => {} }],
    workspaces: [{ id: 'ws-1', name: 'chat-app', activate: () => {} }],
    chats: [{ id: 'c-1', title: 'Chat bug', project: 'gnomcode', lastAt: '2026-12-01T10:00:00Z', activate: () => {} }],
    files: [{ path: 'src/ChatTools.tsx', name: 'ChatTools.tsx', activate: () => {} }],
    commands: [{ id: 'new-chat', title: 'New chat', detail: 'Navigation', activate: () => {} }],
  });
  assert.deepEqual(all.map((item) => item.kind), ['Tab', 'Pane', 'Workspace', 'Chat', 'File', 'Command']);
});

test('createFileSearcher caches per project, cancels stale responses on project switch, and surfaces errors', async () => {
  let resolveSlow;
  let calls = 0;
  const search = createFileSearcher(async (chatId, dir) => {
    calls++;
    if (chatId === 'slow') {
      return new Promise((resolve) => { resolveSlow = resolve; });
    }
    if (chatId === 'broken') {
      throw new Error('Workspace offline');
    }
    return [{ name: 'App.tsx', path: dir ? `${dir}/App.tsx` : 'src/App.tsx', kind: 'file' }];
  });

  const token1 = { cancelled: false };
  const pending = search('slow', 'app', token1);
  token1.cancelled = true;
  resolveSlow([{ name: 'Old.tsx', path: 'Old.tsx', kind: 'file' }]);
  const stale = await pending;
  assert.equal(stale.cancelled, true);
  assert.deepEqual(stale.files, []);

  const token2 = { cancelled: false };
  const fresh = await search('fast', 'app', token2);
  assert.equal(fresh.cancelled, false);
  assert.deepEqual(fresh.files.map((f) => f.path), ['src/App.tsx']);

  await search('fast', 'app', { cancelled: false });
  assert.equal(calls, 2);

  const failed = await search('broken', 'app', { cancelled: false });
  assert.equal(failed.error, 'Workspace offline');
});
