// Jake's devices, the whole way once, with nothing of it stood in for: three real computers
// (the noyce program, each in a home of its own), a phone that runs the phone's own code, the
// real migrations in Postgres and the real PostgREST in front of them (jake-account.ts). It is
// here because the Rust tests use an account written in Rust and the phone's tests one written in
// JavaScript: only this shows that what the programs send is what the database takes, and what
// they do with what it really answers. Needs Docker and a built noyce (NOYCE_BINARY, as the
// other specs). Nothing leaves this machine, and no Supabase project is touched.
import { type ChildProcess, spawn } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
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
const SAME_MOMENT = 'Another of your devices changed Jake\'s devices at the same moment. Look at the list again.';
const CODE = /^([0-9A-HJKMNP-TV-Z]{5}-){3}[0-9A-HJKMNP-TV-Z]{5}$/;

type View = Record<string, unknown> & {
  type?: string; message?: string; state?: string; me?: string; generation?: number; recovery?: string; pending?: string | null; note?: string | null;
  devices?: { id: string; kind: string; me: boolean; removing: boolean; first_seen: number | null }[];
  code?: string; recovery_code?: string; approved?: string; removed?: string; again?: string; alone_since?: number | null; account_has_jake?: boolean;
  device?: { id: string; kind: string; in: boolean };
  confirm?: { device: { id: string }; me: string; by?: string; staying: { id: string; key: string; since: boolean; first_seen: number | null }[] };
  phone?: { id: string; state: string; code?: string };
};

let cloud: Away, relay: { port: number; child: ChildProcess }, account: Account;
let one: Daemon, two: Daemon, three: Daemon;
let phone: ChildProcess, said: AsyncIterator<string>;
/** What the steps hand on to each other: ids and the codes a person would have written down. */
const known = { one: '', two: '', three: '', phone: '', saved: '', newest: '' };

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
  env: { NOYCE_SUPABASE_URL: account.url(who), NOYCE_SUPABASE_KEY: account.key, NOYCE_JAKE_ACCOUNT: '1', NOYCE_REMOTE_RELAY_URL: `ws://127.0.0.1:${relay.port}/relay` },
});

/** Asks a computer about Jake's devices at the computer itself, as its own screen does. */
async function at(daemon: Daemon, op: string, more: Record<string, unknown> = {}): Promise<View> {
  const reply = await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake_devices', op, ...more }) });
  return await reply.json() as View;
}
/** Asks as the phone's screen does. What the phone could not do comes back as `message`. */
async function onPhone(op: string, more: Record<string, unknown> = {}): Promise<View> {
  phone.stdin!.write(`${JSON.stringify({ op, more })}\n`);
  const answer = JSON.parse((await said.next()).value) as { ok?: View; error?: string };
  return answer.error ? { type: 'error', message: answer.error } : answer.ok ?? {};
}
const kept = async () => await onPhone('kept') as unknown as { id: string; generations: number[]; members: string[]; known: string[]; alone_since: number | null; joining: boolean } | null;
/** Removes a device as the screen does: the question first, then the answer with everybody the person kept. */
async function remove(daemon: Daemon, device: string, out: string[] = []) {
  const question = await at(daemon, 'remove', { device });
  expect(question.removed, 'nothing is removed before the question was answered').toBeUndefined();
  const keep = question.confirm!.staying.filter((it) => !out.includes(it.id)).map(({ id, key }) => ({ id, key }));
  return { question, keep, done: await at(daemon, 'remove', { device, keep }) };
}
/** The calls of Jake's functions that passed the door since `from`, as `who function status`. */
const calls = (from: number, who?: string) => account.asked.slice(from).filter((it) => it.path.startsWith('rpc/') && (!who || it.who === who)).map((it) => `${it.who} ${it.path.slice(15)} ${it.status}`);
const row = () => account.sql(`select generation, roster_version, roster_generation, (select count(*) from public.noyce_jake_closed), (select count(*) from public.noyce_jake_devices where state='approved') from public.noyce_jake_holder where user_id='${OWNER}';`);
const keysOf = (id: string) => account.sql(`select coalesce(string_agg(generation::text, ',' order by generation), '') from public.noyce_jake_keys where user_id='${OWNER}' and recipient='${id}';`);

