// A phone reads Jake from the account and writes to him there, against an account that holds what a
// computer sealed and that can lie. supabase/tests/jake_phone.test.mjs has the same code on the real SQL.
import test, { after, mock } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { createHash } from 'node:crypto';
import { account, fixture, key, open, phone, proofOf, seal } from './jake-standin.mjs';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= Object.assign(new EventTarget(), { hidden: false, visibilityState: 'visible' });
globalThis.window ??= Object.assign(new EventTarget(), { setInterval: (...it) => setInterval(...it), clearInterval: (it) => clearInterval(it) });
globalThis.matchMedia ??= () => ({ matches: false });
// A channel to other tabs would keep this process from ending.
delete globalThis.BroadcastChannel;
const { JakeAccount, NotSetUp } = await import('../app-ui/data/jake-account.ts');
const { NOT_APPROVED } = await import('../app-ui/data/jake.ts');
const { CommandError } = await import('../app-ui/data/source.ts');
const { itemName, NOT_HIS, OLDER_COPY, sumOf } = await import('../lib/jake-vault.mjs');

const { supabase } = await import('../lib/supabase.ts');
after(() => supabase.auth.stopAutoRefresh());

const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
const newest = [key, next];
const at = '2026-12-20T09:00:00Z';
const settle = async (ready) => { for (let i = 0; i < 200 && !await ready(); i += 1) await new Promise((done) => setTimeout(done, 5)); assert.ok(await ready(), 'it did not happen'); };

/** The account: what the holder wrote, what waits, and how often it was asked. */
function server() {
  const it = { rows: new Map(), position: 0, swept: 0, generation: 2, inbox: new Map(), asked: [], fails: null, none: false };
  const asks = (what) => { it.asked.push(what); if (it.fails) throw it.fails; };
  it.put = async (name, value, { with_ = key, format = 1, deleted = false, all } = {}) => {
    const hashed = await itemName(with_, name), version = (it.rows.get(hashed)?.version ?? 0) + 1;
    const place = `noyce-jake-item-v1|${account}|${with_.generation}|${format}|${hashed}|${version}|${deleted ? 1 : 0}`;
    const row = { name: hashed, version, generation: with_.generation, format, position: ++it.position, deleted, sealed: seal(with_.secret, place, deleted ? '' : JSON.stringify({ name, value, all })) };
    it.rows.set(hashed, row);
    return row;
  };
  it.say = (id, text) => it.put(`said/${id}`, { text, at });
  /** What the computer that writes says of all of it, with every change. */
  it.all = async (with_ = key) => {
    const name = await itemName(with_, 'all');
    const there = [...it.rows.values()].filter((row) => !row.deleted && row.name !== name);
    return it.put('all', await sumOf(there.map((row) => createHash('sha256').update(row.sealed, 'hex').digest('hex'))), { with_ });
  };
  it.cloud = {
    holder: async () => { asks('holder'); return it.none ? null : { generation: it.generation, position: it.position, swept: it.swept }; },
    items: async (which, most) => {
      asks('items');
      const all = [...it.rows.values()].sort((a, b) => a.position - b.position);
      const some = 'above' in which ? all.filter((row) => row.position > which.above) : all.filter((row) => row.position < which.below).reverse();
      return structuredClone(some.slice(0, most));
    },
    taken: async (ids) => { asks('taken'); return ids.filter((id) => it.inbox.get(id)?.taken); },
    send: async (proof, message) => {
      asks('send');
      const now = newest.find((one) => one.generation === it.generation);
      if (proof !== proofOf(now)) throw Object.assign(new Error('refused'), { code: 'PT403' });
      if (it.full) throw Object.assign(new Error('refused'), { code: 'PT413' });
      if (!it.inbox.has(message.id)) it.inbox.set(message.id, { ...message });
    },
  };
  /** What is in a message, as the holder opens it. */
  it.open = (id) => { const m = it.inbox.get(id); return JSON.parse(open(newest.find((one) => one.generation === m.generation).secret, `noyce-jake-message-v1|${account}|${m.generation}|${m.format}|${m.id}|${m.from}`, m.sealed)); };
  return it;
}

