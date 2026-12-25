// "Remove this device everywhere" from a phone or browser: what it asks of the account, what it
// keeps when the account does not answer, the yes it gives with Jake's key, and which computer
// it goes to afterwards. The account's own side is tested on the real SQL
// (supabase/tests/lost_device.test.mjs), a computer's in crates/daemon.
import test, { mock } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire, register } from 'node:module';
import * as lib from '../lib/lost-device.mjs';
import { deviceId } from '../lib/jake-device.mjs';
import { createChannel, generateKeyPair, x25519 } from '../lib/remote-crypto.mjs';

const require = createRequire(import.meta.url), ts = require('typescript');
const example = JSON.parse(readFileSync(new URL('../../fixtures/jake/vouch-v1.json', import.meta.url), 'utf8'));
const compiled = ts.transpileModule(readFileSync(new URL('../app-ui/data/lost-device.ts', import.meta.url), 'utf8'),
  { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
const owner = example.account;
const LAPTOP = 'a'.repeat(32), TOWER = 'b'.repeat(32), PHONE = 'c'.repeat(32), STRANGER = 'd'.repeat(32);
const key = generation => ({ generation, secret: '05'.repeat(32), names: '08'.repeat(32) });
/** One of Jake's devices: its own key pair, and how his list names it. */
const jakes = async (name, kind) => { const pair = await generateKeyPair(); return { id: await deviceId(pair.publicHex), key: pair.publicHex, kind, name, pair }; };
const [desk, attic, mine] = await Promise.all([jakes('Desk', 'computer'), jakes('Attic', 'computer'), jakes('Phone', 'phone')]);
/** Whether the computer `at` reads in `yes` that `by` said it, as Device::marked in crates/core/src/jake/vault.rs. */
const saidTo = async (at, by, yes, step, computer, request, publicKey) => {
  const said = `${owner}|${by.id}|${at.id}|noyce-remote-vouch-v1|${owner}|${step}|${computer}|${request}|${publicKey}`;
  const place = Buffer.from(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(said))).toString('hex');
  const channel = await createChannel(at.pair, by.key, `noyce-jake-mark-v1|${place}`, 'phone');
  return channel.open({ sequence_num: 1, nonce: '000000000000000000000001', ciphertext: yes.marks[at.id] ?? '' }).then(it => it === 'yes', () => false);
};

/** The account: its two functions of this step and the tables a phone reads. `down` and `ended` as they can be at any time. */
function accountWith({ step = 0, desktops = [], jake_devices = [], requests = [] } = {}) {
  const it = {
    down: false, ended: false, old: false, calls: [], presses: new Set(),
    marker: { step, at: step ? '2026-12-26T10:00:00Z' : null, press: null, name: step ? 'Laptop' : null, desktops, jake_devices },
    tables: { spawnt_desktops: [{ id: LAPTOP, name: 'Laptop' }, { id: TOWER, name: 'Tower' }], spawnt_device_requests: requests, noyce_jake_devices: [] },
  };
  const answer = async (name, args) => {
    it.calls.push([name, args]);
    if (it.down) return { data: null, error: { message: 'fetch failed' } };
    if (it.old) return { data: null, error: { code: 'PGRST202', message: 'not found' } };
    if (it.ended) return { data: null, error: { code: 'PT401', message: 'signed_out' } };
    if (name === 'noyce_lost_device' && !it.presses.has(args.p_press)) {
      it.presses.add(args.p_press);
      it.marker = { ...it.marker, step: it.marker.step + 1, name: args.p_name, at: '2026-12-26T11:00:00Z', desktops: [args.p_desktop, ...it.marker.desktops].filter(Boolean), jake_devices: [args.p_jake, ...it.marker.jake_devices].filter(Boolean) };
      it.tables.spawnt_desktops = it.tables.spawnt_desktops.filter(row => row.id !== args.p_desktop);
      it.tables.spawnt_device_requests = [];
    }
    return { data: structuredClone(it.marker), error: null };
  };
  const from = table => {
    const filters = [];
    let change = null;
    const run = () => {
      if (it.down) return { data: null, error: { message: 'fetch failed' } };
      const rows = it.tables[table].filter(row => filters.every(([name, value]) => name === 'user_id' || (row[name] ?? null) === value));
      if (change === 'delete') it.tables[table] = it.tables[table].filter(row => !rows.includes(row));
      else if (change) rows.forEach(row => Object.assign(row, change));
      return { data: rows, error: null };
    };
    const query = {
      select: () => query, update: values => { change = values; return query; }, delete: () => { change = 'delete'; return query; },
      eq: (name, value) => { filters.push([name, value]); return query; }, is: (name, value) => { filters.push([name, value]); return query; },
      maybeSingle: async () => { const { data, error } = run(); return { data: data?.[0] ?? null, error }; },
      then: (ok, bad) => Promise.resolve(run()).then(ok, bad),
    };
    return query;
  };
  it.supabase = { auth: { getSession: async () => ({ data: { session: { user: { id: owner } } } }) }, from, rpc: (name, args) => ({ abortSignal: () => answer(name, args) }) };
  return it;
}

/** A phone or browser with Jake's `keys` that is signed in to `account`. `now` is what a look at the account brings it. */
function phoneWith(account, keys = [], members = [desk, attic, mine], now = null) {
  const stored = new Map(), forgot = [], link = { reconnects: 0 };
  const modules = {
    '../../lib/supabase': { supabase: account.supabase }, '../../lib/lost-device.mjs': lib,
    '../../lib/remote-device': { forgetDevice: async (...which) => { forgot.push(which); } },
    '../../lib/notifications': { forgetPushKid: () => { forgot.push('address'); } },
    './jake-devices': {
      keptJake: async who => (who === owner && keys.length ? { id: mine.id, pair: mine.pair, keys, members } : null),
      ownKey: async look => { if (look && now) ({ keys, members } = now); },
    },
  };
  const exports = {};
  const localStorage = { getItem: name => stored.get(name) ?? null, setItem: (name, value) => stored.set(name, value), removeItem: name => stored.delete(name) };
  new Function('require', 'exports', 'localStorage', 'setTimeout', compiled)(name => modules[name], exports, localStorage, () => 0);
  return { ...exports, stored, forgot, link, cloud: account.supabase, source: { kind: 'account', demo: false, desktop: null, connection: { reconnect: () => { link.reconnects += 1; } } } };
}
const sent = (account, name = 'noyce_lost_device') => account.calls.filter(([one]) => one === name).map(([, args]) => args);

test('a phone makes the same yes and the same code as a computer', async () => {
  const asking = { account: owner, step: example.step, computer: example.computer, request: example.request, publicKey: example.public_key };
  const privateKey = Uint8Array.from(Buffer.from(example.from.private, 'hex'));
  const local = { privateKey, publicHex: Buffer.from(x25519(privateKey, Uint8Array.from([9, ...new Array(31).fill(0)]))).toString('hex') };
  assert.equal(await deviceId(local.publicHex), example.from.id);
  const voucher = { local, me: example.from.id, members: [{ ...example.to, kind: 'computer' }, { id: example.from.id, key: local.publicHex, kind: 'computer' }, mine] };
  // For his computers, and neither for itself nor for a phone.
  assert.deepEqual(await lib.vouch(voucher, asking), example.vouch);
  assert.equal(await lib.deviceCode(example.public_key), example.code);
  for (const wrong of [{ account: owner.toUpperCase() }, { step: 0 }, { computer: 'x' }, { request: `${example.request}|` }, { publicKey: 'ab' }]) {
    await assert.rejects(lib.vouch(voucher, { ...asking, ...wrong }), /not a device that asks/);
  }
});

test('the step is one call, and this phone then asks every computer anew without losing Jake', async () => {
  const account = accountWith();
  const phone = phoneWith(account, [key(2)]);
  const view = await phone.removeEverywhere(phone.source, { name: 'Laptop', desktop: LAPTOP, jake: STRANGER });
  assert.equal(view.done, true);
  assert.equal(view.owed, null);
  assert.equal(view.step, 1);
  assert.deepEqual(sent(account).map(({ p_press, ...rest }) => [/^[0-9a-f]{32}$/.test(p_press), rest]), [[true, { p_name: 'Laptop', p_desktop: LAPTOP, p_jake: STRANGER }]]);
  // Each computer by its own name: all at once would take Jake's key along.
  assert.deepEqual(phone.forgot, [[owner, TOWER], [owner, LAPTOP], 'address']);
  assert.equal(phone.link.reconnects, 1);
  const lost = async (who = owner) => [LAPTOP, TOWER].map(await phone.lostComputers(phone.cloud, who));
  assert.deepEqual(await lost(), [true, false]);
  account.down = true;
  assert.deepEqual(await lost(), [true, false], 'remembered while the account does not answer');
  assert.deepEqual(await lost('somebody else'), [false, false]);
});

test('a computer that was reported lost stays lost here, whatever the account says later', async () => {
  const account = accountWith({ step: 1, desktops: [LAPTOP] });
  const phone = phoneWith(account);
  const lost = async () => [LAPTOP, TOWER].map(await phone.lostComputers(phone.cloud, owner));
  assert.deepEqual(await lost(), [true, false]);
  // Whoever has it took the step for others until its own name was gone.
  account.marker = { ...account.marker, step: 40, desktops: ['e'.repeat(32)] };
  assert.deepEqual(await lost(), [true, false]);
  await phone.removeEverywhere(phone.source, { name: 'Phone' });
  assert.deepEqual(await lost(), [true, false], 'also after a step of its own');
  // The account has no room for another name: then it may be any of them.
  account.marker = { ...account.marker, desktops: ['0'.repeat(32)] };
  assert.deepEqual(await lost(), [true, true]);
});

test('a step the account did not answer is kept, said, and sent as the same press until it is done', async () => {
  const account = accountWith();
  const phone = phoneWith(account);
  account.down = true;
  const view = await phone.removeEverywhere(phone.source, { name: 'Laptop', desktop: LAPTOP });
  assert.equal(view.done, false);
  assert.equal(view.owed.name, 'Laptop');
  assert.match(view.owed.message, /keeps its access/);
  assert.deepEqual(phone.forgot, []);
  // Pressed again: the same step, also when the list was gone and the id was not given again.
  await phone.removeEverywhere(phone.source, { name: 'Laptop' });
  assert.equal(await phone.finishLost(phone.cloud, 'somebody else'), false);
  account.down = false;
  assert.equal(await phone.finishLost(phone.cloud, owner), true);
  assert.equal(await phone.finishLost(phone.cloud, owner), false, 'nothing is owed any more');
  assert.equal(new Set(sent(account).map(it => it.p_press)).size, 1);
  assert.ok(sent(account).every(it => it.p_desktop === LAPTOP));
  assert.equal(account.marker.step, 1);
});

test('a phone whose own sign-in was ended, or an account without the step, does not pretend', async () => {
  for (const [state, says] of [['ended', /was signed out itself/], ['old', /does not have this step yet/]]) {
    const account = accountWith();
    const phone = phoneWith(account);
    account[state] = true;
    await assert.rejects(phone.removeEverywhere(phone.source, { name: 'Laptop' }), says);
    assert.equal(phone.stored.has('noyce-lost-device'), false);
    assert.equal((await phone.lostView(phone.source)).set_up, false);
  }
});

test('a phone writes its own yes as itself, and only for its own key', async () => {
  const its = '12'.repeat(32), theirs = '34'.repeat(32);
  const row = () => ({ id: PHONE, desktop_id: TOWER, name: 'Phone cccc', public_key: theirs, state: 'pending', revoked: false, vouch: null });
  const asks = async (marker, keys, publicKey = its) => {
    const account = accountWith({ ...marker, requests: [row()] });
    const phone = phoneWith(account, keys);
    const entry = await phone.lostEntry(phone.cloud, owner, TOWER, PHONE, publicKey);
    return { entry, row: account.tables.spawnt_device_requests[0] };
  };
  // Nothing was ever lost: as before.
  assert.equal((await asks({}, [key(2)])).entry, null);
  // The code is there too: where the computer does not know this phone, the person compares it.
  const code = await lib.deviceCode(its);
  const own = await asks({ step: 3, jake_devices: [STRANGER] }, [key(1)]);
  assert.deepEqual(own.entry, { code, own: true });
  const yes = own.row.vouch;
  assert.deepEqual([yes.by, Object.keys(yes.marks).sort()], [mine.id, [desk.id, attic.id].sort()]);
  for (const at of [desk, attic]) assert.equal(await saidTo(at, mine, yes, 3, TOWER, PHONE, its), true, at.name);
  // The account shows another key for this request: the yes is not for that one, and for nothing else.
  for (const other of [[3, TOWER, PHONE, theirs], [4, TOWER, PHONE, its], [3, LAPTOP, PHONE, its], [3, TOWER, STRANGER, its]]) {
    assert.equal(await saidTo(desk, mine, yes, ...other), false);
  }
  // Not one of Jake's, or reported lost itself: only the person can say yes.
  for (const [marker, keys] of [[{ step: 3 }, []], [{ step: 3, jake_devices: [mine.id] }, [key(2)]]]) {
    const { entry, row: left } = await asks(marker, keys);
    assert.deepEqual(entry, { code, own: false });
    assert.equal(left.vouch, null);
  }
  // Its yes ended and it has no key to ask with: it starts over instead of trusting the account's.
  const again = await asks({ step: 3 }, [key(2)], null);
  assert.deepEqual(again, { entry: 'anew', row: undefined });
});

test('one of Jake\u2019s phones says yes for another device only when the code still fits', async () => {
  const publicKey = '56'.repeat(32), swapped = '78'.repeat(32);
  const request = { id: STRANGER, desktop_id: TOWER, name: 'New laptop', public_key: publicKey, state: 'pending', revoked: false, vouch: null };
  const account = accountWith({ step: 1, requests: [request, { ...request, id: PHONE, vouch: {} }] });
  const phone = phoneWith(account, [key(2)]);
  const [asking, ...none] = (await phone.lostView(phone.source)).asking;
  assert.deepEqual(none, [], 'one that has a yes already is not asked about');
  assert.deepEqual(asking, { computer: TOWER, computer_name: 'Tower', id: STRANGER, name: 'New laptop', code: await lib.deviceCode(publicKey) });
  request.public_key = swapped;
  await assert.rejects(phone.letInFrom(phone.source, asking), /not waiting any more, or it shows another code/);
  assert.equal(request.vouch, null);
  request.public_key = publicKey;
  await phone.letInFrom(phone.source, asking);
  assert.equal(await saidTo(attic, mine, request.vouch, 1, TOWER, STRANGER, publicKey), true);

  const without = phoneWith(account);
  assert.deepEqual((await without.lostView(without.source)).asking, []);
  await assert.rejects(without.letInFrom(without.source, asking), /does not read Jake, or it was reported lost/);
});

test('what is left to do on Jake is said by the devices that know him', async () => {
  const account = accountWith({ step: 1, jake_devices: [STRANGER, 'e'.repeat(32)] });
  const phone = phoneWith(account, [key(2)], [{ id: STRANGER, name: 'Laptop' }, { id: PHONE, name: 'Phone' }]);
  const view = await phone.lostView(phone.source);
  assert.deepEqual(view.jake_left, [{ id: STRANGER, name: 'Laptop' }]);
  assert.equal(view.read_jake, true);
  // One that was never among his has none of the sign-ins the computers share.
  const other = phoneWith(accountWith({ step: 1, desktops: [LAPTOP] }), [key(2)]);
  assert.equal((await other.lostView(other.source)).read_jake, false);
});

test('a phone nobody opened Jake\u2019s devices on since the loss looks for itself', async () => {
  const publicKey = 'ab'.repeat(32);
  const account = accountWith({ step: 1, jake_devices: [STRANGER], requests: [{ desktop_id: TOWER, id: PHONE, public_key: publicKey, name: 'Tablet', state: 'pending', revoked: false, vouch: null }] });
  // It never read the list: it learns that the laptop is still on it.
  const before = phoneWith(account, [key(1)], undefined, { keys: [key(1)], members: [{ id: STRANGER, name: 'Laptop' }] });
  assert.deepEqual((await before.lostView(before.source)).jake_left, [{ id: STRANGER, name: 'Laptop' }]);
  // Another device took it off meanwhile and added a computer: this phone's yes is for that one too.
  const now = { keys: [key(1), key(2)], members: [desk, mine] };
  const phone = phoneWith(account, [key(1)], [], now);
  const view = await phone.lostView(phone.source);
  assert.deepEqual([view.jake_left, view.asking.map(it => it.name)], [[], ['Tablet']]);
  const other = phoneWith(account, [key(1)], [], now);
  assert.equal((await other.lostEntry(other.cloud, owner, TOWER, PHONE, publicKey)).own, true);
  assert.deepEqual(Object.keys(account.tables.spawnt_device_requests[0].vouch.marks), [desk.id]);
});

test('a computer and a device of Jake\u2019s become one line only when nothing else has that name', async () => {
  register('./ts-resolve-hook.mjs', import.meta.url);
  const { lostList, unclear } = await import(new URL('../app-ui/data/lost-list.ts', import.meta.url));
  const jake = (id, name, kind = 'computer') => ({ id, name, kind });
  const one = lostList([{ id: LAPTOP, name: 'Laptop' }, { id: TOWER, name: 'Tower' }], [jake('1', 'Laptop'), jake('2', 'Phone 12ab', 'phone')]);
  assert.deepEqual(one.map(it => [it.name, it.desktop, it.jake]), [['Laptop', LAPTOP, '1'], ['Tower', TOWER, undefined], ['Phone 12ab', undefined, '2']]);
  assert.deepEqual(one.map(it => unclear(one, it).length), [0, 0, 0]);
  // Two of one name: which is which is asked, in either direction, and never guessed.
  const two = lostList([{ id: LAPTOP, name: 'desktop' }, { id: TOWER, name: 'desktop' }], [jake('1', 'desktop')]);
  assert.deepEqual(two.map(it => [it.desktop, it.jake]), [[LAPTOP, undefined], [TOWER, undefined], [undefined, '1']]);
  assert.deepEqual(unclear(two, two[0]).map(it => it.jake), ['1']);
  assert.deepEqual(unclear(two, two[2]).map(it => it.desktop), [LAPTOP, TOWER]);
});

// Which computer the phone goes to, with its own connection code (app-ui/data/remote.ts).
register('./ts-resolve-hook.mjs', import.meta.url);
const { RemoteLink } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));
const { otherHostsOnline } = await import(new URL('../app-ui/data/host-selection.ts', import.meta.url));
const settle = async (n = 200) => { for (let i = 0; i < n; i++) await Promise.resolve(); };

