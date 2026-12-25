// Jake on a phone while every computer is off, against the real SQL: the phone's own code
// (web/app-ui/data/jake-account.ts) and the site's own client, through PostgREST, on a throwaway
// Postgres with every migration applied.
//
//   node --test supabase/tests/jake_phone.test.mjs
//
// Starts two containers on random local ports and removes them, their network and their volumes
// again, also after a failure. It never connects to a Supabase project. Needs Docker, Node 22 and
// the packages of web/.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { register } from 'node:module';
import { execFile, execFileSync } from 'node:child_process';
import { createHash, createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { idOf, seal, open } from '../../web/test/jake-standin.mjs';
import { POSTGRES, POSTGREST, SIGN_INS } from './images.mjs';

const NAME = `noyce-jake-phone-${randomBytes(4).toString('hex')}`, REST = `${NAME}-rest`;
const PASSWORD = randomBytes(12).toString('hex'), SECRET = randomBytes(32).toString('hex');
const docker = (args, input) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
const psql = (sql, user = 'postgres') => docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, NAME, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', user, 'postgres'], sql).trim();
const hex = (bytes) => randomBytes(bytes).toString('hex');
async function until(what, ready) {
  for (const end = Date.now() + 60_000; Date.now() < end; await new Promise((done) => setTimeout(done, 200))) {
    try { if (await ready()) return; } catch { /* not yet */ }
  }
  throw new Error(`waited too long for ${what}`);
}

/** Who the site's client is signed in as, and what it asked. */
const site = { user: null, asked: [] };
const b64 = (it) => Buffer.from(it).toString('base64url');
const token = (user) => {
  const body = `${b64('{"alg":"HS256","typ":"JWT"}')}.${b64(JSON.stringify({ sub: user, session_id: user, role: 'authenticated', exp: Math.floor(Date.now() / 1000) + 3600 }))}`;
  return `${body}.${createHmac('sha256', SECRET).update(body).digest('base64url')}`;
};
let port;
// The address of the site's client: the Data API, with the sign-in of `site.user` put in.
const door = http.createServer((req, res) => {
  const parts = [];
  req.on('data', (it) => parts.push(it));
  req.on('end', () => {
    site.asked.push({ what: `${req.method} ${req.url.replace('/rest/v1/', '').split('?')[0]}`, url: req.url });
    const headers = { ...req.headers, authorization: `Bearer ${token(site.user)}` };
    delete headers.connection;
    const on = http.request({ host: '127.0.0.1', port, method: req.method, path: req.url.slice('/rest/v1'.length), headers }, (got) => { res.writeHead(got.statusCode, got.headers); got.pipe(res); });
    on.on('error', () => { res.writeHead(502); res.end(); });
    on.end(Buffer.concat(parts));
  });
});

let JakeAccount, cloudOf, itemName, proof, sealMessage;
function tidy() {
  door.close();
  for (const args of [['rm', '-f', '-v', REST], ['rm', '-f', '-v', NAME], ['network', 'rm', NAME]]) try { docker(args); } catch { /* never started */ }
}
before(async () => {
  docker(['network', 'create', NAME]);
  docker(['run', '-d', '--name', NAME, '--network', NAME, '-e', `POSTGRES_PASSWORD=${PASSWORD}`, POSTGRES]);
  await until('Postgres', () => docker(['exec', NAME, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
  // As the live sign-in service leaves it: who asks is in one JSON setting.
  psql(`alter role authenticator login password '${PASSWORD}';
    create or replace function auth.uid() returns uuid language sql stable as $$ select coalesce(nullif(current_setting('request.jwt.claim.sub',true),''),(nullif(current_setting('request.jwt.claims',true),'')::jsonb->>'sub'))::uuid $$;
    ${SIGN_INS}`, 'supabase_admin');
  const folder = new URL('../migrations/', import.meta.url);
  for (const file of readdirSync(folder).filter((it) => it.endsWith('.sql')).sort()) psql(readFileSync(new URL(file, folder), 'utf8'));
  docker(['run', '-d', '--name', REST, '--network', NAME, '-p', '127.0.0.1::3000', '-e', `PGRST_DB_URI=postgres://authenticator:${PASSWORD}@${NAME}:5432/postgres`,
    '-e', 'PGRST_DB_SCHEMAS=public', '-e', 'PGRST_DB_ANON_ROLE=anon', '-e', `PGRST_JWT_SECRET=${SECRET}`, '-e', 'PGRST_DB_MAX_ROWS=1000', POSTGREST]);
  port = Number(docker(['port', REST, '3000/tcp']).trim().split(':').at(-1));
  await until('PostgREST', async () => (await fetch(`http://127.0.0.1:${port}/`)).status < 500);
  await new Promise((done) => door.listen(0, '127.0.0.1', done));
  process.env.NEXT_PUBLIC_SUPABASE_URL = `http://127.0.0.1:${door.address().port}`;
  register('../../web/test/ts-resolve-hook.mjs', import.meta.url);
  globalThis.document ??= Object.assign(new EventTarget(), { hidden: false, visibilityState: 'visible' });
  globalThis.window ??= Object.assign(new EventTarget(), { setInterval, clearInterval });
  globalThis.matchMedia ??= () => ({ matches: false });
  // A channel to other tabs would keep this process from ending.
  delete globalThis.BroadcastChannel;
  ({ JakeAccount, cloudOf } = await import('../../web/app-ui/data/jake-account.ts'));
  ({ itemName, proof, sealMessage } = await import('../../web/lib/jake-vault.mjs'));
}, { timeout: 180_000 });
after(tidy);
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => { tidy(); process.exit(1); });

/** One SQL statement as somebody signed in, the way a computer calls it. */
const as = (user, sql) => new Promise((resolve, reject) => {
  const it = execFile('docker', ['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, NAME, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], (error, out, err) => (error ? reject(new Error(err)) : resolve(out.trim())));
  it.stdin.end(`set role authenticated; set request.jwt.claims='{"sub":"${user}","session_id":"${user}","role":"authenticated"}';\n${sql}`);
});

/** An account with a computer that has Jake, and a phone that has his key. */
async function jake() {
  const user = randomUUID(), key = { generation: 1, secret: hex(32), names: hex(32) };
  const [desk, phone] = [hex(32), hex(32)].map((public_) => ({ id: idOf(public_), public_ }));
  // One sign-in, which has the account's id here.
  psql(`insert into auth.users(id) values ('${user}'); insert into auth.sessions(id,user_id) values ('${user}','${user}');`);
  const shown = await proof(key, user);
  await as(user, `select public.noyce_jake_list('${desk.id}','computer','Desk','${desk.public_}'); select public.noyce_jake_list('${phone.id}','phone','Phone','${phone.public_}');
    select public.noyce_jake_first('${desk.id}',1,'${JSON.stringify({ [desk.id]: hex(120), [phone.id]: hex(120) })}','\\x${createHash('sha256').update(Buffer.from(shown, 'hex')).digest('hex')}',1,'\\x${hex(60)}');`);
  const epoch = Number((await as(user, `select public.noyce_jake_take('\\x${shown}','${desk.id}',0);`)).split('\n').at(-1));
  const versions = new Map();
  /** The computer writes items, each with the inbox row it takes. */
  const put = async (all) => {
    const lines = [];
    for (const [name, value, inbox] of all) {
      const hashed = await itemName(key, name), version = (versions.get(name) ?? 0) + 1;
      versions.set(name, version);
      const gone = value === undefined;
      const sealed = seal(key.secret, `noyce-jake-item-v1|${user}|1|1|${hashed}|${version}|${gone ? 1 : 0}`, gone ? '' : JSON.stringify({ name, value }));
      lines.push(`select public.noyce_jake_put('\\x${shown}',${epoch},'${hashed}',${version - 1},1,1,${gone},'\\x${sealed}'${inbox ? `,'${inbox}'` : ''});`);
    }
    await as(user, lines.join('\n'));
  };
  return { user, key, desk, phone, put };
}

function shelf() {
  const it = { rows: new Map(), waiting: new Map(), meta: null };
  return Object.assign(it, {
    load: async () => structuredClone({ meta: it.meta, rows: [...it.rows.values()], waiting: [...it.waiting.values()] }),
    save: async (meta, rows) => { it.meta = structuredClone(meta); for (const row of rows) it.rows.set(row.name, structuredClone(row)); },
    keep: async ({ id, at, message, sent }) => { it.waiting.set(id, structuredClone({ id, at, message, sent })); },
    drop: async (ids) => { for (const id of ids) it.waiting.delete(id); },
    wipe: async (what) => { it.rows.clear(); it.meta = null; if (!what) it.waiting.clear(); },
  });
}
/** The phone's own code, with the account's client and address of the site. */
function phoneOf({ user, key, phone }, more = {}) {
  site.user = user;
  const it = new JakeAccount({ live: () => false, host: () => '', changed: () => {}, shelf: shelf(), keeps: () => true, ownKey: async () => ({ owner: user, id: phone.id, keys: [key], floor: 1, cannot: false, said: null }), ...more });
  const ask = (op, args = {}) => it.command({ type: 'jake', op, ...args }, async () => { throw new Error('Your desktop is offline.'); });
  return { it, ask, texts: async () => (await ask('thread', { since: new Date(0).toISOString() })).messages.map((m) => m.text) };
}
const said = (n) => [`said/s${n}`, { text: `Message ${n}`, at: new Date(Date.UTC(2026, 11, 20) + n * 1000).toISOString() }];
const counted = () => site.asked.map((it) => it.what);

test('the phone reads all pages, then only what is new, and what was deleted goes', async () => {
  const mine = await jake();
  await mine.put(Array.from({ length: 230 }, (_, n) => said(n + 1)));
  const { it, texts } = phoneOf(mine);
  site.asked = [];
  await it.sync();
  assert.deepEqual(await texts(), Array.from({ length: 230 }, (_, n) => `Message ${n + 1}`));
  assert.deepEqual(counted(), ['GET noyce_jake_holder', 'GET noyce_jake_items', 'GET noyce_jake_items', 'GET noyce_jake_holder']);
  site.asked = [];
  await it.sync();
  assert.deepEqual(counted(), ['GET noyce_jake_holder'], 'nothing new is one small read');
  await mine.put([said(231), ['said/s1', undefined]]);
  await it.sync();
  const now = await texts();
  assert.deepEqual([now.length, now[0], now.at(-1)], [230, 'Message 2', 'Message 231']);
});

test('what is written waits in the inbox, sealed, and counts once when the computer took it', async () => {
  const mine = await jake();
  await mine.put([said(1)]);
  const { it, ask, texts } = phoneOf(mine);
  await it.sync();
  const id = randomUUID(), inbox = id.replaceAll('-', '');
  site.asked = [];
  await ask('say', { id, text: 'Buy oat milk' });
  const waiting = `select count(*) from public.noyce_jake_inbox where user_id='${mine.user}' and sealed is not null;`;
  await until('the message', () => psql(waiting) === '1');
  await it.sync();
  // Neither the words nor what proves the key is in an address, and nothing readable is stored.
  assert.equal(site.asked.some((one) => one.url.includes('oat') || /proof|\\x/.test(one.url)), false);
  const row = JSON.parse(psql(`select json_build_object('id',id,'sender',sender,'generation',generation,'format',format,'sealed',encode(sealed,'hex')) from public.noyce_jake_inbox where user_id='${mine.user}';`));
  assert.deepEqual([row.id, row.sender], [inbox, mine.phone.id]);
  const inside = JSON.parse(open(mine.key.secret, `noyce-jake-message-v1|${mine.user}|1|1|${row.id}|${row.sender}`, row.sealed));
  assert.deepEqual([inside.kind, inside.id, inside.text, inside.files], ['say', id, 'Buy oat milk', []]);
  assert.equal((await ask('thread', { since: new Date(0).toISOString() })).messages.at(-1).waits, true);
  // The computer writes the item and takes the message in one step. The phone shows it once.
  await mine.put([[`row/jake_message/${id}`, { id, text: 'Buy oat milk', created_at: inside.at, about: null, error: null }, inbox]]);
  await it.sync();
  assert.deepEqual((await texts()).filter((one) => one === 'Buy oat milk').length, 1);
  assert.equal((await ask('thread')).messages.at(-1).waits, undefined);
  // Sent a second time, as after a broken line: he does not get it twice.
  await ask('say', { id, text: 'Buy oat milk' });
  await it.sync(); await it.sync();
  assert.equal(psql(waiting), '0');
  assert.equal((await texts()).filter((one) => one === 'Buy oat milk').length, 1);
});

test('signed in is not enough: without his key nothing is written, and another account sees nothing', async () => {
  const mine = await jake();
  await mine.put([said(1)]);
  const count = () => psql(`select count(*) from public.noyce_jake_inbox where user_id='${mine.user}';`);
  // A key of its own making: it opens nothing, and the account takes no message from it.
  const thief = phoneOf({ ...mine, key: { ...mine.key, secret: hex(32) } });
  await thief.it.sync();
  await assert.rejects(thief.ask('thread'), /offline/);
  await assert.rejects(thief.ask('say', { id: randomUUID(), text: 'x' }), /offline/);
  assert.equal(count(), '0');
  // Nor when it asks the account by itself, with the id of the phone.
  const wrong = { ...mine.key, secret: hex(32) };
  const forged = await sealMessage(wrong, mine.user, hex(16), mine.phone.id, '{}');
  await assert.rejects(cloudOf(mine.user).send(await proof(wrong, mine.user), forged), { code: 'PT403' });
  assert.equal(count(), '0');
  const other = phoneOf({ ...mine, user: (await jake()).user });
  await other.it.sync();
  await assert.rejects(other.ask('thread'), /offline/);
});

test('before the database step ran, all is as without an account', async () => {
  const mine = await jake();
  psql('drop table public.noyce_jake_items, public.noyce_jake_inbox, public.noyce_jake_keys, public.noyce_jake_closed, public.noyce_jake_holder cascade; notify pgrst;');
  await until('the change', async () => { site.user = mine.user; return (await fetch(`${process.env.NEXT_PUBLIC_SUPABASE_URL}/rest/v1/noyce_jake_holder`)).status === 404; });
  const { it, ask } = phoneOf(mine);
  await it.sync();
  await assert.rejects(ask('thread'), /offline/);
  site.asked = [];
  await it.sync();
  assert.deepEqual(site.asked, [], 'it does not go on asking');
});
