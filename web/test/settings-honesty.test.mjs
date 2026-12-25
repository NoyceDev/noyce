import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { checkRank, checkStatus, codeSegments, limitsRow, limitsStatus, placeLines, stepAction, stepState } from '../app-ui/ui/setup-steps.ts';
import { autoUpdateCopy, describeUpdate, NPM_UPDATE } from '../app-ui/ui/update-status.ts';

const source = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

test('diagnostics statuses read as plain words with their own tone and icon', () => {
  assert.deepEqual(checkStatus('ok'), { tone: 'ok', label: 'OK', icon: 'check' });
  assert.deepEqual(checkStatus('warn'), { tone: 'warn', label: 'Needs attention', icon: 'info' });
  assert.deepEqual(checkStatus('fail'), { tone: 'fail', label: 'Problem', icon: 'close' });
  const order = ['ok', 'warn', 'fail', 'ok'].map((s, i) => ({ s, i })).sort((a, b) => checkRank(a.s) - checkRank(b.s) || a.i - b.i).map((x) => x.s);
  assert.deepEqual(order, ['fail', 'warn', 'ok', 'ok']);
});

test('fix lines show backticked commands as code', () => {
  assert.deepEqual(codeSegments('Run `noyce integrate claude` to install them.'), [
    { code: false, text: 'Run ' }, { code: true, text: 'noyce integrate claude' }, { code: false, text: ' to install them.' },
  ]);
  assert.deepEqual(codeSegments('An odd ` backtick'), [{ code: false, text: 'An odd ` backtick' }]);
});

test('diagnostics read the summary and fix the doctor sends', () => {
  const settings = source('app-ui/screens/Settings.tsx');
  assert.match(settings, /c\.summary/);
  assert.match(settings, /c\.fix/);
  assert.doesNotMatch(settings, /c\.detail \|\| c\.message/);
});

const step = (over) => ({ id: 'installed', label: 'CLI installed', note: '', state: 'todo', optional: false, ...over });

test('every unfinished setup step offers an action', () => {
  assert.deepEqual(stepAction(step({ id: 'limits', optional: true, command: 'noyce limits enable claude' }), 'Claude Code'), { kind: 'limits' });
  const hook = stepAction(step({ id: 'integrated', command: 'noyce integrate claude' }), 'Claude Code');
  assert.equal(hook.kind, 'command');
  assert.equal(hook.command, 'noyce integrate claude');
  assert.match(hook.what, /terminal/);
  const login = stepAction(step({ id: 'signed_in', command: 'claude  (then type /login)' }), 'Claude Code');
  assert.equal(login.command, 'claude', 'the instruction in brackets is not copied');
  assert.match(login.what, /then type \/login/);
  const agy = stepAction(step({ command: 'Download Antigravity from https://antigravity.google/download' }), 'Antigravity');
  assert.deepEqual(agy.kind, 'link');
  assert.equal(agy.href, 'https://antigravity.google/download');
  assert.equal(stepAction(step({ state: 'done', command: 'x' }), 'Codex').kind, 'none');
  assert.equal(stepState(step({ state: 'unknown' })).label, 'Not checked');
  assert.equal(stepState(step({})).label, 'Needed');
});

test('about never claims the latest version before a check, and names the right way to update', () => {
  const base = { current_version: '2.0.0', available_version: null, auto_update_enabled: true };
  assert.match(describeUpdate({ ...base, state: 'up_to_date' }, false).text, /Not checked yet/);
  assert.match(describeUpdate({ ...base, state: 'up_to_date', last_checked_at: '2026-12-04T10:00:00Z' }, false).text, /latest version/);
  const err = describeUpdate({ ...base, state: 'error', last_error: 'Update server unreachable.' }, false);
  assert.ok(err.error);
  assert.doesNotMatch(err.text, /latest/);

  const npm = describeUpdate({ ...base, state: 'available', available_version: '2.1.0', method: 'npm', update_command: NPM_UPDATE }, false);
  assert.match(npm.text, /Noyce 2\.1\.0 is available/);
  assert.deepEqual(npm.action, { kind: 'command', command: 'npm install -g @noycedev/cli@latest', run: false });
  const brew = describeUpdate({ ...base, state: 'available', available_version: '2.1.0', method: 'homebrew', update_command: 'brew upgrade noyce', can_run: true }, false);
  assert.deepEqual(brew.action, { kind: 'command', command: 'brew upgrade noyce', run: true });
  const aur = describeUpdate({ ...base, state: 'available', available_version: '2.1.0', method: 'aur', update_command: 'yay -S noyce-bin' }, false);
  assert.deepEqual(aur.action, { kind: 'command', command: 'yay -S noyce-bin', run: false });

  const mac = describeUpdate({ ...base, state: 'available', available_version: '2.1.0', method: 'download', update_url: 'https://noyce.dev/downloads' }, true);
  assert.match(mac.text, /Noyce 2\.1\.0 is available/);
  assert.deepEqual(mac.action, { kind: 'link', href: 'https://noyce.dev/downloads' });

  const win = describeUpdate({ ...base, state: 'ready', available_version: '2.1.0', method: 'in_app' }, true);
  assert.deepEqual(win.action, { kind: 'restart', label: 'Restart to update' });
  assert.equal(describeUpdate({ ...base, state: 'downloading', available_version: '2.1.0' }, true).action.kind, 'check', 'no restart before the installer is verified');
  assert.match(autoUpdateCopy('npm').desc, /npm/);
  assert.match(autoUpdateCopy('homebrew').desc, /Homebrew/);
  assert.match(autoUpdateCopy('aur').desc, /AUR/);
  assert.match(autoUpdateCopy('in_app').desc, /downloads new versions/);
});

