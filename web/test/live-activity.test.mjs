import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  beganAt,
  untilNextSecond,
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

test('a late answer never makes the time jump: the earliest start is the true one', () => {
  const now = 1_000_000;
  let start = beganAt(null, null, 60, now);
  assert.equal(start, now - 60_000);
  // Five seconds later the answer says 65, and arrives four seconds late.
  start = beganAt(start, 60, 65, now + 9_000);
  assert.equal(start, now - 60_000);
  // The first answer was the late one: the next one corrects it, forwards only.
  start = beganAt(now - 50_000, 50, 65, now + 5_000);
  assert.equal(start, now - 60_000);
  // Less time than before is another run under the same name.
  assert.equal(beganAt(now - 60_000, 60, 2, now + 5_000), now + 3_000);
});

test('the time is drawn again right when its second changes', () => {
  assert.equal(untilNextSecond(0, 61_250), 750);
  assert.equal(untilNextSecond(0, 61_999), 1);
  assert.equal(untilNextSecond(0, 62_000), 1000);
  // A start in the future (another clock) still counts on.
  assert.ok(untilNextSecond(5_000, 1_250) > 0);
});
