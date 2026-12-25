// The guide to Jake says his limits and settings as they are in the code.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const page = read('web/app/docs/jake/page.tsx');
const list = (name) => page.split(`const ${name}:`)[1].split('\n];')[0];
const limit = (what) => list('limits').match(new RegExp(`\\["${what}", "([^"]*)"`))?.[1] ?? assert.fail(`no limit: ${what}`);
const number = (path, name) => {
  const text = read(path).match(new RegExp(`const ${name}: [^=]+= ([^;]+);`))?.[1] ?? assert.fail(`${path} has no ${name}`);
  return Number(text.replaceAll('_', '').match(/\d+/)[0]);
};
const setting = (name) => read('crates/core/src/jake/types.rs').match(new RegExp(`\\n            ${name}: (\\d+)`))?.[1] ?? assert.fail(name);

test('the limits in the guide are those in the code', () => {
  const said = [
    ['Steps in one message', number('crates/core/src/jake/list.rs', 'MOST_STEPS')],
    ['Checks that send work back', number('crates/core/src/jake/list.rs', 'ROUNDS')],
    ['Longest step', setting('step_timeout_minutes')],
    ['The same command failing', setting('repeat_failure_limit')],
    ['Finished work waiting for your answer', setting('max_worktrees')],
    ['Room a computer needs', setting('min_free_memory_bytes')],
    ['Room a computer needs', setting('min_free_disk_bytes')],
    ["Your agents' limits", setting('min_left_pct')],
    ['Work a rule starts', setting('daily_auto_start_cap')],
    ['Reminders', number('crates/daemon/src/jake/remind.rs', 'MOST')],
    ['Reminders', number('crates/core/src/jake/reminder.rs', 'LEAST')],
    ['Mailboxes and calendars', number('crates/daemon/src/jake/accounts.rs', 'MOST')],
    ['Mailboxes and calendars', number('crates/daemon/src/jake/mail.rs', 'MOST')],
    ['Computers and phones', number('crates/core/src/jake/roster.rs', 'MOST')],
    ['Work moving between computers', number('crates/daemon/src/jake/work.rs', 'MOST')],
    ['Projects kept ready', number('crates/core/src/jake/projects.rs', 'MOST_COPIES')],
    ['Projects kept ready', number('crates/core/src/jake/projects.rs', 'MOST_BYTES') / 1e9],
    ['Codes for a new device, Slack or Discord', number('crates/core/src/jake/join.rs', 'HOLDS') / 60],
    ['Codes for a new device, Slack or Discord', number('crates/daemon/src/jake/places.rs', 'CODE_LASTS')],
  ];
  for (const [what, is] of said) assert.match(limit(what), new RegExp(`(^|\\D)${is}(\\D|$)`), `${what} is ${is}`);
  assert.match(read('crates/core/src/jake/types.rs'), /concurrency\.clamp\(1, 3\)/);
  assert.match(limit('Jobs at the same time'), /raises it to 3/);
});

test('the settings in the guide have the names the app shows', () => {
  const app = ['JakeSettings', 'JakeComputers', 'JakeProjects'].map((it) => read(`web/app-ui/screens/${it}.tsx`)).join('\n');
  const names = [...list('settings').matchAll(/\["([^"]+)", "/g)].map((it) => it[1]);
  assert.ok(names.length > 12);
  for (const name of names.filter((it) => it !== 'Advanced')) assert.ok(app.includes(name), `${name} is in the app`);
});

test('the guide opens from the settings and from his page', () => {
  assert.match(read('web/app-ui/screens/JakeSettings.tsx'), /<SectionHelp doc="jake"/);
  assert.match(read('web/app/jake/JakeClient.tsx'), /href="\/docs\/jake"/);
});
