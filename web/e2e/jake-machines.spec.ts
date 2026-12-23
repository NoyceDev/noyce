// Jake on two computers of the same person: he runs on one, the other has the same conversation,
// and he moves over with everything when that one is the better place.
import { DatabaseSync } from 'node:sqlite';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { binaryPath, type Daemon } from './daemon';
import { expect, test } from './fixtures';
import { type Away, startCloud, startComputer } from './machines';

const DESK = 'd'.repeat(32);
const SERVER = 'a'.repeat(32);
// A release binary never talks to an account without HTTPS, so not to this one.
test.skip(/release/.test(binaryPath()), 'needs a debug build');

let cloud: Away;
let desk: Daemon;
let server: Daemon;

const jake = async (at: Daemon, op: string, more: Record<string, unknown> = {}) => {
  const reply = await fetch(`${at.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) });
  return await reply.json();
};
const on = async (at: Daemon) => (await jake(at, 'state')).machines?.on;
const remoteOn = async (at: Daemon) => {
  const reply = await fetch(`${at.base}/api/v1/remote/toggle`, { method: 'POST', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ enabled: true }) });
  expect(reply.ok, await reply.text()).toBe(true);
};

test.beforeAll(async () => {
  cloud = await startCloud();
  [desk, server] = await Promise.all([startComputer(cloud, DESK, 'Desk'), startComputer(cloud, SERVER, 'Server')]);
  await Promise.all([desk, server].map(remoteOn));
});
test.afterAll(async () => { await Promise.all([desk?.stop(), server?.stop()]); cloud?.stop(); });

test('he moves to the better computer with everything he has', async () => {
  test.setTimeout(180_000);
  await jake(desk, 'settings', { settings: { enabled: true, sources: [] } });
  await jake(desk, 'memory', { about: 'me', text: '# Me\n\n- Likes short answers\n' });
  const db = new DatabaseSync(path.join(desk.home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  const now = new Date().toISOString();
  db.prepare("INSERT INTO jake_message(id, text, created_at, session_id) VALUES ('m1', 'put milk on the list', ?, '')").run(now);
  db.prepare("INSERT INTO jake_list_item(list, text, created_at) VALUES ('today', 'Milk', ?)").run(now);
  db.close();
  await jake(server, 'memory', { about: 'me', text: 'What the server knew' });

  // Added on one, let in on the other.
  await expect.poll(async () => (await jake(desk, 'computers')).computers?.find((it: { id: string }) => it.id === SERVER)?.remote, { timeout: 60_000 }).toBe(true);
  expect(await jake(desk, 'add_computer', { computer: 'Server' })).not.toHaveProperty('message');
  await expect.poll(async () => (await jake(server, 'state')).machines.asks?.name, { timeout: 60_000 }).toBe('Desk');
  expect((await jake(server, 'state')).lists).toEqual([]);
  await jake(server, 'allow_computer', { on: true });
  await expect.poll(async () => (await jake(server, 'state')).lists?.[0]?.text, { timeout: 60_000 }).toBe('Milk');
  expect(await on(desk)).toBe(DESK);
  expect(await on(server)).toBe(DESK);
  const memory = path.join(server.home, 'memory', 'me.md');
  await expect.poll(() => existsSync(memory) && readFileSync(memory, 'utf8')).toContain('short answers');

  // What is done on the other one is done where he is.
  await jake(server, 'tick', { id: 1, done: true });
  expect((await jake(desk, 'state')).lists[0].done_at).not.toBeNull();

  // The server becomes the better place: he goes there, and the desk passes on.
  await jake(desk, 'first_computer', { computer: SERVER });
  await expect.poll(() => on(desk), { timeout: 60_000 }).toBe(SERVER);
  await expect.poll(() => on(server)).toBe(SERVER);
  const thread = await jake(desk, 'thread');
  expect(thread.messages.map((it: { text: string }) => it.text)).toEqual(['put milk on the list']);
  await jake(desk, 'memory', { about: 'me', text: '# Me\n\n- Said at the desk\n' });
  expect(readFileSync(memory, 'utf8')).toContain('Said at the desk');

  // Taken off the list, the desk has no Jake any more, and the server is alone again.
  await jake(server, 'remove_computer', { computer: DESK });
  await expect.poll(async () => (await jake(server, 'state')).machines.on, { timeout: 30_000 }).toBeUndefined();
  await expect.poll(async () => (await jake(desk, 'state')).settings.enabled, { timeout: 30_000 }).toBe(false);
  expect((await jake(server, 'state')).settings.enabled).toBe(true);
});
