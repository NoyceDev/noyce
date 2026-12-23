import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import test from 'node:test';

const { WebSocket: Peer } = createRequire(new URL('../fly/package.json', import.meta.url))('ws');
const PORT = 18000 + Math.floor(Math.random() * 1000);
const ROOM = 'room_abcdefghijklmnop';

function open(role, options = {}, more = '') {
  return new Promise((resolve, reject) => {
    const ws = new Peer(`ws://127.0.0.1:${PORT}/relay/${ROOM}?role=${role}${more}`, options);
    ws.got = [];
    ws.on('message', (data, binary) => ws.got.push(binary ? String(data) : { text: String(data) }));
    ws.closed = new Promise((r) => ws.on('close', () => r(true)));
    ws.on('open', () => resolve(ws));
    ws.on('error', (e) => reject(new Error(`${role} refused: ${e.message}`)));
    ws.on('unexpected-response', (_req, res) => reject(new Error(`${role} refused: ${res.statusCode}`)));
  });
}

async function relay(t, env = {}) {
  const server = spawn(process.execPath, ['fly/server.mjs'], { cwd: new URL('..', import.meta.url), env: { ...process.env, PORT: String(PORT), ...env }, stdio: 'pipe' });
  t.after(() => server.kill());
  await new Promise((resolve) => server.stdout.on('data', (d) => String(d).includes('listening') && resolve()));
}

test('a phone that stopped answering is replaced, and the desktop is asked to rejoin with a fresh session', async (t) => {
  await relay(t);
  const desktop = await open('desktop');
  const reason = new Promise((resolve) => desktop.on('close', (_code, why) => resolve(String(why))));
  const dead = await open('phone', { autoPong: false });
  const second = await open('phone');
  await dead.closed;
  assert.equal(await reason, 'Peer disconnected');
  assert.equal(second.readyState, Peer.OPEN, 'the returning phone stays connected');
  const again = await open('desktop');
  const got = new Promise((resolve) => again.once('message', (data) => resolve(String(data))));
  second.send('hello');
  assert.equal(await got, 'hello');
  again.close();
  second.close();
});

const soon = async (check) => {
  for (let i = 0; i < 200; i++) { if (check()) return; await new Promise((resolve) => setTimeout(resolve, 10)); }
  assert.fail(`never: ${check}`);
};

test('a phone that comes back takes its own place at once, and a desktop that can start over stays', async (t) => {
  await relay(t);
  const desktop = await open('desktop', {}, '&stays=1');
  const locked = await open('phone', { autoPong: false }, '&id=phone-one-1234567');
  locked.send(Buffer.from('old hello'));
  await soon(() => desktop.got.length === 1);
  const since = Date.now();
  const back = await open('phone', {}, '&id=phone-one-1234567');
  assert.ok(Date.now() - since < 1000, `took ${Date.now() - since} ms`);
  await locked.closed;
  back.send(Buffer.from('new hello'));
  // Still sealed for the session that ended: the phone that is here now could not read it.
  desktop.send(Buffer.from('for the old session'));
  await soon(() => desktop.got.length === 3);
  assert.deepEqual(desktop.got, ['old hello', { text: 'left' }, 'new hello']);
  desktop.send('left');
  desktop.send(Buffer.from('challenge'));
  await soon(() => back.got.length > 0);
  assert.deepEqual(back.got, ['challenge']);
  assert.equal(desktop.readyState, Peer.OPEN);
  desktop.close();
  await back.closed;
});

test('a desktop that can start over waits for the next phone when one leaves', async (t) => {
  await relay(t);
  const desktop = await open('desktop', {}, '&stays=1');
  const first = await open('phone', {}, '&id=phone-one-1234567');
  first.close();
  await soon(() => desktop.got.length === 1);
  desktop.send('left');
  // Another phone, one that says nothing about itself.
  const second = await open('phone');
  desktop.send(Buffer.from('challenge'));
  await soon(() => second.got.length > 0);
  await assert.rejects(open('phone', {}, '&id=phone-two-1234567'), /409/);
  assert.equal(desktop.readyState, Peer.OPEN);
  desktop.close();
});