test('an update that needs the person says what to do before it starts', () => {
  const ready = { current_version: '2.5.2', available_version: '2.5.3', auto_update_enabled: true, state: 'ready', method: 'in_app' };
  const password = describeUpdate({ ...ready, needs: 'password' }, true);
  assert.match(password.text, /asks for your password/);
  assert.deepEqual(password.action, { kind: 'restart', label: 'Install update' });
  assert.deepEqual(describeUpdate({ ...ready, needs: 'move' }, true).action, { kind: 'restart', label: 'Move to Applications' });
  const access = describeUpdate({ ...ready, needs: 'access' }, true);
  assert.match(access.text, /Ask the person who installed it/);
  assert.equal(access.action.kind, 'link');
  assert.match(describeUpdate(ready, true).text, /If it does not start, Noyce puts this version back/);
});

test('a version that did not work, or that the person went back from, waits and can be installed again', () => {
  const status = { current_version: '2.5.2', available_version: '2.5.3', auto_update_enabled: true, state: 'available', method: 'in_app' };
  const failed = describeUpdate({ ...status, held: { version: '2.5.3', failed: 'it did not start' } }, true);
  assert.match(failed.text, /2\.5\.3 was not installed: it did not start\. You are on 2\.5\.2, and nothing was lost/);
  assert.deepEqual(failed.action, { kind: 'install', label: 'Install 2.5.3' });
  assert.match(describeUpdate({ ...status, held: { version: '2.5.3', failed: null } }, true).text, /You went back from Noyce 2\.5\.3/);
  const back = describeUpdate({ ...status, state: 'ready', current_version: '2.5.10', available_version: '2.5.9' }, true);
  assert.deepEqual(back.action, { kind: 'restart', label: 'Restart to go back' });
});

test('fixed wording: resume button name, presets that are not installed, no fake cloud sandbox, PR triggers off', () => {
  const runs = source('app-ui/screens/automations/RunsTab.tsx');
  const resumeUi = source('app-ui/ui/ResumeOnReset.tsx');
  assert.match(runs, /ResumeOnReset/);
  assert.match(resumeUi, /Resume when it resets/);
  assert.doesNotMatch(resumeUi, /Continue when it resets/);
  // Pull request triggers can only be saved once GitHub is signed in, and say how to fix it.
  const tasks = source('app-ui/screens/automations/ScheduledTasksTab.tsx');
  assert.match(tasks, /bots\/setup/);
  assert.match(source('app-ui/screens/automations/scheduleForm.ts'), /Sign in to GitHub first/);
  const presets = source('app-ui/screens/GenericCliSettings.tsx');
  assert.doesNotMatch(presets, / \? unavailable/);
  assert.match(presets, /Not installed/);
  const devices = source('app-ui/shell/DeviceSection.tsx');
  assert.doesNotMatch(devices, /cloud_env_provision|Start sandbox|0\.08/);
});

test('each agent card says where its limits come from', () => {
  const overview = [
    { provider: 'claude-code', source_label: 'Status line', enable_hint: 'Waiting for the first Claude reading.', windows: [] },
    { provider: 'codex', source_label: 'Local logs', windows: [{}] },
    { provider: 'antigravity', source_label: 'Off', enable_hint: 'Limits are off for Antigravity.', enable_command: 'noyce limits enable antigravity', windows: [] },
  ];
  const exact = [{ id: 'claude', enabled: false }, { id: 'codex', enabled: false }, { id: 'antigravity', enabled: false }];
  assert.equal(limitsRow('claude', 'Claude Code', overview, exact).text, 'From the Claude Code status line. Waiting for the first Claude reading.');
  assert.equal(limitsRow('codex', 'Codex', overview, exact).text, "From Codex's own logs, after each request.");
  assert.deepEqual(limitsRow('antigravity', 'Antigravity', overview, exact), { text: 'Limits are off for Antigravity. Turn on exact limits to see them.', on: false });
  assert.deepEqual(limitsRow('codex', 'Codex', overview, [{ id: 'codex', enabled: true }]), { text: 'Exact limits, read every minute with your Codex sign-in.', on: true });
  assert.equal(limitsRow('opencode', 'OpenCode', overview, exact).text, 'OpenCode does not report plan limits.');
});

test('the exact-limits status is neutral when every place is just not signed in', () => {
  const base = { id: 'claude', name: 'Claude', enabled: true, last_refreshed: null, issue: null, fallback: '' };
  assert.equal(limitsStatus({ ...base, enabled: false }).text, 'Off');
  assert.deepEqual(limitsStatus({ ...base, places: [{ place: 'this computer', state: 'idle', text: 'Not signed in on this computer' }] }), { text: 'Not signed in', tone: '' });
  assert.equal(limitsStatus({ ...base, issue: 'Claude in WSL Ubuntu: HTTP 500' }).text, 'Needs attention');
  assert.equal(limitsStatus({ ...base, last_refreshed: 'now', places: [{ place: 'this computer', state: 'idle', text: '' }, { place: 'WSL Ubuntu', state: 'ok', text: '' }] }).tone, 'ok');
});

test('each place reads on its own line, and a place nobody uses is neutral', () => {
  assert.deepEqual(placeLines([
    { place: 'this computer', state: 'idle', text: 'Not signed in on this computer' },
    { place: 'WSL Ubuntu', state: 'ok', text: '' },
    { place: 'WSL Debian', state: 'needs_attention', text: 'HTTP 500' },
  ]), [
    { text: 'Not signed in on this computer', tone: '' },
    { text: 'WSL Ubuntu: limits read', tone: 'ok' },
    { text: 'WSL Debian: HTTP 500', tone: 'warn' },
  ]);
  assert.deepEqual(placeLines(undefined), []);
});
