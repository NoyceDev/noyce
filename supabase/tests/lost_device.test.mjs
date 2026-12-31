// I lost a device (20261226020000_lost_device.sql) against the real sign-in service, PostgREST and
// Postgres, each in a throwaway container.
//
//   node --test supabase/tests/lost_device.test.mjs
//
// It walks every rule and every function there is, so one that is added later without asking
// whether the sign-in still exists fails here, by name. Needs Docker and Node 22; without Docker
// every test is skipped by name, and in CI that is a failure.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes, createHash } from 'node:crypto';
import { missing, setup, startStack } from './stack.mjs';

if (missing && process.env.CI) throw new Error(`${missing}. In CI they have to run.`);
const it = (name, run) => test(name, { skip: missing || false }, run);
let on;
if (!missing) {
  before(setup(async () => { on = await startStack(); }), { timeout: 240_000 });
  after(() => on?.stop());
}

const hex = (bytes) => randomBytes(bytes).toString('hex');
const LIVE = 'noyce_session_live';
/** Every table of Noyce's. */
const TABLES = `select c.relname from pg_class c where c.relnamespace='public'::regnamespace and c.relkind in ('r','p') order by 1;`;
/** Every rule, with what it asks. */
const RULES = `select c.relname||'|'||p.polname||'|'||coalesce(pg_get_expr(p.polqual,p.polrelid),'')||'|'||coalesce(pg_get_expr(p.polwithcheck,p.polrelid),'')
  from pg_policy p join pg_class c on c.oid=p.polrelid where c.relnamespace='public'::regnamespace order by 1;`;
/** Every function a signed-in device can call that passes by the rules. Trigger functions cannot be called: they run inside a write the rules let through. */
const FUNCTIONS = `select p.oid::regprocedure||'|'||p.proname||'|'||coalesce((select string_agg('null::'||format_type(t,null),',' order by n) from unnest(p.proargtypes) with ordinality as a(t,n)),'')
  from pg_proc p where p.pronamespace='public'::regnamespace and p.prosecdef and p.prorettype<>'trigger'::regtype
  and has_function_privilege('authenticated',p.oid,'execute') and p.proname<>'${LIVE}' order by 1;`;
const lines = (text) => text.split('\n').filter(Boolean).map((it) => it.split('|'));

/** The rules that do not ask whether the sign-in still exists. */
const holes = async (session) => lines(await session.run(RULES))
  .filter(([, , reads, writes]) => (reads && !reads.includes(LIVE)) || (writes && !writes.includes(LIVE))).map(([table, name]) => `${table}.${name}`);
const as = (user, session) => `set local role authenticated; set local request.jwt.claims='${JSON.stringify({ sub: user, role: 'authenticated', ...(session && { session_id: session }) })}';`;

