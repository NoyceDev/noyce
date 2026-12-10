import assert from 'node:assert/strict';
import test, { mock } from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { RemoteLink, WRITE_GATE_MS } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));

const ROOM = 'room_0123456789abcdef';
const KEY = 'a'.repeat(64);
const OFFER = { room: ROOM, key: KEY, relay: 'wss://relay.test', protocol_version: 3, owner_id: 'u1', desktop_id: 'd1', request_id: 'req1' };
const tick = async (n = 20) => { for (let i = 0; i < n; i++) await Promise.resolve(); };

function storage() {
  const m = new Map();
  globalThis.localStorage = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k) };
  return m;
}

class FakeSocket {
  static all = [];
  constructor(url) { this.url = url; this.readyState = 0; this.sent = []; this.bufferedAmount = 0; this.closed = false; FakeSocket.all.push(this); }
  send(bytes) { this.sent.push(JSON.parse(new TextDecoder().decode(bytes))); }
  close() { if (this.closed) return; this.closed = true; this.readyState = 3; this.onclose?.({ reason: '' }); }
  open() { this.readyState = 1; this.onopen?.(); }
  emit(frame) { this.onmessage?.({ data: new TextEncoder().encode(JSON.stringify(frame)).buffer }); }
  async answer(reply) {
    // The fake channel seals nothing: a frame is the chunk itself.
    this.emit({ type: 'chunk', data: JSON.stringify(reply), final: true });
    await tick();
  }
  async handshake() { this.open(); this.emit({ type: 'challenge', nonce: 'b'.repeat(32) }); await tick(); await this.answer({ type: 'resumed' }); }
}

function table(counts, name, rows) {
  const chain = { select: () => chain, eq: () => chain, abortSignal: () => chain, insert: async () => ({ error: null }), then: (ok, bad) => { counts[name] = (counts[name] || 0) + 1; return Promise.resolve({ data: rows(), error: null }).then(ok, bad); } };
  return chain;
}

function build({ session = Promise.resolve({ data: { session: { user: { id: 'u1' } } } }), offer = OFFER, saved = true } = {}) {
  const counts = {};
  const timeline = [];
  const deps = {
    supabase: {
      auth: { getSession: () => { timeline.push('session-asked'); return session; } },
      from: (name) => name === 'spawnt_desktops'
        ? table(counts, name, () => [{ id: 'd1', name: 'Desk', last_seen_at: new Date().toISOString(), remote_enabled: true }])
        : table(counts, name, () => [{ id: 'req1', state: 'approved', revoked: false, offer }]),
    },
    savedDevice: async () => (saved ? { offer: OFFER, proofKey: {} } : undefined),
    enrollmentDevice: async () => ({ offer: { request_id: 'req1', owner_id: 'u1', desktop_id: 'd1' }, proofKey: {} }),
    forgetDevice: async () => undefined,
    rememberDevice: async () => ({}),
    deviceProof: async () => 'proof',
    generateKeyPair: async () => ({ publicHex: 'c'.repeat(64) }),
    createChannel: async () => ({ seal: async (v) => v, open: async (f) => f }),
    openSocket: (url) => { timeline.push('socket-opened'); return new FakeSocket(url); },
  };
  return { link: new RemoteLink(deps), counts, timeline };
}

const setup = () => { FakeSocket.all = []; storage(); mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] }); };
const teardown = () => mock.timers.reset();


const requests = (socket) => socket.sent.filter((r) => r.type && !['resume', 'hello', 'host_capabilities'].includes(r.type));
const OWNER = { data: { session: { user: { id: 'u1' } } } };

async function readyFromCache(options) {
  setup();
  localStorage.setItem('noyce-last-link', JSON.stringify({ owner: 'u1', desktop: 'd1' }));
  const built = build(options);
  built.link.reconnect();
  await tick(40);
  await FakeSocket.all[0].handshake();
  return built;
}

test('writes wait for the directory on a cached link, reads do not', async () => {
  let release;
  const { link } = await readyFromCache({ session: new Promise((r) => { release = r; }) });
  try {
    const socket = FakeSocket.all[0];
    assert.equal(link.state, 'ready');
    void link.request({ type: 'sessions' }, 'sessions').catch(() => undefined);
    void link.request({ type: 'prompt', session_id: 'c', text: 'hi' }, 'prompt_ack').catch(() => undefined);
    await tick(40);
    assert.deepEqual(requests(socket).map((r) => r.type), ['sessions']);
    release(OWNER);
    await tick(80);
    assert.deepEqual(requests(socket).map((r) => r.type), ['sessions', 'prompt']);
  } finally { teardown(); }
});

test('writes go ahead after 10 seconds when the directory never answers', async () => {
  const { link } = await readyFromCache({ session: new Promise(() => undefined) });
  try {
    const socket = FakeSocket.all[0];
    void link.request({ type: 'send_now', session_id: 'c' }, 'send_now_ack').catch(() => undefined);
    await tick(40);
    assert.equal(requests(socket).length, 0);
    mock.timers.tick(WRITE_GATE_MS);
    await tick(40);
    assert.deepEqual(requests(socket).map((r) => r.type), ['send_now']);
  } finally { teardown(); }
});

test('a cached link of another account is dropped and sends no write', async () => {
  const { link } = await readyFromCache({ session: Promise.resolve({ data: { session: { user: { id: 'u2' } } } }) });
  try {
    const stale = FakeSocket.all[0];
    void link.request({ type: 'prompt', session_id: 'c', text: 'secret' }, 'prompt_ack').catch(() => undefined);
    await tick(80);
    assert.equal(stale.closed, true);
    assert.equal(requests(stale).length, 0);
  } finally { teardown(); }
});

test('a refetch after a change notice or a write does not join an older in-flight read', async () => {
  const { link } = await readyFromCache({ session: Promise.resolve(OWNER) });
  try {
    await tick(80);
    const socket = FakeSocket.all[0];
    const chats = () => requests(socket).filter((r) => r.type === 'chat');
    const answerFirst = async () => socket.answer({ type: 'chat', request_id: chats().at(-1).request_id });
    const read = () => void link.request({ type: 'chat', session_id: 'c' }, 'chat').catch(() => undefined);
    read();
    await tick(20);
    read();
    await tick(20);
    assert.equal(chats().length, 1, 'identical reads still share');
    // The notice makes the read in flight old: a refetch waits for one fresh read, shared by the rest.
    await socket.answer({ type: 'changed', topics: ['chat'], deleted: [] });
    read();
    read();
    await tick(20);
    assert.equal(chats().length, 1, 'the fresh read goes out once the old one is done');
    await answerFirst();
    await tick(20);
    assert.equal(chats().length, 2, 'a change notice ends sharing, and the burst costs one read');
    await answerFirst();
    await tick(20);
    // A write does the same.
    read();
    await tick(20);
    void link.request({ type: 'prompt', session_id: 'c', text: 'x' }, 'prompt_ack').catch(() => undefined);
    await tick(20);
    read();
    await tick(20);
    await answerFirst();
    await tick(20);
    assert.equal(chats().length, 4, 'a write ends sharing');
  } finally { teardown(); }
});
