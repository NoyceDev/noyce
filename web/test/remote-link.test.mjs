import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { within, setupFailureReason } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));

test('a setup step that never answers fails after its limit instead of holding the link forever', async () => {
  // A phone back from the background can leave the session or key lookup waiting for good;
  // only restarting the app used to clear it.
  await assert.rejects(within(new Promise(() => {}), 20), /did not answer/);
  assert.equal(await within(Promise.resolve('ok'), 20), 'ok');
  await assert.rejects(within(Promise.reject(new Error('boom')), 20), /boom/);
});

test('a failed setup says what went wrong and what to do, instead of one generic line', () => {
  // An outdated desktop used to show "could not reach the directory" every 15 seconds for good.
  assert.match(setupFailureReason(new Error('Update your desktop app.'), true), /Update Gnomcode on your computer/);
  assert.match(setupFailureReason(new Error('Missing device key'), true), /approve this phone again/);
  assert.match(setupFailureReason(new Error('A setup step did not answer'), true), /did not answer in time.*Retrying/);
  assert.match(setupFailureReason(new Error('Directory unavailable'), true), /Retrying/);
  assert.match(setupFailureReason(new Error('anything'), false), /offline/);
  assert.match(setupFailureReason('not an error', true), /Retrying/);
});
