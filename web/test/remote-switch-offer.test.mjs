import assert from 'node:assert/strict';
import test, { mock } from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { RemoteLink, NOT_ANSWERING_MS, LOOK_AGAIN_MS, REMOTE_UNREACHABLE } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));
const { otherHostsOnline } = await import(new URL('../app-ui/data/host-selection.ts', import.meta.url));

const OFFER = { room: 'room_0123456789abcdef', key: 'a'.repeat(64), relay: 'wss://relay.test', protocol_version: 3, owner_id: 'u1' };
const settle = async (n = 80) => { for (let i = 0; i < n; i++) await Promise.resolve(); };
/** Lets the time pass in steps, so the tries to connect run in between as they do for real. */
const pass = async (ms) => { for (let gone = 0; gone < ms; gone += 500) { mock.timers.tick(500); await settle(); } };

class FakeSocket {
  static all = [];
  constructor(url) { this.url = url; this.readyState = 0; this.bufferedAmount = 0; FakeSocket.all.push(this); }
  send() {}
  close() { if (this.readyState === 3) return; this.readyState = 3; this.onclose?.({ reason: '' }); }
  emit(frame) { this.onmessage?.({ data: new TextEncoder().encode(JSON.stringify(frame)).buffer }); }
  async answer() {
    this.readyState = 1; this.onopen?.();
    this.emit({ type: 'challenge', nonce: 'b'.repeat(32) }); await settle();
    this.emit({ type: 'chunk', data: JSON.stringify({ type: 'resumed' }), final: true }); await settle();
  }
}

/**
 * An account with the computers in `computers` (name, and what differs from "online with Remote on
 * and this device accepted"), which the test changes as it goes. No socket answers by itself.
 */
function account(computers, directory = {}) {
  const rows = () => Object.entries(computers).map(([id, c]) => ({
    id, name: c.name, remote_enabled: c.remote ?? true, accepting: c.accepting ?? null,
    last_seen_at: new Date(Date.now() - (c.away ? 3_600_000 : c.seen ?? 0)).toISOString(),
  }));
  const from = (table) => {
    let desktop = '';
    const chain = {
      select: () => chain, abortSignal: () => chain, insert: async () => ({ error: null }),
      eq: (column, value) => { if (column === 'desktop_id') desktop = value; return chain; },
      then: (ok, bad) => Promise.resolve(directory.down ? { data: null, error: new Error('no answer') }
        : table === 'spawnt_desktops' ? { data: rows(), error: null }
        : { data: [{ id: `req-${desktop}`, state: computers[desktop].waiting ? 'pending' : 'approved', revoked: Boolean(computers[desktop].removed), offer: { ...OFFER, desktop_id: desktop } }], error: null }).then(ok, bad),
    };
    return chain;
  };
  const saved = async (_owner, id) => computers[id].unknown ? undefined : { offer: { ...OFFER, desktop_id: id, request_id: `req-${id}` }, proofKey: {} };
  return new RemoteLink({
    supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: 'u1' } } } }) }, from },
    savedDevice: saved,
    enrollmentDevice: saved,
    forgetDevice: async () => undefined,
    rememberDevice: async () => ({}),
    deviceProof: async () => 'proof',
    generateKeyPair: async () => ({ publicHex: 'c'.repeat(64) }),
    createChannel: async () => ({ seal: async (v) => v, open: async (f) => f }),
    openSocket: (url) => {
      if (!url.includes('/reach-')) return new FakeSocket(url);
      // Only asks whether the relay is there.
      directory.probes = (directory.probes ?? 0) + 1;
      const probe = { close() {} };
      void Promise.resolve().then(() => (directory.relayDown ? probe.onclose() : probe.onopen()));
      return probe;
    },
  });
}