/** What the device writes down: copies, as a database gives them back. */
function memoryShelf() {
  const it = { rows: new Map(), waiting: new Map(), meta: null };
  return Object.assign(it, {
    load: async () => structuredClone({ meta: it.meta, rows: [...it.rows.values()], waiting: [...it.waiting.values()] }),
    save: async (meta, rows) => { it.meta = structuredClone(meta); for (const row of rows) it.rows.set(row.name, structuredClone(row)); },
    keep: async ({ id, at: when, message, sent }) => { it.waiting.set(id, structuredClone({ id, at: when, message, sent })); },
    drop: async (ids) => { for (const id of ids) it.waiting.delete(id); },
    wipe: async (what) => { it.rows.clear(); it.meta = null; if (!what) it.waiting.clear(); },
  });
}

const never = async () => { throw new Error('Your desktop is offline.'); };
function phoneOf(server_, { shelf = memoryShelf(), keys = [key], ...more } = {}) {
  const it = { keys, floor: 1, cannot: false, said: null, live: false, changes: 0, followed: 0, shelf };
  it.jake = new JakeAccount({
    live: () => it.live, host: () => 'desk', changed: () => { it.changes += 1; }, shelf, keeps: () => true, cloud: () => server_.cloud,
    ownKey: async (look) => { if (look) { it.followed += 1; it.onFollow?.(); } return { owner: account, id: phone.id, keys: it.keys, floor: it.floor, cannot: it.cannot, said: it.said }; },
    ...more,
  });
  it.ask = (op, args = {}, ask = never) => it.jake.command({ type: 'jake', op, ...args }, ask);
  it.texts = async () => (await it.ask('thread', { since: at })).messages.map((m) => m.text);
  it.note = async () => (await it.ask('state')).account.note;
  return it;
}

test('with every computer off he is read from the account, and at once from this device the next time', async () => {
  const there = server();
  for (const [name, row] of Object.entries(fixture('items-v1'))) await there.put(`row/${name}`, row);
  await there.put('memory/me', 'Tea, no sugar.');
  const one = phoneOf(there);
  await one.jake.sync();
  const state = await one.ask('state');
  assert.deepEqual([state.tasks.length, state.lists.length, state.reminders.length, state.account.note], [3, 3, 2, null]);
  assert.ok((await one.texts()).includes('What is left?'));
  assert.equal((await one.ask('memory')).text, 'Tea, no sugar.');
  assert.deepEqual((await one.ask('search', { text: 'nine' })).messages.map((m) => m.id), ['m3']);
  // Only sealed rows are written down.
  assert.equal(/Tea|What is left|Stand-up|memory\/me/.test(JSON.stringify([...one.shelf.rows.values(), one.shelf.meta])), false);

  // Opened again with no network at all.
  there.fails = new Error('no network');
  const again = phoneOf(there, { shelf: one.shelf });
  assert.deepEqual(await again.texts(), await one.texts());
  // Then only what is new is read.
  there.fails = null; there.asked = [];
  await there.say('s9', 'New.');
  await again.jake.sync();
  assert.ok((await again.texts()).includes('New.'));
  assert.deepEqual(there.asked, ['holder', 'items', 'holder']);
  there.asked = [];
  await again.jake.sync();
  assert.deepEqual(there.asked, ['holder'], 'nothing new is one small request');
});

test('a long history shows its newest part first and goes on where it stopped', async () => {
  const there = server();
  for (let n = 1; n <= 450; n += 1) await there.say(`s${n}`, `Message ${n}`);
  const one = phoneOf(there);
  // The network goes after the first page.
  const items = there.cloud.items;
  let pages = 0;
  there.cloud.items = async (...it) => { pages += 1; if (pages === 2) throw new Error('no network'); return items(...it); };
  await one.jake.sync();
  const first = await one.texts();
  assert.equal(first.length, 200);
  assert.ok(first.includes('Message 450') && !first.includes('Message 1'));
  await there.say('s451', 'Message 451');
  const again = phoneOf(there, { shelf: one.shelf });
  await again.jake.sync();
  assert.equal((await again.texts()).length, 451);
  assert.equal(pages, 5, 'a page that was read is not read again');
});

