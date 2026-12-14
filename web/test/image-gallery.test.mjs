import assert from 'node:assert/strict';
import { test } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  buildChatGallery,
  buildListGallery,
  cacheBounded,
  collectChatImageSlots,
} = await import(new URL('../app-ui/data/image-gallery.ts', import.meta.url));

test('collectChatImageSlots collects user pasted images and multiple tool groups in one reply', () => {
  const messages = [
    { id: 'u1', role: 'user', text: 'Look at these\n\n[Image]\n[Image: source: /tmp/a.png]' },
    { id: 't1', role: 'tool', tool: 'image', text: '[Image][Image]' },
    { id: 'a1', role: 'assistant', text: 'Checking more...' },
    { id: 't2', role: 'tool', tool: 'image', text: '[Image]' },
    { id: 'u2', role: 'user', text: 'Next question\n\n[Image]' },
    { id: 't3', role: 'tool', tool: 'image', text: '[Image]' },
  ];

  const slots = collectChatImageSlots(messages);
  assert.deepEqual(slots, [
    { eventId: 'u1', index: 0, focusKey: 'u1:0', replyIndex: 1, isUser: true },
    { eventId: 'u1', index: 1, focusKey: 'u1:1', replyIndex: 1, isUser: true },
    { eventId: 't1', index: 0, focusKey: 't1:0', replyIndex: 1, isUser: false },
    { eventId: 't1', index: 1, focusKey: 't1:1', replyIndex: 1, isUser: false },
    { eventId: 't2', index: 0, focusKey: 't2:0', replyIndex: 1, isUser: false },
    { eventId: 'u2', index: 0, focusKey: 'u2:0', replyIndex: 2, isUser: true },
    { eventId: 't3', index: 0, focusKey: 't3:0', replyIndex: 2, isUser: false },
  ]);
});

test('buildChatGallery builds whole-chat gallery and skips unloaded images', () => {
  const slots = collectChatImageSlots([
    { id: 'u1', role: 'user', text: 'Hi\n\n[Image]' },
    { id: 't1', role: 'tool', tool: 'image', text: '[Image]' },
    { id: 'a1', role: 'assistant', text: 'Middle' },
    { id: 't2', role: 'tool', tool: 'image', text: '[Image]' },
    { id: 'u2', role: 'user', text: 'Next\n\n[Image]' },
  ]);
  const loaded = new Map([
    ['u1:0', { name: 'u1.png', dataUrl: 'data:image/png;base64,u1' }],
    ['t1:0', { name: 't1.png', dataUrl: 'data:image/png;base64,t1' }],
    // t2:0 intentionally not loaded yet
    ['u2:0', { name: 'u2.png', dataUrl: 'data:image/png;base64,u2' }],
  ]);

  const chatGallery = buildChatGallery(slots, loaded, 't1:0');
  assert.deepEqual(chatGallery, {
    items: [
      { name: 'u1.png', dataUrl: 'data:image/png;base64,u1', focusKey: 'u1:0' },
      { name: 't1.png', dataUrl: 'data:image/png;base64,t1', focusKey: 't1:0' },
      { name: 'u2.png', dataUrl: 'data:image/png;base64,u2', focusKey: 'u2:0' },
    ],
    index: 1,
  });
  assert.deepEqual(buildChatGallery(slots, loaded, 't1:0', 'reply'), {
    items: [{ name: 't1.png', dataUrl: 'data:image/png;base64,t1', focusKey: 't1:0' }],
    index: 0,
  });
});

test('buildListGallery builds gallery for Sources and Artifacts image items and returns undefined if clicked item failed', () => {
  const gallery = buildListGallery(
    [
      { name: 'one.png', dataUrl: 'data:image/png;base64,1', focusKey: 'artifact:one.png' },
      { name: 'missing.png', dataUrl: undefined, focusKey: 'artifact:missing.png' },
      { name: 'two.svg', dataUrl: 'data:image/svg+xml;base64,2', focusKey: 'artifact:two.svg' },
    ],
    'artifact:two.svg',
  );
  assert.deepEqual(gallery, {
    items: [
      { name: 'one.png', dataUrl: 'data:image/png;base64,1', focusKey: 'artifact:one.png' },
      { name: 'two.svg', dataUrl: 'data:image/svg+xml;base64,2', focusKey: 'artifact:two.svg' },
    ],
    index: 1,
  });
  assert.equal(buildListGallery([], 'artifact:one.png'), undefined);
  assert.equal(
    buildListGallery([{ name: 'missing.png', dataUrl: undefined, focusKey: 'artifact:missing.png' }], 'artifact:missing.png'),
    undefined,
  );
});

test('cacheBounded evicts oldest entries beyond max capacity', () => {
  const map = new Map();
  cacheBounded(map, 'a', '1', 2);
  cacheBounded(map, 'b', '2', 2);
  cacheBounded(map, 'c', '3', 2);
  assert.deepEqual([...map.entries()], [['b', '2'], ['c', '3']]);
});
