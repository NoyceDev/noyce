// Jake in the account: the migrations against a throwaway Postgres in Docker.
//
//   node --test supabase/tests/jake_account.test.mjs
//
// Starts its own container on a random local port, applies every migration in order, and removes
// the container and its volumes again, also after a failure or when it is stopped. It never
// connects to a Supabase project. Needs Docker and Node 22. The image is named by its digest
// (images.mjs), so every run uses the same bytes; Docker fetches it when it is missing.
// Without Docker every test here is reported as skipped, by name and with the reason. In CI that
// is a failure: there it has to run.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { POSTGRES, SIGN_INS } from './images.mjs';
import { setup } from './stack.mjs';

const DB = `noyce-jake-test-${randomBytes(4).toString('hex')}`;
const PASSWORD = randomBytes(12).toString('hex');

const docker = (args, input) => execFileSync('docker', args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] });
/** Why these tests cannot run here, or nothing. */
const missing = (() => {
  try { docker(['version', '--format', '{{.Server.Version}}']); return ''; } catch { return 'Docker does not answer here, and these tests need a Postgres of their own'; }
})();
if (missing && process.env.CI) throw new Error(`${missing}. In CI they have to run.`);
/** A test that needs the database. Without Docker it is skipped by name, with the reason. */
const it = (name, run) => test(name, { skip: missing || false }, run);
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
  await it.run(`insert into auth.sessions(id,user_id) values ('${signIn}','${account}'); set statement_timeout='15s'; set idle_in_transaction_session_timeout='15s'; set role authenticated; set request.jwt.claim.sub='${account}'; set request.jwt.claims='{"sub":"${account}","role":"authenticated","session_id":"${signIn}"}';`);
  return it;
}
async function account() {
  const id = randomUUID();
  await admin.run(`insert into auth.users(id) values ('${id}');`);
  return id;
}

const hex = (bytes) => randomBytes(bytes).toString('hex');
const sha = (data) => createHash('sha256').update(data).digest('hex');
const fixture = JSON.parse(readFileSync(new URL('../../fixtures/jake/join-v1.json', import.meta.url), 'utf8'));
const vault = JSON.parse(readFileSync(new URL('../../fixtures/jake/vault-v1.json', import.meta.url), 'utf8'));
/** A device with a key of its own, under the id that is made from that key. */
const device = (kind = 'computer', key = hex(32)) => ({ id: sha(`noyce-jake-device-v1|${key}`).slice(0, 32), key, kind, name: `A ${kind}` });
/** What a device with Jake's key of one generation shows before it writes, and what the account keeps of it. */
const proven = (proof = hex(32)) => ({ proof, kept: sha(Buffer.from(proof, 'hex')) });
const bytes = (count, of = '00') => `decode(repeat('${of}',${count}),'hex')`;
const raw = (text) => (text == null ? 'null' : `decode('${text}','hex')`);
const text = (it) => (it == null ? 'null' : `'${it}'`);
const sealedFor = (to) => JSON.stringify(Object.fromEntries(to.map((it) => [it, hex(120)])));
const list = (it, tag) => `select public.noyce_jake_list('${it.id}','${it.kind}','${it.name}','${it.key}'${tag ? `,'${tag}'` : ''});`;
const first = (sender, generation, to, next, { format = 1, roster = bytes(60) } = {}) =>
  `select public.noyce_jake_first('${sender}',${generation},'${sealedFor(to)}',${next},${format},${roster});`;
/** One step of a device with the key: keys by generation (`{1: [ids]}`), the list after `previous`, and the device it lets in. */
const seal = (proof, sender, keys, previous, { format = 1, roster = bytes(60), device: to, answer, memory } = {}) =>
  `select public.noyce_jake_seal(${raw(proof)},'${sender}','${JSON.stringify(Object.fromEntries(Object.entries(keys).map(([generation, ids]) => [generation, Object.fromEntries(ids.map((it) => [it, hex(120)]))])))}',${previous},${format},${roster},${text(to)},${text(answer)},${memory ?? 'null'});`;
const roster = (proof, previous, { format = 1, sealed = bytes(60), leave } = {}) =>
  `select public.noyce_jake_put_roster(${raw(proof)},${previous},${format},${sealed}${leave ? `,'${leave}'` : ''});`;
const remove = (proof, sender, generation, to, next, { recovery = {}, format = 1, closed = bytes(61), roster: listed = bytes(60) } = {}) =>
  `select public.noyce_jake_remove(${raw(proof)},'${sender}',${generation},'${sealedFor(to)}','${JSON.stringify(recovery)}',${next},${format},${closed},${listed});`;
const take = (proof, to, epoch) => `select public.noyce_jake_take(${raw(proof)},'${to}',${epoch});`;
const release = (proof, epoch) => `select public.noyce_jake_release(${raw(proof)},${epoch});`;
const put = (proof, epoch, name, previous, { generation = 1, format = 1, deleted = false, sealed = bytes(40), inbox } = {}) =>
  `select public.noyce_jake_put(${raw(proof)},${epoch},'${name}',${previous},${generation},${format},${deleted},${sealed}${inbox ? `,'${inbox}'` : ''});`;
const send = (proof, from, id, { generation = 1, sealed = bytes(40) } = {}) =>
  `select public.noyce_jake_send(${raw(proof)},'${from}','${id}',${generation},1,${sealed});`;
const refused = (promise, message, code = 'PT409') => assert.rejects(promise, { message, code });
const unproven = (promise) => refused(promise, 'not_proven', 'PT403');
const denied = (promise) => assert.rejects(promise, { code: '42501' });

/**
 * An account with two computers and a phone that have the first key, and Jake on the first
 * computer. `proof` is what a device with that key shows; the list of devices is at version 3.
 */
async function jake() {
  const id = await account();
  const devices = [device(), device(), device('phone')];
  const [one, two, phone] = devices.map((it) => it.id);
  const s = await signedIn(id);
  const { proof, kept } = proven();
  await s.run(list(devices[0]));
  await s.run(first(one, 1, [one, 'recovery'], raw(kept)));
  await s.run(list(devices[1]) + seal(proof, one, { 1: [two] }, 1, { device: two }));
  await s.run(list(devices[2]) + seal(proof, one, { 1: [phone] }, 2, { device: phone }));
  assert.equal(await s.run(take(proof, one, 0)), '1');
  return { id, one, two, phone, devices, s, proof };
}
/** Waits until that connection waits for a lock another one holds. */
const blocked = (pid) => until(`${pid} to wait`, async () =>
  await admin.run(`select 1 from pg_stat_activity where pid=${pid} and wait_event_type='Lock';`) === '1', 10_000);
const TABLES = ['devices', 'keys', 'holder', 'items', 'inbox', 'closed'];
/** The functions a signed-in device can call, and nothing else of Jake's. */
const CALLS = ['noyce_jake_beat', 'noyce_jake_first', 'noyce_jake_home', 'noyce_jake_list', 'noyce_jake_put', 'noyce_jake_put_all', 'noyce_jake_put_roster', 'noyce_jake_release', 'noyce_jake_remove', 'noyce_jake_seal', 'noyce_jake_send', 'noyce_jake_start_over', 'noyce_jake_take', 'noyce_jake_taken'];
/** The computer that has him was last heard of so long ago that another one may take him. */
const silent = (id) => admin.run(`update public.noyce_jake_holder set renewed_at = clock_timestamp() - interval '31 seconds' where user_id='${id}';`);
const callable = (role) => admin.run(`select string_agg(proname, ',' order by proname) from pg_proc where proname like 'noyce\\_jake\\_%' and has_function_privilege('${role}',oid,'execute');`);

function tidy() {
  for (const it of open.splice(0)) it.close();
  try { docker(['rm', '-f', '-v', DB]); } catch { /* never started, or gone already */ }
}
if (!missing) {
  before(setup(async () => {
    // Removed by Docker itself when it stops, and not more than a gigabyte of memory.
    docker(['run', '-d', '--rm', '--memory', '1g', '--name', DB, '-p', '127.0.0.1::5432', '-e', `POSTGRES_PASSWORD=${PASSWORD}`, POSTGRES]);
    // It restarts once while it sets itself up; only the final server listens on TCP.
    await until('Postgres', () => docker(['exec', DB, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
    docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'supabase_admin', 'postgres'], SIGN_INS);
    admin = session();
    const folder = new URL('../migrations/', import.meta.url);
    for (const file of readdirSync(folder).filter((it) => it.endsWith('.sql')).sort()) {
      docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'],
        readFileSync(new URL(file, folder)));
    }
  }), { timeout: 180_000 });
  after(tidy);
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.once(signal, () => { tidy(); process.exit(1); });
  process.once('exit', tidy);
}

