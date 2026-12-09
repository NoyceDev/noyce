import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  SIDEBAR_COLLAPSE_THRESHOLD,
  shouldCollapseSidebar,
} = await import(new URL('../app-ui/ui/sidebar-resize.ts', import.meta.url));

test('shouldCollapseSidebar triggers only when dragged below the collapse threshold', () => {
  assert.equal(SIDEBAR_COLLAPSE_THRESHOLD, 120);
  assert.equal(shouldCollapseSidebar(220), false);
  assert.equal(shouldCollapseSidebar(120), false);
  assert.equal(shouldCollapseSidebar(119), true);
  assert.equal(shouldCollapseSidebar(0), true);
  assert.equal(shouldCollapseSidebar(-40), true);
});

test('sidebarOpenFor keeps the phone sheet closed and restores the wide choice', async () => {
  const { sidebarOpenFor } = await import(new URL('../app-ui/ui/sidebar-resize.ts', import.meta.url));
  assert.equal(sidebarOpenFor(true, null), false);
  assert.equal(sidebarOpenFor(true, 'open'), false);
  assert.equal(sidebarOpenFor(false, null), true);
  assert.equal(sidebarOpenFor(false, 'open'), true);
  assert.equal(sidebarOpenFor(false, 'closed'), false);
});
