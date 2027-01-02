import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { register } from 'node:module';
import { chatsOnly, mergeMessagesDelta, mergeSessionsDelta } from '../app-ui/data/delta-sync.ts';

register('./ts-resolve-hook.mjs', import.meta.url);
const { OfflineChatStore } = await import(new URL('../app-ui/data/offline-history.ts', import.meta.url));

function memoryIdb() {
  const stores = new Map();
  const makeStore = (name) => {
    if (!stores.has(name)) stores.set(name, new Map());
    const map = stores.get(name);
    const reqOf = (val) => {
      const req = { result: val, error: null, onsuccess: null, onerror: null };
      queueMicrotask(() => req.onsuccess?.());
      return req;
    };
    return {
      get: (k) => reqOf(map.get(k)),
      put: (v, k) => reqOf(map.set(k, v)),
      delete: (k) => reqOf(map.delete(k)),
      clear: () => reqOf(map.clear()),
      getAllKeys: () => reqOf([...map.keys()]),
      getAll: () => reqOf([...map.values()]),
    };
  };
  const db = {
    objectStoreNames: { contains: (name) => stores.has(name) },
    createObjectStore: (name) => { if (!stores.has(name)) stores.set(name, new Map()); },
    transaction: (_names, _mode) => {
      const tx = {
        oncomplete: null,
        onerror: null,
        onabort: null,
        objectStore: (name) => makeStore(name),
      };
      queueMicrotask(() => tx.oncomplete?.());
      return tx;
    },
    close: () => undefined,
  };
  return {
    stores,
    open: () => {
      const req = { result: db, error: null, onupgradeneeded: null, onsuccess: null, onerror: null };
      queueMicrotask(() => {
        if (stores.size === 0 || !stores.has('topics')) req.onupgradeneeded?.();
        req.onsuccess?.();
      });
      return req;
    },
  };
}

test('topics store persists sessions, limits, settings with cursor per scope and wipes on unpair or sign-out', async () => {
  const idb = memoryIdb();
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => 10_000, isEnabled: () => true });
  const scopeA = { owner: 'u1', desktopId: 'd1' };
  const scopeB = { owner: 'u1', desktopId: 'd2' };

  await store.saveTopic(scopeA, 'sessions', [{ id: 'c1', title: 'One' }], '100:5');
  await store.saveTopic(scopeA, 'limits', [{ provider: 'claude', name: 'Claude', windows: [] }], '100:5');
  await store.saveTopic(scopeB, 'settings', { theme: 'dark' }, '200:1');

  const gotA = await store.getTopic(scopeA, 'sessions');
  assert.equal(gotA?.cursor, '100:5');
  assert.deepEqual(gotA?.data, [{ id: 'c1', title: 'One' }]);

  // Unpair d1 wipes only d1
  await store.clearScope('u1', 'd1');
  assert.equal(await store.getTopic(scopeA, 'sessions'), null);
  assert.equal(await store.getTopic(scopeA, 'limits'), null);
  assert.deepEqual((await store.getTopic(scopeB, 'settings'))?.data, { theme: 'dark' });

  // Sign-out wipes all scopes
  await store.clearAll();
  assert.equal(await store.getTopic(scopeB, 'settings'), null);
});

test('mergeSessionsDelta merges updates and deletions, and falls back to full list for older desktops', () => {
  const c1 = { id: 'c1', title: 'Old', agent: 'claude-code', project: 'p', state: 'idle', lastAt: '2026-12-10T00:00:01Z', subagents: [] };
  const c2 = { id: 'c2', title: 'Gone', agent: 'claude-code', project: 'p', state: 'idle', lastAt: '2026-12-10T00:00:02Z', subagents: [] };
  const fromRow = (r) => ({ id: r.id, title: r.title, agent: 'claude-code', project: 'p', state: 'idle', lastAt: r.last_event_at, subagents: [] });

  const delta = mergeSessionsDelta([c1, c2], {
    delta: true,
    deleted: ['c2'],
    sessions: [
      { id: 'c1', title: 'Updated', last_event_at: '2026-12-10T00:00:03Z' },
      { id: 'c3', title: 'New', last_event_at: '2026-12-10T00:00:04Z' },
    ],
  }, fromRow);
  assert.deepEqual(delta.map((c) => [c.id, c.title]), [['c3', 'New'], ['c1', 'Updated']]);

  // Older desktop without `delta: true` replaces full list
  const full = mergeSessionsDelta([c1, c2], {
    sessions: [{ id: 'c9', title: 'Only', last_event_at: '2026-12-10T00:00:05Z' }],
  }, fromRow);
  assert.deepEqual(full.map((c) => c.id), ['c9']);
});

