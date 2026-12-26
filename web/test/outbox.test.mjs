import assert from 'node:assert/strict';
import test from 'node:test';
import { webcrypto } from 'node:crypto';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const at = (path) => import(new URL(`../app-ui/data/${path}`, import.meta.url));
const { ASK_AFTER_MS, Outbox, OutboxStore } = await at('outbox.ts');
const { doOnce } = await at('once.ts');
const { CommandError } = await at('source.ts');

/** IndexedDB as far as the outbox uses it. */
function memoryIdb() {
  const stores = new Map();
  const answer = (result) => { const req = { result }; queueMicrotask(() => req.onsuccess?.()); return req; };
  const db = {
    createObjectStore: (name) => stores.set(name, new Map()),
    transaction: () => {
      const tx = { objectStore: (name) => {
        const map = stores.get(name);
        return {
          get: (k) => answer(map.get(k)), put: (v, k) => answer(map.set(k, v)), delete: (k) => answer(map.delete(k)),
          getAll: () => answer([...map.values()]), getAllKeys: () => answer([...map.keys()]),
        };
      } };
      setImmediate(() => tx.oncomplete?.());
      return tx;
    },
    close: () => undefined,
  };
  return { stores, open: () => { const req = { result: db }; queueMicrotask(() => { if (!stores.size) req.onupgradeneeded?.(); req.onsuccess?.(); }); return req; } };
}

const refusal = (code, message) => new CommandError({ type: 'error', code, message });

/** A device with an outbox, and a computer that knows an id again. */
function device({ idb = memoryIdb(), computer = { got: [], known: new Map() }, receipts = true, jake = true } = {}) {
  const it = {
    idb, computer, clock: Date.parse('2026-12-20T10:00:00Z'), ready: false, scope: { owner: 'u1', desktopId: 'd1' }, retries: [],
    /** What happens to the answer, or instead of the delivery. */
    before: null, after: null,
  };
  it.outbox = new Outbox({
    scope: () => it.scope,
    ready: () => it.ready,
    receipts: () => receipts,
    keeps: (chatId) => chatId !== 'jake' || jake,
    deliver: async ({ id, chatId, text }) => {
      if (!it.ready) throw new Error('Your desktop is offline.');
      it.before?.(id);
      const known = computer.known.get(`${chatId} ${id}`);
      if (known !== undefined && known !== text) throw refusal('other_words', 'An earlier version of this message has already arrived.');
      if (known === undefined) { computer.known.set(`${chatId} ${id}`, text); computer.got.push(text); }
      it.after?.(id);
      return { type: 'prompt_ack', status: 'sent', id };
    },
  }, { idb, cryptoObj: webcrypto, now: () => it.clock, locks: null, later: (fn) => it.retries.push(fn) });
  it.back = async () => { it.ready = true; await it.outbox.flush(); await it.outbox.flush(); };
  return it;
}

test('written while the computer is away: kept encrypted, shown, and sent once in order when it is back', async () => {
  const phone = device();
  for (const [id, text] of [['m1', 'first secret'], ['m2', 'second'], ['m3', 'third']]) {
    assert.equal((await phone.outbox.send('c1', text, id, { title: 'Fix the cart' })).status, 'waiting');
    // The clock jumps back between two messages: the order stays.
    phone.clock -= 60 * 60 * 1000;
  }
  const rows = [...phone.idb.stores.get('messages').values()];
  assert.equal(rows.length, 3);
  assert.ok(rows.every((row) => !Buffer.from(row.ciphertext).includes('secret')));
  assert.deepEqual(Object.keys(rows[0]).sort(), ['ciphertext', 'desktopId', 'id', 'iv', 'owner']);
  assert.equal(phone.idb.stores.get('keys').get('master').extractable, false);

  // The app was closed in between.
  const later = device({ idb: phone.idb, computer: phone.computer });
  await later.outbox.reload();
  assert.deepEqual(later.outbox.items.map((it) => [it.text, it.title]), [['first secret', 'Fix the cart'], ['second', 'Fix the cart'], ['third', 'Fix the cart']]);
  await later.back();
  assert.deepEqual(phone.computer.got, ['first secret', 'second', 'third']);
  assert.deepEqual(later.outbox.items, []);
  await later.back();
  assert.equal(phone.computer.got.length, 3);
});

