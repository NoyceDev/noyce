// Which computer has Jake: 20261226010000_jake_home.sql against a throwaway Postgres in Docker.
//
//   node --test supabase/tests/jake_home.test.mjs
//
// Starts its own container, applies every migration in order, and removes the container and its
// volumes again, also after a failure. It never connects to a Supabase project. Needs Docker and
// Node 22.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { POSTGRES, SIGN_INS } from './images.mjs';
import { setup } from './stack.mjs';

const DB = `noyce-jake-home-${randomBytes(4).toString('hex')}`;
const PASSWORD = randomBytes(12).toString('hex');
const FOLDER = new URL('../migrations/', import.meta.url);

const docker = (args, input) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
const psql = (sql) => docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], sql);
async function until(what, ready, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((done) => setTimeout(done, 200))) {
    try { const it = await ready(); if (it) return it; } catch { /* not yet */ }
  }
  throw new Error(`waited too long for ${what}`);
}

/** One database connection of its own. `run` answers rows as text and throws what Postgres refused. */
class Session {
  constructor() {
    this.child = spawn('docker', ['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'sh', '-c', 'exec psql -XqAt -v VERBOSITY=verbose -h 127.0.0.1 -U postgres postgres 2>&1']);
    this.text = '';
    this.child.stdout.on('data', (it) => { this.text += it; this.heard?.(); });
  }
  run(sql) {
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
  close() { this.child.stdin.end('\\q\n'); }
}

let admin;
const open = [];
function session() { const it = new Session(); open.push(it); return it; }
async function signedIn(account) {
  const it = session();
  const signIn = randomUUID();
  await it.run(`insert into auth.sessions(id,user_id) values ('${signIn}','${account}'); set statement_timeout='15s'; set idle_in_transaction_session_timeout='15s'; set role authenticated; set request.jwt.claim.sub='${account}'; set request.jwt.claims='{"sub":"${account}","role":"authenticated","session_id":"${signIn}"}';`);
  return it;
}

const hex = (bytes) => randomBytes(bytes).toString('hex');
const sha = (data) => createHash('sha256').update(data).digest('hex');
const raw = (text) => `decode('${text}','hex')`;
const sealed = (count) => `decode(repeat('00',${count}),'hex')`;
const refused = (promise, message, code = 'PT409') => assert.rejects(promise, { message, code });

/** An account with two computers and a phone that have Jake's key. Nobody has him yet. */
async function jake() {
  const id = randomUUID();
  await admin.run(`insert into auth.users(id) values ('${id}');`);
  const s = await signedIn(id);
  const proof = hex(32);
  const [one, two, phone] = ['computer', 'computer', 'phone'].map((kind) => {
    const key = hex(32);
    return { key, kind, id: sha(`noyce-jake-device-v1|${key}`).slice(0, 32) };
  });
  const list = (it) => s.run(`select public.noyce_jake_list('${it.id}','${it.kind}','A ${it.kind}','${it.key}');`);
  await list(one);
  await s.run(`select public.noyce_jake_first('${one.id}',1,'${JSON.stringify({ [one.id]: hex(120), recovery: hex(120) })}',${raw(sha(Buffer.from(proof, 'hex')))},1,${sealed(60)});`);
  for (const [at, it] of [two, phone].entries()) {
    await list(it);
    await s.run(`select public.noyce_jake_seal(${raw(proof)},'${one.id}','${JSON.stringify({ 1: { [it.id]: hex(120) } })}',${at + 1},1,${sealed(60)},'${it.id}');`);
  }
  const p = raw(proof);
  return {
    id, s, proof, one: one.id, two: two.id, phone: phone.id,
    take: (to, epoch, on = s) => on.run(`select public.noyce_jake_take(${p},'${to}',${epoch});`),
    release: (epoch) => s.run(`select public.noyce_jake_release(${p},${epoch});`),
    beat: async (epoch) => JSON.parse(await s.run(`select public.noyce_jake_beat(${p},${epoch});`)),
    home: async (on = s) => JSON.parse(await on.run(`select public.noyce_jake_home(${p});`)),
    putAll: (epoch, items, on = s) => on.run(`select public.noyce_jake_put_all(${p},${epoch},'${JSON.stringify(items)}');`),
    taken: (epoch, message) => s.run(`select public.noyce_jake_taken(${p},${epoch},'${message}');`),
    send: (from, message) => s.run(`select public.noyce_jake_send(${p},'${from}','${message}',1,1,${sealed(40)});`),
    /** As if the computer that has him was last heard of so long ago. */
    silent: (seconds) => admin.run(`update public.noyce_jake_holder set renewed_at = clock_timestamp() - interval '${seconds} seconds' where user_id='${id}';`),
  };
}
const item = (more = {}) => ({ name: hex(32), previous: 0, generation: 1, format: 1, deleted: false, sealed: hex(40), ...more });

function tidy() {
  for (const it of open.splice(0)) it.close();
  try { docker(['rm', '-f', '-v', DB]); } catch { /* never started */ }
}
before(setup(async () => {
  docker(['run', '-d', '--rm', '--memory', '1g', '--name', DB, '-e', `POSTGRES_PASSWORD=${PASSWORD}`, POSTGRES]);
  // It restarts once while it sets itself up; only the final server listens on TCP.
  await until('Postgres', () => docker(['exec', DB, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
  docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'supabase_admin', 'postgres'], SIGN_INS);
  for (const file of readdirSync(FOLDER).filter((it) => it.endsWith('.sql')).sort()) psql(readFileSync(new URL(file, FOLDER)));
  admin = session();
}), { timeout: 180_000 });
after(tidy);
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => { tidy(); process.exit(1); });

test('a computer that has him is left alone for 30 seconds after its last word', async () => {
  const it = await jake();
  assert.equal(await it.take(it.one, 0), '1');
  await refused(it.take(it.two, 1), 'held');
  // Asking again does not help these two, so they are not told to wait.
  await refused(it.take(it.phone, 1), 'not_a_computer', 'PT404');
  await refused(it.take(it.two, 0), 'old_epoch');
  await it.silent(28);
  await refused(it.take(it.two, 1), 'held');
  // Its word counts from now again.
  await it.beat(1);
  await refused(it.take(it.two, 1), 'held');
  await it.silent(30);
  assert.equal(await it.take(it.two, 1), '2');
  // The one that had him learns it with its next word, and can neither write nor give him back.
  await refused(it.beat(1), 'old_epoch');
  await refused(it.putAll(1, [item()]), 'old_epoch');
  await it.release(1);
  assert.equal((await it.home()).holder, it.two);
});

test('a computer that was started again takes him from itself at once', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  assert.equal(await it.take(it.one, 1), '2');
  await refused(it.beat(1), 'old_epoch');
  await it.beat(2);
});

test('given back, the next one needs not wait, and the time since is told', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  await it.silent(20);
  await it.release(1);
  const told = await it.home();
  assert.deepEqual([told.holder, told.released, told.epoch], [null, true, 1]);
  assert.ok(told.age_ms < 5_000, `${told.age_ms} ms`);
  await refused(it.beat(1), 'old_epoch');
  assert.equal(await it.take(it.two, 1), '2');
  // Said late, by the computer that gave him back before.
  await it.release(1);
  assert.equal((await it.home()).holder, it.two);
  await refused(it.take(it.one, 2), 'held');
});

test('two computers that both want him: one gets him', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  const [a, b] = [await signedIn(it.id), await signedIn(it.id)];
  for (let epoch = 1; epoch < 16; epoch++) {
    await it.silent(31);
    const both = await Promise.allSettled([it.take(it.one, epoch, a), it.take(it.two, epoch, b)]);
    assert.deepEqual(both.map((one) => one.status).sort(), ['fulfilled', 'rejected'], `epoch ${epoch}`);
    const why = both.find((one) => one.status === 'rejected').reason.message;
    assert.equal(why, 'old_epoch');
  }
});

