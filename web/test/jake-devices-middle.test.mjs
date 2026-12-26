// A phone that has Jake's key asks a computer about his devices. The connection between them is
// Remote, whose keys pass through the account: whoever runs the account can sit in the middle of
// it, read every request and every answer, change them, and answer in the computer's place. It
// also holds the account's tables. These tests put such a server there and run the phone's own
// code (app-ui/data/jake-devices.ts) against it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { randomBytes } from 'node:crypto';
import * as device from '../lib/jake-device.mjs';
import * as remoteCrypto from '../lib/remote-crypto.mjs';
import { account, accountOf, another, desk, id, join, key, member, open, phone, proofOf, reads, seal, sealKey, sealList, sealNote } from './jake-standin.mjs';

const require = createRequire(import.meta.url), ts = require('typescript');
const compiled = ts.transpileModule(readFileSync(new URL('../app-ui/data/jake-devices.ts', import.meta.url), 'utf8'),
  { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
const ONLY_HERE = 'This is done at the computer itself, or from a phone or browser that has Jake\'s newest key.';
const refusal = { type: 'error', request_type: 'jake_devices', message: ONLY_HERE };
const next = { generation: 3, secret: '11'.repeat(32), names: key.names };

/**
 * The computer, as crates/daemon/src/jake/devices.rs answers a device that Remote let in: it shows
 * the view to anybody, gives out a number for one sealed question, and does the rest only for a
 * question sealed with Jake's newest key. `does` says what a request changes and adds. `devices`
 * are the ones it shows, under the names it knows them by.
 */
function computer(does = () => ({}), devices = [desk, phone]) {
  const given = new Set();
  const it = { key, recovery: 'saved', devices: devices.map(member) };
  const view = asked => ({ type: 'jake_devices', on: true, asked, state: 'ready', me: desk.id, generation: it.key.generation, recovery: it.recovery, note: null, pending: null,
    devices: it.devices.map(one => ({ id: one.id, name: one.name, kind: one.kind, me: one.id === desk.id, first_seen: 1, listed_as: null, removing: false })) });
  const place = (side, request, with_) => `noyce-jake-${side}-v1|${account}|${request.computer}|${request.phone}|${with_.generation}`;
  it.answer = async request => {
    const op = request.op ?? 'state';
    if (op === 'challenge') {
      const nonce = randomBytes(16).toString('hex');
      given.add(nonce);
      return { type: 'jake_devices', nonce };
    }
    if (op === 'state' || op === 'look') return view('far');
    if (op !== 'sealed' || !given.delete(request.computer) || request.generation !== it.key.generation) return refusal;
    // The answer is sealed with the key the question came with, also when it starts the next one.
    const with_ = it.key;
    let inside;
    try { inside = JSON.parse(open(with_.secret, place('ask', request, with_), request.sealed)); } catch { return refusal; }
    const more = await does(inside, it);
    return { type: 'jake_devices', sealed: seal(with_.secret, place('reply', request, with_), JSON.stringify(more?.type === 'error' ? more : { ...view('key'), ...more })) };
  };
  return it;
}

/** An account in which the desk let the phone in, and every device of `more` after it. */
async function accountWith(more = []) {
  const account_ = accountOf();
  await account_.first(desk, key);
  const listed = [desk];
  for (const it of [phone, ...more]) {
    await account_.list(member(it));
    listed.push(it);
    await account_.letIn(proofOf(key), desk, it, [key], [...listed]);
  }
  return account_;
}

/**
 * The account as a phone reads it itself: `account_` (jake-standin.mjs) as the tables and the one
 * function a phone may call. Nothing of Jake's can be written to a table: every try is counted.
 * The server can show anything there: a test changes `account_`.
 */
function tables(account_) {
  const hex = sealed => (sealed ? `\\x${sealed}` : null);
  const all = {
    noyce_jake_devices: () => [...account_.rows.values()].map(row => ({ ...row, public_key: row.key, memory: hex(row.memory) })),
    noyce_jake_keys: () => account_.sealed.map(row => ({ ...row, sealed: hex(row.sealed) })),
    noyce_jake_holder: () => (account_.generation || account_.roster ? [{ generation: account_.generation, roster: hex(account_.roster?.sealed), roster_version: account_.roster?.version ?? 0, roster_generation: account_.roster?.generation ?? 0, roster_format: account_.roster?.format ?? 0 }] : []),
    noyce_jake_closed: () => [...account_.ended].map(([generation, row]) => ({ generation, format: row.format, sealed: hex(row.sealed) })),
  };
  const tries = { written: [], called: [], down: false };
  const done = data => Promise.resolve(tries.down ? { data: null, error: { message: 'fetch failed' } } : { data, error: null });
  const from = table => {
    const filters = [];
    const rows = () => all[table]().map(row => ({ user_id: account, ...row })).filter(row => filters.every(([name, value]) => row[name] === value));
    const denied = how => () => { tries.written.push(`${how} ${table}`); return Promise.resolve({ data: null, error: { code: '42501', message: 'permission denied' } }); };
    const query = {
      select: () => query,
      eq: (name, value) => { filters.push([name, value]); return query; },
      insert: denied('insert'), update: denied('update'), delete: denied('delete'), upsert: denied('upsert'),
      maybeSingle: () => done(rows()[0] ?? null),
      then: (resolve, reject) => done(rows()).then(resolve, reject),
    };
    return query;
  };
  const rpc = async (name, args) => {
    tries.called.push(name);
    if (tries.down) return done(null);
    try {
      if (name !== 'noyce_jake_list') throw new Error('42883');
      await account_.list({ id: args.p_id, key: args.p_public_key, kind: args.p_kind, name: args.p_name, tag: args.p_tag });
      return { data: null, error: null };
    } catch (error) {
      return { data: null, error: { message: error.message } };
    }
  };
  return { tries, supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: account } } } }) }, from, rpc } };
}

