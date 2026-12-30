import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  agentLabel, automationAgentOptions, canResumeOnLimit, defaultForm, describeSchedule, formFromJob, intervalMinutes, lastRunByTask, missingSummary,
  previewNextRun, runView, skipText, sortRuns, startedBy, toRequest, trustLine, usesAgentDefaults, validate,
} from '../app-ui/screens/automations/scheduleForm.ts';
import { parseAmount, ruleText, shownHit, spendingErrors } from '../app-ui/screens/automations/spending.ts';

const read = (file) => fs.readFileSync(path.resolve(import.meta.dirname, '..', file), 'utf8');
const filled = (over = {}) => ({ ...defaultForm(), name: 'Morning tests', repo: '/code/shop', prompt: 'Run the tests', ...over });
const run = (over = {}) => ({ id: 'r', source: 'job', source_id: 'j', event_key: 'interval:x', name: 'T', repo: '/r', agent: 'codex', prompt: 'p', session_id: 's', status: 'completed', created_at: '2026-12-04T09:00:00Z', updated_at: '2026-12-04T09:00:00Z', launched: true, ...over });

test('a new task runs on its own every day at 09:00 by default, under the project trust setting', () => {
  const form = defaultForm();
  assert.equal(form.when, 'daily');
  assert.equal(form.time, '09:00');
  assert.equal(form.askFirst, false, 'the owner wrote the task: it does not ask before each run');
  assert.equal(form.access, 'project');
  assert.equal(form.missed, 'run_once');
});

test('the form says what the project trust setting means for a run nobody watches', () => {
  const ask = trustLine('ask');
  assert.equal(ask.warn, true);
  assert.match(ask.text, /^Runs with this project’s trust: Ask\. A run will stop at the first permission question and wait for you\./);
  assert.match(ask.text, /Trust edits/);
  assert.equal(trustLine('edits').text, 'Runs with this project’s trust: Trust edits.');
  assert.equal(trustLine('full').text, 'Runs with this project’s trust: Trust fully.');
  // Skip all never reaches a run nobody watches: the form says what the run gets instead.
  assert.match(trustLine('skip_all').text, /Skip all permissions.*does not apply to scheduled tasks.*edit files in (its|their) own folder and run commands/);
  assert.equal(trustLine('skip_all').warn, true);
  assert.match(trustLine(null).text, /If the project is set to Ask/);
  const tasks = read('app-ui/screens/automations/ScheduledTasksTab.tsx');
  assert.match(tasks, /openProjectTrust\(form\.repo\.trim\(\)\)/);
  assert.match(tasks, /noyce:project-trust-changed/);
  assert.doesNotMatch(tasks, /Edit files and run commands|Use project setting/, 'trust is set in one place, the project');
});

test('validation explains each missing or wrong field in plain words', () => {
  const empty = validate(defaultForm(), true);
  assert.equal(empty.name, 'Give the task a name.');
  assert.equal(empty.repo, 'Choose the project folder the agent works in.');
  assert.equal(empty.prompt, 'Write what the agent should do.');
  assert.equal(missingSummary(empty), 'Add a name, a project folder and instructions to save.');
  assert.deepEqual(validate(filled(), true), {});
  assert.equal(missingSummary({}), '');

  assert.equal(validate(filled({ when: 'every', every: '4', unit: 'minutes' }), true).every, 'Use 5 minutes or more.');
  assert.equal(validate(filled({ when: 'every', every: '169', unit: 'hours' }), true).every, 'Use at most 7 days (168 hours).');
  assert.equal(validate(filled({ when: 'every', every: '1.5', unit: 'hours' }), true).every, 'Enter a whole number.');
  assert.deepEqual(validate(filled({ when: 'every', every: '5', unit: 'minutes' }), true), {});
  assert.equal(validate(filled({ when: 'weekdays', time: '25:00' }), true).time, 'Choose a time, for example 09:00.');
  assert.match(missingSummary(validate(filled({ when: 'weekdays', time: '' }), true)), /^Fix the schedule: /);
  // Pull request triggers need GitHub; the error says how to fix it.
  assert.equal(validate(filled({ when: 'pr_opened' }), false).when, 'Sign in to GitHub first (see Bots), or choose a time instead.');
  assert.deepEqual(validate(filled({ when: 'pr_opened' }), true), {});
});

