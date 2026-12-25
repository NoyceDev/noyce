// A stolen laptop, the whole way, with nothing stood in for but the relay: two real computers
// (the noyce program, each in a home of its own), phones that run the phone's own code, and the
// account as a Supabase project runs it: its sign-in service, PostgREST and Postgres with the
// real migrations (supabase/tests/stack.mjs). The thief has everything that was on the laptop:
// its running Noyce with Jake's key, its browser with a connection to the other computer, their
// tokens, and a browser that signs in again with one click. With the key it makes Jake's next one. Needs Docker and a built noyce
// (NOYCE_BINARY). Nothing leaves this machine, and no Supabase project is touched.
import { type ChildProcess, spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { expect, test } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { type Away, startCloud } from './machines';

test.describe.configure({ mode: 'serial', timeout: 120_000 });

type Json = Record<string, unknown>;
type Signed = { access_token: string; refresh_token: string; expires_at: number };
type Stand = { there: boolean; ms: number; state: string; reason: string; desktop: string; lost: string[]; signedIn: boolean; jake: number[] };
type View = Json & { state?: string; me?: string; code?: string; devices?: { id: string; name: string }[]; confirm?: { staying: { id: string; key: string }[] }; removed?: string; generation?: number; phone?: { id: string; code: string }; asks?: { id: string; lost: boolean } | null };
type Lost = Json & { signed_in: boolean; done?: boolean; step?: number; jake_left?: { id: string }[]; asking?: { id: string; name: string; code: string; computer: string }[]; computers?: { id: string }[] };
type Stack = {
  url: string; key: string; password: string; admin: { run(sql: string): Promise<string> };
  account(): Promise<{ id: string; email: string }>; signIn(who: { email: string }, agent?: string): Promise<Signed>;
  renew(signed: Signed): Promise<{ status: number }>; stop(): Promise<void>;
  ask(at: string, how: { token: string; method?: string; body?: unknown }): Promise<{ status: number; body: Json & Json[] }>;
};

const [LAPTOP, TOWER] = ['a'.repeat(32), 'b'.repeat(32)];
let on: Stack, relay: Away, me: { id: string; email: string };
let laptop: Daemon, tower: Daemon;
const signed: Record<string, Signed> = {};
let laptopInJake = '', towerInJake = '', phoneInJake = '';
/** What was measured, for the report of the run. */
const measured: Json = {};

/** A phone or browser that is signed in with this session. */
class Phone {
  private readonly child: ChildProcess;
  private readonly said: AsyncIterator<string>;
  constructor() {
    this.child = spawn(process.execPath, [path.join(__dirname, 'lost-phone.mjs')], { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, PHONE_ACCOUNT: on.url, PHONE_KEY: on.key } });
    this.said = createInterface({ input: this.child.stdout! })[Symbol.asyncIterator]();
  }
  async ask<T = Stand>(op: string, more: Json = {}): Promise<T> {
    this.child.stdin!.write(`${JSON.stringify({ op, more })}\n`);
    const { ok, error } = JSON.parse((await this.said.next()).value) as { ok: T; error?: string };
    if (error) throw new Error(error);
    return ok;
  }
  stop() { this.child.kill(); }
}
let phone: Phone, browser: Phone, back: Phone, tablet: Phone;

