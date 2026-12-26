import assert from 'node:assert/strict';
import test from 'node:test';
import { linkRoute } from '../app-ui/ui/open-link.mjs';
import { linksOnRow } from '../app-ui/ui/terminal-links.mjs';

/** A screen of `cols` cells; a row that starts with `~` was wrapped by the terminal. */
const screen = (cols, rows) => (y) => rows[y] === undefined ? undefined : { wrapped: rows[y].startsWith('~'), text: rows[y].replace(/^~/, '').padEnd(cols) };
const urls = (cols, rows, y) => linksOnRow(screen(cols, rows), y, cols).map((it) => it.url);

test('an address is found with its place, without the sentence around it', () => {
  const rows = ['See https://noyce.dev/docs, or (http://localhost:3000/a_(b)).', 'nothing here'];
  assert.deepEqual(linksOnRow(screen(70, rows), 0, 70), [
    { url: 'https://noyce.dev/docs', start: { x: 4, y: 0 }, end: { x: 25, y: 0 } },
    { url: 'http://localhost:3000/a_(b)', start: { x: 32, y: 0 }, end: { x: 58, y: 0 } },
  ]);
  assert.deepEqual(urls(70, rows, 1), []);
  assert.deepEqual(urls(40, ['https:// and ftp://a.b and javascript:x'], 0), []);
});

const SIGN_IN = 'https://accounts.example.com/o/oauth2/auth?client_id=88435-abc.apps.example.com&redirect_uri=https%3A%2F%2Fagent.example%2Fcallback&state=h7v7h-HAW';
const pieces = (cols, indent, mark) => (' '.repeat(indent) + SIGN_IN).match(new RegExp(`.{1,${cols}}`, 'g')).map((it, n) => (n ? mark : '') + it);

for (const [what, mark] of [['wrapped by the terminal', '~'], ['broken by tmux or an agent, without a mark', '']]) {
  test(`a sign-in address over several rows is one link on each of them: ${what}`, () => {
    const rows = ['Open this:', '', ...pieces(40, 2, mark), '', 'Paste the code:'];
    for (let y = 2; y < rows.length - 2; y += 1) {
      const [link, more] = linksOnRow(screen(40, rows), y, 40);
      assert.equal(link.url, SIGN_IN, `row ${y}`);
      assert.deepEqual(link.start, { x: 2, y: 2 });
      assert.equal(more, undefined);
    }
    assert.deepEqual(urls(40, rows, rows.length - 1), []);
  });
}

test('a full row does not run into the next address or an indented line', () => {
  const full = 'https://example.com/'.padEnd(30, 'a');
  assert.deepEqual(urls(30, [full, 'https://example.com/b'], 0), [full]);
  assert.deepEqual(urls(30, [full, '  next line'], 0), [full]);
});

test('sign-in requests of any service open in the browser the person is signed in in', () => {
  for (const url of [SIGN_IN, 'https://claude.ai/oauth/authorize?code=true', 'https://auth.openai.com/codex/device', 'https://git.example.com/oauth/authorize?x=1']) assert.equal(linkRoute(url, { pane: true }), 'external', url);
  for (const url of ['https://example.com/docs/oauth', 'https://example.com/?client_id=1', 'https://authors.example.com/']) assert.equal(linkRoute(url, { pane: true }), 'pane', url);
});