/** A phone or browser with what it keeps, connected to `wire` and signed in to `account_`. */
function phoneWith(wire, kept = { keys: [key], approver: id(desk) }, account_ = accountOf()) {
  const records = new Map([['jake', { offer: { owner_id: account }, id: phone.id, pair: phone.local, ...kept }]]);
  const indexedDB = { open() {
    const request = { result: {
      close() {},
      transaction() {
        const tx = { objectStore: () => ({ get: name => ({ result: records.get(name) }), put: (value, name) => { records.set(name, value); return { result: name }; } }) };
        setTimeout(() => tx.oncomplete?.());
        return tx;
      },
    } };
    setTimeout(() => request.onsuccess?.());
    return request;
  } };
  const served = tables(account_);
  const modules = { '../../lib/supabase': { supabase: served.supabase }, '../../lib/remote-crypto.mjs': remoteCrypto, '../../lib/jake-device.mjs': device };
  const exports = {};
  // In this realm, so an error of the library is an Error to the code that catches it.
  new Function('require', 'exports', 'indexedDB', 'matchMedia', compiled)(name => modules[name], exports, indexedDB, () => ({ matches: true }));
  const source = { kind: 'account', demo: false, command: async request => {
    const reply = await wire(request);
    if (reply?.type === 'error') throw new Error(reply.message);
    return reply;
  } };
  return { ask: (op, more) => exports.jakeDevices(source, op, more), kept: () => records.get('jake'), account: account_, tries: served.tries };
}

/** The server in the middle: it passes on what `changed` does not answer itself, and reads all. */
function middle(next, changed = () => undefined) {
  const passed = [];
  const wire = async request => {
    passed.push(JSON.stringify(request));
    const reply = await changed(request, next) ?? await next(request);
    passed.push(JSON.stringify(reply));
    return reply;
  };
  return Object.assign(wire, { passed });
}

