// A phone that comes back: how long until it has the desktop again. The real relay, a real desktop
// and the phone's own link code, over a line with the delay of a mobile network.
import { type ChildProcess, spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { connect, createServer, type Server, type Socket } from 'node:net';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { expect, test } from '@playwright/test';
import { type Away, startCloud, startComputer } from './machines';
import type { Daemon } from './daemon';

const OWNER = '10000000-0000-0000-0000-000000000001';
const DESK = 'a'.repeat(32);
/** One way, so a round trip is 120 ms. */
const DELAY = 60;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * The phone's network. A locked phone loses its connection without hearing of it: `freeze` leaves
 * both ends open and silent, `cut` also ends the relay's, as the relay does itself after a while.
 */
async function line(to: number) {
  const open = new Set<{ dead: boolean; relay: Socket }>();
  const server: Server = createServer((phone) => {
    const relay = connect(to, '127.0.0.1');
    const state = { dead: false, relay };
    open.add(state);
    const pass = (from: Socket, into: Socket) => {
      from.on('data', (data) => { if (!state.dead) setTimeout(() => { if (!state.dead) into.write(data); }, DELAY); });
      from.on('close', () => { if (!state.dead) setTimeout(() => into.destroy(), DELAY); });
      from.on('error', () => undefined);
    };
    pass(phone, relay); pass(relay, phone);
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { port: (server.address() as AddressInfo).port, freeze: () => open.forEach((it) => { it.dead = true; }), cut: () => open.forEach((it) => { it.dead = true; it.relay.destroy(); }), stop: () => server.close() };
}

async function startRelay(): Promise<{ port: number; child: ChildProcess }> {
  const free = createServer();
  await new Promise<void>((resolve) => free.listen(0, '127.0.0.1', resolve));
  const { port } = free.address() as AddressInfo;
  await new Promise((resolve) => free.close(resolve));
  const child = spawn(process.execPath, ['--import', pathToFileURL(path.join(__dirname, 'ws-from-playwright.mjs')).href, path.join(__dirname, '../../workers/remote-relay/fly/server.mjs')], { env: { ...process.env, PORT: String(port) }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise<void>((resolve) => child.stdout!.on('data', (it) => String(it).includes('listening') && resolve()));
  return { port, child };
}

let cloud: Away, relay: Awaited<ReturnType<typeof startRelay>>, desk: Daemon, net: Awaited<ReturnType<typeof line>>;
let phone: ChildProcess, said: AsyncIterator<string>;

test.beforeAll(async () => {
  cloud = await startCloud();
  relay = await startRelay();
  net = await line(relay.port);
  desk = await startComputer(cloud, DESK, 'DESK', { env: { NOYCE_REMOTE_RELAY_URL: `ws://127.0.0.1:${relay.port}/relay` } });
  const on = await fetch(`${desk.base}/api/v1/remote/devices`, { method: 'POST', headers: { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'enable_account_access', remote_access_confirmed: true }) });
  expect(on.ok).toBe(true);
  phone = spawn(process.execPath, [path.join(__dirname, 'phone-link.mjs'), `http://${cloud.url}`, `127.0.0.1:${net.port}`, OWNER, DESK, String(DELAY)], { stdio: ['pipe', 'pipe', 'inherit'] });
  said = createInterface({ input: phone.stdout! })[Symbol.asyncIterator]();
  expect(await ask('pair')).toBeGreaterThan(0);
});

test.afterAll(async () => { phone?.kill(); net?.stop(); relay?.child.kill(); await desk?.stop(); cloud?.stop(); });

/** Tells the phone what happens, and hears how long it took until its desktop answered. */
async function ask(what: 'pair' | 'back'): Promise<number> {
  phone.stdin!.write(`${what}\n`);
  const took: unknown = JSON.parse((await said.next()).value);
  if (typeof took !== 'number') throw new Error(String(took));
  return took;
}

async function comesBack(away: () => Promise<void>): Promise<number[]> {
  const took: number[] = [];
  for (let i = 0; i < 3; i++) {
    await wait(300);
    await away();
    took.push(await ask('back'));
  }
  return took.sort((a, b) => a - b);
}

test('a phone that was locked has its desktop back in about a second', async () => {
  test.setTimeout(120_000);
  const cases = {
    'unlocked at once: the old connection is silent': async () => { net.freeze(); },
    'unlocked later: the relay had given up on it': async () => { net.cut(); await wait(1500); },
    'the connection still works': async () => undefined,
  };
  for (const [name, away] of Object.entries(cases)) {
    const took = await comesBack(away);
    console.log(`${name}: ${took.join(', ')} ms`);
    if (!process.env.MEASURE) expect(took[1], name).toBeLessThan(2500);
  }
});
