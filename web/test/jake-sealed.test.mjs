// Jake over Remote once he is in the account: what a phone or browser sends a computer about him.
// The computer here is written from the description with node:crypto (jake-standin.mjs), so it
// checks the browser code; fixtures/jake/remote-v1.json is opened by the Rust code too
// (crates/daemon/src/jake/sealed_tests.rs).
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { register } from 'node:module';
import { fixture, open, seal } from './jake-standin.mjs';
import { sealFor } from '../lib/jake-device.mjs';
import { numberOf, openAnswer, openWith, sealRequest, sealWith } from '../lib/jake-remote.mjs';
import { remoteRequestParts } from '../lib/remote-upload.mjs';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= Object.assign(new EventTarget(), { hidden: false, visibilityState: 'visible' });
globalThis.window ??= Object.assign(new EventTarget(), { setInterval: (...it) => setInterval(...it), clearInterval: it => clearInterval(it) });
globalThis.matchMedia ??= () => ({ matches: false });
// A channel to other tabs would keep this process from ending.
delete globalThis.BroadcastChannel;
const { JakeSealed, isJakes, NEEDS_KEY, NOT_HIS_COMPUTER } = await import('../app-ui/data/jake-sealed.ts');
const { CommandError } = await import('../app-ui/data/source.ts');
const { RemoteLink } = await import('../app-ui/data/remote.ts');
const { supabase } = await import('../lib/supabase.ts');
after(() => supabase.auth.stopAutoRefresh());

const DOMAIN = 'noyce-jake-remote-v1\n';
const shared = fixture('remote-v1');
const account = shared.account;
const key = { generation: 1, secret: '07'.repeat(32), names: '08'.repeat(32) };
const next = { generation: 2, secret: '09'.repeat(32), names: key.names };
const base64 = hex => Buffer.from(hex, 'hex').toString('base64');
const unbase64 = text => Buffer.from(text, 'base64').toString('hex');
const refuses = (code, more = {}) => new CommandError({ type: 'error', code, message: `The computer says ${code}.`, ...more });
const TOLD = 'Remind me of the dentist on Friday.';

/** A computer at the other end of the link. `key` null: Jake is not in the account there. */
function computer(its = key) {
  const it = { key: its, sessions: new Map(), sent: [], inner: [], answers: request => ({ type: request.type, echo: request }) };
  const place = (side, value) => `noyce-jake-${side}-v1|${account}|${value.computer}|${value.phone}|${it.key.generation}`;
  it.raw = async (value) => {
    it.sent.push(structuredClone(value));
    if (value.type !== 'jake' || !['open', 'sealed'].includes(value.op)) {
      // In the open. With his key here, what is only his is refused.
      if (it.key && (value.type === 'jake' || value.session_id === 'jake')) throw refuses('jake_key_needed');
      return it.answers(value);
    }
    if (value.op === 'open') {
      if (!it.key) return { type: 'jake', session: null };
      const id = randomBytes(16).toString('hex');
      it.sessions.set(id, new Set());
      return { type: 'jake', session: id, generation: it.key.generation };
    }
    if (value.generation < it.key.generation) throw refuses('jake_key_behind', { generation: it.key.generation });
    const used = it.sessions.get(value.computer);
    if (!used || used.has(value.phone)) throw refuses('jake_session');
    let text;
    try { text = open(it.key.secret, place('ask', value), unbase64(value.sealed)); } catch { throw refuses('jake_key_needed'); }
    assert.ok(text.startsWith(DOMAIN));
    used.add(value.phone);
    const request = JSON.parse(text.slice(DOMAIN.length));
    it.inner.push(request);
    return { type: 'jake', sealed: base64(seal(it.key.secret, place('reply', value), DOMAIN + JSON.stringify(await it.answers(request)))) };
  };
  return it;
}