test('the code a person types on the phone does not pass the server in clear', async () => {
  const found = { id: 'c'.repeat(32), name: 'Laptop', kind: 'computer' };
  const desk_ = computer(inside => (inside.code !== join.code ? refusal : inside.op === 'find' ? { device: found } : inside.op === 'approve' ? { approved: found.name } : refusal));
  const wire = middle(desk_.answer);
  const it = phoneWith(wire);
  const first = await it.ask('find', { code: join.code }).catch(error => error);
  assert.equal(reads(wire.passed, join.code), false, 'the code passed the server in clear');
  assert.deepEqual(first.device, found);
  const yes = await it.ask('approve', { code: join.code });
  assert.equal(yes.approved, 'Laptop');
  assert.equal(reads(wire.passed, join.code), false);
  // Nor what is asked: only that something sealed went by, and the look of a device without a key.
  assert.deepEqual([...new Set(wire.passed.map(frame => JSON.parse(frame).op).filter(Boolean))], ['challenge', 'sealed']);
});

test('a server that says a newer key is current gives the phone no key', async () => {
  // It answers as a computer that has a newer key, and holds the account: there its own device is
  // listed, the newer key is called current, and that key is sealed for the phone by its device,
  // once under its own id and once under the desk's.
  const theirs = await another('Desk');
  const made = { generation: 3, secret: 'ee'.repeat(32), names: 'ef'.repeat(32) };
  const row = await sealKey(theirs, phone, made);
  const lies = { type: 'jake_devices', on: true, asked: 'hand', state: 'ready', me: theirs.id, generation: 3, recovery: 'saved', note: null, devices: [] };
  const wire = middle(computer().answer, request => {
    if (request.op === 'challenge') return undefined;
    if (request.op === 'sealed') return { type: 'jake_devices', sealed: seal(made.secret, 'noyce-jake-reply-v1', '{}') };
    return lies;
  });
  const account_ = await accountWith();
  const it = phoneWith(wire, undefined, account_);
  await it.ask('look');
  const before = structuredClone({ keys: it.kept().keys, approver: it.kept().approver, members: it.kept().members });
  account_.rows.set(theirs.id, { ...member(theirs), tag: null });
  account_.sealed.push(row, { ...row, sender: desk.id });
  Object.assign(account_, { generation: 3, roster: sealList(made, 1, [theirs, phone]) });
  const view = await it.ask('look');
  const now = () => ({ keys: it.kept().keys, approver: it.kept().approver, members: it.kept().members });
  assert.deepEqual(now(), before, 'the phone took a key or a list from the server');
  // It says that it cannot follow, and asks for nothing that would need the key.
  assert.equal(view.phone.state, 'cannot');
  await assert.rejects(it.ask('find', { code: join.code }), { message: device.NOT_THE_COMPUTER });
  assert.equal(reads(wire.passed, join.code), false);
  assert.deepEqual(now(), before);
});

test('what a phone with the key shows is what it knows itself, not what the server or a list says', async () => {
  // The server gives every device another name, so that the wrong one would be removed.
  const renamed = reply => (Array.isArray(reply?.devices) ? { ...reply, devices: reply.devices.map(one => ({ ...one, name: one.name === 'Desk' ? 'Phone' : 'Desk' })) } : reply);
  const account_ = await accountWith();
  const wire = middle(computer().answer, async (request, next_) => renamed(await next_(request)));
  const it = phoneWith(wire, undefined, account_);
  const view = await it.ask('look');
  assert.deepEqual(view.devices.map(one => one.name), ['Desk', 'Phone'], 'the phone showed the server\'s names');
  assert.equal(view.phone.state, 'ready');
  // A device with Jake's key swaps the two names in the list, and the computer shows them that
  // way. The phone keeps the names it first saw under each id, and says what the list calls them.
  account_.roster = sealList(key, account_.roster.version + 1, [{ ...desk, name: 'Phone', kind: 'phone' }, { ...phone, name: 'Desk', kind: 'computer' }]);
  const swapped = computer(() => ({}), [{ ...desk, name: 'Phone', kind: 'phone' }, { ...phone, name: 'Desk', kind: 'computer' }]);
  const later = await phoneWith(middle(swapped.answer), it.kept(), account_).ask('look');
  assert.deepEqual(later.devices.map(one => [one.id, one.name, one.kind, one.listed_as?.name]), [[desk.id, 'Desk', 'computer', 'Phone'], [phone.id, 'Phone', 'phone', 'Desk']]);
  assert.equal(typeof later.devices[0].first_seen, 'number');
  // A sealed answer with one character changed, one from another question, and none at all.
  for (const spoil of [reply => ({ ...reply, sealed: reply.sealed.replace(/.$/, c => (c === '0' ? '1' : '0')) }), () => JSON.parse(wire.passed.findLast(frame => frame.includes('"sealed"') && !frame.includes('"op"'))), () => ({ type: 'jake_devices' })]) {
    const spoiled = middle(computer().answer, async (request, next_) => (request.op === 'sealed' ? spoil(await next_(request)) : undefined));
    await assert.rejects(phoneWith(spoiled).ask('recovery_new'), { message: device.NOT_THE_COMPUTER });
  }
});