/** One row in every table for this account, as if every feature were in use. */
async function fill({ id }) {
  const [desk, other, lost, jake] = [hex(16), hex(16), hex(16), hex(16)];
  const sealed = `decode(repeat('00',120),'hex')`;
  await on.root.run(`begin; set local session_replication_role=replica;
    insert into public.spawnt_desktops(user_id,id,name) values ('${id}','${desk}','Desk'),('${id}','${other}','Server'),('${id}','${lost}','Laptop');
    insert into public.spawnt_device_requests(user_id,desktop_id,id,public_key,name) values ('${id}','${desk}','${hex(16)}','${hex(32)}','Phone 1'),('${id}','${other}','${hex(16)}','${hex(32)}','Phone 1');
    insert into public.gnomcode_push_subscription(user_id,endpoint,subscription) values ('${id}','https://push.example/${id}','{}');
    insert into public.gnomcode_push_delivery(user_id,event_id) values ('${id}','one');
      insert into public.gnomcode_reset_schedule(user_id,desktop_id,event_id,due_at,payload) values ('${id}','${hex(16)}','reset',now()+interval '1 hour','{}');
    insert into public.gnomcode_session_meta(user_id,session_id,agent,surface,project_name,started_at,last_event_at) values ('${id}','s','claude','cli','p',now(),now());
    insert into public.gnomcode_usage_record(user_id,dedup_key,session_id,"timestamp",model,cost_basis,pricing_version) values ('${id}','k','s',now(),'m','estimated','1');
    insert into public.noyce_credential_hosts(user_id,id,public_key) values ('${id}','${lost}','${hex(32)}');
    insert into public.noyce_credential_items(user_id,item,version,source_id) values ('${id}','codex',1,'${lost}');
    insert into public.noyce_jake_devices(user_id,id,kind,name,public_key) values ('${id}','${jake}','computer','Laptop','${hex(32)}');
    insert into public.noyce_jake_holder(user_id,generation) values ('${id}',4);
    insert into public.noyce_jake_keys(user_id,recipient,generation,sender,sealed) values ('${id}','${jake}',4,'${jake}',${sealed});
    insert into public.noyce_jake_items(user_id,name,version,generation,format,deleted,sealed,position,epoch) values ('${id}','${hex(32)}',1,4,1,false,${sealed},1,1);
    insert into public.noyce_jake_inbox(user_id,id,sender,generation,format,sealed) values ('${id}','${hex(16)}','${jake}',4,1,${sealed});
    insert into public.noyce_jake_closed(user_id,generation,format,sealed) values ('${id}',3,1,${sealed});
    insert into public.noyce_lost(user_id,step,press,name) values ('${id}',1,'${hex(16)}','An older one');
    commit;`);
  return { desk, other, lost, jake };
}
const step = (token, body) => on.ask('/rest/v1/rpc/noyce_lost_device', { token, method: 'POST', body: { p_press: hex(16), p_name: 'Laptop', ...body } });

it('every rule of every table asks whether the sign-in still exists', async (t) => {
  const tables = lines(await on.admin.run(TABLES)).flat();
  const rules = lines(await on.admin.run(RULES));
  assert.equal(await on.admin.run(`select count(*) from pg_class c where c.relnamespace='public'::regnamespace and c.relkind in ('r','p') and not c.relrowsecurity;`), '0');
  assert.deepEqual(tables.filter((it) => !rules.some(([table]) => table === it)), [], 'a table without a rule');
  assert.deepEqual(await holes(on.admin), []);
  t.diagnostic(`${rules.length} rules on ${tables.length} tables: ${tables.join(', ')}`);
  // The walk itself: a table added later without the question is found.
  await on.admin.run('begin;');
  await on.admin.run(`create table public.noyce_later(user_id uuid); alter table public.noyce_later enable row level security;
    create policy later_owner on public.noyce_later for all to authenticated using ((select auth.uid())=user_id) with check ((select auth.uid())=user_id);`);
  assert.deepEqual(await holes(on.admin), ['noyce_later.later_owner']);
  await on.admin.run('rollback;');
});

it('every function that passes by the rules refuses a sign-in that was ended, before anything else', async (t) => {
  const account = await on.account();
  const { jake } = await fill(account);
  const functions = lines(await on.admin.run(FUNCTIONS));
  assert.ok(functions.length >= 12, String(functions.length));
  const ended = '00000000-0000-4000-8000-000000000000';
  const call = async (name, args, claims, before = '') => {
    try {
      await on.root.run(`begin; ${before} ${claims} select public.${name}(${args});`);
      return 'done';
    } catch (error) { return `${error.code} ${error.message}`; } finally { await on.root.run('rollback;'); }
  };
  for (const [signature, name, args] of functions) {
    assert.equal(await call(name, args, as(account.id, ended)), 'PT401 signed_out', signature);
    // A token from before sessions had ids, or one somebody made without it.
    assert.equal(await call(name, args, as(account.id)), 'PT401 signed_out', `${signature} without a session id`);
    // Without the question each of them would do its work, or complain about something else.
    const without = `create or replace function public.noyce_signed_in() returns uuid language sql stable security definer set search_path='' as 'select auth.uid()';`;
    assert.notEqual(await call(name, args, as(account.id, ended), without), 'PT401 signed_out', `${signature} is refused by something else`);
  }
  assert.equal(await on.admin.run(`select count(*) from public.noyce_jake_devices where user_id='${account.id}' and id='${jake}';`), '1');
  t.diagnostic(`${functions.length} functions: ${functions.map(([it]) => it).join(', ')}`);
});

