import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

// The same bytes as in crates/core/src/remote_crypto.rs and the Android app's SealedPushTest.
const BOX = 'AQEBAQEBAQEBAQEBDcP93uTTiSzr9pZAG1JSHYqZe5BhtQExAV42EEbWQ9Ku1ijZ7zP35TpcanY0kSUe44oE/QSN/hP7rjDX';

/** The service worker on a device that keeps `key`; answers what a push shows. */
async function shown(key, data) {
  const listeners = {}, notices = [];
  const later = (request) => { queueMicrotask(() => request.onsuccess?.()); return request; };
  const db = { transaction: () => ({ objectStore: () => ({ get: () => later({ result: key }) }) }), close() {} };
  const self = {
    addEventListener: (name, run) => { listeners[name] = run; },
    location: { origin: 'https://noyce.dev' },
    registration: { showNotification: async (title, options) => { notices.push({ title, body: options.body, icon: options.icon }); } },
  };
  const page = { self, indexedDB: { open: () => later({ result: db }) }, crypto, atob, TextEncoder, TextDecoder, Uint8Array, URL, console, caches: {}, fetch: () => {} };
  vm.runInNewContext(readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8'), page);
  let done;
  listeners.push({ data: { json: () => data }, waitUntil: (it) => { done = it; } });
  await done;
  return notices[0];
}

const push = { title: 'Jake', body: 'New message', tag: 't', data: { url: '/console#/jake' }, sealed: BOX };
const mine = { kid: '0a'.repeat(16), key: '07'.repeat(32) };

test('a browser opens what the computer sealed for it and shows it as from Jake', async () => {
  assert.deepEqual(await shown(mine, push), { title: 'Jake', body: 'Your build is red.', icon: '/icons/jake-192.png' });
});

test('without the right key the plain sentence is shown', async () => {
  for (const key of [undefined, { ...mine, key: '08'.repeat(32) }])
    assert.equal((await shown(key, push)).body, 'New message');
  const plain = { title: 'Noyce', body: 'Codex is done.', data: { url: '/console' } };
  assert.deepEqual(await shown(mine, plain), { title: 'Noyce', body: 'Codex is done.', icon: '/icons/noyce-192.png' });
});
