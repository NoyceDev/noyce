// An open chat fetches only its end on news, and what you sent is matched to the saved copy
// however the agent stores it.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { mergeTail, notInChatYet, pendingArrived, takenFromQueue, UNSEEN_AFTER_MS, unseenStatus } = await import(new URL('../app-ui/data/chat-tail.ts', import.meta.url));

const msg = (id, role = 'assistant', text = id, at = '2026-12-06T10:00:00Z') => ({ id, role, text, tool: null, at });

test('the end of the chat joins what is shown, replacing the overlap', () => {
  const shown = [msg('a'), msg('b'), msg('c')];
  const tail = [msg('b'), msg('c', 'assistant', 'c grew'), msg('d')];
  assert.deepEqual(mergeTail(shown, tail, 3).map((m) => m.text), ['a', 'b', 'c grew', 'd']);
});

test('no overlap means too much is new: the full page is needed', () => {
  assert.equal(mergeTail([msg('a'), msg('b')], [msg('x'), msg('y')], 2), null);
});

test('a short end is the whole chat', () => {
  assert.deepEqual(mergeTail([msg('a'), msg('b')], [msg('b')], 30).map((m) => m.id), ['b']);
  assert.deepEqual(mergeTail([msg('a')], [], 30), []);
});

const sent = msg('local-1', 'user', 'fix the build', '2026-12-06T10:00:05Z');

test('a saved copy with the same words is the sent message', () => {
  assert.equal(pendingArrived([msg('u1', 'user', 'fix  the\nbuild', '2026-12-06T10:00:06Z')], sent), true);
  assert.equal(pendingArrived([msg('u1', 'user', 'something else', '2026-12-06T10:00:06Z')], sent), false);
});

test('an agent that stores the words changed still clears the pending copy, once', () => {
  const mark = { last: 'a1', ahead: 0 };
  const saved = [msg('u0', 'user', 'old'), msg('a1')];
  assert.equal(pendingArrived(saved, sent, mark), false, 'nothing new yet');
  assert.equal(pendingArrived([...saved, msg('u1', 'user', '<wrapped>fix the build [Attachment: /x]</wrapped>')], sent, mark), true);
  assert.equal(pendingArrived([...saved, msg('a2')], sent, mark), false, 'agent output alone is not your message');
  assert.equal(pendingArrived([msg('older', 'user', 'from scrolling up'), ...saved], sent, mark), false, 'older history is not new');
});

test('two sends in a row: the first saved copy clears only the first', () => {
  const first = { last: 'u0', ahead: 0 };
  const second = { last: 'u0', ahead: 1 };
  const saved = [msg('u0', 'user', 'old'), msg('u1', 'user', 'changed one')];
  assert.equal(pendingArrived(saved, sent, first), true);
  assert.equal(pendingArrived(saved, { ...sent, text: 'other' }, second), false);
  assert.equal(pendingArrived([...saved, msg('u2', 'user', 'changed two')], { ...sent, text: 'other' }, second), true);
});

test('an older message with the same words is not the one just sent', () => {
  // You sent "continue" a minute ago and again now: the earlier copy must not clear the new one.
  const again = msg('local-2', 'user', 'continue', '2026-12-06T10:01:00Z');
  const mark = { last: 'a1', ahead: 0 };
  const saved = [msg('u0', 'user', 'continue', '2026-12-06T10:00:30Z'), msg('a1', 'assistant', 'done', '2026-12-06T10:00:40Z')];
  assert.equal(pendingArrived(saved, again, mark), false);
  assert.equal(pendingArrived([...saved, msg('u1', 'user', 'continue', '2026-12-06T10:01:02Z')], again, mark), true);
});

test('when the message shown at the send is gone, matching words still clear it', () => {
  const mark = { last: 'gone', ahead: 0 };
  assert.equal(pendingArrived([msg('u1', 'user', 'fix the build', '2026-12-06T10:00:06Z')], sent, mark), true);
  assert.equal(pendingArrived([msg('u1', 'user', 'other', '2026-12-06T10:00:06Z')], sent, mark), false);
});

test('un-marked initial launch message clears when first message scrolled out and later replies exist', () => {
  const initial = msg('local-launch-1700000000000', 'user', 'Start the migration', '2026-12-06T09:00:00Z');
  const pagedWindow = [
    msg('a150', 'assistant', 'Applied step 50.', '2026-12-06T09:10:00Z'),
    msg('u151', 'user', 'continue', '2026-12-06T09:11:00Z'),
    msg('a151', 'assistant', 'Done.', '2026-12-06T09:12:00Z'),
  ];
  assert.equal(pendingArrived(pagedWindow, initial), true);
  assert.deepEqual(
    unseenStatus(pagedWindow, [initial], (m) => pendingArrived(pagedWindow, m), 'idle', Date.parse('2026-12-06T09:15:00Z')),
    { unseen: null, candidate: null, dueMs: null },
  );
  // A lone system event after send does not count as an agent reply.
  assert.equal(pendingArrived([msg('s1', 'system', 'session note', '2026-12-06T09:01:00Z')], initial), false);
});