test('the request carries the schedule, access, time limit and missed-run choice', () => {
  const daily = toRequest(filled({ when: 'weekdays', time: '07:30', access: 'commands', timeout: '120', missed: 'skip', askFirst: true }), -60);
  assert.equal(daily.trigger_kind, 'interval');
  assert.equal(daily.repeat, 'weekdays');
  assert.equal(daily.time_of_day, '07:30');
  assert.equal(daily.access, 'commands');
  assert.equal(daily.timeout_minutes, 120);
  assert.equal(daily.missed, 'skip');
  assert.equal(daily.ask_before_run, true);
  const every = toRequest(filled({ when: 'every', every: '6', unit: 'hours' }), 0);
  assert.equal(every.repeat, 'interval');
  assert.equal(every.interval_minutes, 360);
  const pr = toRequest(filled({ when: 'pr_check_failed' }), 0);
  assert.equal(pr.trigger_kind, 'pr_check_failed');
  assert.equal(intervalMinutes({ every: '90', unit: 'minutes' }), 90);
});

test('Edit fills the same form from a saved task', () => {
  const job = { id: 'j', name: 'Deps', repo: '/r', agent: 'antigravity', model: 'gemini-4-hydrogen-high', prompt: 'Check', trigger_kind: 'interval', repeat: 'interval', interval_minutes: 360, time_of_day: null, paused: false, cancelled: false, next_run_at: '', access: 'commands', ask_before_run: false, timeout_minutes: 30, missed: 'skip', last_skip: null };
  const form = formFromJob(job);
  assert.equal(form.when, 'every');
  assert.equal(form.every, '6');
  assert.equal(form.unit, 'hours');
  assert.equal(form.timeout, '30');
  assert.equal(form.missed, 'skip');
  assert.equal(form.model, 'gemini-4-hydrogen-high');
  const req = toRequest(form, 0);
  assert.deepEqual(req.interval_minutes, 360);
  assert.equal(req.model, 'gemini-4-hydrogen-high');
  assert.equal(toRequest(defaultForm(), 0).model, null);
  // Where it runs: this computer unless the task names an SSH machine.
  assert.equal(form.machine, '');
  assert.equal(req.machine_id, null);
  const onVm = formFromJob({ ...job, machine_id: 'vm1', repo: '/home/ubuntu/app' });
  assert.equal(onVm.machine, 'vm1');
  assert.equal(toRequest(onVm, 0).machine_id, 'vm1');
  assert.equal(toRequest(onVm, 0).repo, '/home/ubuntu/app');
  const tasks = read('app-ui/screens/automations/ScheduledTasksTab.tsx');
  assert.match(tasks, /aria-label="Model"/);
});

test('schedules read as plain words and the next run is previewed', () => {
  assert.equal(describeSchedule({ trigger_kind: 'interval', repeat: 'daily', interval_minutes: 60, time_of_day: '09:00' }), 'Every day at 09:00');
  assert.equal(describeSchedule({ trigger_kind: 'interval', repeat: 'weekdays', interval_minutes: 60, time_of_day: '08:15' }), 'Weekdays at 08:15');
  assert.equal(describeSchedule({ trigger_kind: 'interval', repeat: 'interval', interval_minutes: 360, time_of_day: null }), 'Every 6 hours');
  assert.equal(describeSchedule({ trigger_kind: 'interval', repeat: 'interval', interval_minutes: 45, time_of_day: null }), 'Every 45 minutes');
  assert.equal(describeSchedule({ trigger_kind: 'pr_opened', repeat: 'interval', interval_minutes: 60, time_of_day: null }), 'When a pull request opens');

  const friday = new Date(2026, 11, 4, 10, 0); // Friday 4 Dec 2026, 10:00 local
  const weekdays = previewNextRun(filled({ when: 'weekdays', time: '09:00' }), friday);
  assert.equal(weekdays.getDay(), 1, 'after Friday 09:00 the next weekday run is Monday');
  const daily = previewNextRun(filled({ when: 'daily', time: '11:00' }), friday);
  assert.equal(daily.getDate(), 4);
  assert.equal(previewNextRun(filled({ when: 'every', every: '2', unit: 'minutes' }), friday), null);
  assert.equal(previewNextRun(filled({ when: 'pr_opened' }), friday), null);
});