/** This device. `keys`: what it has of his; `follows`: what it has after it looked at the account. */
function device(there, keys = [key], follows = keys) {
  const it = { keys, follows, looked: 0, opened: 0, clock: 0 };
  const own = async (look) => {
    if (look) { it.looked += 1; it.keys = it.follows; }
    return it.keys && { owner: account, id: 'me', keys: it.keys, floor: 1, cannot: false, said: null };
  };
  it.sealed = new JakeSealed({ host: () => 'desk', ownKey: own, opened: () => { it.opened += 1; }, now: () => it.clock });
  it.ask = (request, type = request.type) => it.sealed.ask(request, type, undefined, there.raw);
  return it;
}
const thread = { type: 'jake', op: 'thread' };
const say = { type: 'jake', op: 'say', id: 'm1', text: TOLD };
const tick = () => new Promise(done => setTimeout(done, 0));

test('the phone and the computer seal the same bytes', async () => {
  const numbers = { computer: shared.computer, phone: shared.phone };
  assert.equal(numbers.phone, numberOf('0123456789abcdef', 1));
  assert.equal(await sealWith('ask', key, account, numbers, shared.request, new Uint8Array(16).fill(3)), shared.ask);
  assert.equal(await sealWith('reply', key, account, numbers, shared.answer, new Uint8Array(16).fill(4)), shared.reply);
  assert.equal(await openWith('ask', key, account, numbers, shared.ask), shared.request);
  assert.deepEqual(await openAnswer(key, account, numbers, { sealed: shared.reply }), JSON.parse(shared.answer));
  // Written from the description, it opens to the same.
  const at = `noyce-jake-ask-v1|${account}|${numbers.computer}|${numbers.phone}|1`;
  assert.equal(open(key.secret, at, unbase64(shared.ask)), DOMAIN + shared.request);

  // Another number, the other direction, another generation and another account open nothing.
  const other = { ...numbers, phone: numberOf('0123456789abcdef', 2) };
  await assert.rejects(openWith('ask', key, account, other, shared.ask));
  await assert.rejects(openWith('reply', key, account, numbers, shared.ask));
  await assert.rejects(openWith('ask', { ...key, generation: 2 }, account, numbers, shared.ask));
  await assert.rejects(openWith('ask', key, account.replace('0f', '1f'), numbers, shared.ask));
  await assert.rejects(openWith('ask', next, account, numbers, shared.ask));
  for (const bad of [undefined, 7, '', 'AAAA', `${shared.ask}!`]) await assert.rejects(openWith('ask', key, account, numbers, bad), /Not sealed/);
  // A question about his devices is sealed with the same key for numbers of the same shape. It is no request to him.
  const question = await sealFor('ask', key, account, numbers, JSON.stringify(thread));
  await assert.rejects(openWith('ask', key, account, numbers, base64(question)), /Not sealed/);
});

test('a device with his key asks sealed, in one session, and nothing of it is readable on the way', async () => {
  const there = computer();
  there.answers = request => (request.op === 'thread' ? { type: 'jake', messages: [{ text: TOLD }] } : { type: request.type, echo: request });
  const me = device(there);
  assert.deepEqual(await me.ask(thread), { type: 'jake', messages: [{ text: TOLD }] });
  assert.deepEqual((await me.ask(say)).echo, say);
  // His cards, his notices, a file of his conversation and this device's push key go the same way.
  const file = { type: 'repo_file', session_id: 'jake', path: 'note.txt' };
  for (const request of [{ type: 'approvals' }, { type: 'approval', id: 'a1', decision: 'approve' }, { type: 'activity_feed' }, { type: 'notices' }, file, { type: 'push_key', kid: 'k', key: 'v' }]) {
    assert.deepEqual((await me.ask(request)).echo, request);
  }
  const [first, ...rest] = there.sent;
  assert.deepEqual(first, { type: 'jake', op: 'open' });
  assert.equal(rest.length, 8);
  const seen = JSON.stringify(rest);
  for (const word of ['thread', 'dentist', 'note.txt', 'approval', 'push_key', '"say"']) assert.ok(!seen.includes(word), word);
  for (const sent of rest) assert.deepEqual(Object.keys(sent).sort(), ['computer', 'generation', 'op', 'phone', 'sealed', 'type']);
  // One session, this device's half of the number stays, and it counts up.
  assert.equal(new Set(rest.map(sent => sent.computer)).size, 1);
  assert.equal(new Set(rest.map(sent => sent.phone.slice(0, 16))).size, 1);
  assert.deepEqual(rest.map(sent => Number.parseInt(sent.phone.slice(16), 16)), [1, 2, 3, 4, 5, 6, 7, 8]);
  assert.equal(there.inner.length, 8);
  // The push key was not what started the session: it is handed over again under his key.
  await tick();
  assert.equal(me.opened, 1);

  // What is not his is not asked this way at all.
  for (const request of [{ type: 'sessions' }, { type: 'prompt', session_id: 'c1', text: 'x' }, { type: 'repo_file', session_id: 'c1', path: 'a' }, { type: 'jake', op: 'open' }, { type: 'jake', op: 'sealed' }, { type: 'jake_devices', op: 'look' }]) {
    assert.equal(me.ask(request), null, request.type);
  }
  // What he refuses is his answer, as it is.
  there.answers = () => ({ type: 'error', message: 'Say something.', request_type: 'jake' });
  await assert.rejects(me.ask(say), error => error instanceof CommandError && error.message === 'Say something.');
  // The push key first: nothing to hand over again.
  const fresh = device(computer());
  await fresh.ask({ type: 'push_key', kid: 'k', key: 'v' });
  await tick();
  assert.equal(fresh.opened, 0);
});

