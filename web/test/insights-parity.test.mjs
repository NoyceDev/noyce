import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as source from '../app-ui/data/source.ts';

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
    { name: 'daemon', chats: 5, tokens: 500, costUsd: 4 },
    { name: 'web', chats: 1, tokens: 50, costUsd: 0.5 },
    { name: 'noprice', chats: 1, tokens: 5, costUsd: 0 },
  ]);
});

test('project totals keep only the twelve costliest projects', () => {
  const many = Array.from({ length: 20 }, (_, i) => ({ name: `p${i}`, sessions: 1, total_tokens: i, cost_usd: i }));
  const out = source.projectTotals(many);
  assert.equal(out.length, 12);
  assert.equal(out[0].name, 'p19');
});

test('desktop and Remote data sources both build projects through projectTotals', async () => {
  const { readFile } = await import('node:fs/promises');
  for (const file of ['local.ts', 'account.ts']) {
    const text = await readFile(new URL(`../app-ui/data/${file}`, import.meta.url), 'utf8');
    assert.match(text, /projectTotals\(/, file);
  }
});
