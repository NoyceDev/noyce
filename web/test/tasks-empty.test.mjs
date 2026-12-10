import test from 'node:test';
import assert from 'node:assert/strict';
import { tasksEmptyReason } from '../app-ui/shell/tasks-empty.ts';

test('empty Tasks list names its cause', () => {
  assert.match(tasksEmptyReason('github', 'abc', 'open').title, /search/);
  assert.match(tasksEmptyReason('github', '', 'open').title, /No open GitHub issues/);
  assert.match(tasksEmptyReason('linear', '', 'closed').title, /closed Linear/);
  assert.match(tasksEmptyReason('github', '', 'all').reason, /no issues/);
});
