import assert from 'node:assert/strict';
import { register } from 'node:module';
import test from 'node:test';

register('./ts-resolve-hook.mjs', import.meta.url);
const { isFinished, nextGrowing } = await import(new URL('../app-ui/data/growing-reply.ts', import.meta.url));

const m = (id, role, more = {}) => ({ id, role, text: id, tool: null, at: '', ...more });
const answer = (more) => ({ hosted: true, at: 1, text: null, stored: false, last: null, ...more });

test('the growing reply gives way in the drawing that brings the finished one, never before', () => {
  const growing = { text: 'One.', last: 'a1' };
  const before = [m('u1', 'user'), m('a1', 'assistant'), m('u2', 'user')];
  assert.equal(isFinished(growing, before), false);
  // Its thinking and its steps are not the reply.
  const steps = [...before, m('s1', 'system', { thought: true }), m('t1', 'tool')];
  assert.equal(isFinished(growing, steps), false);
  assert.equal(isFinished(growing, [...steps, m('a2', 'assistant')]), true);
  // The list is behind what the computer already stored: the reply after it is still being written.
  assert.equal(isFinished({ text: 'Two.', last: 'a2' }, steps), false);
  // The first reply of a chat.
  assert.equal(isFinished({ text: 'One.', last: null }, [m('u1', 'user')]), false);
  assert.equal(isFinished({ text: 'One.', last: null }, [m('u1', 'user'), m('a1', 'assistant')]), true);
});

test('stored or empty text keeps what is shown for a moment and shows nothing new', () => {
  const shown = { text: 'One.', last: 'a1' };
  assert.deepEqual(nextGrowing(null, answer({ last: 'a1' }), 'One.'), shown);
  assert.deepEqual(nextGrowing(shown, answer({ stored: true, last: 'a2' }), 'One. Two.'), shown);
  assert.deepEqual(nextGrowing(shown, answer({ last: 'a1' }), ''), shown);
  // The last reply of the turn before is never shown as a new one.
  assert.equal(nextGrowing(null, answer({ stored: true, last: 'a1' }), 'Old.'), null);
});

test('a clipped Codex screen fragment gives way to the commentary already saved in the same turn', () => {
  const full = 'The approved changes are pushed in `69c11cac`. Local type checking, lint, Clippy, and the browser smoke tests passed. GitHub has no failures so far.';
  const fragment = { text: 'in `69c11cac`. Local type checking, lint, Clippy, and the\nbrowser smoke tests passed.', last: 'a1' };
  const sameTurn = [m('u1', 'user'), m('a1', 'assistant', { text: full }), m('t1', 'tool')];
  assert.equal(isFinished(fragment, sameTurn, true), true);
  assert.equal(isFinished(fragment, sameTurn), false);
  assert.equal(isFinished(fragment, [...sameTurn, m('u2', 'user')], true), false);
  assert.equal(isFinished({ ...fragment, text: 'tests passed.' }, sameTurn, true), false);
  assert.equal(isFinished({ ...fragment, text: fragment.text + ' Working on the next step.' }, sameTurn, true), false);
});

test('an unchanged live frame keeps its old anchor when the stored transcript moves ahead', () => {
  const shown = { text: 'One.', last: 'a1' };
  assert.equal(nextGrowing(shown, answer({ last: 'a2' }), shown.text), shown);
  assert.deepEqual(nextGrowing(shown, answer({ last: 'a2' }), 'One. Two.'), { text: 'One. Two.', last: 'a2' });
});
