import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  activeSubagentsForChat,
  activeTasksForChat,
  formatElapsedSeconds,
  liveActivityPillLabel,
} from '../app-ui/ui/live-activity.ts';

test('liveActivityPillLabel summarizes active subagents and background tasks', () => {
  assert.equal(liveActivityPillLabel(0, 0), '');
  assert.equal(liveActivityPillLabel(1, 0), '1 subagent running');
  assert.equal(liveActivityPillLabel(3, 0), '3 subagents running');
  assert.equal(liveActivityPillLabel(0, 1), '1 background task running');
  assert.equal(liveActivityPillLabel(0, 2), '2 background tasks running');
  assert.equal(liveActivityPillLabel(2, 1), '2 subagents · 1 background task running');
});

test('activeSubagentsForChat keeps running, waiting, and recently-started idle subagents', () => {
  const now = Date.parse('2026-12-09T12:00:00Z');
  const recent = '2026-12-09T11:59:30Z';
  const old = '2026-12-09T11:50:00Z';
  const list = activeSubagentsForChat(
    [
      { id: 'a', title: 'A', agent: 'codex', project: 'p', state: 'running', lastAt: old, subagents: [] },
      { id: 'b', title: 'B', agent: 'codex', project: 'p', state: 'waiting', lastAt: old, subagents: [] },
      { id: 'c', title: 'C', agent: 'codex', project: 'p', state: 'idle', lastAt: recent, subagents: [] },
      { id: 'd', title: 'D', agent: 'codex', project: 'p', state: 'idle', lastAt: old, subagents: [] },
    ],
    now,
  );
  assert.deepEqual(list.map((s) => s.id), ['a', 'b', 'c']);
});

test('activeTasksForChat filters out finished/unknown-noise tasks', () => {
  const tasks = activeTasksForChat([
    { id: 't1', label: 'npm test', state: 'running', elapsed_seconds: 12 },
    { id: 't2', label: 'cargo build', state: 'completed', elapsed_seconds: 40 },
    { id: 't3', label: 'dev server', state: 'working', elapsed_seconds: null },
    { id: 't4', label: 'old', state: 'stopped', elapsed_seconds: 5 },
    { id: 't5', label: 'npm run build', state: 'unknown', elapsed_seconds: null },
  ]);
  assert.deepEqual(tasks.map((t) => t.id), ['t1', 't3']);
});

test('formatElapsedSeconds formats seconds compactly and omits null/negative', () => {
  assert.equal(formatElapsedSeconds(null), '');
  assert.equal(formatElapsedSeconds(-1), '');
  assert.equal(formatElapsedSeconds(9), '9s');
  assert.equal(formatElapsedSeconds(75), '1m 15s');
  assert.equal(formatElapsedSeconds(3665), '1h 1m');
});
