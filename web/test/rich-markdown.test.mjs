// Formulas and Mermaid diagrams in Markdown: what counts as one, what stays as written, and that
// nothing an agent writes there becomes markup.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const require = createRequire(import.meta.url), ts = require('typescript');
const module = { exports: {} };
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('../app-ui/ui/rich-markdown.ts', import.meta.url), 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText,
  { module, exports: module.exports });
const { richMarkdown, MATH_LIMIT } = module.exports;

const MarkdownIt = (await import('markdown-it')).default;
const md = new MarkdownIt({ html: false });
richMarkdown(md);
const tex = (text) => [...md.render(text).matchAll(/data-tex="([^"]*)"/g)].map((m) => m[1]);

test('formulas in a line and on lines of their own', () => {
  assert.deepEqual(tex('Euler: $e^{i\\pi}+1=0$, done.'), ['e^{i\\pi}+1=0']);
  assert.deepEqual(tex('Both \\(a_1 + b_2\\) and $$c$$ here'), ['a_1 + b_2', 'c']);
  assert.deepEqual(tex('$$\n\\int_0^1 x\\,dx\n$$'), ['\\int_0^1 x\\,dx']);
  assert.deepEqual(tex('\\[\n  x = 1\n\\]\n\nafter'), ['x = 1']);
  assert.deepEqual(tex('$$ y $$'), ['y']);
  assert.deepEqual(tex('- item\n\n  $$\n  z\n  $$\n'), ['z']);
  assert.match(md.render('\\[x\\]'), /math-display/);
});

test('money, variables, code and unfinished formulas stay as written', () => {
  for (const text of ['costs $5 and $10 today', '$HOME/$USER', 'set $PATH and $HOME', '`$x$` in code', '```\n$$\nx\n$$\n```', 'a \\$5 bill', 'US$ 4', '$ x $', '$$\nno end', 'half $x', 'see \\[1] and [2\\]']) {
    assert.deepEqual(tex(text), [], text);
  }
  assert.deepEqual(tex(`$$${'x'.repeat(MATH_LIMIT + 1)}$$`), []);
  assert.deepEqual(tex(`\\(${'x'.repeat(MATH_LIMIT + 1)}\\)`), []);
  assert.deepEqual(tex('\\( open '.repeat(5000)), []);
  assert.deepEqual(tex(`$$\n${'x\n'.repeat(MATH_LIMIT + 1)}$$`), []);
});

test('the source stays in the page, escaped', () => {
  const html = md.render('$<img src=x onerror=alert(1)>$');
  assert.doesNotMatch(html, /<img/);
  assert.match(html, /<span class="rich-src">\$&lt;img/);
  assert.match(html, /data-rich="\$&lt;img/);
});

test('a finished mermaid fence becomes a diagram, an unfinished one stays code', () => {
  const html = md.render('```mermaid\nflowchart LR\n  A["<script>"] --> B\n```');
  assert.match(html, /class="reply-snippet diagram"/);
  assert.doesNotMatch(html, /<script>/);
  assert.match(html, /data-diagram="flowchart LR\n {2}A\[&quot;&lt;script&gt;&quot;\] --&gt; B"/);
  assert.match(html, /<pre tabindex="0"><code>flowchart LR/);
  assert.match(md.render('> ```mermaid\n> pie\n> ```'), /data-diagram="pie"/);
  for (const open of ['```mermaid\nflowchart LR', '```mermaid', '```mermaidx\na\n```', '```js\nflowchart\n```']) assert.doesNotMatch(md.render(open), /data-diagram/, open);
});