test('what was deleted goes, also when the account has cleared the deletion away', async () => {
  const there = server();
  for (const n of [1, 2, 3]) await there.say(`s${n}`, `Message ${n}`);
  const one = phoneOf(there);
  await one.jake.sync();
  await there.put('said/s1', null, { deleted: true });
  await one.jake.sync();
  assert.deepEqual(await one.texts(), ['Message 2', 'Message 3']);
  // This one it never hears of: the row is gone, and the account says up to where it swept.
  const gone = await there.put('said/s2', null, { deleted: true });
  there.rows.delete(gone.name);
  there.swept = gone.position;
  await there.say('s4', 'Message 4');
  await there.all();
  await one.jake.sync();
  assert.deepEqual(await one.texts(), ['Message 3', 'Message 4']);
  assert.deepEqual(await phoneOf(there, { shelf: one.shelf }).texts(), ['Message 3', 'Message 4']);
  // The name again: it counts from one there.
  await there.say('s2', 'Message 2 again');
  await there.all();
  await one.jake.sync();
  assert.deepEqual([await one.texts(), await one.note()], [['Message 2 again', 'Message 3', 'Message 4'], null]);
});

test('an account that leaves things out takes nothing from this device', async () => {
  const there = server();
  for (const n of [1, 2, 3]) await there.say(`s${n}`, `Message ${n}`);
  await there.all();
  const one = phoneOf(there);
  await one.jake.sync();
  const all = ['Message 1', 'Message 2', 'Message 3'];
  assert.deepEqual([await one.texts(), await one.note()], [all, null]);
  const honest = new Map(there.rows);
  for (const out of [['said/s1', 'said/s2'], ['said/s1', 'said/s2', 'said/s3', 'all'], ['all', 'said/s3']]) {
    there.rows = new Map(honest);
    for (const name of out) there.rows.delete(await itemName(key, name));
    there.swept = ++there.position;
    await one.jake.sync();
    assert.deepEqual([await one.texts(), await one.note()], [all, OLDER_COPY], out.join());
    assert.deepEqual(await phoneOf(there, { shelf: one.shelf }).texts(), all);
  }
  // It shows a new message without what goes with it, and then says there never was one.
  there.rows = new Map(honest);
  const { version } = there.rows.get(await itemName(key, 'all'));
  const row = await there.put('said/s4', { text: 'Message 4', at }, { all: version + 1 });
  const two = phoneOf(there);
  await two.jake.sync();
  // One that names no version takes nothing back.
  const none = await there.put('said/s5', { text: 'Message 5', at }, { all: 'x' });
  await two.jake.sync();
  for (const it of [row, none]) there.rows.delete(it.name);
  there.swept = ++there.position;
  await two.jake.sync();
  assert.deepEqual([await two.texts(), await two.note()], [[...all, 'Message 4', 'Message 5'], OLDER_COPY]);
  // The computer that has him writes it again, and this device goes along.
  there.rows = new Map(honest);
  there.rows.delete(await itemName(key, 'said/s1'));
  await there.say('s1', 'Message 1, changed');
  await there.all();
  const again = phoneOf(there, { shelf: one.shelf });
  await again.jake.sync();
  assert.deepEqual([await again.texts(), await again.note()], [['Message 1, changed', 'Message 2', 'Message 3'], null]);
});