/** Runs `body` with a phone that is signed in to an account with `hosts`; nothing it opens answers. */
function goes(name, { hosts, lost = [], remembered, entry = async () => null, ended = false, saved: savedAs = 'enrollment' }, body) {
  test(name, async () => {
    mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: Date.parse('2026-12-26T10:00:00Z') });
    const quiet = [mock.method(console, 'info', () => {}), mock.method(console, 'warn', () => {})];
    const stored = new Map(remembered ? [['noyce-active-host', remembered]] : []);
    const before = { localStorage: globalThis.localStorage, matchMedia: globalThis.matchMedia };
    globalThis.localStorage = { getItem: at => stored.get(at) ?? null, setItem: (at, value) => stored.set(at, value), removeItem: at => stored.delete(at) };
    globalThis.matchMedia = () => ({ matches: true });
    const seen = { entries: [], signedOut: [], forgot: [], inserted: [], sockets: [] };
    let made = 0;
    let signedIn = true;
    const pairings = new Map();
    const from = table => {
      let asked = '';
      const chain = {
        select: () => chain, abortSignal: () => chain, eq: (column, value) => { if (column === 'id') asked = value; return chain; },
        insert: async row => { seen.inserted.push(row); return { error: null }; },
        then: (ok, bad) => Promise.resolve({ error: null, data: table === 'spawnt_desktops'
          ? hosts.map(id => ({ id, name: id === LAPTOP ? 'Laptop' : 'Tower', remote_enabled: true, accepting: true, last_seen_at: new Date().toISOString() }))
          : seen.inserted.some(row => row.id === asked) || savedAs === 'proof' ? [{ id: asked, state: 'pending', revoked: false, offer: null }] : [] }).then(ok, bad),
      };
      return chain;
    };
    const link = new RemoteLink({
      supabase: {
        auth: { getSession: async () => ({ data: { session: signedIn ? { user: { id: owner } } : null } }), signOut: async how => { signedIn = false; seen.signedOut.push(how); return { error: null }; } }, from,
        rpc: () => ({ abortSignal: async () => (ended ? { data: null, error: { code: 'PT401', message: 'signed_out' } } : { data: { step: lost.length, desktops: lost, jake_devices: [] }, error: null }) }),
      },
      lostEntry: async (...args) => { seen.entries.push(args.slice(2)); return entry(seen.entries.length); },
      savedDevice: async () => undefined,
      enrollmentDevice: async (_owner, id) => {
        if (!pairings.has(id)) {
          made += 1;
          const offer = { request_id: String(made).padStart(32, '0'), desktop_id: id };
          pairings.set(id, savedAs === 'proof' && made === 1 ? { offer, proofKey: {} } : { offer, enrollment: { publicHex: String(made).padStart(64, '0') } });
        }
        return pairings.get(id);
      },
      forgetDevice: async (_owner, id) => { seen.forgot.push(id); pairings.delete(id); },
      openSocket: url => { seen.sockets.push(url); return { close() {}, send() {}, readyState: 0 }; },
    });
    try {
      link.reconnect();
      await settle();
      await body({ link, seen });
    } finally {
      link.keepWaiting();
      quiet.forEach(it => it.mock.restore());
      mock.timers.reset();
      Object.assign(globalThis, before);
    }
  });
}

