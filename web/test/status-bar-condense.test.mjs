import test from 'node:test';
import assert from 'node:assert/strict';
import { condenseUsage, FOOTER_MAX_CHIPS } from '../app-ui/ui/status-usage.ts';

const row = (provider, left) => ({ provider, headline: { leftPct: left }, windows: [] });

test('the footer keeps up to four accounts as they are', () => {
  const usage = [row('claude-code', 10), row('codex', 50), row('claude-code', 80), row('antigravity', 30)];
  assert.equal(FOOTER_MAX_CHIPS, 4);
  assert.deepEqual(condenseUsage(usage), { shown: usage, more: 0 });
});

test('past four accounts the footer shows the one closest to its limit per agent, plus the rest as +N', () => {
  const usage = [
    row('claude-code', 60), row('claude-code', 5), row('codex', 40), row('codex', 70),
    row('antigravity', null), row('claude-code', 90), row('codex', 20), row('antigravity', 30),
  ];
  const { shown, more } = condenseUsage(usage);
  assert.deepEqual(new Set(shown.map((p) => `${p.provider}:${p.headline.leftPct}`)), new Set(['claude-code:5', 'codex:20', 'antigravity:30']));
  assert.equal(more, 5);
});