/** Runs `body` on a clock of its own, connected to the laptop, with the VM online next to it. */
function outage(name, body, computers = { laptop: { name: 'LAPTOP' }, vm: { name: 'flex-pilot-vcn', seen: 1000 } }) {
  test(name, async () => {
    const kept = new Map();
    globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
    FakeSocket.all = [];
    mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: 1_800_000_000_000 });
    const quiet = [mock.method(console, 'info', () => undefined), mock.method(console, 'warn', () => undefined)];
    try {
      const directory = {};
      const link = account(computers, directory);
      link.reconnect();
      await settle();
      await FakeSocket.all.at(-1).answer();
      assert.equal(link.state, 'ready');
      assert.equal(link.desktopId, 'laptop');
      const asked = [];
      link.onChange(() => { if (link.switchOffer && asked.at(-1) !== link.switchOffer) asked.push(link.switchOffer); });
      const drop = async () => { FakeSocket.all.at(-1).close(); await settle(); };
      const back = async () => { link.reconnect(); await settle(); await FakeSocket.all.at(-1).answer(); assert.equal(link.state, 'ready'); };
      await body({ link, computers, directory, asked, drop, back });
    } finally {
      quiet.forEach((it) => it.mock.restore());
      mock.timers.reset();
      delete globalThis.document;
      delete globalThis.navigator.onLine;
    }
  });
}

test('only a computer that is online with Remote on can take over', () => {
  const host = (id, more = {}) => ({ id, name: id, lastSeenAt: '', online: true, remoteEnabled: true, ...more });
  const hosts = [host('here'), host('vm'), host('asleep', { online: false }), host('off', { remoteEnabled: false }), host('paused', { accepting: false }), host('old', { accepting: null })];
  assert.deepEqual(otherHostsOnline(hosts, 'here').map((h) => h.id), ['vm', 'old']);
});

outage('a silent computer is asked about after the wait, not before, and only once', async ({ link, asked, drop }) => {
  await drop();
  await pass(NOT_ANSWERING_MS - 1000);
  assert.deepEqual(asked, []);
  await pass(1000);
  assert.deepEqual(asked, [{ id: 'vm', name: 'flex-pilot-vcn', approved: true, off: false }]);
  link.keepWaiting();
  assert.equal(link.switchOffer, null);
  await pass(5 * NOT_ANSWERING_MS);
  link.reconnect();
  await pass(2 * NOT_ANSWERING_MS);
  assert.equal(asked.length, 1);
});

outage('a computer that answers again takes the question back, and its next outage asks anew', async ({ link, asked, drop, back }) => {
  await drop();
  await pass(NOT_ANSWERING_MS);
  assert.equal(asked.length, 1);
  await back();
  assert.equal(link.switchOffer, null);
  await pass(2 * NOT_ANSWERING_MS);
  assert.equal(asked.length, 1);
  await drop();
  await pass(NOT_ANSWERING_MS);
  assert.equal(asked.length, 2);
});

outage('an open chat never changes computer by itself: a computer that went away is kept', async ({ link, computers, asked, drop }) => {
  await drop();
  computers.laptop.away = true;
  await pass(4 * NOT_ANSWERING_MS);
  assert.equal(link.desktopId, 'laptop');
  assert.equal(asked.length, 1);
  link.selectHost('vm');
  await settle();
  await FakeSocket.all.at(-1).answer();
  assert.equal(link.desktopId, 'vm');
  assert.equal(link.state, 'ready');
  assert.equal(link.switchOffer, null);
});

outage('nothing is asked while this device has no network, or the account does not answer', async ({ directory, asked, drop }) => {
  Object.defineProperty(globalThis.navigator, 'onLine', { value: false, configurable: true });
  await drop();
  await pass(2 * NOT_ANSWERING_MS);
  assert.deepEqual(asked, []);
  delete globalThis.navigator.onLine;
  directory.down = true;
  await pass(3 * NOT_ANSWERING_MS);
  assert.deepEqual(asked, []);
  directory.down = false;
  await pass(NOT_ANSWERING_MS);
  assert.equal(asked.length, 1);
});