test('the question of a computer that waits writes nothing and waits for nobody', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  const row = () => admin.run(`select xmin, ctid from public.noyce_jake_holder where user_id='${it.id}';`);
  const before = await row();
  await it.home();
  assert.equal(await row(), before);
  // Not even while a long write holds the row.
  const writer = await signedIn(it.id);
  await writer.run('begin;');
  await it.putAll(1, [item()], writer);
  const began = Date.now();
  assert.equal((await it.home()).position, 0);
  assert.ok(Date.now() - began < 2_000);
  await writer.run('commit;');
  assert.equal((await it.home()).position, 1);
  // The word of the one that has him is written, or it would mean nothing.
  const wrote = await row();
  await it.beat(1);
  assert.notEqual(await row(), wrote);
});

test('the answer says what is new, in ages and never in times', async () => {
  const it = await jake();
  assert.deepEqual(await it.home(), { holder: null, epoch: 0, age_ms: null, released: true, position: 0, swept: 0, generation: 1, roster_version: 3, waiting: 0 });
  await it.take(it.one, 0);
  await it.putAll(1, [item(), item()]);
  await it.send(it.phone, hex(16));
  await it.silent(12);
  const told = await it.home();
  assert.ok(told.age_ms >= 12_000 && told.age_ms < 17_000, `${told.age_ms} ms`);
  assert.deepEqual({ ...told, age_ms: 0 }, { holder: it.one, epoch: 1, age_ms: 0, released: false, position: 2, swept: 0, generation: 1, roster_version: 3, waiting: 1 });
});