test('the answer is lost after delivery: the same id asks again and the agent gets it once', async () => {
  const phone = device();
  phone.ready = true;
  let lost = 2;
  phone.after = () => { if (lost-- > 0) throw new Error('The connection to your desktop was lost.'); };
  assert.equal((await phone.outbox.send('c1', 'deploy it', 'm1')).status, 'waiting');
  await phone.outbox.flush();
  assert.equal(phone.retries.length, 1);
  phone.retries[0]();
  await phone.outbox.flush();
  assert.deepEqual(phone.computer.got, ['deploy it']);
  assert.deepEqual(phone.outbox.items, []);
});

test('it can be changed or removed until it goes out, and does not go out while it is being changed', async () => {
  const phone = device();
  for (const id of ['m1', 'm2', 'm3']) await phone.outbox.send('c1', `words ${id}`, id);
  await phone.outbox.remove('m2');
  phone.outbox.hold('m1');
  await phone.back();
  assert.deepEqual(phone.computer.got, []);
  assert.equal(await phone.outbox.agree('m1', 'better words'), true);
  phone.outbox.hold(null);
  await phone.outbox.flush();
  assert.deepEqual(phone.computer.got, ['better words', 'words m3']);
  assert.equal(await phone.outbox.agree('m1', 'too late'), false);
});

test('changed after it may have arrived: the computer refuses the other words, and only the person sends them', async () => {
  const phone = device();
  phone.ready = true;
  phone.after = () => { phone.ready = false; throw new Error('lost'); };
  await phone.outbox.send('c1', 'delete the branch', 'm1');
  await phone.outbox.agree('m1', 'keep the branch');
  phone.after = null;
  await phone.back();
  assert.deepEqual(phone.computer.got, ['delete the branch']);
  assert.equal(phone.outbox.items[0].refused.code, 'other_words');
  await phone.back();
  assert.equal(phone.computer.got.length, 1);
  await phone.outbox.agree('m1');
  await phone.outbox.flush();
  assert.deepEqual(phone.computer.got, ['delete the branch', 'keep the branch']);
});

test('after a day it asks first, also when the clock jumped, and later ones of that chat wait for the answer', async () => {
  for (const jump of [ASK_AFTER_MS, -ASK_AFTER_MS]) {
    const phone = device();
    await phone.outbox.send('c1', 'old', 'm1');
    phone.clock += jump;
    await phone.outbox.send('c1', 'new', 'm2');
    await phone.outbox.send('c2', 'other chat', 'm3');
    await phone.back();
    assert.deepEqual(phone.computer.got, ['other chat']);
    assert.equal(phone.outbox.needs(phone.outbox.items[0]), 'old');
    await phone.outbox.agree('m1');
    await phone.outbox.flush();
    assert.deepEqual(phone.computer.got, ['other chat', 'old', 'new']);
  }
});

test('a chat no longer shared: it is said, nothing is sent and the words stay', async () => {
  const phone = device();
  await phone.outbox.send('c1', 'hello', 'm1');
  phone.before = () => { throw refusal('not_shared', 'This chat is not shared with Remote.'); };
  await phone.back();
  await phone.back();
  assert.deepEqual(phone.computer.got, []);
  assert.deepEqual([phone.outbox.items[0].text, phone.outbox.items[0].refused.code], ['hello', 'not_shared']);
});

test('refused at once, a message goes back to the box and does not wait', async () => {
  const phone = device();
  phone.ready = true;
  phone.before = () => { throw refusal('', 'The agent needs its setup step first.'); };
  await assert.rejects(phone.outbox.send('c1', 'hello', 'm1'), /setup step/);
  assert.deepEqual(await new OutboxStore({ idb: phone.idb, cryptoObj: webcrypto }).list(phone.scope), []);
});

test('two devices and two computers keep apart, and a removed computer takes its messages with it', async () => {
  const computer = { got: [], known: new Map() };
  const [phone, tablet] = [device({ computer }), device({ computer })];
  await phone.outbox.send('c1', 'from the phone', 'p1');
  await tablet.outbox.send('c1', 'from the tablet', 't1');
  await tablet.back();
  await phone.back();
  assert.deepEqual(computer.got, ['from the tablet', 'from the phone']);

  const one = device();
  await one.outbox.send('c1', 'for d1', 'm1');
  one.scope = { owner: 'u1', desktopId: 'd2' };
  await one.outbox.send('c1', 'for d2', 'm2');
  await one.back();
  assert.deepEqual(one.computer.got, ['for d2']);
  const store = new OutboxStore({ idb: one.idb, cryptoObj: webcrypto });
  assert.equal((await store.list({ owner: 'u1', desktopId: 'd1' })).length, 1);
  await store.drop((row) => row.desktopId === 'd1');
  assert.deepEqual(await store.list({ owner: 'u1', desktopId: 'd1' }), []);
});