// The owner's report: the phone listed a chat's subagents as chats, the desktop did not.
test('a subagent row is never a chat in the phone list: not in a full list, not in what changed, not in a saved list', () => {
  const fromRow = (r) => ({
    id: r.id, title: r.title, agent: 'claude-code', project: 'p', state: 'idle', lastAt: r.last_event_at,
    ...(r.parent_session_id && { parentSessionId: r.parent_session_id }),
    subagents: (r.subagents || []).map((s) => ({ id: s.id, title: s.title, agent: 'claude-code', project: 'p', state: 'idle', lastAt: s.last_event_at, parentSessionId: r.id, subagents: [] })),
  });
  const helper = { id: 'claude-code:agent-1', title: 'Check the redirect URLs', last_event_at: '2026-12-10T00:00:05Z', parent_session_id: 'claude-code:native' };
  // A chat started in Noyce is listed under Noyce's id; its subagent names the agent's own session.
  const chat = { id: 'claude-code-1', title: 'Fix sign-in', last_event_at: '2026-12-10T00:00:04Z', subagents: [helper] };
  const names = (list) => list.map((c) => [c.id, c.subagents.map((s) => s.id)]);

  const full = mergeSessionsDelta([], { sessions: [helper, chat] }, fromRow);
  assert.deepEqual(names(full), [['claude-code-1', ['claude-code:agent-1']]]);

  const changed = mergeSessionsDelta(full, { delta: true, sessions: [helper] }, fromRow);
  assert.deepEqual(names(changed), [['claude-code-1', ['claude-code:agent-1']]]);

  // A list saved while the computer still sent subagents as rows loses them at the next read.
  const saved = [fromRow(helper), fromRow(chat)];
  assert.deepEqual(names(mergeSessionsDelta(saved, { delta: true, sessions: [] }, fromRow)), [['claude-code-1', ['claude-code:agent-1']]]);
  assert.deepEqual(names(chatsOnly(saved)), [['claude-code-1', ['claude-code:agent-1']]]);
  // Nothing to leave out: the same list, so a screen that holds it does not draw again.
  assert.equal(chatsOnly(full), full);
});

test('the phone list leaves subagent rows out on every path: live, saved and the desktop snapshot', () => {
  const account = readFileSync(new URL('../app-ui/data/account.ts', import.meta.url), 'utf8');
  assert.match(account, /const idle = \(list: Chat\[\]\): Chat\[\] => chatsOnly\(list\)/);
  assert.match(account, /mergeSessionsDelta\(base, reply as /);
  assert.match(account, /\(snap\.sessions \|\| \[\]\)\.filter\(\(s\) => !s\.parent_session_id\)/);
});

test('mergeMessagesDelta merges updated/new messages by id and falls back on full read', () => {
  const m1 = { id: 'e1', role: 'user', text: 'hi', tool: null, at: '2026-12-10T00:00:01Z' };
  const m2 = { id: 'e2', role: 'assistant', text: 'hel', tool: null, at: '2026-12-10T00:00:02Z' };
  const m2Updated = { id: 'e2', role: 'assistant', text: 'hello!', tool: null, at: '2026-12-10T00:00:02Z' };
  const m3 = { id: 'e3', role: 'user', text: 'next', tool: null, at: '2026-12-10T00:00:03Z' };

  const merged = mergeMessagesDelta([m1, m2], [m2Updated, m3], true);
  assert.deepEqual(merged.map((m) => [m.id, m.text]), [['e1', 'hi'], ['e2', 'hello!'], ['e3', 'next']]);

  const full = mergeMessagesDelta([m1, m2], [m3], false);
  assert.deepEqual(full.map((m) => m.id), ['e3']);
});

test('mergeMessagesDelta orders monotonically by seq when present', () => {
  const m1 = { id: 'e1', role: 'user', text: '1', tool: null, at: '2026-12-10T00:00:01Z', seq: 10 };
  const m3 = { id: 'e3', role: 'assistant', text: '3', tool: null, at: '2026-12-10T00:00:01Z', seq: 30 };
  const m2 = { id: 'e2', role: 'assistant', text: '2', tool: null, at: '2026-12-10T00:00:01Z', seq: 20 };

  const merged = mergeMessagesDelta([m1, m3], [m2], true);
  assert.deepEqual(merged.map((m) => [m.id, m.seq]), [['e1', 10], ['e2', 20], ['e3', 30]]);
});