outage('time in the background does not count, and the wait starts again on return', async ({ link, asked, drop }) => {
  await drop();
  await pass(NOT_ANSWERING_MS - 5000);
  globalThis.document = { visibilityState: 'hidden' };
  await pass(2 * NOT_ANSWERING_MS);
  assert.deepEqual(asked, []);
  globalThis.document = { visibilityState: 'visible' };
  link.cameBack(2 * NOT_ANSWERING_MS);
  await pass(NOT_ANSWERING_MS - 1000);
  assert.deepEqual(asked, []);
  await pass(1000);
  assert.equal(asked.length, 1);
});

outage('with no other computer online nothing is asked, until one comes online', async ({ computers, asked, drop }) => {
  computers.vm.away = true;
  await drop();
  await pass(3 * NOT_ANSWERING_MS);
  assert.deepEqual(asked, []);
  computers.vm.away = false;
  // The list of computers is read with every try to connect: 30 s apart at most, after 20 s of trying.
  await pass(50_000 + 2 * LOOK_AGAIN_MS);
  assert.equal(asked.length, 1);
});

outage('a computer that accepted this device goes before one that has not', async ({ asked, drop }) => {
  await drop();
  await pass(NOT_ANSWERING_MS);
  assert.deepEqual(asked, [{ id: 'vm', name: 'flex-pilot-vcn', approved: true, off: false }]);
}, { laptop: { name: 'LAPTOP' }, new: { name: 'New PC', seen: 500, unknown: true }, vm: { name: 'flex-pilot-vcn', seen: 1000 } });

for (const [why, more] of [['never asked', { unknown: true }], ['still waiting', { waiting: true }], ['removed', { removed: true }]]) {
  outage(`a computer this device is not accepted on (${why}) is offered as such`, async ({ asked, drop }) => {
    await drop();
    await pass(NOT_ANSWERING_MS);
    assert.deepEqual(asked, [{ id: 'vm', name: 'flex-pilot-vcn', approved: false, off: false }]);
  }, { laptop: { name: 'LAPTOP' }, vm: { name: 'flex-pilot-vcn', seen: 1000, ...more } });
}

for (const [how, more] of [['its own switch', { accepting: false }], ['the account', { remote: false }]]) {
  outage(`a computer whose Remote was turned off (${how}) is said to be off, and kept`, async ({ link, computers, asked, drop }) => {
    await drop();
    Object.assign(computers.laptop, more);
    await pass(NOT_ANSWERING_MS);
    assert.equal(link.desktopId, 'laptop');
    assert.match(link.reason, /^Remote is off on LAPTOP\./);
    assert.deepEqual(asked, [{ id: 'vm', name: 'flex-pilot-vcn', approved: true, off: true }]);
  });
}

outage('while the relay does not answer nothing is offered and Remote is said to be out of reach', async ({ link, directory, asked, drop }) => {
  directory.relayDown = true;
  await drop();
  await pass(3 * NOT_ANSWERING_MS);
  assert.deepEqual(asked, []);
  assert.equal(link.state, 'offline');
  assert.equal(link.reason, REMOTE_UNREACHABLE);
  directory.relayDown = false;
  await pass(NOT_ANSWERING_MS);
  assert.equal(asked.length, 1);
  assert.notEqual(link.reason, REMOTE_UNREACHABLE);
  const { probes } = directory;
  await pass(3 * NOT_ANSWERING_MS);
  assert.equal(directory.probes, probes, 'once asked, the relay is not tried again');
});

outage('waiting to be accepted is not silence', async ({ link, computers, asked }) => {
  computers.vm.waiting = true;
  globalThis.matchMedia = () => ({ matches: true });
  link.selectHost('vm');
  await pass(4 * NOT_ANSWERING_MS);
  assert.equal(link.desktopId, 'vm');
  assert.deepEqual(asked, []);
});
