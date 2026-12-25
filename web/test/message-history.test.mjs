import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);
const { dataUrlFile, fromMessages, isLargePaste, LARGE_PASTE_BYTES, merge, pasteFile, pastedText, sentAs } = await import('../app-ui/shell/message-history.ts');
const { drafts, inWindow } = await import('../app-ui/ui/drafts.ts');

const store = new Map();
globalThis.localStorage = {
  getItem: (key) => store.get(key) ?? null,
  setItem: (key, value) => { store.set(key, String(value)); },
  removeItem: (key) => { store.delete(key); },
  key: (i) => [...store.keys()][i] ?? null,
  get length() { return store.size; },
};

const user = (id, text, at, more = {}) => ({ id, role: 'user', text, tool: null, at: new Date(at).toISOString(), ...more });

test('a paste is large from 32 KB, counted in bytes', () => {
  assert.equal(isLargePaste('a'.repeat(LARGE_PASTE_BYTES - 1)), false);
  assert.equal(isLargePaste('a'.repeat(LARGE_PASTE_BYTES)), true);
  // Two bytes each.
  assert.equal(isLargePaste('é'.repeat(LARGE_PASTE_BYTES / 2)), true);
  assert.equal(isLargePaste('é'.repeat(LARGE_PASTE_BYTES / 2 - 1)), false);
});

test('a large paste is a text file with its own name, its words kept as they were', async () => {
  const first = pasteFile('one\r\ntwo', []);
  const second = pasteFile('three', [first]);
  assert.deepEqual([first.name, second.name, first.type], ['Pasted text.txt', 'Pasted text (2).txt', 'text/plain']);
  assert.equal(pastedText.get(first), 'one\r\ntwo');
  assert.equal(await first.text(), 'one\r\ntwo');
});

test('a sent message goes back as its words, pictures and large pastes; other files stay as their paths', () => {
  assert.deepEqual(sentAs('Look\n\nAttached files:\n- /a/attachments/c/0123456789ab-shot.png\n- /a/attachments/c/0123456789ab-Pasted_text__2_.txt\n- /a/attachments/c/0123456789ab-plan.pdf'), {
    text: 'Look\n\nAttached files:\n- /a/attachments/c/0123456789ab-plan.pdf',
    paths: ['/a/attachments/c/0123456789ab-shot.png', '/a/attachments/c/0123456789ab-Pasted_text__2_.txt'],
  });
  // The words Noyce adds to a message of files alone are not the person's.
  assert.deepEqual(sentAs('Take a look at the attached files.\n\nAttached files:\n- /a/shot.png'), { text: '', paths: ['/a/shot.png'] });
  assert.equal(sentAs('<pasted_content>\ntyped by Noyce\n</pasted_content>').text, 'typed by Noyce');
});

test('a chat gives the person\'s own messages, newest first', () => {
  const list = fromMessages([
    user('1', 'first', 1000),
    { ...user('2', 'reply', 2000), role: 'assistant' },
    user('3', 'from the main chat', 3000, { fromLead: true }),
    { ...user('4', 'Ran /model', 4000), role: 'system' },
    user('5', 'see\n[Image]\n[Image: source: /tmp/a.png]', 5000),
  ], 'chat-1');
  assert.deepEqual(list.map((it) => [it.text, it.images?.count ?? 0, it.images?.event ?? '', it.chat]), [['see', 2, '5', 'chat-1'], ['first', 0, '', 'chat-1']]);
});

test('what this window sent joins the chat\'s list once, with its files, and a queued message is on top', () => {
  const saved = fromMessages([user('1', 'fix it', 1_000_000), user('2', 'again', 2_000_000), user('3', 'again', 3_000_000)], 'c');
  const file = new File(['x'], 'shot.png');
  const merged = merge(saved, [
    { text: 'queued one', at: 4_000_000, paths: [], files: [] },
    { text: 'fix it', at: 999_000, paths: [], files: [file] },
  ]);
  assert.deepEqual(merged.map((it) => it.text), ['queued one', 'again', 'fix it']);
  assert.deepEqual(merged[2].files, [file]);
});

test('a data URL becomes the file it holds', async () => {
  const file = dataUrlFile('data:image/png;base64,aGk=', 'a.png');
  assert.deepEqual([file.name, file.type, await file.text()], ['a.png', 'image/png', 'hi']);
});

test('the new-chat box keeps what it sent per project, until its chat is deleted or the person signs out', () => {
  store.clear();
  drafts.addSent('/w/a', { text: 'one', at: 1, chat: 'chat-1' });
  drafts.addSent('/w/a', { text: 'two', at: 2, chat: 'chat-2' });
  drafts.addSent('/w/b', { text: 'other', at: 3, chat: 'chat-3' });
  drafts.addSent('/w/a', { text: 'x'.repeat(40_000), at: 4 });
  assert.deepEqual(drafts.sent('/w/a').map((it) => it.text), ['two', 'one']);
  for (let n = 0; n < 40; n++) drafts.addSent('/w/b', { text: `m${n}`, at: n });
  assert.equal(drafts.sent('/w/b').length, 30);
  inWindow.sent.set('new:/w/a', [{ text: 'one', at: 1, chat: 'chat-1' }]);
  drafts.forget({ id: 'other-id', aliasIds: ['chat-1'] });
  assert.deepEqual(drafts.sent('/w/a').map((it) => it.text), ['two']);
  assert.deepEqual(inWindow.sent.get('new:/w/a'), []);
  drafts.clearAll();
  assert.equal(drafts.sent('/w/a').length, 0);
  assert.equal(inWindow.sent.size, 0);
  store.set('noyce-sent:/w/c', 'not json');
  assert.deepEqual(drafts.sent('/w/c'), []);
});
