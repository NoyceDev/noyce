import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  beginPaneSwap,
  registerChatScroll,
  takePaneSwap,
  takeSwapScroll,
} = await import(new URL('../app-ui/screens/paneSwap.ts', import.meta.url));

test('beginPaneSwap captures scroll state for main and pane chats and consumes it once', () => {
  const unregMain = registerChatScroll(['main-1', 'h-main'], () => ({ top: 240, atBottom: false }));
  const unregPane = registerChatScroll(['pane-1'], () => ({ top: 80, atBottom: false }));

  beginPaneSwap('pane-1', ['main-1'], 1_000);
  unregMain();
  unregPane();

  assert.deepEqual(takePaneSwap('pane-1'), ['main-1']);
  assert.deepEqual(takePaneSwap('pane-1'), [], 'views are consumed once');

  assert.deepEqual(takeSwapScroll('main-1', 'h-main', 1_200), { top: 240, atBottom: false });
  assert.equal(takeSwapScroll('main-1', 'h-main', 1_250), null, 'scroll mark is consumed once');
  assert.equal(takeSwapScroll('h-main', null, 1_250), null, 'alias key is cleared too');
  assert.deepEqual(takeSwapScroll('pane-1', null, 1_300), { top: 80, atBottom: false });
});

test('stale swap scroll marks expire so later normal navigation starts at bottom', () => {
  const unreg = registerChatScroll(['chat-old'], () => ({ top: 150, atBottom: false }));
  beginPaneSwap('other', ['chat-old'], 1_000);
  unreg();

  assert.equal(takeSwapScroll('chat-old', null, 12_000), null);
});
