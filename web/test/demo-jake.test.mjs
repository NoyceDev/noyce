import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { DemoJake } = await import('../app-ui/data/demo-jake.ts');
const { repliesTo, stepToOpen } = await import('../app-ui/data/jake.ts');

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

test('Open under a message leads to the chat its task card leads to', () => {
  const row = (place, more) => ({ place, step: null, chat: null, machine: null, ...more });
  const listed = { rows: [row(1, { step: 's1', chat: 'c1' }), row(2, { step: 's2', chat: 'c2', machine: 'laptop' }), row(3)], steps: [{ id: 's1', run_id: 'r1' }] };
  assert.deepEqual([stepToOpen(listed).chat, stepToOpen(listed).machine], ['c2', 'laptop']);
  const machines = { list: [{ id: 'laptop', name: 'LAPTOP' }] };
  const plain = { steps: [{ id: 's1', run_id: 'r1' }, { id: 's2', run_id: null, chat: 'far', machine_id: 'laptop' }, { id: 's3', run_id: null }] };
  assert.deepEqual(stepToOpen(plain, machines), { chat: 'far', machine: 'laptop', step: 's2' });
  assert.deepEqual(stepToOpen({ steps: [{ id: 's1', run_id: 'r1' }] }, machines), { chat: 'r1', machine: null, step: 's1' });
  // Nothing has started: there is no button that does nothing.
  const task = { task: { id: 't', status: 'waiting', wait: { reason: 'approval' } }, steps: [{ id: 's1', run_id: null }], outbox: [] };
  const said = { id: 'm', mine: false, about: 'approval_waiting', task_id: 't' };
  assert.equal(stepToOpen(task), null);
  assert.deepEqual(repliesTo(said, [said], { tasks: [task], brief: [] }), []);
  task.steps[0].run_id = 'r1';
  assert.deepEqual(repliesTo(said, [said], { tasks: [task], brief: [] }), ['open-chat']);
});

test('offered work can be refined first, and refined work starts only with a button', () => {
  const said = { id: 'news-1', mine: false, text: '', at: '2026-12-29T10:00:00Z', about: 'task_proposed', task_id: 't' };
  const state = (wanted, more = {}) => ({ tasks: [{ task: { id: 't', status: 'proposed', wait: null, wanted }, steps: [], outbox: [] }], brief: [], settings: { refines: true }, ...more });
  assert.deepEqual(repliesTo(said, [said], state(null)), ['start', 'refine', 'later']);
  assert.deepEqual(repliesTo(said, [said], state(null, { settings: {} })), ['start', 'later'], 'off until they want it');
  assert.deepEqual(repliesTo(said, [said], state(null, { account: { note: null } })), ['start', 'later'], 'no computer to write it');
  assert.deepEqual(repliesTo(said, [said], state({ said: 'Fix it', refined: 'Fix the crash' })), ['start', 'start-mine', 'later']);
});
