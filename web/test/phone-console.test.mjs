import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = (file) => readFileSync(new URL(`../app-ui/${file}`, import.meta.url), 'utf8');

// Owner decision: media controls are desktop only. A phone or browser over Remote shows no media
// bar and no "Show what is playing" setting; the daemon refuses the media command from Remote too.
test('the media bar and its setting are hidden on a Remote source', () => {
  const bar = src('shell/StatusBar.tsx');
  assert.match(bar, /const mediaOn = mediaPref && source\.kind !== 'account'/);
  assert.match(bar, /\{mediaOn && <MediaPlayer /);
  assert.match(src('screens/Settings.tsx'), /source\?\.kind !== 'account' && <Group title="Status bar">/);
});
