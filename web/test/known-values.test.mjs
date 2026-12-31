// Every value the desktop can send has true words on the screen that shows it (#1004).
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { register } from 'node:module';
import { test } from 'node:test';

register('./ts-resolve-hook.mjs', import.meta.url);
const { botStatusWords } = await import('../app-ui/screens/automations/bot-status.ts');
const { runView, startedBy, timeoutOptions } = await import('../app-ui/screens/automations/scheduleForm.ts');
const { widgetJake } = await import('../app-ui/data/jake.ts');
const { agentName } = await import('../app-ui/ui/format.ts');
const { chatWords, containersWords, podsWords, taskWord } = await import('../app-ui/ui/running-words.ts');
const { canStopPlanWorker } = await import('../app-ui/ui/workers.ts');

test('a bot that waits for another computer never looks as if it answers', () => {
  const bot = { kind: 'slack', name: 'Slack', intake: true };
  const standby = botStatusWords(bot, { state: 'standby', detail: 'Bots: Running on studio (Online)', recovery: 'Take over bots on this machine.' });
  assert.deepEqual(standby, { text: 'Bots: Running on studio (Online)', tone: 'off', fix: 'Take over bots on this machine.' });
  assert.equal(botStatusWords(bot, { state: 'standby' }).tone, 'off');
  assert.equal(botStatusWords(bot, { state: 'polling', poll_seconds: 30 }).text, 'Checking Slack every 30 s');
});

test('a time limit an agent chose is offered as it is', () => {
  assert.deepEqual(timeoutOptions('90').map(([minutes]) => minutes), ['15', '30', '60', '90', '120', '240', '480', '720']);
  assert.equal(timeoutOptions('90')[3][1], '90 minutes');
  assert.equal(timeoutOptions('60').length, 7);
});

test('a finished run points only to buttons it has, and says who started it', () => {
  const run = (source) => ({ source, status: 'completed', event_key: 'x' });
  assert.match(runView(run('job')).detail, /merge or discard/);
  for (const source of ['bot', 'jake', 'jake-guest']) assert.doesNotMatch(runView(run(source)).detail, /merge or discard/, source);
  assert.equal(startedBy(run('jake')), 'Jake');
  assert.equal(startedBy(run('jake-guest')), 'Jake, on another computer');
});

test('Running says what a container, a pod and a chat really do', () => {
  const container = (state, status = 'Up 2 hours') => ({ state, status });
  assert.equal(containersWords([container('running')]).text, 'Running');
  assert.equal(containersWords([container('running', 'Up 2 hours (healthy)')]).text, 'Healthy');
  assert.equal(containersWords([container('running', 'Up 2 hours (unhealthy)')]).tone, 'danger');
  assert.deepEqual(containersWords([container('restarting', 'Restarting (1) 4 seconds ago')]), { text: 'Restarting', tone: 'danger' });
  assert.deepEqual(containersWords([container('paused', 'Up 2 hours (healthy) (Paused)')]), { text: 'Paused', tone: 'muted' });
  assert.deepEqual(containersWords([container('running'), container('restarting')]), { text: '1 restarting', tone: 'danger' });
  const pod = (phase, ready) => ({ phase, ready_containers: ready, total_containers: 1 });
  assert.equal(podsWords([pod('Running', 1), pod('Succeeded', 0)]).text, 'All ready');
  assert.equal(podsWords([pod('Succeeded', 0)]).text, 'Finished');
  assert.deepEqual(podsWords([pod('Pending', 0), pod('Succeeded', 0)]), { text: '1 not ready', tone: 'danger' });
  assert.equal(chatWords({ busy: true, ports: [], tasks: [] }).text, 'Working');
  assert.equal(chatWords({ busy: false, ports: [{}], tasks: [{ state: 'running' }] }).text, 'Working');
  assert.deepEqual(chatWords({ busy: false, ports: [{}], tasks: [{ state: 'completed' }] }), { text: 'Port open', tone: 'muted' });
  assert.equal(chatWords({ busy: true, ports: [], tasks: [{ state: 'failed' }] }).text, '1 failed');
  // A task the agent may only run with the person's permission.
  assert.equal(chatWords({ busy: true, ports: [], tasks: [{ state: 'failed' }, { state: 'waiting' }] }).text, 'Waiting for you');
  assert.equal(taskWord('waiting'), 'waiting for your permission');
  assert.equal(taskWord('stopped'), 'stopped');
});

test('a plan worker that is starting can be stopped', () => {
  assert.equal(canStopPlanWorker({ lead_id: 'chat', state: 'running' }, { status: 'starting' }), true);
});

test('every agent has a name, not an id', () => {
  assert.equal(agentName('opencode'), 'OpenCode');
  assert.equal(agentName('generic-cli'), 'Command line agent');
});

test('Jake waits for an approval as much as for a finished draft', () => {
  const at = (status, wait = null) => ({ task: { status, wait } });
  const jake = { settings: { enabled: true }, mood: 'calm', reminders: [], tasks: [at('drafted'), at('waiting', { reason: 'approval' }), at('waiting', { reason: 'time' })] };
  assert.equal(widgetJake(jake).waiting, 2);
});

test('the 30 minute warning has its own setting', async () => {
  const settings = await readFile(new URL('../app-ui/screens/Settings.tsx', import.meta.url), 'utf8');
  const control = settings.split('\n').find((line) => line.includes('Warn 30 minutes before a limit runs out'));
  assert.match(control, /notify\.value\.limit_running_out/);
  assert.doesNotMatch(control, /limit_low/);
});
