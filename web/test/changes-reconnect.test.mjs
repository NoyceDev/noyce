// The console asks a restarted service again within 5 s, however long it was away. One too old to
// send notices is asked once a minute.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource } = await import(new URL('../app-ui/data/local.ts', import.meta.url));

/** The waits between the first tries, each answered by `answer`. */
async function waits(t, tries, answer) {
  const seen = [];
  let stop = () => undefined;
  const done = new Promise((resolve) => {
    t.mock.method(globalThis, 'setTimeout', (fn, ms) => {
      seen.push(ms);
      if (seen.length === tries) resolve(undefined); else queueMicrotask(fn);
      return 0;
    });
  });
  t.mock.method(globalThis, 'fetch', async () => answer(seen.length));
  stop = new LocalSource().onDataChanged(() => undefined);
  await done;
  stop();
  return seen;
}

test('a service that is away is asked at least every 5 seconds', async (t) => {
  assert.deepEqual(await waits(t, 6, () => { throw new TypeError('Failed to fetch'); }), [1000, 2000, 4000, 5000, 5000, 5000]);
});

test('a desktop too old to send notices is asked again rarely', async (t) => {
  assert.deepEqual(await waits(t, 3, () => new Response('', { status: 404 })), [60000, 60000, 60000]);
});

test('once an update brings the notices, a later restart is noticed quickly', async (t) => {
  const seen = await waits(t, 4, (n) => (n === 0 ? new Response('', { status: 404 }) : new Response(n === 1 ? new Blob(['']).stream() : null, { status: n === 1 ? 200 : 503 })));
  assert.deepEqual(seen, [60000, 1000, 2000, 4000]);
});
