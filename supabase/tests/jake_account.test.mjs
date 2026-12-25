// Jake in the account: the migration against a throwaway Postgres in Docker.
//
//   node --test supabase/tests/jake_account.test.mjs
//
// Starts its own container on a random local port, applies every migration in order, and removes
// the container and its volumes again, also after a failure. It never connects to a Supabase
// project. Needs Docker and Node 22; the image is pulled by Docker when it is missing.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';

const POSTGRES = 'public.ecr.aws/supabase/postgres:17.6.1.171';
const DB = `noyce-jake-test-${randomBytes(4).toString('hex')}`;
const PASSWORD = randomBytes(12).toString('hex');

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
  constructor() {
    this.child = spawn('docker', ['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'sh', '-c',
      `exec psql -XqAt -v VERBOSITY=verbose -h 127.0.0.1 -U postgres postgres 2>&1`]);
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
function session() { const it = new Session(); open.push(it); return it; }
/** A connection the way a signed-in device has one. */
async function signedIn(account) {
  const it = session();
  const signIn = randomUUID();
  await admin.run(`insert into auth.sessions(id,user_id) values ('${signIn}','${account}');`);
  await it.run(`set statement_timeout='15s'; set idle_in_transaction_session_timeout='15s'; set role authenticated; set request.jwt.claim.sub='${account}'; set request.jwt.claims='{"sub":"${account}","role":"authenticated","session_id":"${signIn}"}';`);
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

before(async () => {
  docker(['run', '-d', '--name', DB, '-p', '127.0.0.1::5432', '-e', `POSTGRES_PASSWORD=${PASSWORD}`, POSTGRES]);
  // It restarts once while it sets itself up; only the final server listens on TCP.
  await until('Postgres', () => docker(['exec', DB, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
  // The sign-in service makes these; `lost_device.test.mjs` runs with the real one.
  docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'supabase_admin', 'postgres'],
    `create table if not exists auth.sessions (id uuid primary key, user_id uuid not null references auth.users(id) on delete cascade, created_at timestamptz default now(), user_agent text);
     grant all on auth.sessions to postgres;`);
  admin = session();
  const folder = new URL('../migrations/', import.meta.url);
  for (const file of readdirSync(folder).filter((it) => it.endsWith('.sql')).sort()) {
    docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'],
      readFileSync(new URL(file, folder)));
  }
}, { timeout: 180_000 });

function tidy() {
  for (const it of open.splice(0)) it.close();
  try { docker(['rm', '-f', '-v', DB]); } catch { /* never started */ }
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

test('nothing here can hold a file', async () => {
  assert.equal(await admin.run("select count(*) from pg_policies where schemaname='storage';"), '0');
  // Every column without a fixed shape is sealed bytes, and those have limits (tested below).
  assert.equal(await admin.run(`select string_agg(table_name||'.'||column_name, ',' order by table_name) from information_schema.columns
    where table_schema='public' and table_name like 'noyce\\_jake\\_%' and data_type in ('bytea','json','jsonb');`),
    'noyce_jake_holder.roster,noyce_jake_holder.farewell,noyce_jake_inbox.sealed,noyce_jake_items.sealed,noyce_jake_keys.sealed');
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
  assert.equal(await s.run('select items, gone, bytes from public.noyce_jake_holder;'), '0|1|32');

  // Full, told by the counters: nothing new, but what is there can still be changed and deleted.
  await admin.run(`update public.noyce_jake_holder set items=50000 where user_id='${id}';`);
  await refused(s.run(put(1, hex(32), 0)), 'full', 'PT413');
  await admin.run(`update public.noyce_jake_holder set items=1 where user_id='${id}';`);
  await s.run(put(1, name, 2, { sealed: bytes(5000) }));
  await admin.run(`update public.noyce_jake_holder set bytes=${64 * 1024 * 1024} where user_id='${id}';`);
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

test('deleted items make room, and are cleared away without coming back', async () => {
  const { id, s } = await jake();
  const old = hex(32), kept = hex(32);
  await s.run(put(1, old, 0));
  await s.run(put(1, old, 1, { deleted: true, sealed: bytes(32) }));
  await s.run(put(1, kept, 0));
  assert.equal(await s.run('select items, gone, bytes, swept from public.noyce_jake_holder;'), '1|1|72|0');
  // Full of items that exist: one that is deleted makes room for one.
  await admin.run(`update public.noyce_jake_holder set items=50000 where user_id='${id}';`);
  await refused(s.run(put(1, hex(32), 0)), 'full', 'PT413');
  await refused(s.run(put(1, old, 2)), 'full', 'PT413');
  await s.run(put(1, kept, 1, { deleted: true, sealed: bytes(32) }));
  await s.run(put(1, kept, 2));
  assert.equal(await s.run('select items, gone from public.noyce_jake_holder;'), '50000|1');

  // Years of deleted messages: the 20,001st clears away the oldest half.
  await admin.run(`insert into public.noyce_jake_items(user_id,name,version,generation,format,epoch,position,deleted,sealed)
      select '${id}', md5(n::text)||md5(n::text), 2, 1, 1, 1, 100+n, true, ${bytes(32)} from generate_series(1,19999) n;
    update public.noyce_jake_holder set position=20099, items=1, gone=20000, bytes=20000*32+40 where user_id='${id}';`);
  const last = hex(32);
  await s.run(put(1, last, 0));
  assert.equal(await s.run('select count(*) from public.noyce_jake_items where deleted;'), '20000');
  await s.run(put(1, last, 1, { deleted: true, sealed: bytes(32) }));
  assert.equal(await s.run(`select items, gone, bytes, swept from public.noyce_jake_holder;`), `1|10001|${10001 * 32 + 40}|10099`);
  assert.equal(await s.run(`select count(*) filter (where not deleted), count(*) filter (where deleted), min(position) filter (where deleted), sum(octet_length(sealed)) from public.noyce_jake_items;`), `1|10001|10100|${10001 * 32 + 40}`);
  // A computer that was off since before the deletion still has the item. It cannot write it back,
  // and `swept` tells it that it missed deletions.
  assert.equal(await s.run(`select count(*) from public.noyce_jake_items where name='${old}';`), '0');
  await refused(s.run(put(1, old, 1)), 'wrong_version');
  await refused(s.run(put(1, old, 2)), 'wrong_version');
});

test('deleting the account leaves no row, and nobody else loses any', async () => {
  const mine = await jake();
  const theirs = await jake();
  await Promise.all([mine, theirs].map(async ({ id, phone, s }) => {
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
  }));
  // Every table in public that has an owner, so one that is added later is not forgotten here.
  const tables = (await admin.run(`select table_name from information_schema.columns where table_schema='public' and column_name='user_id' order by 1;`)).split('\n');
  assert.equal(tables.length, 13);
  const rows = async (id) => (await admin.run(`${tables.map((it) => `select '${it}', count(*) from public.${it} where user_id='${id}'`).join(' union all ')}
    union all select 'users', count(*) from auth.users where id='${id}' order by 1;`))
    .split('\n').map((it) => it.split('|')).map(([name, count]) => [name, Number(count)]);
  const kept = await rows(theirs.id);
  assert.ok(kept.every(([, count]) => count > 0), JSON.stringify(kept));
  await mine.s.run('select public.delete_my_account();');
  assert.deepEqual((await rows(mine.id)).filter(([, count]) => count > 0), []);
  assert.deepEqual(await rows(theirs.id), kept);
  // A sign-in that has not run out yet puts nothing back.
  await assert.rejects(mine.s.run(device(mine.id, hex(16))), { code: '23503' });
});

const roster = (previous, { generation = 1, format = 1, sealed = bytes(60) } = {}) =>
  `select public.noyce_jake_put_roster(${previous},${generation},${format},${sealed});`;
const remove = (sender, gone, generation, to, previous = 0, { format = 1, sealed = bytes(60), recovery = {} } = {}) =>
  `select public.noyce_jake_remove('${sender}','${gone}',${generation},'${JSON.stringify(Object.fromEntries(to.map((it) => [it, hex(120)])))}','${JSON.stringify(recovery)}',${previous},${format},${sealed});`;

test('a waiting device lists its tag once, and what answers it cannot change its key', async () => {
  const { id, one, s } = await jake();
  const [fresh, tag, answer] = [hex(16), hex(32), hex(32)];
  await s.run(`insert into public.noyce_jake_devices(user_id,id,kind,name,public_key,tag) values ('${id}','${fresh}','computer','New','${hex(32)}','${tag}');`);
  assert.equal(await s.run(`select state, tag, answer is null from public.noyce_jake_devices where id='${fresh}';`), `waiting|${tag}|t`);
  // A new code is a new row: the tag and the key it was made for are never changed in place.
  await denied(s.run(`update public.noyce_jake_devices set tag='${hex(32)}' where id='${fresh}';`));
  await denied(s.run(`update public.noyce_jake_devices set public_key='${hex(32)}' where id='${fresh}';`));
  await s.run(`update public.noyce_jake_devices set answer='${answer}', answered_by='${one}', answered_generation=1, state='approved' where id='${fresh}';`);
  assert.equal(await s.run(`select state, answer, answered_by, answered_generation from public.noyce_jake_devices where id='${fresh}';`), `approved|${answer}|${one}|1`);
  // Only what a keyed hash, an id and a generation look like.
  for (const bad of [`tag='${hex(16)}'`, `answer='${hex(32).toUpperCase()}'`, `answer='the code'`, `answered_by='laptop'`, `answered_generation=0`]) {
    const sql = bad.startsWith('tag')
      ? `insert into public.noyce_jake_devices(user_id,id,kind,name,public_key,tag) values ('${id}','${hex(16)}','phone','P','${hex(32)}','${hex(16)}');`
      : `update public.noyce_jake_devices set ${bad} where id='${fresh}';`;
    await assert.rejects(s.run(sql), { code: '23514' }, bad);
  }
  const other = await signedIn(await account());
  await other.run(`update public.noyce_jake_devices set answer='${hex(32)}';`);
  assert.equal(await s.run(`select answer from public.noyce_jake_devices where id='${fresh}';`), answer);
});

test('the list of devices is written one version at a time, with the current key generation', async () => {
  const { one, two, phone, s } = await jake();
  const row = () => s.run('select roster_version, roster_generation, roster_format, octet_length(roster) from public.noyce_jake_holder;');
  assert.equal(await row(), '0|0|0|');
  await s.run(roster(0));
  assert.equal(await row(), '1|1|1|60');
  // Two approved devices change it at once: one of them reads again.
  await refused(s.run(roster(0)), 'wrong_version');
  await refused(s.run(roster(2)), 'wrong_version');
  // It does not need Jake: the computer that has him, another one and a phone all write it.
  await s.run('select public.noyce_jake_release(1);');
  await s.run(roster(1, { sealed: bytes(80) }));
  assert.equal(await row(), '2|1|1|80');
  // Not with an older key, and not with one that has not begun.
  await refused(s.run(roster(2, { generation: 2 })), 'old_generation');
  await s.run(keys(one, 2, true, [one, two, phone]));
  await refused(s.run(roster(2)), 'old_generation');
  await s.run(roster(2, { generation: 2, format: 2 }));
  assert.equal(await row(), '3|2|2|60');
  // What a newer Noyce wrote stays.
  await refused(s.run(roster(3, { generation: 2 })), 'newer_format');
  await refused(s.run(roster(3, { generation: 2, format: 0 })), 'newer_format');
  await assert.rejects(s.run(roster(3, { generation: 2, format: 2, sealed: bytes(31) })), { code: '23514' });
  await assert.rejects(s.run(roster(3, { generation: 2, format: 2, sealed: bytes(32801) })), { code: '23514' });
  await s.run(roster(3, { generation: 2, format: 2, sealed: bytes(32800) }));
  assert.equal(await row(), '4|2|2|32800');
  // The row itself is written by nobody.
  await denied(s.run(`update public.noyce_jake_holder set roster=${bytes(60)}, roster_version=9;`));
  const other = await signedIn(await account());
  await refused(other.run(roster(0)), 'not_set_up', 'PT404');
  const anon = session();
  await anon.run('set role anon;');
  await denied(anon.run(roster(4, { generation: 2, format: 2 })));
  await denied(anon.run(remove(one, two, 3, [one])));
  await denied(anon.run('select public.noyce_jake_start_over();'));
  assert.equal(await row(), '4|2|2|32800');
});

test('a device is removed, and the next key generation begins with its list in one step', async () => {
  const { one, two, phone, s } = await jake();
  const state = () => s.run(`select h.generation, h.holder, h.epoch, (select count(*) from public.noyce_jake_devices), (select count(*) from public.noyce_jake_keys where generation=2), (select count(*) from public.noyce_jake_keys where recipient='${two}'), h.roster_version, h.roster_generation, octet_length(h.roster), h.farewell_version, h.farewell_generation, octet_length(h.farewell) from public.noyce_jake_holder h;`);
  await s.run(roster(0, { sealed: bytes(70) }));
  const before = `1|${one}|1|3|0|1|1|1|70|0|0|`;
  assert.equal(await state(), before);
  // Nothing happens when a part of it is refused: the device stays, no generation began and the
  // list is the one from before.
  await refused(s.run(remove(one, hex(16), 2, [one, phone], 1)), 'unknown_device', 'PT404');
  await refused(s.run(remove(one, two, 2, [one, two, phone], 1)), 'sealed_for_removed');
  await refused(s.run(remove(one, two, 3, [one, phone], 1)), 'old_generation');
  await refused(s.run(remove(hex(16), two, 2, [one, phone], 1)), 'unknown_device', 'PT404');
  await refused(s.run(remove(one, two, 2, [one, phone], 0)), 'wrong_version');
  await refused(s.run(remove(one, two, 2, [one, phone], 1, { format: 0 })), 'newer_format');
  await assert.rejects(s.run(remove(one, two, 2, [one, hex(16)], 1)), { code: '23503' });
  await assert.rejects(s.run(remove(one, two, 2, [one, phone], 1, { sealed: bytes(31) })), { code: '23514' });
  // A recovery copy only for a generation that has begun.
  const copy = () => s.run(`select encode(sealed,'hex') from public.noyce_jake_keys where generation=1 and recipient='recovery';`);
  const [old, fresh] = [await copy(), hex(90)];
  for (const bad of [{ 2: fresh }, { 0: fresh }, { one: fresh }, { '-1': fresh }]) {
    await refused(s.run(remove(one, two, 2, [one, phone], 1, { recovery: bad })), 'old_generation');
  }
  assert.equal(await state(), before);
  assert.equal(await copy(), old);
  await s.run(remove(one, two, 2, [one, phone, 'recovery'], 1, { recovery: { 1: fresh } }));
  // The new list is of the new generation. The one before it stays for a device that was off,
  // and the old recovery code opens nothing that is still read.
  assert.equal(await state(), `2|${one}|1|2|3|0|2|2|60|1|1|70`);
  assert.equal(await copy(), fresh);
  // What the removed device still has is of no use here.
  await refused(s.run(put(1, hex(32), 0)), 'old_generation');
  await refused(s.run(roster(2)), 'old_generation');
  await refused(s.run(send(two, hex(16), { generation: 2 })), 'unknown_device', 'PT404');
  await refused(s.run(keys(two, 2, false, [phone])), 'unknown_device', 'PT404');
  // Twice is once: the second time there is no such device.
  await refused(s.run(remove(one, two, 3, [one, phone], 2)), 'unknown_device', 'PT404');
  // A device removes itself, and the one that has Jake loses him with it.
  await s.run(remove(one, one, 3, [phone], 2, { sealed: bytes(64) }));
  assert.equal(await state(), `3||2|1|2|0|3|3|64|2|2|60`);
  assert.equal(await s.run(`select count(*) from public.noyce_jake_keys where generation=3;`), '1');
  // Starting over leaves neither list.
  await s.run('select public.noyce_jake_start_over();');
  assert.equal(await s.run('select generation, roster_version, roster is null, farewell_version, farewell is null from public.noyce_jake_holder;'), '4|0|t|0|t');
});

test('starting over deletes Jake and nothing else, and no number is given out twice', async () => {
  const mine = await jake();
  const theirs = await jake();
  for (const { id, phone, s } of [mine, theirs]) {
    await s.run(put(1, hex(32), 0) + send(phone, hex(16)) + roster(0));
    await s.run(`insert into public.spawnt_desktops(user_id,id) values ('${id}','${hex(16)}');
      insert into public.noyce_credential_hosts(user_id,id,public_key) select user_id,id,'${hex(32)}' from public.spawnt_desktops where user_id='${id}';`);
  }
  const tables = ['noyce_jake_devices', 'noyce_jake_keys', 'noyce_jake_items', 'noyce_jake_inbox', 'noyce_jake_holder', 'spawnt_desktops', 'noyce_credential_hosts'];
  const count = (id) => admin.run(`select concat_ws('|', ${tables.map((it) => `(select count(*) from public.${it} where user_id='${id}')`).join(', ')}, (select count(*) from auth.users where id='${id}'));`);
  assert.equal(await count(mine.id), '3|4|1|1|1|1|1|1');
  await mine.s.run('select public.noyce_jake_start_over();');
  assert.equal(await count(mine.id), '0|0|0|0|1|1|1|1');
  assert.equal(await count(theirs.id), '3|4|1|1|1|1|1|1');
  // The counters went on, so the computer that had him cannot write with what it still holds, and
  // the generation whose key a lost device has is no longer the current one.
  assert.equal(await mine.s.run('select holder, epoch, generation, position, swept, items, bytes, roster_version, roster is null from public.noyce_jake_holder;'), '|3|2|1|1|0|0|0|t');
  await mine.s.run(device(mine.id, mine.one));
  await refused(mine.s.run(put(1, hex(32), 0)), 'old_epoch');
  await refused(mine.s.run(roster(0)), 'old_generation');
  await refused(mine.s.run(keys(mine.one, 1, true, [mine.one])), 'old_generation');
  await refused(mine.s.run(keys(mine.one, 2, true, [mine.one])), 'old_generation');
  // A first device again: the next generation, a new list, and Jake.
  await mine.s.run(keys(mine.one, 3, true, [mine.one, 'recovery']));
  await mine.s.run(roster(0, { generation: 3 }));
  assert.equal(await mine.s.run(`select public.noyce_jake_take('${mine.one}',3);`), '4');
  await mine.s.run(put(4, hex(32), 0, { generation: 3 }));
  // Twice does no harm, and an account that never had him has nothing to start over.
  await mine.s.run('select public.noyce_jake_start_over();');
  await mine.s.run('select public.noyce_jake_start_over();');
  assert.equal(await count(mine.id), '0|0|0|0|1|1|1|1');
  const other = await signedIn(await account());
  await refused(other.run('select public.noyce_jake_start_over();'), 'not_set_up', 'PT404');
  assert.equal(await count(theirs.id), '3|4|1|1|1|1|1|1');
});

test('the migration can be run twice and the older checks still pass', async () => {
  const { s } = await jake();
  await s.run(put(1, hex(32), 0) + roster(0));
  const run = (sql) => docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq1', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], sql);
  for (const end of ['_jake_in_the_account.sql', '_jake_devices.sql']) {
    const [file] = readdirSync(new URL('../migrations/', import.meta.url)).filter((it) => it.endsWith(end));
    run(readFileSync(new URL(`../migrations/${file}`, import.meta.url)));
  }
  assert.equal(await s.run('select count(*), (select roster_version from public.noyce_jake_holder) from public.noyce_jake_items;'), '1|1');
  run(readFileSync(new URL('account_devices.sql', import.meta.url)));
  run(readFileSync(new URL('notifications.sql', import.meta.url)));
});

// A proof of the review of Jake's devices of 2026-12-25. It shows a finding and passes while that
// finding stands. When the finding is fixed it fails: turn it around then, so it says what was
// promised, and keep it.
test('review: a removed device that is still signed in starts the next key and pushes the last list out', async () => {
  const { id, one, two, phone, s } = await jake();
  const lists = () => s.run('select generation, roster_version, roster_generation, octet_length(roster), farewell_version, farewell_generation, octet_length(farewell) from public.noyce_jake_holder;');
  const listed = () => s.run(`select count(*) from public.noyce_jake_devices where id='${phone}';`);
  // The list under the first key, then the removal of the phone as a computer does it: the list
  // without the phone under the old key, and the next key with its first list in one step.
  await s.run(roster(0, { sealed: bytes(70) }));
  await s.run(roster(1, { sealed: bytes(71) }));
  await s.run(remove(one, phone, 2, [one, two, 'recovery'], 2, { sealed: bytes(72) }));
  assert.equal(await lists(), '2|3|2|72|2|1|71');
  assert.equal(await listed(), '0');

  // The phone's sign-in still holds: another connection of the same account. It lists itself
  // again, starts the next key for the computer that has not looked yet, with a recovery copy of
  // its own, and writes a list under that key.
  const gone = await signedIn(id);
  await gone.run(device(id, phone, 'phone'));
  await gone.run(keys(phone, 3, true, [two, 'recovery']));
  await gone.run(roster(3, { generation: 3, sealed: bytes(73) }));
  assert.equal(await lists(), '3|4|3|73|2|1|71');
  // It removes itself, with the next key started, and does that once more. The list that said
  // the phone was removed and the first one a computer wrote after it are gone from the account.
  await gone.run(remove(phone, phone, 4, [two], 4, { sealed: bytes(74) }));
  assert.equal(await listed(), '0');
  await gone.run(device(id, phone, 'phone'));
  await gone.run(remove(phone, phone, 5, [two], 5, { sealed: bytes(75) }));
  assert.equal(await lists(), '5|6|5|75|5|4|74');
  // Its row is gone again, and the keys it sealed for the computer stay.
  assert.equal(await listed(), '0');
  assert.equal(await s.run(`select string_agg(generation || ':' || sender, ',' order by generation) from public.noyce_jake_keys where recipient='${two}' and generation > 2;`),
    `3:${phone},4:${phone},5:${phone}`);
});
