// A guest's browser against the relay that is deployed, with a computer that speaks the protocol of
// `crates/daemon/src/guest_link.rs`.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { GuestLink, parseInvitation } from '../lib/guest-link.mjs';
import { createChannel, generateKeyPair } from '../lib/remote-crypto.mjs';

const ROOM = 'a'.repeat(32);
const SECRET = 'c'.repeat(64);
let relay;
let base;

before(async () => {
  const probe = createServer();
  const port = await new Promise((resolve) => probe.listen(0, '127.0.0.1', () => resolve(probe.address().port)));
  await new Promise((resolve) => probe.close(resolve));
  relay = spawn(process.execPath, ['--import', new URL('../e2e/ws-from-playwright.mjs', import.meta.url).href, fileURLToPath(new URL('../../workers/remote-relay/fly/server.mjs', import.meta.url))], { env: { ...process.env, PORT: String(port) } });
  base = `ws://127.0.0.1:${port}/relay`;
  for (let i = 0; i < 100; i += 1) {
    if (await fetch(`http://127.0.0.1:${port}/health`).then((r) => r.ok, () => false)) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error('The relay did not start');
});
after(() => relay?.kill());

/** The computer's end: one room, one guest. */
async function computer(room, answer) {
  const keys = await generateKeyPair();
  const ws = new WebSocket(`${base}/${room}?role=desktop&stays=1`);
  ws.binaryType = 'arraybuffer';
  await new Promise((resolve) => { ws.onopen = resolve; });
  const it = { key: keys.publicHex, ws, codes: [], heard: [], unreadable: 0 };
  let channel;
  let turn = Promise.resolve();
  const raw = (value) => ws.send(new TextEncoder().encode(JSON.stringify(value)));
  it.say = (value) => {
    turn = turn.then(async () => {
      const text = JSON.stringify(value);
      // In pieces, as the computer sends what is long.
      const half = Math.ceil(text.length / 2);
      raw(await channel.seal({ type: 'chunk', data: text.slice(0, half), final: false }));
      raw(await channel.seal({ type: 'chunk', data: text.slice(half), final: true }));
    });
    return turn;
  };
  ws.onmessage = ({ data }) => {
    if (data === 'left') { channel = undefined; ws.send('left'); return; }
    turn = turn.then(async () => {
      const frame = JSON.parse(new TextDecoder().decode(data));
      if (frame.type === 'hello') {
        if (channel) return;
        const nonce = crypto.randomUUID().replaceAll('-', '');
        channel = await createChannel(keys, frame.public_key, `${room}:${nonce}`, 'desktop');
        it.codes.push(channel.verifyCode);
        raw({ type: 'challenge', nonce });
        return;
      }
      const message = await channel.open(frame).catch(() => null);
      if (!message) { it.unreadable += 1; return; }
      it.heard.push(message);
      const reply = answer(message);
      if (reply) void it.say({ ...reply, request_id: message.request_id });
    });
  };
  return it;
}

const until = async (check) => {
  for (let i = 0; i < 300; i += 1) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.fail('It did not happen in time');
};

test('an invitation is read from behind the hash and nothing else is', () => {
  const key = 'b'.repeat(64);
  assert.deepEqual(parseInvitation(`#${ROOM}.${key}.${SECRET}`), { room: ROOM, key, secret: SECRET });
  assert.deepEqual(parseInvitation(`#${ROOM}`), { room: ROOM, key: '', secret: '' });
  for (const bad of ['', '#', '#short', `#${ROOM}.${key}`, `#${ROOM}.${key}.${SECRET}.more`, `#${ROOM.toUpperCase()}`, `#${ROOM}.${key}.<script>`]) assert.equal(parseInvitation(bad), null, bad);
});

test('a guest asks to come in, sees the same code, reads, and comes back without the secret', async () => {
  const room = '1'.repeat(32);
  const far = await computer(room, (m) => {
    if (m.type === 'guest_join') return { type: 'guest_state', state: 'asking', name: m.name };
    if (m.type === 'guest_back') return { type: 'guest_state', state: 'in', level: 'view' };
    if (m.type === 'guest_chats') return { type: 'guest_chats', chats: [{ id: 'c', title: 'Tests' }] };
    if (m.type === 'guest_chat') return { type: 'error', message: 'This is not shared with you.' };
    return null;
  });
  const states = [];
  let news = 0;
  const link = new GuestLink({ relay: base, room, key: far.key, secret: SECRET, name: 'Mia', keys: await generateKeyPair(), onState: (s) => states.push(s), onNews: () => { news += 1; } });
  await until(() => states.at(-1)?.state === 'asking');
  assert.equal(states.at(-1).code, far.codes[0]);
  assert.match(far.codes[0], /^\d{6}$/);
  assert.deepEqual([far.heard[0].secret, far.heard[0].name], [SECRET, 'Mia']);
  await assert.rejects(link.ask('guest_chats'), /Not connected/);
  await far.say({ type: 'guest_state', state: 'in', level: 'view' });
  await until(() => states.at(-1)?.state === 'in');
  const [chats, no] = await Promise.allSettled([link.ask('guest_chats'), link.ask('guest_chat', { chat: 'x' })]);
  assert.equal(chats.value.chats[0].title, 'Tests');
  assert.equal(no.reason.message, 'This is not shared with you.');
  await far.say({ type: 'guest_changed' });
  await until(() => news === 1);

  // The connection breaks: it says so, comes back by itself and does not use the link again.
  link.ws.close();
  await until(() => states.at(-1)?.state === 'offline');
  await until(() => states.at(-1)?.state === 'in');
  assert.equal(far.heard.at(-1).type, 'guest_back');
  link.close();
  far.ws.close();
});

test('who is refused or loses access is told and does not try again', async () => {
  for (const [n, state] of [['2', 'refused'], ['3', 'ended']]) {
    const room = n.repeat(32);
    const far = await computer(room, () => ({ type: 'guest_state', state }));
    const states = [];
    const link = new GuestLink({ relay: base, room, key: far.key, secret: SECRET, name: 'Mia', keys: await generateKeyPair(), onState: (s) => states.push(s) });
    await until(() => states.at(-1)?.state === state);
    await new Promise((resolve) => setTimeout(resolve, 1200));
    assert.equal(states.at(-1).state, state);
    assert.equal(far.codes.length, 1);
    link.close();
    far.ws.close();
  }
});

test('a computer with another key than the one in the link gets nothing', async () => {
  const room = '4'.repeat(32);
  const far = await computer(room, () => ({ type: 'guest_state', state: 'in' }));
  const states = [];
  const other = (await generateKeyPair()).publicHex;
  const link = new GuestLink({ relay: base, room, key: other, secret: SECRET, name: 'Mia', keys: await generateKeyPair(), onState: (s) => states.push(s) });
  await until(() => far.unreadable > 0);
  assert.equal(far.heard.length, 0);
  assert.ok(states.every((s) => s.state !== 'in'));
  link.close();
  far.ws.close();
});
