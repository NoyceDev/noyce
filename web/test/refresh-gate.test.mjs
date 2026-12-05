import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { gatedRefresh, newRefreshGate } = await import(new URL('../app-ui/shell/refresh-gate.ts', import.meta.url));

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test('asks made while a list refresh runs fold into one more refresh after it', async () => {
  const gate = newRefreshGate();
  let started = 0;
  let finish = () => {};
  const start = () => { started += 1; return new Promise((resolve) => { finish = resolve; }); };
  const ask = () => gatedRefresh(gate, start, ask);

  ask();
  await tick();
  assert.equal(started, 1);
  // A streaming reply asks again and again while the first round is still out.
  ask(); ask(); ask();
  await tick();
  assert.equal(started, 1, 'no second round while the first is running');

  finish();
  await tick();
  assert.equal(started, 2, 'exactly one follow-up round');
  finish();
  await tick();
  assert.equal(started, 2, 'and nothing after it when nobody asked again');
  assert.equal(gate.running, false);
});

test('a failed refresh does not block the next one', async () => {
  const gate = newRefreshGate();
  let started = 0;
  gatedRefresh(gate, () => { started += 1; return Promise.reject(new Error('no answer')); }, () => {});
  await tick();
  gatedRefresh(gate, () => { started += 1; return Promise.resolve(); }, () => {});
  await tick();
  assert.equal(started, 2);
});
