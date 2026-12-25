// Finding in a chat: the words Rust counts are the words the chat draws, and moving through hits
// keeps its place.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import MarkdownIt from 'markdown-it';

const shown = JSON.parse(readFileSync(new URL('../../fixtures/find/shown.json', import.meta.url), 'utf8'));

/** The words of drawn HTML: tags are borders between blocks only where the browser breaks. */
function words(html) {
  return html
    .replace(/<\/?(?:p|h\d|ul|ol|li|pre|blockquote|table|thead|tbody|tr|th|td|hr|br)\b[^>]*>/g, ' ')
    .replace(/<[^>]+>/g, '')
    .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&amp;/g, '&')
    .split(/\s+/).filter(Boolean).join(' ');
}

test('the sample replies are drawn with the words Rust searches', () => {
  // The options of web/app-ui/ui/ReplyMarkdown.tsx.
  const md = new MarkdownIt({ html: false, linkify: true, breaks: false });
  md.linkify.set({ fuzzyLink: false, fuzzyEmail: false, fuzzyIP: false });
  const valid = md.validateLink.bind(md);
  md.validateLink = (url) => valid(url) || /^file:\/\//i.test(url.trim());
  md.renderer.rules.image = (tokens, index) => `<a>${md.utils.escapeHtml(tokens[index].content)}</a>`;
  for (const it of shown) assert.equal(words(md.render(it.md)), it.shown, it.md);
});

const { register } = await import('node:module');
register('./ts-resolve-hook.mjs', import.meta.url);
const { APART, findHere, firstHit, keptHit, notKept, numberOf, places, step } = await import(new URL('../app-ui/ui/find-in-chat.ts', import.meta.url));

test('words are marked as Rust counts them, across the pieces of one line', () => {
  const at = (pieces, query) => places(pieces, query).map(({ from, to }) => [from.piece, from.at, to.piece, to.at]);
  assert.deepEqual(at(['Call foo_', 'BAR', '() now'], 'foo_bar()'), [[0, 5, 2, 2]]);
  assert.deepEqual(at(['two\n   words'], ' two  words '), [[0, 0, 0, 12]]);
  assert.deepEqual(at(['one', APART, 'two'], 'one two'), []);
  assert.equal(places(['aaaa'], 'aa').length, 2);
  assert.equal(places(['日本語検索と検索'], '検索').length, 2);
  assert.equal(places(['cet été-là'], 'ÉTÉ').length, 1);
  // A letter whose small form is longer keeps every later place right.
  assert.deepEqual(at(['İİ foo'], 'FOO'), [[0, 3, 0, 6]]);
  assert.deepEqual(places(['text'], '  '), []);
});

test('a chat whose replies are only in a terminal says so, on this computer and on another', () => {
  for (const agent of ['generic-cli', 'generic-cli:aider']) assert.match(notKept(agent), /not searched here/);
  for (const agent of ['claude-code', 'codex', 'antigravity', 'opencode']) assert.equal(notKept(agent), '');
});

const found = { total: 9, skipped: 3, messages: [['b', 2], ['c', 1], ['d', 1]], next: 1 };

test('a hit knows its number in the whole chat', () => {
  assert.equal(numberOf(found, { id: 'b', nth: 1 }), 5);
  assert.equal(numberOf(found, { id: 'd', nth: 0 }), 7);
  assert.equal(numberOf(found, { id: 'x', nth: 0 }), null);
  assert.equal(numberOf(found, null), null);
});

test('the first hit is the next one from where you are, else the last before', () => {
  assert.deepEqual(firstHit(found), { id: 'c', nth: 0 });
  assert.deepEqual(firstHit({ ...found, next: 3 }), { id: 'd', nth: 0 });
  assert.equal(firstHit({ total: 0, skipped: 0, messages: [], next: 0 }), null);
});

test('stepping walks through a message, then on, and asks again past the list', () => {
  assert.deepEqual(step(found, { id: 'b', nth: 0 }, 1), { id: 'b', nth: 1 });
  assert.deepEqual(step(found, { id: 'b', nth: 1 }, 1), { id: 'c', nth: 0 });
  assert.deepEqual(step(found, { id: 'c', nth: 0 }, -1), { id: 'b', nth: 1 });
  assert.equal(step(found, { id: 'd', nth: 0 }, 1), 'on');
  assert.equal(step(found, { id: 'b', nth: 0 }, -1), 'on');
  const all = { ...found, total: 4, skipped: 0 };
  assert.equal(step(all, { id: 'd', nth: 0 }, 1), 'start');
  assert.equal(step(all, { id: 'b', nth: 0 }, -1), 'end');
});

test('new messages do not move the hit you are on', () => {
  const later = { total: 12, skipped: 3, messages: [['b', 2], ['c', 1], ['d', 1], ['e', 5]], next: 2 };
  assert.deepEqual(keptHit(later, { id: 'd', nth: 0 }), { id: 'd', nth: 0 });
  assert.equal(numberOf(later, { id: 'd', nth: 0 }), 7);
  // The message changed and lost the hit: the next one takes over.
  assert.deepEqual(keptHit(later, { id: 'gone', nth: 0 }), { id: 'd', nth: 0 });
});

test('messages saved on this device are searched the same way', () => {
  const here = findHere([
    { id: '1', pieces: ['needle needle'] }, { id: '2', pieces: ['hay'] }, { id: '3', pieces: ['a NEEDLE'] },
  ], 'needle', '2');
  assert.deepEqual(here, { total: 3, skipped: 0, messages: [['1', 2], ['3', 1]], next: 1 });
  assert.equal(findHere([{ id: '1', pieces: ['needle'] }], 'needle', null).next, 1);
});