it('another account and anonymous visitors see and change nothing', async () => {
  const { one, two, phone, devices, s, proof } = await jake();
  await s.run(put(proof, 1, hex(32), 0));
  await s.run(send(proof, two, hex(16)));
  const next = proven();
  await s.run(remove(proof, one, 2, [one, two], raw(next.kept)));
  const other = await signedIn(await account());
  for (const table of TABLES) {
    assert.notEqual(await s.run(`select count(*) from public.noyce_jake_${table};`), '0', table);
    assert.equal(await other.run(`select count(*) from public.noyce_jake_${table};`), '0', table);
  }
  // Functions act on the caller's own account, whatever ids and proofs they are given.
  for (const call of [take(next.proof, one, 1), release(next.proof, 1), put(next.proof, 1, hex(32), 0, { generation: 2 }), send(next.proof, one, hex(16), { generation: 2 }),
    seal(next.proof, one, { 2: [two] }, 1), roster(next.proof, 1), remove(next.proof, one, 3, [one], raw(proven().kept)), first(one, 3, [one], raw(proven().kept)), 'select public.noyce_jake_start_over();']) {
    await refused(other.run(call), 'not_set_up', 'PT404');
  }
  // It lists a device in its own account, never in another one.
  await other.run(list(devices[2]));
  assert.equal(await s.run(`select count(*) from public.noyce_jake_devices where id='${phone}';`), '0');
  assert.equal(await s.run('select holder, epoch, generation, roster_version from public.noyce_jake_holder;'), `${one}|1|2|1`);

  const anon = session();
  await anon.run('set role anon;');
  for (const table of TABLES) await denied(anon.run(`select * from public.noyce_jake_${table};`));
  for (const call of [list(device()), first(one, 3, [one], raw(next.kept)), take(next.proof, one, 1), release(next.proof, 1), put(next.proof, 1, hex(32), 0), send(next.proof, one, hex(16)),
    seal(next.proof, one, { 2: [two] }, 1), roster(next.proof, 1), remove(next.proof, one, 3, [one], raw(next.kept)), 'select public.noyce_jake_start_over();', 'select public.delete_my_account();']) {
    await denied(anon.run(call));
  }
  assert.equal(await callable('anon'), '');
});

it('row-level security is on, and nothing of Jake is written but through the functions', async () => {
  assert.equal(await admin.run(`select count(*) from pg_class where relname like 'noyce\\_jake\\_%' and relkind='r' and not relrowsecurity;`), '0');
  assert.equal(await admin.run(`select count(*) from pg_class where relname like 'noyce\\_jake\\_%' and relkind='r';`), `${TABLES.length}`);
  const { id, one, two, s, proof } = await jake();
  await s.run(put(proof, 1, hex(32), 0));
  for (const table of TABLES) {
    await denied(s.run(`delete from public.noyce_jake_${table};`));
    await denied(s.run(`update public.noyce_jake_${table} set user_id=user_id;`));
    await denied(s.run(`insert into public.noyce_jake_${table}(user_id) values ('${id}');`));
  }
  // Being signed in lists, renames, approves and removes no device any more, and swaps no key.
  const fresh = device();
  await denied(s.run(`insert into public.noyce_jake_devices(user_id,id,kind,name,public_key) values ('${id}','${fresh.id}','computer','x','${fresh.key}');`));
  for (const change of [`public_key='${hex(32)}'`, `id='${hex(16)}'`, `name='Laptop'`, `state='approved'`, `answer='${hex(32)}'`, `tag='${hex(32)}'`, `memory=${bytes(40)}`]) {
    await denied(s.run(`update public.noyce_jake_devices set ${change} where id='${two}';`));
  }
  await denied(s.run(`delete from public.noyce_jake_devices where id='${two}';`));
  await denied(s.run(`update public.noyce_jake_holder set proof=${bytes(32)}, roster=${bytes(60)}, roster_version=9;`));
  assert.equal(await s.run('select count(*) from public.noyce_jake_devices;'), '3');
  // Every function sees names in full, none can be called without signing in, and a signed-in
  // device can call these and no other. Each of them asks for the proof of the current key,
  // but the three that nobody has a key for: listing a new device, the first key, and start over.
  assert.equal(await admin.run(`select count(*) from pg_proc where proname like 'noyce\\_jake\\_%' and (proconfig is null or not proconfig::text like '%search_path=%');`), '0');
  assert.equal(await admin.run(`select count(*) from pg_proc where proname like 'noyce\\_jake\\_%' and not prosecdef;`), '0');
  assert.equal(await callable('anon'), '');
  assert.equal(await callable('authenticated'), CALLS.join(','));
  assert.equal(await admin.run(`select string_agg(proname, ',' order by proname) from pg_proc where proname like 'noyce\\_jake\\_%' and has_function_privilege('authenticated',oid,'execute') and coalesce(proargnames[1],'') <> 'p_proof';`),
    'noyce_jake_first,noyce_jake_list,noyce_jake_start_over');
  // The forms of step 1 that asked for no proof are closed.
  for (const old of [`select public.noyce_jake_take('${one}',1);`, 'select public.noyce_jake_release(1);', `select public.noyce_jake_put(1,'${hex(32)}',0,1,1,false,${bytes(40)});`,
    `select public.noyce_jake_send('${one}','${hex(16)}',1,1,${bytes(40)});`, `select public.noyce_jake_put_keys('${one}',2,true,'${sealedFor([one])}');`, `select public.noyce_jake_proven(${raw(proof)});`, 'select public.noyce_jake_lock();']) {
    await denied(s.run(old));
  }
});

it('the proof and the id of a device are the ones the devices make', async () => {
  // The checked-in values the Rust and the browser code are tested against (fixtures/jake).
  assert.equal(await admin.run(`select encode(sha256(decode('${fixture.write_proof.proof}','hex')),'hex');`), fixture.write_proof.kept);
  const id = await account();
  const s = await signedIn(id);
  const [desk, phone] = vault.devices.map((it, at) => ({ id: fixture.ids[at], key: it.public, kind: at ? 'phone' : 'computer', name: at ? 'Phone' : 'Desk' }));
  // A device is listed under the id of its key and under no other: not under one of its
  // choosing, not under another device's, and not with a key that is none.
  await refused(s.run(list({ ...desk, id: phone.id })), 'not_its_key');
  await refused(s.run(list({ ...desk, id: 'a'.repeat(32) })), 'not_its_key');
  await refused(s.run(list({ ...desk, key: desk.key.toUpperCase() })), 'not_its_key');
  await refused(s.run(`select public.noyce_jake_list('${desk.id}','computer','Desk',null);`), 'not_its_key');
  await refused(s.run(`select public.noyce_jake_list(null,'computer','Desk','${desk.key}');`), 'not_its_key');
  assert.equal(await admin.run(`select count(*) from public.noyce_jake_devices where user_id='${id}';`), '0');
  await s.run(list(desk) + list(phone, fixture.tag));
  assert.equal(await s.run('select id, kind, name, public_key, state, tag from public.noyce_jake_devices order by kind;'),
    `${desk.id}|computer|Desk|${desk.key}|waiting|\n${phone.id}|phone|Phone|${phone.key}|waiting|${fixture.tag}`);
  // The account keeps the hash of the proof, and takes the proof itself and nothing else.
  await s.run(first(desk.id, 1, [desk.id, 'recovery'], raw(fixture.write_proof.kept)));
  assert.equal(await s.run(`select encode(proof,'hex') from public.noyce_jake_holder;`), fixture.write_proof.kept);
  for (const wrong of [fixture.write_proof.kept, hex(32), fixture.write_proof.proof.slice(2), `${fixture.write_proof.proof}00`, '', null]) await unproven(s.run(roster(wrong, 1)));
  await s.run(roster(fixture.write_proof.proof, 1));
  // What is refused never says the proof.
  const said = await s.run(roster(hex(32), 2)).catch((error) => `${error.code} ${error.message}`);
  assert.equal(said, 'PT403 not_proven');
});

