import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { readFile } from 'node:fs/promises';
import { get, request as httpRequest } from 'node:http';
import * as path from 'node:path';
import { daemonUrl } from './security';

/**
 * The daemon's data folder, found the same way the daemon finds it: an override variable, else
 * `.noyce`, else a folder left by an older name that has not been moved yet.
 */
export function dataHome(env: NodeJS.ProcessEnv = process.env, home: string = homedir()): string {
  const override = env.NOYCE_HOME?.trim() || env.GNOMCODE_HOME?.trim() || env.SPAWNT_HOME?.trim();
  if (override) return override;
  const current = path.join(home, '.noyce');
  if (existsSync(current)) return current;
  const older = ['.spawnt', '.gnomcode'].map(name => path.join(home, name)).find(dir => existsSync(dir));
  return older ?? current;
}

export async function readDaemon(home: string): Promise<string | null> {
  try {
    const url = daemonUrl(JSON.parse(await readFile(path.join(home, 'daemon.json'), 'utf8')));
    if (!url) return null;
    const parsed = new URL(url);
    const healthy = await new Promise<boolean>(resolve => {
      const request = get({ hostname: '127.0.0.1', port: parsed.port, path: '/health', headers: { Authorization: `Bearer ${parsed.searchParams.get('token')}`, Host: `127.0.0.1:${parsed.port || '80'}` }, timeout: 3000 }, response => { response.resume(); resolve(response.statusCode === 200); });
      request.on('timeout', () => request.destroy());
      request.on('error', () => resolve(false));
    });
    return healthy ? url : null;
  } catch {
    return null;
  }
}

/** A child that started and has not exited, so stopping it cannot hit a reused PID. */
export function childRunning<T extends { pid?: number; exitCode: number | null; signalCode: NodeJS.Signals | null }>(child: T | null): child is T {
  return !!child && child.pid !== undefined && child.exitCode === null && child.signalCode === null;
}

/**
 * Starts the daemon and waits until `read` finds it answering, or the deadline passes. A running
 * daemon keeps its lock, so a copy started next to it only prints "already active" and exits.
 * Starting regardless means a stale daemon.json whose PID now belongs to another process cannot
 * keep Noyce from opening. `spawnDaemon` starts nothing and returns null once Noyce quits; that ends the wait.
 */
export async function startDaemon(spawnDaemon: () => { exitedEarly: () => boolean } | null, read: () => Promise<string | null>, deadlineMs = 40_000, intervalMs = 250): Promise<string | null> {
  let spawned = spawnDaemon();
  let retried = false;
  for (const deadline = Date.now() + deadlineMs; spawned && Date.now() < deadline;) {
    await new Promise(resolve => setTimeout(resolve, intervalMs));
    const url = await read();
    if (url) return url;
    // Retry once if the first copy exited early during AV/login contention.
    if (spawned.exitedEarly() && !retried) {
      retried = true;
      await new Promise(resolve => setTimeout(resolve, 500));
      const raceUrl = await read();
      if (raceUrl) return raceUrl;
      spawned = spawnDaemon();
    }
  }
  return null;
}

/** What a notification says, and the chat it is about: `jake`, a chat's id or nothing. */
export interface Notice { title: string; body: string; to: string }

/** Notices from the daemon's claim reply: plain single lines of at most 512 characters, five at most. */
export function readNotices(reply: unknown): Notice[] {
  const { notices, messages } = (reply ?? {}) as { notices?: unknown; messages?: unknown };
  // eslint-disable-next-line no-control-regex -- notification text is one plain line
  const line = (text: unknown): string => (typeof text === 'string' ? text.replace(/[\x00-\x1f\x7f]+/g, ' ').trim().slice(0, 512) : '');
  // A daemon from before 2.4.5 only has messages.
  const all: unknown[] = Array.isArray(notices) ? notices : Array.isArray(messages) ? messages.map(body => ({ body })) : [];
  return all.map(it => {
    const { title, body, to } = (it ?? {}) as Record<string, unknown>;
    return { title: line(title) || 'Noyce', body: line(body), to: typeof to === 'string' && /^[A-Za-z0-9:._-]{1,128}$/.test(to) ? to : '' };
  }).filter(it => it.body).slice(0, 5);
}

/**
 * Claims the daemon's pending notices. A claim marks them shown, so nothing is claimed where this
 * system cannot show a notification (the daemon then uses its own helper), and the wait is longer
 * than a plain request's: a reply that arrives after the wait is lost.
 */
export async function claimNotices(baseUrl: string, canShow: boolean, request: typeof daemonRequest = daemonRequest): Promise<Notice[]> {
  if (!canShow) return [];
  return readNotices(await request(baseUrl, 'POST', '/api/v1/notifications/claim', 15_000));
}

/** Authenticated request to the local daemon; resolves parsed JSON, or null on any failure (fail open). */
export function daemonRequest(baseUrl: string, method: 'GET' | 'POST', route: string, timeout = 3000, body?: unknown): Promise<unknown> {
  return new Promise(resolve => {
    try {
      const parsed = new URL(baseUrl);
      const port = parsed.port || '80';
      const payload = body !== undefined ? Buffer.from(JSON.stringify(body), 'utf8') : null;
      const headers: Record<string, string> = {
        Authorization: `Bearer ${parsed.searchParams.get('token')}`,
        Host: `127.0.0.1:${port}`,
      };
      if (payload) {
        headers['Content-Type'] = 'application/json';
        headers['Content-Length'] = String(payload.length);
      }
      const request = httpRequest({ hostname: '127.0.0.1', port, path: route, method, headers, timeout }, response => {
        if (response.statusCode !== 200) { response.resume(); resolve(null); return; }
        let raw = '';
        response.setEncoding('utf8');
        response.on('data', chunk => { raw += chunk; if (raw.length > 2 * 1024 * 1024) request.destroy(); });
        response.on('end', () => { try { resolve(JSON.parse(raw)); } catch { resolve(null); } });
        response.on('error', () => resolve(null));
      });
      request.on('timeout', () => request.destroy());
      request.on('error', () => resolve(null));
      if (payload) request.end(payload);
      else request.end();
    } catch {
      resolve(null);
    }
  });
}
