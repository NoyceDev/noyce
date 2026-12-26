import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { keepSame } = await import(new URL('../app-ui/data/keep-same.ts', import.meta.url));

const chat = (id, more = {}) => ({ id, title: `Chat ${id}`, state: 'idle', subagents: [{ id: `${id}-sub`, state: 'idle' }], ...more });

test('a list read again without news is the list already shown', () => {
  const shown = [chat('a'), chat('b')];
  assert.equal(keepSame(shown, structuredClone(shown)), shown);
  assert.equal(keepSame(null, null), null);
});

test('only what changed is new, wherever it moved to', () => {
  const shown = [chat('a'), chat('b'), chat('c')];
  const next = keepSame(shown, [chat('c', { state: 'running' }), chat('a'), chat('b')]);
  assert.notEqual(next, shown);
  assert.equal(next[0].state, 'running');
  assert.equal(next[0].subagents, shown[2].subagents);
  assert.equal(next[1], shown[0]);
  assert.equal(next[2], shown[1]);
});

test('a field that came, went or lost its value is a change', () => {
  const shown = { a: 1 };
  assert.deepEqual(keepSame(shown, { a: 1, b: undefined }), { a: 1, b: undefined });
  assert.notEqual(keepSame(shown, { a: 1, b: undefined }), shown);
  assert.deepEqual(keepSame({ a: 1, b: 2 }, { a: 1 }), { a: 1 });
  assert.deepEqual(keepSame([chat('a'), chat('b')], [chat('a')]).length, 1);
  assert.deepEqual(keepSame([chat('a')], []), []);
  assert.equal(keepSame({ a: 1 }, null), null);
});

test('maps keep their entries, and two items with the same id do not swap', () => {
  const shown = new Map([['a', { n: 1 }], ['b', { n: 2 }]]);
  assert.equal(keepSame(shown, structuredClone(shown)), shown);
  const next = keepSame(shown, new Map([['a', { n: 1 }], ['b', { n: 3 }]]));
  assert.equal(next.get('a'), shown.get('a'));
  assert.equal(next.get('b').n, 3);
  assert.deepEqual(keepSame([{ id: 'x', n: 1 }, { id: 'x', n: 2 }], [{ id: 'x', n: 1 }, { id: 'x', n: 2 }]), [{ id: 'x', n: 1 }, { id: 'x', n: 2 }]);
});
