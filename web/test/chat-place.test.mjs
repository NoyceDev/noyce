import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { backAt, byPlace, isSnoozed, localInput, placeChat, placeUndo, snoozeChoices } = await import('../app-ui/ui/chat-place.ts');
const { chatFromRow } = await import('../app-ui/data/local.ts');

const labels = (now) => snoozeChoices(now).map((it) => `${it.label}: ${backAt(it.at.toISOString(), now)}`);

test('snooze offers later today, tomorrow morning and Monday, on this device\'s clock', () => {
  // 25 December 2026 is a Friday.
  assert.deepEqual(labels(new Date(2026, 11, 25, 14, 40)), ['Later today: Today 17:00', 'Tomorrow: Tomorrow 09:00', 'Next week: Mon 28 Dec 09:00']);
  // Late in the evening nothing is left of today.
  assert.deepEqual(labels(new Date(2026, 11, 25, 22, 0)), ['Tomorrow: Tomorrow 09:00', 'Next week: Mon 28 Dec 09:00']);
  // On a Sunday Monday is tomorrow already, and on a Monday next week is the one after.
  assert.deepEqual(labels(new Date(2026, 11, 27, 22, 0)), ['Tomorrow: Tomorrow 09:00']);
  assert.equal(labels(new Date(2026, 11, 28, 8, 0))[2], 'Next week: Mon 4 Jan 09:00');
  assert.ok(snoozeChoices().every((it) => it.at > new Date()));
});

test('pinned chats come first, each part newest first', () => {
  const chats = [{ id: 'new', lastAt: '2026-12-25T10:00:00Z' }, { id: 'old pin', pinned: true, lastAt: '2026-01-01T10:00:00Z' }, { id: 'pin', pinned: true, lastAt: '2026-12-01T10:00:00Z' }, { id: 'none', lastAt: '' }];
  assert.deepEqual([...chats].sort(byPlace).map((c) => c.id), ['pin', 'old pin', 'new', 'none']);
});

test('a snooze that is over does not hide a chat', () => {
  const now = Date.parse('2026-12-25T10:00:00Z');
  assert.equal(isSnoozed({}, now), false);
  assert.equal(isSnoozed({ snoozedUntil: '2026-12-25T10:00:01Z' }, now), true);
  assert.equal(isSnoozed({ snoozedUntil: '2026-12-25T10:00:00Z' }, now), false);
});

test('what takes a chat off its place says how to take it back; what puts it there does not', () => {
  assert.deepEqual(placeUndo('archive'), { text: 'Chat archived.', undo: 'restore' });
  assert.deepEqual(placeUndo('unpin'), { text: 'Chat unpinned.', undo: 'pin' });
  assert.equal(placeUndo('snooze', '2027-06-01T09:00:00Z').undo, 'unsnooze');
  for (const action of ['pin', 'unsnooze', 'restore', 'rename', 'delete']) assert.equal(placeUndo(action), null);
});

test('the computer gets the moment itself, not the words', async () => {
  const sent = [];
  const source = { command: async (request) => { sent.push(request); return {}; } };
  const at = new Date(2026, 11, 26, 9);
  await placeChat(source, 'c1', 'snooze', at);
  await placeChat(source, 'c1', 'pin');
  assert.deepEqual(sent, [
    { type: 'chat_presentation', session_id: 'c1', action: 'snooze', until: at.toISOString() },
    { type: 'chat_presentation', session_id: 'c1', action: 'pin' },
  ]);
  assert.equal(new Date(localInput(at)).getTime(), at.getTime());
});

test('a row says where the chat stands, and an older computer says nothing', () => {
  const chat = chatFromRow({ id: 'a', pinned: true, snoozed_until: '2026-12-26T09:00:00Z' });
  assert.equal(chat.pinned, true);
  assert.equal(chat.snoozedUntil, '2026-12-26T09:00:00Z');
  const old = chatFromRow({ id: 'a', snoozed_until: null });
  assert.equal('pinned' in old || 'snoozedUntil' in old, false);
});