test('runs that need the owner come first and every state reads as plain words', () => {
  const now = new Date();
  const finished = run({ id: 'a', created_at: '2026-12-04T10:00:00Z' });
  const waiting = run({ id: 'b', status: 'running', needs_you: 'The agent is asking permission.', created_at: '2026-12-04T08:00:00Z' });
  const failed = run({ id: 'c', status: 'failed', error: 'Stopped after 60 minutes, the time limit for this task.', created_at: '2026-12-04T11:00:00Z' });
  assert.deepEqual(sortRuns([finished, waiting, failed]).map((r) => r.id), ['b', 'c', 'a']);
  assert.equal(runView(waiting).label, 'Needs you');
  assert.equal(runView(failed).label, 'Failed');
  assert.match(runView(failed).detail, /time limit/);
  assert.equal(runView(finished).label, 'Finished');
  assert.equal(runView(run({ status: 'awaiting_approval' })).label, 'Needs you');
  assert.equal(runView(run({ status: 'completed', needs_you: 'stale' })).label, 'Finished', 'an ended run never needs the owner');
  // A run on an SSH machine shows the summary its agent wrote there (Noyce reads no transcript there).
  assert.equal(runView(run({ status: 'completed', machine_id: 'vm', output: 'Fixed the flaky login test.' })).detail, 'Fixed the flaky login test.');
  // A run in a plain folder has nothing to merge or discard.
  assert.equal(runView(run({ status: 'completed', in_folder: true })).detail, 'The agent worked in the folder itself. Open the chat to see what it did.');
  assert.equal(runView(run({ status: 'launching', in_folder: true })).detail, 'Starting the agent.');
  assert.equal(startedBy(run({ event_key: 'missed:2026' })), 'Missed while Noyce was closed, run once on return');
  assert.equal(startedBy(run({ event_key: 'now:1' })), 'You chose Run now');
  assert.equal(lastRunByTask([finished, failed]).get('j').id, 'c');
  assert.match(skipText({ at: now.toISOString(), reason: 'still_running' }, now), /previous run was still going/);
  assert.match(skipText({ at: now.toISOString(), reason: 'missed' }, now), /skips missed times/);
});

test('spending limits validate amounts and read as sentences', () => {
  assert.equal(parseAmount(''), null);
  assert.equal(parseAmount('$12.50'), 12.5);
  assert.ok(Number.isNaN(parseAmount('0')));
  assert.ok(Number.isNaN(parseAmount('ten')));
  assert.deepEqual(spendingErrors('10', '25'), {});
  assert.deepEqual(spendingErrors('', ''), {});
  assert.equal(spendingErrors('30', '25').stop, 'Set the stop amount at or above the warning amount.');
  assert.equal(spendingErrors('x', '').warn, 'Enter an amount above $0, for example 10.');
  assert.equal(ruleText({ id: 'r', agent: 'codex', max_spend_usd: 5, action: 'HardStop' }), 'Stop when a Codex chat costs more than $5');
  assert.equal(ruleText({ id: 'r', max_turns: 40, action: 'Warn' }), 'Warn when a chat has more than 40 turns');
  const copy = read('app-ui/screens/automations/SpendingRules.tsx');
  assert.match(copy, /Claude Code, Codex, Antigravity and OpenCode/);
  assert.doesNotMatch(copy, /Other agents get a warning instead/);
});

