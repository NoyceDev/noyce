import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { heatSlice } = await import(new URL('../app-ui/ui/heat.ts', import.meta.url));

const days = Array.from({ length: 400 }, (_, i) => ({ date: new Date(Date.UTC(2026, 0, 1) + i * 86400000).toISOString().slice(0, 10) }));

test('the activity graph shows whole weeks, six months by default and a year on request', () => {
  const half = heatSlice(days, '6m');
  const year = heatSlice(days, '1y');
  assert.equal(new Date(`${half[0].date}T00:00:00Z`).getUTCDay(), 0);
  assert.equal(new Date(`${year[0].date}T00:00:00Z`).getUTCDay(), 0);
  assert.ok(half.length >= 182 && half.length <= 188, String(half.length));
  assert.ok(year.length >= 364 && year.length <= 370, String(year.length));
  assert.equal(half.at(-1).date, days.at(-1).date);
  assert.deepEqual(heatSlice([], '6m'), []);
});