test('a phone without the key only looks, and sends nothing else in clear', async () => {
  // It has nothing to seal with. A code typed there would be read on the way, and whoever reads
  // a new device's code in time can answer that device in a computer's place.
  const wire = middle(computer().answer);
  const none = phoneWith(wire, { keys: [] });
  const view = await none.ask('look');
  assert.deepEqual([view.phone.state, view.asked, view.devices.length], ['none', 'far', 2]);
  for (const [op, more] of [['find', { code: join.code }], ['approve', { code: join.code }], ['remove', { device: desk.id }], ['remove', { device: desk.id, keep: [] }], ['recovery_new', {}], ['recovery_saved', {}]]) {
    await assert.rejects(none.ask(op, more), /cannot read Jake yet/, op);
  }
  assert.equal(reads(wire.passed, join.code), false, 'the code passed the server in clear');
  assert.deepEqual([...new Set(wire.passed.map(frame => JSON.parse(frame).op).filter(Boolean))], ['look']);
});

test('a recovery code reaches the phone sealed, and saving it is said sealed', async () => {
  const code = 'RCVRY-AAAAA-BBBBB-CCCCC-DDDDD';
  const desk_ = computer((inside, it) => {
    if (inside.op === 'recovery_new') { it.recovery = 'unsaved'; return { recovery_code: code }; }
    if (inside.op === 'recovery_saved') it.recovery = 'saved';
    return {};
  });
  const wire = middle(desk_.answer);
  const it = phoneWith(wire);
  const view = await it.ask('recovery_new').catch(error => error);
  assert.equal(wire.passed.some(frame => frame.includes('recovery_new')), false, 'what was asked passed the server in clear');
  assert.deepEqual([view.recovery_code, view.recovery], [code, 'unsaved']);
  assert.equal(reads(wire.passed, code), false, 'the recovery code passed the server in clear');
  assert.equal((await it.ask('recovery_saved')).recovery, 'saved');
});

test('a code is shown only once the account lists the device, and each time for a new device', async () => {
  const account_ = await accountWith();
  const it = phoneWith(middle(computer().answer), { keys: [] }, account_);
  // The account does not answer: no code, and nothing is kept that would show one later.
  it.tries.down = true;
  await assert.rejects(it.ask('join'), /could not reach your account/);
  assert.deepEqual([it.kept().code, it.kept().id, account_.rows.size], [undefined, phone.id, 2]);
  assert.equal((await it.ask('state')).phone.state, 'none');
  // It answers: the device is listed under the id of a new key, with what its code makes, and
  // only then the code is shown.
  it.tries.down = false;
  const view = await it.ask('join');
  const first = it.kept();
  assert.deepEqual([view.phone.state, view.phone.code, view.phone.id], ['joining', first.code, first.id]);
  assert.match(first.code, /^([0-9A-Z]{5}-){3}[0-9A-Z]{5}$/);
  assert.notEqual(first.id, phone.id);
  assert.equal(first.id, await device.deviceId(first.pair.publicHex));
  const row = account_.rows.get(first.id);
  assert.deepEqual([row.key, row.kind, row.name, row.tag], [first.pair.publicHex, 'phone', `Phone ${first.id.slice(-4)}`, await device.tag(first.code, account, { id: first.id, key: first.pair.publicHex })]);
  // Asked again, it is another device with another code: nothing that names the first passes for it.
  await it.ask('join');
  assert.ok(it.kept().id !== first.id && it.kept().code !== first.code && account_.rows.has(it.kept().id));
  // Cancelling is done here alone, and a phone writes no table of Jake's at any point.
  assert.equal((await it.ask('cancel')).phone.state, 'none');
  assert.deepEqual([it.tries.written, [...new Set(it.tries.called)]], [[], ['noyce_jake_list']]);
});