it('each rule by itself is what keeps an ended sign-in out of its table', async (t) => {
  const account = await on.account();
  await fill(account);
  const ended = as(account.id, '00000000-0000-4000-8000-000000000000');
  const rows = async (table, before = '') => {
    try {
      const said = await on.root.run(`begin; ${before} ${ended} select count(*) from public.${table};`);
      return Number(said);
    } finally { await on.root.run('rollback;'); }
  };
  const tried = [];
  for (const [table, name, reads] of lines(await on.admin.run(RULES))) {
    assert.equal(await rows(table), 0, table);
    const plain = `alter policy ${name} on public.${table} using ((select auth.uid())=user_id);`;
    assert.ok(reads.includes('user_id'), table);
    assert.notEqual(await rows(table, plain), 0, `${table} is empty for another reason, so this proves nothing`);
    tried.push(table);
  }
  t.diagnostic(`without its rule an ended sign-in would read: ${tried.join(', ')}`);
});

it('the step ends every sign-in but the one that asks, now and not when the token runs out', async (t) => {
  const me = await on.account();
  const ids = await fill(me);
  const stranger = await on.account();
  await fill(stranger);
  const [phone, laptop, server] = [await on.signIn(me, 'Mozilla/5.0 (Linux; Android 16) Chrome/140'), await on.signIn(me), await on.signIn(me)];
  // The laptop has a second sign-in, in its browser. A note on one row would miss it.
  const browser = await on.signIn(me);
  const other = await on.signIn(stranger);
  const tables = lines(await on.admin.run(TABLES)).flat();
  for (const table of tables) {
    const { status, body } = await on.ask(`/rest/v1/${table}?select=*`, { token: laptop.access_token });
    assert.deepEqual([status, body.length > 0], [200, true], `${table} before the step`);
  }

  const done = await step(phone.access_token, { p_desktop: ids.lost, p_jake: ids.jake });
  assert.equal(done.status, 200, JSON.stringify(done.body));
  assert.deepEqual([done.body.step, done.body.name, done.body.desktops, done.body.jake_devices], [2, 'Laptop', [ids.lost], [ids.jake]]);
  assert.deepEqual(done.body.sessions.map((it) => it.mine), [true]);

  const tried = [];
  for (const [who, gone] of [['laptop', laptop], ['its browser', browser], ['server', server]]) {
    const token = gone.access_token;
    // The token itself still holds for an hour. It is worth nothing.
    assert.ok(on.claims(token).exp * 1000 > Date.now() + 3_000_000);
    for (const table of tables) {
      const read = await on.ask(`/rest/v1/${table}?select=*`, { token });
      assert.deepEqual([read.status, read.body], [200, []], `${who} reads ${table}`);
      for (const [method, path, body] of [['POST', table, { user_id: me.id }], ['PATCH', `${table}?user_id=eq.${me.id}`, { user_id: me.id }], ['DELETE', `${table}?user_id=eq.${me.id}`, undefined]]) {
        const wrote = await on.ask(`/rest/v1/${path}`, { token, method, body });
        assert.ok(wrote.status === 401 || wrote.status === 403 || (wrote.status < 300 && wrote.body?.length === 0) || (method === 'POST' && ['23502', '23503'].includes(wrote.body?.code)), `${who} ${method} ${table}: ${wrote.status} ${JSON.stringify(wrote.body)}`);
        if (who === 'laptop') tried.push(`${method} ${table}`);
      }
    }
    // Whole rows, so that nothing but the rule can refuse them.
    const desktop = await on.ask('/rest/v1/spawnt_desktops', { token, method: 'POST', body: { user_id: me.id, id: hex(16), name: 'Back again' } });
    assert.deepEqual([desktop.status, desktop.body.code], [403, '42501'], who);
    const request = await on.ask('/rest/v1/spawnt_device_requests', { token, method: 'POST', body: { user_id: me.id, desktop_id: ids.desk, id: hex(16), public_key: hex(32), name: 'Phone 1' } });
    assert.deepEqual([request.status, request.body.code], [403, '42501'], who);
    for (const [name, body] of [['noyce_lost_state', {}], ['delete_my_account', {}], ['noyce_lost_device', { p_press: hex(16), p_name: 'x' }], ['noyce_jake_start_over', {}]]) {
      const called = await on.ask(`/rest/v1/rpc/${name}`, { token, method: 'POST', body });
      assert.deepEqual([called.status, called.body.message], [401, 'signed_out'], `${who} calls ${name}`);
      if (who === 'laptop') tried.push(`rpc ${name}`);
    }
    const renewed = await on.renew(gone);
    assert.deepEqual([renewed.status, renewed.body.error_code], [400, 'refresh_token_not_found'], `${who} renews`);
    const user = await on.ask('/auth/v1/user', { token });
    assert.deepEqual([user.status, user.body.error_code], [403, 'session_not_found'], `${who} asks who it is`);
  }
  t.diagnostic(`the lost laptop tried: ${tried.join(', ')}`);

  // Remote is empty, the lost computer and its sign-in sync are gone, everything else is there.
  const count = (table, where = '') => on.admin.run(`select count(*) from public.${table} where user_id='${me.id}' ${where};`);
  assert.equal(await count('spawnt_device_requests'), '0');
  assert.equal(await count('gnomcode_push_subscription'), '0');
  assert.equal(await count('spawnt_desktops', `and id='${ids.lost}'`), '0');
  assert.equal(await count('noyce_credential_hosts'), '0');
  assert.equal(await count('spawnt_desktops'), '2');
  assert.equal(await count('noyce_jake_items'), '1');
  // The one that asked goes on, also after its next renewal. So does everybody else's account.
  const again = await on.renew(phone);
  assert.equal(again.status, 200);
  assert.equal((await on.ask('/rest/v1/spawnt_desktops?select=id', { token: again.body.access_token })).body.length, 2);
  assert.equal((await on.ask('/rest/v1/spawnt_device_requests?select=id', { token: other.access_token })).body.length, 2);
  assert.equal((await on.renew(other)).status, 200);
  // The server signs in again and is told what happened.
  const back = await on.signIn(me);
  const state = await on.ask('/rest/v1/rpc/noyce_lost_state', { token: back.access_token, method: 'POST', body: {} });
  assert.deepEqual([state.body.step, state.body.name, state.body.sessions.length], [2, 'Laptop', 2]);
});

