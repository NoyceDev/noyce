import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { htmlEncode, releaseNotices } from './third-party-notices.mjs';

test('htmlEncode escapes the five HTML characters and leaves the rest', () => {
  assert.equal(htmlEncode(`a<b>&"c'`), 'a&lt;b&gt;&amp;&quot;c&#39;');
  assert.equal(htmlEncode('Böhm'), 'Böhm');
  assert.equal(htmlEncode('plain = text'), 'plain = text');
});

test('releaseNotices appends the bundled web licenses to the Rust notices', () => {
  const root = mkdtempSync(path.join(tmpdir(), 'noyce-notices-'));
  try {
    const write = (file, text) => { mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); writeFileSync(path.join(root, file), text); };
    write('web/public/vendor/XTERM-LICENSE.txt', 'xterm <MIT>\n');
    write('web/public/vendor/XTERM-FIT-LICENSE.txt', 'fit\n');
    write('web/public/vendor/MARKDOWN-LICENSE.txt', 'Felix Böhm\n');
    write('web/public/vendor/PDFJS-LICENSE.txt', 'apache\n');
    write('web/public/vendor/KATEX-LICENSE.txt', 'katex\n');
    write('web/public/vendor/MERMAID-LICENSE.txt', 'mermaid\n');
    write('web/public/fonts/Zeta-LICENSE.txt', 'zeta  \r\nOFL\n');
    write('web/public/fonts/Alpha-LICENSE.txt', 'alpha\n');
    write('web/public/fonts/Alpha.woff2', 'not a license');
    const expected = '<html>rust</html>\n'
      + '<h2>xterm.js 6.0.0 (MIT)</h2><pre>xterm &lt;MIT&gt;\n</pre>'
      + '<h2>xterm addon-fit 0.11.0 (MIT)</h2><pre>fit\n</pre>'
      + '<h2>Chat Markdown renderer</h2><pre>Felix Böhm\n</pre>'
      + '<h2>pdf.js (Apache-2.0)</h2><pre>apache\n</pre>'
      + '<h2>KaTeX and its fonts (MIT)</h2><pre>katex\n</pre>'
      + '<h2>Mermaid (MIT) and what it includes</h2><pre>mermaid\n</pre>'
      + '<h2>Alpha-LICENSE</h2><pre>alpha\n</pre>\n'
      + '<h2>Zeta-LICENSE</h2><pre>zeta\nOFL\n</pre>';
    assert.equal(releaseNotices('<html>rust</html>   \n', root), expected);
    // Windows line endings from cargo-about do not change the result.
    assert.equal(releaseNotices('<html>rust</html>\r\n', root), expected);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
