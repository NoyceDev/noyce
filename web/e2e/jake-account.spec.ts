// Jake's devices, the whole way once, with nothing of it stood in for: three real computers
// (the noyce program, each in a home of its own), a phone that runs the phone's own code, the
// real migrations in Postgres and the real PostgREST in front of them (jake-account.ts). It is
// here because the Rust tests use an account written in Rust and the phone's tests one written in
// JavaScript: only this shows that what the programs send is what the database takes, and what
// they do with what it really answers. Needs Docker and a built noyce (NOYCE_BINARY, as the
// other specs). Nothing leaves this machine, and no Supabase project is touched.
import { type ChildProcess, spawn } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { createServer, type AddressInfo } from 'node:net';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { expect, test } from '@playwright/test';
import type { Daemon } from './daemon';
import { type Account, OWNER, startAccount } from './jake-account';
import { type Away, startCloud, startComputer } from './machines';

test.describe.configure({ mode: 'serial' });

const PENDING = 'Not finished yet. Noyce tries again when it is online.';
const UNREACHED = 'Noyce could not reach your account. Try again.';
const NO_WAITING = 'This code does not belong to a device that is waiting.';
const MISTYPED = 'That code has a typing mistake. Check it and type it again.';
const SAME_MOMENT = 'Another of your devices changed Jake\'s devices at the same moment. Look at the list again.';
const CODE = /^([0-9A-Z]{5}-){3}[0-9A-Z]{5}$/;
const RECOVERY = /^[0-9A-Z]{5}(-[0-9A-Z]{1,5})+$/;

type View = Record<string, unknown> & {
  type?: string; message?: string; state?: string; me?: string; generation?: number; recovery?: string; pending?: string | null; note?: string | null;
  devices?: { id: string; kind: string; me: boolean; removing: boolean; first_seen: number | null }[];
  code?: string; recovery_code?: string; approved?: string; removed?: string; again?: string; alone_since?: number | null; account_has_jake?: boolean; asked?: string;
  device?: { id: string; kind: string; in: boolean };
  confirm?: { device: { id: string }; me: string; by?: string; staying: { id: string; key: string; since: boolean; first_seen: number | null }[] };
  phone?: { id: string; state: string; code?: string };
  /** Of a request to Jake himself: what he answered, how many requests it took, how long one takes, and what a refusal is known by. */
  reply?: { text?: string }; sent?: number; median?: number; refusal?: string; text?: string;
};
/** What the person told Jake to remember, at the first computer. No device without his key may get it. */
const REMEMBERED = 'The dentist is on Friday at nine.';
const ASK = { type: 'jake', op: 'memory' };
/** How long one request to Jake took over Remote before he was in the account, in milliseconds. */
let before = 0;

let cloud: Away, relay: { port: number; child: ChildProcess }, account: Account;
let one: Daemon, two: Daemon, three: Daemon;
let phone: ChildProcess, said: AsyncIterator<string>;
/** What the steps hand on to each other: ids, and the recovery code a person would have written down. */
const known = { one: '', two: '', three: '', phone: '', saved: '' };

