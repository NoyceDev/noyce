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
  assert.match(src('screens/AppearanceSettings.tsx'), /source\.kind !== 'account' && <Group title="Status bar">/);
});

// Live test: with the phone keyboard open the bottom tabs sat above it and covered the composer's
// agent chip and Send button. The tabs hide while the message box has focus on a touch screen; a
// composer button taking focus must not hide them, or the click lands on whatever moved under it.
test('the phone tabs hide while the message box has focus on a touch screen', () => {
  const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
  const phone = css.slice(css.indexOf(".tabs[data-in-chat='true'] { display: none; }"));
  assert.match(phone, /^[^@]*@media \(pointer: coarse\) \{ \.app:has\(\.composer textarea:focus\) > \.tabs \{ display: none; \} \}/);
  assert.doesNotMatch(css, /\.composer:focus-within\) > \.tabs/);
});

// Live test: the phone's Running page said "No running work observed. Background jobs without
// lifecycle evidence remain unknown." while chats ran: the chats were not shared with Remote, so the
// daemon left them out, and the words explained neither.
test('the Running page speaks plainly and says why a phone may list no chats', () => {
  const page = src('ui/Running.tsx');
  assert.match(page, /source\.kind === 'account' \? 'No running chats shared with Remote\./);
  const daemon = readFileSync(new URL('../../crates/daemon/src/running.rs', import.meta.url), 'utf8');
  const shown = [...`${page}\n${daemon}`.matchAll(/"([^"\n]{20,})"|'([^'\n]{20,})'/g)].map((m) => m[1] ?? m[2]);
  for (const jargon of [/lifecycle/i, /remain unknown/i, /attributed/i, /ingested/i, /observed\./i]) {
    assert.deepEqual(shown.filter((text) => jargon.test(text)), [], String(jargon));
  }
});

// Live test: the folder sheet said "No recent project folders", then the list arrived and pushed the
// rows down, so a tap picked the wrong folder.
test('the folder sheet keeps space for recents while they load', () => {
  const composer = src('shell/Composer.tsx');
  assert.match(composer, /projects === null\s*\? <div className="folder-loading" role="status">/);
  assert.match(src('screens/Home.tsx'), /projects=\{projectsLoaded \? foldersFor\(projects, target\) : null\}/);
});

// Issue #749: a form may not take role="dialog" (axe aria-allowed-role); Send later wraps its form in a dialog div.
test('no form in the console takes the dialog role', () => {
  assert.doesNotMatch(src('shell/Composer.tsx'), /<form[^>]*role="dialog"/);
  assert.match(src('shell/Composer.tsx'), /<div data-popover className="menu" role="dialog" aria-label="Send later"[^>]*>\s*<form onSubmit=/);
});

// Issue #749: for an SSH machine the setup card said "Run an install command on {machine}" but listed
// none there; it now points to Settings, Machines, which lists each agent's install command.
test('the SSH install step says where the install commands are', () => {
  const composer = src('shell/Composer.tsx');
  assert.doesNotMatch(composer, /Run an install command on \$\{target\.label\}/);
  assert.match(composer, /Settings, Machines lists the install command for each agent on \$\{target\.label\}/);
});
