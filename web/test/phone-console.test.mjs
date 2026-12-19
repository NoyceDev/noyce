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

// Live test: with the phone keyboard open the bottom tabs sat above it and covered the composer's
// agent chip and Send button. The tabs hide while the composer has focus.
test('the phone tabs hide while the composer has focus', () => {
  const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
  const phone = css.slice(css.indexOf(".tabs[data-in-chat='true'] { display: none; }"));
  assert.match(phone, /^[^@]*\.app:has\(\.composer:focus-within\) > \.tabs \{ display: none; \}/);
});