test('a phone that is let in takes what the computer knows, and says since when it knows the others when it got nothing', async () => {
  const laptop = await another('Laptop');
  for (const handed of [true, false]) {
    const account_ = accountOf();
    await account_.first(desk, key);
    await account_.list(member(laptop));
    await account_.letIn(proofOf(key), desk, laptop, [key], [desk, laptop]);
    const it = phoneWith(middle(computer(() => ({}), [desk, laptop]).answer), { keys: [] }, account_);
    await it.ask('join');
    const me = { id: it.kept().id, key: it.kept().pair.publicHex, kind: 'phone', name: `Phone ${it.kept().id.slice(-4)}` };
    assert.equal((await it.ask('state')).phone.state, 'joining');
    // The desk lets it in with the code from the phone's screen, and hands over what it knows.
    const known = { [desk.id]: { key: desk.key, kind: 'computer', name: 'Desk', first_seen: 100 }, [laptop.id]: { key: laptop.key, kind: 'computer', name: 'Laptop', first_seen: 200 }, [me.id]: { ...me, id: undefined, first_seen: 300 } };
    delete known[me.id].id;
    const to = { ...me, local: it.kept().pair };
    await account_.letIn(proofOf(key), desk, to, [key], [desk, laptop, to], { answer: await device.answer(it.kept().code, account, me, id(desk), key.generation), memory: handed ? await sealNote(desk, to, known) : null });
    const view = await it.ask('state');
    assert.deepEqual([view.phone.state, view.phone.code, it.kept().keys], ['ready', undefined, [key]]);
    assert.equal(it.kept().known[laptop.id]?.first_seen, handed ? 200 : undefined);
    assert.equal(typeof it.kept().alone_since, handed ? 'object' : 'number');
    // It looks at the list itself and remembers every device from then on.
    await it.ask('look');
    assert.deepEqual(it.kept().members.map(one => one.name), ['Desk', 'Laptop', me.name]);
    assert.equal(it.kept().known[laptop.id].first_seen <= 200, handed);
  }
});

