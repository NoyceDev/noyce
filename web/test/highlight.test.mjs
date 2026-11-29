import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { highlightLines, isCode } = await import(new URL('../app-ui/ui/highlight.ts', import.meta.url));

test('code is colored by kind, one escaped line per line', () => {
  const lines = highlightLines("const ANOMALIES = Object.freeze({ a: 'x<y' }); // note\nfunction run(n) { return 42; }", 'javascript');
  assert.equal(lines.length, 2);
  assert.match(lines[0], /<span class="tk-k">const<\/span>/);
  assert.match(lines[0], /<span class="tk-const">ANOMALIES<\/span>/);
  assert.match(lines[0], /<span class="tk-t">Object<\/span>/);
  assert.match(lines[0], /<span class="tk-f">freeze<\/span>/);
  assert.match(lines[0], /<span class="tk-s">'x&lt;y'<\/span>/, 'strings are escaped');
  assert.match(lines[0], /<span class="tk-c">\/\/ note<\/span>/);
  assert.match(lines[1], /<span class="tk-n">42<\/span>/);
});

test('a comment over several lines stays colored on each line and nothing leaks HTML', () => {
  const lines = highlightLines('/* one\n<b>two</b> */\nfn x() {}', '', 'lib.rs');
  assert.equal(lines.length, 3);
  assert.ok(lines[1].startsWith('<span class="tk-c">&lt;b&gt;'));
  assert.ok(!lines.join('').includes('<b>'));
  assert.match(lines[2], /<span class="tk-k">fn<\/span>/);
});

test('plain text and unknown files are only escaped', () => {
  assert.deepEqual(highlightLines('a < b\nc', '', 'notes.txt'), ['a &lt; b', 'c']);
  assert.equal(isCode('', 'notes.txt'), false);
  assert.equal(isCode('python', ''), true);
  assert.match(highlightLines('{"key": 1}', 'json')[0], /<span class="tk-p">"key"<\/span>/);
});