test('what a removed device said of the sum ends with its key', async () => {
  // A version that nobody reaches, and what is no version.
  for (const all of [Number.MAX_SAFE_INTEGER, 1e300, 1.5, 'x', [9], { a: 1 }]) {
    const there = server();
    await there.say('s1', 'Message 1');
    await there.put('said/s2', { text: 'Message 2', at }, { all });
    await there.all();
    const one = phoneOf(there);
    await one.jake.sync();
    assert.deepEqual(await one.texts(), ['Message 1', 'Message 2']);
    // It is removed, and the computer that has him seals everything with the next key. What it
    // left is deleted, and the account has cleared that away.
    there.generation = 3;
    there.swept = there.rows.get(await itemName(key, 'all')).position + 1;
    there.position += 1;
    there.rows.delete(await itemName(key, 'said/s2'));
    await there.put('said/s1', { text: 'Message 1', at }, { with_: next });
    await there.all(next);
    one.keys = newest;
    one.jake.mustFollow = true;
    await one.jake.sync();
    assert.deepEqual([await one.texts(), await one.note()], [['Message 1'], null], JSON.stringify(all));
  }
});

test('what is left under an older key stays, counts, and is never read', async () => {
  const there = server();
  for (const n of [1, 2]) await there.say(`s${n}`, `Message ${n}`);
  await there.put('row/jake_mood/x', { mood: 'new' }, { format: 2 });
  await there.all();
  const one = phoneOf(there);
  await one.jake.sync();
  assert.match(await one.note(), /newer version of Noyce/);
  // The next key. Nobody with that Noyce came to seal it again, and nothing older is read now.
  there.generation = 3;
  for (const n of [1, 2]) await there.put(`said/s${n}`, { text: `Message ${n}`, at }, { with_: next });
  // A device that was removed still writes with the key it had.
  await there.put('said/s9', { text: 'Forged', at });
  await there.all(next);
  const late = { ownKey: async () => ({ owner: account, id: phone.id, keys: newest, floor: 3, cannot: false, said: null }) };
  const both = [phoneOf(there, { shelf: one.shelf, ...late }), phoneOf(there, late)];
  for (const it of both) {
    await it.jake.sync();
    assert.deepEqual(await it.texts(), ['Message 1', 'Message 2']);
    assert.match(await it.note(), /cannot be read any more/);
  }
  // Something else is deleted, and the account has cleared that away: it still fits.
  there.rows.delete(await itemName(key, 'said/s2'));
  there.swept = ++there.position;
  await there.all(next);
  for (const { shelf } of both) {
    // Also after a start.
    const it = phoneOf(there, { shelf, ...late });
    await it.jake.sync();
    assert.deepEqual(await it.texts(), ['Message 1']);
    assert.match(await it.note(), /cannot be read any more/);
  }
  // Once it is gone nothing is said of it.
  for (const name of ['row/jake_mood/x', 'said/s9']) there.rows.delete(await itemName(key, name));
  there.swept = ++there.position;
  await there.all(next);
  const it = phoneOf(there, { shelf: one.shelf, ...late });
  await it.jake.sync();
  assert.deepEqual([await it.texts(), await it.note()], [['Message 1'], null]);
});

test('a server that rolls back, swaps or forges is noticed, and this device keeps what it had', async () => {
  const lies = [
    ['an older copy', async (there, had) => { there.rows.set(had.name, { ...had, position: ++there.position }); }, OLDER_COPY],
    ['everything from before', async (there) => { there.position -= 1; }, OLDER_COPY],
    ['a forged one', async (there) => { const row = await there.say('s1', 'Forged'); row.sealed = row.sealed.replace(/.$/, (c) => (c === '0' ? '1' : '0')); }, NOT_HIS],
    ['one with the key of a removed device', async (there) => { await there.say('s1', 'Forged'); }, OLDER_COPY, (it) => { it.floor = 3; }],
  ];
  for (const [what, lie, says, before] of lies) {
    const there = server();
    const had = { ...await there.say('s1', 'Old') };
    await there.say('s1', 'Mine');
    const one = phoneOf(there, { keys: newest });
    there.generation = 3;
    await one.jake.sync();
    before?.(one);
    await lie(there, had);
    one.jake.mustFollow = true;
    await one.jake.sync();
    assert.deepEqual([await one.texts(), await one.note()], [['Mine'], says], what);
    // It stays said while he is open, not only until the next look.
    await one.jake.sync();
    assert.equal(await one.note(), says, what);
  }
});

