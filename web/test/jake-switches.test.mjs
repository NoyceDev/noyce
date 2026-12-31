// Jake may live on another computer. This one then answers from its own copy, which hears of a
// change a little later: a switch must not jump back in between.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { askJake } = await import(new URL('../app-ui/data/jake.ts', import.meta.url));

const copy = () => ({ enabled: true, nudges: true, trusted: { pr_comment: 'x', event: 'x' } });
/** A computer whose copy says `settings` until the test changes it. */
const computer = (settings = copy()) => ({ settings, fails: false, async command(it) { if (this.fails && it.op !== 'state') throw new Error('No answer.'); return { type: 'jake', settings: this.settings }; } });
const enabled = async (source) => (await askJake(source, 'state')).settings.enabled;

test('what was pressed stays while the copy here is old, and the copy counts again once it knows', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  const source = computer();
  const answer = await askJake(source, 'settings', { settings: { enabled: false } });
  assert.equal(answer.settings.enabled, false);
  assert.equal(answer.settings.nudges, true);
  assert.equal(await enabled(source), false);
  t.mock.timers.tick(6000);
  assert.equal(await enabled(source), false, 'still the old copy');
  source.settings = { ...copy(), enabled: false };
  assert.equal(await enabled(source), false);
  // Changed on another device: from here on that shows.
  source.settings = copy();
  assert.equal(await enabled(source), true);
});

test('two presses in a row end at the second', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  const source = computer();
  await askJake(source, 'settings', { settings: { enabled: false } });
  await askJake(source, 'settings', { settings: { enabled: true } });
  assert.equal(await enabled(source), true);
  source.settings = { ...copy(), enabled: false };
  assert.equal(await enabled(source), true, 'only the first press arrived so far');
});

test('a change that failed or never arrives does not stay', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  const source = computer();
  source.fails = true;
  await assert.rejects(askJake(source, 'settings', { settings: { enabled: false } }));
  assert.equal(await enabled(source), true);
  source.fails = false;
  await askJake(source, 'settings', { settings: { enabled: false } });
  t.mock.timers.tick(61_000);
  assert.equal(await enabled(source), true);
});

test('what he may send by himself stays as pressed too, one or everything', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  const source = computer();
  const trusted = async () => (await askJake(source, 'state')).settings.trusted;
  await askJake(source, 'trust', { action: 'pr_comment', on: false });
  assert.deepEqual(Object.keys(await trusted()), ['event']);
  await askJake(source, 'trust', { action: 'everything', on: false });
  assert.deepEqual(await trusted(), {});
  assert.deepEqual(Object.keys(source.settings.trusted), ['pr_comment', 'event'], 'the answer itself is not changed');
});
