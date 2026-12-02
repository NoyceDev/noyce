import test from 'node:test';
import assert from 'node:assert/strict';
import {
  actionsFor, agentOptionLabel, elapsedLabel, isActive, limitLabel, parseBounded, stateBadge, stepBadge, summaryLabel,
} from '../app-ui/ui/workers.ts';

const step = (name, state) => ({ name, state, detail: '' });
const worker = (over = {}) => ({
  id: 'w1', lead_id: 'lead', agent: 'codex', agent_name: 'Codex', provider: 'codex', task: 'Do it', session_id: 's1',
  state: 'running', started_at: '2026-12-03T10:00:00Z', finished_at: null, last_output_at: '2026-12-03T10:00:00Z',
  last_line: '', steps: [step('checks', 'pending'), step('pr', 'pending'), step('merge', 'pending')],
  worktree_path: 'C:/wt/w1', branch: 'worker/do-it', base_branch: 'main', ...over,
});

test('elapsed time counts to now for a live worker and stops at the finish time', () => {
  const live = worker();
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T10:00:45Z')), '45s');
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T10:03:12Z')), '3m 12s');
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T11:05:00Z')), '1h 5m');
  const done = worker({ state: 'finished', finished_at: '2026-12-03T10:02:00Z' });
  assert.equal(elapsedLabel(done, Date.parse('2026-12-03T12:00:00Z')), '2m 0s');
  assert.equal(elapsedLabel(worker({ started_at: 'nope' }), 0), '-');
});

test('state and step badges are plain text with a tone', () => {
  assert.deepEqual(stateBadge('stalled'), { label: 'Stalled', tone: 'warn' });
  assert.deepEqual(stateBadge('failed'), { label: 'Failed', tone: 'danger' });
  assert.deepEqual(stepBadge('passed'), { label: 'Done', tone: 'ok' });
  assert.deepEqual(stepBadge('pending'), { label: 'Waiting', tone: 'neutral' });
  assert.equal(isActive('starting'), true);
  assert.equal(isActive('finished'), false);
});

test('limit labels say when there is no reading and when a stop applies', () => {
  assert.equal(limitLabel(null), 'No limit reading');
  assert.equal(limitLabel(72.4, 85), '72% used, stops at 85%');
  assert.equal(agentOptionLabel({ id: 'codex', name: 'Codex', installed: true, provider: 'codex', used_pct: 90, stop_pct: 85, blocked: true }), 'Codex (90% used, over its 85% stop)');
  assert.equal(agentOptionLabel({ id: 'x', name: 'Tool', installed: false, provider: 'x', used_pct: null, stop_pct: 90, blocked: false }), 'Tool (not installed)');
  assert.equal(agentOptionLabel({ id: 'x', name: 'Tool', installed: true, provider: 'x', used_pct: null, stop_pct: 90, blocked: false }), 'Tool');
});

test('a live worker offers Stop, a failed one Retry, and never both', () => {
  assert.deepEqual(actionsFor(worker()).map((a) => a.label), ['Open chat', 'Stop']);
  assert.deepEqual(actionsFor(worker({ state: 'stalled' })).map((a) => a.label), ['Open chat', 'Stop', 'Retry']);
  assert.deepEqual(actionsFor(worker({ state: 'failed' })).map((a) => a.label), ['Open chat', 'Retry']);
  assert.deepEqual(actionsFor(worker({ state: 'failed', retried_as: 'w2' })).map((a) => a.label), ['Open chat']);
});

test('the pipeline offers each step only when the one before it is done', () => {
  const finished = (checks, pr, merge) => worker({ state: 'finished', steps: [step('checks', checks), step('pr', pr), step('merge', merge)] });
  assert.deepEqual(actionsFor(finished('pending', 'pending', 'pending')).map((a) => a.label), ['Open chat']);
  assert.deepEqual(actionsFor(finished('failed', 'pending', 'pending')).map((a) => a.label), ['Open chat', 'Run checks']);
  assert.deepEqual(actionsFor(finished('passed', 'pending', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Open PR']);
  assert.deepEqual(actionsFor(finished('skipped', 'failed', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Open PR']);
  assert.deepEqual(actionsFor(finished('passed', 'passed', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Merge']);
  assert.deepEqual(actionsFor(finished('passed', 'passed', 'passed')).map((a) => a.label), ['Open chat']);
});

test('summary names running and attention counts', () => {
  assert.equal(summaryLabel([]), 'None');
  assert.equal(summaryLabel([worker(), worker({ state: 'stalled' })]), '2 running, 1 need attention');
  assert.equal(summaryLabel([worker({ state: 'finished' })]), '1 worker');
});

test('bounded numbers reject blanks, text and out-of-range values', () => {
  assert.equal(parseBounded('85', 1, 100), 85);
  assert.equal(parseBounded('', 1, 100), null);
  assert.equal(parseBounded('abc', 1, 100), null);
  assert.equal(parseBounded('400', 1, 100), null);
});
