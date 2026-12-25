// Two computers of one person in a test: a stand-in for the account's directory, and a relay with
// the real lease rules.
import { createServer, type IncomingMessage, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
// The WebSocket server Playwright brings along.
// @ts-expect-error It comes without types.
import { wsServer as WebSocketServer } from 'playwright-core/lib/utilsBundle';
import { test } from '@playwright/test';
import { binaryPath, type Daemon, startDaemon } from './daemon';

const OWNER = '10000000-0000-0000-0000-000000000001';
type Row = Record<string, unknown>;
type Socket = { on(event: string, take: (data: Buffer, binary: boolean) => void): void; send(data: Buffer, options: { binary: boolean }): void; close(): void };

const body = async (request: IncomingMessage) => {
  const parts: Buffer[] = [];
  for await (const part of request) parts.push(part as Buffer);
  return parts.length ? JSON.parse(Buffer.concat(parts).toString('utf8')) : null;
};

export interface Away { url: string; leases: Map<string, Row>; /** Where a computer wanted to go outside this machine. */ outside: string[]; cut(on: boolean): void; slow(ms: number): void; stop(): void }

/** The account's directory and the relay. `cut` takes the relay away, `slow` holds every answer for so long. Plain http, which a release build refuses. */
export async function startCloud(): Promise<Away> {
  test.skip(/release/.test(binaryPath()), 'needs a debug build');
  const { applyLease } = await import('../../workers/remote-relay/fly/lease.mjs');
  const tables: Record<string, Row[]> = { spawnt_desktops: [], spawnt_device_requests: [] };
  const leases = new Map<string, Row>();
  const rooms = new Map<string, Map<string, Socket>>();
  let gone = false;
  let late = 0;
  const server: Server = createServer((request, response) => void (async () => {
    const url = new URL(request.url ?? '/', 'http://relay');
    const reply = (status: number, value: unknown) => { response.writeHead(status, { 'Content-Type': 'application/json' }); response.end(JSON.stringify(value)); };
    const lease = /^\/lease\/([a-f0-9]{64})$/.exec(url.pathname);
    const sent = await body(request);
    if (late) await new Promise((resolve) => { setTimeout(resolve, late); });
    if (lease) {
      if (gone) return reply(503, {});
      const done = applyLease(leases.get(lease[1]), sent, Date.now());
      if (done.next) leases.set(lease[1], done.next);
      return reply(done.status, done.body);
    }
    // What an account answers that nobody ran the lost device's migration on.
    if (url.pathname.startsWith('/rest/v1/rpc/noyce_lost_')) return reply(404, { code: 'PGRST202', message: 'Could not find the function in the schema cache' });
    const rows = tables[url.pathname.replace('/rest/v1/', '')];
    if (!rows) return reply(200, []);
    const is = [...url.searchParams].filter(([, value]) => value.startsWith('eq.'));
    const found = rows.filter((row) => is.every(([key, value]) => String(row[key]) === value.slice(3)));
    if (request.method === 'POST') {
      if (!rows.some((row) => row.id === sent.id)) rows.push({ revoked: false, state: 'pending', offer: null, ...sent });
      return reply(201, []);
    }
    if (request.method === 'PATCH') found.forEach((row) => Object.assign(row, sent));
    if (request.method === 'DELETE') tables[url.pathname.replace('/rest/v1/', '')] = rows.filter((row) => !found.includes(row));
    return reply(200, found);
  })().catch(() => response.destroy()));
  // The computers' proxy for everything outside (`HTTPS_PROXY`): it notes the address and goes nowhere.
  const outside: string[] = [];
  server.on('connect', (request, socket) => { outside.push(request.url ?? ''); socket.destroy(); });
  const sockets = new WebSocketServer({ noServer: true });
  server.on('upgrade', (request, socket, head) => {
    const url = new URL(request.url ?? '/', 'http://relay');
    const [name, role] = [url.pathname, url.searchParams.get('role') ?? ''];
    const room = rooms.get(name) ?? new Map<string, Socket>();
    if (gone || room.has(role)) return void socket.destroy();
    rooms.set(name, room);
    sockets.handleUpgrade(request, socket, head, (ws: Socket) => {
      room.set(role, ws);
      ws.on('message', (data, binary) => { for (const [other, peer] of room) if (other !== role) { if (late) setTimeout(() => peer.send(data, { binary }), late); else peer.send(data, { binary }); } });
      ws.on('close', () => { room.delete(role); for (const peer of room.values()) peer.close(); });
    });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const url = `127.0.0.1:${(server.address() as AddressInfo).port}`;
  return {
    url,
    leases,
    outside,
    cut(on) { gone = on; if (on) for (const room of rooms.values()) for (const ws of room.values()) ws.close(); },
    slow(ms) { late = ms; },
    stop() { server.closeAllConnections(); server.close(); },
  };
}

/** One of their computers, signed in and with Remote on. */
export async function startComputer(cloud: Away, id: string, name: string, more: Parameters<typeof startDaemon>[0] = {}): Promise<Daemon> {
  const daemon = await startDaemon({
    noAgents: true,
    ...more,
    seedWith: async (home) => {
      const devices = path.join(home, 'remote-devices', OWNER);
      await mkdir(devices, { recursive: true });
      await writeFile(path.join(devices, 'devices.json'), JSON.stringify({ desktop: id, approved: {} }), { mode: 0o600 });
      const session = { access_token: 'test', refresh_token: 'test', expires_at: 4_102_444_800, token_type: 'bearer', user: { id: OWNER, email: 'person@example.com' } };
      await writeFile(path.join(home, 'session.json'), JSON.stringify(session), { mode: 0o600 });
      await more.seedWith?.(home);
    },
    env: {
      NOYCE_SUPABASE_URL: `http://${cloud.url}`,
      NOYCE_SUPABASE_KEY: 'test',
      NOYCE_TEST_ALLOW_LOOPBACK_HTTP: '1',
      NOYCE_REMOTE_RELAY_URL: `ws://${cloud.url}/relay`,
      NOYCE_TEST_LEASE_API: `http://${cloud.url}`,
      HTTPS_PROXY: `http://${cloud.url}`,
      COMPUTERNAME: name,
      ...more.env,
    },
  });
  return daemon;
}