it('the first key is made once, by one device, and only where there is none', async () => {
  const id = await account();
  const [a, b] = [await signedIn(id), await signedIn(id)];
  const [one, two] = [device(), device()];
  const [mine, theirs] = [proven(), proven()];
  // Nothing is there before a device is listed, and a device that is not listed starts nothing.
  await refused(a.run(first(one.id, 1, [one.id], raw(mine.kept))), 'not_set_up', 'PT404');
  await a.run(list(one) + list(two));
  await refused(a.run(first(hex(16), 1, [one.id], raw(mine.kept))), 'unknown_device', 'PT404');
  // All of it or nothing: the hash of the proof, the list, a format, and the generation after the
  // account's counter.
  await refused(a.run(first(one.id, 1, [one.id], 'null')), 'incomplete');
  await refused(a.run(first(one.id, 1, [one.id], bytes(31))), 'incomplete');
  await refused(a.run(first(one.id, 1, [one.id], raw(mine.kept), { roster: 'null' })), 'incomplete');
  await refused(a.run(first(one.id, 1, [one.id], raw(mine.kept), { format: 0 })), 'incomplete');
  for (const generation of [0, 2, 'null']) await refused(a.run(first(one.id, generation, [one.id], raw(mine.kept))), 'old_generation');
  await assert.rejects(a.run(first(one.id, 1, [one.id, hex(16)], raw(mine.kept))), { code: '23503' });
  await assert.rejects(a.run(first(one.id, 1, [one.id], raw(mine.kept), { roster: bytes(31) })), { code: '23514' });
  assert.equal(await a.run('select generation, proof is null, roster is null, (select count(*) from public.noyce_jake_keys) from public.noyce_jake_holder;'), '0|t|t|0');
  // Two computers set Jake up at the same moment, each with a key of its own: one of them wins,
  // and the other is told that he is there.
  const both = await Promise.allSettled([a.run(first(one.id, 1, [one.id, 'recovery'], raw(mine.kept))), b.run(first(two.id, 1, [two.id, 'recovery'], raw(theirs.kept)))]);
  assert.deepEqual(both.map((it) => it.status).sort(), ['fulfilled', 'rejected']);
  assert.deepEqual(both.find((it) => it.status === 'rejected').reason.message, 'already_set_up');
  const won = both[0].status === 'fulfilled' ? [one, mine] : [two, theirs];
  assert.equal(await a.run(`select generation, encode(proof,'hex'), roster_version, roster_generation, roster_format, (select count(distinct sender) from public.noyce_jake_keys), (select count(*) from public.noyce_jake_keys) from public.noyce_jake_holder;`),
    `1|${won[1].kept}|1|1|1|1|2`);
  // The same press again, after its answer was lost: it is told that he is there, and reads
  // whether it was its own key that began.
  await refused(a.run(first(won[0].id, 1, [won[0].id, 'recovery'], raw(won[1].kept))), 'already_set_up');
  await refused(a.run(first(won[0].id, 2, [won[0].id], raw(won[1].kept))), 'already_set_up');
  assert.equal(await a.run(`select sender from public.noyce_jake_keys where generation=1 and recipient='${won[0].id}';`), won[0].id);
});

it('a write needs the proof of the current key, the current epoch and the version before it', async () => {
  const { id, one, two, phone, s, proof } = await jake();
  const name = hex(32);
  // Being signed in is not enough for any of it.
  for (const wrong of [hex(32), null]) {
    for (const call of [put(wrong, 1, name, 0), take(wrong, two, 1), release(wrong, 1), send(wrong, phone, hex(16))]) await unproven(s.run(call));
  }
  assert.equal(await s.run('select holder, epoch, position, (select count(*) from public.noyce_jake_inbox) from public.noyce_jake_holder;'), `${one}|1|0|0`);
  assert.equal(await s.run(put(proof, 1, name, 0)), '1');
  await refused(s.run(put(proof, 1, name, 0)), 'wrong_version');
  await refused(s.run(put(proof, 1, name, 2)), 'wrong_version');
  await refused(s.run(put(proof, 1, name, 'null')), 'wrong_version');
  await refused(s.run(put(proof, 1, hex(32), 1)), 'wrong_version');
  assert.equal(await s.run(put(proof, 1, name, 1, { deleted: true, sealed: bytes(32) })), '2');
  assert.equal(await s.run('select version, epoch, position, deleted, octet_length(sealed) from public.noyce_jake_items;'), '2|1|2|t|32');

  await refused(s.run(take(proof, phone, 1)), 'not_a_computer', 'PT404');
  await refused(s.run(take(proof, hex(16), 1)), 'not_a_computer', 'PT404');
  await refused(s.run(take(proof, two, 1)), 'held');
  await silent(id);
  assert.equal(await s.run(take(proof, two, 1)), '2');
  for (const epoch of [1, 3, 0, 'null']) await refused(s.run(put(proof, epoch, name, 2)), 'old_epoch');
  await refused(s.run(take(proof, one, 1)), 'old_epoch');
  assert.equal(await s.run(put(proof, 2, name, 2)), '3');

  // Given back: the late write of the one that left is refused, also before the next one takes him.
  await s.run(release(proof, 1));
  assert.equal(await s.run('select holder from public.noyce_jake_holder;'), two);
  await s.run(release(proof, 2));
  await refused(s.run(put(proof, 2, name, 3)), 'old_epoch');
  assert.equal(await s.run(take(proof, one, 2)), '3');
});

it('a refused write changes nothing', async () => {
  const { s, proof } = await jake();
  await s.run(put(proof, 1, hex(32), 0));
  const before = await s.run('select * from public.noyce_jake_holder;');
  await refused(s.run(put(proof, 1, hex(32), 0, { inbox: hex(16) })), 'already_taken');
  assert.equal(await s.run('select * from public.noyce_jake_holder;'), before);
  assert.equal(await s.run('select count(*) from public.noyce_jake_items;'), '1');
});

it('two computers take Jake at once and exactly one wins', async () => {
  const { id, one, two, proof } = await jake();
  const [a, b] = [await signedIn(id), await signedIn(id)];
  // Held open, so the second really arrives before the first is done.
  await a.run('begin;');
  assert.equal(await a.run(take(proof, one, 1)), '2');
  // Asked for first: looked up by its query, it is missed when that has not begun yet.
  const pid = await b.pid();
  const second = b.start(take(proof, two, 1)).then(() => 'won', (it) => it.message);
  await blocked(pid);
  await a.run('commit;');
  assert.equal(await second, 'old_epoch');
  // And without help, many times.
  for (let epoch = 2; epoch < 22; epoch++) {
    const all = await Promise.allSettled([a.run(take(proof, one, epoch)), b.run(take(proof, two, epoch))]);
    const won = all.findIndex((it) => it.status === 'fulfilled');
    assert.deepEqual(all.map((it) => it.status).sort(), ['fulfilled', 'rejected']);
    assert.equal(await a.run('select holder, epoch from public.noyce_jake_holder;'), `${[one, two][won]}|${epoch + 1}`);
  }
});

it('a write that is under way and a computer taking him cannot both go through', async () => {
  const { id, two, s, proof } = await jake();
  const [a, b] = [await signedIn(id), await signedIn(id)];
  await a.run('begin;');
  await silent(id);
  await a.run(take(proof, two, 1));
  const pid = await b.pid();
  const late = b.start(put(proof, 1, hex(32), 0)).then(() => 'written', (it) => it.message);
  await blocked(pid);
  await a.run('commit;');
  assert.equal(await late, 'old_epoch');
  assert.equal(await s.run('select count(*) from public.noyce_jake_items;'), '0');
});

it('a reader never misses a write that commits late', async () => {
  const { id, s, proof } = await jake();
  const [slow, fast] = [await signedIn(id), await signedIn(id)];
  const [early, second] = [hex(32), hex(32)];
  await slow.run('begin;');
  assert.equal(await slow.run(put(proof, 1, early, 0)), '1');
  const pid = await fast.pid();
  const later = fast.start(put(proof, 1, second, 0));
  // The second write waits for the first. Were it to finish now, a reader would go on from
  // position 2 and never see position 1.
  await blocked(pid);
  assert.equal(await s.run('select count(*) from public.noyce_jake_items where position>0;'), '0');
  await slow.run('commit;');
  assert.equal(await later, '2');
  assert.equal(await s.run('select name, position from public.noyce_jake_items where position>0 order by position;'), `${early}|1\n${second}|2`);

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
    for (let n = at; n < names.length; n += 4) await it.run(`begin; ${put(proof, 1, names[n], 0)} select pg_sleep(0.005); commit;`);
  })).finally(() => { writing = false; });
  await Promise.all([writes, reads]);
  assert.deepEqual(seen.sort(), names.sort());
});

