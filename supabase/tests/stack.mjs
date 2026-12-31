// A throwaway account service for a test: the Postgres, sign-in service (GoTrue) and PostgREST a
// Supabase project runs, in Docker, behind one loopback address. Nothing here reaches a project.
//
//   const it = await startStack();   it.url, it.key    what a Noyce is given
//                                    it.admin           a database connection as `postgres`
//                                    it.apply(file)     one migration, as the SQL Editor runs it
//                                    await it.stop()    removes the containers and their volumes
import { execFileSync, spawn } from 'node:child_process';
import { createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import http from 'node:http';
import { GOTRUE, POSTGRES, POSTGREST } from './images.mjs';

const FOLDER = new URL('../migrations/', import.meta.url);
export const migrations = () => readdirSync(FOLDER).filter((it) => it.endsWith('.sql')).sort();
export const migration = (file) => readFileSync(new URL(file, FOLDER), 'utf8');

const docker = (args, input) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
/** Why it cannot start here, or nothing. */
export const missing = (() => {
  const needs = 'these tests need an account service of their own';
  try { return docker(['version', '--format', '{{.Server.Os}}']).trim() === 'linux' ? '' : `Docker here does not run Linux containers, and ${needs}`; } catch { return `Docker does not answer here, and ${needs}`; }
})();
/**
 * A `before` that says why it failed: the test runner itself reports only `failed running before
 * hook`, also when the error came from something that was still going on. What a command wrote to
 * stderr is in the message; the throwaway password is not.
 */
export const setup = (work) => async () => {
  const tell = (error) => console.error(`The setup failed: ${error?.stack ?? error}`.replace(/PASSWORD=\S+/g, 'PASSWORD=...'));
  const strays = ['unhandledRejection', 'uncaughtException'];
  for (const name of strays) process.prependListener(name, tell);
  try { await work(); } catch (error) { tell(error); throw error; } finally { for (const name of strays) process.removeListener(name, tell); }
};
const quiet = (args) => { try { docker(args); } catch { /* never started */ } };
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
export async function until(what, ready, ms = 60_000) {
  let last;
  for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) {
    try { const it = await ready(); if (it) return it; } catch (error) { last = error; }
  }
  throw new Error(`waited too long for ${what}${last ? `: ${last.message}` : ''}`);
}

/** One database connection of its own. `run` answers rows as text and throws what Postgres refused. */
export class Session {
  constructor(db, password, user = 'postgres') {
    this.child = spawn('docker', ['exec', '-i', '-e', `PGPASSWORD=${password}`, db, 'sh', '-c',
      `exec psql -XqAt -v VERBOSITY=verbose -h 127.0.0.1 -U ${user} postgres 2>&1`]);
    this.text = '';
    this.waits = Promise.resolve();
    this.child.stdout.on('data', (it) => { this.text += it; this.heard?.(); });
  }
  run(sql) { return this.waits = this.waits.catch(() => undefined).then(() => this.send(sql)); }
  send(sql) {
    const mark = `done-${randomUUID()}`;
    this.child.stdin.write(`${sql}\n\\echo ${mark}\n`);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.heard = null; reject(new Error(`no answer: ${sql}\n${this.text}`)); }, 20_000);
      this.heard = () => {
        const at = this.text.indexOf(`${mark}\n`);
        if (at < 0) return;
        clearTimeout(timer); this.heard = null;
        const said = this.text.slice(0, at).trim();
        this.text = this.text.slice(at + mark.length + 1);
        const error = /(?:ERROR|FATAL):\s+(\w{5}): (.*)/.exec(said);
        if (error) reject(Object.assign(new Error(error[2]), { code: error[1] })); else resolve(said);
      };
      this.heard();
    });
  }
  close() { this.child.stdin.end('\\q\n'); }
}

const b64 = (it) => Buffer.from(it).toString('base64url');
const claims = (token) => JSON.parse(Buffer.from(token.split('.')[1], 'base64url'));

