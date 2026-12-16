import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { createTooltipGuard } = await import(new URL('../app-ui/ui/tooltip-guard.ts', import.meta.url));

const el = (title, parentElement = null) => {
  const attrs = new Map(title === null ? [] : [['title', title]]);
  return { parentElement, getAttribute: (n) => attrs.get(n) ?? null, setAttribute: (n, v) => attrs.set(n, v), removeAttribute: (n) => attrs.delete(n) };
};

test('suppress removes the title of the target and its ancestors', () => {
  const guard = createTooltipGuard();
  const outer = el('outer');
  const row = el('Open the Browser pane', outer);
  const icon = el(null, row);
  guard.suppress(icon);
  assert.equal(row.getAttribute('title'), null);
  assert.equal(outer.getAttribute('title'), null);
  assert.equal(guard.held, 2);
});

test('the title stays hidden while the pointer is on the same element, and returns when it moves away', () => {
  const guard = createTooltipGuard();
  const row = el('Open the Browser pane');
  const child = el(null, row);
  const other = el(null, null);
  guard.suppress(row);
  guard.hover(child);
  assert.equal(row.getAttribute('title'), null);
  guard.hover(other);
  assert.equal(row.getAttribute('title'), 'Open the Browser pane');
  assert.equal(guard.held, 0);
});

test('restore puts every title back and a second suppress does not lose one', () => {
  const guard = createTooltipGuard();
  const a = el('A');
  const b = el('B');
  guard.suppress(a);
  guard.suppress(b);
  assert.equal(a.getAttribute('title'), 'A');
  guard.restore();
  assert.equal(b.getAttribute('title'), 'B');
  guard.restore();
  assert.equal(guard.held, 0);
});

test('an element that gained a new title while hidden keeps it', () => {
  const guard = createTooltipGuard();
  const a = el('old');
  guard.suppress(a);
  a.setAttribute('title', 'new');
  guard.restore();
  assert.equal(a.getAttribute('title'), 'new');
});

test('a hidden title stays as the accessible name and the added name goes when it returns', () => {
  const guard = createTooltipGuard();
  const button = el('Open the Browser pane');
  guard.suppress(button);
  assert.equal(button.getAttribute('aria-label'), 'Open the Browser pane');
  guard.restore();
  assert.equal(button.getAttribute('aria-label'), null);
  assert.equal(button.getAttribute('title'), 'Open the Browser pane');
});

test('an existing aria-label is never overwritten or removed', () => {
  const guard = createTooltipGuard();
  const button = el('Tip');
  button.setAttribute('aria-label', 'Real name');
  guard.suppress(button);
  assert.equal(button.getAttribute('aria-label'), 'Real name');
  guard.restore();
  assert.equal(button.getAttribute('aria-label'), 'Real name');
});

test('a control with its own text keeps that text as its name while the title is hidden', () => {
  const guard = createTooltipGuard();
  const chip = { ...el('Show the brief'), textContent: 'Context from main chat' };
  guard.suppress(chip);
  assert.equal(chip.getAttribute('aria-label'), null);
  guard.restore();
  assert.equal(chip.getAttribute('title'), 'Show the brief');
});
