// Where the changes of a turn and the earlier versions show in a chat, and what an edited message
// puts in the message box.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { backNotes, editable, fileWords, marksOf, turnNote } = await import(new URL('../app-ui/ui/go-back.ts', import.meta.url));
const { blocks } = await import(new URL('../app-ui/screens/chat-blocks.ts', import.meta.url));
const { messageFromEvent } = await import(new URL('../app-ui/data/local.ts', import.meta.url));
const { dedupeKey } = await import(new URL('../app-ui/data/request-lane.ts', import.meta.url));

const at = (minute) => new Date(Date.UTC(2026, 11, 25, 10, minute)).toISOString();
const msg = (id, role, minute) => ({ id, role, text: id, tool: role === 'tool' ? 'Edit' : null, at: at(minute) });
const turn = (event_id, end, more = {}) => ({ id: `turn-${event_id}`, event_id, ended_at: at(end), files: 1, added: 1, removed: 0, note: null, shared: false, ...more });
const chat = [msg('ask', 'user', 0), msg('edit', 'tool', 1), msg('also', 'user', 2), msg('done', 'assistant', 3), msg('next', 'user', 5), msg('look', 'tool', 6)];
const whole = { start: true, end: true };
const marks = (messages, kept, seen = whole) => [...marksOf(messages, blocks(messages), { turns: [], versions: [], ...kept }, seen)]
  .map(([key, it]) => [key, it.turn?.id ?? null, it.versions.map((version) => version.id)]);

test('a turn ends before the next one, with what was written while the agent worked in it', () => {
  assert.deepEqual(marks(chat, { turns: [turn('ask', 4)] }), [['done', 'turn-ask', []]], 'the next turn has not finished');
  assert.deepEqual(marks(chat, { turns: [turn('ask', 4), turn('next', 7)] }), [['done', 'turn-ask', []], ['t-look', 'turn-next', []]]);
  const sending = [...chat.slice(0, 4), { ...msg('local-1', 'user', 0) }];
  assert.deepEqual(marks(sending, { turns: [turn('ask', 4)] }), [['done', 'turn-ask', []]], 'a message on its way, by another clock');
});

test('a turn shows nothing when nothing changed, or when its end or start is not loaded', () => {
  assert.deepEqual(marks(chat, { turns: [turn('ask', 4, { files: 0 })] }), []);
  assert.deepEqual(marks(chat, { turns: [turn('ask', 4, { files: 0, note: 'Too much.' })] }), [['done', 'turn-ask', []]]);
  assert.deepEqual(marks(chat.slice(1), { turns: [turn('ask', 4)] }), []);
  assert.deepEqual(marks(chat, { turns: [turn('next', 7)] }, { start: true, end: false }), []);
});

test('an earlier version shows where the chat went back', () => {
  const version = (after_event, minute = 4) => ({ id: 'v', at: at(minute), after_event, messages: 2, undo: false });
  assert.deepEqual(marks(chat, { versions: [version('done')] }), [['done', null, ['v']]]);
  assert.deepEqual(marks(chat, { versions: [version('edit')] }), [['t-edit', null, ['v']]]);
  assert.deepEqual(marks(chat, { versions: [version(null)] }), [['', null, ['v']]], 'before the first message');
  assert.deepEqual(marks(chat, { versions: [version(null)] }, { start: false, end: true }), [], 'further up');
  assert.deepEqual(marks(chat, { versions: [version('left out of the chat')] }), [['done', null, ['v']]], 'by its time');
  assert.deepEqual(marks(chat, { versions: [version('left out of the chat', 9)] }), [['t-look', null, ['v']]]);
});

test('an edited message keeps what it was sent with', () => {
  assert.deepEqual(editable('Fix the login'), { text: 'Fix the login', before: '', after: '', files: [], pictures: 0 });
  const attached = 'Look at this\nplease\n\nAttached files:\n- /home/me/a b.png\n- /home/me/a b.png.noyce.md';
  const own = editable(attached);
  assert.equal(own.text, 'Look at this\nplease');
  assert.deepEqual(own.files, ['/home/me/a b.png'], 'without the file Noyce made of it');
  assert.equal(own.before + own.text + own.after, attached);
  const side = '<noyce_side_chat main="Main">\n<main-chat-brief>B</main-chat-brief>\n</noyce_side_chat>\n\nWhy is that?';
  const first = editable(side);
  assert.equal(first.text, 'Why is that?', 'the brief stays out of the box');
  assert.equal(first.before + first.text, side, 'and goes with the message again');
  const pasted = editable('What is this?\n[Image]\n[Image: source: /tmp/x.png]');
  assert.deepEqual([pasted.text, pasted.pictures], ['What is this?', 2]);
  assert.equal(editable('<pasted_content id="1">\nTyped in Claude\n</pasted_content>').text, 'Typed in Claude');
});

test('what happens to the files is said before it happens', () => {
  const files = { token: 't', count: 1, list: [], stay_count: 0, stay: [], left_count: 0, left: [], folder: '', unknown: false, shared: false };
  assert.deepEqual(backNotes(files), []);
  const notes = backNotes({ ...files, shared: true, unknown: true, left_count: 5, left: ['a', 'b', 'c', 'd', 'e'], stay_count: 1, stay: ['x'] });
  assert.equal(notes.length, 4);
  assert.match(notes[2], /a, b, c and 2 more\.$/);
  assert.match(notes[3], /: x\.$/);
  assert.equal(fileWords({ path: 'a', change: 'goes', later: false }), 'is removed');
  assert.match(fileWords({ path: 'a', change: 'changes', later: true }), /^goes back, .* is lost$/);
  assert.match(turnNote({ shared: true }), /Another chat/);
  assert.match(turnNote({ shared: false }), /your own edits included/);
});

test('messages of an earlier version read like those of the chat', () => {
  const event = { event_id: 'e', role: 'system', content: 'Hm', tool_name: null, created_at: at(0), status: 'thinking' };
  assert.deepEqual({ ...messageFromEvent(event) }, { id: 'e', role: 'assistant', text: 'Hm', tool: null, at: at(0), thought: true, fromLead: undefined, fromJake: undefined });
  const said = (role, status) => messageFromEvent({ ...event, role, status }).fromJake;
  assert.deepEqual([said('user', 'from_jake'), said('assistant', 'from_jake'), said('user', 'from_lead')], [true, undefined, undefined]);
});

test('looking shares answers and going back never does', () => {
  for (const type of ['chat_turns', 'turn_diff', 'chat_version', 'go_back_look']) assert.notEqual(dedupeKey({ type, session_id: 'a' }, type), null, type);
  for (const type of ['go_back', 'go_back_undo']) assert.equal(dedupeKey({ type, session_id: 'a' }, type), null, type);
});
