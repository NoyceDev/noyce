// Every keyboard shortcut of the app, in one place: the ones a person may change (Settings >
// Keyboard), the ones that stay as they are, and how a key press is read. A change is kept on this
// device with the other interface settings (prefs.ts).

import { readPref, usePref, writePref } from './prefs';
import { isMacLike } from './side-chat';

/** Where a shortcut answers; two shortcuts on one key only clash where both can answer. */
export type Where = 'anywhere' | 'chat' | 'selection' | 'diff' | 'browser' | 'terminal';

export interface Shortcut {
  id: string;
  name: string;
  /** `Mod` is Cmd on a Mac and Ctrl elsewhere. Several keys for one fixed action are separate entries of `keys`. */
  keys: string;
  where: Where;
  group: string;
  /** Needs Ctrl, Cmd or Alt, because it is pressed while typing. */
  typing?: boolean;
}

export const SHORTCUTS = [
  { id: 'search', name: 'Search chats', keys: 'Mod+K', where: 'anywhere', group: 'Anywhere' },
  { id: 'quick-open', name: 'Quick open', keys: 'Mod+P', where: 'anywhere', group: 'Anywhere' },
  { id: 'commands', name: 'Command search', keys: 'Mod+Shift+P', where: 'anywhere', group: 'Anywhere' },
  { id: 'profiles', name: 'Switch profile', keys: 'Mod+Alt+P', where: 'anywhere', group: 'Anywhere' },
  { id: 'find', name: 'Find in chat', keys: 'Mod+F', where: 'chat', group: 'Chat', typing: true },
  { id: 'git', name: 'Open the Git pane', keys: 'Mod+Shift+G', where: 'chat', group: 'Chat', typing: true },
  { id: 'send-now', name: 'Send now', keys: 'Alt+Enter', where: 'chat', group: 'Chat', typing: true },
  { id: 'quote', name: 'Quote the selected text', keys: 'Mod+L', where: 'selection', group: 'Selected text' },
  { id: 'side', name: 'Ask about the selected text in a side chat', keys: 'Mod+Shift+L', where: 'selection', group: 'Selected text' },
  { id: 'next-change', name: 'Next change', keys: 'N', where: 'diff', group: 'Changes' },
  { id: 'previous-change', name: 'Previous change', keys: 'P', where: 'diff', group: 'Changes' },
  { id: 'next-file', name: 'Next file', keys: 'J', where: 'diff', group: 'Changes' },
  { id: 'previous-file', name: 'Previous file', keys: 'K', where: 'diff', group: 'Changes' },
  { id: 'annotate', name: 'Annotate the page', keys: 'Mod+Shift+A', where: 'browser', group: 'Browser pane' },
] as const satisfies readonly Shortcut[];

export type ShortcutId = (typeof SHORTCUTS)[number]['id'];

/** Shortcuts that cannot be changed: text boxes, terminals and the browser pane keep these. */
export const FIXED: { name: string; keys: string[]; where: Where; group: string }[] = [
  { name: 'Send the message', keys: ['Enter'], where: 'chat', group: 'Chat' },
  { name: 'New line in the message', keys: ['Shift+Enter'], where: 'chat', group: 'Chat' },
  { name: 'Take the suggested message', keys: ['Tab'], where: 'chat', group: 'Chat' },
  { name: 'Bring back an earlier message', keys: ['ArrowUp'], where: 'chat', group: 'Chat' },
  { name: 'Close a menu or window', keys: ['Escape'], where: 'anywhere', group: 'Anywhere' },
  { name: 'Save a queued message, commit, or send to a worker', keys: ['Mod+Enter'], where: 'chat', group: 'Chat' },
  { name: 'Next change (also)', keys: ['F7'], where: 'diff', group: 'Changes' },
  { name: 'Previous change (also)', keys: ['Shift+F7'], where: 'diff', group: 'Changes' },
  { name: 'Copy in the terminal', keys: ['Mod+C', 'Mod+Shift+C'], where: 'terminal', group: 'Terminal' },
  { name: 'Paste in the terminal', keys: ['Mod+V', 'Shift+Insert'], where: 'terminal', group: 'Terminal' },
  { name: 'New tab', keys: ['Mod+T'], where: 'browser', group: 'Browser pane' },
  { name: 'Close the tab', keys: ['Mod+W'], where: 'browser', group: 'Browser pane' },
  { name: 'Address bar', keys: ['Mod+L'], where: 'browser', group: 'Browser pane' },
  { name: 'Reload', keys: ['Mod+R', 'F5'], where: 'browser', group: 'Browser pane' },
  { name: 'Reload without the cache', keys: ['Mod+Shift+R'], where: 'browser', group: 'Browser pane' },
  { name: 'Find in the page', keys: ['Mod+F'], where: 'browser', group: 'Browser pane' },
  { name: 'Zoom in, out, reset', keys: ['Mod+=', 'Mod+-', 'Mod+0'], where: 'browser', group: 'Browser pane' },
  { name: 'Back and forward', keys: ['Alt+ArrowLeft', 'Alt+ArrowRight'], where: 'browser', group: 'Browser pane' },
  { name: 'Developer tools for the page', keys: ['Mod+Shift+I', 'F12'], where: 'browser', group: 'Browser pane' },
];

