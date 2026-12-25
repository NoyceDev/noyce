// Jake in the account: the migration against a throwaway Postgres and Storage in Docker.
//
//   node --test supabase/tests/jake_account.test.mjs
//
// Starts its own containers on a private network, applies every migration in order, and removes
// the containers, their volumes and the network again, also after a failure. It never connects to
// a Supabase project. Needs Docker and Node 22; images that are missing are pulled by Docker.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';

const POSTGRES = 'public.ecr.aws/supabase/postgres:17.6.1.171';
const STORAGE = 'public.ecr.aws/supabase/storage-api:v1.77.0';
const RUN = `noyce-jake-test-${randomBytes(4).toString('hex')}`;
const DB = `${RUN}-db`;
const FILES = `${RUN}-files`;
const PASSWORD = randomBytes(12).toString('hex');
const SECRET = randomBytes(24).toString('hex');
const BUCKET = 'noyce-jake-files';

const docker = (args, input) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
async function until(what, ready, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(250)) {
    try { const it = await ready(); if (it) return it; } catch { /* not yet */ }
  }
  throw new Error(`waited too long for ${what}`);
}

/** One database connection of its own. `run` answers rows as text and throws what Postgres refused. */
class Session {
  constructor(user = 'postgres') {
    this.child = spawn('docker', ['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'sh', '-c',
      `exec psql -XqAt -v VERBOSITY=verbose -h 127.0.0.1 -U ${user} postgres 2>&1`]);
    this.text = '';
    this.child.stdout.on('data', (it) => { this.text += it; this.heard?.(); });
  }
  /** Sends it without waiting, for what is meant to block. */
  start(sql) {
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
        const error = /ERROR:\s+(\w{5}): (.*)/.exec(said);
        if (error) reject(Object.assign(new Error(error[2]), { code: error[1] })); else resolve(said);
      };
      this.heard();
    });
  }
  run(sql) { return this.start(sql); }
  async pid() { return this.run('select pg_backend_pid();'); }
  close() { this.child.stdin.end('\\q\n'); }
}

let admin;
const open = [];
function session(user) { const it = new Session(user); open.push(it); return it; }
/** A connection the way a signed-in device has one. */
async function signedIn(account) {
  const it = session();
  await it.run(`set statement_timeout='15s'; set idle_in_transaction_session_timeout='15s'; set role authenticated; set request.jwt.claim.sub='${account}'; set request.jwt.claims='{"sub":"${account}","role":"authenticated"}';`);
  return it;
}
async function account() {
  const id = randomUUID();
  await admin.run(`insert into auth.users(id) values ('${id}');`);
  return id;
}

const hex = (bytes) => randomBytes(bytes).toString('hex');
const device = (account, id, kind = 'computer') =>
  `insert into public.noyce_jake_devices(user_id,id,kind,name,public_key) values ('${account}','${id}','${kind}','A ${kind}','${hex(32)}');`;
const bytes = (count, of = '00') => `decode(repeat('${of}',${count}),'hex')`;
const put = (epoch, name, previous, { generation = 1, format = 1, deleted = false, sealed = bytes(40), inbox } = {}) =>
  `select public.noyce_jake_put(${epoch},'${name}',${previous},${generation},${format},${deleted},${sealed}${inbox ? `,'${inbox}'` : ''});`;
const send = (from, id, { generation = 1, sealed = bytes(40) } = {}) =>
  `select public.noyce_jake_send('${from}','${id}',${generation},1,${sealed});`;
const keys = (sender, generation, start, to) =>
  `select public.noyce_jake_put_keys('${sender}',${generation},${start},'${JSON.stringify(Object.fromEntries(to.map((it) => [it, hex(120)])))}');`;
const refused = (promise, message, code = 'PT409') => assert.rejects(promise, { message, code });
const denied = (promise) => assert.rejects(promise, { code: '42501' });

/** An account with two computers and a phone, a first key for all, and Jake on the first computer. */
async function jake() {
  const id = await account();
  const [one, two, phone] = [hex(16), hex(16), hex(16)];
  const s = await signedIn(id);
  await s.run(device(id, one) + device(id, two) + device(id, phone, 'phone'));
  await s.run(keys(one, 1, true, [one, two, phone, 'recovery']));
  assert.equal(await s.run(`select public.noyce_jake_take('${one}',0);`), '1');
  return { id, one, two, phone, s };
}
/** Waits until that connection waits for a lock another one holds. */
const blocked = (pid) => until(`${pid} to wait`, async () =>
  await admin.run(`select 1 from pg_stat_activity where pid=${pid} and wait_event_type='Lock';`) === '1', 10_000);

