// The account's database for a test of Jake's devices: the real migrations in a throwaway
// Postgres, the real PostgREST in front of it, and a small door in front of that. The door is
// where the account's HTTP side can be taken away: a request that never arrives, a change that is
// made while its answer is lost, a request that waits, or nothing at all. It also checks the
// `apikey` header the way the account's gateway does, and remembers what was asked, so a test can
// compare it with what the database really takes. It never talks to a Supabase project.
//
// Two containers, both removed by Docker itself when they stop, each with a memory limit and
// named by digest (supabase/tests/images.mjs). Without Docker the tests that need it are skipped
// by name with the reason; in CI on Linux that is a failure, because there they have to run.
import { execFileSync } from 'node:child_process';
import { createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { createServer, request as ask, type IncomingMessage, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { test } from '@playwright/test';

export const OWNER = '10000000-0000-0000-0000-000000000001';
const KEY = 'test-publishable-key';
const docker = (args: string[], input?: string | Buffer) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const hex = (bytes: number) => randomBytes(bytes).toString('hex');

/** Why the account cannot be started here, or nothing. */
export function missing(): string {
  const needs = 'this test needs a Postgres and a PostgREST of its own';
  try {
    // A Windows runner has Docker too, for Windows containers only.
    return docker(['version', '--format', '{{.Server.Os}}']).trim() === 'linux' ? '' : `Docker here does not run Linux containers, and ${needs}`;
  } catch { return `Docker does not answer here, and ${needs}`; }
}

/** One request that passed the door. `body` is what was sent, for comparing its shape; it is never printed. */
export interface Asked { who: string; method: string; path: string; body: Record<string, unknown> | null; status: number }
type Rule = { what: 'request' | 'answer'; match: RegExp; who?: string; times: number };
type Gate = { match: RegExp; who: string; arrived: () => void; open: Promise<void> };

export interface Account {
  /** What a device called `who` is given as the account's address. */
  url(who: string): string;
  key: string;
  /** A sign-in of the owner that the database accepts. */
  token: string;
  asked: Asked[];
  /** The next `times` requests that match never arrive (`request`), or are done while their answer is lost (`answer`). */
  lose(what: Rule['what'], match: RegExp, who?: string, times?: number): void;
  /** Whether every rule made with `lose` was used. */
  lost(): boolean;
  /** Holds the next matching request of `who` at the door. `arrived` says it is there; `release` lets it through. */
  hold(match: RegExp, who: string): { arrived: Promise<void>; release(): void };
  /** Takes the whole account away, and brings it back. */
  down(on: boolean): void;
  /** Runs SQL as the database's owner and answers the rows as text. */
  sql(text: string): string;
  stop(): Promise<void>;
}

async function until<T>(what: string, ready: () => T | Promise<T>, ms = 90_000): Promise<T> {
  let last: unknown;
  for (const end = Date.now() + ms; Date.now() < end; await wait(250)) {
    try { const it = await ready(); if (it) return it; } catch (error) { last = error; }
  }
  throw new Error(`waited too long for ${what}: ${last instanceof Error ? last.message.split('\n')[0] : ''}`);
}

const b64 = (it: unknown) => Buffer.from(JSON.stringify(it)).toString('base64url');
function signed(secret: string, claims: Record<string, unknown>) {
  const head = `${b64({ alg: 'HS256', typ: 'JWT' })}.${b64(claims)}`;
  return `${head}.${createHmac('sha256', secret).update(head).digest('base64url')}`;
}

/**
 * Starts the account. `directory` is where everything that is not Jake's goes on to: the stand-in
 * for the account's list of computers (`startCloud` in machines.ts).
 */
export async function startAccount(directory: string): Promise<Account> {
  const none = missing();
  // CI runs it on Linux (ci.yml, console e2e). There a skip would be a test nobody ran.
  if (none && process.env.CI && process.platform === 'linux') throw new Error(`${none}. In CI on Linux it has to run.`);
  test.skip(Boolean(none), none);
  const { POSTGRES, POSTGREST, SIGN_INS } = await import('../../supabase/tests/images.mjs');
  const [db, password, secret] = [`noyce-jake-e2e-${hex(4)}`, hex(12), hex(32)];
  const rest = `${db}-rest`;
  const signIn = randomUUID();
  const psql = (flags: string[], input: string | Buffer, user = 'postgres') => docker(['exec', '-i', '-e', `PGPASSWORD=${password}`, db, 'psql', ...flags, '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', user, 'postgres'], input);
  const tidy = () => { for (const name of [rest, db]) { try { docker(['rm', '-f', '-v', name]); } catch { /* never started, or gone already */ } } };
  const stopped = () => { tidy(); process.exit(1); };
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP'] as const) process.once(signal, stopped);
  process.once('exit', tidy);

  let door: Server | undefined;
  try {
    docker(['run', '-d', '--rm', '--memory', '1g', '--name', db, '-p', '127.0.0.1::3000', '-e', `POSTGRES_PASSWORD=${password}`, POSTGRES]);
    // It restarts once while it sets itself up; only the final server listens on TCP.
    await until('Postgres', () => docker(['exec', db, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
    psql(['-Xq'], SIGN_INS, 'supabase_admin');
    const folder = path.resolve(__dirname, '../../supabase/migrations');
    for (const file of readdirSync(folder).filter((it) => it.endsWith('.sql')).sort()) psql(['-Xq'], readFileSync(path.join(folder, file)));
    // Only the database's own admin may change this role. Who asks is read from the token as the
    // sign-in service has it since its own migrations: the image alone knows an older way, which
    // PostgREST does not use any more.
    psql(['-Xq'], `alter role authenticator with login password '${password}';
      create or replace function auth.uid() returns uuid language sql stable as $$
        select coalesce(nullif(current_setting('request.jwt.claim.sub', true), ''),
          nullif(current_setting('request.jwt.claims', true), '')::jsonb ->> 'sub')::uuid $$;`, 'supabase_admin');
    psql(['-Xq'], `insert into auth.users(id) values ('${OWNER}'); insert into auth.sessions(id,user_id) values ('${signIn}','${OWNER}');`);
    // In the database's own network, so it reaches it on 127.0.0.1 and nothing else does.
    docker(['run', '-d', '--rm', '--memory', '256m', '--name', rest, '--network', `container:${db}`,
      '-e', `PGRST_DB_URI=postgres://authenticator:${password}@127.0.0.1:5432/postgres`, '-e', 'PGRST_DB_SCHEMAS=public', '-e', 'PGRST_DB_ANON_ROLE=anon',
      '-e', `PGRST_JWT_SECRET=${secret}`, '-e', 'PGRST_SERVER_PORT=3000', POSTGREST]);
    const inner = Number(docker(['port', db, '3000/tcp']).trim().split('\n')[0].split(':').pop());
    const token = signed(secret, { sub: OWNER, session_id: signIn, role: 'authenticated', exp: 4_102_444_800 });
    await until('PostgREST', async () => (await fetch(`http://127.0.0.1:${inner}/noyce_jake_holder?select=generation`, { headers: { Authorization: `Bearer ${token}` } })).ok);

    const asked: Asked[] = [];
    const rules: Rule[] = [];
    const gates: Gate[] = [];
    let gone = false;
    const read = async (request: IncomingMessage) => {
      const parts: Buffer[] = [];
      for await (const part of request) parts.push(part as Buffer);
      return Buffer.concat(parts);
    };
    /** Sends it on and answers with what came back, all of it read first. */
    const pass = (to: string, request: IncomingMessage, sent: Buffer) => new Promise<{ status: number; headers: IncomingMessage['headers']; body: Buffer }>((resolve, reject) => {
      const { host: _, connection: __, 'content-length': ___, ...headers } = request.headers;
      const onward = ask(to, { method: request.method, headers: { ...headers, 'content-length': String(sent.length) } }, (answer) => {
        const parts: Buffer[] = [];
        answer.on('data', (part: Buffer) => parts.push(part));
        answer.on('end', () => resolve({ status: answer.statusCode ?? 502, headers: answer.headers, body: Buffer.concat(parts) }));
        answer.on('error', reject);
      });
      onward.on('error', reject);
      onward.end(sent);
    });
    door = createServer((request, response) => void (async () => {
      const [, who = '', ...rest_] = (request.url ?? '/').split('/');
      const target = `/${rest_.join('/')}`;
      const sent = await read(request);
      if (gone) return void request.socket.destroy();
      const reply = (status: number, value: unknown) => { response.writeHead(status, { 'Content-Type': 'application/json' }); response.end(JSON.stringify(value)); };
      if (target.startsWith('/auth/v1/user')) return reply(200, { id: OWNER, aud: 'authenticated', role: 'authenticated', email: 'person@example.com' });
      const jake = /^\/rest\/v1\/(rpc\/)?noyce_jake_/.test(target);
      if (!jake) {
        // Not Jake's: the account's list of computers, which is a stand-in.
        const answer = await pass(`${directory}${target}`, request, sent);
        response.writeHead(answer.status, { 'Content-Type': 'application/json' });
        return void response.end(answer.body);
      }
      if (request.headers.apikey !== KEY) return reply(401, { message: 'No API key found in request' });
      const name = target.split('?')[0].replace('/rest/v1/', '');
      const gate = gates.find((it) => it.who === who && it.match.test(name));
      if (gate) { gates.splice(gates.indexOf(gate), 1); gate.arrived(); await gate.open; }
      const rule = rules.find((it) => (!it.who || it.who === who) && it.match.test(name));
      if (rule && --rule.times <= 0) rules.splice(rules.indexOf(rule), 1);
      if (rule?.what === 'request') return void request.socket.destroy();
      const answer = await pass(`http://127.0.0.1:${inner}${target.replace('/rest/v1', '')}`, request, sent);
      let body: Asked['body'] = null;
      try { body = sent.length ? JSON.parse(sent.toString('utf8')) : null; } catch { /* not JSON: nothing to compare */ }
      asked.push({ who, method: request.method ?? 'GET', path: name, body, status: answer.status });
      if (rule?.what === 'answer') return void request.socket.destroy();
      const { connection: _, 'transfer-encoding': __, ...headers } = answer.headers;
      response.writeHead(answer.status, { ...headers, 'content-length': String(answer.body.length) });
      response.end(answer.body);
    })().catch(() => request.socket.destroy()));
    await new Promise<void>((resolve) => door!.listen(0, '127.0.0.1', resolve));
    const port = (door.address() as AddressInfo).port;
    return {
      url: (who) => `http://127.0.0.1:${port}/${who}`,
      key: KEY,
      token,
      asked,
      lose(what, match, who, times = 1) { rules.push({ what, match, who, times }); },
      lost: () => rules.length === 0,
      hold(match, who) {
        let release = () => {};
        let arrived = () => {};
        const here = new Promise<void>((resolve) => { arrived = resolve; });
        gates.push({ match, who, arrived, open: new Promise<void>((resolve) => { release = resolve; }) });
        return { arrived: here, release };
      },
      down(on) { gone = on; if (on) door?.closeIdleConnections(); },
      sql: (text) => psql(['-XqAt'], text).trim(),
      async stop() {
        door?.closeAllConnections();
        door?.close();
        tidy();
        for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP'] as const) process.removeListener(signal, stopped);
        process.removeListener('exit', tidy);
      },
    };
  } catch (error) {
    door?.close();
    tidy();
    throw error;
  }
}
