import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { within } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));

test('a setup step that never answers fails after its limit instead of holding the link forever', async () => {
  // A phone back from the background can leave the session or key lookup waiting for good;
  // only restarting the app used to clear it.
  await assert.rejects(within(new Promise(() => {}), 20), /did not answer/);
  assert.equal(await within(Promise.resolve('ok'), 20), 'ok');
  await assert.rejects(within(Promise.reject(new Error('boom')), 20), /boom/);
});
