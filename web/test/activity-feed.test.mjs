import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { activityBadge, activityButtonLabel, isUnread, kindMeta, rowDetail, rowDot } from '../app-ui/ui/activity-feed.ts';

const panePath = path.resolve(import.meta.dirname, '../app-ui/shell/ActivityPane.tsx');
const cssPath = path.resolve(import.meta.dirname, '../app-ui/app.css');

test('ActivityPane uses shared LoadingState, can dismiss and clear with Undo, and has no emojis', () => {
  const src = fs.readFileSync(panePath, 'utf8');
  assert.match(src, /import \{ LoadingState, SkRows \} from '\.\.\/ui\/Skeleton';/);
  assert.match(src, /<LoadingState/);
  assert.match(src, /Activity shows on your computer/);
  assert.match(src, /latest\.current/);
  assert.match(src, /Needs attention only/);
  assert.match(src, /aria-label=\{`Dismiss: \$\{item\.session_title\}`\}/);
  assert.match(src, /Clear all/);
  assert.match(src, />Undo</);
  assert.match(src, /attention\.next_step/);
  assert.doesNotMatch(src, /\p{Extended_Pictographic}/u);
});

test('app.css styles the pane as light rows and keeps the 390px phone full-screen sheet', () => {
  const css = fs.readFileSync(cssPath, 'utf8');
  assert.match(css, /\.activity-shell\s*\{/);
  assert.match(css, /\.activity-row\.is-attention \.activity-row-detail\s*\{/);
  assert.match(css, /\.activity-toggle-count\s*\{/);
  assert.match(css, /@media \(max-width: 760px\)\s*\{\s*\.activity-shell\s*\{[\s\S]*?position:\s*fixed;/);
  const block = css.slice(css.indexOf('/* Activity pane (notification list)'), css.indexOf('.cli-profile-form {'));
  assert.doesNotMatch(block, /text-transform:\s*uppercase/);
});

test('kind labels are sentence case and only open items get a status dot', () => {
  assert.equal(kindMeta('finished').label, 'Finished');
  assert.equal(kindMeta('approval_waiting').label, 'Approval needed');
  assert.equal(kindMeta('SOMETHING_NEW').label, 'Something new');
  assert.equal(rowDot({ kind: 'input_waiting', needs_attention: true }), 'waiting');
  assert.equal(rowDot({ kind: 'failed', needs_attention: true }), 'failed');
  assert.equal(rowDot({ kind: 'finished', needs_attention: false }), 'none');
  // A resolved approval is history: no dot.
  assert.equal(rowDot({ kind: 'approval_requested', needs_attention: false }), 'none');
});

test('row detail names agent and place for lifecycle events and counts grouped repeats', () => {
  assert.equal(rowDetail({ kind: 'finished', summary: 'X finished its turn', worktree: 'main' }, 'Codex'), 'Finished · Codex · main');
  assert.equal(rowDetail({ kind: 'error_logged', summary: 'tool failed', worktree: 'main', repeat: 3 }, 'Codex'), 'Error logged (3 times) · tool failed');
  assert.equal(rowDetail({ kind: 'files_changed', summary: '', worktree: 'feat/x' }, 'Codex'), 'Edits · feat/x');
});

test('items after the last visit are new', () => {
  const seen = Date.parse('2026-12-02T10:00:00Z');
  assert.equal(isUnread({ timestamp: '2026-12-02T10:05:00Z' }, seen), true);
  assert.equal(isUnread({ timestamp: '2026-12-02T09:55:00Z' }, seen), false);
  assert.equal(isUnread({ timestamp: '2026-12-02T10:05:00Z' }, null), false);
});

test('top-bar count shows nothing at 0, caps at 9+, and names the button', () => {
  assert.equal(activityBadge(0), null);
  assert.equal(activityBadge(-1), null);
  assert.deepEqual(activityBadge(1), { text: '1', label: '1 needs you' });
  assert.deepEqual(activityBadge(3), { text: '3', label: '3 need you' });
  assert.equal(activityBadge(12).text, '9+');
  assert.equal(activityButtonLabel(false, 0), 'Show activity');
  assert.equal(activityButtonLabel(true, 3), 'Hide activity, 3 need you');
  assert.equal(activityButtonLabel(false, 12), 'Show activity, 12 need you');
});

test('scheduled runs and spending limits that need the person have plain labels and a dot', () => {
  assert.equal(kindMeta('run_waiting').label, 'Scheduled task waiting for you');
  assert.equal(kindMeta('run_limit').label, 'Scheduled task paused at a limit');
  assert.equal(kindMeta('spend_warn').label, 'Spending warning');
  assert.equal(kindMeta('spend_stop').tone, 'danger');
  for (const kind of ['run_waiting', 'run_limit', 'spend_warn', 'spend_stop']) assert.equal(rowDot({ kind, needs_attention: true }), 'waiting');
  assert.equal(rowDetail({ kind: 'spend_stop', summary: '“Fix login” reached your $5.00 limit', worktree: '' }, 'Codex'), 'Stopped at your spending limit · “Fix login” reached your $5.00 limit');
});