const token = (sub, role = 'authenticated') => {
  const part = (it) => Buffer.from(JSON.stringify(it)).toString('base64url');
  const body = `${part({ alg: 'HS256', typ: 'JWT' })}.${part({ sub, role, exp: Math.floor(Date.now() / 1000) + 600 })}`;
  return `${body}.${createHmac('sha256', SECRET).update(body).digest('base64url')}`;
};
let storageUrl;
const storage = (method, path, as, { body, headers } = {}) => fetch(`${storageUrl}/object/${path}`, {
  method, body, headers: { Authorization: `Bearer ${token(as)}`, ...(body ? { 'Content-Type': 'application/octet-stream' } : {}), ...headers },
});
const stored = () => docker(['exec', FILES, 'sh', '-c', 'find /var/lib/storage -type f | wc -l']).trim();

before(async () => {
  docker(['network', 'create', RUN]);
  docker(['run', '-d', '--name', DB, '--network', RUN, '-p', '127.0.0.1::5432', '-e', `POSTGRES_PASSWORD=${PASSWORD}`, POSTGRES]);
  // It restarts once while it sets itself up; only the final server listens on TCP.
  await until('Postgres', () => docker(['exec', DB, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
  const root = session('supabase_admin');
  await root.run(`alter user supabase_storage_admin password '${PASSWORD}';`);
  docker(['run', '-d', '--name', FILES, '--network', RUN, '-p', '127.0.0.1::5000',
    '-e', `DATABASE_URL=postgres://supabase_storage_admin:${PASSWORD}@${DB}:5432/postgres`,
    '-e', `AUTH_JWT_SECRET=${SECRET}`, '-e', `PGRST_JWT_SECRET=${SECRET}`,
    '-e', `ANON_KEY=${token('', 'anon')}`, '-e', `SERVICE_KEY=${token('', 'service_role')}`,
    '-e', 'STORAGE_BACKEND=file', '-e', 'FILE_STORAGE_BACKEND_PATH=/var/lib/storage', '-e', 'TENANT_ID=test',
    '-e', 'STORAGE_S3_REGION=local', '-e', 'GLOBAL_S3_BUCKET=test', '-e', 'FILE_SIZE_LIMIT=52428800', STORAGE]);
  storageUrl = `http://${docker(['port', FILES, '5000']).split('\n')[0].trim()}`;
  await until('Storage', async () => (await fetch(`${storageUrl}/status`)).ok);
  admin = session();
  const folder = new URL('../migrations/', import.meta.url);
  for (const file of readdirSync(folder).filter((it) => it.endsWith('.sql')).sort()) {
    docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'],
      readFileSync(new URL(file, folder)));
  }
}, { timeout: 180_000 });

function tidy() {
  for (const it of open.splice(0)) it.close();
  for (const name of [FILES, DB]) try { docker(['rm', '-f', '-v', name]); } catch { /* never started */ }
  try { docker(['network', 'rm', RUN]); } catch { /* never made */ }
}
after(tidy);
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => { tidy(); process.exit(1); });

test('another account and anonymous visitors see and change nothing', async () => {
  const { id, one, two, s } = await jake();
  await s.run(put(1, hex(32), 0));
  await s.run(send(two, hex(16)));
  const other = await signedIn(await account());
  const tables = ['devices', 'keys', 'holder', 'items', 'inbox'];
  for (const table of tables) {
    assert.notEqual(await s.run(`select count(*) from public.noyce_jake_${table};`), '0', table);
    assert.equal(await other.run(`select count(*) from public.noyce_jake_${table};`), '0', table);
  }
  await denied(other.run(device(id, hex(16))));
  await other.run(`delete from public.noyce_jake_devices; update public.noyce_jake_devices set name='x';`);
  assert.equal(await s.run('select count(*), min(name) from public.noyce_jake_devices;'), '3|A computer');
  // Functions act on the caller's own account, whatever ids they are given.
  await refused(other.run(`select public.noyce_jake_take('${one}',1);`), 'not_set_up', 'PT404');
  await refused(other.run(put(1, hex(32), 0)), 'not_set_up', 'PT404');
  await refused(other.run(send(one, hex(16))), 'not_set_up', 'PT404');
  await refused(other.run(keys(one, 2, true, [one])), 'not_set_up', 'PT404');
  await other.run('select public.noyce_jake_release(1);');
  assert.equal(await s.run('select holder, epoch from public.noyce_jake_holder;'), `${one}|1`);

  const anon = session();
  await anon.run('set role anon;');
  for (const table of tables) await denied(anon.run(`select * from public.noyce_jake_${table};`));
  await denied(anon.run(put(1, hex(32), 0)));
  await denied(anon.run(`select public.noyce_jake_take('${one}',1);`));
  await denied(anon.run(send(one, hex(16))));
  await denied(anon.run(keys(one, 2, true, [one])));
  await denied(anon.run('select public.noyce_jake_release(1);'));
  await denied(anon.run('select public.delete_my_account();'));
});

test('row-level security is on, and only functions write what has rules', async () => {
  assert.equal(await admin.run(`select count(*) from pg_class where relname like 'noyce\\_jake\\_%' and relkind='r' and not relrowsecurity;`), '0');
  assert.equal(await admin.run(`select count(*) from pg_class where relname like 'noyce\\_jake\\_%' and relkind='r';`), '5');
  const { id, one, s } = await jake();
  await s.run(put(1, hex(32), 0));
  for (const table of ['keys', 'holder', 'items', 'inbox']) {
    await denied(s.run(`delete from public.noyce_jake_${table};`));
    await denied(s.run(`update public.noyce_jake_${table} set user_id=user_id;`));
    await denied(s.run(`insert into public.noyce_jake_${table}(user_id) values ('${id}');`));
  }
  // A key cannot be swapped under a device that others trust.
  await denied(s.run(`update public.noyce_jake_devices set public_key='${hex(32)}';`));
  await denied(s.run(`update public.noyce_jake_devices set id='${hex(16)}';`));
  await s.run(`update public.noyce_jake_devices set name='Laptop', state='approved' where id='${one}';`);
  // Every function sees names in full and none can be called without signing in.
  assert.equal(await admin.run(`select count(*) from pg_proc where proname like 'noyce\\_jake\\_%' and (proconfig is null or not proconfig::text like '%search_path=%');`), '0');
  assert.equal(await admin.run(`select count(*) from pg_proc where proname like 'noyce\\_jake\\_%' and has_function_privilege('anon',oid,'execute');`), '0');
});

test('a write needs the current epoch and the version before it', async () => {
  const { one, two, phone, s } = await jake();
  const name = hex(32);
  assert.equal(await s.run(put(1, name, 0)), '1');
  await refused(s.run(put(1, name, 0)), 'wrong_version');
  await refused(s.run(put(1, name, 2)), 'wrong_version');
  await refused(s.run(put(1, name, 'null')), 'wrong_version');
  await refused(s.run(put(1, hex(32), 1)), 'wrong_version');
  assert.equal(await s.run(put(1, name, 1, { deleted: true, sealed: bytes(32) })), '2');
  assert.equal(await s.run('select version, epoch, position, deleted, octet_length(sealed) from public.noyce_jake_items;'), '2|1|2|t|32');

  await refused(s.run(`select public.noyce_jake_take('${phone}',1);`), 'not_a_computer', 'PT404');
  await refused(s.run(`select public.noyce_jake_take('${hex(16)}',1);`), 'not_a_computer', 'PT404');
  assert.equal(await s.run(`select public.noyce_jake_take('${two}',1);`), '2');
  for (const epoch of [1, 3, 0, 'null']) await refused(s.run(put(epoch, name, 2)), 'old_epoch');
  await refused(s.run(`select public.noyce_jake_take('${one}',1);`), 'old_epoch');
  assert.equal(await s.run(put(2, name, 2)), '3');

  // Given back: the late write of the one that left is refused, also before the next one takes him.
  await s.run('select public.noyce_jake_release(1);');
  assert.equal(await s.run('select holder from public.noyce_jake_holder;'), two);
  await s.run('select public.noyce_jake_release(2);');
  await refused(s.run(put(2, name, 3)), 'old_epoch');
  assert.equal(await s.run(`select public.noyce_jake_take('${one}',2);`), '3');
});

test('a refused write changes nothing', async () => {
  const { s } = await jake();
  await s.run(put(1, hex(32), 0));
  const before = await s.run('select * from public.noyce_jake_holder;');
  await refused(s.run(put(1, hex(32), 0, { inbox: hex(16) })), 'already_taken');
  assert.equal(await s.run('select * from public.noyce_jake_holder;'), before);
  assert.equal(await s.run('select count(*) from public.noyce_jake_items;'), '1');
});

test('two computers take Jake at once and exactly one wins', async () => {
  const { id, one, two } = await jake();
  const [a, b] = [await signedIn(id), await signedIn(id)];
  // Held open, so the second really arrives before the first is done.
  await a.run('begin;');
  assert.equal(await a.run(`select public.noyce_jake_take('${one}',1);`), '2');
  const second = b.start(`select public.noyce_jake_take('${two}',1);`).then(() => 'won', (it) => it.message);
  await blocked(await (async () => admin.run(`select pid from pg_stat_activity where query like '%${two}%' and pid<>pg_backend_pid() and state='active';`))());
  await a.run('commit;');
  assert.equal(await second, 'old_epoch');
  // And without help, many times.
  for (let epoch = 2; epoch < 22; epoch++) {
    const all = await Promise.allSettled([a.run(`select public.noyce_jake_take('${one}',${epoch});`), b.run(`select public.noyce_jake_take('${two}',${epoch});`)]);
    const won = all.findIndex((it) => it.status === 'fulfilled');
    assert.deepEqual(all.map((it) => it.status).sort(), ['fulfilled', 'rejected']);
    assert.equal(await a.run('select holder, epoch from public.noyce_jake_holder;'), `${[one, two][won]}|${epoch + 1}`);
  }
});

test('a write that is under way and a computer taking him cannot both go through', async () => {
  const { id, two, s } = await jake();
  const [a, b] = [await signedIn(id), await signedIn(id)];
  await a.run('begin;');
  await a.run(`select public.noyce_jake_take('${two}',1);`);
  const pid = await b.pid();
  const late = b.start(put(1, hex(32), 0)).then(() => 'written', (it) => it.message);
  await blocked(pid);
  await a.run('commit;');
  assert.equal(await late, 'old_epoch');
  assert.equal(await s.run('select count(*) from public.noyce_jake_items;'), '0');
});

test('a reader never misses a write that commits late', async () => {
  const { id, s } = await jake();
  const [slow, fast] = [await signedIn(id), await signedIn(id)];
  const [first, second] = [hex(32), hex(32)];
  await slow.run('begin;');
  assert.equal(await slow.run(put(1, first, 0)), '1');
  const pid = await fast.pid();
  const later = fast.start(put(1, second, 0));
  // The second write waits for the first. Were it to finish now, a reader would go on from
  // position 2 and never see position 1.
  await blocked(pid);
  assert.equal(await s.run('select count(*) from public.noyce_jake_items where position>0;'), '0');
  await slow.run('commit;');
  assert.equal(await later, '2');
  assert.equal(await s.run('select name, position from public.noyce_jake_items where position>0 order by position;'), `${first}|1\n${second}|2`);

  // Four writers and a reader that goes on from the last position it saw, all at once.
  const writers = await Promise.all([1, 2, 3, 4].map(() => signedIn(id)));
  const names = Array.from({ length: 80 }, () => hex(32));
  let writing = true;
  const seen = [];
  const reads = (async () => {
    let from = 2;
    for (let last = false; ; last = !writing) {
      const rows = await s.run(`select position, name from public.noyce_jake_items where position>${from} order by position limit 7;`);
      for (const row of rows ? rows.split('\n') : []) { const [at, name] = row.split('|'); assert.equal(Number(at), from + 1); from = Number(at); seen.push(name); }
      if (last && !rows) return;
    }
  })();
  const writes = Promise.all(writers.map(async (it, at) => {
    for (let n = at; n < names.length; n += 4) await it.run(`begin; ${put(1, names[n], 0)} select pg_sleep(0.005); commit;`);
  })).finally(() => { writing = false; });
  await Promise.all([writes, reads]);
  assert.deepEqual(seen.sort(), names.sort());
});

test('what a newer Noyce wrote is not written over by an older one', async () => {
  const { s } = await jake();
  const name = hex(32);
  await s.run(put(1, name, 0, { format: 2 }));
  await refused(s.run(put(1, name, 1, { format: 1 })), 'newer_format');
  await refused(s.run(put(1, name, 1, { format: 1, deleted: true, sealed: bytes(32) })), 'newer_format');
  assert.equal(await s.run(put(1, name, 1, { format: 3 })), '2');
});

test('a message counts once, and is taken together with the item it becomes', async () => {
  const { phone, s } = await jake();
  const [message, name] = [hex(16), hex(32)];
  assert.equal(await s.run(send(phone, message)), 't');
  assert.equal(await s.run(send(phone, message)), 'f');
  assert.equal(await s.run('select count(*) from public.noyce_jake_inbox where taken_at is null;'), '1');
  await s.run(put(1, name, 0, { inbox: message }));
  assert.equal(await s.run('select taken_at is not null, sealed is null from public.noyce_jake_inbox;'), 't|t');
  // Sent again after it was taken, and taken by a second writer.
  assert.equal(await s.run(send(phone, message)), 'f');
  assert.equal(await s.run('select count(*) from public.noyce_jake_inbox where taken_at is null;'), '0');
  await refused(s.run(put(1, name, 1, { inbox: message })), 'already_taken');
  assert.equal(await s.run('select version from public.noyce_jake_items;'), '1');
  await refused(s.run(send(hex(16), hex(16))), 'unknown_device', 'PT404');
});

test('a key generation starts once, and its keys are never replaced', async () => {
  const { id, one, two, phone, s } = await jake();
  await refused(s.run(keys(one, 1, true, [one])), 'old_generation');
  await refused(s.run(keys(one, 3, true, [one])), 'old_generation');
  await refused(s.run(keys(one, 2, false, [one])), 'old_generation');
  await refused(s.run(keys(one, 1, false, [two])), 'already_sealed');
  await refused(s.run(keys(hex(16), 1, false, [two])), 'unknown_device', 'PT404');
  await assert.rejects(s.run(keys(one, 1, false, [hex(16)])), { code: '23503' });
  // A device that is added gets the key that is in use. A new recovery code replaces the old one.
  const added = hex(16);
  await s.run(device(id, added, 'browser') + keys(two, 1, false, [added, 'recovery']));
  assert.equal(await s.run(`select count(*), count(*) filter (where sender is null) from public.noyce_jake_keys;`), '5|1');

  // Two devices start the next generation at once, each with its own key.
  const [a, b] = [await signedIn(id), await signedIn(id)];
  const both = await Promise.allSettled([a.run(keys(one, 2, true, [one, two])), b.run(keys(phone, 2, true, [phone]))]);
  assert.deepEqual(both.map((it) => it.status).sort(), ['fulfilled', 'rejected']);
  assert.equal(await s.run('select count(distinct sender) from public.noyce_jake_keys where generation=2;'), '1');
  // From here on nothing is written with the key a removed device knows.
  await refused(s.run(put(1, hex(32), 0, { generation: 1 })), 'old_generation');
  await refused(s.run(send(phone, hex(16), { generation: 1 })), 'old_generation');
  await s.run(put(1, hex(32), 0, { generation: 2 }));
});

test('removing a device removes its keys and stops it from writing', async () => {
  const { id, one, two, s } = await jake();
  await s.run(`delete from public.noyce_jake_devices where id='${two}';`);
  assert.equal(await s.run(`select count(*), count(*) filter (where recipient='${two}') from public.noyce_jake_keys;`), '3|0');
  assert.equal(await s.run('select holder, epoch from public.noyce_jake_holder;'), `${one}|1`);
  await s.run(`delete from public.noyce_jake_devices where id='${one}';`);
  assert.equal(await s.run('select holder is null, epoch from public.noyce_jake_holder;'), 't|2');
  await refused(s.run(put(1, hex(32), 0)), 'old_epoch');
  await refused(s.run(`select public.noyce_jake_take('${one}',2);`), 'not_a_computer', 'PT404');

  // Removed at the moment it takes him.
  const three = hex(16);
  await s.run(device(id, three));
  const [a, b] = [await signedIn(id), await signedIn(id)];
  await a.run('begin;');
  await a.run(`select public.noyce_jake_take('${three}',2);`);
  const pid = await b.pid();
  const gone = b.start(`delete from public.noyce_jake_devices where id='${three}';`);
  await blocked(pid);
  await a.run('commit;');
  await gone;
  assert.equal(await s.run('select holder is null, epoch from public.noyce_jake_holder;'), 't|4');
});

test('sizes and counts have limits', async () => {
  const { id, one, s } = await jake();
  const item = 256 * 1024 + 32;
  await s.run(put(1, hex(32), 0, { sealed: bytes(item) }));
  await assert.rejects(s.run(put(1, hex(32), 0, { sealed: bytes(item + 1) })), { code: '23514' });
  await assert.rejects(s.run(put(1, hex(32), 0, { sealed: bytes(31) })), { code: '23514' });
  await assert.rejects(s.run(put(1, 'Shopping', 0)), { code: '23514' });
  await assert.rejects(s.run(send(one, hex(16), { sealed: bytes(64 * 1024 + 33) })), { code: '23514' });
  assert.equal(await s.run('select items, bytes from public.noyce_jake_holder;'), `1|${item}`);
  // A smaller version gives the space back.
  const name = await s.run('select name from public.noyce_jake_items;');
  await s.run(put(1, name, 1, { deleted: true, sealed: bytes(32) }));
  assert.equal(await s.run('select items, bytes from public.noyce_jake_holder;'), '1|32');

  // Full, told by the counters: nothing new, but what is there can still be changed and deleted.
  await admin.run(`update public.noyce_jake_holder set items=50000 where user_id='${id}';`);
  await refused(s.run(put(1, hex(32), 0)), 'full', 'PT413');
  await s.run(put(1, name, 2, { sealed: bytes(5000) }));
  await admin.run(`update public.noyce_jake_holder set items=1, bytes=${64 * 1024 * 1024} where user_id='${id}';`);
  await refused(s.run(put(1, hex(32), 0)), 'full', 'PT413');
  await s.run(put(1, name, 3, { deleted: true, sealed: bytes(32) }));

  const many = Array.from({ length: 1000 }, () => `perform public.noyce_jake_send('${one}','${hex(16)}',1,1,${bytes(40)});`).join('');
  await s.run(`do $$ begin ${many} end $$;`);
  await refused(s.run(send(one, hex(16))), 'full', 'PT413');
  // A message that did arrive is still answered, so its sender stops trying.
  assert.equal(await s.run(send(one, await s.run('select id from public.noyce_jake_inbox limit 1;'))), 'f');

  for (let n = 3; n < 32; n++) await s.run(device(id, hex(16)));
  await refused(s.run(device(id, hex(16))), 'full', 'PT413');
});

test('files are private, never changed and limited', async () => {
  const { id, s } = await jake();
  const path = `${BUCKET}/${id}/${hex(16)}`;
  const body = randomBytes(1000);
  assert.equal((await storage('POST', path, id, { body })).status, 200);
  const read = await storage('GET', `authenticated/${path}`, id);
  assert.deepEqual(Buffer.from(await read.arrayBuffer()), body);
  const stranger = await account();
  assert.notEqual((await storage('GET', `authenticated/${path}`, stranger)).status, 200);
  assert.notEqual((await storage('DELETE', path, stranger)).status, 200);
  assert.notEqual((await fetch(`${storageUrl}/object/public/${path}`)).status, 200);
  // Not written over, not under another account or another kind of name, not by an account without devices.
  const not = async (path, as, body) => assert.notEqual((await storage('POST', path, as, { body, headers: { 'x-upsert': 'true' } })).status, 200, path);
  await not(path, id, randomBytes(10));
  await not(`${BUCKET}/${id}/${hex(16)}`, stranger, body);
  await not(`${BUCKET}/${stranger}/${hex(16)}`, stranger, body);
  await not(`${BUCKET}/${id}/notes.txt`, id, body);
  await not(`${BUCKET}/${id}/${hex(16)}/${hex(16)}`, id, body);
  const most = 15 * 1024 * 1024 + 32;
  await not(`${BUCKET}/${id}/${hex(16)}`, id, randomBytes(most + 1));
  const largest = `${BUCKET}/${id}/${hex(16)}`;
  assert.equal((await storage('POST', largest, id, { body: randomBytes(most) })).status, 200);
  assert.equal((await storage('DELETE', largest, id)).status, 200);
  assert.deepEqual(Buffer.from(await (await storage('GET', `authenticated/${path}`, id)).arrayBuffer()), body);
  // The total: rows as Storage would have written them.
  await admin.run(`insert into storage.objects(bucket_id,name,metadata) select '${BUCKET}','${id}/'||md5(n::text),'{"size":15728640}' from generate_series(1,20) n;`);
  await not(`${BUCKET}/${id}/${hex(16)}`, id, body);
  assert.equal(await s.run(`select count(*) from storage.objects where bucket_id='${BUCKET}';`), '21');
});

test('deleting the account leaves no row, files included, and nobody else loses any', async () => {
  const mine = await jake();
  const theirs = await jake();
  const bodies = [mine, theirs].map(async ({ id, phone, s }) => {
    await s.run(put(1, hex(32), 0));
    await s.run(send(phone, hex(16)));
    await s.run(`insert into public.spawnt_desktops(user_id,id) values ('${id}','${hex(16)}');
      insert into public.spawnt_device_requests(user_id,desktop_id,id,public_key,name) select user_id,id,'${hex(16)}','${hex(32)}','Phone' from public.spawnt_desktops;
      insert into public.noyce_credential_hosts(user_id,id,public_key) select user_id,id,'${hex(32)}' from public.spawnt_desktops;
      insert into public.noyce_credential_items(user_id,item,version,source_id) select user_id,'codex',1,id from public.spawnt_desktops;
      insert into public.gnomcode_push_subscription(user_id,endpoint,subscription) values ('${id}','https://push.example/a','{}');
      insert into public.gnomcode_push_delivery(user_id,event_id) values ('${id}','e');
      insert into public.gnomcode_session_meta(user_id,session_id,agent,surface,project_name,started_at,last_event_at) values ('${id}','s','codex','cli','p',now(),now());
      insert into public.gnomcode_usage_record(user_id,dedup_key,session_id,"timestamp",model,cost_basis,pricing_version) values ('${id}','k','s',now(),'m','exact','1');`);
    assert.equal((await storage('POST', `${BUCKET}/${id}/${hex(16)}`, id, { body: randomBytes(100) })).status, 200);
  });
  await Promise.all(bodies);
  // Every table in public that has an owner, so one that is added later is not forgotten here.
  const tables = (await admin.run(`select table_name from information_schema.columns where table_schema='public' and column_name='user_id' order by 1;`)).split('\n');
  assert.equal(tables.length, 13);
  const rows = async (id) => (await admin.run(`${tables.map((it) => `select '${it}', count(*) from public.${it} where user_id='${id}'`).join(' union all ')}
    union all select 'files', count(*) from storage.objects where name like '${id}/%' union all select 'users', count(*) from auth.users where id='${id}' order by 1;`))
    .split('\n').map((it) => it.split('|')).map(([name, count]) => [name, Number(count)]);
  const kept = await rows(theirs.id);
  assert.ok(kept.every(([, count]) => count > 0), JSON.stringify(kept));
  const files = stored();
  await mine.s.run('select public.delete_my_account();');
  assert.deepEqual((await rows(mine.id)).filter(([, count]) => count > 0), []);
  assert.deepEqual(await rows(theirs.id), kept);
  // SQL cannot reach the store behind Storage: the sealed bytes stay there, without a name. Whoever
  // deletes the account has to delete the files through the Storage API first.
  assert.equal(stored(), files);
  const [file] = (await admin.run(`select name from storage.objects where name like '${theirs.id}/%';`)).split('\n');
  assert.equal((await storage('DELETE', `${BUCKET}/${file}`, theirs.id)).status, 200);
  assert.ok(Number(stored()) < Number(files));
  // A sign-in that has not run out yet puts nothing back.
  await assert.rejects(mine.s.run(device(mine.id, hex(16))), { code: '23503' });
  assert.notEqual((await storage('POST', `${BUCKET}/${mine.id}/${hex(16)}`, mine.id, { body: randomBytes(10) })).status, 200);
  // The rest of Storage is still protected from being deleted by accident.
  await denied(theirs.s.run('delete from storage.objects;'));
});

test('the migration can be run twice and the older checks still pass', async () => {
  const { s } = await jake();
  await s.run(put(1, hex(32), 0));
  const run = (sql) => docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq1', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], sql);
  const [file] = readdirSync(new URL('../migrations/', import.meta.url)).filter((it) => it.endsWith('_jake_in_the_account.sql'));
  run(readFileSync(new URL(`../migrations/${file}`, import.meta.url)));
  assert.equal(await s.run('select count(*) from public.noyce_jake_items;'), '1');
  run(readFileSync(new URL('account_devices.sql', import.meta.url)));
  run(readFileSync(new URL('notifications.sql', import.meta.url)));
});