test('legitimate newly sent message with no reply after it stays pending and triggers unseen after timeout', () => {
  const sendMs = Date.parse('2026-12-06T10:05:00Z');
  const followUp = msg('local-followup', 'user', 'check the failing test', '2026-12-06T10:05:00Z');
  const history = [
    msg('u1', 'user', 'initial prompt', '2026-12-06T10:00:00Z'),
    msg('a1', 'assistant', 'Earlier reply', '2026-12-06T10:01:00Z'),
  ];
  const arrived = (m) => pendingArrived(history, m);
  assert.equal(arrived(followUp), false);
  assert.equal(pendingArrived(history, followUp, { last: 'a1', ahead: 0 }), false);

  const beforeTimeout = unseenStatus(history, [followUp], arrived, 'idle', sendMs + UNSEEN_AFTER_MS - 1000);
  assert.equal(beforeTimeout.unseen, null);
  assert.equal(beforeTimeout.candidate, followUp);
  assert.equal(beforeTimeout.dueMs, 1000);

  const afterTimeout = unseenStatus(history, [followUp], arrived, 'idle', sendMs + UNSEEN_AFTER_MS);
  assert.equal(afterTimeout.unseen, followUp);
  assert.equal(afterTimeout.dueMs, 0);
});

test('a message that waited in the queue is known however late the phone hears of it', () => {
  // It went out ten minutes ago, the agent has answered since, and the phone comes back only now.
  const began = Date.parse('2026-12-06T10:00:00Z');
  const seen = { last: 'a1', at: began };
  const saved = [msg('u0', 'user', 'continue'), msg('a1'), msg('u1', 'user', 'continue', '2026-12-06T10:00:20Z'), msg('a2')];
  assert.equal(takenFromQueue(saved, 'continue', seen, 0), null);
  // The page was read anew and no longer holds what the chat ended with then.
  assert.equal(takenFromQueue(saved.slice(2), 'continue', seen, 0), null);
  // Not there yet: it is shown, and goes when its copy comes, also one from long ago or with other words.
  const mark = takenFromQueue(saved.slice(0, 2), 'continue', seen, 0);
  assert.deepEqual(mark, { last: 'a1', ahead: 0, since: began });
  const shown = msg('local-1', 'user', 'continue', '2026-12-06T10:12:00Z');
  assert.equal(pendingArrived(saved.slice(0, 2), shown, mark), false, 'the earlier "continue" is another one');
  assert.equal(pendingArrived(saved, shown, mark), true);
  assert.equal(pendingArrived(saved.slice(2), shown, mark), true);
  // One of yours that came in between is not it.
  const between = [...saved.slice(0, 2), msg('u2', 'user', 'stop that')];
  const second = takenFromQueue(between, 'continue', seen, 0);
  assert.equal(pendingArrived(between, shown, second), false);
  assert.equal(pendingArrived([...between, msg('u3', 'user', '<w>continue</w> and more')], shown, second), true);
});

test('a queued message leaves the queue as soon as the agent has it in the chat', () => {
  const at = Date.parse('2026-12-06T10:00:00Z');
  const seen = new Map([['q1', { last: 'a', at }], ['q2', { last: 'a', at }], ['q3', { last: 'gone', at }]]);
  const waiting = [{ id: 'q1', text: 'continue' }, { id: 'q2', text: 'continue' }];
  const before = [msg('u0', 'user', 'continue', '2026-12-06T09:00:00Z'), msg('a')];
  assert.deepEqual(notInChatYet(waiting, before, seen).map((q) => q.id), ['q1', 'q2'], 'the same words from earlier are another message');
  const one = [...before, msg('u1', 'user', 'continue', '2026-12-06T10:00:03Z')];
  assert.deepEqual(notInChatYet(waiting, one, seen).map((q) => q.id), ['q2'], 'one copy answers for one message');
  assert.deepEqual(notInChatYet(waiting, [...one, msg('u2', 'user', 'continue', '2026-12-06T10:00:09Z')], seen), []);
  // The page was read again and no longer holds the message that was newest then: the time tells.
  assert.deepEqual(notInChatYet([{ id: 'q3', text: 'continue' }], before, seen).map((q) => q.id), ['q3']);
  assert.deepEqual(notInChatYet([{ id: 'q3', text: 'continue' }], one, seen), []);
  assert.equal(notInChatYet([{ id: 'new', text: 'continue' }], one, seen).length, 1, 'one never seen waiting stays');
});