it('the same press counts once, another one ends what signed in since', async () => {
  const me = await on.account();
  const phone = await on.signIn(me);
  const press = hex(16);
  assert.equal((await step(phone.access_token, { p_press: press })).body.step, 1);
  const back = await on.signIn(me);
  // The answer was lost, so the phone sends it again. The computer that came back stays.
  assert.equal((await step(phone.access_token, { p_press: press })).body.step, 1);
  assert.equal((await on.renew(back)).status, 200);
  const next = await step(phone.access_token);
  assert.equal(next.body.step, 2);
  assert.equal((await on.renew(back)).status, 400);
});

it('what the marker says only ever asks more of a device', async () => {
  const me = await on.account();
  const { jake, lost } = await fill(me);
  const thief = await on.signIn(me);
  const was = (await step(thief.access_token, { p_jake: jake, p_desktop: lost })).body;
  // Signed in again with one click in its browser, it cannot take that back.
  const later = (await step(thief.access_token)).body;
  assert.deepEqual([later.step, later.jake_devices, later.desktops], [was.step + 1, [jake], [lost]]);
  for (const [method, body] of [['PATCH', { step: 1, jake_devices: [] }], ['DELETE', undefined], ['POST', { user_id: me.id, step: 1, press: hex(16), name: 'x' }]]) {
    const wrote = await on.ask(`/rest/v1/noyce_lost?user_id=eq.${me.id}`, { token: thief.access_token, method, body });
    assert.deepEqual([wrote.status, wrote.body.code], [403, '42501'], method);
  }
});