test('a chat held by a stop limit shows the stop first, then a warning', () => {
  const warn = { chat: 'c', rule_id: 'spend-warn', stop: false, limit: 5, cost: 6 };
  const stop = { chat: 'c', rule_id: 'spend-stop', stop: true, limit: 10, cost: 11 };
  assert.equal(shownHit([warn, stop]), stop);
  assert.equal(shownHit([warn, { ...stop, resumed: true }]), warn);
  assert.equal(shownHit([]), null);
  const outside = { ...stop, outside: true };
  assert.equal(shownHit([outside]), outside, 'a chat outside Noyce is reported, never shown as stopped');
  assert.match(read('app-ui/ui/SpendLimitNotice.tsx'), /cannot end its turns/);
  const notice = read('app-ui/ui/SpendLimitNotice.tsx');
  assert.match(notice, /Stopped: reached your/);
  assert.match(notice, />Raise limit</);
  assert.match(read('app-ui/screens/Chat.tsx'), /<SpendLimitNotice source=\{source\} chatId=\{chat\.id\} \/>/);
});

test('Automations has exactly three tabs and no jargon', () => {
  const shell = read('app-ui/screens/Automations.tsx');
  assert.match(shell, /\['tasks', 'Scheduled tasks'\], \['bots', 'Bots'\], \['runs', 'Runs'\]/);
  assert.match(shell, /Let agents work without you starting each chat\./);
  const tasks = read('app-ui/screens/automations/ScheduledTasksTab.tsx');
  assert.match(tasks, /Write a prompt once and an agent runs it/);
  assert.match(tasks, /What it may do without asking/);
  assert.match(tasks, /Ask me before each run/);
  assert.match(tasks, /Save task/);
  for (const file of ['app-ui/screens/Automations.tsx', 'app-ui/screens/automations/ScheduledTasksTab.tsx', 'app-ui/screens/automations/RunsTab.tsx']) {
    const text = read(file).replace(/\/\/.*$/gm, '');
    assert.doesNotMatch(text, />[^<{]*\b(connector|provenance|worker|trigger)\b[^<{]*</i, `${file} shows jargon`);
    assert.doesNotMatch(text, /Retry loading automations|coming soon/i);
    assert.doesNotMatch(text, /—/, `${file} uses an em dash`);
  }
});

test('all agent kinds work in scheduled task options, labels, and trust copy', () => {
  const installedClis = [
    { id: 'opencode', name: 'OpenCode', binary: 'opencode', installed: true },
    { id: 'aider', name: 'Aider', binary: 'aider', installed: true },
    { id: 'goose', name: 'Goose', binary: 'goose', installed: false },
  ];
  const cliProfiles = [{ id: 'nightly', name: 'Nightly check' }];
  const local = automationAgentOptions({ machineAgents: null, installedClis, cliProfiles, currentAgent: 'claude-code' });
  assert.deepEqual(local.map(([id]) => id), ['claude-code', 'codex', 'antigravity', 'opencode', 'generic-cli:aider', 'cli:nightly']);

  const ssh = automationAgentOptions({ machineAgents: ['codex', 'opencode', 'generic-cli:gemini'], cliProfiles, currentAgent: 'codex' });
  assert.deepEqual(ssh.map(([id]) => id), ['codex', 'opencode', 'generic-cli:gemini', 'cli:nightly']);

  // Editing preserves non-core agents without rewriting them to codex.
  const baseJob = { id: 'j', name: 'T', repo: '/r', prompt: 'p', trigger_kind: 'interval', repeat: 'daily', interval_minutes: 60, time_of_day: '09:00', paused: false, cancelled: false, next_run_at: '' };
  for (const agent of ['opencode', 'generic-cli:aider', 'cli:nightly']) {
    assert.equal(formFromJob({ ...baseJob, agent }).agent, agent);
    assert.equal(usesAgentDefaults(agent), true);
    assert.equal(canResumeOnLimit(agent), false);
    const trust = trustLine('full', agent);
    assert.match(trust.text, /own permission defaults/);
    assert.match(trust.text, /never passes a bypass flag/);
  }
  assert.equal(usesAgentDefaults('claude-code'), false);
  assert.equal(canResumeOnLimit('claude-code'), true);
  assert.equal(canResumeOnLimit('codex'), true);
  assert.equal(canResumeOnLimit('antigravity'), false);
  assert.equal(agentLabel('cli:nightly', cliProfiles), 'Nightly check');
  assert.equal(agentLabel('generic-cli:aider'), 'Aider');
  assert.equal(agentLabel('opencode'), 'OpenCode');
});
