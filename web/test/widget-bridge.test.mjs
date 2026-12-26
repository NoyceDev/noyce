import test from 'node:test';
import assert from 'node:assert/strict';
import { clearWidgets, widgetSnapshot, publishWidgetSnapshot } from '../lib/widget-bridge.ts';

const quota = [
  { provider: 'codex', used_pct: 20, resets_at: '2026-11-29T00:00:00Z', basis: 'exact', observed_at: 'x' },
  { provider: 'codex', used_pct: 61, resets_at: '2026-12-01T00:00:00Z', basis: 'exact', observed_at: 'x' },
  { provider: 'claude-code', used_pct: 44, resets_at: null, basis: 'api', observed_at: 'x' },
];
const sessions = [
  { agent: 'claude-code', project_name: 'billing', home_group: 'needs_you', title: 'secret prompt' },
  { agent: 'codex', project_name: 'docs', home_group: 'running', title: 'other' },
];
const heatmap = { days: Array.from({ length: 200 }, (_, i) => ({ date: `d${i}`, level: i % 5, total_tokens: 9, cost_usd: 1 })), stats: { total_tokens: 1234, current_streak: 6, active_days: 9 } };

test('keeps the tightest window per provider and only needs-you sessions', () => {
  const snap = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions);
  assert.deepEqual(snap.limits.map((l) => [l.provider, l.used_pct]), [['codex', 61], ['claude-code', 44]]);
  assert.deepEqual(snap.waiting, [{ agent: 'claude-code', project: 'billing' }]);
  assert.equal(snap.heatmap.days.length, 200);
  assert.deepEqual(snap.heatmap.stats, { total_tokens: 1234, current_streak: 6 });
});

test('carries today totals with their basis', () => {
  const snap = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, { total_tokens: 5000, total_cost_usd: 1.25, cost_basis: 'estimated' });
  assert.deepEqual(snap.today, { tokens: 5000, cost_usd: 1.25, basis: 'estimated' });
  const unpriced = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, { total_tokens: 5000, total_cost_usd: 0, cost_basis: 'unknown', priced_turns: 0, unpriced_turns: 3 });
  assert.deepEqual(unpriced.today, { tokens: 5000, cost_usd: null, basis: 'unknown' }, 'no known price is never a zero cost');
  const partly = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, { total_tokens: 5000, total_cost_usd: 1.25, cost_basis: 'unknown', priced_turns: 2, unpriced_turns: 3 });
  assert.deepEqual(partly.today, { tokens: 5000, cost_usd: 1.25, basis: 'unknown' });
});

test('passes the run-out forecast only when fresh', () => {
  const q = [
    { provider: 'codex', used_pct: 80, resets_at: null, basis: 'api', pace: { runs_out_at: '2026-11-28T16:10:00Z', stale: false } },
    { provider: 'claude-code', used_pct: 80, resets_at: null, basis: 'api', pace: { runs_out_at: '2026-11-28T16:10:00Z', stale: true } },
  ];
  const snap = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, q, []);
  assert.deepEqual(snap.limits.map((l) => l.runs_out_at), ['2026-11-28T16:10:00Z', null]);
});

test('never carries titles, costs or other content', () => {
  const json = JSON.stringify(widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions));
  assert.ok(!json.includes('secret prompt'));
  assert.ok(!json.includes('cost_usd'));
  assert.ok(!json.includes('observed_at'));
});

test('is a no-op outside the Android app', () => {
  assert.doesNotThrow(() => publishWidgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions));
});

test('marks expired quota as expired with null percentage and filters disabled agents', () => {
  const q = [
    { provider: 'claude-code', used_pct: 71, resets_at: '2026-12-01T00:00:00Z', basis: 'api', state: 'expired' },
    { provider: 'codex', remaining_pct: 35, resets_at: '2026-12-01T00:00:00Z', basis: 'exact', state: 'ok' },
    { provider: 'antigravity', used_pct: 10, resets_at: null, basis: 'api' },
  ];
  const snap = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, q, sessions, undefined, {
    host_name: 'Oracle VM',
    profile_name: 'Work',
    enabled_agents: ['claude-code', 'codex'],
  });
  assert.equal(snap.profile_name, 'Work');
  assert.deepEqual(snap.limits.map((l) => l.provider), ['claude-code', 'codex']);
  assert.deepEqual(snap.limits[0], {
    provider: 'claude-code',
    used_pct: null,
    expired: true,
    state: 'expired',
    resets_at: null,
    basis: 'api',
    runs_out_at: null,
  });
  assert.equal(snap.limits[1].used_pct, 65);
  assert.equal(snap.limits[1].expired, false);
});

test('suppresses waiting items when non-headless Remote is OFF and retains VM waiting items with badges', () => {
  const laptopOff = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, undefined, {
    host_name: 'Home PC',
    profile_name: 'Personal',
    remote_enabled: false,
    headless: false,
    waiting: [{ agent: 'claude-code', project: 'billing', host_name: 'Home PC', profile_name: 'Personal' }],
  });
  assert.deepEqual(laptopOff.waiting, []);
  assert.equal(laptopOff.remote_enabled, false);

  const vmWaiting = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, undefined, {
    host_name: 'Oracle VM',
    profile_name: 'Work',
    remote_enabled: true,
    headless: true,
    waiting: [{ agent: 'claude-code', project: 'infra', host_name: 'Oracle VM', profile_name: 'Work', remaining_secs: 90 }],
  });
  assert.deepEqual(vmWaiting.waiting, [
    { agent: 'claude-code', project: 'infra', host_name: 'Oracle VM', profile_name: 'Work', remaining_secs: 90 },
  ]);
});

test('a limit without a reading is left out, never shown as full', () => {
  const snap = widgetSnapshot('2026-11-28T10:00:00Z', heatmap, [{ provider: 'codex', used_pct: null, remaining_pct: null, resets_at: null, basis: 'unknown' }], []);
  assert.deepEqual(snap.limits, []);
});

test('an older copy never replaces a newer one, and signing out empties the widgets', () => {
  const kept = new Map(), sent = [];
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) };
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: { setSnapshot: async ({ json }) => { sent.push(JSON.parse(json)); } } } };
  try {
    const jake = { mood: 'working', outfit: 'builder', working: 1, waiting: 0, next_reminder: null };
    publishWidgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, undefined, { jake });
    publishWidgetSnapshot('2026-11-28T09:00:00Z', heatmap, quota, sessions);
    assert.equal(sent.length, 1);
    assert.deepEqual(sent[0].jake, jake);
    clearWidgets();
    assert.equal(sent[1], null);
    publishWidgetSnapshot('2026-11-28T09:00:00Z', heatmap, quota, sessions);
    assert.equal(sent.length, 3);
  } finally { delete globalThis.localStorage; delete globalThis.Capacitor; }
});

test('says whose usage it is when it is that of several computers', () => {
  const snap = (usage_of) => widgetSnapshot('2026-11-28T10:00:00Z', heatmap, quota, sessions, undefined, { host_name: 'Laptop', usage_of });
  assert.equal(snap('All computers').usage_of, 'All computers');
  assert.equal(snap('All computers').host_name, 'Laptop', 'what waits is on this computer alone');
  assert.equal(snap(null).usage_of, null);
});
