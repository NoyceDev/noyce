// A message that came with a notification stands in the saved chat before the computer answers.
import assert from 'node:assert/strict';
import test, { after, beforeEach } from 'node:test';
import { createCipheriv, randomBytes } from 'node:crypto';
import { register } from 'node:module';
import { fakeIdb } from './fake-idb.mjs';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= { addEventListener() {}, visibilityState: 'visible' };
globalThis.window ??= { addEventListener() {}, dispatchEvent() {} };
globalThis.matchMedia ??= () => ({ matches: false });

const { supabase } = await import(new URL('../lib/supabase.ts', import.meta.url));
const { AccountSource } = await import(new URL('../app-ui/data/account.ts', import.meta.url));
const { offlineChatStore, setOfflineHistoryEnabled } = await import(new URL('../app-ui/data/offline-history.ts', import.meta.url));
const { keepPushed, openPushed } = await import(new URL('../lib/pushed.ts', import.meta.url));
const { jakePushKey } = await import(new URL('../lib/push-key.ts', import.meta.url));
const { showsNow, tappedOn } = await import(new URL('../lib/tapped.ts', import.meta.url));

const KEY = '07'.repeat(32), HERE = 'a'.repeat(32), THERE = 'b'.repeat(32);
const scope = (desktopId) => ({ owner: 'u1', desktopId });
const chat = (id, more = {}) => ({ id, title: id, agent: 'codex', project: 'shop', state: 'idle', lastAt: '2026-12-25T10:00:00Z', subagents: [], ...more });
const message = (id, at = '2026-12-25T10:00:00Z') => ({ id, role: 'assistant', text: id, tool: null, at });
const sources = [];
let idb, mem;

beforeEach(async () => {
  idb = fakeIdb();
  globalThis.indexedDB = idb;
  delete globalThis.Capacitor;
  mem = new Map([['noyce-last-link', JSON.stringify({ owner: 'u1', desktop: HERE })]]);
  globalThis.localStorage = { getItem: (k) => mem.get(k) ?? null, setItem: (k, v) => mem.set(k, String(v)), removeItem: (k) => mem.delete(k) };
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  await keepPushed('u1');
  idb.all['noyce-push'].key.set('mine', { kid: 'k', key: KEY });
});
after(() => {
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  setTimeout(() => process.exit(0), 200).unref();
});

function box(about, more = {}, desktop = HERE, key = KEY) {
  const words = { title: 'Empty carts', body: 'Done.', desktop, chat: about, message: { id: 'm9', agent: 'codex', at: '2026-12-25T11:00:00Z', text: 'The cart keeps its items.', cut: false, ...more } };
  const nonce = randomBytes(12), cipher = createCipheriv('aes-256-gcm', Buffer.from(key, 'hex'), nonce);
  cipher.setAAD(Buffer.from('noyce-push-v1'));
  return { chat: about, at: Date.now(), sealed: Buffer.concat([nonce, cipher.update(JSON.stringify(words)), cipher.final(), cipher.getAuthTag()]).toString('base64') };
}
const came = (...boxes) => idb.all['noyce-push'].key.set('boxes', boxes);
const left = () => idb.all['noyce-push'].key.get('boxes') ?? [];

/** The console just started, its link not up. */
function phone() {
  const source = new AccountSource();
  sources.push(source);
  source.link.connect = async () => undefined;
  source.link.epoch += 1;
  clearTimeout(source.link.retry);
  source.link.state = 'connecting';
  source.snap = async () => ({});
  return source;
}
async function saved(desktopId, id, messages = [message('m1')], more = {}) {
  await offlineChatStore.saveTopic(scope(desktopId), 'sessions', [chat(id, more)], 'c1');
  await offlineChatStore.saveChat(scope(desktopId), chat(id, more), messages, false, undefined, undefined, 5, undefined, Date.parse('2026-12-25T10:30:00Z'));
}

test('it stands at the end of the saved chat before the link is up, and the sealed box is gone', async () => {
  await saved(HERE, 'c1');
  came(box('c1', { cut: true }));
  const source = phone();
  const shown = await source.savedMessages('c1');
  assert.deepEqual(shown.map((m) => [m.id, Boolean(m.pushed), Boolean(m.cut)]), [['m1', false, false], ['m9', true, true]]);
  assert.deepEqual((await source.messages('c1')).map((m) => m.id), ['m1', 'm9']);
  assert.deepEqual(left(), []);
});

