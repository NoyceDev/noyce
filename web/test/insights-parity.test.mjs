import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as source from '../app-ui/data/source.ts';
import * as format from '../app-ui/ui/format.ts';

// The same report rows must give the same Insights projects on the desktop and in Remote.
const rows = [
  { name: 'daemon', sessions: 2, total_tokens: 100, cost_usd: 1.5 },
  { name: 'web', sessions: 1, total_tokens: 50, cost_usd: 0.5 },
  { name: 'daemon', sessions: 3, total_tokens: 400, cost_usd: 2.5 },
  { name: 'scratch-1', sessions: 9, total_tokens: 9, cost_usd: 9 },
  { name: 'noprice', sessions: 1, total_tokens: 5, cost_usd: null },
];

test('project totals add same-name folders and hide scratch folders', () => {
  assert.deepEqual(source.projectTotals(rows), [
    { name: 'daemon', chats: 5, tokens: 500, costUsd: 4, basis: 'estimated' },
    { name: 'web', chats: 1, tokens: 50, costUsd: 0.5, basis: 'estimated' },
    // An older desktop sends no priced or unpriced counts, so its zero is not known.
    { name: 'noprice', chats: 1, tokens: 5, costUsd: null, basis: 'unknown' },
  ]);
});

test('a cost with no known price is never a zero, and a partly priced one says so', () => {
  assert.deepEqual(source.reportCost(0, 0, 3), { costUsd: null, basis: 'unknown', unpriced: 3 });
  assert.deepEqual(source.reportCost(1.2, 2, 1), { costUsd: 1.2, basis: 'unknown', unpriced: 1 });
  assert.deepEqual(source.reportCost(1.2, 3, 0), { costUsd: 1.2, basis: 'estimated' });
  // No usage at all is a real zero.
  assert.deepEqual(source.reportCost(0, 0, 0), { costUsd: 0, basis: 'estimated' });
  // Exact only when the daemon says every call was priced exactly.
  assert.deepEqual(source.reportCost(1.2, 3, 0, 'exact'), { costUsd: 1.2, basis: 'exact' });
  assert.deepEqual(source.reportCost(1.2, 3, 0, 'estimated'), { costUsd: 1.2, basis: 'estimated' });
  assert.deepEqual(source.reportCost(1.2, 2, 1, 'exact'), { costUsd: 1.2, basis: 'unknown', unpriced: 1 });
  // An older desktop sends no counts: a cost it reports is an estimate, a zero is not known.
  assert.deepEqual(source.reportCost(1.2), { costUsd: 1.2, basis: 'estimated' });
  assert.deepEqual(source.reportCost(0), { costUsd: null, basis: 'unknown' });
  assert.deepEqual(source.reportCost(undefined), { costUsd: null, basis: 'unknown' });
  assert.deepEqual(source.projectTotals([
    { name: 'a', sessions: 1, total_tokens: 1, cost_usd: 0, priced_turns: 0, unpriced_turns: 2 },
    { name: 'b', sessions: 1, total_tokens: 1, cost_usd: 0.5, priced_turns: 1, unpriced_turns: 0 },
    { name: 'b', sessions: 1, total_tokens: 1, cost_usd: 0, priced_turns: 0, unpriced_turns: 1 },
  ]), [
    { name: 'b', chats: 2, tokens: 2, costUsd: 0.5, basis: 'unknown', unpriced: 1 },
    { name: 'a', chats: 1, tokens: 1, costUsd: null, basis: 'unknown', unpriced: 2 },
  ]);
  assert.equal(format.costTotal({ costUsd: null, basis: 'unknown', unpriced: 2 }), 'Cost not known');
  assert.equal(format.costTotal({ costUsd: 1.2, basis: 'unknown', unpriced: 1 }), '~$1.20*');
  assert.equal(format.unpricedNote({ costUsd: 1.2, basis: 'unknown', unpriced: 1 }), '1 turn unpriced');
  assert.equal(format.unpricedNote({ costUsd: 1.2, basis: 'estimated' }), undefined);
  assert.equal(format.costTotal({ costUsd: 1.2, basis: 'estimated' }), '~$1.20');
});

test('project totals keep only the twelve costliest projects', () => {
  const many = Array.from({ length: 20 }, (_, i) => ({ name: `p${i}`, sessions: 1, total_tokens: i, cost_usd: i }));
  const out = source.projectTotals(many);
  assert.equal(out.length, 12);
  assert.equal(out[0].name, 'p19');
});

test('desktop and Remote data sources both read Insights through insightsFrom', async () => {
  const { readFile } = await import('node:fs/promises');
  for (const file of ['local.ts', 'account.ts']) {
    const text = await readFile(new URL(`../app-ui/data/${file}`, import.meta.url), 'utf8');
    assert.match(text, /insightsFrom\(/, file);
  }
  const read = source.insightsFrom({
    timeline: { total_tokens: 600, total_cost_usd: 4, priced_turns: 2, unpriced_turns: 0, providers: [{ provider: 'Codex', total_cost_usd: 4, priced_turns: 2, unpriced_turns: 0 }] },
    roi_by_provider: [{ provider: 'Codex', plan_usd: 2, monthly_plan_usd: 20, multiplier: 2 }],
    projects: rows,
  });
  assert.equal(read.tokens, 600);
  assert.deepEqual(read.agents, [{ name: 'Codex', costUsd: 4, basis: 'estimated', planUsd: 20, multiplier: 2 }]);
  assert.deepEqual(read.projects, source.projectTotals(rows));
});
