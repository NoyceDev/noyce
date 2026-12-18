import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { htmlEncode, releaseNotices } from './third-party-notices.mjs';

test('htmlEncode matches the .NET encoder the notices were first made with', () => {
  assert.equal(htmlEncode(`a<b>&"c'`), 'a&lt;b&gt;&amp;&quot;c&#39;');
  assert.equal(htmlEncode('Böhm'), 'B&#246;hm');
  assert.equal(htmlEncode('plain = text'), 'plain = text');
});

test('releaseNotices reproduces the committed notices from their cargo-about part', () => {
  const committed = readFileSync(new URL('../../web/public/downloads/THIRD_PARTY_NOTICES.html', import.meta.url), 'utf8');
  const split = committed.indexOf('<h2>xterm.js 6.0.0 (MIT)</h2>');
  assert.ok(split > 0, 'the committed notices carry the bundled web licenses');
  assert.equal(releaseNotices(committed.slice(0, split)), committed);
  // Windows line endings from cargo-about do not change the result.
  assert.equal(releaseNotices(committed.slice(0, split).replaceAll('\n', '\r\n')), committed);
});
