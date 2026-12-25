import assert from 'node:assert/strict';
import test, { mock } from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { RemoteLink, FIRST_RETRY_MS, FIRST_HANDSHAKE_MS, QUIET_MS, STILL_THERE_MS, HELLO_MS } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));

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

test('replacing a ready socket rejects pending work immediately and publishes connecting', async () => {
  setup();
  try {
    const { link } = build();
    link.reconnect();
    await tick(60);
    await FakeSocket.all[0].handshake();
    const pending = link.request({ type: 'upload_attachment', filename: 'one.txt', data_base64: 'YQ==' }, 'attachment_ack');
    const rejected = assert.rejects(pending, /Connection lost/);
    await tick();
    link.reconnect();
    assert.equal(link.state, 'connecting');
    await rejected;
    await tick(60);
  } finally { teardown(); }
});

test('overlapping connect attempts share one directory lookup', async () => {
  setup();
  try {
    const { link, counts } = build();
    // start, visibility, pageshow and auth events all rebuild the link within the same moment.
    for (let i = 0; i < 8; i++) link.reconnect();
    await tick(60);
    assert.equal(counts.spawnt_desktops, 1);
    assert.equal(counts.spawnt_device_requests, 1);
  } finally { teardown(); }
});

test('a saved link opens the relay socket before the account session answers', async () => {
  setup();
  try {
    localStorage.setItem('noyce-last-link', JSON.stringify({ owner: 'u1', desktop: 'd1' }));
    let release;
    const { link, timeline } = build({ session: new Promise((r) => { release = r; }) });
    link.reconnect();
    await tick(40);
    assert.deepEqual(timeline, ['session-asked', 'socket-opened']);
    assert.equal(FakeSocket.all.length, 1);
    await FakeSocket.all[0].handshake();
    assert.equal(link.state, 'ready');
    release({ data: { session: { user: { id: 'u1' } } } });
    await tick(60);
    // The directory agrees with the saved offer: the same socket stays.
    assert.equal(FakeSocket.all.length, 1);
    assert.equal(FakeSocket.all[0].closed, false);
    assert.equal(link.state, 'ready');
  } finally { teardown(); }
});

test('the last link is known also when the saved chats wrote it down', async () => {
  setup();
  try {
    localStorage.setItem('noyce-last-link', JSON.stringify({ owner: 'u1', desktopId: 'd1' }));
    const { link, timeline } = build({ session: new Promise(() => undefined) });
    link.reconnect();
    await tick(40);
    assert.deepEqual(timeline, ['session-asked', 'socket-opened']);
  } finally { teardown(); }
});

test('choosing another computer never opens the relay to the last one', async () => {
  setup();
  try {
    localStorage.setItem('noyce-last-link', JSON.stringify({ owner: 'u1', desktop: 'd1' }));
    const { link } = build({ session: new Promise(() => undefined) });
    const asked = [];
    link.deps.savedDevice = async (_, desktop) => { asked.push(desktop); return undefined; };
    link.selectHost('d2');
    await tick(40);
    assert.deepEqual(asked, ['d2']);
    assert.equal(FakeSocket.all.length, 0);
  } finally { teardown(); }
});

test('a computer added since the list was read is found, an unknown one is not', async () => {
  setup();
  try {
    const { link, counts } = build();
    assert.equal(await link.hasHost('d1'), true);
    assert.equal(await link.hasHost('d1'), true);
    assert.equal(counts.spawnt_desktops, 1);
    assert.equal(await link.hasHost('nobody'), false);
    assert.equal(link.desktopId, '');
  } finally { teardown(); }
});

test('a saved offer the directory rejects is dropped and replaced by the fresh one', async () => {
  setup();
  try {
    localStorage.setItem('noyce-last-link', JSON.stringify({ owner: 'u1', desktop: 'd1' }));
    const fresh = { ...OFFER, room: 'room_fedcba9876543210' };
    const { link } = build({ offer: fresh });
    link.reconnect();
    await tick(80);
    const [stale, next] = FakeSocket.all;
    assert.equal(stale.closed, true);
    assert.ok(next && next.url.includes('room_fedcba9876543210'));
    assert.notEqual(link.state, 'offline');
  } finally { teardown(); }
});

test('the first handshake timeout is not offline and retries after 2 seconds', async () => {
  setup();
  try {
    const { link } = build({ saved: true });
    link.reconnect();
    await tick(60);
    const first = FakeSocket.all[0];
    first.open();
    mock.timers.tick(FIRST_HANDSHAKE_MS);
    await tick();
    assert.equal(first.closed, true);
    assert.notEqual(link.state, 'offline');
    assert.equal(link.reason, '');
    assert.equal(FakeSocket.all.length, 1);
    mock.timers.tick(FIRST_RETRY_MS - 1);
    await tick(60);
    assert.equal(FakeSocket.all.length, 1);
    mock.timers.tick(1);
    await tick(80);
    assert.equal(FakeSocket.all.length, 2);
  } finally { teardown(); }
});