it('nothing here can hold a file', async () => {
  assert.equal(await admin.run("select count(*) from pg_policies where schemaname='storage';"), '0');
  // Every column without a fixed shape is sealed bytes or a hash, and those have limits (tested below).
  assert.equal(await admin.run(`select string_agg(table_name||'.'||column_name, ',' order by table_name, column_name) from information_schema.columns
    where table_schema='public' and table_name like 'noyce\\_jake\\_%' and data_type in ('bytea','json','jsonb');`),
    'noyce_jake_closed.sealed,noyce_jake_devices.memory,noyce_jake_holder.proof,noyce_jake_holder.roster,noyce_jake_inbox.sealed,noyce_jake_items.sealed,noyce_jake_keys.sealed');
});

it('what a newer Noyce wrote is not written over by an older one', async () => {
  const { s, proof } = await jake();
  const name = hex(32);
  await s.run(put(proof, 1, name, 0, { format: 2 }));
  await refused(s.run(put(proof, 1, name, 1, { format: 1 })), 'newer_format');
  await refused(s.run(put(proof, 1, name, 1, { format: 1, deleted: true, sealed: bytes(32) })), 'newer_format');
  assert.equal(await s.run(put(proof, 1, name, 1, { format: 3 })), '2');
});

it('a message counts once, and is taken together with the item it becomes', async () => {
  const { phone, s, proof } = await jake();
  const [message, name] = [hex(16), hex(32)];
  assert.equal(await s.run(send(proof, phone, message)), 't');
  assert.equal(await s.run(send(proof, phone, message)), 'f');
  assert.equal(await s.run('select count(*) from public.noyce_jake_inbox where taken_at is null;'), '1');
  await s.run(put(proof, 1, name, 0, { inbox: message }));
  assert.equal(await s.run('select taken_at is not null, sealed is null from public.noyce_jake_inbox;'), 't|t');
  // Sent again after it was taken, and taken by a second writer.
  assert.equal(await s.run(send(proof, phone, message)), 'f');
  assert.equal(await s.run('select count(*) from public.noyce_jake_inbox where taken_at is null;'), '0');
  await refused(s.run(put(proof, 1, name, 1, { inbox: message })), 'already_taken');
  assert.equal(await s.run('select version from public.noyce_jake_items;'), '1');
  await refused(s.run(send(proof, hex(16), hex(16))), 'unknown_device', 'PT404');
});

it('a key generation starts once, and its keys are never replaced', async () => {
  const { id, one, two, s, proof } = await jake();
  const row = () => s.run('select generation, roster_version from public.noyce_jake_holder;');
  // A key is added for generations that are in use, by a device that is listed, for one that is.
  await refused(s.run(seal(proof, one, { 2: [two] }, 3)), 'old_generation');
  await refused(s.run(seal(proof, one, { 0: [two] }, 3)), 'old_generation');
  await refused(s.run(seal(proof, one, { one: [two] }, 3)), 'old_generation');
  await refused(s.run(seal(proof, one, { 1: [two] }, 3)), 'already_sealed');
  await refused(s.run(seal(proof, hex(16), { 1: [two] }, 3)), 'unknown_device', 'PT404');
  await assert.rejects(s.run(seal(proof, one, { 1: [hex(16)] }, 3)), { code: '23503' });
  assert.equal(await row(), '1|3');
  // A device that is added gets the key that is in use. A new recovery code replaces the old one.
  const added = device('browser');
  await s.run(list(added) + seal(proof, two, { 1: [added.id, 'recovery'] }, 3, { device: added.id }));
  assert.equal(await s.run(`select count(*), count(*) filter (where sender is null) from public.noyce_jake_keys;`), '5|1');
  assert.equal(await row(), '1|4');

  // Two devices start the next generation at once, each with its own key.
  const [a, b] = [await signedIn(id), await signedIn(id)];
  const [mine, theirs] = [proven(), proven()];
  const both = await Promise.allSettled([a.run(remove(proof, one, 2, [one, two], raw(mine.kept))), b.run(remove(proof, two, 2, [one, two], raw(theirs.kept)))]);
  assert.deepEqual(both.map((it) => it.status).sort(), ['fulfilled', 'rejected']);
  // The one that lost is told that its proof is that of the generation before: it follows first.
  assert.deepEqual(both.find((it) => it.status === 'rejected').reason.message, 'not_proven');
  assert.equal(await s.run('select count(distinct sender), count(*), (select count(*) from public.noyce_jake_closed) from public.noyce_jake_keys where generation=2;'), '1|2|1');
  const next = both[0].status === 'fulfilled' ? mine : theirs;
  assert.equal(await s.run(`select encode(proof,'hex') from public.noyce_jake_holder;`), next.kept);
  // From here on nothing is written with the key a removed device knows.
  await unproven(s.run(put(proof, 1, hex(32), 0, { generation: 1 })));
  await unproven(s.run(send(proof, one, hex(16), { generation: 1 })));
  assert.equal(await row(), '2|1');
  // Nor by a device with the new key that still seals with the old one.
  await refused(s.run(put(next.proof, 1, hex(32), 0, { generation: 1 })), 'old_generation');
  await refused(s.run(send(next.proof, one, hex(16), { generation: 1 })), 'old_generation');
  await s.run(put(next.proof, 1, hex(32), 0, { generation: 2 }));
});

it('removing a device removes its keys and stops it from writing', async () => {
  const { id, one, two, phone, s, proof } = await jake();
  const [second, third, fourth] = [proven(), proven(), proven()];
  await s.run(remove(proof, one, 2, [one, phone], raw(second.kept)));
  assert.equal(await s.run(`select count(*), count(*) filter (where recipient='${two}') from public.noyce_jake_keys;`), '5|0');
  assert.equal(await s.run('select holder, epoch from public.noyce_jake_holder;'), `${one}|1`);
  // The computer that has Jake takes itself off: he is with nobody, and its epoch is over.
  await s.run(remove(second.proof, one, 3, [phone], raw(third.kept)));
  assert.equal(await s.run('select holder is null, epoch from public.noyce_jake_holder;'), 't|2');
  await refused(s.run(put(third.proof, 1, hex(32), 0, { generation: 3 })), 'old_epoch');
  await refused(s.run(take(third.proof, one, 2)), 'not_a_computer', 'PT404');
  // The key it sealed for the phone before it left stays: the phone takes it through the closing list.
  assert.equal(await s.run(`select sender from public.noyce_jake_keys where generation=3 and recipient='${phone}';`), one);

  // Removed at the moment it takes him.
  const three = device();
  await s.run(list(three) + seal(third.proof, phone, { 3: [three.id] }, 1, { device: three.id }));
  const [a, b] = [await signedIn(id), await signedIn(id)];
  await silent(id);
  await a.run('begin;');
  await a.run(take(third.proof, three.id, 2));
  const pid = await b.pid();
  const gone = b.start(remove(third.proof, phone, 4, [phone], raw(fourth.kept)));
  await blocked(pid);
  await a.run('commit;');
  await gone;
  assert.equal(await s.run('select holder is null, epoch, generation from public.noyce_jake_holder;'), 't|4|4');
});

