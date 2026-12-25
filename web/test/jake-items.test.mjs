// What a phone makes of Jake's rows in the account. The rows are the ones a computer writes:
// crates/daemon/src/jake/phone.rs checks the same file.
import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { fixture } from './jake-standin.mjs';

register('./ts-resolve-hook.mjs', import.meta.url);
const { searchIn, stateOf, threadOf, withWaiting } = await import('../app-ui/data/jake-items.ts');
const NOW = Date.parse('2026-12-20T12:00:00Z');
const items = new Map(Object.entries(fixture('items-v1')).map(([name, row]) => [`row/${name}`, row]));
items.set('said/s1', { text: 'Two things.', at: '2026-12-20T09:10:30Z' });
items.set('said/s2', { text: '[quiet]', at: '2026-12-20T09:10:40Z' });
const texts = (thread) => thread.messages.map((it) => it.text.split('\n')[0]);

test('the conversation is the one the computer shows, in his words and in order', () => {
  const thread = threadOf(items, [], undefined, NOW);
  assert.deepEqual(texts(thread), [
    'NOY-1 Add an export is yours now. Shall I start on it?', 'Checks failed: Shop.', 'You have 2 open tickets in NOY:',
    'I need you for NOY-3 Fix the total.', 'What is left?', 'Two things.', 'Tell me at nine',
  ]);
  const of = (id) => thread.messages.find((it) => it.id === id);
  assert.deepEqual([of('m1').mine, of('m1').starred, of('m1').reactions], [true, true, [{ mine: false, emoji: '\u{1F44D}' }]]);
  assert.deepEqual([of('m3').reply_to, of('m3').error], [{ id: 'm1', mine: true, text: 'What is left?' }, 'His agent did not start.']);
  assert.deepEqual([of('news-1').task_id, of('news-1').about, of('news-3').several, of('s1').mine], ['t1', 'task_proposed', true, false]);
  assert.equal(thread.earlier, false);
  // Two weeks at first; more when the person goes back.
  const later = Date.parse('2027-01-10T12:00:00Z');
  assert.deepEqual([threadOf(items, [], undefined, later).messages.length, threadOf(items, [], undefined, later).earlier], [0, true]);
  assert.equal(threadOf(items, [], '2026-12-20T00:00:00Z', later).messages.length, 7);
});

test('a computer that adds no words yet still leaves a plain title', () => {
  const raw = new Map([...items].map(([name, row]) => { const { said: _, ...rest } = row; return [name, rest]; }));
  assert.ok(texts(threadOf(raw, [], undefined, NOW)).includes('NOY-1 Add an export'));
});

test('lists, reminders, tasks and drafts are arranged as the computer arranges them', () => {
  const state = stateOf(items, [], NOW);
  assert.deepEqual(state.lists.map((it) => [it.list, it.text, Boolean(it.done_at)]), [['later', 'Read', false], ['today', 'Bread', false], ['today', 'Milk', true]]);
  assert.deepEqual(state.reminders.map((it) => it.text), ['Call', 'Stand-up']);
  assert.deepEqual(state.tasks.map((it) => it.task.id), ['t3', 't2', 't1']);
  assert.deepEqual(state.tasks[1].rows.map((it) => [it.who, it.on, it.how]), [['Codex', 'Desk', 'working'], ['Claude Code', 'Laptop', 'next']]);
  assert.deepEqual([state.tasks[0].task.wait, state.tasks[0].outbox[0].body], [{ reason: 'approval' }, 'The total is right now.']);
  assert.deepEqual([state.mood, state.usage_today], ['waiting', null]);
});

test('what the person did here shows at once and counts once', () => {
  const at = '2026-12-20T11:00:00Z';
  const does = (request, n) => ({ kind: 'do', id: `d${n}`, at, request });
  const waiting = [
    { kind: 'say', id: 'w1', at, text: 'And the total?', reply_to: 's1' },
    { kind: 'say', id: 'm1', at, text: 'What is left?' },
    ...[{ op: 'tick', id: 2, done: true }, { op: 'tick', id: 3 }, { op: 'unremind', id: 1 }, { op: 'approve', task: 't3' }, { op: 'star', id: 's1', on: true }, { op: 'react', id: 's1', emoji: '\u{1F44D}' }].map(does),
  ];
  const thread = threadOf(items, waiting, undefined, NOW);
  // m1 is a message he has already.
  assert.deepEqual(thread.messages.filter((it) => it.text === 'What is left?').map((it) => [it.waits, it.starred]), [[undefined, true]]);
  const last = thread.messages.at(-1);
  assert.deepEqual([last.id, last.waits, last.reply_to], ['w1', true, { id: 's1', mine: false, text: 'Two things.' }]);
  const answer = thread.messages.find((it) => it.id === 's1');
  assert.deepEqual([answer.starred, answer.reactions], [true, [{ mine: true, emoji: '\u{1F44D}' }]]);
  const state = stateOf(items, waiting, NOW);
  assert.deepEqual(state.lists.map((it) => [it.id, Boolean(it.done_at)]), [[2, true], [1, true]]);
  assert.deepEqual(state.reminders.map((it) => it.id), [2]);
  assert.deepEqual([state.tasks[0].asked, state.mood], [true, 'watching']);
  // One the account refused is said, and changes nothing.
  assert.equal(stateOf(items, [{ ...does({ op: 'unremind', id: 1 }, 9), error: 'x' }], NOW).reminders.length, 2);
  // In the answer of a computer that has not taken it: there once, and gone when it has.
  assert.deepEqual(withWaiting(thread, waiting), thread);
  assert.equal(withWaiting({ ...thread, messages: [] }, waiting).messages.length, 2);
  assert.deepEqual(searchIn(items, waiting, 'TOTAL', false).map((it) => it.id), ['w1', 'news-6']);
  assert.deepEqual(searchIn(items, [], '', true).map((it) => it.id), ['m1']);
});