async function startRelay() {
  const free = createServer();
  await new Promise<void>((resolve) => free.listen(0, '127.0.0.1', resolve));
  const { port } = free.address() as AddressInfo;
  await new Promise((resolve) => free.close(resolve));
  const child = spawn(process.execPath, ['--import', pathToFileURL(path.join(__dirname, 'ws-from-playwright.mjs')).href, path.join(__dirname, '../../workers/remote-relay/fly/server.mjs')], { env: { ...process.env, PORT: String(port) }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise<void>((resolve) => child.stdout!.on('data', (it) => String(it).includes('listening') && resolve()));
  return { port, child };
}

/** One of the person's computers, signed in to the test's account with a sign-in the database accepts. */
const computer = (who: 'one' | 'two' | 'three', id: string) => startComputer(cloud, id, who.toUpperCase(), {
  seedWith: async (home) => {
    const session = { access_token: account.token, refresh_token: 'none', expires_at: 4_102_444_800, token_type: 'bearer', user: { id: OWNER, email: 'person@example.com' } };
    await writeFile(path.join(home, 'session.json'), JSON.stringify(session), { mode: 0o600 });
  },
  env: { NOYCE_SUPABASE_URL: account.url(who), NOYCE_SUPABASE_KEY: account.key, NOYCE_REMOTE_RELAY_URL: `ws://127.0.0.1:${relay.port}/relay` },
});

/** Asks a computer about Jake's devices at the computer itself, as its own screen does. */
async function at(daemon: Daemon, op: string, more: Record<string, unknown> = {}): Promise<View> {
  const reply = await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake_devices', op, ...more }) });
  return await reply.json() as View;
}
/** Asks Jake himself at the computer, as its own screen does. */
async function jakeAt(daemon: Daemon, op: string, more: Record<string, unknown> = {}): Promise<View> {
  const reply = await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) });
  return await reply.json() as View;
}
/** Asks as the phone's screen does. What the phone could not do comes back as `message`, and what the computer calls its refusal as `refusal`. */
async function onPhone(op: string, more: Record<string, unknown> = {}): Promise<View> {
  phone.stdin!.write(`${JSON.stringify({ op, more })}\n`);
  const answer = JSON.parse((await said.next()).value) as { ok?: View; error?: string; refusal?: string };
  return answer.error ? { type: 'error', message: answer.error, refusal: answer.refusal } : answer.ok ?? {};
}
const kept = async () => await onPhone('kept') as unknown as { id: string; generations: number[]; members: string[]; known: string[]; alone_since: number | null; joining: boolean };
/** Removes a device as the screen does: the question first, then the answer with everybody the person kept. */
async function remove(daemon: Daemon, device: string, out: string[] = []) {
  const question = await at(daemon, 'remove', { device });
  expect(question.removed, 'nothing is removed before the question was answered').toBeUndefined();
  const keep = question.confirm!.staying.filter((it) => !out.includes(it.id)).map(({ id, key }) => ({ id, key }));
  return { question, keep, done: await at(daemon, 'remove', { device, keep }) };
}
/**
 * How the database answered each call of one of Jake's functions by `who` since `from`: `ok`, or
 * the status it refused with. A call that never arrived is not in it; one whose answer was lost is.
 * It does not matter who sent a call again, the person's press or the computer by itself.
 */
const calls = (from: number, who: string, name: string) => account.asked.slice(from).filter((it) => it.who === who && it.path === `rpc/noyce_jake_${name}`).map((it) => (it.status < 300 ? 'ok' : it.status));
/** The account: the generation, the generation of the list, how many closing lists, how many devices have a key. */
const row = () => account.sql(`select generation, roster_generation, (select count(*) from public.noyce_jake_closed),
  (select count(*) from public.noyce_jake_devices d where exists (select 1 from public.noyce_jake_keys k where k.user_id = d.user_id and k.recipient = d.id))
  from public.noyce_jake_holder where user_id='${OWNER}';`);
/** The generations of Jake's key that are sealed for a device in the account. */
const keysOf = (id: string) => account.sql(`select coalesce(string_agg(generation::text, ',' order by generation), '') from public.noyce_jake_keys where user_id='${OWNER}' and recipient='${id}';`);
const ids = (view: View) => view.devices!.map((it) => it.id).sort();

