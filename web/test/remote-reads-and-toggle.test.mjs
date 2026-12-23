// Queue and change reads that fail are errors, not empty lists; the Remote switch only shows what
// the computer confirmed; a computer whose Remote switch is off says where to turn it on.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource } = await import(new URL('../app-ui/data/local.ts', import.meta.url));
const { ReadFailure } = await import(new URL('../app-ui/data/source.ts', import.meta.url));
const { remoteBlock, remoteToggleRunner, remoteToggleError } = await import(new URL('../app-ui/ui/remote-toggle.ts', import.meta.url));
const { hostPaused, hostSwitchRows } = await import(new URL('../app-ui/data/host-selection.ts', import.meta.url));
const { remoteOffReason } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));

const realFetch = globalThis.fetch;
const answer = (status, body) => async () => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

test('a queue read that fails on the computer is an error, not an empty queue', async (t) => {
  t.after(() => { globalThis.fetch = realFetch; });
  const source = new LocalSource();
  globalThis.fetch = answer(200, { items: [{ id: 'q1', text: 'later' }] });
  assert.deepEqual(await source.queue('c1'), [{ id: 'q1', text: 'later' }]);
  globalThis.fetch = answer(500, { error: 'The queue could not be read.' });
  await assert.rejects(source.queue('c1'), (error) => error instanceof ReadFailure && /queue could not be read/.test(error.message));
});

test('a changes read that fails is an error, not a clean result', async (t) => {
  t.after(() => { globalThis.fetch = realFetch; });
  const source = new LocalSource();
  globalThis.fetch = answer(503, { error: 'Git is busy.' });
  await assert.rejects(source.changes('c1'), (error) => error instanceof ReadFailure && /Git is busy/.test(error.message));
  globalThis.fetch = async () => { throw new TypeError('Failed to fetch'); };
  await assert.rejects(source.changes('c1'), ReadFailure);
});

const confirmed = { enabled: true, auto_on_lock: true, screen_locked: false, effective_enabled: true, headless: false, host_name: 'pc' };

test('a refused Remote switch keeps the confirmed state and says what to do', async () => {
  const runner = remoteToggleRunner(async () => { throw new Error('Remote access can only be turned on or off on the computer.'); });
  const result = await runner.run({ enabled: false }, confirmed);
  assert.equal(result.state, confirmed);
  assert.match(result.error, /^Remote access did not change: Remote access can only be turned on or off on the computer\. Try again/);
});

test('a Remote switch that times out or runs offline keeps the confirmed state', async () => {
  const runner = remoteToggleRunner(async () => { throw new Error('Your desktop did not answer. Check that it is awake.'); });
  const result = await runner.run({ enabled: false }, confirmed);
  assert.equal(result.state.enabled, true);
  assert.match(result.error, /did not answer/);
  assert.match(remoteToggleError(new Error('x'), false), /This device is offline/);
});

test('rapid Remote switch taps send one change at a time', async () => {
  let calls = 0;
  let finish;
  const runner = remoteToggleRunner(() => { calls += 1; return new Promise((r) => { finish = () => r({ ...confirmed, enabled: false }); }); });
  const first = runner.run({ enabled: false }, confirmed);
  assert.equal(runner.busy, true);
  assert.equal(await runner.run({ enabled: true }, confirmed), null);
  finish();
  const done = await first;
  assert.equal(calls, 1);
  assert.equal(done.state.enabled, false);
  assert.equal(done.error, '');
  assert.equal(runner.busy, false);
});

test('a computer whose Remote switch is off reads as off, not online', () => {
  const host = (id, accepting) => ({ id, name: id, lastSeenAt: '', online: true, remoteEnabled: true, accepting });
  assert.equal(hostPaused(host('a', false)), true);
  assert.equal(hostPaused(host('a', null)), false);
  assert.equal(hostPaused(host('a', true)), false);
  const rows = hostSwitchRows([host('a', false), host('b', true)], 'b', 'ready');
  assert.equal(rows[0].status, 'Remote is off');
  assert.equal(rows[1].status, 'Connected');
});

test('a phone names the exact switch that turns Remote on', () => {
  assert.equal(
    remoteOffReason('LAPTOP'),
    'Remote is off on LAPTOP. On that computer, open Noyce and turn on Settings > Devices and phone > Use this desktop from your phone. This connects on its own once it is on.',
  );
});

test('a shared chat says what stops a phone opening it, and only when something does', () => {
  const state = (patch) => ({ enabled: false, auto_on_lock: false, screen_locked: false, effective_enabled: false, headless: false, host_name: 'LAPTOP', ...patch });
  assert.equal(remoteBlock(state({ enabled: true, effective_enabled: true }), true), null);
  assert.equal(remoteBlock(null, null), null, 'nothing is claimed before the computer has said');
  assert.deepEqual(remoteBlock(state(), true), { text: 'Remote is off on this computer', fix: 'turn-on' });
  assert.match(remoteBlock(state({ auto_on_lock: true }), true).text, /only while this computer is locked/);
  assert.equal(remoteBlock(state(), false).fix, 'sign-in');
});
