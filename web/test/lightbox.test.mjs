import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { lightboxStep } from '../app-ui/ui/lightbox-step.ts';

const source = await readFile(new URL('../app-ui/ui/Lightbox.tsx', import.meta.url), 'utf8');
const chat = await readFile(new URL('../app-ui/screens/Chat.tsx', import.meta.url), 'utf8');

test('chat images open in a lightbox, with Open in pane as the persistent path', () => {
  assert.match(chat, /p\.kind === 'image' && p\.dataUrl\) setLightbox\(p\);\s+else openFilePane/, 'image previews go to the lightbox');
  assert.match(chat, /onOpenInPane=\{\(shown\) => paneFromLightbox\(lightbox, shown\)/, 'Open in pane says which picture is shown');
  assert.match(source, /role="dialog" aria-modal="true"/);
  assert.match(source, /Open in pane/);
  assert.match(source, /aria-label="Close image"/);
  // A drag that ends on the backdrop must not close it: both press and release must be on it.
  assert.match(source, /downOnBackdrop\.current && event\.target === event\.currentTarget/);
});

test('lightbox stepping wraps at both ends', () => {
  const step = lightboxStep;
  assert.equal(step(0, -1, 3), 2);
  assert.equal(step(2, 1, 3), 0);
  assert.equal(step(0, 1, 0), 0);
});
