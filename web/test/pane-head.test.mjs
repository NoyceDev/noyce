// A pane's header (.diff-head) may wrap when the pane is narrow, and whatever wraps, it must never be
// Close: the button stays at the end of the first row (issue 1039). The style sheet does that for the
// header's last control, so two things have to hold in the source: every rule that lets a header wrap
// comes with the rules that keep Close in place, and Close is the last control of every header.
// A header that holds more than a name and a few icons has to wrap: buttons with words, menus and a
// summary do not get narrower, so in a narrow pane a header of one row pushes its name away and then
// its last controls, Close first, past the pane's edge (issue 1065).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readdirSync, readFileSync } from 'node:fs';

const appUi = new URL('../app-ui/', import.meta.url);
const css = readFileSync(new URL('app.css', appUi), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');

/** Every style rule of the sheet with the at-rules around it. */
function styleRules(text, within = []) {
  const found = [];
  let at = 0;
  while (at < text.length) {
    const open = text.indexOf('{', at);
    if (open < 0) break;
    let depth = 1;
    let end = open + 1;
    for (; end < text.length && depth > 0; end += 1) depth += text[end] === '{' ? 1 : text[end] === '}' ? -1 : 0;
    const prelude = text.slice(at, open).trim();
    const body = text.slice(open + 1, end - 1);
    if (/^@(media|container|supports|layer)\b/.test(prelude)) found.push(...styleRules(body, [...within, prelude.replace(/\s+/g, ' ')]));
    else if (!prelude.startsWith('@')) found.push({ selectors: selectorsOf(prelude), body, within });
    at = end;
  }
  return found;
}

/** The selectors of a rule, one for each pane of a leading `:is(.a, .b)`. */
function selectorsOf(prelude) {
  return prelude.split(/,(?![^(]*\))/).map((it) => it.replace(/\s+/g, ' ').trim()).flatMap((selector) => {
    const list = /^:is\(([^)]*)\)(.*)$/.exec(selector);
    return list ? list[1].split(',').map((one) => one.trim() + list[2]) : [selector];
  });
}

const sheet = styleRules(css);
const CLOSE = '> .icon-btn:last-child';
// `.diff-head.diff-head` only raises the rule above each header's own padding: it is the same header.
const headOf = (selector) => selector.replaceAll('.diff-head.diff-head', '.diff-head');
const inside = (rule, other) => other.within.length === 0 || other.within.join() === rule.within.join();
// The panes whose header wraps at any width, not only on a phone: diff and file, terminal, Workers, chat, agent graph.
const WRAPS = ['ag-pane', 'chat-pane', 'diff-pane', 'term-pane', 'wk-pane'];

test('a pane header that may wrap keeps Close on its first row', () => {
  const wrapping = sheet.flatMap((rule) => (/flex-wrap:\s*wrap\b/.test(rule.body)
    ? rule.selectors.filter((it) => /\.diff-head(:has\([^)]*\))?$/.test(it)).map((selector) => ({ rule, head: selector.replace(/:has\([^)]*\)$/, '') }))
    : []));
  // The panes of WRAPS at any width, the diff's narrow layout, and every header on a phone.
  assert.deepEqual([...new Set(wrapping.map((it) => it.head))].sort(), ['.diff-head', ...WRAPS.map((pane) => `.${pane} > .diff-head`)].sort());
  assert.ok(wrapping.some((it) => it.head === '.diff-head' && it.rule.within.join() === '@media (max-width: 760px)'), 'headers wrap on a phone');
  for (const { rule, head } of wrapping) {
    const where = `${head} in ${rule.within.join(' ') || 'the whole sheet'}`;
    const moved = sheet.find((it) => inside(rule, it) && it.selectors.some((s) => headOf(s) === `${head} ${CLOSE}`));
    assert.ok(moved, `${where}: its last control has a rule`);
    assert.match(moved.body, /order:\s*-1\b/, `${where}: Close is put on the first row`);
    assert.match(moved.body, /margin-inline:\s*calc\(100% \+ var\(--s2\)\)\s+calc\(-100% - var\(--control-height\) - 2 \* var\(--s2\)\)/, `${where}: Close takes no room in the rows`);
    const room = sheet.find((it) => inside(rule, it) && it.selectors.some((s) => headOf(s) === `${head}:has(${CLOSE})`));
    assert.ok(room, `${where}: the header keeps room for Close`);
    assert.match(room.body, /padding-inline-end:\s*calc\(var\(--head-end[^;]*\+ var\(--control-height\) \+ var\(--s2\)\)/, `${where}: the room is as wide as Close and its gap`);
  }
});

function sources(folder) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const url = new URL(entry.name + (entry.isDirectory() ? '/' : ''), folder);
    return entry.isDirectory() ? sources(url) : entry.name.endsWith('.tsx') ? [url] : [];
  });
}
const HEADER = '<header className="diff-head';
const pages = sources(appUi).map((url) => ({ name: url.pathname.split('/app-ui/')[1], text: readFileSync(url, 'utf8') }));

