import assert from 'node:assert/strict';
import test from 'node:test';

const { stamp } = await import(new URL('../app-ui/ui/format.ts', import.meta.url));

test('message times: minutes for an hour, then clock time, yesterday, weekday, date, year', () => {
  const now = new Date(2026, 10, 29, 15, 0);
  const at = (d) => d.toISOString();
  const time = (d) => d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  assert.equal(stamp(at(new Date(2026, 10, 29, 14, 59, 30)), now), 'now');
  assert.equal(stamp(at(new Date(2026, 10, 29, 14, 48)), now), '12m');
  const earlier = new Date(2026, 10, 29, 9, 5);
  assert.equal(stamp(at(earlier), now), time(earlier));
  const yesterday = new Date(2026, 10, 28, 22, 10);
  assert.equal(stamp(at(yesterday), now), `Yesterday ${time(yesterday)}`);
  const week = new Date(2026, 10, 25, 8, 0);
  assert.ok(stamp(at(week), now).endsWith(time(week)) && stamp(at(week), now).length > time(week).length);
  assert.match(stamp(at(new Date(2026, 9, 3, 8, 0)), now), /Oct/);
  assert.match(stamp(at(new Date(2025, 9, 3, 8, 0)), now), /2025/);
  assert.equal(stamp('not a date', now), '');
});
