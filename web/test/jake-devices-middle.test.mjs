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
import { account, desk, id, join, key, open, phone, reads, seal, sealKey, sealList } from './jake-standin.mjs';

const require = createRequire(import.meta.url), ts = require('typescript');
const compiled = ts.transpileModule(readFileSync(new URL('../app-ui/data/jake-devices.ts', import.meta.url), 'utf8'),
  { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
const ONLY_HERE = 'This is done at the computer itself, or from a phone or browser that has Jake\'s newest key.';
const refusal = { type: 'error', request_type: 'jake_devices', message: ONLY_HERE };
const NAMES = ['Desk', 'Phone'];

/**
 * The computer, as crates/daemon/src/jake/devices.rs answers a device that Remote let in: it shows
 * the view to anybody, gives out a number for one sealed question, and does the rest only for a
 * question sealed with Jake's newest key. `does` says what a request changes and adds.
 */
function computer(does = () => ({})) {
  const given = new Set();
  const it = { key, recovery: 'saved', names: [...NAMES] };
  const view = asked => ({ type: 'jake_devices', on: true, asked, state: 'ready', me: desk.id, generation: it.key.generation, recovery: it.recovery, note: null,
    devices: [desk, phone].map((one, at) => ({ id: one.id, name: it.names[at], kind: at ? 'phone' : 'computer', me: at === 0 })) });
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
    const with_ = it.key;
    let inside;
    try { inside = JSON.parse(open(with_.secret, place('ask', request, with_), request.sealed)); } catch { return refusal; }
    const more = await does(inside, it);
    return { type: 'jake_devices', sealed: seal(with_.secret, place('reply', request, with_), JSON.stringify(more?.type === 'error' ? more : { ...view('key'), ...more })) };
  };
  return it;
}

/** The account's tables, as the phone reads them itself. The server can write anything there. */
function tables() {
  const all = { noyce_jake_devices: [], noyce_jake_keys: [], noyce_jake_holder: [] };
  const from = table => {
    const filters = [];
    const rows = () => all[table].filter(row => filters.every(([name, value]) => row[name] === value));
    const done = data => Promise.resolve({ data, error: null });
    const query = {
      select: () => query,
      eq: (name, value) => { filters.push([name, value]); return query; },
      insert: row => { all[table].push(row); return done(null); },
      delete: () => { query.gone = true; return query; },
      maybeSingle: () => done(rows()[0] ?? null),
      then: (resolve, reject) => {
        const found = rows();
        if (query.gone) all[table] = all[table].filter(row => !found.includes(row));
        return done(query.gone ? null : found).then(resolve, reject);
      },
    };
    return query;
  };
  return { all, supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: account } } } }) }, from } };
}

