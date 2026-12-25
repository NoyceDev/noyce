import assert from 'node:assert/strict';
import { register } from 'node:module';
import test from 'node:test';

register('./ts-resolve-hook.mjs', import.meta.url);
const { copiesText, copyText, findCopy, goBackText, stillInCopies } = await import(new URL('../app-ui/ui/chat-copies.ts', import.meta.url));

const copy = (over) => ({ name: 'before_2.6.0_30_x.db', kind: 'before', version: '2.6.0', made_at: '2026-12-25T14:03:00Z', bytes: 812_000_000, readable: true, ...over });
const status = (over) => ({ copies: [], bytes: 0, offer: null, back: null, waiting: null, problem: null, ...over });

test('settings say how much room the copies take and when they go', () => {
  assert.match(copiesText(status()), /There is none yet\.$/);
  assert.match(copiesText(status({ copies: [copy()], bytes: 812_000_000 })), /One copy takes 812 MB\. The newest two stay for 30 days\. What you delete, such as a chat, stays in the copies that already hold it, until they go\.$/);
  assert.match(copiesText(status({ copies: [copy(), copy()], bytes: 1_624_000_000 })), /2 copies take 1\.6 GB\./);
});

test('each copy says where it comes from and whether this version can open it', () => {
  assert.equal(copyText(copy()), 'From before the update to Noyce 2.6.0. 812 MB.');
  assert.match(copyText(copy({ kind: 'aside' })), /What you had when you went back to an older copy\. It stays until you delete it\./);
  assert.match(copyText(copy({ readable: false })), /Only a newer version of Noyce can open it\./);
});

test('going back says that nothing is lost and who starts Noyce again', () => {
  for (const inApp of [true, false]) assert.match(goBackText(inApp), /What you have now is kept as a copy beside it\./);
  assert.match(goBackText(true), /Noyce restarts/);
  assert.match(goBackText(false), /Start it again to finish\./);
});

test('a copy is found by its name only', () => {
  const both = status({ copies: [copy(), copy({ name: 'b' })] });
  assert.equal(findCopy(both, 'b').name, 'b');
  assert.equal(findCopy(both, null), undefined);
  assert.equal(findCopy(null, 'b'), undefined);
});

test('a deletion says what stays in copies, and nothing when nothing does', () => {
  assert.equal(stillInCopies(0, 'it', true), '');
  assert.equal(stillInCopies(1, 'it', true), ' Messages from it are still in one copy of your chats, which you can delete in Settings > About.');
  assert.equal(stillInCopies(2, 'them', false), ' Messages from them are still in 2 copies of your chats, which you can delete in Settings > About on your computer.');
  assert.match(goBackText(true), /chats you deleted since then come back/);
});