test('a setup failure is retried after 2 seconds, not 15', async () => {
  setup();
  try {
    const bad = new RemoteLink({
      supabase: { auth: { getSession: async () => { throw new Error('refresh failed'); } }, from: () => { throw new Error('no'); } },
      savedDevice: async () => undefined,
    });
    let asked = 0;
    const real = bad.deps.supabase.auth.getSession;
    bad.deps.supabase.auth.getSession = async () => { asked += 1; return real(); };
    bad.reconnect();
    await tick(40);
    assert.equal(asked, 1);
    mock.timers.tick(FIRST_RETRY_MS);
    await tick(40);
    assert.equal(asked, 2);
  } finally { teardown(); }
});

test('identical reads in flight share one frame; a read is asked again when the link drops mid-request', async () => {
  setup();
  try {
    const { link } = build();
    link.reconnect();
    await tick(60);
    const socket = FakeSocket.all[0];
    await socket.handshake();
    await tick(10);
    const before = socket.sent.length;
    const a = link.request({ type: 'sessions', page: 1 }, 'sessions');
    const b = link.request({ type: 'sessions', page: 1 }, 'sessions');
    assert.equal(a, b);
    await tick(20);
    assert.equal(socket.sent.length - before, 1);
    // The link drops before the answer: the read is asked again once it is back.
    socket.close();
    await tick(40);
    mock.timers.tick(FIRST_RETRY_MS);
    await tick(80);
    const next = FakeSocket.all.at(-1);
    await next.handshake();
    await tick(40);
    const again = next.sent.filter((it) => it.type === 'sessions');
    assert.equal(again.length, 1);
    await next.answer({ type: 'sessions', sessions: [], request_id: again[0].request_id });
    assert.equal((await a).type, 'sessions');
  } finally { teardown(); }
});

test('a notice storm asks for each chat tail once while one is in flight, and a bulk burst does not delay the chat', async () => {
  setup();
  try {
    const { link } = build();
    link.reconnect();
    await tick(60);
    const socket = FakeSocket.all[0];
    await socket.handshake();
    await tick(10);
    const before = socket.sent.length;
    const heard = [];
    link.onDataChanged((c) => heard.push(c));
    for (let i = 0; i < 100; i++) {
      await socket.answer({ type: 'changed', topics: ['messages'], deleted: [], chats: ['c1'] });
      void link.request({ type: 'chat', session_id: 'c1', before: null, limit: 12 }, 'chat').catch(() => undefined);
    }
    for (let i = 0; i < 10; i++) void link.request({ type: 'insights', range: i }, 'insights').catch(() => undefined);
    const chat = link.request({ type: 'chat', session_id: 'c2', before: null, limit: 12 }, 'chat').catch(() => undefined);
    await tick(80);
    assert.equal(heard.length, 100);
    assert.deepEqual(heard[0].chats, ['c1']);
    // One chat tail for c1, one for c2, and at most four bulk reads outstanding at once.
    const frames = socket.sent.length - before;
    assert.ok(frames >= 2 && frames <= 6, `sent ${frames} frames`);
    void chat;
  } finally { teardown(); }
});

test('removing a stale desktop deletes its account row and drops it from the list', async () => {
  setup();
  try {
    const calls = [];
    const chain = { delete: () => { calls.push(['delete']); return chain; }, eq: (k, v) => { calls.push([k, v]); return chain; }, then: (ok, bad) => Promise.resolve({ error: null }).then(ok, bad) };
    const forgotten = [];
    const link = new RemoteLink({
      supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: 'u1' } } } }) }, from: (name) => { calls.push(['from', name]); return chain; } },
      forgetDevice: async (owner, desktop) => { forgotten.push([owner, desktop]); },
    });
    link.hosts = [
      { id: 'd1', name: 'LAPTOP', lastSeenAt: '', online: true, remoteEnabled: true, accepting: true },
      { id: 'd2', name: 'Desktop d3e7', lastSeenAt: '', online: false, remoteEnabled: false, accepting: null },
    ];
    link.desktopId = 'd1';
    let notified = 0;
    link.onChange(() => { notified++; });
    await link.forgetHost('d2');
    assert.deepEqual(calls, [['from', 'spawnt_desktops'], ['delete'], ['user_id', 'u1'], ['id', 'd2']]);
    assert.deepEqual(forgotten, [['u1', 'd2']]);
    assert.deepEqual(link.hosts.map((h) => h.id), ['d1']);
    assert.equal(link.desktopId, 'd1');
    assert.ok(notified > 0);
  } finally { teardown(); }
});

test('a desktop the account refuses to remove stays listed and says why', async () => {
  setup();
  try {
    const chain = { delete: () => chain, eq: () => chain, then: (ok, bad) => Promise.resolve({ error: { message: 'denied' } }).then(ok, bad) };
    const link = new RemoteLink({
      supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: 'u1' } } } }) }, from: () => chain },
      forgetDevice: async () => undefined,
    });
    link.hosts = [{ id: 'd2', name: 'Desktop d3e7', lastSeenAt: '', online: false, remoteEnabled: false, accepting: null }];
    await assert.rejects(link.forgetHost('d2'), /refused/);
    assert.equal(link.hosts.length, 1);
  } finally { teardown(); }
});