export type Overrides = Partial<Record<ShortcutId, string>>;
const PREF = 'shortcuts';
const NONE: Overrides = {};

const byId = (id: ShortcutId): Shortcut => SHORTCUTS.find((s) => s.id === id)!;

/** The person's keys for an action: their own, or the default. Empty: the action has no key. */
export const keysOf = (id: ShortcutId, overrides: Overrides = readPref<Overrides>(PREF, NONE)): string => overrides[id] ?? byId(id).keys;

/** Sets an action's keys; `undefined` puts the default back. */
export function setKeys(id: ShortcutId, keys: string | undefined): void {
  const next = { ...readPref<Overrides>(PREF, NONE) };
  if (keys === undefined || keys === byId(id).keys) delete next[id]; else next[id] = keys;
  writePref(PREF, next);
}

export const writeOverrides = (overrides: Overrides): void => writePref(PREF, overrides);
export const useOverrides = (): Overrides => usePref<Overrides>(PREF, NONE)[0];

export interface Press {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  isComposing?: boolean;
  target?: EventTarget | null;
  getModifierState?(key: string): boolean;
}

const MODIFIERS = new Set(['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'Dead', 'Process', 'Unidentified', 'Fn']);

/** A key press as a chord such as `Mod+Shift+P`; empty for a press of only modifiers. */
export function chordOf(event: Press, mac = isMacLike()): string {
  if (MODIFIERS.has(event.key)) return '';
  // AltGr types characters on many layouts; it arrives as Ctrl+Alt on Windows.
  const altGr = event.getModifierState?.('AltGraph') === true;
  const ctrl = event.ctrlKey && !altGr, alt = event.altKey && !altGr;
  const held = ctrl || alt || event.metaKey;
  let key = event.key === ' ' ? 'Space' : event.key;
  // With Option, Shift or another alphabet the typed character is not the key's letter.
  const from = /^(?:Key|Digit)([A-Z0-9])$/.exec(event.code ?? '')?.[1];
  if (from && !/^[a-z0-9]$/i.test(key) && (held || !/^[\x20-\x7e]$/.test(key))) key = from;
  if (key.length === 1) key = key.toUpperCase();
  if (key === '+') key = 'Plus';
  // A symbol typed with Shift already says Shift.
  const shift = event.shiftKey && !(!held && key.length === 1 && !/[A-Z0-9]/.test(key));
  return [
    (mac ? event.metaKey : ctrl) && 'Mod',
    mac && ctrl && 'Ctrl',
    !mac && event.metaKey && 'Meta',
    alt && 'Alt',
    shift && 'Shift',
    key,
  ].filter(Boolean).join('+');
}

export const hasModifier = (chord: string): boolean => /(^|\+)(Mod|Ctrl|Meta|Alt)\+/.test(chord);

/** Text boxes, terminals and lists that answer to letters: a key without a modifier is theirs. */
const TYPING = 'input:not([type="checkbox"]):not([type="radio"]):not([type="button"]):not([type="range"]), textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="combobox"], [role="listbox"], [role="menu"], .xterm, .monaco-editor, .device-screen, iframe';
const typingIn = (target: EventTarget | null | undefined): boolean => typeof Element !== 'undefined' && target instanceof Element && Boolean(target.closest(TYPING));

/** Set while Settings reads a new key, so that pressing one does not also run it. */
export const recording = { on: false };

/** The action among `ids` this key press asks for, if any. */
export function shortcutFor<Id extends ShortcutId>(event: Press, ids: readonly Id[], mac = isMacLike()): Id | null {
  if (recording.on || event.isComposing) return null;
  const chord = chordOf(event, mac);
  if (!chord || (!hasModifier(chord) && typingIn(event.target))) return null;
  const overrides = readPref<Overrides>(PREF, NONE);
  return ids.find((id) => keysOf(id, overrides) === chord) ?? null;
}

const MAC_WORDS: Record<string, string> = { Mod: 'Cmd', Alt: 'Option', Meta: 'Cmd' };
const WORDS: Record<string, string> = { Mod: 'Ctrl', Meta: 'Win', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down', Plus: '+', Escape: 'Esc' };

/** A chord as this system names its keys: `Ctrl+Shift+P`, `Cmd+Shift+P`. */
export const keyLabel = (chord: string, mac = isMacLike()): string =>
  chord.split('+').map((part) => (mac ? MAC_WORDS[part] : undefined) ?? WORDS[part] ?? part).join('+');

/** A chord for `aria-keyshortcuts`. */
export const ariaKeys = (chord: string, mac = isMacLike()): string =>
  chord.split('+').map((part) => (part === 'Mod' ? (mac ? 'Meta' : 'Control') : part === 'Ctrl' ? 'Control' : part)).join('+');

/** ` (Ctrl+K)` for a title, or nothing when the action has no key. */
export const inBrackets = (chord: string, mac = isMacLike()): string => (chord ? ` (${keyLabel(chord, mac)})` : '');

const overlaps = (a: Where, b: Where) => a === b || a === 'anywhere' || b === 'anywhere'
  || (a === 'selection' && (b === 'chat' || b === 'diff')) || (b === 'selection' && (a === 'chat' || a === 'diff'));

/** The names of the other actions that answer to `chord` where `id` does. */
export function clashes(id: ShortcutId, chord: string, overrides: Overrides = readPref<Overrides>(PREF, NONE)): string[] {
  if (!chord) return [];
  const { where } = byId(id);
  return [
    ...SHORTCUTS.filter((s) => s.id !== id && overlaps(where, s.where) && keysOf(s.id, overrides) === chord).map((s) => s.name),
    ...FIXED.filter((f) => overlaps(where, f.where) && f.keys.includes(chord)).map((f) => f.name),
  ];
}

/**
 * What to say when the system, the browser or text boxes already use a chord; empty when nothing
 * does. `inBrowser`: in a browser tab, not the desktop app.
 */
export function keptBy(chord: string, inBrowser: boolean, mac = isMacLike()): string {
  if (!chord) return '';
  const label = keyLabel(chord, mac);
  const system = mac
    ? /^Mod\+(Q|H|M|Tab|Space)$|^Mod\+Alt\+Escape$|^Mod\+Shift\+[345]$|^Ctrl\+Arrow/.test(chord)
    : /(^|\+)Meta\+|^Alt\+(Tab|F4|Space|Escape)$|^Mod\+Escape$|^Mod\+Alt\+Delete$|PrintScreen/.test(chord);
  if (system) return `${mac ? 'macOS' : 'Your system'} keeps ${label} for itself, so it may never reach Noyce.`;
  if (inBrowser && /^Mod\+(Shift\+)?(T|N|W)$|^Mod\+(Shift\+)?Tab$|^Mod\+[1-9]$|^Mod\+Shift\+(I|J|C)$|^Mod\+(Page(Up|Down))$|^F1[12]$|^Mod\+Q$/.test(chord)) return `Your browser keeps ${label} for itself, so it may not reach Noyce.`;
  if (/^Mod\+(C|V|X|A|Z)$|^Mod\+Shift\+Z$/.test(chord)) return `${label} is how text is copied, pasted and undone. It would stop doing that where this shortcut answers.`;
  return '';
}

/** The actions a page in the desktop's browser pane hands back to Noyce, as the shell compares them. */
export function shellKeys(overrides: Overrides = readPref<Overrides>(PREF, NONE), mac = isMacLike()) {
  return (['search', 'quick-open', 'commands', 'annotate'] as const).flatMap((action) => {
    const parts = keysOf(action, overrides).split('+');
    const key = parts.pop();
    if (!key) return [];
    const has = (name: string) => parts.includes(name);
    return [{ action, key: key === 'Plus' ? '+' : key === 'Space' ? ' ' : key, control: mac ? has('Ctrl') : has('Mod'), meta: mac ? has('Mod') : has('Meta'), alt: has('Alt'), shift: has('Shift') }];
  });
}

/** Asks the app to run an action, from a place that has no key press to pass on. */
export const RUN_SHORTCUT = 'noyce:shortcut';