it('a lost device cannot push its own name out, and when there is no room every device is in doubt', async () => {
  const ANY = '0'.repeat(32);
  const names = async (token, first, then) => {
    let last;
    for (const it of [...first, ...then]) {
      const { status, body } = await step(token, it);
      assert.equal(status, 200, JSON.stringify(body));
      last = body;
    }
    return last;
  };
  const others = () => Array.from({ length: 40 }, () => ({ p_jake: hex(16), p_desktop: hex(16) }));
  const lost = { p_jake: hex(16), p_desktop: hex(16) };
  // The person says which one it was, and whoever has it takes the step 40 times for others.
  let me = await on.account();
  let said = await names((await on.signIn(me)).access_token, [lost], others());
  // The other way round: 40 names are there before the person says which one it was.
  me = await on.account();
  const late = await names((await on.signIn(me)).access_token, others(), [lost]);
  assert.deepEqual([said.step, late.step], [41, 41]);
  for (const [list, id] of [['jake_devices', lost.p_jake], ['desktops', lost.p_desktop]]) {
    assert.ok(said[list].includes(id), `${list} lost the name`);
    for (const it of [said, late]) assert.deepEqual([it[list].includes(ANY), it[list].length, new Set(it[list]).size], [true, 32, 32], list);
  }
  // A few names leave nobody else in doubt, and the same one twice is there once.
  me = await on.account();
  const token = (await on.signIn(me)).access_token;
  said = await names(token, [lost, lost, { p_jake: ANY }], [{ p_jake: ANY }]);
  assert.deepEqual([said.jake_devices, said.desktops], [[ANY, lost.p_jake], [lost.p_desktop]]);
});

it('two devices that press at the same moment: one of them stays signed in', async () => {
  const me = await on.account();
  const all = [await on.signIn(me), await on.signIn(me), await on.signIn(me)];
  const said = (await Promise.all(all.map((it) => step(it.access_token)))).map((it) => it.status).sort();
  assert.deepEqual(said, [200, 401, 401]);
  assert.equal(await on.admin.run(`select count(*) from auth.sessions where user_id='${me.id}';`), '1');
});

it('a sign-in that is being renewed while the step runs is ended too', async () => {
  const me = await on.account();
  const phone = await on.signIn(me);
  const laptops = await Promise.all(Array.from({ length: 6 }, () => on.signIn(me)));
  const [, ...renewed] = await Promise.all([step(phone.access_token), ...laptops.map((it) => on.renew(it))]);
  for (const it of renewed.filter((it) => it.status === 200)) {
    const read = await on.ask('/rest/v1/rpc/noyce_lost_state', { token: it.body.access_token, method: 'POST', body: {} });
    assert.equal(read.status, 401);
    assert.equal((await on.renew(it.body)).status, 400);
  }
  assert.equal(await on.admin.run(`select count(*) from auth.sessions where user_id='${me.id}';`), '1');
});

it('nobody without a sign-in calls any of it, and an account can still be deleted', async () => {
  for (const name of ['noyce_lost_state', 'noyce_lost_device', 'noyce_signed_in', LIVE]) {
    const body = name === 'noyce_lost_device' ? { p_press: hex(16), p_name: 'x' } : {};
    const called = await on.ask(`/rest/v1/rpc/${name}`, { method: 'POST', body });
    assert.deepEqual([called.status, called.body.code], [401, '42501'], name);
  }
  const me = await on.account();
  await fill(me);
  const phone = await on.signIn(me);
  assert.equal((await on.ask('/rest/v1/rpc/delete_my_account', { token: phone.access_token, method: 'POST', body: {} })).status, 204);
  for (const table of lines(await on.admin.run(TABLES)).flat()) {
    assert.equal(await on.admin.run(`select count(*) from public.${table} where user_id='${me.id}';`), '0', table);
  }
  assert.equal(await on.admin.run(`select count(*) from auth.users where id='${me.id}';`), '0');
});

it('applied a second time it changes nothing', async () => {
  const before = createHash('sha256').update(await on.admin.run(RULES)).digest('hex');
  on.apply('20261226020000_lost_device.sql');
  assert.equal(createHash('sha256').update(await on.admin.run(RULES)).digest('hex'), before);
});
