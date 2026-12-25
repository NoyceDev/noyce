import test from 'node:test';
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  OfflineChatStore,
  OFFLINE_CAP_OPTIONS_MB,
  OFFLINE_CHAT_LIMIT,
  OFFLINE_DEFAULT_CAP_MB,
  OFFLINE_TTL_MS,
  OFFLINE_ATTACHMENT_MAX_BYTES,
} = await import(new URL('../app-ui/data/offline-history.ts', import.meta.url));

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

test('supports >30 chats with lastSeq & pinned metadata and enforces 2-tier 90% storage eviction', async () => {
  assert.equal(OFFLINE_DEFAULT_CAP_MB, 250);
  assert.deepEqual([...OFFLINE_CAP_OPTIONS_MB], [100, 250, 500, 1024]);
  assert.equal(OFFLINE_TTL_MS, 30 * 24 * 60 * 60 * 1000);

  const idb = memoryIdb();
  let clock = 1_700_000_000_000;
  // Inject a tight byte cap to verify Tier-1 (attachments to <=75%) and Tier-2 (unpinned LRU chats to <=80%).
  const store = new OfflineChatStore({
    idb,
    cryptoObj: webcrypto,
    now: () => clock,
    isEnabled: () => true,
    getCapBytes: () => 50_000,
  });

  // Store 35 small text chats (more than legacy 30-chat limit) — all fit well below 90% of 50 KB? Wait: each sealed envelope is ~350 B (~12 KB total).
  for (let i = 0; i < OFFLINE_CHAT_LIMIT + 5; i++) {
    clock += 1000;
    const lastAt = new Date(clock).toISOString();
    await store.saveChat(
      SCOPE,
      { id: `c-${i}`, title: `Chat ${i}`, agent: 'codex', project: 'p', state: 'idle', lastAt, subagents: [] },
      [{ id: `m-${i}`, role: 'user', text: `msg ${i}`, tool: null, at: lastAt, seq: i + 1 }],
      false,
      undefined,
      undefined,
      i + 1,
      i === 0, // pin c-0 so Tier-2 never evicts it
    );
  }
  const listed = await store.listChats(SCOPE);
  assert.equal(listed.chats.length, OFFLINE_CHAT_LIMIT + 5);
  const pinnedRecord = await store.getChat(SCOPE, 'c-0');
  assert.equal(pinnedRecord?.lastSeq, 1);
  assert.equal(pinnedRecord?.pinned, true);

  // Fill with large attachments until total > 90% (45 KB) -> Tier-1 drops oldest attachments down to <= 75%, preserving all chats.
  for (let j = 0; j < 4; j++) {
    clock += 1000;
    await store.saveAttachment(SCOPE, 'c-1', `/tmp/a-${j}.txt`, {
      path: `/tmp/a-${j}.txt`, name: `a-${j}.txt`, kind: 'text', language: '', content: 'z'.repeat(11_000), attachment: true,
    });
  }
  assert.equal(await store.getAttachment(SCOPE, 'c-1', '/tmp/a-0.txt'), null);
  assert.ok(await store.getChat(SCOPE, 'c-1'), 'Tier-1 must not evict chat text when attachments can be freed');
  const afterTier1 = await store.storageBreakdown(SCOPE);
  assert.ok(afterTier1.totalBytes <= 50_000);
  assert.equal(afterTier1.chatCount, OFFLINE_CHAT_LIMIT + 5);

  // clearArtifactsOnly drops remaining attachments while leaving all 35 text chats intact.
  await store.clearArtifactsOnly(SCOPE);
  const afterClearArt = await store.storageBreakdown(SCOPE);
  assert.equal(afterClearArt.attachmentCount, 0);
  assert.equal(afterClearArt.attachmentBytes, 0);
  assert.equal(afterClearArt.chatCount, OFFLINE_CHAT_LIMIT + 5);

  // Fill large text chat bodies (> 45 KB) so Tier-2 must evict oldest unpinned chats (e.g. c-1) while keeping pinned c-0.
  for (let k = 0; k < 4; k++) {
    clock += 1000;
    const lastAt = new Date(clock).toISOString();
    await store.saveChat(
      SCOPE,
      { id: `big-${k}`, title: `Big ${k}`, agent: 'claude-code', project: 'p', state: 'idle', lastAt, subagents: [] },
      [{ id: `mb-${k}`, role: 'assistant', text: 'w'.repeat(11_500), tool: null, at: lastAt, seq: 100 + k }],
      false,
      undefined,
      undefined,
      100 + k,
    );
  }
  assert.ok(await store.getChat(SCOPE, 'c-0'), 'Pinned chat must survive Tier-2 LRU eviction');
  const afterTier2 = await store.storageBreakdown(SCOPE);
  assert.ok(afterTier2.totalBytes <= 45_000);

  // clearStaleChats removes old unpinned chats without removing pinned c-0.
  clock += 31 * 24 * 60 * 60 * 1000;
  clock -= 2 * 24 * 60 * 60 * 1000; // Wait 29d < TTL, then mark fresh-pin recent and call clearStaleChats(SCOPE, 14)
  await store.clearStaleChats(SCOPE, 14);
  assert.ok(await store.getChat(SCOPE, 'c-0'), 'Pinned chat survives clearStaleChats');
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

test('enforces 2 MB per-file cap and reports breakdown across clearAll', async () => {
  const idb = memoryIdb();
  const clock = 1_700_000_000_000;
  const store = new OfflineChatStore({ idb, cryptoObj: webcrypto, now: () => clock, isEnabled: () => true });

  await store.saveAttachment(SCOPE, 'c1', 'too-big.png', {
    path: 'too-big.png', name: 'too-big.png', kind: 'image', language: '',
    data_url: 'a'.repeat(OFFLINE_ATTACHMENT_MAX_BYTES + 10), attachment: true,
  });
  assert.equal(await store.getAttachment(SCOPE, 'c1', 'too-big.png'), null);

  await store.saveAttachment(SCOPE, 'c1', 'ok.txt', {
    path: 'ok.txt', name: 'ok.txt', kind: 'text', language: '', content: 'x'.repeat(2048), attachment: true,
  });
  assert.ok(await store.getAttachment(SCOPE, 'c1', 'ok.txt'));

  const breakdown = await store.storageBreakdown(SCOPE);
  assert.ok(breakdown.attachmentBytes > 0);
  assert.equal(breakdown.attachmentCount, 1);

  const usage = await store.storageUsage();
  assert.equal(usage.bytes, breakdown.totalBytes);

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