test('what a newer Noyce wrote stays as it is, and is read after the update', async () => {
  const there = server();
  await there.say('s1', 'Old');
  const one = phoneOf(there);
  await one.jake.sync();
  const row = await there.put('said/s1', { text: 'New way', at }, { format: 2 });
  await one.jake.sync();
  assert.deepEqual(await one.texts(), ['Old']);
  assert.match(await one.note(), /newer version of Noyce/);
  assert.equal(one.shelf.rows.get(row.name).sealed, row.sealed);
  // The next start says so too, without anything new in the account.
  const again = phoneOf(there, { shelf: one.shelf });
  await there.say('s2', 'Other');
  await again.jake.sync();
  assert.match(await again.note(), /newer version of Noyce/);
});

test('a new key is followed first, and a device that cannot follow says so', async () => {
  const there = server();
  await there.say('s1', 'Old');
  const one = phoneOf(there);
  await one.jake.sync();
  there.generation = 3;
  await there.put('said/s2', { text: 'After', at }, { with_: next });
  await one.jake.sync();
  assert.deepEqual(await one.texts(), ['Old']);
  assert.match(await one.note(), /could not follow/);
  one.onFollow = () => { one.keys = newest; };
  await one.jake.sync();
  assert.deepEqual([await one.texts(), await one.note()], [['Old', 'After'], null]);
});

test('a message waits, shows as waiting, and counts once', async () => {
  const there = server();
  await there.say('s1', 'Hello');
  const one = phoneOf(there);
  await one.jake.sync();
  // No network: it waits on the device, sealed, also when the app is closed.
  there.fails = new Error('no network');
  const id = 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee', inbox = id.replaceAll('-', '');
  const said = (await one.ask('say', { id, text: 'Buy milk', reply_to: 's1', zone: 'Asia/Karachi', since: at })).messages.at(-1);
  assert.deepEqual([said.id, said.text, said.waits, said.reply_to.text], [id, 'Buy milk', true, 'Hello']);
  assert.equal(/Buy milk/.test(JSON.stringify([...one.shelf.waiting.values()])), false);
  await one.jake.sync();
  const again = phoneOf(there, { shelf: one.shelf });
  assert.deepEqual(await again.texts(), ['Hello', 'Buy milk']);
  await again.jake.sync();
  there.fails = null;
  await again.jake.sync();
  // The same id the live link would have sent, so he counts it once.
  assert.deepEqual([there.open(inbox).kind, there.open(inbox).id, there.open(inbox).text, there.open(inbox).reply_to, there.open(inbox).zone], ['say', id, 'Buy milk', 's1', 'Asia/Karachi']);
  assert.equal(there.inbox.get(inbox).from, phone.id);
  there.asked = [];
  await again.jake.sync();
  assert.equal(there.asked.includes('send'), false, 'sent once');
  assert.equal((await again.ask('thread')).messages.at(-1).waits, true);
  // The holder writes the message as an item and takes it, in one step.
  await there.put(`row/jake_message/${id}`, { id, text: 'Buy milk', created_at: '2026-12-26 09:00:00+00:00', about: null });
  there.inbox.get(inbox).taken = true;
  await again.jake.sync();
  const after = (await again.ask('thread', { since: at })).messages.filter((m) => m.text === 'Buy milk');
  assert.deepEqual([after.length, after[0].waits, again.shelf.waiting.size], [1, undefined, 0]);
});

test('a tick, a reminder and a yes go the same way; what cannot wait says it needs a computer', async () => {
  const there = server();
  for (const [name, row] of Object.entries(fixture('items-v1'))) await there.put(`row/${name}`, row);
  const one = phoneOf(there);
  await one.jake.sync();
  assert.equal((await one.ask('tick', { id: 2, done: true })).lists.find((it) => it.id === 2).done_at === null, false);
  assert.equal((await one.ask('unremind', { id: 1 })).reminders.length, 1);
  assert.equal((await one.ask('approve', { task: 't3', seen: ['o1'], since: at })).tasks.find((it) => it.task.id === 't3').asked, true);
  await settle(() => there.inbox.size === 3);
  assert.deepEqual([...there.inbox.keys()].map((id) => there.open(id)).map((it) => [it.kind, it.request]), [
    ['do', { type: 'jake', op: 'tick', id: 2, done: true }], ['do', { type: 'jake', op: 'unremind', id: 1 }], ['do', { type: 'jake', op: 'approve', task: 't3', seen: ['o1'] }],
  ].map(([kind, { type: _, ...request }]) => [kind, request]));
  for (const [op, more] of [['settings', { settings: { enabled: true } }], ['clear', {}], ['memory', { text: 'x' }]]) await assert.rejects(one.ask(op, more), /needs one of Jake.s computers/, op);
  assert.equal(there.inbox.size, 3);
});