/** A phone or browser with what it keeps, connected to `wire`. */
function phoneWith(wire, kept = { keys: [key], approver: id(desk) }) {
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
  const account_ = tables();
  const modules = { '../../lib/supabase': { supabase: account_.supabase }, '../../lib/remote-crypto.mjs': remoteCrypto, '../../lib/jake-device.mjs': device };
  const exports = {};
  // In this realm, so an error of the library is an Error to the code that catches it.
  new Function('require', 'exports', 'indexedDB', 'matchMedia', compiled)(name => modules[name], exports, indexedDB, () => ({ matches: true }));
  const source = { kind: 'account', demo: false, command: async request => {
    const reply = await wire(request);
    if (reply?.type === 'error') throw new Error(reply.message);
    return reply;
  } };
  return { ask: (op, more) => exports.jakeDevices(source, op, more), kept: () => records.get('jake'), tables: account_.all };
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

test('a server that says the phone was paired by hand gives it no key', async () => {
  // It answers as a computer that has a newer key, says this phone needs nothing typed, and hands
  // over a key of its own making, sealed for the phone by a device of its own.
  const pair = await remoteCrypto.generateKeyPair();
  const theirs = { id: 'e'.repeat(32), key: pair.publicHex, local: pair };
  const made = { generation: 3, secret: 'ee'.repeat(32), names: 'ef'.repeat(32) };
  const row = await sealKey(theirs, phone, made);
  const lies = { type: 'jake_devices', on: true, asked: 'hand', state: 'ready', me: theirs.id, generation: 3, recovery: 'saved', note: null, devices: [] };
  const wire = middle(computer().answer, request => {
    if (request.op === 'challenge') return undefined;
    if (request.op === 'sealed') return { type: 'jake_devices', sealed: seal(made.secret, 'noyce-jake-reply-v1', '{}') };
    if (request.op === 'pair') return { ...lies, pairing: { account, approver: id(theirs), generation: 3, keys: [{ generation: 3, sealed: row.sealed }] } };
    return lies;
  });
  const it = phoneWith(wire);
  // It holds the account too: its device is listed there, with the key sealed for the phone.
  it.tables.noyce_jake_devices.push({ user_id: account, id: theirs.id, kind: 'computer', name: 'Desk', public_key: theirs.key });
  it.tables.noyce_jake_keys.push({ user_id: account, ...row }, { user_id: account, ...row, sender: desk.id });
  const before = structuredClone({ keys: it.kept().keys, approver: it.kept().approver });
  const view = await it.ask('look');
  assert.deepEqual({ keys: it.kept().keys, approver: it.kept().approver }, before, 'the phone took a key from the server');
  // It shows that it cannot ask this computer, and asks for nothing that would need the key.
  assert.equal(view.phone.state, 'behind');
  await assert.rejects(it.ask('find', { code: join.code }), { message: device.NOT_THE_COMPUTER });
  assert.equal(reads(wire.passed, join.code), false);
  assert.deepEqual({ keys: it.kept().keys, approver: it.kept().approver }, before);
});

test('what a phone with the key shows is what the computer sealed, not what the server says', async () => {
  // The server gives every device another name, so that the wrong one would be removed.
  const renamed = reply => (Array.isArray(reply?.devices) ? { ...reply, devices: reply.devices.map(one => ({ ...one, name: one.name === 'Desk' ? 'Phone' : 'Desk' })) } : reply);
  const wire = middle(computer().answer, async (request, next) => renamed(await next(request)));
  const it = phoneWith(wire);
  const view = await it.ask('look');
  assert.deepEqual(view.devices.map(one => one.name), NAMES, 'the phone showed the server\'s names');
  assert.equal(view.phone.state, 'ready');
  // A sealed answer with one character changed, one from another question, and none at all.
  for (const spoil of [reply => ({ ...reply, sealed: reply.sealed.replace(/.$/, c => (c === '0' ? '1' : '0')) }), () => JSON.parse(wire.passed.findLast(frame => frame.includes('"sealed"') && !frame.includes('"op"'))), () => ({ type: 'jake_devices' })]) {
    const spoiled = middle(computer().answer, async (request, next) => (request.op === 'sealed' ? spoil(await next(request)) : undefined));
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
  for (const [op, more] of [['find', { code: join.code }], ['approve', { code: join.code }], ['remove', { device: desk.id }], ['recovery_new', {}], ['recovery_saved', {}]]) {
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

test('after a removal the phone follows the new key from a listed device and asks for the new code with it', async () => {
  // Another computer than the one that let the phone in seals the new key for it.
  const pair = await remoteCrypto.generateKeyPair();
  const laptop = { id: 'c'.repeat(32), key: pair.publicHex, local: pair };
  const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
  const code = 'RCVRY-EEEEE-FFFFF-GGGGG-HHHHH';
  let it;
  const desk_ = computer(async (inside, state) => {
    if (inside.op === 'remove') {
      // One step in the account: the last list of the old key, the first of the new one, and the
      // new key for those who stay.
      it.tables.noyce_jake_holder.push({ user_id: account, ...columns('farewell', sealList(key, 7, [desk, phone, laptop])), ...columns('roster', sealList(next, 8, [desk, phone, laptop])) });
      const row = await sealKey(laptop, phone, next);
      it.tables.noyce_jake_keys.push({ user_id: account, ...row, sealed: `\\x${row.sealed}` });
      state.key = next;
      state.recovery = 'unsaved';
      return {};
    }
    return inside.op === 'recovery_new' ? { recovery_code: code } : {};
  });
  const columns = (name, list) => ({ [name]: `\\x${list.sealed}`, [`${name}_version`]: list.version, [`${name}_generation`]: list.generation, [`${name}_format`]: list.format });
  const wire = middle(desk_.answer);
  it = phoneWith(wire);
  const view = await it.ask('remove', { device: 'd'.repeat(32) });
  assert.deepEqual(it.kept().keys.map(one => one.generation), [2, 3]);
  assert.deepEqual([view.recovery_code, view.generation, view.phone.state], [code, 3, 'ready']);
  assert.equal(reads(wire.passed, code), false);
  assert.equal(it.kept().members.length, 3);

  // The account holds the new key back: the phone says where the new code is made, and is behind.
  desk_.key = key;
  const held = phoneWith(middle(desk_.answer));
  const told = await held.ask('remove', { device: 'd'.repeat(32) });
  assert.equal(told.recovery_code, undefined);
  assert.match(told.note, /does not have the new key yet/);
  assert.equal(told.phone.state, 'behind');
  assert.deepEqual(held.kept().keys.map(one => one.generation), [2]);
});