it('sizes and counts have limits', async () => {
  const { id, one, two, s, proof } = await jake();
  const item = 256 * 1024 + 32;
  await s.run(put(proof, 1, hex(32), 0, { sealed: bytes(item) }));
  await assert.rejects(s.run(put(proof, 1, hex(32), 0, { sealed: bytes(item + 1) })), { code: '23514' });
  await assert.rejects(s.run(put(proof, 1, hex(32), 0, { sealed: bytes(31) })), { code: '23514' });
  await assert.rejects(s.run(put(proof, 1, 'Shopping', 0)), { code: '23514' });
  await assert.rejects(s.run(send(proof, one, hex(16), { sealed: bytes(64 * 1024 + 33) })), { code: '23514' });
  assert.equal(await s.run('select items, bytes from public.noyce_jake_holder;'), `1|${item}`);
  // A smaller version gives the space back.
  const name = await s.run('select name from public.noyce_jake_items;');
  await s.run(put(proof, 1, name, 1, { deleted: true, sealed: bytes(32) }));
  assert.equal(await s.run('select items, gone, bytes from public.noyce_jake_holder;'), '0|1|32');

  // Full, told by the counters: nothing new, but what is there can still be changed and deleted.
  await admin.run(`update public.noyce_jake_holder set items=50000 where user_id='${id}';`);
  await refused(s.run(put(proof, 1, hex(32), 0)), 'full', 'PT413');
  await admin.run(`update public.noyce_jake_holder set items=1 where user_id='${id}';`);
  await s.run(put(proof, 1, name, 2, { sealed: bytes(5000) }));
  await admin.run(`update public.noyce_jake_holder set bytes=${64 * 1024 * 1024} where user_id='${id}';`);
  await refused(s.run(put(proof, 1, hex(32), 0)), 'full', 'PT413');
  await s.run(put(proof, 1, name, 3, { deleted: true, sealed: bytes(32) }));

  const many = Array.from({ length: 1000 }, () => `perform public.noyce_jake_send(${raw(proof)},'${one}','${hex(16)}',1,1,${bytes(40)});`).join('');
  await s.run(`do $$ begin ${many} end $$;`);
  await refused(s.run(send(proof, one, hex(16))), 'full', 'PT413');
  // A message that did arrive is still answered, so its sender stops trying.
  assert.equal(await s.run(send(proof, one, await s.run('select id from public.noyce_jake_inbox limit 1;'))), 'f');

  // The lists, what a new device is handed, and the hash of a proof.
  for (const size of [31, 32801]) {
    await assert.rejects(s.run(roster(proof, 3, { sealed: bytes(size) })), { code: '23514' }, `list of ${size}`);
    await assert.rejects(s.run(seal(proof, one, {}, 3, { device: two, memory: bytes(size) })), { code: '23514' }, `memory of ${size}`);
    await assert.rejects(s.run(remove(proof, one, 2, [one], raw(proven().kept), { closed: bytes(size) })), { code: '23514' }, `closing list of ${size}`);
    await refused(s.run(remove(proof, one, 2, [one], bytes(size))), 'incomplete');
  }
  await s.run(roster(proof, 3, { sealed: bytes(32800) }));
  await s.run(seal(proof, one, {}, 4, { device: two, memory: bytes(32800) }));
  assert.equal(await s.run(`select roster_version, octet_length(roster), (select octet_length(memory) from public.noyce_jake_devices where id='${two}') from public.noyce_jake_holder;`), '5|60|32800');

  for (let n = 3; n < 32; n++) await s.run(list(device()));
  await refused(s.run(list(device())), 'full', 'PT413');
});

it('a device that waited too long without a key is cleared away, and no other', async () => {
  const { id, one, two, phone, s } = await jake();
  const [stale, waiting, late] = [device(), device('phone'), device('browser')];
  await s.run(list(stale, hex(32)) + list(waiting, hex(32)));
  // A quarter of an hour: the code on its screen ran out after ten minutes.
  await admin.run(`update public.noyce_jake_devices set created_at = now() - interval '16 minutes' where user_id='${id}' and id in ('${stale.id}','${one}','${two}','${phone}');`);
  await s.run(list(late));
  const left = (await s.run('select id from public.noyce_jake_devices;')).split('\n').sort();
  // Gone: the one that waited too long. Still there: every device that has a key, however old,
  // and the ones that began to wait a moment ago.
  assert.deepEqual(left, [one, two, phone, waiting.id, late.id].sort());
});

it('deleted items make room, and are cleared away without coming back', async () => {
  const { id, s, proof } = await jake();
  const old = hex(32), kept = hex(32);
  await s.run(put(proof, 1, old, 0));
  await s.run(put(proof, 1, old, 1, { deleted: true, sealed: bytes(32) }));
  await s.run(put(proof, 1, kept, 0));
  assert.equal(await s.run('select items, gone, bytes, swept from public.noyce_jake_holder;'), '1|1|72|0');
  // Full of items that exist: one that is deleted makes room for one.
  await admin.run(`update public.noyce_jake_holder set items=50000 where user_id='${id}';`);
  await refused(s.run(put(proof, 1, hex(32), 0)), 'full', 'PT413');
  await refused(s.run(put(proof, 1, old, 2)), 'full', 'PT413');
  await s.run(put(proof, 1, kept, 1, { deleted: true, sealed: bytes(32) }));
  await s.run(put(proof, 1, kept, 2));
  assert.equal(await s.run('select items, gone from public.noyce_jake_holder;'), '50000|1');

  // Years of deleted messages: the 20,001st clears away the oldest half.
  await admin.run(`insert into public.noyce_jake_items(user_id,name,version,generation,format,epoch,position,deleted,sealed)
      select '${id}', md5(n::text)||md5(n::text), 2, 1, 1, 1, 100+n, true, ${bytes(32)} from generate_series(1,19999) n;
    update public.noyce_jake_holder set position=20099, items=1, gone=20000, bytes=20000*32+40 where user_id='${id}';`);
  const last = hex(32);
  await s.run(put(proof, 1, last, 0));
  assert.equal(await s.run('select count(*) from public.noyce_jake_items where deleted;'), '20000');
  await s.run(put(proof, 1, last, 1, { deleted: true, sealed: bytes(32) }));
  assert.equal(await s.run(`select items, gone, bytes, swept from public.noyce_jake_holder;`), `1|10001|${10001 * 32 + 40}|10099`);
  assert.equal(await s.run(`select count(*) filter (where not deleted), count(*) filter (where deleted), min(position) filter (where deleted), sum(octet_length(sealed)) from public.noyce_jake_items;`), `1|10001|10100|${10001 * 32 + 40}`);
  // A computer that was off since before the deletion still has the item. It cannot write it back,
  // and `swept` tells it that it missed deletions.
  assert.equal(await s.run(`select count(*) from public.noyce_jake_items where name='${old}';`), '0');
  await refused(s.run(put(proof, 1, old, 1)), 'wrong_version');
  await refused(s.run(put(proof, 1, old, 2)), 'wrong_version');
});

it('deleting the account leaves no row, and nobody else loses any', async () => {
  const mine = await jake();
  const theirs = await jake();
  await Promise.all([mine, theirs].map(async ({ id, one, two, phone, s, proof }) => {
    await s.run(put(proof, 1, hex(32), 0));
    await s.run(send(proof, phone, hex(16)));
    // A removal, so there is a closing list too.
    await s.run(remove(proof, one, 2, [one, phone, 'recovery'], raw(proven().kept)));
    assert.equal(await s.run(`select count(*) from public.noyce_jake_devices where id='${two}';`), '0');
    await s.run(`select public.noyce_lost_device('${hex(16)}','Laptop');`);
    await s.run(`insert into public.spawnt_desktops(user_id,id) values ('${id}','${hex(16)}');
      insert into public.spawnt_device_requests(user_id,desktop_id,id,public_key,name) select user_id,id,'${hex(16)}','${hex(32)}','Phone' from public.spawnt_desktops;
      insert into public.noyce_credential_hosts(user_id,id,public_key) select user_id,id,'${hex(32)}' from public.spawnt_desktops;
      insert into public.noyce_credential_items(user_id,item,version,source_id) select user_id,'codex',1,id from public.spawnt_desktops;
      insert into public.gnomcode_push_subscription(user_id,endpoint,subscription) values ('${id}','https://push.example/a','{}');
      insert into public.gnomcode_push_delivery(user_id,event_id) values ('${id}','e');
      insert into public.gnomcode_reset_schedule(user_id,desktop_id,event_id,due_at,payload) values ('${id}','${hex(16)}','reset',now()+interval '1 hour','{}');
      insert into public.gnomcode_session_meta(user_id,session_id,agent,surface,project_name,started_at,last_event_at) values ('${id}','s','codex','cli','p',now(),now());
      insert into public.gnomcode_usage_record(user_id,dedup_key,session_id,"timestamp",model,cost_basis,pricing_version) values ('${id}','k','s',now(),'m','exact','1');`);
  }));
  // Every table in public that has an owner, so one that is added later is not forgotten here.
  const tables = (await admin.run(`select table_name from information_schema.columns where table_schema='public' and column_name='user_id' order by 1;`)).split('\n');
  assert.equal(tables.length, 16);
  const rows = async (id) => (await admin.run(`${tables.map((it) => `select '${it}', count(*) from public.${it} where user_id='${id}'`).join(' union all ')}
    union all select 'users', count(*) from auth.users where id='${id}' order by 1;`))
    .split('\n').map((it) => it.split('|')).map(([name, count]) => [name, Number(count)]);
  const kept = await rows(theirs.id);
  assert.ok(kept.every(([, count]) => count > 0), JSON.stringify(kept));
  await mine.s.run('select public.delete_my_account();');
  assert.deepEqual((await rows(mine.id)).filter(([, count]) => count > 0), []);
  assert.deepEqual(await rows(theirs.id), kept);
  // A sign-in that has not run out yet puts nothing back.
  await refused(mine.s.run(list(device())), 'signed_out', 'PT401');
  await refused(mine.s.run('select public.noyce_jake_start_over();'), 'signed_out', 'PT401');
});