test('the computer says the same message whole, with what came before it in its place', async () => {
  await saved(HERE, 'c1');
  came(box('c1', { cut: true }));
  const source = phone();
  await source.savedMessages('c1');
  source.link.state = 'ready';
  source.link.desktopId = HERE;
  let asked;
  source.link.request = async (request) => {
    asked = request;
    const event = (id, seq, content, role = 'assistant') => ({ event_id: id, seq, turn_index: seq, role, content, tool_name: null, created_at: '2026-12-25T11:00:00Z' });
    return { type: 'chat', session_id: 'c1', delta: true, last_seq: 7, events: [event('step', 6, 'cargo test', 'tool'), event('m9', 7, 'The cart keeps its items. And more.')] };
  };
  const messages = await source.messages('c1');
  // The copy still asks from where the computer was last read, not from the notification.
  assert.equal(asked.after_seq, 5);
  assert.deepEqual(messages.map((m) => [m.id, m.pushed]), [['m1', undefined], ['step', undefined], ['m9', undefined]]);
  assert.equal(messages.at(-1).text, 'The cart keeps its items. And more.');
});

test('a chat that is not saved yet is listed with that message, and the next list is read whole', async () => {
  await saved(HERE, 'c1');
  came(box('new'));
  const source = phone();
  assert.deepEqual((await source.chats()).map((c) => [c.id, c.title, c.agent]), [['new', 'Empty carts', 'codex'], ['c1', 'c1', 'codex']]);
  assert.deepEqual((await source.savedMessages('new')).map((m) => m.text), ['The cart keeps its items.']);
  assert.equal((await offlineChatStore.getTopic(scope(HERE), 'sessions')).cursor, undefined);
});

test('one the saved chat has, or that it went past, changes nothing', async () => {
  for (const messages of [[message('m9')], [message('m1'), message('later', '2026-12-25T12:00:00Z')]]) {
    await saved(HERE, 'c1', messages);
    came(box('c1'));
    assert.deepEqual((await phone().savedMessages('c1')).map((m) => m.id), messages.map((m) => m.id));
    assert.deepEqual(left(), []);
  }
});

test('a chat of another computer goes to the copies of that one, which is found by it', async () => {
  await saved(HERE, 'c1');
  came(box('there', {}, THERE));
  const source = phone();
  assert.deepEqual((await source.chats()).map((c) => c.id), ['c1']);
  assert.deepEqual((await source.savedOn()).sort(), [HERE, THERE]);
  assert.deepEqual(await source.savedOn('there'), [THERE]);
  assert.deepEqual(await source.savedOn('c1'), []);
  // Two others have it: nobody guesses.
  await saved('c'.repeat(32), 'there');
  assert.deepEqual(await source.savedOn('there'), []);
});

test('it is for this account only, for a day, and gone with the saved chats', async () => {
  came({ ...box('c1'), at: Date.now() - 25 * 3600 * 1000 });
  assert.deepEqual(await openPushed('u1'), []);
  came(box('c1'));
  assert.deepEqual(await openPushed('somebody else'), []);
  assert.equal((await openPushed('u1')).length, 1);
  await keepPushed('somebody else');
  assert.deepEqual(left(), []);
  for (const clear of [() => offlineChatStore.clearAll(), () => setOfflineHistoryEnabled(false), () => offlineChatStore.clearScope('u1', THERE)]) {
    await keepPushed('u1');
    came(box('c1'));
    await clear();
    assert.deepEqual(left(), []);
  }
});

test('with saving turned off nothing of it is kept or shown', async () => {
  await setOfflineHistoryEnabled(false);
  assert.equal(idb.all['noyce-push'].key.get('owner'), '');
  came(box('c1'));
  assert.equal(await phone().savedMessages('c1'), null);
  assert.equal(idb.all['noyce-offline-history-v1'].chats.size, 0);
});

test('on Android the app keeps the boxes, and an app from before it has none', async () => {
  await saved(HERE, 'c1');
  const dropped = [];
  const kept = box('c1');
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: { pushed: async () => ({ owner: 'u1', boxes: [kept] }), dropPushed: async ({ sealed }) => { dropped.push(sealed); } } } };
  assert.equal((await phone().savedMessages('c1')).at(-1).id, 'm9');
  assert.deepEqual(dropped, [kept.sealed]);
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: {} } };
  assert.deepEqual(await openPushed('u1'), []);
  await keepPushed('u1');
});

test('Jake is not put among the chats', async () => {
  came(box('jake'));
  const source = phone();
  assert.equal((await source.chats()).some((c) => c.id === 'jake'), false);
  assert.equal((await source.pushedByJake()).it.message.text, 'The cart keeps its items.');
});