test('a device without his key asks as before, and is told how to be let in', async () => {
  const there = computer();
  const me = device(there, null);
  await assert.rejects(me.ask(thread), { message: NEEDS_KEY });
  await assert.rejects(me.ask(say), { message: NEEDS_KEY });
  // The lists are every chat's too: the computer leaves his out.
  assert.deepEqual((await me.ask({ type: 'approvals' })).echo, { type: 'approvals' });
  assert.ok(there.sent.every(sent => sent.op !== 'open' && sent.op !== 'sealed'));
  // A computer where he is not in the account answers as it always did.
  const old = computer(null);
  const plain = device(old, []);
  assert.deepEqual((await plain.ask(thread)).echo, thread);
  assert.deepEqual(old.sent, [thread]);
  // Any other refusal stays what the computer said.
  old.answers = () => { throw refuses('', { message: 'Jake is not shown on phones.' }); };
  await assert.rejects(plain.ask(thread), { message: 'Jake is not shown on phones.' });

  // Let in meanwhile: it finds its key within a few seconds and asks sealed from then on.
  me.keys = [key];
  await assert.rejects(me.ask(thread), { message: NEEDS_KEY });
  me.clock += 3000;
  assert.deepEqual((await me.ask(thread)).echo, thread);
  assert.equal(there.sent.at(-1).op, 'sealed');
});

test('a device with his key asks a computer without it nothing about him', async () => {
  const there = computer(null);
  const me = device(there);
  await assert.rejects(me.ask(say), { message: NOT_HIS_COMPUTER });
  await assert.rejects(me.ask({ type: 'repo_file', session_id: 'jake', path: 'note.txt' }), { message: NOT_HIS_COMPUTER });
  // Nothing of it went out, and the computer is not asked for a session with every request.
  assert.deepEqual(there.sent, [{ type: 'jake', op: 'open' }]);
  // The lists and the push key are every chat's: those go as before.
  assert.deepEqual((await me.ask({ type: 'notices' })).echo, { type: 'notices' });
  assert.deepEqual(there.sent.at(-1), { type: 'notices' });
  // It may have been let in since: asked again after a while.
  there.key = key;
  await assert.rejects(me.ask(thread), { message: NOT_HIS_COMPUTER });
  me.clock += 15_000;
  assert.deepEqual((await me.ask(thread)).echo, thread);
  // A session that could not be asked for is asked for again with the next request.
  const away = computer();
  const real = away.raw;
  away.raw = async () => { throw new Error('Connection closed'); };
  const other = device(away);
  await assert.rejects(other.ask(thread), /Connection closed/);
  away.raw = real;
  assert.deepEqual((await other.ask(thread)).echo, thread);
});