it('a waiting device lists itself once with what its code makes, and only a device with the key answers it', async () => {
  const { id, one, two, s, proof } = await jake();
  const fresh = device();
  const [tag, answer] = [hex(32), hex(32)];
  const row = () => s.run(`select state, tag, answer, answered_by, answered_generation, octet_length(memory), public_key from public.noyce_jake_devices where id='${fresh.id}';`);
  await s.run(list(fresh, tag));
  assert.equal(await row(), `waiting|${tag}||||${''}|${fresh.key}`);
  // Listed again, also with what another code makes: the row that is there stays as it is. A
  // new code is a new key and so a new device.
  await assert.rejects(s.run(list(fresh, hex(32))), { code: '23505' });
  await assert.rejects(s.run(list({ ...fresh, name: 'Renamed', kind: 'phone' })), { code: '23505' });
  assert.equal(await row(), `waiting|${tag}||||${''}|${fresh.key}`);
  // Only what a keyed hash, a kind and a name look like.
  for (const bad of [{ tag: hex(16) }, { tag: hex(32).toUpperCase() }, { tag: 'the code' }, { kind: 'toaster' }, { name: '' }, { name: 'x'.repeat(81) }]) {
    const it = { ...device(), ...bad };
    await assert.rejects(s.run(list(it, it.tag)), { code: '23514' }, JSON.stringify(bad));
  }
  // Something that is only signed in answers nothing: not with a made-up proof, and not in the table.
  await unproven(s.run(seal(hex(32), one, { 1: [fresh.id] }, 3, { device: fresh.id, answer })));
  await unproven(s.run(seal(null, one, { 1: [fresh.id] }, 3, { device: fresh.id, answer })));
  await denied(s.run(`update public.noyce_jake_devices set answer='${answer}', answered_by='${one}', answered_generation=1, state='approved' where id='${fresh.id}';`));
  assert.equal(await row(), `waiting|${tag}||||${''}|${fresh.key}`);
  // All of it or nothing: an answer of another shape, a version of the list that is not the
  // next one, a device that is not listed.
  await assert.rejects(s.run(seal(proof, one, { 1: [fresh.id] }, 3, { device: fresh.id, answer: 'the code' })), { code: '23514' });
  await refused(s.run(seal(proof, one, { 1: [fresh.id] }, 2, { device: fresh.id, answer })), 'wrong_version');
  await refused(s.run(seal(proof, one, {}, 3, { device: hex(16), answer })), 'unknown_device', 'PT404');
  assert.equal(await s.run(`select roster_version, (select count(*) from public.noyce_jake_keys where recipient='${fresh.id}') from public.noyce_jake_holder;`), '3|0');
  assert.equal(await row(), `waiting|${tag}||||${''}|${fresh.key}`);
  // One call: its key, the list that names it, the answer its code is checked with, who gave
  // it and up to which generation, and what that device knows of the others.
  await s.run(seal(proof, two, { 1: [fresh.id] }, 3, { device: fresh.id, answer, memory: bytes(90) }));
  assert.equal(await row(), `approved|${tag}|${answer}|${two}|1|90|${fresh.key}`);
  assert.equal(await s.run(`select roster_version, (select sender from public.noyce_jake_keys where recipient='${fresh.id}') from public.noyce_jake_holder;`), `4|${two}`);
  // The same press again after a lost answer is told so: its key is there, and the device reads
  // that the answer in the row is its own.
  await refused(s.run(seal(proof, two, { 1: [fresh.id] }, 3, { device: fresh.id, answer, memory: bytes(90) })), 'already_sealed');
  await refused(s.run(seal(proof, two, {}, 3, { device: fresh.id, answer })), 'wrong_version');
  // Set up over SSH: let in with no code, so with no answer.
  const quiet = device();
  await s.run(list(quiet) + seal(proof, one, { 1: [quiet.id] }, 4, { device: quiet.id, memory: bytes(40) }));
  assert.equal(await s.run(`select state, answer is null, answered_by is null, answered_generation is null from public.noyce_jake_devices where id='${quiet.id}';`), 'approved|t|t|t');
  // Another account answers nothing here, with its own key or without one.
  const other = await jake();
  await assert.rejects(other.s.run(seal(other.proof, other.one, { 1: [fresh.id] }, 3, { device: fresh.id, answer: hex(32) })), { code: '23503' });
  await refused(other.s.run(seal(other.proof, other.one, {}, 3, { device: fresh.id, answer: hex(32) })), 'unknown_device', 'PT404');
  assert.equal(await row(), `approved|${tag}|${answer}|${two}|1|90|${fresh.key}`);
  assert.equal(await admin.run(`select count(*) from public.noyce_jake_devices where user_id='${id}';`), '5');
});

it('the list of devices is written one version at a time, with the current key, by a device that has it', async () => {
  const { one, phone, s, proof } = await jake();
  const row = () => s.run('select roster_version, roster_generation, roster_format, octet_length(roster) from public.noyce_jake_holder;');
  assert.equal(await row(), '3|1|1|60');
  await s.run(roster(proof, 3, { sealed: bytes(70) }));
  assert.equal(await row(), '4|1|1|70');
  // Two approved devices change it at once: one of them reads again.
  await refused(s.run(roster(proof, 3)), 'wrong_version');
  await refused(s.run(roster(proof, 5)), 'wrong_version');
  await refused(s.run(roster(proof, 'null')), 'wrong_version');
  // It does not need Jake: the computer that has him, another one and a phone all write it.
  await s.run(release(proof, 1));
  await s.run(roster(proof, 4, { sealed: bytes(80) }));
  assert.equal(await row(), '5|1|1|80');
  // Never without the proof of the key that is current.
  for (const wrong of [hex(32), null]) await unproven(s.run(roster(wrong, 5)));
  // What a newer Noyce wrote stays.
  await s.run(roster(proof, 5, { format: 2 }));
  await refused(s.run(roster(proof, 6)), 'newer_format');
  await refused(s.run(roster(proof, 6, { format: 0 })), 'newer_format');
  await refused(s.run(roster(proof, 6, { format: 'null' })), 'newer_format');
  await refused(s.run(roster(proof, 6, { format: 2, sealed: 'null' })), 'newer_format');
  await assert.rejects(s.run(roster(proof, 6, { format: 2, sealed: bytes(31) })), { code: '23514' });
  await assert.rejects(s.run(roster(proof, 6, { format: 2, sealed: bytes(32801) })), { code: '23514' });
  await s.run(roster(proof, 6, { format: 2, sealed: bytes(32800) }));
  assert.equal(await row(), '7|1|2|32800');
  // After a removal the list is the first of the new key, and the old proof writes none.
  const next = proven();
  await s.run(remove(proof, one, 2, [one, phone], raw(next.kept), { format: 2, roster: bytes(64) }));
  assert.equal(await row(), '1|2|2|64');
  await unproven(s.run(roster(proof, 1, { format: 2 })));
  await s.run(roster(next.proof, 1, { format: 2 }));
  assert.equal(await row(), '2|2|2|60');
  // The row itself is written by nobody.
  await denied(s.run(`update public.noyce_jake_holder set roster=${bytes(60)}, roster_version=9;`));
  const other = await signedIn(await account());
  await refused(other.run(roster(next.proof, 0)), 'not_set_up', 'PT404');
  assert.equal(await row(), '2|2|2|60');
});