test('a message the account refuses says why; after a new key it is sealed again', async () => {
  const there = server();
  await there.say('s1', 'Hello');
  const one = phoneOf(there);
  await one.jake.sync();
  there.full = true;
  await one.ask('say', { id: 'aaaaaaaa-bbbb-4ccc-8ddd-000000000001', text: 'One' });
  await settle(async () => (await one.ask('thread')).messages.at(-1).error);
  const refused = (await one.ask('thread')).messages.at(-1);
  assert.match(refused.error, /Too much waits/);
  assert.equal(refused.waits, false);
  // Sent again with the same id once there is room, and the key has changed meanwhile.
  there.full = false; there.generation = 3;
  one.onFollow = () => { one.keys = newest; };
  await one.ask('say', { id: 'aaaaaaaa-bbbb-4ccc-8ddd-000000000001', text: 'One' });
  await settle(async () => { await one.jake.sync(); return there.inbox.size === 1; });
  assert.deepEqual([[...there.inbox.values()][0].generation, there.open([...there.inbox.keys()][0]).text], [3, 'One']);
});

test('a device nobody let in reads nothing and is told how, and one taken off forgets him', async () => {
  const there = server();
  await there.say('s1', 'Hello');
  const stranger = phoneOf(there, { keys: [] });
  await stranger.jake.sync();
  await assert.rejects(stranger.ask('thread'), { message: NOT_APPROVED });
  await assert.rejects(stranger.ask('say', { id: 'x', text: 'x' }), { message: NOT_APPROVED });
  assert.deepEqual(there.asked, ['holder']);
  const one = phoneOf(there);
  await one.jake.sync();
  await one.ask('say', { id: 'aaaaaaaa-bbbb-4ccc-8ddd-000000000001', text: 'One' });
  there.generation = 3;
  one.onFollow = () => { one.keys = []; };
  await one.jake.sync();
  assert.deepEqual([one.shelf.rows.size, one.shelf.waiting.size, one.shelf.meta], [0, 0, null]);
  await assert.rejects(one.ask('thread'), { message: NOT_APPROVED });
  // What another sign-in, or this device before it was let in again, left here is not shown.
  const left = memoryShelf();
  await left.save({ owner: 'somebody else', id: phone.id, position: 1, low: null, round: 1 }, [...there.rows.values()]);
  const other = phoneOf(there, { shelf: left });
  there.fails = new Error('no network');
  await assert.rejects(other.ask('thread'), /offline/);
  assert.equal(left.rows.size, 0);
});

test('without the database step, or with no Jake in the account, all is as before', async () => {
  for (const change of [(it) => { it.fails = new NotSetUp(); }, (it) => { it.none = true; }]) {
    const there = server();
    change(there);
    const one = phoneOf(there);
    await one.jake.sync();
    await assert.rejects(one.ask('thread'), { message: 'Your desktop is offline.' });
    assert.deepEqual(await one.ask('state', {}, async () => ({ type: 'jake', mood: 'watching' })), { type: 'jake', mood: 'watching' });
    assert.equal(one.changes, 0);
    // Without the step it does not ask again until his screen is opened again.
    there.asked = [];
    await one.jake.sync();
    assert.deepEqual(there.asked, there.none ? ['holder'] : []);
  }
});