test('a desktop from before that is closed as ever, but without waiting for the old phone', async (t) => {
  await relay(t);
  const desktop = await open('desktop');
  await open('phone', { autoPong: false }, '&id=phone-one-1234567');
  const since = Date.now();
  const back = await open('phone', {}, '&id=phone-one-1234567');
  assert.ok(Date.now() - since < 1000, `took ${Date.now() - since} ms`);
  await desktop.closed;
  assert.equal(back.readyState, Peer.OPEN);
  assert.deepEqual(desktop.got, []);
  back.close();
});

test('two live devices never evict each other', async (t) => {
  await relay(t);
  const desktop = await open('desktop');
  const first = await open('phone');
  await assert.rejects(open('phone'), /409/);
  assert.equal(first.readyState, Peer.OPEN);
  const got = new Promise((resolve) => desktop.once('message', (data) => resolve(String(data))));
  first.send('still here');
  assert.equal(await got, 'still here');
  desktop.close();
  first.close();
});

test('a desktop is never sent ping frames, because installed desktops drop the link on one', async (t) => {
  await relay(t, { HEARTBEAT_MS: '150' });
  const desktop = await open('desktop');
  let pings = 0;
  desktop.on('ping', () => { pings++; desktop.close(); });
  const phone = await open('phone');
  await new Promise((resolve) => setTimeout(resolve, 800));
  assert.equal(pings, 0);
  assert.equal(desktop.readyState, Peer.OPEN);
  assert.equal(phone.readyState, Peer.OPEN);
  desktop.close();
  phone.close();
});

test('a second desktop is refused while the first is connected', async (t) => {
  await relay(t);
  const first = await open('desktop');
  await assert.rejects(open('desktop'), /409/);
  assert.equal(first.readyState, Peer.OPEN);
  first.close();
});

test('bot leases: one computer holds it, another is refused and told who', async (t) => {
  await relay(t);
  const key = 'b'.repeat(64);
  const post = (body) => fetch(`http://127.0.0.1:${PORT}/lease/${key}`, { method: 'POST', body: JSON.stringify(body) });
  assert.equal((await post({ action: 'renew', holder: 'machine-aaaa', label: 'sealed' })).status, 200);
  const refused = await post({ action: 'renew', holder: 'machine-bbbb', label: 'other' });
  assert.equal(refused.status, 409);
  assert.equal((await refused.json()).label, 'sealed');
  assert.equal((await fetch(`http://127.0.0.1:${PORT}/lease/short`, { method: 'POST' })).status, 404);
});

test('a receiver that stops reading is dropped once its queue passes the budget, and the sender is told', { timeout: 30000 }, async (t) => {
  await relay(t, { MAX_PEER_BUFFER_BYTES: String(256 * 1024) });
  const desktop = await open('desktop');
  const phone = await open('phone');
  // The phone stops reading from its connection, like a throttled or frozen device.
  phone._socket.pause();
  const told = new Promise((resolve) => desktop.on('close', (code, why) => resolve({ code, why: String(why) })));
  const frame = Buffer.alloc(60 * 1024, 7);
  let sent = 0;
  // Enough to fill the operating system's socket buffers and then the relay's own budget.
  while (desktop.readyState === Peer.OPEN && sent < 4000) {
    desktop.send(frame);
    sent++;
    if (sent % 50 === 0) await new Promise((resolve) => setTimeout(resolve, 10));
  }
  const { code, why } = await told;
  assert.equal(code, 1013);
  assert.equal(why, 'Peer too slow');
  assert.ok(sent < 4000, `the relay stopped the room after ${sent} frames`);
  phone._socket.resume();
  await phone.closed;
  // The room is free again: both devices can reconnect.
  const again = await open('desktop');
  const back = await open('phone');
  const got = new Promise((resolve) => again.once('message', (data) => resolve(String(data))));
  back.send('resent');
  assert.equal(await got, 'resent');
  again.close();
  back.close();
});