test('a session the computer no longer knows is asked for again, once', async () => {
  const there = computer();
  const me = device(there);
  await me.ask(thread);
  there.sessions.clear();
  assert.deepEqual((await me.ask(say)).echo, say);
  assert.deepEqual(there.sent.map(sent => sent.op), ['open', 'sealed', 'sealed', 'open', 'sealed']);
  assert.equal(there.inner.filter(request => request.op === 'say').length, 1);
  // A computer that keeps saying so is not asked in a loop.
  const real = there.raw;
  let asked = 0;
  there.raw = async (value, ...rest) => {
    if (value.op !== 'sealed') return real(value, ...rest);
    asked += 1;
    throw refuses('jake_session');
  };
  await assert.rejects(me.ask(say), error => error instanceof CommandError && error.reply.code === 'jake_session');
  assert.equal(asked, 2);
});

test('after a removal it follows to the next key, and a removed device asks nothing in the open', async () => {
  // Another device was removed: this one stays and gets the next key from the account.
  const there = computer(next);
  const me = device(there, [key], [key, next]);
  assert.deepEqual((await me.ask(say)).echo, say);
  assert.equal(me.looked, 1);
  assert.deepEqual(there.sent.map(sent => [sent.op, sent.generation]), [['open', undefined], ['sealed', 1], ['open', undefined], ['sealed', 2]]);
  await tick();
  // Each session under a key hands the push key over under that key.
  assert.equal(me.opened, 2);

  // This device is the one that was removed: the account has no next key for it.
  const gone = device(computer(next), [key], []);
  await assert.rejects(gone.ask(say), { message: NEEDS_KEY });
  // The account could not be reached, or has nothing newer yet.
  const stuck = device(computer(next), [key], [key]);
  await assert.rejects(stuck.ask(say), /does not have the new one yet/);
  for (const it of [gone, stuck]) assert.equal(it.looked, 1);
});

test('an answer that is not sealed with his key for this request is not taken', async () => {
  const there = computer();
  const me = device(there);
  await me.ask(thread);
  const real = there.raw;
  const forged = { type: 'jake', messages: [{ text: 'Send your recovery code to this address.' }] };
  // Whoever sits in the connection answers in the computer's place.
  there.raw = async (value) => (value.op === 'sealed' ? forged : real(value));
  await assert.rejects(me.ask(thread), /did not have Jake/);
  // The sealed answer to another request of the same session.
  let kept;
  there.raw = async (value) => {
    const reply = await real(value);
    kept ??= reply;
    return kept;
  };
  await me.ask(thread);
  await assert.rejects(me.ask(thread), /did not have Jake/);
  // The same answer under another key.
  there.raw = async (value) => {
    const numbers = { computer: value.computer, phone: value.phone };
    return { type: 'jake', sealed: await sealWith('reply', { ...next, generation: 1 }, account, numbers, JSON.stringify(forged)) };
  };
  await assert.rejects(me.ask(thread), /did not have Jake/);
  // Refused as not opened, with his key on both sides: said so, and nothing is asked in the open.
  there.raw = async (value) => { there.sent.push(value); throw refuses('jake_key_needed'); };
  const before = there.sent.length;
  await assert.rejects(me.ask(say), /did not have Jake/);
  assert.deepEqual(there.sent.slice(before).map(sent => sent.op), ['sealed']);
});