test('on a device that has his key, what Jake wrote counts only under its key for him', async () => {
  const HIS = '09'.repeat(32);
  idb.all['noyce-push'].key.set('his', { madeFor: 'a'.repeat(64), key: HIS });
  const source = phone();
  // Sealed with the key every computer gets: whoever has that one could have written it.
  came(box('jake'));
  assert.equal(await source.pushedByJake(), null);
  // Sealed with the key that went out only under his key.
  came(box('jake', {}, HERE, HIS));
  assert.equal((await source.pushedByJake()).it.message.text, 'The cart keeps its items.');
  // A chat's message opens as before, and not with the key that is only his.
  came(box('c1'), box('c2', {}, HERE, HIS));
  assert.deepEqual((await openPushed('u1')).map(({ it }) => it.chat), ['c1']);
  // What is kept as a chat and names him inside is nobody's.
  came({ ...box('jake'), chat: 'c1' });
  assert.deepEqual(await openPushed('u1'), []);
});

test('the key for what Jake wrote is made for one key of his, is never the one for chats, and goes when his key does', async () => {
  const kept = (name) => idb.all['noyce-push'].key.get(name);
  const [one, two] = ['a'.repeat(64), 'b'.repeat(64)];
  const first = await jakePushKey(one);
  assert.match(first, /^[0-9a-f]{64}$/);
  assert.notEqual(first, KEY);
  assert.deepEqual(kept('his'), { madeFor: one, key: first });
  assert.equal(await jakePushKey(one), first);
  // His next key, or his first one after he was started over, gets another. The one of before is gone.
  const next = await jakePushKey(two);
  assert.ok(next !== first && /^[0-9a-f]{64}$/.test(next));
  assert.deepEqual(kept('his'), { madeFor: two, key: next });
  // A device that has no key of his any more keeps none. The key for chats is as it was.
  assert.equal(await jakePushKey(null), null);
  assert.equal(kept('his'), undefined);
  assert.deepEqual(kept('mine'), { kid: 'k', key: KEY });

  // On Android the app keeps it too, for when the page is not running.
  const given = [];
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: { setJakePushKey: async ({ key }) => { given.push(key); } } } };
  const app = await jakePushKey(one);
  await jakePushKey(null);
  assert.deepEqual(given, [app, '']);
  // An app from before this key cannot open with it: no key is handed to any computer.
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: {} } };
  assert.equal(await jakePushKey(one), null);
  assert.equal(kept('his'), undefined);
  delete globalThis.Capacitor;
});

test('a push saves its own chat before the list, and never asks this computer for another one\'s', async () => {
  for (const [url, first] of [['/console#/chat/c2', 'c2'], [`/console#/chat/c2/${HERE}`, 'c2'], [`/console#/chat/c2/${THERE}`, 'sessions']]) {
    const source = phone();
    source.link.desktopId = HERE;
    source.link.state = 'ready';
    source.link.cameBack = () => undefined;
    source.link.back = async () => undefined;
    source.liveChats = [chat('c1'), chat('c2')];
    const asked = [];
    source.link.request = async (request) => {
      asked.push(request.type === 'chat' ? request.session_id : request.type);
      if (request.type === 'sessions') return { type: 'sessions', sessions: [], delta: true };
      return { type: 'chat', session_id: request.session_id, events: [] };
    };
    await source.wake(url);
    assert.equal(asked[0], first, url);
  }
});

test('the address of a notification says the chat and the computer, and goes on without it', () => {
  const read = (url) => { const { chat: id, desktop, hash } = tappedOn(url); return [id, desktop, hash]; };
  assert.deepEqual(read(`/console#/chat/codex%3A1/${HERE}`), ['codex:1', HERE, '#/chat/codex%3A1']);
  assert.deepEqual(read(`#/home//${HERE}`), ['', HERE, '#/home']);
  assert.deepEqual(read('/console#/chat/c1/else'), ['c1', '', '#/chat/c1']);
  assert.deepEqual(read('/console#/jake'), ['', '', '#/jake']);
  assert.equal(read('/console')[1], '');
});

test('a page knows whether it shows what a notification opens', () => {
  const url = `/console#/chat/codex%3Aa/${HERE}`;
  assert.equal(showsNow(url, 'chat', ['codex:a']), true);
  assert.equal(showsNow('#/chat/codex%3Aa', 'chat', [null, 'other', 'codex:a']), true);
  assert.equal(showsNow(url, 'chat', ['codex:b']), false);
  assert.equal(showsNow(url, 'home', ['codex:a']), false);
  assert.equal(showsNow('/console#/jake', 'jake', []), true);
  assert.equal(showsNow('/console#/jake', 'chat', ['codex:a']), false);
  assert.equal(showsNow('/console', 'jake', []), false);
});
