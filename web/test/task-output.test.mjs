// The output of a background task, put together from the pieces the computer sends.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { KEPT_CHARS, NOTHING, nextOutput, taskEnded } from '../app-ui/data/task-output.ts';
import { isWrite, requestPriority, canRepeat } from '../app-ui/data/request-lane.ts';

const piece = (over) => ({ text: '', line: '', next: 0, seen: 0, fresh: false, cut: false, ...over });

test('whole lines are added, and the line being written is replaced', () => {
  let out = nextOutput(NOTHING, piece({ text: 'one\n', line: 'tw', next: 4, seen: 6, fresh: true }));
  assert.deepEqual([out.text, out.line, out.after, out.seen], ['one\n', 'tw', 4, 6]);
  out = nextOutput(out, piece({ text: 'two\n', line: '50%', next: 8, seen: 11 }));
  assert.deepEqual([out.text, out.line], ['one\ntwo\n', '50%']);
  out = nextOutput(out, piece({ line: '100%', next: 8, seen: 15 }));
  assert.deepEqual([out.text, out.line, out.seen], ['one\ntwo\n', '100%', 15]);
});

test('output that starts afresh takes the place of the old', () => {
  const old = nextOutput(NOTHING, piece({ text: 'old\n', next: 4, seen: 4, fresh: true }));
  const out = nextOutput(old, piece({ text: 'new\n', next: 900, seen: 900, fresh: true, cut: true }));
  assert.deepEqual([out.text, out.cut], ['new\n', true]);
});

test('an answer without output keeps what is shown', () => {
  const old = nextOutput(NOTHING, piece({ text: 'kept\n', next: 5, seen: 5, fresh: true }));
  assert.equal(nextOutput(old, { notice: 'gone' }), old);
});

test('a very long output keeps its end, from the start of a line, and says so', () => {
  const line = `${'x'.repeat(99)}\n`;
  const out = nextOutput(NOTHING, piece({ text: line.repeat(KEPT_CHARS / 100 + 50), next: 1, seen: 1, fresh: true }));
  assert.ok(out.text.length <= KEPT_CHARS && out.text.length > KEPT_CHARS - 200);
  assert.ok(out.text.startsWith('xxx') && out.text.length % 100 === 0 && out.cut);
});

test('only a task that ended has no more to come; an unknown one may still print', () => {
  for (const state of ['completed', 'failed', 'stopped']) assert.equal(taskEnded(state), true);
  for (const state of ['running', 'unknown', undefined]) assert.equal(taskEnded(state), false);
});

test('reading output changes nothing and never waits behind lists', () => {
  assert.equal(isWrite('task_output'), false);
  assert.equal(requestPriority('task_output'), requestPriority('message_being_written'));
  assert.equal(canRepeat({ type: 'task_output' }), false);
});
