import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { DemoJake } = await import('../app-ui/data/demo-jake.ts');
const { repliesTo } = await import('../app-ui/data/jake.ts');

const NOTE = 'This is a demo. Download Noyce to do this with your own agents.';
const ask = (jake, op, more = {}) => jake.command({ type: 'jake', op, ...more }, NOTE);

test('the demo opens on a conversation with something to send', () => {
  const jake = new DemoJake();
  const { messages, typing } = ask(jake, 'thread');
  const state = ask(jake, 'state');
  assert.ok(messages.length >= 3);
  assert.equal(typing, false);
  assert.equal(state.settings.met, true);
  assert.deepEqual(repliesTo(messages.at(-1), messages, state), ['send', 'discard']);
  assert.deepEqual([...messages].sort((a, b) => a.at.localeCompare(b.at)), messages);
});

test('sending the draft marks it sent, and throwing it away marks it thrown away', () => {
  for (const [op, status, line] of [['approve', 'published', 'published'], ['discard', 'discarded', 'discarded']]) {
    const jake = new DemoJake();
    const state = ask(jake, op, { task: ask(jake, 'state').tasks[0].task.id });
    assert.equal(state.tasks[0].task.status, status);
    assert.equal(state.tasks[0].outbox[0].state, line);
    assert.equal(state.mood, 'watching');
  }
});

test('a message gets an answer that says this is a demo', () => {
  const jake = new DemoJake();
  const { messages } = ask(jake, 'say', { id: 'mine', text: 'fix the login bug' });
  assert.deepEqual(messages.at(-2).text, 'fix the login bug');
  assert.equal(messages.at(-1).mine, false);
  assert.match(messages.at(-1).text, /demo/);
  assert.equal(ask(jake, 'react', { id: 'mine', emoji: 'x' }).messages.at(-2).reactions.length, 1);
  assert.equal(ask(jake, 'star', { id: 'mine', on: true }).messages.at(-2).starred, true);
  assert.equal(ask(jake, 'search', { text: 'LOGIN' }).messages.length, 1);
});

test('what needs a real computer says so', () => {
  assert.throws(() => ask(new DemoJake(), 'connect'), new Error(NOTE));
  assert.equal(new DemoJake().command({ type: 'plugins' }, NOTE), null);
});