it('a removal starts the next key, writes the closing list once and clears every other device, in one step', async () => {
  const { id, one, two, phone, s, proof } = await jake();
  const state = () => s.run(`select h.generation, h.holder, h.epoch, (select count(*) from public.noyce_jake_devices), (select count(*) from public.noyce_jake_keys where generation=h.generation and generation>1),
    (select count(*) from public.noyce_jake_keys where recipient='${two}'), h.roster_version, h.roster_generation, octet_length(h.roster), encode(h.proof,'hex'),
    (select string_agg(generation || ':' || octet_length(sealed), ',' order by generation) from public.noyce_jake_closed) from public.noyce_jake_holder h;`);
  const [first_, second, third] = [proven(proof), proven(), proven()];
  // A device that only waits, with a code on its screen.
  const waiting = device('phone');
  await s.run(list(waiting, hex(32)));
  const before = `1|${one}|1|4|0|1|3|1|60|${first_.kept}|`;
  assert.equal(await state(), before);
  // Nothing happens when a part of it is refused: the devices stay, no generation began, the
  // list is the one from before and no closing list is written.
  const next = raw(second.kept);
  for (const wrong of [hex(32), second.proof, null]) await unproven(s.run(remove(wrong, one, 2, [one, phone], next)));
  await refused(s.run(remove(proof, hex(16), 2, [one, phone], next)), 'unknown_device', 'PT404');
  for (const generation of [1, 3, 'null']) await refused(s.run(remove(proof, one, generation, [one, phone], next)), 'old_generation');
  await refused(s.run(remove(proof, one, 2, [one, phone], 'null')), 'incomplete');
  await refused(s.run(remove(proof, one, 2, [one, phone], next, { closed: 'null' })), 'incomplete');
  await refused(s.run(remove(proof, one, 2, [one, phone], next, { roster: 'null' })), 'incomplete');
  await refused(s.run(`select public.noyce_jake_remove(${raw(proof)},'${one}',2,null,'{}',${next},1,${bytes(61)},${bytes(60)});`), 'incomplete');
  await refused(s.run(remove(proof, one, 2, [one, phone], next, { format: 0 })), 'newer_format');
  await refused(s.run(remove(proof, one, 2, [], next)), 'already_sealed');
  await assert.rejects(s.run(remove(proof, one, 2, [one, hex(16)], next)), { code: '23503' });
  await assert.rejects(s.run(remove(proof, one, 2, [one, phone], next, { closed: bytes(31) })), { code: '23514' });
  await assert.rejects(s.run(remove(proof, one, 2, [one, phone], next, { roster: bytes(31) })), { code: '23514' });
  // A recovery copy only for a generation that has begun.
  const copy = () => s.run(`select encode(sealed,'hex') from public.noyce_jake_keys where generation=1 and recipient='recovery';`);
  const [old, fresh] = [await copy(), hex(90)];
  for (const bad of [{ 2: fresh }, { 0: fresh }, { one: fresh }, { '-1': fresh }]) {
    await refused(s.run(remove(proof, one, 2, [one, phone], next, { recovery: bad })), 'old_generation');
  }
  assert.equal(await state(), before);
  assert.equal(await copy(), old);

  // It names nobody to remove: whoever the next key is not sealed for is out, a device that
  // only waits included. The old recovery code opens nothing that is still read.
  await s.run(remove(proof, one, 2, [one, phone, 'recovery'], next, { recovery: { 1: fresh }, closed: bytes(70), roster: bytes(64) }));
  assert.equal(await state(), `2|${one}|1|2|3|0|1|2|64|${second.kept}|1:70`);
  assert.equal(await copy(), fresh);
  assert.equal(await s.run(`select count(*) from public.noyce_jake_devices where id in ('${two}','${waiting.id}');`), '0');
  // The same press again after a lost answer: its proof is that of the key before, so it is told
  // to follow first, and then finds that the key that began is its own. Nothing is done twice.
  await unproven(s.run(remove(proof, one, 2, [one, phone, 'recovery'], next, { recovery: { 1: fresh }, closed: bytes(70), roster: bytes(64) })));
  await refused(s.run(remove(second.proof, one, 2, [one, phone], raw(third.kept))), 'old_generation');
  assert.equal(await s.run(`select sender from public.noyce_jake_keys where generation=2 and recipient='${phone}';`), one);
  assert.equal(await state(), `2|${one}|1|2|3|0|1|2|64|${second.kept}|1:70`);
  // The closing list is written once and by the removal alone.
  await denied(s.run(`insert into public.noyce_jake_closed(user_id,generation,format,sealed) values ('${id}',2,1,${bytes(70)});`));
  await denied(s.run(`update public.noyce_jake_closed set sealed=${bytes(99)};`));
  await denied(s.run('delete from public.noyce_jake_closed;'));
  await assert.rejects(admin.run(`insert into public.noyce_jake_closed(user_id,generation,format,sealed) values ('${id}',1,1,${bytes(99)});`), { code: '23505' });

  // A device removes itself, and the one that has Jake loses him with it. The key it sealed for
  // the phone stays, and so does every closing list from before.
  await s.run(remove(second.proof, one, 3, [phone], raw(third.kept), { closed: bytes(71) }));
  assert.equal(await state(), `3||2|1|1|0|1|3|60|${third.kept}|1:70,2:71`);
  assert.equal(await s.run(`select sender from public.noyce_jake_keys where generation=3;`), one);
  // The last device leaves: its row goes with the list that no longer names it, no key begins
  // for nobody, and Jake stays sealed for the recovery code.
  await unproven(s.run(roster(second.proof, 1, { leave: phone })));
  await refused(s.run(roster(third.proof, 2, { leave: phone })), 'wrong_version');
  await s.run(roster(third.proof, 1, { sealed: bytes(62), leave: phone }));
  assert.equal(await state(), `3||2|0|0|0|2|3|62|${third.kept}|1:70,2:71`);
  assert.equal(await s.run(`select count(*) from public.noyce_jake_keys where recipient='recovery';`), '2');
  // Starting over leaves no list, no closing list and no proof.
  await s.run('select public.noyce_jake_start_over();');
  assert.equal(await s.run('select generation, roster_version, roster is null, proof is null, (select count(*) from public.noyce_jake_closed), (select count(*) from public.noyce_jake_keys) from public.noyce_jake_holder;'), '4|0|t|t|0|0');
});

