// Local Supabase for the harness: a dedicated project id and ports, migrations copied from
// supabase/migrations, and a throwaway user. Nothing here talks to a hosted project.
import { execFile } from 'node:child_process';
import { cp, mkdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { promisify } from 'node:util';
import { PROJECT_ID, SUPABASE_VERSION, TEST_USER, LOCAL_HOST, ports, repoRoot } from './config.mjs';
import { localService } from './helpers.mjs';

const run = promisify(execFile);

export const configText = () => `{
  "project_id": "${PROJECT_ID}",
  "api": { "enabled": true, "port": ${ports.api}, "schemas": ["public"], "extra_search_path": ["public", "extensions"], "max_rows": 1000 },
  "db": { "port": ${ports.db}, "shadow_port": ${ports.shadow}, "major_version": 17, "pooler": { "enabled": false }, "migrations": { "enabled": true, "schema_paths": [] }, "seed": { "enabled": false, "sql_paths": [] } },
  "realtime": { "enabled": false },
  "studio": { "enabled": false },
  "local_smtp": { "enabled": false },
  "storage": { "enabled": false },
  "edge_runtime": { "enabled": false },
  "analytics": { "enabled": false },
  "auth": {
    "enabled": true,
    "site_url": "http://${LOCAL_HOST}:${ports.console}",
    "jwt_expiry": 3600,
    "enable_refresh_token_rotation": true,
    "refresh_token_reuse_interval": 10,
    "enable_signup": true,
    "minimum_password_length": 6,
    "rate_limit": { "sign_in_sign_ups": 1000, "token_refresh": 1000 },
    "email": { "enabled": true, "enable_confirmations": false }
  }
}
`;

const win = process.platform === 'win32';
// On Windows npx starts through cmd, which splits an unquoted path at spaces.
const cli = (workdir, args, options = {}) =>
  run(win ? 'npx.cmd' : 'npx', ['--yes', `supabase@${SUPABASE_VERSION}`, ...args, '--workdir', win ? `"${workdir}"` : workdir], { maxBuffer: 64 << 20, timeout: 600_000, shell: win, ...options });

/** Removes containers and volumes a crashed earlier run left behind (only this harness's project). */
export async function removeLeftovers() {
  const label = `label=com.supabase.cli.project=${PROJECT_ID}`;
  const list = async (...args) => (await run('docker', args)).stdout.split('\n').filter(Boolean);
  const containers = await list('ps', '-aq', '--filter', label);
  if (containers.length) await run('docker', ['rm', '-f', ...containers]);
  const volumes = await list('volume', 'ls', '-q', '--filter', label);
  if (volumes.length) await run('docker', ['volume', 'rm', '-f', ...volumes]);
}

export async function startSupabase(workdir) {
  await removeLeftovers();
  await rm(workdir, { recursive: true, force: true });
  await mkdir(path.join(workdir, 'supabase'), { recursive: true });
  await writeFile(path.join(workdir, 'supabase', 'config.jsonc'), configText());
  await cp(path.join(repoRoot, 'supabase', 'migrations'), path.join(workdir, 'supabase', 'migrations'), { recursive: true });
  await cli(workdir, ['start', '--exclude', 'realtime,storage-api,imgproxy,mailpit,studio,edge-runtime,logflare,vector,supavisor']);
  const { stdout } = await cli(workdir, ['status', '-o', 'json']);
  const status = JSON.parse(stdout.slice(stdout.indexOf('{')));
  const url = status.API_URL || `http://${LOCAL_HOST}:${ports.api}`;
  localService(url);
  const anonKey = status.ANON_KEY || status.PUBLISHABLE_KEY;
  const serviceKey = status.SERVICE_ROLE_KEY || status.SECRET_KEY;
  if (!anonKey || !serviceKey) throw new Error(`supabase status lacks keys: ${Object.keys(status).join(',')}`);
  return { url, anonKey, serviceKey };
}

/** Stops the harness stack and deletes its volumes. Safe to call when nothing is running. */
export async function stopSupabase(workdir) {
  try {
    await cli(workdir, ['stop', '--no-backup'], { timeout: 180_000 });
  } catch (error) {
    console.error(`[harness] supabase stop failed: ${error.message}`);
  }
  await rm(workdir, { recursive: true, force: true });
  await removeLeftovers().catch(() => undefined);
}

async function json(response) {
  const text = await response.text();
  if (!response.ok) throw new Error(`${response.url} -> ${response.status} ${text.slice(0, 300)}`);
  return text ? JSON.parse(text) : null;
}

/** Creates the throwaway user and signs in; returns the session object supabase-js stores. */
export async function seedUser({ url, anonKey, serviceKey }) {
  localService(url);
  await json(await fetch(`${url}/auth/v1/admin/users`, {
    method: 'POST',
    headers: { apikey: serviceKey, Authorization: `Bearer ${serviceKey}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ ...TEST_USER, email_confirm: true }),
  }));
  return signIn({ url, anonKey });
}

export async function signIn({ url, anonKey }) {
  return json(await fetch(`${url}/auth/v1/token?grant_type=password`, {
    method: 'POST',
    headers: { apikey: anonKey, 'Content-Type': 'application/json' },
    body: JSON.stringify(TEST_USER),
  }));
}