test.beforeAll(async () => {
  test.setTimeout(300_000);
  cloud = await startCloud();
  account = await startAccount(`http://${cloud.url}`);
  relay = await startRelay();
  [one, two, three] = await Promise.all([computer('one', 'a'.repeat(32)), computer('two', 'b'.repeat(32)), computer('three', 'c'.repeat(32))]);
  // The phone reaches the first computer over Remote, as a device that is signed in.
  const on = await fetch(`${one.base}/api/v1/remote/devices`, { method: 'POST', headers: { Authorization: `Bearer ${one.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'enable_account_access', remote_access_confirmed: true }) });
  expect(on.ok, await on.clone().text()).toBe(true);
  phone = spawn(process.execPath, [path.join(__dirname, 'jake-phone.mjs')], {
    stdio: ['pipe', 'pipe', 'inherit'],
    env: { ...process.env, PHONE_DIRECTORY: `http://${cloud.url}`, PHONE_RELAY: `127.0.0.1:${relay.port}`, PHONE_OWNER: OWNER, PHONE_DESKTOP: 'a'.repeat(32), PHONE_ACCOUNT: account.url('phone'), PHONE_KEY: account.key, PHONE_TOKEN: account.token },
  });
  said = createInterface({ input: phone.stdout! })[Symbol.asyncIterator]();
  expect(await onPhone('pair')).toBe(true);
});

test.afterAll(async () => {
  phone?.kill();
  await Promise.all([one, two, three].map((it) => it?.stop()));
  relay?.child.kill();
  cloud?.stop();
  await account?.stop();
});

test('nothing of Jake is in the account, and every computer says so', async () => {
  for (const it of [one, two, three]) {
    const view = await at(it, 'look');
    expect([view.state, view.account_has_jake, view.devices], JSON.stringify(view.note)).toEqual(['none', false, []]);
  }
  expect(account.sql('select count(*) from public.noyce_jake_holder;')).toBe('0');

  // Without his key in the account a phone reads him by the switch alone, as it always did. How
  // long one request takes is kept, to hold the same request under his key against it.
  expect((await onPhone('plain', ASK)).message).toMatch(/not on your phone yet/);
  expect((await jakeAt(one, 'settings', { settings: { on_phone: true } })).type).toBe('jake');
  expect((await jakeAt(one, 'memory', { text: REMEMBERED })).text).toBe(REMEMBERED);
  const read = await onPhone('jake', { op: 'memory' });
  expect([read.reply?.text, read.sent], read.message).toEqual([REMEMBERED, 1]);
  before = (await onPhone('timed', { n: 20, request: ASK })).median!;
});

test('two computers set Jake up at the same moment: one makes him, also when its answer is lost, and the other is told that he is there', async () => {
  const from = account.asked.length;
  // The second computer is on its way to the account when the first one begins.
  const held = account.hold(/^rpc\/noyce_jake_first$/, 'two');
  const late = at(two, 'set_up');
  await held.arrived;
  // The first one's key is taken, and the answer never comes: nothing says that he is set up,
  // and no recovery code is shown.
  account.lose('answer', /^rpc\/noyce_jake_first$/, 'one');
  const begun = await at(one, 'set_up');
  expect([begun.pending, begun.recovery_code, begun.state]).toEqual([PENDING, undefined, 'none']);
  expect(row(), 'the account took the first key').toBe('1|1|0|1');
  // The same press again finishes it: the key that began is its own. Only now the code is shown.
  const made = await at(one, 'set_up');
  expect([made.state, made.pending, made.recovery, made.generation]).toEqual(['ready', null, 'unsaved', 1]);
  expect(made.recovery_code).toMatch(RECOVERY);
  expect(made.devices!.map((it) => [it.id, it.me, it.kind])).toEqual([[made.me, true, 'computer']]);
  // Sent twice, made once: the database really answered that he is set up, and the computer
  // read from the account that this was its own doing.
  expect(calls(from, 'one', 'first')).toEqual(['ok', 409]);
  expect(row()).toBe('1|1|0|1');
  Object.assign(known, { one: made.me, saved: made.recovery_code });
  // It stays on the screen until the person says that it is saved.
  expect((await at(one, 'look')).recovery_code).toBe(known.saved);
  const saved = await at(one, 'recovery_saved');
  expect([saved.recovery, saved.recovery_code]).toEqual(['saved', undefined]);

  // The other one arrives late. The database refuses a second first key, and the computer says
  // in plain words what to do instead. It made no key and reads nothing.
  held.release();
  const lost = await late;
  expect([lost.type, lost.message]).toEqual(['error', 'Jake\'s key is already in your account. Add this device from one that has it, or type your recovery code.']);
  expect(calls(from, 'two', 'first')).toEqual([409]);
  const view = await at(two, 'look');
  expect([view.state, view.account_has_jake, view.generation]).toEqual(['none', true, undefined]);
  expect(account.sql(`select count(*), count(distinct sender) from public.noyce_jake_keys where user_id='${OWNER}';`)).toBe('2|1');
});

test('an account that is full says so to a new device, and shows it no code', async () => {
  account.sql(`insert into public.noyce_jake_devices(user_id,id,kind,name,public_key)
    select '${OWNER}', md5(n::text), 'phone', 'Filler', md5(n::text)||md5(n::text) from generate_series(1, 32 - (select count(*)::int from public.noyce_jake_devices where user_id='${OWNER}')) n;`);
  const from = account.asked.length;
  const full = await at(two, 'join');
  expect([full.type, full.message]).toEqual(['error', 'Your account has no room for more devices. Remove one first.']);
  expect(calls(from, 'two', 'list')).toEqual([413]);
  expect((await at(two, 'state')).code).toBeUndefined();
  account.sql(`delete from public.noyce_jake_devices where user_id='${OWNER}' and name='Filler';`);
});

test('the second computer shows a code, a code nobody shows finds nothing, and one yes lets it in, also when the request or the answer is lost', async () => {
  const waiting = await at(two, 'join');
  expect([waiting.state, waiting.type]).toEqual(['joining', 'jake_devices']);
  expect(waiting.code).toMatch(CODE);
  const code = waiting.code!;
  known.two = waiting.me!;
  // It cannot let itself in, and what it shows is not in the account.
  expect((await at(two, 'find', { code })).message).toBe('This device does not have Jake\'s key. Add it from a device that has it, or type your recovery code.');
  expect(account.sql(`select count(*) from public.noyce_jake_devices where user_id='${OWNER}' and (tag = '${code}' or name like '%${code}%');`)).toBe('0');

  // A code with a typing mistake, and a well-formed one that no waiting device shows.
  const before = row();
  expect((await at(one, 'find', { code: `${code.slice(0, -1)}${code.endsWith('0') ? '1' : '0'}` })).message).toBe(MISTYPED);
  const { newCode } = await import('../lib/jake-device.mjs');
  const nobodys = await newCode();
  for (const op of ['find', 'approve']) expect((await at(one, op, { code: nobodys })).message, op).toBe(NO_WAITING);
  expect(row()).toBe(before);

  // The right code names the device it belongs to, and changes nothing.
  const from = account.asked.length;
  const found = await at(one, 'find', { code });
  expect([found.device!.id, found.device!.kind, found.device!.in]).toEqual([known.two, 'computer', false]);
  expect([row(), keysOf(known.two)]).toEqual([before, '']);
  // The yes never arrives: nothing happened. Then it arrives and its answer is lost: the
  // device is in, and this computer does not say so yet.
  for (const what of ['request', 'answer'] as const) {
    account.lose(what, /^rpc\/noyce_jake_seal$/, 'one');
    const yes = await at(one, 'approve', { code });
    expect([yes.type, yes.message, yes.approved], what).toEqual(['error', UNREACHED, undefined]);
    expect(keysOf(known.two), what).toBe(what === 'request' ? '' : '1');
  }
  expect(account.lost()).toBe(true);
  // The same yes again: it is in once. Nothing is sealed a second time.
  const yes = await at(one, 'approve', { code });
  expect(typeof yes.approved).toBe('string');
  expect(calls(from, 'one', 'seal')).toEqual(['ok']);
  expect([row(), keysOf(known.two)]).toEqual(['1|1|0|2', '1']);

  // The new computer finds the answer its own code confirms, takes the key, and knows the
  // other one as the computer that let it in knows it.
  const view = await at(two, 'look');
  expect([view.state, view.generation, view.me, view.alone_since, view.code]).toEqual(['ready', 1, known.two, null, undefined]);
  expect(ids(view)).toEqual([known.one, known.two].sort());
  expect(view.devices!.every((it) => typeof it.first_seen === 'number')).toBe(true);
  expect(ids(await at(one, 'look'))).toEqual([known.one, known.two].sort());
});

test('a phone joins: its code is shown only once the account has it, and a computer that was behind lets it in by itself', async () => {
  const far = await onPhone('look');
  expect([far.phone!.state, far.asked]).toEqual(['none', 'far']);
  // The phone's request to be listed never arrives: no code.
  account.lose('request', /^rpc\/noyce_jake_list$/, 'phone');
  expect((await onPhone('join')).message).toMatch(/could not reach your account/);
  expect((await kept()).joining).toBe(false);
  const shown = await onPhone('join');
  expect(shown.phone!.state).toBe('joining');
  expect(shown.phone!.code).toMatch(CODE);
  const code = shown.phone!.code!;
  known.phone = shown.phone!.id;
  // Without the key it asks a computer nothing but how things stand.
  expect((await onPhone('remove', { device: known.two })).message).toMatch(/cannot read Jake yet/);

  // The second computer's yes waits at the door while the first one writes the list: a new
  // recovery code, whose answer is lost too.
  const fromTwo = account.asked.length;
  const held = account.hold(/^rpc\/noyce_jake_seal$/, 'two');
  const yes = at(two, 'approve', { code });
  await held.arrived;
  const fromOne = account.asked.length;
  account.lose('answer', /^rpc\/noyce_jake_seal$/, 'one');
  const asked = await at(one, 'recovery_new');
  // The account took it, but nobody saw the new code: it is not shown, and the old one is not
  // called saved any more.
  expect([asked.pending, asked.recovery_code]).toEqual([PENDING, undefined]);
  // At its next contact the computer finds that the account has it, and only then shows it.
  const made = await at(one, 'look');
  expect([made.pending, made.recovery]).toEqual([null, 'unsaved']);
  expect(made.recovery_code).toMatch(RECOVERY);
  expect(made.recovery_code).not.toBe(known.saved);
  expect(calls(fromOne, 'one', 'seal'), 'sent twice, made once').toEqual(['ok', 409]);
  known.saved = made.recovery_code!;

  // The yes goes through now. The database refuses it, because the list has moved on; the
  // computer reads the list again and says yes once more, by itself.
  held.release();
  expect(typeof (await yes).approved).toBe('string');
  expect(calls(fromTwo, 'two', 'seal')).toEqual([409, 'ok']);
  expect([row(), keysOf(known.phone)]).toEqual(['1|1|0|3', '1']);

  // The phone takes the key from the computer its code confirms, and what that one knows.
  const ready = await onPhone('state');
  expect([ready.phone!.state, ready.asked]).toEqual(['ready', 'key']);
  const has = await kept();
  expect([has.generations, has.alone_since, has.joining]).toEqual([[1], null, false]);
  expect(has.known).toEqual(expect.arrayContaining([known.one, known.two]));
  // With the key its questions go sealed, and the computer answers them: a code nobody shows.
  const { newCode } = await import('../lib/jake-device.mjs');
  expect((await onPhone('find', { code: await newCode() })).message).toBe(NO_WAITING);
  const saved = await at(one, 'recovery_saved');
  expect([saved.recovery, saved.recovery_code]).toEqual(['saved', undefined]);
});

test('over Remote the phone reads Jake only under his key: sealed, each request once, and in the open it gets one sentence', async () => {
  // In the open, as every device that Remote let in can ask: one sentence, and nothing of him.
  for (const request of [ASK, { type: 'jake', op: 'thread' }, { type: 'jake', op: 'state' }, { type: 'jake', op: 'memory', text: 'Forget the dentist.' }, { type: 'repo_file', session_id: 'jake', path: 'memory/me.md' }]) {
    const refused = await onPhone('plain', request);
    expect([refused.type, refused.refusal], JSON.stringify(request)).toEqual(['error', 'jake_key_needed']);
    expect(refused.message).toMatch(/^Only your devices that have Jake's key can read him\. On this device, open Jake's settings/);
    expect(JSON.stringify(refused)).not.toContain('dentist');
  }
  // As the app asks: sealed with his key. The first request of a link asks for a session, and
  // every later one is one request, as before.
  const first = await onPhone('jake', { op: 'memory' });
  expect([first.reply?.text, first.sent], first.message).toEqual([REMEMBERED, 2]);
  const next = await onPhone('jake', { op: 'memory' });
  expect([next.reply?.text, next.sent], next.message).toEqual([REMEMBERED, 1]);
  // What went over the link once is not answered twice.
  expect((await onPhone('raw', { request: ASK })).text).toBe(REMEMBERED);
  expect((await onPhone('replay')).refusal).toBe('jake_session');
  // Notifications. The phone gives the computer the key for every chat's, in the open as it
  // always did. Its own key for what Jake writes goes beside it sealed with his key, and that
  // one alone is what the computer keeps for his words: as it came, so its file shows no key,
  // and only his key opens what is in it.
  expect((await onPhone('push')).type).toBe('push_key');
  const file = () => readFile(path.join(one.home, 'jake-push-readers.json'), 'utf8').catch(() => '{}');
  const came = async () => Object.values(JSON.parse(await file()) as Record<string, Record<string, unknown>>);
  await expect.poll(came).toHaveLength(1);
  const keys = await onPhone('keys') as unknown as { chats: string; own: string[] };
  expect(keys.own).toHaveLength(1);
  expect(keys.own).not.toContain(keys.chats);
  for (const key of [keys.chats, ...keys.own]) expect(await file()).not.toContain(key);
  expect(await onPhone('inside', (await came())[0])).toMatchObject({ type: 'jake', op: 'push_key', key: keys.own[0] });
  // It takes no longer than before he was in the account.
  const after = await onPhone('timed', { n: 20, request: ASK });
  expect(after.sent).toBe(20);
  const took = `One request to Jake over Remote, median of 20: ${before.toFixed(1)} ms in the open before he was in the account, ${after.median!.toFixed(1)} ms sealed with his key.`;
  test.info().annotations.push({ type: 'timing', description: took });
  console.log(took);
  expect(after.median!).toBeLessThan(before + 100);
});

test('a removal asks who stays, is finished by the same press when its answer is lost, and the removed phone reads nothing after', async () => {
  // A third computer waits with its code, and the second one's yes for it waits at the door.
  const waiting = await at(three, 'join');
  const code = waiting.code!;
  known.three = waiting.me!;
  const fromTwo = account.asked.length;
  const held = account.hold(/^rpc\/noyce_jake_seal$/, 'two');
  const yes = at(two, 'approve', { code });
  await held.arrived;

  // The first computer removes the phone. The question names everybody who stays, with the
  // key the next key would be sealed for; this computer itself is not in doubt.
  const fromOne = account.asked.length;
  account.lose('answer', /^rpc\/noyce_jake_remove$/, 'one');
  const { question, keep, done } = await remove(one, known.phone);
  expect(question.confirm!.device.id).toBe(known.phone);
  expect(question.confirm!.staying.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
  expect(question.confirm!.staying.find((it) => it.id === known.one)!.since).toBe(false);
  expect(keep.every((it) => /^[0-9a-f]{64}$/.test(it.key))).toBe(true);
  // The account did it, and the answer is lost: the screen says not finished, keeps the phone
  // on the list as being removed, shows no new code and does not call the old one saved.
  expect([done.pending, done.removed, done.recovery_code, done.recovery]).toEqual([PENDING, undefined, undefined, 'unsaved']);
  expect(done.devices!.find((it) => it.id === known.phone)?.removing).toBe(true);
  expect(row()).toBe('2|2|1|2');
  // The same press again. The database says that this proof is of the key before; the
  // computer reads that the key that began is its own, and is done. No third key.
  const finished = await at(one, 'remove', { device: known.phone, keep });
  expect([finished.removed, finished.pending, finished.generation, finished.recovery]).toEqual([known.phone, null, 2, 'unsaved']);
  expect(finished.recovery_code).toMatch(RECOVERY);
  expect(finished.recovery_code).not.toBe(known.saved);
  expect(ids(finished)).toEqual([known.one, known.two].sort());
  expect(calls(fromOne, 'one', 'remove')).toEqual(['ok', 403]);
  expect(row()).toBe('2|2|1|2');
  known.saved = finished.recovery_code!;
  expect((await at(one, 'recovery_saved')).recovery).toBe('saved');

  // The removal cleared the device that only waited. It still shows its code, and lists
  // itself again when it looks.
  const still = await at(three, 'look');
  expect([still.state, still.code, still.me]).toEqual(['joining', code, known.three]);
  // The second computer's yes goes through now, with the proof of the key that ended. The
  // database refuses it. The computer follows through the closing list to the new key and
  // says yes once more, by itself.
  held.release();
  expect(typeof (await yes).approved).toBe('string');
  expect(calls(fromTwo, 'two', 'seal')).toEqual([403, 'ok']);
  expect((await at(two, 'look')).generation).toBe(2);
  const third = await at(three, 'look');
  expect([third.state, third.generation, third.me]).toEqual(['ready', 2, known.three]);
  expect(keysOf(known.three)).toMatch(/(^|,)2$/);
  expect(row()).toBe('2|2|1|3');

  // The phone's link stayed open, and it still has the key of before. What it seals with that
  // is refused since the removal, in the session it had and in a new one.
  const behind = await onPhone('raw', { request: ASK });
  expect([behind.type, behind.refusal]).toEqual(['error', 'jake_key_behind']);
  expect((await onPhone('raw', { request: ASK, fresh: true })).refusal).toBe('jake_key_behind');
  expect(JSON.stringify(behind)).not.toContain('dentist');

  // The phone was off for it. It looks: it is not on the closing list, so it forgets its keys.
  const gone = await onPhone('look');
  expect([gone.phone!.state, gone.asked]).toEqual(['none', 'far']);
  expect(gone.note).toMatch(/taken off the devices that read Jake/);
  expect((await kept()).generations).toEqual([]);
  // Nothing in the account is sealed for it any more, and it can ask a computer nothing.
  expect(keysOf(known.phone)).toBe('');
  expect((await onPhone('recovery_new')).message).toMatch(/cannot read Jake yet/);
  // Of Jake himself it gets the sentence that says how to be let in, as the app shows it.
  expect((await onPhone('jake', { op: 'memory' })).message).toMatch(/^Only your devices that have Jake\u2019s key can read him\. To add this one, show a code/);
});

test('the account is gone in the middle and back: nothing is lost and nothing is said to be done', async () => {
  const before = row();
  account.down(true);
  // What a computer has it still shows. What needs the account says so, and changes nothing.
  const view = await at(one, 'state');
  expect([view.state, view.generation, view.devices!.length, view.pending]).toEqual(['ready', 2, 3, null]);
  for (const [it, op, more] of [[one, 'look', {}], [one, 'recovery_new', {}], [two, 'find', { code: 'AAAAA-AAAAA-AAAAA-AAAAA' }], [three, 'remove', { device: known.two }]] as const) {
    const answer = await at(it, op, more);
    expect([op, answer.type, answer.message]).toEqual([op, 'error', UNREACHED]);
  }
  expect((await onPhone('join')).message).toMatch(/could not reach your account/);
  account.down(false);
  expect(row()).toBe(before);
  const back = await at(one, 'look');
  expect([back.state, back.pending, back.recovery, back.recovery_code]).toEqual(['ready', null, 'saved', undefined]);

  // A step that was begun when the account went away is kept, and done at the next contact, once.
  const from = account.asked.length;
  account.lose('request', /^rpc\/noyce_jake_seal$/, 'one');
  const begun = await at(one, 'recovery_new');
  expect([begun.pending, begun.recovery_code]).toEqual([PENDING, undefined]);
  const made = await at(one, 'look');
  expect([made.pending, made.recovery]).toEqual([null, 'unsaved']);
  expect(made.recovery_code).not.toBe(known.saved);
  expect(calls(from, 'one', 'seal')).toEqual(['ok']);
  known.saved = made.recovery_code!;
  await at(one, 'recovery_saved');
  for (const it of [two, three]) expect((await at(it, 'look')).recovery).toBe('saved');
});

test('a device the account no longer lists cannot be kept: the person is asked again, and what is unticked goes too', async () => {
  // The third computer is off, and somebody who holds the account takes its row away.
  await three.stop();
  account.sql(`delete from public.noyce_jake_devices where user_id='${OWNER}' and id='${known.three}';`);
  const from = account.asked.length;
  const { question, done } = await remove(one, known.two);
  expect(question.confirm!.staying.map((it) => it.id).sort()).toEqual([known.one, known.three].sort());
  // The database takes no key for a device that is not listed. Nothing was removed, and the
  // person is asked again.
  expect(calls(from, 'one', 'remove')).toEqual([409]);
  expect([done.again, done.removed, done.confirm!.device.id]).toEqual([SAME_MOMENT, undefined, known.two]);
  expect(row()).toBe('2|2|1|2');
  // The person unticks it: both are out, and the next key is for this computer alone.
  const out = await remove(one, known.two, [known.three]);
  expect([out.done.removed, out.done.generation, ids(out.done)]).toEqual([known.two, 3, [known.one]]);
  expect(out.done.recovery_code).not.toBe(known.saved);
  known.saved = out.done.recovery_code!;
  expect(row()).toBe('3|3|2|1');
  expect(keysOf(known.three)).toBe('');
  // The removed computer looks: it is not on the closing list. It forgets its keys, and what
  // it could do with them it cannot do any more.
  const gone = await at(two, 'look');
  expect([gone.state, gone.generation]).toEqual(['removed', undefined]);
  expect((await at(two, 'recovery_new')).type).toBe('error');
});

test('the recovery code brings a computer back, and the last write is done at its next contact when its answer was lost', async () => {
  // A code with a typing mistake opens nothing. The code is still on the first computer's screen.
  expect((await at(two, 'recover', { code: `${known.saved}X` })).message).toBe(MISTYPED);
  expect((await at(one, 'look')).recovery_code).toBe(known.saved);
  // The keys come back, and the answer to the write that puts this computer on the list is lost.
  const from = account.asked.length;
  account.lose('answer', /^rpc\/noyce_jake_seal$/, 'two');
  const back = await at(two, 'recover', { code: known.saved });
  expect([back.state, back.generation, back.pending]).toEqual(['ready', 3, PENDING]);
  // It came back with nobody to ask, so it says since when it knows the others.
  expect(typeof back.alone_since).toBe('number');
  // At its next contact it finds itself on the list, under the new id of its new key. Once.
  const listed = await at(two, 'look');
  expect([listed.state, listed.pending, listed.devices!.length]).toEqual(['ready', null, 2]);
  expect(listed.me).not.toBe(known.two);
  known.two = listed.me!;
  expect(calls(from, 'two', 'seal')).toEqual(['ok']);
  expect(row()).toBe('3|3|2|2');
  expect(keysOf(known.two)).toMatch(/(^|,)3$/);
  expect(ids(await at(one, 'look'))).toEqual([known.one, known.two].sort());
});

test('start over deletes Jake from the account and nothing from a computer, and the old recovery code is no code any more', async () => {
  expect((await at(one, 'start_over')).message).toBe('Type "start over" to delete Jake from your account and begin again.');
  expect((await at(two, 'start_over', { confirm: 'start' })).type).toBe('error');
  expect(row()).toBe('3|3|2|2');
  const old = known.saved;
  const fresh = await at(one, 'start_over', { confirm: 'start over' });
  // A new key in a generation that was never given out, no closing list, one device.
  expect([fresh.state, fresh.generation, fresh.recovery, fresh.devices!.length]).toEqual(['ready', 5, 'unsaved', 1]);
  expect(fresh.recovery_code).not.toBe(old);
  expect(row()).toBe('5|5|0|1');
  expect(account.sql(`select count(*), min(generation) from public.noyce_jake_keys where user_id='${OWNER}';`)).toBe('2|5');
  // The other computer cannot follow: nothing leads on from the key it has. It keeps what it
  // has and says so; it deletes nothing by itself.
  const stuck = await at(two, 'look');
  expect([stuck.state, stuck.account_has_jake]).toEqual(['cannot', undefined]);
  expect((await at(two, 'recover', { code: old })).message).toBe('That recovery code does not open Jake. A code from before a device was removed stopped working then.');
  const back = await at(two, 'recover', { code: fresh.recovery_code });
  expect([back.state, back.generation]).toEqual(['ready', 5]);
  expect((await at(two, 'look')).devices!.length).toBe(2);
});

test('every call the programs made is one the database has, with its names and its types', () => {
  // What the database takes, read from the database itself.
  const takes = new Map(account.sql(`select proname || '|' || pronargdefaults || '|' || pg_get_function_identity_arguments(oid) from pg_proc
    where proname ~ '^noyce_(jake|lost)_' and has_function_privilege('authenticated', oid, 'execute') order by 1;`).split('\n').map((line) => {
    const [name, defaults, args] = line.split('|');
    const all = args ? args.split(', ').map((it) => { const [arg, ...type] = it.split(' '); return { arg, type: type.join(' ') }; }) : [];
    return [name, { all, needed: all.slice(0, all.length - Number(defaults)).map((it) => it.arg) }] as const;
  }));
  const fits: Record<string, (it: unknown) => boolean> = {
    bytea: (it) => it === null || (typeof it === 'string' && /^\\x([0-9a-f]{2})+$/.test(it)),
    text: (it) => it === null || typeof it === 'string',
    bigint: (it) => Number.isSafeInteger(it),
    integer: (it) => Number.isSafeInteger(it),
    jsonb: (it) => typeof it === 'object' && it !== null && !Array.isArray(it),
    boolean: (it) => typeof it === 'boolean',
  };
  const wrong: string[] = [];
  const called = new Set<string>();
  for (const call of account.asked.filter((it) => it.path.startsWith('rpc/'))) {
    const name = call.path.slice(4);
    called.add(`${call.who === 'phone' ? 'phone' : 'computer'} ${name}`);
    const takes_ = takes.get(name);
    if (!takes_) { wrong.push(`${call.who} calls ${name}, which a signed-in device cannot call`); continue; }
    const sent = call.body ?? {};
    for (const arg of Object.keys(sent)) if (!takes_.all.some((it) => it.arg === arg)) wrong.push(`${name} has no ${arg}`);
    for (const arg of takes_.needed) if (!(arg in sent)) wrong.push(`${name} needs ${arg}`);
    // Only the name and the kind are said, never what was sent.
    for (const { arg, type } of takes_.all) if (arg in sent && !fits[type]?.(sent[arg])) wrong.push(`${name}: ${arg} is not ${type} (${sent[arg] === null ? 'null' : typeof sent[arg]})`);
  }
  expect([...new Set(wrong)]).toEqual([]);
  // The whole way used every function a device calls for Jake's devices today, and the database
  // has no other one for them. Who has him and what he writes (taking and giving him up, the
  // sign of life, his items and what is sent) is asked by a computer that runs him, now and
  // then and whatever is done here: that has its own whole way (jake-moves.spec.ts), as the
  // step for a lost device has (lost-device-account.spec.ts).
  const elsewhere = [...['beat', 'home', 'put', 'put_all', 'release', 'send', 'take', 'taken'].map((name) => `noyce_jake_${name}`), 'noyce_lost_device'];
  const here = (call: string) => !elsewhere.some((name) => call.endsWith(` ${name}`));
  expect([...called].filter(here).sort()).toEqual(['computer noyce_jake_first', 'computer noyce_jake_list', 'computer noyce_jake_put_roster', 'computer noyce_jake_remove', 'computer noyce_jake_seal', 'computer noyce_jake_start_over', 'computer noyce_lost_state', 'phone noyce_jake_list']);
  expect([...takes.keys()].filter((name) => !elsewhere.includes(name) && ![...called].some((it) => it.endsWith(` ${name}`)))).toEqual([]);
  // Every read named columns the tables have, and nothing was refused for its shape: only
  // what the steps above name was refused at all (a proof of the key before, a list that moved
  // on, a second first key, a key for a device that is not listed, an account that is full).
  const allowed = ['GET 200', 'POST 200', 'POST 204', 'POST 403', 'POST 409', 'POST 413'];
  expect([...new Set(account.asked.map((it) => `${it.method} ${it.status}`))].filter((it) => !allowed.includes(it))).toEqual([]);
  expect(account.asked.filter((it) => it.method === 'GET').length).toBeGreaterThan(20);
  // No proof and no key was sent in an address: they go in the body only.
  expect(account.asked.filter((it) => /[0-9a-f]{64}/.test(it.path))).toEqual([]);
});
