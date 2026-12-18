import { existsSync } from 'node:fs';
import { homedir, uptime } from 'node:os';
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

/**
 * Whether daemon.json names a daemon process that is still running (started after this boot, so a
 * reused PID from before a restart does not count). While it runs the app waits for it to answer
 * instead of starting a second one, which would only print "already active" and exit.
 */
export async function daemonProcessAlive(home: string, isAlive: (pid: number) => boolean = processAlive, bootedAt = Date.now() - uptime() * 1000): Promise<boolean> {
  try {
    const { pid, started_at: startedAt } = JSON.parse(await readFile(path.join(home, 'daemon.json'), 'utf8'));
    return Number.isInteger(pid) && pid > 0 && Date.parse(startedAt) >= bootedAt && isAlive(pid);
  } catch {
    return false;
  }
}

function processAlive(pid: number): boolean {
  try { process.kill(pid, 0); return true; } catch (error) { return (error as NodeJS.ErrnoException).code === 'EPERM'; }
}

/** Notification bodies from the daemon's claim reply: strings only, single-line, at most 512 characters. */
export function noticeBodies(reply: unknown): string[] {
  const messages = (reply as { messages?: unknown } | null)?.messages;
  if (!Array.isArray(messages)) return [];
  return messages.filter((m): m is string => typeof m === 'string')
    // eslint-disable-next-line no-control-regex -- notification text is one plain line
    .map(m => m.replace(/[\x00-\x1f\x7f]+/g, ' ').trim().slice(0, 512))
    .filter(Boolean)
    .slice(0, 5);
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
