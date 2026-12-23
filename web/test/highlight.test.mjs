import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { highlightLines, isCode, lineColors } = await import(new URL('../app-ui/ui/highlight.ts', import.meta.url));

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

// The editor colours one line at a time and only remembers what is still open at its end. It must
// come to the same colours as the read view, which sees the whole file.
const SAMPLES = {
  'a.ts': "import { a } from './a';\n/* one\n * two */ const X_MAX = 3;\nconst t = `line ${a}\n  still \\` text\nend`; call(t); // done\nclass Foo {}\n/**/ let b = ``;\n",
  'a.rs': "/// doc\nfn main() { println!(\"hi {}\", 0xFF); }\n/* open\n",
  'a.py': "def f():\n  '''one\n  two''' + \"\"\"x\"\"\"\n  return None  # why\nx = \"\"\"\nopen\n",
  'a.css': "/* a\n b */ .x { color: #ff0011; width: 10px }\n",
  'a.html': "<!-- a\n b --><p class=\"x\">hi</p>\n",
  'a.sql': "SELECT * FROM t -- x\n/* a\n*/ WHERE 'a' = 1\n",
  'a.yaml': "name: \"x\" # y\n- key: 12\n",
  'a.sh': "echo \"$HOME\" # x\nif true; then exit 1; fi\n",
  'a.json': "{ \"a\": [1, true, \"b\"] }\n",
  'notes.txt': "just text\n",
};
test('a line at a time comes to the same colours as the whole file', () => {
  for (const [file, code] of Object.entries(SAMPLES)) {
    const whole = highlightLines(code, '', file);
    const color = lineColors('', file);
    let open = '';
    code.split('\n').forEach((line, row) => {
      const { tokens, open: next } = color(line, open);
      open = next;
      const html = tokens.map(({ at, cls }, i) => {
        const text = line.slice(at, tokens[i + 1]?.at ?? line.length).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
        return !text ? '' : cls ? `<span class="tk-${cls}">${text}</span>` : text;
      }).join('');
      assert.equal(html, whole[row], `${file}, line ${row + 1}`);
    });
  }
});