/** Starts it with every migration, or with those `only` answers true for. */
export async function startStack({ only = () => true } = {}) {
  const id = `noyce-lost-${randomBytes(4).toString('hex')}`;
  const [db, auth, rest] = [`${id}-db`, `${id}-auth`, `${id}-rest`];
  const password = randomBytes(12).toString('hex');
  const secret = randomBytes(32).toString('hex');
  const sign = (body) => {
    const text = `${b64('{"alg":"HS256","typ":"JWT"}')}.${b64(JSON.stringify(body))}`;
    return `${text}.${createHmac('sha256', secret).update(text).digest('base64url')}`;
  };
  const key = sign({ role: 'anon', iss: 'supabase', exp: Math.floor(Date.now() / 1000) + 86_400 });
  const open = [];
  let server;
  const stop = async () => {
    for (const it of open.splice(0)) it.close();
    server?.closeAllConnections();
    server?.close();
    for (const it of [rest, auth, db]) quiet(['rm', '-f', '-v', it]);
    quiet(['network', 'rm', id]);
  };
  for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => { void stop(); process.exit(1); });
  try {
    docker(['network', 'create', id]);
    docker(['run', '-d', '--rm', '--memory', '1g', '--name', db, '--network', id, '-e', `POSTGRES_PASSWORD=${password}`, POSTGRES]);
    // It restarts once while it sets itself up; only the final server listens on TCP.
    await until('Postgres', () => docker(['exec', db, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
    const session = (user) => { const it = new Session(db, password, user); open.push(it); return it; };
    const root = session('supabase_admin');
    await until('the database user', () => root.run('select 1;'));
    await root.run(`alter role authenticator login password '${password}'; alter role supabase_auth_admin login password '${password}';`);
    docker(['run', '-d', '--rm', '--memory', '256m', '--name', auth, '--network', id, '-p', '127.0.0.1::9999',
      '-e', 'GOTRUE_API_HOST=0.0.0.0', '-e', 'GOTRUE_API_PORT=9999', '-e', 'API_EXTERNAL_URL=http://127.0.0.1', '-e', 'GOTRUE_SITE_URL=http://127.0.0.1',
      '-e', 'GOTRUE_DB_DRIVER=postgres', '-e', `GOTRUE_DB_DATABASE_URL=postgres://supabase_auth_admin:${password}@${db}:5432/postgres`,
      '-e', `GOTRUE_JWT_SECRET=${secret}`, '-e', 'GOTRUE_JWT_EXP=3600', '-e', 'GOTRUE_JWT_AUD=authenticated', '-e', 'GOTRUE_JWT_DEFAULT_GROUP_NAME=authenticated',
      '-e', 'GOTRUE_EXTERNAL_EMAIL_ENABLED=true', '-e', 'GOTRUE_MAILER_AUTOCONFIRM=true', '-e', 'GOTRUE_DISABLE_SIGNUP=false', GOTRUE]);
    const port = (name, inside) => docker(['port', name, inside]).trim().split('\n')[0].split(':').pop();
    const authPort = port(auth, '9999');
    await until('the sign-in service', async () => (await fetch(`http://127.0.0.1:${authPort}/health`)).ok);
    const admin = session();
    const apply = (file) => docker(['exec', '-i', '-e', `PGPASSWORD=${password}`, db, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], migration(file));
    for (const file of migrations().filter(only)) apply(file);
    docker(['run', '-d', '--rm', '--memory', '256m', '--name', rest, '--network', id, '-p', '127.0.0.1::3000', '-e', `PGRST_DB_URI=postgres://authenticator:${password}@${db}:5432/postgres`,
      '-e', 'PGRST_DB_SCHEMAS=public', '-e', 'PGRST_DB_ANON_ROLE=anon', '-e', `PGRST_JWT_SECRET=${secret}`, POSTGREST]);
    const restPort = port(rest, '3000');
    await until('PostgREST', async () => (await fetch(`http://127.0.0.1:${restPort}/`)).status < 500);

    // One address for both, as a project has it.
    server = http.createServer((request, response) => {
      const [, part, path] = /^\/(auth|rest)\/v1(\/.*)$/.exec(request.url) ?? [];
      if (!part) { response.writeHead(404); response.end('{}'); return; }
      const headers = { ...request.headers, host: '127.0.0.1' };
      delete headers.connection;
      const on = http.request({ host: '127.0.0.1', port: part === 'auth' ? authPort : restPort, method: request.method, path, headers },
        (got) => { response.writeHead(got.statusCode, got.headers); got.pipe(response); });
      on.on('error', () => { if (!response.headersSent) response.writeHead(502); response.end('{}'); });
      request.pipe(on);
    });
    await new Promise((done) => server.listen(0, '127.0.0.1', done));
    const url = `http://127.0.0.1:${server.address().port}`;

    /** One request the way a device makes it. */
    const ask = async (path, { token = key, method = 'GET', body, headers } = {}) => {
      const response = await fetch(`${url}${path}`, {
        method, headers: { apikey: key, authorization: `Bearer ${token}`, 'content-type': 'application/json', prefer: 'return=representation', ...headers },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      const text = await response.text();
      return { status: response.status, body: text ? JSON.parse(text) : null };
    };
    const ok = (reply, what) => { if (reply.status >= 300) throw new Error(`${what}: ${reply.status} ${JSON.stringify(reply.body)}`); return reply.body; };
    /** A new account, by its email address. */
    const account = async (email = `${randomBytes(6).toString('hex')}@example.invalid`) => {
      ok(await ask('/auth/v1/signup', { method: 'POST', body: { email, password } }), 'sign up');
      const user = await admin.run(`select id from auth.users where email='${email}';`);
      // Signing up is a session of its own; the test starts from none.
      await admin.run(`delete from auth.sessions where user_id='${user}';`);
      return { email, id: user };
    };
    /** A device that signs in: a session of its own, with what the sign-in service gives it. */
    const signIn = async ({ email }, agent = 'Mozilla/5.0 (Windows NT 10.0) Chrome/140') =>
      ok(await ask('/auth/v1/token?grant_type=password', { method: 'POST', body: { email, password }, headers: { 'user-agent': agent } }), 'sign in');
    const renew = (signed) => ask('/auth/v1/token?grant_type=refresh_token', { method: 'POST', body: { refresh_token: signed.refresh_token } });
    return { url, key, password, admin, root, session, apply, ask, account, signIn, renew, sign, claims, stop, containers: { db, auth, rest } };
  } catch (error) {
    await stop();
    throw error;
  }
}
