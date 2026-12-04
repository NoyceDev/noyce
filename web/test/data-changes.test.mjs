import test from 'node:test';
import assert from 'node:assert/strict';
import { announceChange, onDataChange, touches, wasDeleted } from '../app-ui/data/changes.ts';
import { runOnce } from '../app-ui/ui/busy.ts';

test('a change made here reaches every listener of that source, and only that source', () => {
  const source = {};
  const other = {};
  const heard = [];
  const stop = onDataChange(source, (change) => heard.push(change));
  onDataChange(other, () => assert.fail('another source must not hear it'));
  announceChange(source, ['chats', 'activity'], ['claude:a']);
  assert.deepEqual(heard, [{ topics: ['chats', 'activity'], deleted: ['claude:a'] }]);
  assert.equal(wasDeleted(source, 'nope', 'claude:a'), true);
  assert.equal(wasDeleted(other, 'claude:a'), false);
  stop();
  announceChange(source, ['chats']);
  assert.equal(heard.length, 1);
});

test('changes from the desktop feed arrive through the same hub, and deleted chats are remembered', () => {
  let push;
  const source = { onDataChanged: (fn) => { push = fn; return () => undefined; } };
  const heard = [];
  onDataChange(source, (change) => heard.push(change.topics.join(',')));
  push({ topics: ['settings'], deleted: [] });
  push({ topics: ['chats'], deleted: ['codex:b'] });
  assert.deepEqual(heard, ['settings', 'chats']);
  assert.equal(wasDeleted(source, 'codex:b'), true);
});

test('a change names a view when it shares a topic, and "*" names every view', () => {
  assert.equal(touches({ topics: ['chats'] }, ['projects', 'chats']), true);
  assert.equal(touches({ topics: ['bots'] }, ['chats']), false);
  assert.equal(touches({ topics: ['*'] }, ['chats']), true);
});

test('a second press while an action runs does nothing, and the action can run again after', async () => {
  const running = new Set();
  let calls = 0;
  let finish;
  const work = () => { calls += 1; return new Promise((resolve) => { finish = resolve; }); };
  const first = runOnce(running, 'hibernate', work);
  const second = await runOnce(running, 'hibernate', work);
  assert.equal(second, undefined);
  assert.equal(calls, 1);
  finish('done');
  assert.equal(await first, 'done');
  await runOnce(running, 'hibernate', async () => { calls += 1; });
  assert.equal(calls, 2);
});

test('a failed action frees its button for a retry', async () => {
  const running = new Set();
  await assert.rejects(runOnce(running, 'delete', async () => { throw new Error('no answer'); }));
  assert.equal(running.has('delete'), false);
});
