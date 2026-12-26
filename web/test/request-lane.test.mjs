import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { RequestLane, HIGH, NORMAL, LOW, dedupeKey, requestPriority, isWrite } = await import(new URL('../app-ui/data/request-lane.ts', import.meta.url));

const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };

test('a burst of bulk reads cannot hold up the chat being opened', async () => {
  const lane = new RequestLane(2);
  const started = [];
  const gates = [];
  for (let i = 0; i < 6; i++) {
    const g = deferred();
    gates.push(g);
    void lane.run(LOW, () => { started.push(`bulk${i}`); return g.promise; });
  }
  assert.deepEqual(started, ['bulk0', 'bulk1']);
  const chat = deferred();
  void lane.run(HIGH, () => { started.push('chat'); return chat.promise; });
  assert.deepEqual(started, ['bulk0', 'bulk1', 'chat']);
  gates[0].resolve();
  await new Promise((r) => setImmediate(r));
  assert.equal(started.at(-1), 'bulk2');
  assert.equal(lane.queued, 3);
});

test('queued reads start in priority order and one failing read frees its slot', async () => {
  const lane = new RequestLane(1);
  const order = [];
  const first = deferred();
  const results = [lane.run(LOW, () => { order.push('first'); return first.promise; })];
  results.push(lane.run(LOW, () => { order.push('low'); return Promise.reject(new Error('boom')); }).catch((e) => e.message));
  results.push(lane.run(NORMAL, () => { order.push('normal'); return Promise.resolve('ok'); }));
  first.resolve('done');
  const out = await Promise.all(results);
  assert.deepEqual(order, ['first', 'normal', 'low']);
  assert.deepEqual(out, ['done', 'boom', 'ok']);
});

test('only reads are shared; changes and typed input are never deduplicated', () => {
  assert.equal(dedupeKey({ type: 'sessions', page: 1 }, 'sessions'), dedupeKey({ page: 1, type: 'sessions' }, 'sessions'));
  assert.notEqual(dedupeKey({ type: 'chat', session_id: 'a' }, 'chat'), dedupeKey({ type: 'chat', session_id: 'b' }, 'chat'));
  assert.equal(dedupeKey({ type: 'prompt', text: 'x' }, 'prompt_ack'), null);
  assert.equal(dedupeKey({ type: 'terminal_input', data: 'x' }, 'terminal_input_ack'), null);
  assert.equal(dedupeKey({ type: 'chat', session_id: 'a', request_id: 'r1' }, 'chat'), null);
  assert.equal(requestPriority('terminal_input'), HIGH);
  assert.equal(requestPriority('chat'), HIGH);
  assert.equal(requestPriority('insights'), LOW);
});

test('folder browsing, tasks and other list reads are not held or deduplicated as writes', () => {
  for (const type of ['workspaces', 'tasks', 'task_preview', 'jira_issues', 'models', 'agent_commands', 'plugin_list', 'git_log', 'repo_list', 'pull_requests']) {
    assert.equal(isWrite(type), false, type);
    assert.notEqual(dedupeKey({ type }, type), null, type);
  }
  assert.equal(requestPriority('workspaces'), HIGH);
  assert.equal(requestPriority('models'), HIGH);
  assert.equal(requestPriority('tasks'), NORMAL);
  // Waits for news on the desktop, so it must not hold one of the few places of the bulk reads.
  assert.equal(isWrite('message_being_written'), false);
  assert.equal(requestPriority('message_being_written'), HIGH);
  for (const type of ['task_start_worktree', 'git_commit', 'plugin_install', 'set_chat_remote', 'jira_link']) assert.equal(isWrite(type), true, type);
});

test('what waits in the queue is not read last: it would stay on screen after it went out', () => {
  assert.equal(requestPriority('schedules'), NORMAL);
});
