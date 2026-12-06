import test from 'node:test';
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import {
  OfflineChatStore,
  OFFLINE_CHAT_LIMIT,
  OFFLINE_TTL_MS,
  OFFLINE_ATTACHMENT_MAX_BYTES,
  OFFLINE_ATTACHMENT_TOTAL_BYTES,
} from '../app-ui/data/offline-history.ts';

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
        if (stores.size === 0) req.onupgradeneeded?.();
        req.onsuccess?.();
      });
      return req;
    },
  };
}

const SCOPE = { owner: 'user-1', desktopId: 'desk-1' };

test('encrypts chats at rest with non-extractable key and works for all agents', async () => {
  const idb = memoryIdb();
  let clock = 1_700_000_000_000;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => clock, isEnabled: () => true });

  const agents = ['claude-code', 'codex', 'antigravity', 'opencode', 'generic-cli'];
  for (let i = 0; i < agents.length; i++) {
    const agent = agents[i];
    await store.saveChat(
      SCOPE,
      {
        id: `chat-${i}`,
        title: `Secret ${agent} title`,
        agent,
        project: 'noyce',
        state: 'running',
        lastAt: new Date(clock + i * 1000).toISOString(),
        subagents: [],
      },
      [{ id: `m-${i}`, role: 'assistant', text: `Secret response from ${agent}`, tool: null, at: new Date(clock).toISOString() }],
      i === 0,
    );
  }

  // Raw IndexedDB records must not contain plaintext titles or message bodies.
  const rawChats = [...idb.stores.get('chats').values()];
  assert.equal(rawChats.length, agents.length);
  for (const row of rawChats) {
    const bytes = Buffer.from(row.ciphertext).toString('utf8');
    assert.equal(bytes.includes('Secret'), false);
  }
  const masterKey = idb.stores.get('keys').get('master');
  assert.equal(masterKey.extractable, false);

  const listed = await store.listChats(SCOPE);
  assert.equal(listed.chats.length, agents.length);
  assert.equal(listed.chats[0].id, 'chat-4');
  assert.equal(listed.chats[0].state, 'idle');

  const got = await store.getChat(SCOPE, 'chat-0');
  assert.ok(got);
  assert.equal(got.chat.state, 'idle');
  assert.equal(got.hasMoreOnDesktop, true);
  assert.equal(got.messages[0].text, 'Secret response from claude-code');
});

test('keeps at most 30 chats and evicts oldest with their attachments', async () => {
  const idb = memoryIdb();
  let clock = 1_700_000_000_000;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => clock, isEnabled: () => true });

  for (let i = 0; i < OFFLINE_CHAT_LIMIT + 5; i++) {
    const lastAt = new Date(clock + i * 60_000).toISOString();
    await store.saveChat(
      SCOPE,
      { id: `c-${i}`, title: `Chat ${i}`, agent: 'codex', project: 'p', state: 'idle', lastAt, subagents: [] },
      [{ id: `m-${i}`, role: 'user', text: `msg ${i}`, tool: null, at: lastAt }],
      false,
    );
    await store.saveAttachment(SCOPE, `c-${i}`, `/tmp/${i}.txt`, {
      path: `/tmp/${i}.txt`, name: `${i}.txt`, kind: 'text', language: '', content: `body-${i}`, attachment: true,
    });
  }

  const listed = await store.listChats(SCOPE);
  assert.equal(listed.chats.length, OFFLINE_CHAT_LIMIT);
  assert.equal(await store.getChat(SCOPE, 'c-0'), null);
  assert.equal(await store.getAttachment(SCOPE, 'c-0', '/tmp/0.txt'), null);
  assert.ok(await store.getChat(SCOPE, `c-${OFFLINE_CHAT_LIMIT + 4}`));
  assert.ok(await store.getAttachment(SCOPE, `c-${OFFLINE_CHAT_LIMIT + 4}`, `/tmp/${OFFLINE_CHAT_LIMIT + 4}.txt`));
});

test('expires old copies after TTL and prunes deleted chats', async () => {
  const idb = memoryIdb();
  let clock = 1_700_000_000_000;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => clock, isEnabled: () => true });

  await store.saveChat(
    SCOPE,
    { id: 'old', title: 'Old', agent: 'claude-code', project: 'p', state: 'idle', lastAt: new Date(clock).toISOString(), subagents: [] },
    [{ id: 'm1', role: 'user', text: 'hi', tool: null, at: new Date(clock).toISOString() }],
    false,
  );
  clock += OFFLINE_TTL_MS + 1000;
  await store.saveChat(
    SCOPE,
    { id: 'fresh', title: 'Fresh', agent: 'antigravity', project: 'p', state: 'idle', lastAt: new Date(clock).toISOString(), subagents: [] },
    [{ id: 'm2', role: 'user', text: 'hey', tool: null, at: new Date(clock).toISOString() }],
    false,
  );

  assert.equal(await store.getChat(SCOPE, 'old'), null);
  assert.ok(await store.getChat(SCOPE, 'fresh'));

  await store.pruneDeletedChats(SCOPE, new Set(['other-id']));
  assert.equal(await store.getChat(SCOPE, 'fresh'), null);
});

test('enforces per-file and total attachment caps with oldest-first eviction and reports storage usage', async () => {
  const idb = memoryIdb();
  let clock = 1_700_000_000_000;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => clock, isEnabled: () => true });

  await store.saveAttachment(SCOPE, 'c1', 'too-big.png', {
    path: 'too-big.png', name: 'too-big.png', kind: 'image', language: '',
    data_url: 'a'.repeat(OFFLINE_ATTACHMENT_MAX_BYTES + 10), attachment: true,
  });
  assert.equal(await store.getAttachment(SCOPE, 'c1', 'too-big.png'), null);

  const chunk = 'x'.repeat(1_800_000);
  const count = Math.ceil(OFFLINE_ATTACHMENT_TOTAL_BYTES / 1_800_000) + 2;
  for (let i = 0; i < count; i++) {
    clock += 1000;
    await store.saveAttachment(SCOPE, 'c1', `f-${i}.txt`, {
      path: `f-${i}.txt`, name: `f-${i}.txt`, kind: 'text', language: '', content: chunk, attachment: true,
    });
  }

  assert.equal(await store.getAttachment(SCOPE, 'c1', 'f-0.txt'), null);
  assert.ok(await store.getAttachment(SCOPE, 'c1', `f-${count - 1}.txt`));

  const usage = await store.storageUsage();
  assert.ok(usage.bytes > 0);
  assert.ok(usage.bytes <= OFFLINE_ATTACHMENT_TOTAL_BYTES);

  await store.clearAll();
  const afterClear = await store.storageUsage();
  assert.equal(afterClear.bytes, 0);
  assert.equal(afterClear.chatCount, 0);
});

test('respects disabled setting and returns nothing', async () => {
  const idb = memoryIdb();
  let enabled = false;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, isEnabled: () => enabled });
  await store.saveChat(
    SCOPE,
    { id: 'c1', title: 'Hidden', agent: 'codex', project: 'p', state: 'idle', lastAt: new Date().toISOString(), subagents: [] },
    [],
    false,
  );
  assert.equal((await store.listChats(SCOPE)).chats.length, 0);
  assert.equal(await store.getChat(SCOPE, 'c1'), null);
});
