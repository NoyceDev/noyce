import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import test from 'node:test';
import { register } from 'node:module';
import { mergeMessagesDelta, mergeSessionsDelta } from '../app-ui/data/delta-sync.ts';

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