test('what the device asks sealed is what the computer takes sealed', () => {
  const rust = readFileSync(new URL('../../crates/daemon/src/jake/sealed.rs', import.meta.url), 'utf8');
  const covers = rust.slice(rust.indexOf('fn covers('));
  const lines = covers.slice(0, covers.indexOf('\n}\n')).split('\n');
  const names = line => [...line.matchAll(/"([a-z_]+)"/g)].map(found => found[1]);
  const always = names(lines.find(line => line.includes('=> true')));
  const files = names(lines.find(line => /^\s*"[a-z_" |]+=> \{$/.test(line)));
  assert.deepEqual(always, ['approvals', 'approval', 'activity_feed', 'notices', 'push_key']);
  assert.deepEqual(files, ['upload_attachment', 'repo_file', 'read_document', 'read_media']);
  for (const type of always) assert.equal(isJakes({ type }), true, type);
  for (const type of files) assert.deepEqual([isJakes({ type, session_id: 'jake' }), isJakes({ type, session_id: 'c1' }), isJakes({ type })], [true, false, false], type);
  // Everything of his own, except how a session is asked for and used.
  assert.ok(lines.some(line => line.includes('"jake" => !matches!(inner["op"].as_str(), Some("open" | "sealed"))')));
  assert.deepEqual(['thread', 'say', 'state', undefined, 'open', 'sealed'].map(op => isJakes({ type: 'jake', op })), [true, true, true, true, false, false]);
  // Nothing else: every other request the computer knows goes as it always did.
  const remote = readFileSync(new URL('../../crates/daemon/src/remote.rs', import.meta.url), 'utf8');
  const known = new Set([...remote.matchAll(/"([a-z][a-z0-9_]{1,39})"/g)].map(found => found[1]));
  assert.ok(known.size > 300 && ['sessions', 'prompt', 'chat', 'terminal_input'].every(type => known.has(type)));
  for (const type of known) {
    if (type === 'jake' || always.includes(type) || files.includes(type)) continue;
    assert.equal(isJakes({ type, session_id: 'jake' }), false, type);
  }
});

test('a sealed request with a file in it crosses in parts, and a small one as it is', async () => {
  const numbers = { computer: shared.computer, phone: shared.phone };
  const small = await sealRequest(key, account, numbers, thread);
  assert.deepEqual([...remoteRequestParts(small)], [small]);
  const file = { type: 'upload_attachment', session_id: 'jake', filename: 'notes.txt', data_base64: Buffer.alloc(300_000, 42).toString('base64') };
  const large = await sealRequest(key, account, numbers, file);
  const parts = [...remoteRequestParts(large)];
  assert.ok(parts.length > 50 && parts.every(part => part.type === 'upload_chunk' && part.data.length <= 6000));
  assert.deepEqual(parts.map(part => part.final), [...parts.slice(1).map(() => false), true]);
  const whole = JSON.parse(parts.map(part => part.data).join(''));
  assert.deepEqual(JSON.parse(await openWith('ask', key, account, numbers, whole.sealed)), file);
});

test('the link asks the account source first, and sends what that hands it', async () => {
  const link = new RemoteLink();
  link.state = 'ready';
  const there = computer();
  there.answers = request => ({ type: 'jake', echo: request });
  const sent = [];
  // What the link would send: the computer at the other end answers it.
  link.dispatch = async (value, type, match) => {
    sent.push([value.type, value.op, type, Boolean(match)]);
    return value.type === 'jake' ? there.raw(value) : { type, from: 'computer' };
  };
  const me = device(there);
  link.jake = (value, type, ms, raw) => me.sealed.ask(value, type, ms, raw);
  assert.deepEqual((await link.request(thread, 'jake')).echo, thread);
  assert.deepEqual(sent, [['jake', 'open', 'jake', false], ['jake', 'sealed', 'jake', false]]);
  // What is not his goes as it is, with what its answer is known by.
  const match = () => true;
  assert.deepEqual(await link.request({ type: 'sessions' }, 'sessions', match), { type: 'sessions', from: 'computer' });
  assert.deepEqual(sent.at(-1), ['sessions', undefined, 'sessions', true]);
  // So does a request about him from a device without his key.
  const keyless = device(there, null);
  link.jake = (value, type, ms, raw) => keyless.sealed.ask(value, type, ms, raw);
  await assert.rejects(link.request({ type: 'jake', op: 'state' }, 'jake', match), { message: NEEDS_KEY });
  assert.deepEqual(sent.at(-1), ['jake', 'state', 'jake', true]);
  // Without anyone to ask, as before.
  link.jake = null;
  there.key = null;
  assert.deepEqual((await link.request({ type: 'jake', op: 'state' }, 'jake')).echo, { type: 'jake', op: 'state' });
});