it('starting over deletes Jake and nothing else, and no number is given out twice', async () => {
  const mine = await jake();
  const theirs = await jake();
  for (const { id, one, two, phone, s, proof } of [mine, theirs]) {
    await s.run(put(proof, 1, hex(32), 0) + send(proof, phone, hex(16)));
    await s.run(`insert into public.spawnt_desktops(user_id,id) values ('${id}','${hex(16)}');
      insert into public.noyce_credential_hosts(user_id,id,public_key) select user_id,id,'${hex(32)}' from public.spawnt_desktops where user_id='${id}';`);
    // A removal before, so there is a closing list, and three devices again after it.
    const next = proven();
    await s.run(remove(proof, one, 2, [one, phone], raw(next.kept)));
    const back = mine.devices.concat(theirs.devices).find((it) => it.id === two);
    await s.run(list(back) + seal(next.proof, one, { 2: [two] }, 1, { device: two }));
  }
  const tables = ['noyce_jake_devices', 'noyce_jake_keys', 'noyce_jake_items', 'noyce_jake_inbox', 'noyce_jake_closed', 'noyce_jake_holder', 'spawnt_desktops', 'noyce_credential_hosts'];
  const count = (id) => admin.run(`select concat_ws('|', ${tables.map((it) => `(select count(*) from public.${it} where user_id='${id}')`).join(', ')}, (select count(*) from auth.users where id='${id}'));`);
  assert.equal(await count(mine.id), '3|6|1|1|1|1|1|1|1');
  // Anybody signed in may: nobody has a key when every device is gone.
  const lost = await signedIn(mine.id);
  await lost.run('select public.noyce_jake_start_over();');
  assert.equal(await count(mine.id), '0|0|0|0|0|1|1|1|1');
  assert.equal(await count(theirs.id), '3|6|1|1|1|1|1|1|1');
  // The counters went on, so the computer that had him cannot write with what it still holds, and
  // the generation whose key a lost device has is no longer the current one. Nothing proves a
  // key any more, so no function takes anything from a device of before.
  assert.equal(await mine.s.run('select holder, epoch, generation, position, swept, items, bytes, roster_version, roster is null, proof is null from public.noyce_jake_holder;'), '|3|3|1|1|0|0|0|t|t');
  const one = mine.devices[0];
  await mine.s.run(list(one));
  for (const call of [put(mine.proof, 1, hex(32), 0), roster(mine.proof, 0), seal(mine.proof, one.id, { 3: [one.id] }, 0), remove(mine.proof, one.id, 4, [one.id], raw(proven().kept)), take(mine.proof, one.id, 3)]) {
    await unproven(mine.s.run(call));
  }
  for (const generation of [1, 2, 3, 5]) await refused(mine.s.run(first(one.id, generation, [one.id], raw(proven().kept))), 'old_generation');
  // A first device again: the generation after the counter, a new list, and Jake.
  const again = proven();
  await mine.s.run(first(one.id, 4, [one.id, 'recovery'], raw(again.kept)));
  assert.equal(await mine.s.run('select generation, roster_version, roster_generation from public.noyce_jake_holder;'), '4|1|4');
  await silent(mine.id);
  assert.equal(await mine.s.run(take(again.proof, one.id, 3)), '4');
  await mine.s.run(put(again.proof, 4, hex(32), 0, { generation: 4 }));
  // Twice does no harm, and an account that never had him has nothing to start over.
  await mine.s.run('select public.noyce_jake_start_over();');
  await mine.s.run('select public.noyce_jake_start_over();');
  assert.equal(await count(mine.id), '0|0|0|0|0|1|1|1|1');
  const other = await signedIn(await account());
  await refused(other.run('select public.noyce_jake_start_over();'), 'not_set_up', 'PT404');
  assert.equal(await count(theirs.id), '3|6|1|1|1|1|1|1|1');
});

it('the migrations can be run twice and the older checks still pass', async () => {
  const { id, one, s, proof } = await jake();
  await s.run(put(proof, 1, hex(32), 0) + roster(proof, 3));
  const run = (sql) => docker(['exec', '-i', '-e', `PGPASSWORD=${PASSWORD}`, DB, 'psql', '-Xq1', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-U', 'postgres', 'postgres'], sql);
  // The last one closes what the older ones open: whoever runs one of them again runs it too.
  for (const end of ['_jake_in_the_account.sql', '_jake_devices.sql', '_lost_device.sql']) {
    const [file] = readdirSync(new URL('../migrations/', import.meta.url)).filter((it) => it.endsWith(end));
    run(readFileSync(new URL(`../migrations/${file}`, import.meta.url)));
  }
  assert.equal(await s.run(`select count(*), (select roster_version from public.noyce_jake_holder), (select encode(proof,'hex') from public.noyce_jake_holder) from public.noyce_jake_items;`), `1|4|${proven(proof).kept}`);
  // Step 1 run again opens what it opened; step 2 after it closes that again.
  assert.equal(await callable('anon'), '');
  assert.equal(await callable('authenticated'), CALLS.join(','));
  const fresh = device();
  await denied(s.run(`insert into public.noyce_jake_devices(user_id,id,kind,name,public_key) values ('${id}','${fresh.id}','computer','x','${fresh.key}');`));
  await denied(s.run(`update public.noyce_jake_devices set name='x';`));
  await denied(s.run('delete from public.noyce_jake_devices;'));
  await denied(s.run(`select public.noyce_jake_take('${one}',1);`));
  run(readFileSync(new URL('account_devices.sql', import.meta.url)));
  run(readFileSync(new URL('notifications.sql', import.meta.url)));
});

// A proof of the review of Jake's devices of 2026-12-25, turned around. It was written to show
// that a removed device that is still signed in could start the next key and push the last list
// out, and passed while that held. Now it says what was promised, and passes only with the fix.
it('review: a removed device that is still signed in starts no key, writes no list and pushes no closing list out', async () => {
  const { id, one, two, phone, devices, s, proof } = await jake();
  const lists = () => s.run(`select generation, roster_version, roster_generation, octet_length(roster), encode(proof,'hex'),
    (select string_agg(generation || ':' || octet_length(sealed), ',' order by generation) from public.noyce_jake_closed),
    (select count(*) from public.noyce_jake_keys where generation > 2) from public.noyce_jake_holder;`);
  const listed = () => s.run(`select state from public.noyce_jake_devices where id='${phone}';`);
  // The removal of the phone as a computer does it: one call.
  const next = proven();
  await s.run(remove(proof, one, 2, [one, two, 'recovery'], raw(next.kept), { closed: bytes(71), roster: bytes(72) }));
  const after = `2|1|2|72|${next.kept}|1:71|0`;
  assert.equal(await lists(), after);
  assert.equal(await listed(), '');

  // The phone's sign-in still holds: another connection of the same account. It has the key that
  // ended, so the proof of that key, and whatever it makes up.
  const gone = await signedIn(id);
  // It may list itself again as a device that waits, like anybody who is signed in. That gives
  // it no key and puts it on no list.
  await gone.run(list(devices[2]));
  assert.equal(await listed(), 'waiting');
  for (const with_ of [proof, hex(32), null]) {
    // It starts no key: not for the computer that has not looked yet, not with a recovery copy
    // of its own, and not by removing itself or anybody else.
    await unproven(gone.run(remove(with_, phone, 3, [two, 'recovery'], raw(proven().kept))));
    await unproven(gone.run(remove(with_, phone, 3, [phone], raw(proven().kept))));
    // It adds no key of a generation in use, writes no list, and lets nobody in, itself included.
    await unproven(gone.run(seal(with_, phone, { 2: [phone] }, 1, { device: phone })));
    await unproven(gone.run(seal(with_, one, { 2: [phone] }, 1, { device: phone, answer: hex(32) })));
    await unproven(gone.run(roster(with_, 1, { sealed: bytes(73) })));
    await unproven(gone.run(roster(with_, 1, { leave: one })));
    // It takes Jake from nobody and writes nothing of him.
    await unproven(gone.run(take(with_, two, 1)));
    await unproven(gone.run(put(with_, 1, hex(32), 0, { generation: 2 })));
    await unproven(gone.run(send(with_, phone, hex(16), { generation: 2 })));
  }
  await refused(gone.run(first(phone, 3, [phone, 'recovery'], raw(proven().kept))), 'already_set_up');
  // And nothing in the tables: no key, no closing list, no list, no proof, no row of a device.
  for (const sql of [`insert into public.noyce_jake_keys(user_id,generation,recipient,sender,sealed) values ('${id}',3,'${two}','${phone}',${bytes(120)});`,
    `insert into public.noyce_jake_closed(user_id,generation,format,sealed) values ('${id}',2,1,${bytes(74)});`, `update public.noyce_jake_closed set sealed=${bytes(74)};`, 'delete from public.noyce_jake_closed;',
    `update public.noyce_jake_holder set generation=5, proof=${bytes(32)}, roster=${bytes(75)};`, `update public.noyce_jake_devices set state='approved' where id='${phone}';`, `delete from public.noyce_jake_devices where id='${one}';`]) {
    await denied(gone.run(sql));
  }
  // The list that says the phone was removed and the closing list are what they were.
  assert.equal(await lists(), after);
  assert.equal(await listed(), 'waiting');
  // The computers go on: the next removal clears the row that waits, and its closing list is the second.
  const third = proven();
  await s.run(remove(next.proof, two, 3, [one, two], raw(third.kept), { closed: bytes(76) }));
  assert.equal(await lists(), `3|1|3|60|${third.kept}|1:71,2:76|2`);
  assert.equal(await listed(), '');
  // The limit that stays, said in docs/remote-threat-model.md: whoever is signed in can start
  // over. That deletes Jake from the account and gives nobody a key: no closing list leads on
  // from the key the phone has, and each computer keeps its own copy.
  await gone.run(list(devices[2]));
  await gone.run('select public.noyce_jake_start_over();');
  assert.equal(await s.run('select generation, proof is null, roster is null, (select count(*) from public.noyce_jake_closed), (select count(*) from public.noyce_jake_keys), (select count(*) from public.noyce_jake_devices) from public.noyce_jake_holder;'), '4|t|t|0|0|0');
});
