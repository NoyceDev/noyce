import assert from 'node:assert/strict';
import test from 'node:test';
import { RemoteTiming } from '../app-ui/data/remote-timing.ts';

test('tracks lifecycle milestones relative to boot and computes p50/p95 per request type', () => {
  let clock = 1000;
  const timing = new RemoteTiming(() => clock, 5);

  clock = 1042;
  timing.markFirstPaint();
  clock = 1120;
  timing.markSocketOpen();
  clock = 1280;
  timing.markReady();
  clock = 1310;
  timing.markFirstData();
  // Subsequent calls do not overwrite initial cold-open milestones
  clock = 5000;
  timing.markFirstPaint();
  timing.markFirstData();

  for (const ms of [10, 20, 30, 40, 100, 200]) timing.recordRequest('sessions', ms);
  // Ring buffer capacity 5 keeps [20, 30, 40, 100, 200]
  timing.recordRequest('terminal_input', 55);

  const summary = timing.summary();
  assert.equal(summary.firstPaintMs, 42);
  assert.equal(summary.socketOpenMs, 120);
  assert.equal(summary.readyMs, 280);
  assert.equal(summary.firstDataMs, 310);
  assert.equal(summary.byType.length, 2);
  const sessions = summary.byType.find((r) => r.type === 'sessions');
  assert.deepEqual(sessions, { type: 'sessions', count: 5, p50Ms: 40, p95Ms: 200 });
  const term = summary.byType.find((r) => r.type === 'terminal_input');
  assert.deepEqual(term, { type: 'terminal_input', count: 1, p50Ms: 55, p95Ms: 55 });
});