goes('a phone does not go to the lost computer by itself, also when it was there last', { hosts: [LAPTOP, TOWER], lost: [LAPTOP], remembered: LAPTOP }, async ({ link }) => {
  assert.equal(link.desktopId, TOWER);
  assert.deepEqual(link.hosts.map(it => [it.id, it.lost]), [[LAPTOP, true], [TOWER, false]]);
  assert.deepEqual(otherHostsOnline(link.hosts, TOWER), [], 'and never offers it');
  // The person can: a device that was found again.
  link.selectHost(LAPTOP);
  await settle();
  assert.equal(link.desktopId, LAPTOP);
});
goes('with nothing but the lost computer there is no computer', { hosts: [LAPTOP], lost: [LAPTOP] }, async ({ link, seen }) => {
  assert.equal(link.state, 'no-desktop');
  assert.deepEqual(seen.inserted, []);
});
goes('a phone that waits shows the code to compare', { hosts: [TOWER], entry: async () => ({ code: 'CDXHP-WZ2BM', own: false }) }, async ({ link, seen }) => {
  assert.equal(link.state, 'approving');
  assert.match(link.reason, /Tower lets a device in only after your yes.*Let in next to this code: CDXHP-WZ2BM$/);
  assert.deepEqual(seen.entries, [[TOWER, '1'.padStart(32, '0'), '1'.padStart(64, '0')]]);
});
goes('a phone whose yes ended asks anew with a new key and keeps its waiting messages', { hosts: [TOWER], saved: 'proof', entry: async n => (n === 1 ? 'anew' : { code: 'CDXHP-WZ2BM', own: true }) }, async ({ link, seen }) => {
  assert.deepEqual(seen.entries.map(it => it[2]), [undefined, '2'.padStart(64, '0')]);
  assert.deepEqual(seen.forgot, [TOWER]);
  assert.equal(link.state, 'approving');
  // Its own yes counts within seconds. Where it does not, the person reads what to do.
  assert.equal(link.reason, '');
  for (let at = 0; at < 3; at++) { mock.timers.tick(3000); await settle(); }
  assert.match(link.reason, /Let in next to this code: CDXHP-WZ2BM$/);
});
goes('a sign-in that was ended reads an empty list and signs out here', { hosts: [], ended: true }, async ({ link, seen }) => {
  assert.deepEqual(seen.signedOut, [{ scope: 'local' }]);
  link.reconnect();
  await settle();
  assert.equal(link.state, 'signed-out');
});
goes('an account without a computer stays signed in', { hosts: [] }, async ({ link, seen }) => {
  assert.deepEqual(seen.signedOut, []);
  assert.equal(link.state, 'no-desktop');
});