/** Every state the link says from here on, without repeats. */
function said(link) {
  const states = [];
  link.onChange(() => { if (states.at(-1) !== link.state) states.push(link.state); });
  return states;
}
async function readyLink() {
  const { link } = build();
  link.reconnect();
  await tick(60);
  await FakeSocket.all[0].handshake();
  await tick(20);
  assert.equal(link.state, 'ready');
  return link;
}

test('a link that drops for a moment comes back without ever saying offline', async () => {
  setup();
  try {
    const link = await readyLink();
    const states = said(link);
    FakeSocket.all.at(-1).close();
    await tick(40);
    mock.timers.tick(FIRST_RETRY_MS);
    await tick(80);
    await FakeSocket.all.at(-1).handshake();
    assert.equal(link.state, 'ready');
    assert.ok(!states.includes('offline'), states.join(' '));
  } finally { teardown(); }
});

test('a computer that stays away is said once, not again with every try', async () => {
  setup();
  try {
    const link = await readyLink();
    const states = said(link);
    for (let i = 0; i < 12; i++) {
      FakeSocket.all.at(-1).close();
      await tick(40);
      mock.timers.tick(QUIET_MS);
      await tick(80);
    }
    assert.deepEqual(states, ['connecting', 'offline']);
    // Asking for it by hand shows that something happens.
    link.reconnect();
    await tick(5);
    assert.equal(link.state, 'connecting');
  } finally { teardown(); }
});

test('coming back to the app keeps a link that still answers and rebuilds one that does not', async () => {
  setup();
  try {
    const link = await readyLink();
    const socket = FakeSocket.all.at(-1);
    const states = said(link);
    link.cameBack(60_000);
    await tick(20);
    await socket.answer({ type: 'changed', topics: ['chats'], deleted: [] });
    mock.timers.tick(STILL_THERE_MS);
    await tick(40);
    assert.equal(socket.closed, false);
    assert.deepEqual(states, []);
    link.cameBack(60_000);
    mock.timers.tick(STILL_THERE_MS);
    await tick(80);
    assert.equal(socket.closed, true);
    assert.ok(!states.includes('offline'));
  } finally { teardown(); }
});

test('the same phone says it is the same one each time it connects, and says hello until it is heard', async () => {
  setup();
  try {
    const link = await readyLink();
    const id = (socket) => new URL(socket.url).searchParams.get('id');
    const first = FakeSocket.all.at(-1);
    assert.match(id(first), /^[a-zA-Z0-9-]{16,}$/);
    link.reconnect();
    await tick(80);
    const second = FakeSocket.all.at(-1);
    assert.notEqual(second, first);
    assert.equal(id(second), id(first));
    second.open();
    mock.timers.tick(HELLO_MS * 2);
    assert.equal(second.sent.filter((it) => it.type === 'hello').length, 3);
    build().link.reconnect();
    await tick(80);
    assert.notEqual(id(FakeSocket.all.at(-1)), id(first));
  } finally { teardown(); }
});

test('what the person does while the link comes back is done once it is, and a message is never lost on the way', async () => {
  setup();
  try {
    const link = await readyLink();
    const old = FakeSocket.all.at(-1);
    const prompt = link.request({ type: 'prompt', session_id: 'c1', text: 'hi', id: 'ui-1' }, 'prompt_ack');
    const once = link.request({ type: 'git_commit', session_id: 'c1' }, 'git_commit');
    const refused = assert.rejects(once, /Connection lost/);
    await tick(20);
    link.reconnect();
    // Only what the desktop recognises a second time is sent a second time.
    await refused;
    const typed = link.request({ type: 'interrupt', session_id: 'c1' }, 'interrupt_ack');
    await tick(80);
    const socket = FakeSocket.all.at(-1);
    assert.notEqual(socket, old);
    await socket.handshake();
    await tick(60);
    const sent = socket.sent.filter((it) => it.session_id);
    assert.deepEqual(sent.map((it) => it.type).sort(), ['interrupt', 'prompt']);
    assert.equal(sent.find((it) => it.type === 'prompt').id, 'ui-1');
    for (const it of sent) await socket.answer({ type: `${it.type}_ack`, session_id: 'c1', request_id: it.request_id });
    assert.equal((await prompt).type, 'prompt_ack');
    assert.equal((await typed).type, 'interrupt_ack');
  } finally { teardown(); }
});

test('nothing waits for a computer that is away, nor for longer than a link may take', async () => {
  setup();
  try {
    const link = await readyLink();
    FakeSocket.all.at(-1).close();
    await tick(40);
    const waits = assert.rejects(link.request({ type: 'interrupt', session_id: 'c1' }, 'interrupt_ack'), /not connected/);
    for (let i = 0; i < 4; i++) { mock.timers.tick(QUIET_MS); await tick(80); FakeSocket.all.at(-1).close(); await tick(40); }
    await waits;
    assert.equal(link.state, 'offline');
    await assert.rejects(link.request({ type: 'interrupt', session_id: 'c1' }, 'interrupt_ack'), /not connected/);
  } finally { teardown(); }
});