test('the room a header keeps for Close starts from that header\'s own padding', () => {
  // A header with its own padding on the side of Close says so in --head-end; the others use the default.
  const kinds = new Set(pages.flatMap(({ text }) => [...text.matchAll(/<header className="diff-head ([^"]+)"/g)].flatMap((found) => found[1].split(' '))));
  assert.ok(kinds.has('chat-pane-head') && kinds.has('browser-pane-head'), 'the kinds of header are read from the pages');
  const isHead = (selector) => selector.endsWith('.diff-head') || [...kinds].some((kind) => selector.endsWith(`.${kind}`));
  for (const rule of sheet) {
    const padded = /(?:^|;)\s*padding:\s*([^;]+)/.exec(rule.body);
    if (!padded || !rule.selectors.some(isHead)) continue;
    const sides = padded[1].trim().split(/\s+(?![^(]*\))/);
    const end = sides[1] ?? sides[0];
    const declared = /--head-end:\s*([^;]+)/.exec(rule.body)?.[1].trim() ?? 'var(--s3)';
    assert.equal(declared, end, `${rule.selectors.join(', ')}: --head-end is its padding on the side of Close`);
  }
});

test('a header with more than a name and icons wraps, and its name keeps some room', () => {
  // Buttons with words, menus and the like are as wide as their words. Icons and the drag handle are small and few.
  const small = new Set(['Icon', 'PaneDragHandle']);
  const found = [];
  let browser = 0;
  for (const { name, text } of pages) {
    for (let start = text.indexOf(HEADER); start >= 0; start = text.indexOf(HEADER, start + 1)) {
      const inner = text.slice(start, text.indexOf('</header>', start));
      const wide = /className=(?:"|\{`)(?:[^"`]* )?btn[ "`]/.test(inner) || [...inner.matchAll(/<([A-Z]\w*)/g)].some((tag) => !small.has(tag[1]));
      if (!wide) continue;
      const around = [...text.slice(Math.max(0, start - 600), start).matchAll(/<(?:section|div|aside)[^>]*className=(?:"|\{`)([^"`]+)/g)].pop();
      const where = `${name}:${text.slice(0, start).split('\n').length}`;
      assert.ok(around, `${where}: the header is in a pane`);
      const classes = around[1].split(/[ $]/);
      if (classes.includes('browser-pane')) { browser += 1; continue; }
      const pane = classes.find((it) => WRAPS.includes(it));
      assert.ok(pane, `${where}: the header of "${around[1]}" holds more than a name and icons, so it has to wrap (see WRAPS)`);
      found.push(pane);
    }
  }
  assert.deepEqual([...new Set(found)].sort(), WRAPS, 'the headers with such controls are the ones that wrap');
  for (const pane of WRAPS) {
    const named = sheet.find((rule) => rule.within.length === 0 && rule.selectors.includes(`.${pane} > .diff-head > .grow`) && /min-width:/.test(rule.body));
    assert.ok(named, `.${pane}: the name in its header has a least width`);
    assert.match(named.body, /min-width:\s*[1-9][\d.]*rem/, `.${pane}: the buttons wrap before the name is gone`);
  }
  // The browser's header is the one that stays a single row. Its button with words, Tabs (n), shows only on a
  // phone, where every header wraps; on a wider screen the profile's name shortens and "Browser" stays whole.
  assert.equal(browser, 1, 'the browser pane has one header');
  const rule = (selector, within = '') => sheet.find((it) => it.within.join() === within && it.selectors.includes(selector));
  assert.match(rule('.browser-switcher')?.body ?? '', /display:\s*none/, 'Tabs (n) is not shown on a wide screen');
  assert.match(rule('.browser-switcher', '@media (max-width: 760px)')?.body ?? '', /display:\s*inline-flex/, 'Tabs (n) is shown on a phone');
  assert.match(rule('.browser-pane-head > .grow')?.body ?? '', /min-width:\s*max-content/, '"Browser" stays whole');
  assert.match(rule('.browser-profile-chip > span:last-child')?.body ?? '', /text-overflow:\s*ellipsis/, "the profile's name shortens");
});

test('Close is the last control of every pane header', () => {
  let headers = 0;
  for (const { name, text } of pages) {
    for (let start = text.indexOf(HEADER); start >= 0; start = text.indexOf(HEADER, start + 1)) {
      const end = text.indexOf('</header>', start);
      assert.ok(end > start, `${name}: the header is closed`);
      const inner = text.slice(start, end).trimEnd();
      const line = text.slice(0, start).split('\n').length;
      const last = inner.slice(Math.max(inner.lastIndexOf('<button'), inner.lastIndexOf('<a ')));
      headers += 1;
      assert.match(last, /^<(button|a)\b[\s\S]*<\/\1>$/, `${name}:${line}: the header ends with a button`);
      assert.match(last.slice(0, last.indexOf('<Icon')), /className="(?:[^"]* )?icon-btn(?: [^"]*)?"/, `${name}:${line}: the last control is an icon button`);
      assert.match(last, /<Icon name="close"/, `${name}:${line}: the last control is Close`);
    }
  }
  assert.ok(headers >= 20, `found ${headers} pane headers`);
});
