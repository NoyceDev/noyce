import test from 'node:test';
import assert from 'node:assert/strict';
import { createCipheriv, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { fakeIdb } from './fake-idb.mjs';

// The same bytes as in crates/core/src/remote_crypto.rs and the Android app's SealedPushTest.
const BOX = 'AQEBAQEBAQEBAQEBDcP93uTTiSzr9pZAG1JSHYqZe5BhtQExAV42EEbWQ9Ku1ijZ7zP35TpcanY0kSUe44oE/QSN/hP7rjDX';
const mine = { kid: '0a'.repeat(16), key: '07'.repeat(32) };

/** This device's key for what Jake wrote, on a device that has his key (web/lib/push-key.ts). */
const his = { madeFor: '0c'.repeat(32), key: '09'.repeat(32) };

/** As the computer seals it. */
function seal(words, key = mine.key) {
  const nonce = randomBytes(12), cipher = createCipheriv('aes-256-gcm', Buffer.from(key, 'hex'), nonce);
  cipher.setAAD(Buffer.from('noyce-push-v1'));
  return Buffer.concat([nonce, cipher.update(JSON.stringify(words)), cipher.final(), cipher.getAuthTag()]).toString('base64');
}

/** The service worker on a device that keeps `kept`, with one console open. */
function worker(kept, more = {}) {
  const listeners = {}, notices = [], told = [];
  const idb = fakeIdb();
  idb.all['noyce-push'] = { key: new Map(Object.entries(kept)) };
  const self = {
    addEventListener: (name, run) => { listeners[name] = run; },
    location: { origin: 'https://noyce.dev' },
    registration: { showNotification: async (title, options) => { notices.push({ title, body: options.body, icon: options.icon }); } },
    clients: { matchAll: async () => [{ url: 'https://noyce.dev/console', postMessage: (it) => told.push(it) }] },
  };
  const page = { self, indexedDB: idb, crypto, atob, TextEncoder, TextDecoder, Uint8Array, URL, Response, console, setTimeout, caches: {}, fetch: () => {}, ...more };
  vm.runInNewContext(readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8'), page);
  const push = async (data) => {
    let done;
    listeners.push({ data: { json: () => data }, waitUntil: (it) => { done = it; } });
    await done;
    return notices.at(-1);
  };
  return { push, told, listeners, boxes: () => idb.all['noyce-push'].key.get('boxes') };
}
const shown = (key, data) => worker(key ? { mine: key } : {}).push(data);

const push = { title: 'Jake', body: 'New message', tag: 't', data: { url: '/console#/jake' }, sealed: BOX };

test('a browser opens what the computer sealed for it and shows it as from Jake', async () => {
  assert.deepEqual(await shown(mine, push), { title: 'Jake', body: 'Your build is red.', icon: '/icons/jake-192.png' });
});

test('without the right key the plain sentence is shown', async () => {
  for (const key of [undefined, { ...mine, key: '08'.repeat(32) }])
    assert.equal((await shown(key, push)).body, 'New message');
  const plain = { title: 'Noyce', body: 'Codex is done.', data: { url: '/console' } };
  assert.deepEqual(await shown(mine, plain), { title: 'Noyce', body: 'Codex is done.', icon: '/icons/noyce-192.png' });
});

test('what Jake wrote opens with the key made for him, and with no other once this device has it', async () => {
  const said = (words, key) => ({ title: 'Jake', body: 'New message', tag: 'jake', data: { url: '/console#/jake' }, sealed: seal(words, key) });
  const words = { title: 'Jake', body: 'The dentist is on Friday.' };
  assert.deepEqual(await worker({ mine, his }).push(said(words, his.key)), { title: 'Jake', body: 'The dentist is on Friday.', icon: '/icons/jake-192.png' });
  // The key for chats goes to whatever answers as a computer, so whoever has it could have
  // written this. A device with its key for him shows the plain sentence.
  assert.equal((await worker({ mine, his }).push(said(words, mine.key))).body, 'New message');
  assert.equal((await worker({ mine, his }).push(push)).body, 'New message');
  // A chat's words open as they always did, and not with the key that is only his.
  const chat = (key) => ({ title: 'Noyce', body: 'Codex is done.', tag: 'c1', data: { url: '/console#/chat/c1' }, sealed: seal({ title: 'Shop', body: 'Done.' }, key) });
  assert.equal((await worker({ mine, his }).push(chat(mine.key))).body, 'Done.');
  assert.equal((await worker({ mine, his }).push(chat(his.key))).body, 'Codex is done.');

  // For the page, his message is kept only when it opened as his.
  const message = { id: 'm1', agent: 'jake', at: '2026-12-26T10:00:00Z', text: 'The dentist is on Friday at nine.' };
  const whole = (about) => ({ ...words, desktop: 'd', chat: about, message });
  const sw = worker({ mine, his, owner: 'u1' });
  const real = said(whole('jake'), his.key);
  await sw.push(real);
  assert.deepEqual(sw.boxes().map((it) => [it.chat, it.sealed]), [['jake', real.sealed]]);
  // A chat's notification that names him inside, and one of his that names a chat.
  await sw.push({ ...chat(mine.key), sealed: seal(whole('jake'), mine.key) });
  await sw.push(said(whole('c1'), his.key));
  assert.deepEqual(sw.boxes().map((it) => it.chat), ['jake']);
});

const about = (chat, id = 'm1') => ({ tag: chat, data: { url: `/console#/chat/${chat}` }, sealed: seal({ title: chat, body: 'Done.', desktop: 'd', chat, message: { id, agent: 'codex', at: '2026-12-25T10:00:00Z', text: 'All of it' } }) });

test('what a notification is about is kept sealed, one per chat and ten at most, and an open page hears of it', async () => {
  const sw = worker({ mine, owner: 'u1' });
  for (let i = 0; i < 12; i++) await sw.push(about(`c${i}`));
  const newest = about('c11', 'm2');
  await sw.push(newest);
  assert.deepEqual(Array.from(sw.boxes(), (it) => it.chat), ['c11', 'c10', 'c9', 'c8', 'c7', 'c6', 'c5', 'c4', 'c3', 'c2']);
  assert.equal(sw.boxes()[0].sealed, newest.sealed);
  assert.ok(!JSON.stringify(sw.boxes()).includes('All of it'));
  assert.equal(JSON.stringify(sw.told.at(-1)), JSON.stringify({ type: 'noyce:push', url: '/console#/chat/c11' }));
});

test('nothing is kept while chats are not saved here, nor what is about no message', async () => {
  for (const kept of [{ mine }, { mine, owner: '' }]) {
    const sw = worker(kept);
    assert.equal((await sw.push(about('c1'))).body, 'Done.');
    assert.equal(sw.boxes(), undefined);
  }
  const sw = worker({ mine, owner: 'u1' });
  await sw.push(push);
  assert.equal(sw.boxes(), undefined);
});

/** Opens a page through the worker; `net` answers the network, `had` is what is kept already. */
async function open(path, net, { had = {}, cache = 'default' } = {}) {
  const store = new Map(Object.entries(had));
  const name = (it) => (typeof it === 'string' ? it : new URL(it.url).pathname);
  const asked = [];
  const reach = (it) => { asked.push(name(it)); return net(name(it)); };
  const bucket = {
    match: async (it) => store.get(name(it))?.clone(),
    put: async (it, response) => { store.set(name(it), response); },
    add: async (it) => { const response = await reach(it); if (!response.ok) throw new TypeError('not there'); store.set(it, response); },
  };
  const { listeners } = worker({}, { caches: { open: async () => bucket, match: bucket.match }, fetch: reach });
  let answer, after = Promise.resolve();
  const began = Date.now();
  listeners.fetch({ request: { url: `https://noyce.dev${path}`, method: 'GET', mode: 'navigate', cache }, respondWith: (it) => { answer = it; }, waitUntil: (it) => { after = it; } });
  const text = await (await answer).text();
  const took = Date.now() - began;
  await after;
  return { text, took, store, asked };
}
const page = (version) => new Response(`<script src="/_next/static/chunks/${version}.js"></script><script>push("static/chunks/late-${version}.js")</script>`);
const slow = (ms, response) => new Promise((resolve) => { setTimeout(() => resolve(response), ms); });

test('the console opens from this device when the network is slow, and the newer page is ready for the next time', async () => {
  const net = (at) => (at === '/console' ? slow(900, page('new')) : Promise.resolve(new Response('code')));
  const { text, took, store } = await open('/console', net, { had: { '/console': page('old') } });
  assert.match(text, /old\.js/);
  assert.ok(took < 700, `${took} ms`);
  assert.match(await store.get('/console').text(), /new\.js/);
  assert.ok(store.has('/_next/static/chunks/new.js') && store.has('/_next/static/chunks/late-new.js'));
});

test('a page whose scripts cannot all be kept never takes the place of one that is whole', async () => {
  const net = async (at) => (at === '/console' ? page('new') : new Response('', { status: at.includes('late') ? 404 : 200 }));
  const { store } = await open('/console', net, { had: { '/console': page('old') } });
  assert.match(await store.get('/console').text(), /old\.js/);
});

test('a quick network, a reload and a first visit show the newest page; without a network the kept one is shown', async () => {
  const had = { '/console': page('old') };
  const quick = async () => page('new');
  assert.match((await open('/console', quick, { had })).text, /new\.js/);
  assert.match((await open('/console', (at) => (at === '/console' ? slow(500, page('new')) : quick()), { had: { '/console': page('old') }, cache: 'reload' })).text, /new\.js/);
  assert.match((await open('/console', quick)).text, /new\.js/);
  assert.match((await open('/console', async () => { throw new TypeError('offline'); }, { had: { '/console': page('old') } })).text, /old\.js/);
});

test('sign-in pages always come from the network and are not kept', async () => {
  const { text, store } = await open('/auth', () => slow(500, new Response('sign in')), { had: { '/auth': new Response('stale') } });
  assert.equal(text, 'sign in');
  assert.equal(await store.get('/auth').text(), 'stale');
});

test('a push for what is on screen is not shown, and everything else is', async () => {
  const page = (answer, more = {}) => ({ url: 'https://noyce.dev/console', visibilityState: 'visible', ...more,
    told: [], postMessage(it, ports) { this.told.push(it.type); if (it.type === 'noyce:shows' && answer !== null) ports[0].postMessage(answer(it.url)); } });
  const pushed = async (pages, userAgent = 'Android Chrome/140') => {
    const notices = [], listeners = {};
    const self = { addEventListener: (name, run) => { listeners[name] = run; }, location: { origin: 'https://noyce.dev' }, navigator: { userAgent },
      registration: { showNotification: async (title) => { notices.push(title); } }, clients: { matchAll: async () => pages } };
    vm.runInNewContext(readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8'),
      { self, indexedDB: fakeIdb(), URL, Response, MessageChannel, setTimeout: (run) => setTimeout(run, 20), caches: {}, fetch: () => {} });
    let done;
    listeners.push({ data: { json: () => ({ title: 'Fix login', data: { url: '/console#/chat/a' } }) }, waitUntil: (it) => { done = it; } });
    await done;
    return notices.length;
  };
  const open = (url) => url === '/console#/chat/a';
  const on = page(open);
  assert.equal(await pushed([on]), 0);
  assert.deepEqual(on.told, ['noyce:shows', 'noyce:push'], 'the open chat still fetches what is new');
  assert.equal(await pushed([page(() => false)]), 1, 'another chat is open');
  assert.equal(await pushed([page(open, { visibilityState: 'hidden' })]), 1, 'the page is not in front');
  assert.equal(await pushed([page(null)]), 1, 'an older page does not answer');
  assert.equal(await pushed([]), 1);
  assert.equal(await pushed([page(open)], 'iPhone AppleWebKit Mobile'), 1, 'Safari has to show every push');
});
