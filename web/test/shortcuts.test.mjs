// The one list of keyboard shortcuts: how a press is read on each system, that typing never sets
// off a key without Ctrl, Cmd or Alt, the person's own keys, and what Settings warns about.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const require = createRequire(import.meta.url), ts = require('typescript');
const load = (path, requires = {}, globals = {}) => {
  const code = ts.transpileModule(readFileSync(new URL(path, import.meta.url), 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  const module = { exports: {} };
  vm.runInNewContext(code, { module, exports: module.exports, require: (name) => requires[name], ...globals });
  return module.exports;
};

/** Stands in for a DOM element: `inside` is what `closest` finds it in. */
class Element {
  constructor(inside) { this.inside = inside; }
  closest(selector) { return this.inside && selector.includes(this.inside) ? this : null; }
}

let stored = {};
const prefs = { readPref: (_key, fallback) => stored.value ?? fallback, writePref: (_key, value) => { stored.value = value; }, usePref: () => [stored.value ?? {}, () => {}] };
const sideChat = load('../app-ui/ui/side-chat.ts');
const keys = load('../app-ui/ui/shortcuts.ts', { './prefs': prefs, './side-chat': sideChat }, { Element });
const { chordOf, shortcutFor, keysOf, setKeys, clashes, keptBy, keyLabel, ariaKeys, inBrackets, shellKeys, recording, SHORTCUTS } = keys;

const press = (key, extra = {}) => ({ key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...extra });
const ids = SHORTCUTS.map((s) => s.id);
test.beforeEach(() => { stored = {}; recording.on = false; });

test('Mod is Cmd on a Mac and Ctrl elsewhere', () => {
  assert.equal(chordOf(press('k', { ctrlKey: true }), false), 'Mod+K');
  assert.equal(chordOf(press('k', { metaKey: true }), true), 'Mod+K');
  assert.equal(chordOf(press('k', { ctrlKey: true }), true), 'Ctrl+K');
  assert.equal(chordOf(press('k', { metaKey: true }), false), 'Meta+K');
  assert.equal(chordOf(press('P', { ctrlKey: true, shiftKey: true }), false), 'Mod+Shift+P');
});

test('the key is read from its place when Option, Shift or another alphabet changes the character', () => {
  assert.equal(chordOf(press('π', { code: 'KeyP', metaKey: true, altKey: true }), true), 'Mod+Alt+P');
  assert.equal(chordOf(press('л', { code: 'KeyK', ctrlKey: true }), false), 'Mod+K');
  assert.equal(chordOf(press('!', { code: 'Digit1', ctrlKey: true, shiftKey: true }), false), 'Mod+Shift+1');
  // A letter moved by the layout (AZERTY) is the letter on the key cap.
  assert.equal(chordOf(press('a', { code: 'KeyQ', ctrlKey: true }), false), 'Mod+A');
  assert.equal(chordOf(press('?', { code: 'Slash', shiftKey: true }), false), '?');
  assert.equal(chordOf(press('Shift', { shiftKey: true }), false), '');
  assert.equal(chordOf(press('+', { ctrlKey: true }), false), 'Mod+Plus');
});

test('AltGr types a character and is no shortcut', () => {
  const altGr = { ctrlKey: true, altKey: true, getModifierState: (key) => key === 'AltGraph' };
  assert.equal(chordOf(press('@', altGr), false), '@');
  setKeys('search', '@');
  assert.equal(shortcutFor(press('@', { ...altGr, target: new Element('textarea') }), ids, false), null);
});

test('the default keys answer, and nothing else does', () => {
  assert.equal(shortcutFor(press('k', { ctrlKey: true }), ids, false), 'search');
  assert.equal(shortcutFor(press('p', { metaKey: true }), ids, true), 'quick-open');
  assert.equal(shortcutFor(press('P', { ctrlKey: true, shiftKey: true }), ids, false), 'commands');
  assert.equal(shortcutFor(press('p', { ctrlKey: true, altKey: true }), ids, false), 'profiles');
  assert.equal(shortcutFor(press('l', { ctrlKey: true }), ['quote', 'side'], false), 'quote');
  assert.equal(shortcutFor(press('L', { ctrlKey: true, shiftKey: true }), ['quote', 'side'], false), 'side');
  assert.equal(shortcutFor(press('ł', { ctrlKey: true, code: 'KeyL' }), ['quote', 'side'], false), 'quote');
  assert.equal(shortcutFor(press('l', { ctrlKey: true }), ['quote', 'side'], true), null);
  assert.equal(shortcutFor(press('l', { ctrlKey: true, altKey: true }), ['quote', 'side'], false), null);
  assert.equal(shortcutFor(press('Enter', { altKey: true }), ['send-now'], false), 'send-now');
  assert.equal(shortcutFor(press('k', { ctrlKey: true, isComposing: true }), ids, false), null);
});

test('a key without Ctrl, Cmd or Alt never fires from a text box, a terminal or an editor', () => {
  for (const inside of ['textarea', 'input', '[contenteditable]', '.xterm', '.monaco-editor', '.device-screen', '[role="listbox"]']) {
    assert.equal(shortcutFor(press('n', { target: new Element(inside) }), ['next-change'], false), null, inside);
    assert.equal(shortcutFor(press('N', { shiftKey: true, target: new Element(inside) }), ['next-change'], false), null, inside);
  }
  assert.equal(shortcutFor(press('n', { target: new Element(null) }), ['next-change'], false), 'next-change');
  // With a modifier it works there too.
  assert.equal(shortcutFor(press('k', { ctrlKey: true, target: new Element('.xterm') }), ids, false), 'search');
});

test('the person\'s keys replace the default, can be taken away and put back', () => {
  setKeys('search', 'Mod+J');
  assert.equal(shortcutFor(press('j', { ctrlKey: true }), ids, false), 'search');
  assert.equal(shortcutFor(press('k', { ctrlKey: true }), ids, false), null);
  setKeys('search', '');
  assert.equal(keysOf('search'), '');
  assert.equal(shortcutFor(press('j', { ctrlKey: true }), ids, false), null);
  setKeys('search', undefined);
  assert.equal(keysOf('search'), 'Mod+K');
  // Choosing the default again keeps nothing.
  setKeys('search', 'Mod+K');
  assert.equal(JSON.stringify(stored.value), '{}');
});

test('nothing answers while Settings reads a new key', () => {
  recording.on = true;
  assert.equal(shortcutFor(press('k', { ctrlKey: true }), ids, false), null);
});

test('no two defaults clash, and a clash is named where both can answer', () => {
  for (const { id, keys: chord } of SHORTCUTS) assert.deepEqual([...clashes(id, chord)], [], `${id} ${chord}`);
  setKeys('quick-open', 'Mod+K');
  assert.deepEqual([...clashes('search', 'Mod+K')], ['Quick open']);
  assert.deepEqual([...clashes('quick-open', 'Mod+K')], ['Search chats']);
  // Ctrl+L is the browser pane's address bar and also quotes a selection: never both at once.
  assert.deepEqual([...clashes('quote', 'Mod+L')], []);
  assert.deepEqual([...clashes('search', 'Mod+T')], ['New tab']);
  assert.deepEqual([...clashes('git', 'Enter')], ['Send the message']);
});

test('keys the system, the browser or text boxes keep are said', () => {
  assert.match(keptBy('Alt+F4', false, false), /system keeps Alt\+F4/);
  assert.match(keptBy('Meta+E', false, false), /keeps Win\+E/);
  assert.match(keptBy('Mod+Q', false, true), /macOS keeps Cmd\+Q/);
  assert.match(keptBy('Mod+T', true, false), /browser keeps Ctrl\+T/);
  assert.equal(keptBy('Mod+T', false, false), '');
  assert.match(keptBy('Mod+C', false, false), /copied, pasted and undone/);
  for (const { keys: chord } of SHORTCUTS) for (const mac of [true, false]) assert.equal(keptBy(chord, true, mac), '', chord);
});

test('names follow the system', () => {
  assert.equal(keyLabel('Mod+Shift+P', false), 'Ctrl+Shift+P');
  assert.equal(keyLabel('Mod+Shift+P', true), 'Cmd+Shift+P');
  assert.equal(keyLabel('Alt+Enter', true), 'Option+Enter');
  assert.equal(keyLabel('Mod+Plus', false), 'Ctrl++');
  assert.equal(ariaKeys('Mod+Shift+L', false), 'Control+Shift+L');
  assert.equal(ariaKeys('Mod+L', true), 'Meta+L');
  assert.equal(inBrackets('', false), '');
  assert.equal(inBrackets('Mod+K', false), ' (Ctrl+K)');
});

test('the desktop shell is told the keys it must hand back from a page', () => {
  setKeys('search', 'Mod+Plus');
  setKeys('commands', '');
  assert.deepEqual(JSON.parse(JSON.stringify(shellKeys(undefined, false))), [
    { action: 'search', key: '+', control: true, meta: false, alt: false, shift: false },
    { action: 'quick-open', key: 'P', control: true, meta: false, alt: false, shift: false },
    { action: 'annotate', key: 'A', control: true, meta: false, alt: false, shift: true },
  ]);
  assert.equal(shellKeys(undefined, true)[0].meta, true);
});
