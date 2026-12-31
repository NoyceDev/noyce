import assert from 'node:assert/strict';
import { register } from 'node:module';
import test from 'node:test';

register('./ts-resolve-hook.mjs', import.meta.url);
const { GUEST_HOURS, guestsOf, guestStatus, spokenCode, until } = await import('../app-ui/data/guests.ts');

const now = new Date(2026, 11, 31, 10, 0);
const later = (minutes) => Math.floor(now.getTime() / 1000) + minutes * 60;

test('a code is read out in two groups, and nothing else is changed', () => {
  assert.equal(spokenCode('004219'), '004 219');
  assert.equal(spokenCode('12345'), '12345');
  assert.equal(spokenCode(''), '');
});

test('the end of access names the day only when it is another one', () => {
  assert.doesNotMatch(until(later(60), now), /31|Dec/);
  assert.match(until(later(60 * 24), now), /1/);
  assert.ok(until(later(60 * 24), now).length > until(later(60), now).length);
});

test('every state of a guest has words, one Noyce does not know included', () => {
  const guest = { ends_at: later(60), here: false };
  assert.match(guestStatus({ ...guest, state: 'invited' }), /^Link not used yet\. It works until /);
  assert.equal(guestStatus({ ...guest, state: 'asking', here: true }), 'Asks to come in');
  assert.equal(guestStatus({ ...guest, state: 'asking' }), 'Asked to come in, and is not connected now');
  assert.match(guestStatus({ ...guest, state: 'in', here: true }), /^Here now\. Access until /);
  assert.match(guestStatus({ ...guest, state: 'in' }), /^Not here now\. /);
  assert.equal(guestStatus({ ...guest, state: 'ended' }), 'Access ended');
  assert.equal(guestStatus({ ...guest, state: 'owner' }), 'Not known');
});

test('access is offered for a day by default and never without an end', () => {
  assert.ok(GUEST_HOURS.some((it) => it.hours === 24));
  assert.ok(GUEST_HOURS.every((it) => it.hours > 0 && it.hours <= 24 * 30));
});

test('a chat id cannot change the address that is asked', async () => {
  const asked = [];
  await guestsOf({ get: async (path) => { asked.push(path); } }, 'claude-code:a&b=c/d');
  assert.deepEqual(asked, ['guests?chat=claude-code%3Aa%26b%3Dc%2Fd']);
});
