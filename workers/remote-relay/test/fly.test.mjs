import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import test from 'node:test';

const PORT = 18000 + Math.floor(Math.random() * 1000);
const ROOM = 'room_abcdefghijklmnop';

function open(role) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${PORT}/relay/${ROOM}?role=${role}`);
    ws.closed = new Promise((r) => ws.addEventListener('close', () => r(true)));
    ws.addEventListener('open', () => resolve(ws));
    ws.addEventListener('error', () => reject(new Error(`${role} refused`)));
  });
}

test('a phone that comes back replaces its dead socket and the desktop stays paired', async (t) => {
  const server = spawn(process.execPath, ['fly/server.mjs'], { cwd: new URL('..', import.meta.url), env: { ...process.env, PORT: String(PORT) }, stdio: 'pipe' });
  t.after(() => server.kill());
  await new Promise((resolve) => server.stdout.on('data', (d) => String(d).includes('listening') && resolve()));

  const desktop = await open('desktop');
  const first = await open('phone');
  const second = await open('phone');
  await first.closed;
  assert.equal(desktop.readyState, WebSocket.OPEN);

  const got = new Promise((resolve) => desktop.addEventListener('message', (e) => resolve(e.data)));
  second.send('hello');
  assert.equal(await got, 'hello');
  desktop.close();
  second.close();
});