test('a computer that answers is asked first, and one that breaks off loses nothing', async () => {
  const there = server();
  await there.say('s1', 'Hello');
  const one = phoneOf(there);
  await one.jake.sync();
  await one.ask('say', { id: 'aaaaaaaa-bbbb-4ccc-8ddd-000000000001', text: 'Waits' });
  one.live = true;
  const live = { type: 'jake', messages: [{ id: 's1', mine: false, text: 'Hello, live', at }], typing: false, doing: null, earlier: false };
  assert.deepEqual((await one.ask('thread', {}, async () => live)).messages.map((m) => m.text), ['Hello, live', 'Waits']);
  // What it refuses is refused; it does not wait in the account.
  await assert.rejects(one.ask('say', { id: 'x', text: 'x' }, async () => { throw new CommandError({ type: 'error', message: 'No agent is signed in.' }); }), /No agent is signed in/);
  // The line broke: nobody knows whether it arrived, and the id makes it count once.
  const lost = async () => { throw new Error('lost'); };
  assert.equal((await one.ask('say', { id: 'aaaaaaaa-bbbb-4ccc-8ddd-000000000002', text: 'Broke off', since: at }, lost)).messages.at(-1).waits, true);
  await assert.rejects(one.ask('approve', { task: 't3' }, lost), /lost/);
  assert.deepEqual((await one.ask('thread', { since: at }, lost)).messages.map((m) => m.text), ['Hello', 'Waits', 'Broke off']);
  // The selected computer has no Jake of its own: his are read from the account.
  const none = { type: 'jake', settings: { met: false } };
  assert.ok((await one.ask('state', {}, async () => none)).account);
  assert.deepEqual((await one.ask('thread', { since: at }, async () => live)).messages.map((m) => m.text), ['Hello', 'Waits', 'Broke off']);
});

test('with his key here a message goes into the account, and without it waits on this device', async () => {
  const { AccountSource } = await import('../app-ui/data/account.ts');
  const { RemoteLink } = await import('../app-ui/data/remote.ts');
  const link = new RemoteLink();
  link.start = () => undefined;
  const source = new AccountSource(link);
  source.resolveScopeSync = () => ({ owner: account, desktopId: 'desk' });
  link.state = 'offline';
  const ready = () => ['jake', 'another-chat'].map((chat) => source.outbox.host.ready(chat));
  assert.deepEqual(ready(), [false, false]);
  const there = server();
  await there.say('s1', 'Hello');
  const one = phoneOf(there);
  source.jakeHere = one.jake;
  source.jake = Promise.resolve(one.jake);
  assert.deepEqual(ready(), [false, false]);
  await one.jake.sync();
  // Other chats still wait here for their computer.
  assert.deepEqual(ready(), [true, false]);
  const id = 'aaaaaaaa-bbbb-4ccc-8ddd-000000000003';
  const reply = await source.outbox.send('jake', 'Buy milk', id, { direct: () => source.command({ type: 'jake', op: 'say', id, text: 'Buy milk', since: at }, 'jake') });
  assert.deepEqual([reply.status, reply.messages.at(-1).text, reply.messages.at(-1).waits], [undefined, 'Buy milk', true]);
  await settle(() => there.inbox.size === 1);
});

test('it looks only while his screen is open and seen', async () => {
  mock.timers.enable({ apis: ['setInterval', 'Date'], now: Date.parse('2026-12-20T12:00:00Z') });
  try {
    const there = server();
    await there.say('s1', 'Hello');
    const one = phoneOf(there);
    const pass = async (seconds) => {
      there.asked = [];
      for (let n = 0; n < seconds; n += 5) { mock.timers.tick(5000); for (let i = 0; i < 20; i += 1) await new Promise((done) => setImmediate(done)); }
      return there.asked.filter((it) => it === 'holder').length;
    };
    const stop = one.jake.open();
    await one.jake.sync();
    assert.equal(await pass(60), 12);
    one.live = true;
    assert.ok(await pass(600) <= 21, 'with a computer it asks twice a minute');
    document.hidden = true;
    assert.equal(await pass(600), 0);
    document.hidden = false;
    stop();
    assert.equal(await pass(600), 0);
  } finally { mock.timers.reset(); document.hidden = false; }
});
