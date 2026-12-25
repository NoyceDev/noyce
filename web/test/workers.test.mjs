import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const {
  actionsFor, agentOptionLabel, canCleanUpPlan, elapsedLabel, finishNote, isActive, isWorkerChat, limitLabel, parseBounded, planDefaultExpanded, planProgress, planWorkerStart, planWorkerState,
  plansForChat, shouldShowInSidebar, stateBadge, stepBadge, workerChatTitle, workersRowStatus,
  planNeedsUserCount, workerAttentionTransitions, workerNeedsUser, workersNeedsUserCount,
  canMessagePlanWorker, canMessageWorker, canSteerPlan, canStopPlanWorker, lastMessageLabel, receiptsText,
  pauseChoice, pauseText, planBadge, stepActions, planSpendText, parseLimit, turnText,
} = await import('../app-ui/ui/workers.ts');

const step = (name, state) => ({ name, state, detail: '' });
const worker = (over = {}) => ({
  id: 'w1', lead_id: 'lead', agent: 'codex', agent_name: 'Codex', provider: 'codex', task: 'Do it', session_id: 's1',
  state: 'running', started_at: '2026-12-03T10:00:00Z', finished_at: null, last_output_at: '2026-12-03T10:00:00Z',
  last_line: '', steps: [step('checks', 'pending'), step('pr', 'pending'), step('merge', 'pending')],
  worktree_path: 'C:/wt/w1', branch: 'worker/do-it', base_branch: 'main', ...over,
});

test('elapsed time counts to now for a live worker and stops at the finish time', () => {
  const live = worker();
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T10:00:45Z')), '45s');
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T10:03:12Z')), '3m 12s');
  assert.equal(elapsedLabel(live, Date.parse('2026-12-03T11:05:00Z')), '1h 5m');
  const done = worker({ state: 'finished', finished_at: '2026-12-03T10:02:00Z' });
  assert.equal(elapsedLabel(done, Date.parse('2026-12-03T12:00:00Z')), '2m 0s');
  assert.equal(elapsedLabel(worker({ started_at: 'nope' }), 0), '-');
});

test('state and step badges are plain text with a tone', () => {
  assert.deepEqual(stateBadge('stalled'), { label: 'Stalled', tone: 'warn' });
  assert.deepEqual(stateBadge('failed'), { label: 'Failed', tone: 'danger' });
  assert.deepEqual(stepBadge('passed'), { label: 'Done', tone: 'ok' });
  assert.deepEqual(stepBadge('pending'), { label: 'Waiting', tone: 'neutral' });
  assert.equal(isActive('starting'), true);
  assert.equal(isActive('finished'), false);
});

test('limit labels say when there is no reading and when a stop applies', () => {
  assert.equal(limitLabel(null), 'No limit reading');
  assert.equal(limitLabel(72.4, 85), '72% used, stops at 85%');
  assert.equal(agentOptionLabel({ id: 'codex', name: 'Codex', installed: true, provider: 'codex', used_pct: 90, stop_pct: 85, blocked: true }), 'Codex (90% used, over its 85% stop)');
  assert.equal(agentOptionLabel({ id: 'x', name: 'Tool', installed: false, provider: 'x', used_pct: null, stop_pct: 90, blocked: false }), 'Tool (not installed)');
  assert.equal(agentOptionLabel({ id: 'x', name: 'Tool', installed: true, provider: 'x', used_pct: null, stop_pct: 90, blocked: false }), 'Tool');
});

test('a live worker offers Stop, a failed one Retry, and never both', () => {
  assert.deepEqual(actionsFor(worker()).map((a) => a.label), ['Open chat', 'Stop']);
  assert.deepEqual(actionsFor(worker({ state: 'stalled' })).map((a) => a.label), ['Open chat', 'Stop', 'Retry']);
  assert.deepEqual(actionsFor(worker({ state: 'failed' })).map((a) => a.label), ['Open chat', 'Retry']);
  assert.deepEqual(actionsFor(worker({ state: 'failed', retried_as: 'w2' })).map((a) => a.label), ['Open chat']);
});

