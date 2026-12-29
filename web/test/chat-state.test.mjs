import assert from 'node:assert/strict';
import { test } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { handoffMessageId, handoffWords, testWords } = await import(new URL('../app-ui/ui/chat-state.ts', import.meta.url));
const { dedupeKey } = await import(new URL('../app-ui/data/request-lane.ts', import.meta.url));

test('a handoff is told in words, without what was not carried', () => {
  const handoff = { from: 'Claude Code', to: 'Codex', at: '', tasks: 1, requests: 2, files: 5, approx_tokens: 1, brief: '' };
  assert.equal(handoffWords(handoff), 'Continued from Claude Code: 1 task, 2 requests and 5 changed files carried over.');
  assert.equal(handoffWords({ ...handoff, tasks: 0, requests: 0 }), 'Continued from Claude Code: 5 changed files carried over.');
  assert.equal(handoffWords({ ...handoff, from: null, tasks: 0, requests: 0, files: 0 }), 'Handed to Codex.');
});

test('an old handoff stays with its prompt when a newer model resumes the chat', () => {
  const handoff = { at: '2026-12-30T12:00:00Z' };
  const original = { id: 'hydrogen-start', role: 'user', at: '2026-12-30T11:59:58Z' };
  const later = { id: 'neon-review', role: 'user', at: '2026-12-30T12:10:00Z' };
  const optimistic = { ...original, id: 'local-prompt' };
  assert.equal(handoffMessageId(handoff, [original, later]), original.id);
  assert.equal(handoffMessageId(handoff, [later]), null);
  assert.equal(handoffMessageId(handoff, [optimistic, later]), null);
  assert.equal(handoffMessageId(handoff, [original, { ...original, id: 'another-prompt' }]), null);
});

test('test counts are said to be approximate and a missing result is not a zero', () => {
  const run = { command: 'npm test', state: 'failing', passed: 4, failed: 1, failing: [], changed_since: [] };
  assert.equal(testWords(run), 'about 1 failed, 4 passed');
  assert.equal(testWords({ ...run, state: 'unknown', passed: null, failed: null, changed_since: ['a.ts'] }), 'result not reported; 1 file changed since');
});

test('reads of a chat\'s state with their own id never share an answer', () => {
  const read = { type: 'chat_state', session_id: 'a' };
  assert.notEqual(dedupeKey(read, 'chat_state'), null);
  assert.equal(dedupeKey({ ...read, request_id: 'state-1' }, 'chat_state'), null);
});