test('a removal asks on the phone who stays, as the phone knows them, and the new code comes with the new key', async () => {
  const [laptop, lost] = [await another('Laptop'), await another('Lost phone', 'phone')];
  const code = 'RCVRY-EEEEE-FFFFF-GGGGG-HHHHH';
  const account_ = await accountWith([laptop, lost]);
  const asked = [];
  const desk_ = computer(async (inside, state) => {
    asked.push(inside);
    if (inside.op === 'recovery_new') return { recovery_code: code };
    if (inside.op !== 'remove') return {};
    // The computer says which devices it would seal the next key for, under names of its own.
    const stay = state.devices.filter(one => one.id !== inside.device);
    if (!inside.keep) return { confirm: { device: { ...state.devices.find(one => one.id === inside.device), name: 'whatever', me: false }, me: desk.id, staying: stay.map(one => ({ ...one, name: `${one.name}?` })), lost: [laptop.id], alone_since: 7 } };
    // One call in the account: the closing list of the key that ends, the next key for those who
    // were confirmed and nobody else, and its first list.
    const kept = [desk, phone, laptop, lost].filter(one => inside.keep.some(it => it.id === one.id && it.key === one.key));
    await account_.remove(proofOf(key), desk, key, next, kept);
    Object.assign(state, { key: next, recovery: 'unsaved', devices: kept.map(member) });
    return { removed: inside.device };
  }, [desk, phone, laptop, lost]);
  const wire = middle(desk_.answer);
  const it = phoneWith(wire, { keys: [key], approver: id(desk), alone_since: null }, account_);
  await it.ask('look');

  // Asked without saying who stays: nothing is removed, and the answer is the question.
  const first = await it.ask('remove', { device: lost.id });
  assert.deepEqual([account_.generation, account_.rows.has(lost.id), first.removed], [2, true, undefined]);
  // Every device is shown as the phone itself knows it, with when it first saw it, never as the
  // computer or a list names it. It saw all of them at the same moment as the one that goes, so
  // it cannot tell which that one could have added: it marks them all but itself.
  assert.deepEqual(first.confirm.device, { id: lost.id, key: lost.key, kind: 'phone', name: 'Lost phone', me: false });
  assert.deepEqual([first.confirm.me, first.confirm.by, first.confirm.alone_since], [phone.id, desk.id, null]);
  assert.deepEqual(first.confirm.staying.map(one => [one.name, one.since, typeof one.first_seen]).sort(), [['Desk', true, 'number'], ['Laptop', true, 'number'], ['Phone', false, 'number']]);
  // Which of them was reported lost, the computer knows.
  assert.deepEqual(first.confirm.lost, [laptop.id]);
  // The person unticks the laptop: it goes in the same step, and the next key is sealed for
  // exactly the ones that were confirmed, each with the key that was shown.
  const keep = first.confirm.staying.filter(one => one.name !== 'Laptop').map(one => ({ id: one.id, key: one.key }));
  const view = await it.ask('remove', { device: lost.id, keep });
  assert.deepEqual(asked.findLast(one => one.keep).keep, keep);
  assert.deepEqual([...account_.rows.keys()].sort(), [desk.id, phone.id].sort());
  // The phone follows through the closing list to the new key and asks for the new code with it.
  assert.deepEqual(it.kept().keys.map(one => one.generation), [2, 3]);
  assert.deepEqual([view.removed, view.recovery_code, view.generation, view.phone.state], [lost.id, code, 3, 'ready']);
  assert.equal(reads(wire.passed, code), false);
  assert.deepEqual(it.kept().members.map(one => one.name), ['Desk', 'Phone']);
  assert.deepEqual(asked.map(one => one.op), ['look', 'remove', 'remove', 'recovery_new']);

  // The account holds the new key back: the phone cannot follow, says where the new code is, and
  // keeps the keys it has.
  const again = await accountWith([laptop]);
  const held = computer(async (inside, state) => {
    if (inside.op !== 'remove' || !inside.keep) return inside.op === 'remove' ? { confirm: { device: { ...member(laptop), me: false }, me: desk.id, staying: [desk, phone].map(member), alone_since: null } } : {};
    await again.remove(proofOf(key), desk, key, next, [desk, phone]);
    again.sealed = again.sealed.filter(row => !(row.recipient === phone.id && row.generation === 3));
    state.key = next;
    return { removed: inside.device };
  }, [desk, phone, laptop]);
  const behind = phoneWith(middle(held.answer), undefined, again);
  const told = await behind.ask('remove', { device: laptop.id, keep: [desk, phone].map(id) });
  assert.deepEqual([told.removed, told.recovery_code, told.phone.state], [laptop.id, undefined, 'cannot']);
  assert.match(told.note, /could not get the new one/);
  assert.deepEqual(behind.kept().keys.map(one => one.generation), [2]);
});

test('a phone that was removed forgets its keys and says so', async () => {
  const laptop = await another('Laptop');
  const account_ = await accountWith([laptop]);
  const it = phoneWith(middle(computer().answer), undefined, account_);
  assert.equal((await it.ask('look')).phone.state, 'ready');
  await account_.remove(proofOf(key), desk, key, next, [desk, laptop]);
  const view = await it.ask('look');
  assert.deepEqual([it.kept().keys, view.phone.state, view.asked], [[], 'none', 'far']);
  assert.match(view.note, /taken off the devices that read Jake/);
  // What it knew of the others stays for the next time it is let in.
  assert.equal(Object.keys(it.kept().known).length, 3);
});