test('several items are written as one, or none of them', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  const [first, second] = [item(), item()];
  assert.equal(await it.putAll(1, [first, second]), '2');
  // The last one is refused, so the first is not there either.
  await refused(it.putAll(1, [item(), { ...first, previous: 0 }]), 'wrong_version');
  const count = () => it.s.run('select count(*), (select position from public.noyce_jake_holder) from public.noyce_jake_items;');
  assert.equal(await count(), '2|2');
  assert.equal(await it.putAll(1, [{ ...first, previous: 1 }, { ...second, previous: 1, deleted: true, sealed: hex(32) }]), '4');
  assert.equal(await it.s.run(`select version, deleted from public.noyce_jake_items where name='${second.name}';`), '2|t');
  for (const nothing of [[], {}, Array.from({ length: 201 }, () => item())]) await refused(it.putAll(1, nothing), 'incomplete');
  assert.equal(await it.putAll(1, Array.from({ length: 200 }, () => item())), '204');
  // Whoever writes is there.
  await it.silent(29);
  await it.putAll(1, [item()]);
  assert.ok((await it.home()).age_ms < 5_000);
});

test('a waiting message is taken with the item it becomes, or alone, and once', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  const [said, asked] = [hex(16), hex(16)];
  await it.send(it.phone, said);
  await it.send(it.phone, asked);
  // Refused as a whole: it still waits.
  await refused(it.putAll(1, [item({ inbox: said }), item({ previous: 3 })]), 'wrong_version');
  assert.equal((await it.home()).waiting, 2);
  await it.putAll(1, [item({ inbox: said })]);
  await refused(it.putAll(1, [item({ inbox: said })]), 'already_taken');
  assert.equal(await it.taken(1, asked), 't');
  assert.equal(await it.taken(1, asked), 'f');
  assert.equal(await it.taken(1, said), 'f');
  assert.equal(await it.taken(1, hex(16)), 'f');
  assert.equal(await it.s.run('select count(*) from public.noyce_jake_inbox where sealed is not null;'), '0');
  assert.equal((await it.home()).waiting, 0);
  // Not by a computer he left.
  const late = hex(16);
  await it.send(it.phone, late);
  await it.silent(31);
  await it.take(it.two, 1);
  await refused(it.taken(1, late), 'old_epoch');
  assert.equal(await it.taken(2, late), 't');
});

test('only a device with the key asks, and nobody of another account', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  const wrong = `decode('${hex(32)}','hex')`;
  const calls = (proof) => [
    `noyce_jake_home(${proof})`, `noyce_jake_beat(${proof},1)`, `noyce_jake_take(${proof},'${it.two}',1)`, `noyce_jake_release(${proof},1)`,
    `noyce_jake_put_all(${proof},1,'${JSON.stringify([item()])}')`, `noyce_jake_taken(${proof},1,'${hex(16)}')`,
  ];
  for (const proof of [wrong, 'null']) {
    for (const call of calls(proof)) await refused(it.s.run(`select public.${call};`), 'not_proven', 'PT403');
  }
  const other = await jake();
  for (const call of calls(raw(it.proof))) await refused(other.s.run(`select public.${call};`), 'not_proven', 'PT403');
  const anon = session();
  await anon.run('set role anon;');
  for (const call of calls(raw(it.proof))) await assert.rejects(anon.run(`select public.${call};`), { code: '42501' });
  // The part that asks for no proof is for the others only.
  await assert.rejects(it.s.run('select public.noyce_jake_told(h) from public.noyce_jake_holder h;'), { code: '42501' });
  assert.equal((await it.home()).epoch, 1);
  assert.equal(await admin.run(`select count(*) from pg_proc where proname like 'noyce\\_jake\\_%' and (proconfig is null or not proconfig::text like '%search_path=%');`), '0');
});

test('a phone never has him, and a computer taken off the list loses him', async () => {
  const it = await jake();
  await refused(it.take(it.phone, 0), 'not_a_computer', 'PT404');
  await it.take(it.two, 0);
  await admin.run(`delete from public.noyce_jake_devices where user_id='${it.id}' and id='${it.two}';`);
  const told = await it.home();
  assert.equal(told.holder, null);
  // It may still run something, so the next one waits as for any other that says nothing.
  await refused(it.take(it.one, told.epoch), 'held');
  await it.silent(31);
  await it.take(it.one, told.epoch);
});

test('the migration can be run again while he is somewhere', async () => {
  const it = await jake();
  await it.take(it.one, 0);
  await it.putAll(1, [item()]);
  const [file] = readdirSync(FOLDER).filter((name) => name.endsWith('_jake_home.sql'));
  psql(readFileSync(new URL(file, FOLDER)));
  await refused(it.take(it.two, 1), 'held');
  assert.equal((await it.beat(1)).position, 1);
});
