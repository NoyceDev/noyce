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
  assert.deepEqual(nextGrowing(null, answer({ last: 'a1' }), 'One.'), { show: shown, leave: false });
  assert.deepEqual(nextGrowing(shown, answer({ stored: true, last: 'a2' }), 'One. Two.'), { show: shown, leave: true });
  assert.deepEqual(nextGrowing(shown, answer({ last: 'a1' }), ''), { show: shown, leave: true });
  // The last reply of the turn before is never shown as a new one.
  assert.deepEqual(nextGrowing(null, answer({ stored: true, last: 'a1' }), 'Old.'), { show: null, leave: false });
});