test('the pipeline offers each step only when the one before it is done', () => {
  const finished = (checks, pr, merge) => worker({ state: 'finished', steps: [step('checks', checks), step('pr', pr), step('merge', merge)] });
  assert.deepEqual(actionsFor(finished('pending', 'pending', 'pending')).map((a) => a.label), ['Open chat']);
  assert.deepEqual(actionsFor(finished('failed', 'pending', 'pending')).map((a) => a.label), ['Open chat', 'Run checks']);
  assert.deepEqual(actionsFor(finished('passed', 'pending', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Open PR']);
  assert.deepEqual(actionsFor(finished('skipped', 'failed', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Open PR']);
  assert.deepEqual(actionsFor(finished('passed', 'passed', 'pending')).map((a) => a.label), ['Open chat', 'Run checks', 'Merge']);
  assert.deepEqual(actionsFor(finished('passed', 'passed', 'passed')).map((a) => a.label), ['Open chat']);
});

const node = (id, status, over = {}) => ({ id, label: `Worker ${id.slice(1)}`, agent: 'claude-code', prompt: 'Do it', depends_on: [], status, dispatched: status !== 'pending', ...over });
const plan = (workers, over = {}) => ({ id: 'p1', title: 'Plan', repo_path: 'C:\\code\\shop', max_concurrency: 2, state: 'running', workers, ...over });

test('the Workers row counts one-task workers and plan workers together, in plain words', () => {
  assert.equal(workersRowStatus([], []), 'None yet');
  assert.equal(workersRowStatus([worker(), worker({ state: 'stalled' })], [plan([node('w1', 'running')])]), 'Running 3 · Needs you 1');
  assert.equal(workersRowStatus([worker({ state: 'finished' }), worker({ state: 'failed' })], [plan([node('w1', 'completed'), node('w2', 'completed'), node('w3', 'failed')])]), '3 of 5 done');
});

test('a plan says how far it is and what each waiting worker waits for', () => {
  const p = plan([node('w1', 'completed'), node('w2', 'running'), node('w3', 'pending', { depends_on: ['w1', 'w2'] }), node('w4', 'pending'), node('w5', 'failed')]);
  assert.equal(planProgress(p), '1 of 5 workers done · 1 failed');
  assert.equal(planWorkerState(p, p.workers[2]), 'Waiting for earlier workers');
  assert.equal(planWorkerState(p, p.workers[3]), 'Waiting for an open slot');
  assert.equal(planWorkerState(p, p.workers[1]), 'Working');
  assert.equal(planWorkerState({ ...p, state: 'draft' }, p.workers[3]), 'Not started');
  assert.equal(planWorkerStart(p, p.workers[2]), 'After Worker 1 and Worker 2');
  assert.equal(planWorkerStart(p, p.workers[0]), 'Right away');
});

test("a chat shows only the plans it started; older plans fall back to its folder", () => {
  const mine = plan([], { id: 'a', repo_path: 'C:\\code\\shop', lead_id: 'chat-1' });
  const sibling = plan([], { id: 'c', repo_path: 'C:\\code\\shop', lead_id: 'chat-2' });
  const old = plan([], { id: 'd', repo_path: 'c:/code/shop' });
  const other = plan([], { id: 'b', repo_path: '/home/me/infra' });
  const ids = (list) => list.map((p) => p.id);
  assert.deepEqual(ids(plansForChat([mine, sibling, old, other], { id: 'chat-1' }, 'c:/code/shop/')), ['a', 'd']);
  assert.deepEqual(ids(plansForChat([mine, sibling, old, other], { id: 'chat-3' }, 'c:/code/shop/')), ['d']);
  assert.deepEqual(ids(plansForChat([old, other], { id: 'chat-3' }, undefined)), ['d', 'b']);
});

test('a plan whose lead is the chat host id or an alias still belongs to the chat', () => {
  const byHost = plan([], { id: 'h', repo_path: '/x', lead_id: 'host-1' });
  const byAlias = plan([], { id: 'a', repo_path: '/x', lead_id: 'native-old' });
  const stranger = plan([], { id: 's', repo_path: '/x', lead_id: 'other' });
  const chat = { id: 'conv-1', hostedId: 'host-1', aliasIds: ['native-old'] };
  assert.deepEqual(plansForChat([byHost, byAlias, stranger], chat, '/x').map((p) => p.id), ['h', 'a']);
});

test('bounded numbers reject blanks, text and out-of-range values', () => {
  assert.equal(parseBounded('85', 1, 100), 85);
  assert.equal(parseBounded('', 1, 100), null);
  assert.equal(parseBounded('abc', 1, 100), null);
  assert.equal(parseBounded('400', 1, 100), null);
});

test('only a custom CLI agent carries a note on how Noyce sees it finish', () => {
  const agent = (id, name) => ({ id, name, installed: true, provider: id, used_pct: null, stop_pct: 100, blocked: false });
  for (const id of ['claude-code', 'codex', 'antigravity', 'opencode']) assert.equal(finishNote(agent(id, id), false), '');
  const cli = agent('generic-cli:stub', 'Stub CLI');
  assert.match(finishNote(cli, false), /^Stub CLI is a custom CLI agent.*REPORT\.md or exits\. .*plan keeps waiting/);
  assert.match(finishNote(cli, true), /shows as stalled/);
  assert.doesNotMatch(finishNote(cli, false), /\u2014/);
});

test('WorkersPane includes a model picker alongside the agent picker', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const pane = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/WorkersPane.tsx'), 'utf8');
  assert.match(pane, /aria-label="Model"/);
  assert.match(pane, /type: 'workers_start',[\s\S]*pickedModel/);
  assert.match(pane, /type: 'orchestration_create',[\s\S]*pickedModel/);
  assert.match(pane, /setAgent\(alt\.agent\);\s*setModel\(''\);\s*startSingle\(alt\.agent,\s*''\)/);
  assert.match(pane, /Install Claude Code, Codex or Antigravity on your computer/);
});

test('only running plans expand by default', () => {
  assert.equal(planDefaultExpanded('running'), true);
  assert.equal(planDefaultExpanded('completed'), false);
  assert.equal(planDefaultExpanded('cancelled'), false);
  assert.equal(planDefaultExpanded('draft'), false);
  assert.equal(planDefaultExpanded('paused_quota'), false);
  assert.equal(planDefaultExpanded('partial_failed'), false);
});

test('WorkersPane uses collapsible plan groups, collapsed worker details, and ReplyMarkdown for reports', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const pane = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/WorkersPane.tsx'), 'utf8');
  assert.match(pane, /useState\(\(\) => planDefaultExpanded\(plan\.state\)\)/);
  assert.match(pane, /aria-expanded=\{expanded\}/);
  assert.match(pane, /const \[open, setOpen\] = useState\(false\)/);
  assert.match(pane, /aria-expanded=\{open\}/);
  assert.match(pane, /<ReplyMarkdown text=\{w\.output_summary\}/);
  assert.match(pane, /<ReplyMarkdown text=\{worker\.report\}/);
});

test('sidebar hides worker chats by default and shows them when the toggle is on', () => {
  const normal = { id: 'c1', archived: false };
  const wkr = { id: 'w1', archived: false, isWorker: true };
  const archivedWorker = { id: 'w2', archived: true, isWorker: true };
  assert.equal(isWorkerChat(normal), false);
  assert.equal(isWorkerChat(wkr), true);
  assert.equal(shouldShowInSidebar(normal, { archivedChats: false, showWorkers: false }), true);
  assert.equal(shouldShowInSidebar(wkr, { archivedChats: false, showWorkers: false }), false);
  assert.equal(shouldShowInSidebar(wkr, { archivedChats: false, showWorkers: true }), true);
  assert.equal(shouldShowInSidebar(archivedWorker, { archivedChats: true, showWorkers: false }), false);
  assert.equal(shouldShowInSidebar(archivedWorker, { archivedChats: true, showWorkers: true }), true);
});

test('worker chat title prefers worker label over truncated plan title', () => {
  assert.equal(workerChatTitle({ title: 'Issue #... truncated', workerLabel: 'Fix #766 remote_exposed' }), 'Fix #766 remote_exposed');
  assert.equal(workerChatTitle({ title: 'Normal chat' }), 'Normal chat');
  assert.equal(workerChatTitle({ title: 'Fallback', workerLabel: '   ' }), 'Fallback');
});

test('only unarchived finished or cancelled plans offer Clean up', () => {
  assert.equal(canCleanUpPlan({ state: 'draft' }), false);
  assert.equal(canCleanUpPlan({ state: 'running' }), false);
  assert.equal(canCleanUpPlan({ state: 'paused_quota' }), false);
  assert.equal(canCleanUpPlan({ state: 'completed' }), true);
  assert.equal(canCleanUpPlan({ state: 'partial_failed' }), true);
  assert.equal(canCleanUpPlan({ state: 'cancelled' }), true);
  assert.equal(canCleanUpPlan({ state: 'completed', archived: true }), false);
  assert.equal(workersRowStatus([worker({ state: 'finished', archived: true })], [plan([node('w1', 'completed')], { archived: true })]), 'None yet');
});

test('Sidebar includes Show worker chats toggle defaulting off and WorkersPane includes Clean up', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const sidebar = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/Sidebar.tsx'), 'utf8');
  assert.match(sidebar, /usePref\('show-worker-chats',\s*false\)/);
  assert.match(sidebar, /Show worker chats/);
  assert.match(sidebar, /shouldShowInSidebar\(c,\s*\{\s*archivedChats,\s*showWorkers\s*\}\)/);
  const pane = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/WorkersPane.tsx'), 'utf8');
  assert.match(pane, /orchestration_cleanup/);
  assert.match(pane, /Clean up/);
  assert.match(pane, /Also discard uncommitted changes and delete unmerged branches/);
});

test('needs-user helpers count single and plan workers and surface reason in status', () => {
  const waiting = worker({ id: 'w1', needs_user: true, needs_user_kind: 'approval', needs_user_reason: 'Waiting for approval' });
  const stalled = worker({ id: 'w2', state: 'stalled', session_id: 's2' });
  const done = worker({ id: 'w3', state: 'finished', needs_user: true });
  assert.equal(workerNeedsUser(waiting), true);
  assert.equal(workerNeedsUser(stalled), true);
  assert.equal(workerNeedsUser(done), false);

  const p = plan([node('w1', 'running', { session_id: 'ps1', needs_user: true, needs_user_kind: 'trust', needs_user_reason: 'Waiting for trust confirmation' })], { needs_user_count: 1 });
  assert.equal(planNeedsUserCount(p), 1);
  assert.equal(planWorkerState(p, p.workers[0]), 'Waiting for trust confirmation');
  assert.equal(workersNeedsUserCount([waiting, stalled, done], [p]), 3);
  assert.equal(workersRowStatus([waiting], [p]), 'Running 2 · Needs you 2');
});

test('workerAttentionTransitions emits once per state transition and ignores unchanged polls', () => {
  const w1 = worker({ id: 'w1', session_id: 's1', agent_name: 'Codex', needs_user: true, needs_user_kind: 'approval', needs_user_reason: 'Waiting for approval' });
  const p = plan([node('w1', 'running', { session_id: 'ps1', label: 'Worker A', needs_user: true, needs_user_kind: 'trust', needs_user_reason: 'Waiting for trust confirmation' })]);

  const first = workerAttentionTransitions(new Map(), [w1], [p]);
  assert.equal(first.alerts.length, 2);
  assert.equal(first.alerts[0].sessionId, 's1');
  assert.equal(first.alerts[0].reason, 'Waiting for approval');
  assert.equal(first.alerts[1].sessionId, 'ps1');
  assert.equal(first.alerts[1].label, 'Worker A');

  // Repeating the same poll state emits nothing.
  const second = workerAttentionTransitions(first.next, [w1], [p]);
  assert.equal(second.alerts.length, 0);

  // Changing attention kind emits a new alert.
  const escalated = worker({ ...w1, state: 'stalled', needs_user_kind: 'stalled', needs_user_reason: 'Stalled with no recent output' });
  const third = workerAttentionTransitions(second.next, [escalated], [p]);
  assert.equal(third.alerts.length, 1);
  assert.equal(third.alerts[0].kind, 'stalled');
});

test('App renders a dismissible clickable corner toast and WorkersPane renders Needs you badges', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const app = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/App.tsx'), 'utf8');
  const pane = fs.readFileSync(path.resolve(import.meta.dirname, '../app-ui/shell/WorkersPane.tsx'), 'utf8');
  assert.match(app, /toast-corner/);
  assert.match(app, /Dismiss worker alert/);
  assert.match(app, /WORKER_ALERT_EVENT/);
  assert.match(app, /go\('chat', target\)/);
  assert.match(pane, /Needs you \{needsCount\}/);
  assert.match(pane, /Needs you\{needsYou > 1 \? ` \(\$\{needsYou\}\)` : ''\}/);
});

test('the main chat can write to a worker that works or can start again, and stop one that has not ended', () => {
  const led = (state, workers) => ({ ...plan(workers), state, lead_id: 'lead' });
  const chat = { session_id: 's' };
  const p = led('running', [node('w1', 'running', chat), node('w2', 'completed', chat), node('w3', 'pending'), node('w4', 'cancelled', chat), node('w5', 'skipped')]);
  assert.deepEqual(p.workers.map((w) => canMessagePlanWorker(p, w)), [true, true, false, false, false]);
  assert.deepEqual(p.workers.map((w) => canStopPlanWorker(p, w)), [true, false, true, false, false]);
  assert.equal(canSteerPlan({ ...p, lead_id: null }), false, 'a plan no chat started has nobody to speak for');
  assert.equal(canSteerPlan({ ...p, state: 'cancelled' }), false);
  assert.equal(canStopPlanWorker({ ...p, state: 'draft' }, p.workers[2]), false);
  assert.equal(canMessageWorker(worker()), true);
  assert.equal(canMessageWorker(worker({ state: 'finished' })), true);
  assert.equal(canMessageWorker(worker({ state: 'stopped' })), false);
  assert.equal(canMessageWorker(worker({ state: 'failed', retried_as: 'w2' })), false);
  assert.equal(canMessageWorker(worker({ state: 'finished', steps: [step('checks', 'passed'), step('pr', 'passed'), step('merge', 'passed')] })), false);
});

test('a stopped worker is said to be stopped, and only in a plan that goes on', () => {
  const p = plan([node('w1', 'cancelled'), node('w2', 'running')]);
  assert.equal(planWorkerState(p, p.workers[0]), 'Stopped');
  assert.match(planProgress(p), /1 stopped/);
  assert.doesNotMatch(planProgress({ ...p, state: 'cancelled' }), /stopped/);
});

test('what became of a message is said in plain words', () => {
  assert.equal(lastMessageLabel(null), '');
  assert.match(lastMessageLabel({ state: 'queued', at: 1 }), /waits/);
  assert.match(lastMessageLabel({ state: 'read', at: 1 }), /has read/);
  assert.match(lastMessageLabel({ state: 'failed', at: 1 }), /may not have arrived/);
  const one = (delivery) => ({ worker_id: 'w1', delivery, message: `It is ${delivery}.` });
  assert.deepEqual(receiptsText([one('queued')]), { ok: true, text: 'It is queued.' });
  assert.deepEqual(receiptsText([one('failed')]), { ok: false, text: 'It is failed.' });
  assert.deepEqual(receiptsText([one('delivered'), one('queued'), one('failed')]), { ok: false, text: '1 of 3 workers have your message, 1 get it when they are free, 1 did not get it.' });
});

test('pause and resume are offered for what they can do, for one worker and for many', () => {
  assert.deepEqual(pauseChoice(['running']), { pause: true, now: false, resume: false });
  assert.deepEqual(pauseChoice(['stalled']), { pause: true, now: false, resume: false });
  assert.deepEqual(pauseChoice(['pausing']), { pause: false, now: true, resume: false });
  assert.deepEqual(pauseChoice(['paused']), { pause: false, now: false, resume: true });
  assert.deepEqual(pauseChoice(['running', 'paused', 'pausing']), { pause: true, now: false, resume: true });
  assert.deepEqual(pauseChoice(['completed', 'pending'], true), { pause: false, now: false, resume: true });
  assert.deepEqual(pauseChoice(['completed', 'failed', 'cancelled']), { pause: false, now: false, resume: false });
});

test('a paused worker is not failed: it says so, can be stopped and takes no message', () => {
  const paused = worker({ state: 'paused' });
  assert.equal(stateBadge('paused').label, 'Paused');
  assert.notEqual(stateBadge('paused').tone, 'danger');
  assert.equal(isActive('pausing'), true);
  assert.equal(isActive('paused'), false);
  assert.deepEqual(actionsFor(paused).map((a) => a.kind), ['chat', 'stop']);
  assert.equal(canMessageWorker(paused), false);
  assert.equal(workerNeedsUser(paused), false);
  assert.equal(workersRowStatus([paused], []), 'Paused 1');
  const p = { ...plan([node('w1', 'paused'), node('w2', 'pending', { depends_on: ['w1'] })]), state: 'running', hold: true };
  assert.equal(planBadge(p), 'Paused');
  assert.match(planProgress(p), /1 paused/);
  assert.equal(planWorkerState(p, p.workers[1]), 'Waiting: the plan is paused');
  assert.equal(planBadge({ ...p, workers: [node('w1', 'running'), node('w2', 'paused')], hold: false }), 'Running');
});

test('what became of a pause or a resume is said in plain words', () => {
  const row = (state, message) => ({ worker_id: 'w1', state, message });
  assert.deepEqual(pauseText('pause', [row('pausing', 'It ends its step.')]), { ok: true, text: 'It ends its step.' });
  assert.match(pauseText('pause', [row('pausing', ''), row('pausing', '')]).text, /^2 workers end their step/);
  assert.match(pauseText('pause', [row('pausing', ''), row('pausing', '')], true).text, /stopped in a moment/);
  assert.deepEqual(pauseText('resume', [row('paused', 'The limit is used up.')]), { ok: false, text: 'The limit is used up.' });
  assert.deepEqual(pauseText('resume', [row('running', 'It goes on.'), row('paused', 'The limit is used up.')]), { ok: false, text: '1 of 2 workers go on. The limit is used up.' });
  assert.equal(pauseText('resume', [row('paused', 'It is being started. Its status shows when it is at work.')]).ok, true);
  assert.equal(pauseText('pause', []).ok, true);
});

test('a worker that is being started counts as at work', () => {
  const p = plan([node('w1', 'starting'), node('w2', 'pending')], { lead_id: 'lead' });
  assert.equal(planWorkerState(p, p.workers[0]), 'Starting');
  assert.equal(workersRowStatus([], [p]), 'Running 1');
});

test('a merge that was skipped is still the person\'s to take', () => {
  assert.deepEqual(stepActions([step('checks', 'skipped'), step('pr', 'passed'), step('merge', 'skipped')]).map((a) => a.step), ['checks', 'merge']);
});

test('what a plan used is an estimate, and an unknown cost is never zero', () => {
  const spend = (usd, unreported = 0, trust = 'estimated') => ({ usd, unreported, trust, level: 'below' });
  assert.equal(planSpendText({ spend: spend(1.2), budget_usd: 5 }), 'Used ~$1.20 of $5.00');
  assert.equal(planSpendText({ spend: spend(1.2) }), 'Used ~$1.20');
  assert.equal(planSpendText({ spend: spend(1.2, 1, 'unknown'), budget_usd: 5 }), 'Used at least ~$1.20 of $5.00. The cost of 1 worker is not fully reported');
  assert.equal(planSpendText({ spend: spend(null, 2, 'unknown'), budget_usd: 5 }), 'Cost not reported, limit $5.00');
  assert.equal(planSpendText({ spend: spend(null, 0, 'unknown'), budget_usd: 5 }), 'Spending limit $5.00');
  assert.equal(planSpendText({ spend: spend(null, 0, 'unknown') }), '');
});

test('a spending limit is an amount above zero, or empty for none', () => {
  assert.equal(parseLimit(' '), null);
  assert.equal(parseLimit('$2.50'), 2.5);
  assert.equal(parseLimit('2,50'), 2.5);
  for (const bad of ['0', '-1', 'five', '0.001', 'Infinity']) assert.equal(parseLimit(bad), undefined, bad);
});

test('a heavy command of another chat stays unnamed', () => {
  assert.equal(turnText({ id: 'a', state: 'running', command: 'cargo test', worker: 'Fix login', seconds: 190 }), 'cargo test (Fix login), 3 min');
  assert.equal(turnText({ id: 'b', state: 'waiting', command: null, worker: null, seconds: 5 }), 'A command of another chat, less than a minute');
});