test.beforeAll(async () => {
  test.setTimeout(300_000);
  cloud = await startCloud();
  account = await startAccount(`http://${cloud.url}`);
  relay = await startRelay();
  [one, two, three] = await Promise.all([computer('one', 'a'.repeat(32)), computer('two', 'b'.repeat(32)), computer('three', 'c'.repeat(32))]);
  // The phone reaches the first computer over Remote, as a device that is signed in.
  const on = await fetch(`${one.base}/api/v1/remote/devices`, { method: 'POST', headers: { Authorization: `Bearer ${one.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'enable_account_access', remote_access_confirmed: true }) });
  expect(on.ok).toBe(true);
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
});

test('two computers set Jake up at the same moment: one makes him, also when its answer is lost, and the other is told that he is there', async () => {
  // The second computer is on its way to the account when the first one begins.
  const held = account.hold(/^rpc\/noyce_jake_first$/, 'two');
  const late = at(two, 'set_up');
  await held.arrived;
  // The first one's key is taken, and the answer never comes.
  account.lose('answer', /^rpc\/noyce_jake_first$/, 'one');
  const begun = await at(one, 'set_up');
  expect([begun.pending, begun.recovery_code, begun.state]).toEqual([PENDING, undefined, 'none']);
  expect(row(), 'the account took the first key').toBe('1|1|1|0|0');
  // The same press again finishes it: the key that began is its own. Nothing is made twice,
  // and only now the recovery code is shown.
  const from = account.asked.length;
  const made = await at(one, 'set_up');
  expect([made.state, made.pending, made.recovery, made.generation]).toEqual(['ready', null, 'unsaved', 1]);
  expect(made.recovery_code).toMatch(/^[0-9A-Z]+(-[0-9A-Z]+)+$/);
  expect(made.devices!.map((it) => [it.id, it.me, it.kind])).toEqual([[made.me, true, 'computer']]);
  // The database really answered that he is set up, and the computer read that it was its own doing.
  expect(calls(from, 'one')).toEqual(['one first 409']);
  expect(row()).toBe('1|1|1|0|0');
  Object.assign(known, { one: made.me, saved: made.recovery_code });
  // It stays on the screen until the person says that it is saved.
  expect((await at(one, 'look')).recovery_code).toBe(known.saved);
  const saved = await at(one, 'recovery_saved');
  expect([saved.recovery, saved.recovery_code]).toEqual(['saved', undefined]);
  expect(row()).toBe('1|2|1|0|0');

  // The other one arrives late. The database refuses a second first key, and it says in plain
  // words what to do instead. It made no key and reads nothing.
  held.release();
  const lost = await late;
  expect([lost.type, lost.message]).toEqual(['error', 'Jake\'s key is already in your account. Add this device from one that has it, or type your recovery code.']);
  expect(calls(from, 'two').at(-1)).toBe('two first 409');
  const view = await at(two, 'look');
  expect([view.state, view.account_has_jake, view.generation]).toEqual(['none', true, undefined]);
  expect(account.sql(`select count(*), count(distinct sender) from public.noyce_jake_keys where user_id='${OWNER}';`)).toBe('2|1');
});

test('an account that is full says so to a new device', async () => {
  account.sql(`insert into public.noyce_jake_devices(user_id,id,kind,name,public_key)
    select '${OWNER}', md5(n::text), 'phone', 'Filler', md5(n::text)||md5(n::text) from generate_series(1, 32 - (select count(*)::int from public.noyce_jake_devices where user_id='${OWNER}')) n;`);
  const full = await at(two, 'join');
  expect([full.type, full.message]).toEqual(['error', 'Your account has no room for more devices. Remove one first.']);
  expect((await at(two, 'look')).code).toBeUndefined();
  account.sql(`delete from public.noyce_jake_devices where user_id='${OWNER}' and name='Filler';`);
});

test('the second computer shows a code, a code nobody shows finds nothing, and one yes lets it in, also when the request or the answer is lost', async () => {
  const waiting = await at(two, 'join');
  expect([waiting.state, waiting.type]).toEqual(['joining', 'jake_devices']);
  expect(waiting.code).toMatch(CODE);
  const code = waiting.code!;
  // It cannot let itself in, and what it shows is not known to the account.
  expect((await at(two, 'find', { code })).message).toBe('This device does not have Jake\'s key. Add it from a device that has it, or type your recovery code.');
  expect(account.sql(`select count(*) from public.noyce_jake_devices where user_id='${OWNER}' and (tag = '${code}' or name like '%${code}%');`)).toBe('0');

  // A code with a typing mistake, and a well-formed one that no waiting device shows.
  const before = row();
  expect((await at(one, 'find', { code: `${code.slice(0, -1)}${code.endsWith('0') ? '1' : '0'}` })).message).toBe('That code has a typing mistake. Check it and type it again.');
  const { newCode } = await import('../lib/jake-device.mjs');
  const nobodys = await newCode();
  for (const op of ['find', 'approve']) expect((await at(one, op, { code: nobodys })).message, op).toBe(NO_WAITING);
  expect(row()).toBe(before);

  // The right code names the device it belongs to, and changes nothing.
  const found = await at(one, 'find', { code });
  expect([found.device!.kind, found.device!.in]).toEqual(['computer', false]);
  known.two = found.device!.id;
  expect([row(), keysOf(known.two)]).toEqual([before, '']);
  // The yes never arrives: nothing happened. Then it arrives, and its answer is lost: the
  // device is in, and this computer does not say so yet.
  for (const what of ['request', 'answer'] as const) {
    account.lose(what, /^rpc\/noyce_jake_seal$/, 'one');
    const yes = await at(one, 'approve', { code });
    expect([yes.type, yes.message, yes.approved], what).toEqual(['error', UNREACHED, undefined]);
    expect(keysOf(known.two), what).toBe(what === 'request' ? '' : '1');
  }
  expect(account.lost()).toBe(true);
  // The same yes again: it is in once, with one key and one more version of the list.
  const from = account.asked.length;
  const yes = await at(one, 'approve', { code });
  expect(typeof yes.approved).toBe('string');
  expect(calls(from, 'one'), 'nothing was sealed a second time').toEqual([]);
  expect([row(), keysOf(known.two)]).toEqual(['1|3|1|0|2', '1']);

  // The new computer finds the answer its own code confirms, takes the key, and knows the
  // other one as the computer that let it in knows it.
  const view = await at(two, 'look');
  expect([view.state, view.generation, view.me, view.alone_since, view.code]).toEqual(['ready', 1, known.two, null, undefined]);
  expect(view.devices!.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
  expect(view.devices!.every((it) => typeof it.first_seen === 'number')).toBe(true);
  expect((await at(one, 'look')).devices!.length).toBe(2);
});

test('a phone joins: its code is shown only once the account has it, and a computer that was behind lets it in by itself', async () => {
  const far = await onPhone('look');
  expect([far.phone!.state, far.asked]).toEqual(['none', 'far']);
  // The phone's request to be listed never arrives: no code.
  account.lose('request', /^rpc\/noyce_jake_list$/, 'phone');
  expect((await onPhone('join')).message).toMatch(/could not reach your account/);
  expect((await kept())!.joining).toBe(false);
  const shown = await onPhone('join');
  expect(shown.phone!.state).toBe('joining');
  expect(shown.phone!.code).toMatch(CODE);
  const code = shown.phone!.code!;
  known.phone = shown.phone!.id;
  // Without the key it asks a computer nothing but how things stand.
  expect((await onPhone('remove', { device: known.two })).message).toMatch(/cannot read Jake yet/);

  // The second computer's yes waits at the door while the first one writes the list: a new
  // recovery code, whose answer is lost too.
  const held = account.hold(/^rpc\/noyce_jake_seal$/, 'two');
  const yes = at(two, 'approve', { code });
  await held.arrived;
  account.lose('answer', /^rpc\/noyce_jake_seal$/, 'one');
  const asked = await at(one, 'recovery_new');
  // The account took it, but nobody saw the new code: it is not shown, and nothing says saved.
  expect([asked.pending, asked.recovery_code]).toEqual([PENDING, undefined]);
  const again = await at(one, 'recovery_new');
  expect([again.pending, again.recovery]).toEqual([null, 'unsaved']);
  expect(again.recovery_code).toMatch(/^[0-9A-Z]+(-[0-9A-Z]+)+$/);
  expect(again.recovery_code).not.toBe(known.saved);
  const old = known.saved;
  known.saved = again.recovery_code!;
  expect(row(), 'one more version of the list, not two').toBe('1|4|1|0|2');

  // The yes goes through now. The database refuses it, because the list has moved on; the
  // computer reads the list again and says yes once more, by itself.
  const from = account.asked.length;
  held.release();
  expect(typeof (await yes).approved).toBe('string');
  expect(calls(from, 'two')).toEqual(['two seal 409', 'two seal 204']);
  expect([row(), keysOf(known.phone)]).toEqual(['1|5|1|0|3', '1']);

  // The phone takes the key from the computer its code confirms, and what that one knows.
  const ready = await onPhone('state');
  expect(ready.phone!.state).toBe('ready');
  const has = (await kept())!;
  expect([has.generations, has.alone_since, has.joining]).toEqual([[1], null, false]);
  expect(has.known.sort()).toEqual([known.one, known.two, known.phone].sort());
  // With the key its questions go sealed, and the computer answers them: a code nobody shows.
  const { newCode } = await import('../lib/jake-device.mjs');
  expect((await onPhone('find', { code: await newCode() })).message).toBe(NO_WAITING);
  // The old recovery code opens nothing any more, the new one would: tried later, after a removal.
  expect(old).not.toBe(known.saved);
});

test('a removal asks who stays, is finished by the same press when its answer is lost, and the removed phone reads nothing after', async () => {
  // A third computer waits with its code, and the second one's yes for it waits at the door.
  const waiting = await at(three, 'join');
  const code = waiting.code!;
  const held = account.hold(/^rpc\/noyce_jake_seal$/, 'two');
  const yes = at(two, 'approve', { code });
  await held.arrived;

  // The first computer removes the phone. The question names everybody who stays, with the
  // key the next key would be sealed for; this computer itself is not in doubt.
  account.lose('answer', /^rpc\/noyce_jake_remove$/, 'one');
  const { question, keep, done } = await remove(one, known.phone);
  expect(question.confirm!.device.id).toBe(known.phone);
  expect(question.confirm!.staying.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
  expect(question.confirm!.staying.find((it) => it.id === known.one)!.since).toBe(false);
  expect(keep.every((it) => /^[0-9a-f]{64}$/.test(it.key))).toBe(true);
  // The account did it, and the answer is lost: the screen says not finished, keeps the phone
  // on the list as being removed, and shows no new code.
  expect([done.pending, done.removed, done.recovery_code]).toEqual([PENDING, undefined, undefined]);
  expect(done.devices!.find((it) => it.id === known.phone)?.removing).toBe(true);
  expect(done.recovery).not.toBe('saved');
  expect(row()).toBe('2|1|2|1|2');
  // The same press again. The database says that this proof is of the key before; the
  // computer reads that the key that began is its own, and is done. No third key.
  const from = account.asked.length;
  const finished = await at(one, 'remove', { device: known.phone });
  expect([finished.removed, finished.pending, finished.generation, finished.recovery]).toEqual([known.phone, null, 2, 'unsaved']);
  expect(finished.recovery_code).not.toBe(known.saved);
  expect(finished.devices!.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
  expect(calls(from, 'one')).toEqual(['one remove 403']);
  expect(row()).toBe('2|1|2|1|2');
  const old = known.saved;
  known.saved = finished.recovery_code!;
  await at(one, 'recovery_saved');

  // The second computer's yes goes through now, with the proof of the key that ended. The
  // database refuses it. The computer follows through the closing list to the new key by
  // itself, and then finds that the removal cleared the device that waited.
  const then = account.asked.length;
  held.release();
  expect((await yes).message).toBe(NO_WAITING);
  expect(calls(then, 'two')).toEqual(['two seal 403']);
  expect([(await at(two, 'look')).generation, keysOf(known.two)]).toEqual([2, '1,2']);
  // The device that waits lists itself again with the same code, and the yes lets it in.
  const still = await at(three, 'state');
  expect([still.state, still.code]).toEqual(['joining', code]);
  const found = await at(two, 'find', { code });
  known.three = found.device!.id;
  expect(typeof (await at(two, 'approve', { code })).approved).toBe('string');
  const third = await at(three, 'look');
  expect([third.state, third.generation, third.me]).toEqual(['ready', 2, known.three]);
  expect(keysOf(known.three), 'the keys that are still in use, both').toBe('1,2');

  // The phone was off for it. It looks: it is not on the closing list, so it forgets its keys.
  const gone = await onPhone('look');
  expect([gone.phone!.state, gone.asked]).toEqual(['none', 'far']);
  expect(gone.note).toMatch(/taken off the devices that read Jake/);
  expect((await kept())!.generations).toEqual([]);
  // Nothing in the account is sealed for it any more, and it can ask a computer nothing.
  expect(keysOf(known.phone)).toBe('');
  expect((await onPhone('recovery_new')).message).toMatch(/cannot read Jake yet/);
  // The recovery code from before the removal opens nothing: a fourth device has only that.
  expect(old).not.toBe(known.saved);
  known.newest = known.saved;
});

test('the account is gone in the middle and back: nothing is lost and nothing is said to be done', async () => {
  const before = row();
  account.down(true);
  // What a computer has it still shows. What needs the account says so, and changes nothing.
  const view = await at(one, 'look');
  expect([view.state, view.generation, view.devices!.length]).toEqual(['ready', 2, 3]);
  const asked = await at(one, 'recovery_new');
  expect([asked.pending, asked.recovery_code]).toEqual([PENDING, undefined]);
  expect((await at(two, 'find', { code: 'AAAAA-AAAAA-AAAAA-AAAAA' })).type).toBe('error');
  expect((await onPhone('join')).message).toMatch(/could not reach your account/);
  account.down(false);
  expect(row()).toBe(before);
  // Back: the step that was begun is finished by the same press, once.
  const made = await at(one, 'recovery_new');
  expect([made.pending, made.recovery]).toEqual([null, 'unsaved']);
  expect(made.recovery_code).not.toBe(known.saved);
  known.saved = known.newest = made.recovery_code!;
  expect(row()).toBe('2|3|2|1|3');
  await at(one, 'recovery_saved');
  for (const it of [two, three]) expect((await at(it, 'look')).recovery).toBe('saved');
});

test('a device the account no longer lists cannot be kept: the person is asked again, and what is unticked goes too', async () => {
  // Somebody who holds the account takes the second computer's row away.
  account.sql(`delete from public.noyce_jake_devices where user_id='${OWNER}' and id='${known.two}';`);
  const from = account.asked.length;
  const { question, done } = await remove(one, known.three);
  expect(question.confirm!.staying.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
  // The database takes no key for a device that is not listed. Nothing was removed.
  expect(calls(from, 'one')).toEqual(['one remove 409']);
  expect([done.again, done.removed]).toEqual([SAME_MOMENT, undefined]);
  expect(done.confirm!.device.id).toBe(known.three);
  expect(row()).toBe('2|4|2|1|2');
  // The person unticks it: both are out, and the next key is for this computer alone.
  const out = await remove(one, known.three, [known.two]);
  expect([out.done.removed, out.done.generation, out.done.devices!.map((it) => it.id)]).toEqual([known.three, 3, [known.one]]);
  known.saved = known.newest = out.done.recovery_code!;
  expect(row()).toBe('3|1|3|2|1');
  // Both look: neither is on the closing list. Each forgets its keys and says how to come back.
  for (const it of [two, three]) {
    const view = await at(it, 'look');
    expect([view.state, view.generation]).toEqual(['removed', undefined]);
    expect((await at(it, 'recovery_new')).type).toBe('error');
  }
});

test('the recovery code brings a computer back, and the last write is done at its next contact when it was lost', async () => {
  // A code with a typing mistake, and one that is well-formed and opens nothing.
  expect((await at(two, 'recover', { code: `${known.newest}X` })).message).toBe('That code has a typing mistake. Check it and type it again.');
  const first = (await at(one, 'look')).recovery_code;
  expect(first).toBe(known.newest);
  // The keys come back, and the write that puts this computer on the list is lost.
  account.lose('answer', /^rpc\/noyce_jake_seal$/, 'two');
  const back = await at(two, 'recover', { code: known.newest });
  expect([back.state, back.generation, back.pending]).toEqual(['ready', 3, PENDING]);
  // It came back with nobody to ask, so it says since when it knows the others.
  expect(typeof back.alone_since).toBe('number');
  // At its next contact it is on the list, under the new id of its new key.
  const listed = await at(two, 'look');
  expect([listed.state, listed.pending, listed.devices!.length]).toEqual(['ready', null, 2]);
  expect(listed.me).not.toBe(known.two);
  known.two = listed.me!;
  expect([row(), keysOf(known.two)]).toEqual(['3|2|3|2|2', '1,2,3']);
  expect((await at(one, 'look')).devices!.map((it) => it.id).sort()).toEqual([known.one, known.two].sort());
});

test('start over deletes Jake from the account and nothing from a computer, and the old recovery code is no code any more', async () => {
  expect((await at(one, 'start_over')).message).toBe('Type "start over" to delete Jake from your account and begin again.');
  expect((await at(two, 'start_over', { confirm: 'start' })).type).toBe('error');
  expect(row()).toBe('3|2|3|2|2');
  const old = known.newest;
  const fresh = await at(one, 'start_over', { confirm: 'start over' });
  // A new key in a generation that was never given out, no closing list, one device.
  expect([fresh.state, fresh.generation, fresh.recovery, fresh.devices!.length]).toEqual(['ready', 5, 'unsaved', 1]);
  expect(fresh.recovery_code).not.toBe(old);
  expect(row()).toBe('5|1|5|0|1');
  expect(account.sql(`select count(*), min(generation) from public.noyce_jake_keys where user_id='${OWNER}';`)).toBe('2|5');
  // The other computer cannot follow: nothing leads on from the key it has. It keeps what it
  // has and says the ways back; it deletes nothing by itself.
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
    where proname like 'noyce\\_jake\\_%' and has_function_privilege('authenticated', oid, 'execute') order by 1;`).split('\n').map((line) => {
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
  // The whole way used every function a device calls today. The four of step 1 (take, release,
  // put, send) ask for the proof too and are called by nothing yet: they are tested in SQL.
  expect([...called].sort()).toEqual(['computer noyce_jake_first', 'computer noyce_jake_list', 'computer noyce_jake_put_roster', 'computer noyce_jake_remove', 'computer noyce_jake_seal', 'computer noyce_jake_start_over', 'phone noyce_jake_list']);
  expect([...takes.keys()].filter((name) => ![...called].some((it) => it.endsWith(` ${name}`)))).toEqual(['noyce_jake_put', 'noyce_jake_release', 'noyce_jake_send', 'noyce_jake_take']);
  // Every read named columns the tables have, and nothing was refused for its shape: only
  // what the steps above name was refused at all (a proof of the key before, a list that moved
  // on, a second first key, a key for a device that is not listed, an account that is full).
  const statuses = [...new Set(account.asked.map((it) => `${it.method} ${it.status}`))].sort();
  expect(statuses).toEqual(['GET 200', 'POST 200', 'POST 204', 'POST 403', 'POST 409', 'POST 413'].filter((it) => statuses.includes(it)));
  expect(account.asked.filter((it) => it.method === 'GET').length).toBeGreaterThan(20);
  // No proof and no key was sent in an address: they go in the body only.
  expect(account.asked.filter((it) => /[0-9a-f]{64}/.test(it.path))).toEqual([]);
});
