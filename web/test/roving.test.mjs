import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { onMenuKey, rovingIndex } from '../app-ui/ui/roving.ts';

test('arrow keys move within a tab list or radio group and wrap; Home and End jump', () => {
  assert.equal(rovingIndex('ArrowRight', 0, 3), 1);
  assert.equal(rovingIndex('ArrowRight', 2, 3), 0);
  assert.equal(rovingIndex('ArrowLeft', 0, 3), 2);
  assert.equal(rovingIndex('ArrowDown', 1, 3), 2);
  assert.equal(rovingIndex('Home', 2, 3), 0);
  assert.equal(rovingIndex('End', 0, 3), 2);
  assert.equal(rovingIndex('Enter', 0, 3), null);
  assert.equal(rovingIndex('ArrowRight', 0, 0), null);
});

// Issue #749: the sidebar project menu, the profile switcher, plugin prompts and the browser tools
// menu stayed open when Tab left them. Tab now closes them and gives focus back to their button.
test('Tab closes a menu and gives focus back to its open button', () => {
  const calls = [];
  const opener = { focus: () => calls.push('focus') };
  const event = (key) => ({
    key,
    preventDefault: () => calls.push('prevent'),
    currentTarget: {
      parentElement: { querySelector: (sel) => (sel === '[aria-haspopup="menu"][aria-expanded="true"]' ? opener : null) },
      querySelectorAll: () => [],
    },
  });
  onMenuKey(event('Tab'), () => calls.push('close'));
  // Focus goes back first, then the menu closes; Tab itself is not stopped, so it moves on from the button.
  assert.deepEqual(calls, ['focus', 'close']);
  calls.length = 0;
  onMenuKey(event('Tab'));
  assert.deepEqual(calls, [], 'a menu that passes no close keeps its own Tab handling');
});

test('the four menus close on Tab, and the plugin prompt button stays focusable while it sends', () => {
  const read = (file) => readFileSync(new URL(`../app-ui/${file}`, import.meta.url), 'utf8');
  assert.match(read('shell/Sidebar.tsx'), /onMenuKey\(e, \(\) => setMenuFor\(null\)\)/);
  assert.match(read('ui/ProfileSwitcher.tsx'), /onMenuKey\(e, \(\) => onOpenChange\(false\)\)/);
  assert.match(read('ui/BrowserPane.tsx'), /onMenuKey\(event, \(\) => setMenu\(false\)\)/);
  const plugin = read('ui/PluginPane.tsx');
  assert.match(plugin, /onMenuKey\(e, \(\) => setOpen\(false\)\)/);
  assert.doesNotMatch(plugin, /disabled=\{sending\}/);
});