test('a computer without receipts is asked again only while it still knows the id', async () => {
  const phone = device({ receipts: false });
  phone.ready = true;
  phone.after = () => { phone.ready = false; throw new Error('lost'); };
  await phone.outbox.send('c1', 'hello', 'm1');
  phone.after = null;
  phone.clock += 6 * 60 * 1000;
  await phone.back();
  assert.deepEqual(phone.computer.got, ['hello']);
  assert.equal(phone.outbox.needs(phone.outbox.items[0]), 'unsure');
});

test('a message to Jake waits only where he hears that it did, and says when it was written', async () => {
  const phone = device();
  const direct = async () => { if (!phone.ready) throw new Error('offline'); return { type: 'jake', messages: [] }; };
  const told = [];
  const deliver = phone.outbox.host.deliver;
  phone.outbox.host.deliver = (message) => { told.push(message); return deliver(message); };
  assert.equal((await phone.outbox.send('jake', 'yes', 'j1', { replyTo: 'q1', direct })).status, 'waiting');
  const written = phone.clock;
  phone.clock += 60_000;
  await phone.back();
  assert.deepEqual(told.map((it) => [it.id, it.at, it.replyTo]), [['j1', written, 'q1']]);
  // Now it goes out as it is written.
  assert.equal((await phone.outbox.send('jake', 'yes', 'j2', { direct })).type, 'jake');
  assert.equal(told.length, 1);

  // An older computer would take it for an answer: as before, it fails and the person tries again.
  const older = device({ jake: false });
  await assert.rejects(older.outbox.send('jake', 'yes', 'j3', { direct: async () => { throw new Error('Your desktop is offline.'); } }), /offline/);
  await older.outbox.reload();
  assert.deepEqual(older.outbox.items, []);
  assert.equal(older.outbox.needs({ id: 'j4', chatId: 'jake', title: '', text: 'yes', at: older.clock, agreedAt: older.clock }), 'update');
});

test('one that was removed by mistake is put back as it was', async () => {
  const phone = device();
  await phone.outbox.send('c1', 'keep me', 'm1');
  const [it] = phone.outbox.items;
  await phone.outbox.remove('m1');
  assert.deepEqual(phone.outbox.items, []);
  await phone.outbox.restore(it);
  assert.deepEqual(phone.outbox.items, [it]);
});

test('without storage a message goes straight to the link, which says when it is down', async () => {
  const phone = device({ idb: null });
  await assert.rejects(phone.outbox.send('c1', 'hello', 'm1'), /offline/);
  phone.ready = true;
  assert.equal((await phone.outbox.send('c1', 'hello', 'm1')).status, 'sent');
});

test('the actions that hurt when doubled get an id, kept for a second press after a lost answer', async () => {
  const ids = [];
  const ask = (fail) => async (request) => { ids.push(request.once); if (fail) throw fail; return 'ok'; };
  const launch = { type: 'launch', agent: 'codex', prompt: 'x' };
  await assert.rejects(doOnce(launch, ask(new Error('lost'))));
  await doOnce(launch, ask());
  assert.equal(ids[0], ids[1]);
  await doOnce(launch, ask());
  assert.notEqual(ids[1], ids[2]);
  await assert.rejects(doOnce(launch, ask(refusal('', 'No.'))));
  await doOnce(launch, ask());
  assert.notEqual(ids[3], ids[4]);
  // Pushing again is a push of its own.
  await assert.rejects(doOnce({ type: 'git_push' }, ask(new Error('lost'))));
  await doOnce({ type: 'git_push' }, ask());
  assert.notEqual(ids[5], ids[6]);
  await doOnce({ type: 'git_stage' }, ask());
  assert.equal(ids[7], undefined);
});

test('two chats started at the same time are two chats, and a lost answer still keeps its id', async () => {
  const ids = [];
  const open = [];
  const ask = (request) => { ids.push(request.once); return new Promise((resolve, reject) => { open.push({ resolve, reject }); }); };
  // Two side chats of one chat ask for exactly the same thing.
  const launch = { type: 'launch', agent: 'claude-code', repo_path: '/project' };
  const first = doOnce(launch, ask);
  const second = doOnce(launch, ask);
  assert.notEqual(ids[0], ids[1]);
  open[0].resolve('a');
  open[1].reject(new Error('lost'));
  assert.equal(await first, 'a');
  await assert.rejects(second);
  const again = doOnce(launch, ask);
  assert.equal(ids[2], ids[1]);
  open[2].resolve('b');
  assert.equal(await again, 'b');
});