async function api<T = Json>(at: Daemon, route: string, body?: Json): Promise<T> {
  const reply = await fetch(`${at.base}/api/v1/${route}`, { method: body ? 'POST' : 'GET', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
  return await reply.json() as T;
}
const jake = (at: Daemon, op: string, more: Json = {}) => api<View>(at, 'command', { type: 'jake_devices', op, ...more });
const waiting = async (at: Daemon) => (await api<{ waiting?: { id: string; name: string; code: string }[] }>(at, 'remote/devices')).waiting ?? [];
const codeIn = (it: Stand) => it.reason.slice(-11);
const everywhere = { timeout: 45_000, intervals: [250] };

/** One of the person's computers, signed in with a session of its own and with Remote on. */
async function computer(id: string, name: string, session: Signed): Promise<Daemon> {
  const daemon = await startDaemon({
    noAgents: true,
    seedWith: async (home) => {
      await mkdir(path.join(home, 'remote-devices', me.id), { recursive: true });
      await writeFile(path.join(home, 'remote-devices', me.id, 'devices.json'), JSON.stringify({ desktop: id, approved: {} }), { mode: 0o600 });
      await writeFile(path.join(home, 'session.json'), JSON.stringify({ ...session, token_type: 'bearer', user: me }), { mode: 0o600 });
    },
    env: {
      NOYCE_SUPABASE_URL: on.url, NOYCE_SUPABASE_KEY: on.key, NOYCE_TEST_ALLOW_LOOPBACK_HTTP: '1', NOYCE_AUTO_UPDATE: '0',
      NOYCE_REMOTE_RELAY_URL: `ws://${relay.url}/relay`, NOYCE_TEST_LEASE_API: `http://${relay.url}`, HTTPS_PROXY: `http://${relay.url}`, COMPUTERNAME: name,
    },
  });
  expect(await api(daemon, 'remote/devices', { type: 'enable_account_access', remote_access_confirmed: true })).toMatchObject({ account_access: true });
  return daemon;
}

test.beforeAll(async () => {
  test.setTimeout(180_000);
  const { missing, startStack } = await import('../../supabase/tests/stack.mjs');
  // CI runs it on Linux. There a skip would be a test nobody ran.
  if (missing && process.env.CI && process.platform === 'linux') throw new Error(`${missing}. In CI on Linux it has to run.`);
  test.skip(Boolean(missing), missing);
  [relay, on] = await Promise.all([startCloud(), startStack() as Promise<Stack>]);
  me = await on.account();
  for (const who of ['laptop', 'tower', 'phone', 'browser']) signed[who] = await on.signIn(me);
  [laptop, tower] = await Promise.all([computer(LAPTOP, 'LAPTOP', signed.laptop), computer(TOWER, 'TOWER', signed.tower)]);
  [phone, browser] = [new Phone(), new Phone()];
  await Promise.all([phone.ask('sign', signed.phone), browser.ask('sign', signed.browser)]);
});

test.afterAll(async () => {
  for (const it of [phone, browser, back, tablet]) it?.stop();
  await Promise.all([laptop, tower].map((it) => it?.stop()));
  relay?.stop();
  await on?.stop();
  if (Object.keys(measured).length) console.log(`measured: ${JSON.stringify(measured)}`);
});

test('before: the laptop has Jake\u2019s key, and its browser opens the other computer without a yes', async () => {
  const first = await jake(laptop, 'set_up');
  expect(first.state, JSON.stringify(first)).toBe('ready');
  await jake(laptop, 'recovery_saved');
  laptopInJake = first.me!;
  const asks = await jake(tower, 'join');
  expect(asks.code, JSON.stringify(asks)).toBeTruthy();
  expect(await jake(laptop, 'approve', { code: asks.code })).toMatchObject({ type: 'jake_devices', state: 'ready' });
  await expect.poll(async () => (await jake(tower, 'look')).state, everywhere).toBe('ready');
  towerInJake = (await jake(tower, 'state')).me!;

  // The phone was at the laptop last, and reads Jake too.
  expect(await phone.ask('go', { desktop: LAPTOP })).toMatchObject({ there: true, desktop: LAPTOP });
  const mine = await phone.ask<View>('jake', { op: 'join' });
  phoneInJake = mine.phone!.id;
  expect(await jake(laptop, 'approve', { code: mine.phone!.code })).toMatchObject({ state: 'ready' });
  await expect.poll(async () => { await phone.ask('jake', { op: 'state' }); return (await phone.ask('state')).jake; }, everywhere).toEqual([1]);
  // The tower has seen it before anything is lost.
  await expect.poll(async () => (await jake(tower, 'look')).devices!.map((it) => it.id), everywhere).toContain(phoneInJake);

  expect(await browser.ask('go', { desktop: TOWER })).toMatchObject({ there: true, desktop: TOWER });
  expect(await phone.ask<Lost>('view')).toMatchObject({ signed_in: true, set_up: true, step: 0, asking: [], jake_left: [] });
});

test('the step from the phone: the laptop and its browser are out at once, everywhere', async () => {
  const since = Date.now();
  const done = await phone.ask<Lost>('lose', { name: 'LAPTOP', desktop: LAPTOP, jake: laptopInJake });
  measured.step_ms = Date.now() - since;
  expect(done).toMatchObject({ done: true, step: 1, owed: null, jake_left: [{ id: laptopInJake }] });
  expect(done.computers!.map((it) => it.id)).toEqual([TOWER]);

  // The connection it had open is closed by the other computer itself.
  const closed = await browser.ask('wait', { until: 'closed', ms: 45_000 });
  expect(closed.there).toBe(true);
  measured.open_room_closed_after_ms = Date.now() - since;
  // Both computers say that they were signed out, and that nobody did it there.
  for (const at of [laptop, tower]) await expect.poll(() => api(at, 'auth/session'), everywhere).toMatchObject({ paired: false, ended: true });
  measured.computers_signed_out_after_ms = Date.now() - since;

  // The old tokens hold for an hour more and open nothing.
  const tables = (await on.admin.run('select c.relname from pg_class c where c.relnamespace=\'public\'::regnamespace and c.relkind=\'r\' order by 1;')).split('\n');
  for (const who of ['laptop', 'browser', 'tower']) {
    const token = signed[who].access_token;
    for (const table of tables) expect(await on.ask(`/rest/v1/${table}?select=*`, { token }), `${who} reads ${table}`).toEqual({ status: 200, body: [] });
    expect((await on.ask('/rest/v1/spawnt_device_requests', { token, method: 'POST', body: { user_id: me.id, desktop_id: TOWER, id: 'e'.repeat(32), public_key: 'e'.repeat(64), name: 'Phone 1' } })).status, who).toBe(403);
    for (const name of ['noyce_lost_state', 'delete_my_account']) expect((await on.ask(`/rest/v1/rpc/${name}`, { token, method: 'POST', body: {} })).body, `${who} calls ${name}`).toMatchObject({ message: 'signed_out' });
  }
  measured.tables_tried_with_three_old_tokens = tables.length;
  // The renewed ones too: the programs renewed theirs only from this sign-in service.
  expect((await on.renew(signed.browser)).status).toBe(400);
  const out = await browser.ask('go', { ms: 20_000, until: 'signed-out' });
  expect([out.there, out.signedIn]).toEqual([true, false]);
});

test('the thief signs in again with one click, and no computer lets him in', async () => {
  // The tower is the person's: they sign in there again. The laptop's browser signs in as well,
  // and so does its Noyce, which still has Jake's key.
  for (const at of [tower, laptop]) expect(await api(at, 'auth/signin', { email: me.email, password: on.password })).not.toHaveProperty('error');
  signed.back = await on.signIn(me);
  back = new Phone();
  await back.ask('sign', signed.back);
  await expect.poll(async () => (await on.ask('/rest/v1/spawnt_desktops?select=id', { token: signed.back.access_token })).body.map((it) => it.id).sort(), everywhere).toEqual([LAPTOP, TOWER]);

  const asks = await back.ask('go', { desktop: TOWER, until: 'code', ms: 30_000 });
  expect(asks.there, JSON.stringify(asks)).toBe(true);
  await expect.poll(async () => (await waiting(tower)).map((it) => it.code), everywhere).toContain(codeIn(asks));
  const row = (await waiting(tower)).find((it) => it.code === codeIn(asks))!;
  const at = `/rest/v1/spawnt_device_requests?desktop_id=eq.${TOWER}&id=eq.${row.id}`;

  // The laptop has Jake's key. It was reported lost, so it cannot say yes.
  expect(await api(laptop, 'remote/lost', { type: 'vouch', computer: TOWER, device_id: row.id, code: row.code })).toMatchObject({ type: 'error', message: expect.stringContaining('was reported lost') });
  // The thief writes to the account what a computer writes when it let somebody in, and a yes in the phone's name.
  const wrote = await on.ask(at, { token: signed.back.access_token, method: 'PATCH', body: { state: 'approved', vouch: { by: phoneInJake, marks: { [towerInJake]: '0'.repeat(42) } }, offer: { room: row.id, key: '1'.repeat(64), relay: `ws://${relay.url}/relay`, protocol_version: 3 } } });
  expect(wrote.status).toBe(200);
  const still = await back.ask('go', { ms: 15_000 });
  expect(still.there, 'the tower did not let the thief in').toBe(false);
  measured.thief_tried_for_ms = still.ms;
  expect((await waiting(tower)).map((it) => it.id)).toContain(row.id);
  // The person keeps him out, and he asks anew: still not let in.
  await api(tower, 'remote/devices', { type: 'remove_device', device_id: row.id });
  expect((await back.ask('go', { ms: 12_000 })).there).toBe(false);
});

test('the person\u2019s phone goes to the tower and not to the lost laptop, and its own yes counts: the tower knew it before', async () => {
  const there = await phone.ask('go', { ms: 45_000 });
  expect(there, JSON.stringify(there)).toMatchObject({ there: true, desktop: TOWER, lost: [LAPTOP] });
  measured.phone_in_by_its_own_yes_ms = there.ms;
});

test('the lost laptop lets its browser read Jake and makes his next key, and the tower takes none of it', async () => {
  // The step took the laptop off the account's list, so it came back with Remote off. At the laptop
  // the thief can turn it on and say yes to anything. A wrong code is none there either.
  expect(await api(laptop, 'remote/devices', { type: 'enable_account_access', remote_access_confirmed: true })).toMatchObject({ account_access: true });
  const asks = await back.ask('go', { desktop: LAPTOP, until: 'code', ms: 30_000 });
  expect(asks.there, JSON.stringify(asks)).toBe(true);
  let row: { id: string; code: string } | undefined;
  await expect.poll(async () => { row = (await waiting(laptop)).find((it) => it.code === codeIn(asks)); return Boolean(row); }, everywhere).toBe(true);
  expect(await api(laptop, 'remote/devices', { type: 'let_in', device_id: row!.id, code: 'AAAAA-AAAAA' })).toHaveProperty('error');
  await api(laptop, 'remote/devices', { type: 'let_in', device_id: row!.id, code: row!.code });
  expect(await back.ask('wait', { ms: 45_000 })).toMatchObject({ there: true, desktop: LAPTOP });
  const its = (await back.ask<View>('jake', { op: 'join' })).phone!;
  expect(await jake(laptop, 'approve', { code: its.code })).toMatchObject({ state: 'ready' });
  await expect.poll(async () => { await back.ask('jake', { op: 'state' }); return (await back.ask('state')).jake; }, everywhere).toEqual([1]);

  // It is one of Jake's devices now and says its own yes. The tower did not know it before the loss.
  const again = await back.ask('go', { desktop: TOWER, until: 'code', ms: 30_000 });
  expect(again.there, JSON.stringify(again)).toBe(true);
  const wrote = (await on.ask(`/rest/v1/spawnt_device_requests?desktop_id=eq.${TOWER}&select=vouch`, { token: signed.back.access_token })).body as unknown as { vouch: { by: string } | null }[];
  expect(wrote.map((it) => it.vouch?.by)).toContain(its.id);

  // The laptop starts the next key, which it has and the tower was given too.
  const keep = (await jake(laptop, 'remove', { device: its.id })).confirm!.staying.map(({ id, key }) => ({ id, key }));
  expect(await jake(laptop, 'remove', { device: its.id, keep })).toMatchObject({ removed: its.id, generation: 2 });
  const asked = await jake(tower, 'look');
  expect(asked, JSON.stringify(asked)).toMatchObject({ state: 'cannot', generation: 1, asks: { id: laptopInJake, lost: true } });
  const now = (await waiting(tower)).find((it) => it.code === codeIn(again))!;
  expect(await api(laptop, 'remote/lost', { type: 'vouch', computer: TOWER, device_id: now.id, code: now.code })).toMatchObject({ type: 'error' });
  expect((await back.ask('go', { ms: 12_000 })).there).toBe(false);
  // The person's phone stays connected meanwhile.
  expect(await phone.ask('wait', { ms: 5_000 })).toMatchObject({ there: true, desktop: TOWER });
});

test('the laptop is taken off Jake at the tower, which goes on, and one of his devices says yes for another', async () => {
  expect((await api<Lost>(tower, 'remote/lost')).jake_left!.map((it) => it.id)).toEqual([laptopInJake]);
  const question = await jake(tower, 'remove', { device: laptopInJake });
  const keep = question.confirm!.staying.map(({ id, key }) => ({ id, key }));
  expect(keep).toHaveLength(2);
  expect(await jake(tower, 'remove', { device: laptopInJake, keep })).toMatchObject({ removed: laptopInJake, state: 'ready', generation: 3, asks: null });
  expect((await api<Lost>(tower, 'remote/lost')).jake_left).toEqual([]);
  await expect.poll(async () => { await phone.ask('jake', { op: 'look' }); return (await phone.ask('state')).jake.at(-1); }, everywhere).toBe(3);

  // A new tablet of the person's: the phone says yes, nobody walks to the tower.
  signed.tablet = await on.signIn(me);
  tablet = new Phone();
  await tablet.ask('sign', signed.tablet);
  const asks = await tablet.ask('go', { desktop: TOWER, until: 'code', ms: 30_000 });
  expect(asks.there, JSON.stringify(asks)).toBe(true);
  let its: NonNullable<Lost['asking']>[number] | undefined;
  await expect.poll(async () => { its = (await phone.ask<Lost>('view')).asking!.find((it) => it.code === codeIn(asks)); return Boolean(its); }, everywhere).toBe(true);
  await phone.ask('letIn', its!);
  const there = await tablet.ask('wait', { ms: 45_000 });
  expect(there.there, JSON.stringify(there)).toBe(true);
  measured.tablet_in_after_phones_yes_ms = there.ms;
  // The tower cannot send its notices to the phones here. That holds up nobody who is let in.
  expect(relay.outside).toContain('noyce.dev:443');
  expect(there.ms).toBeLessThan(20_000);

  // The laptop's Noyce follows nothing any more, and still cannot say yes.
  expect((await jake(laptop, 'look')).generation).not.toBe(3);
  const thief = (await waiting(tower))[0];
  if (thief) expect(await api(laptop, 'remote/lost', { type: 'vouch', computer: TOWER, device_id: thief.id, code: thief.code })).toMatchObject({ type: 'error' });
  expect((await back.ask('go', { ms: 8_000 })).there).toBe(false);
});

test('the step from a computer: it stays signed in, and every phone is out', async () => {
  const before = Date.now();
  expect(await api<Lost>(tower, 'remote/lost', { name: 'Tablet' })).toMatchObject({ type: 'lost_device', done: true, step: 2 });
  const [a, b] = await Promise.all([phone, tablet].map((it) => it.ask('wait', { until: 'closed', ms: 45_000 })));
  expect([a.there, b.there]).toEqual([true, true]);
  measured.phones_closed_after_step_at_tower_ms = Date.now() - before;
  expect(await api(tower, 'auth/session')).toMatchObject({ paired: true });
  for (const it of [phone, tablet, back]) expect(await it.ask('go', { ms: 20_000, until: 'signed-out' })).toMatchObject({ there: true, signedIn: false });
});
