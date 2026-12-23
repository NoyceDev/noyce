import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import ts from 'typescript';

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const load = async (path) => import(`data:text/javascript;base64,${Buffer.from(ts.transpileModule(read(path), { compilerOptions: { module: 'ESNext', target: 'ES2022' } }).outputText).toString('base64')}`);
const { phoneStatus, showPhoneStatus, stayMode, setStayMode } = await load('lib/phone-status.ts');

const chat = (id, state, title = id, more = {}) => ({ id, state, title, agent: 'codex', subagents: [], ...more });
const name = (agent) => ({ codex: 'Codex', antigravity: 'Antigravity' })[agent] ?? agent;

test('one agent at work is named with its chat, and its task list is counted', () => {
  assert.deepEqual(phoneStatus([chat('a', 'running', 'Fix the cart'), chat('b', 'idle')], name), {
    face: 'working', title: 'Codex is working', text: 'Fix the cart', chip: 'Busy', url: '/console#/chat/a', live: true,
  });
  const counted = phoneStatus([chat('a', 'running', 'Fix the cart')], name, { chat: 'a', done: 3, of: 7 });
  assert.deepEqual([counted.chip, counted.done, counted.of], ['3 of 7', 3, 7]);
  // A list of another chat, or an empty one, says nothing.
  assert.equal(phoneStatus([chat('a', 'running')], name, { chat: 'b', done: 3, of: 7 }).of, undefined);
  assert.equal(phoneStatus([chat('a', 'running')], name, { chat: 'a', done: 0, of: 0 }).of, undefined);
});

test('who waits for the person comes first', () => {
  const one = phoneStatus([chat('a', 'running'), chat('b', 'running'), chat('c', 'waiting', 'Shop login')], name);
  assert.deepEqual(one, { face: 'waiting', title: 'Codex needs you', text: 'Shop login. 2 more working', chip: 'Answer', url: '/console#/chat/c', live: true });
  const more = phoneStatus([chat('a', 'waiting', 'One'), chat('b', 'waiting', 'Two')], name);
  assert.deepEqual([more.title, more.text, more.url], ['2 chats need you', 'One, Two', '/console']);
});

test('Jake asks in his own name, after the chats', () => {
  const his = { waits: true, line: 'A pull request waits for your yes' };
  assert.deepEqual(phoneStatus([chat('a', 'running')], name, null, his), { face: 'waiting', title: 'Jake needs you', text: 'A pull request waits for your yes. 1 more working', chip: 'Answer', url: '/console#/jake', live: true });
  assert.equal(phoneStatus([], name, null, his).title, 'Jake needs you');
  assert.equal(phoneStatus([chat('a', 'waiting')], name, null, his).title, 'Codex needs you');
});

test('several agents are counted; archived chats are not', () => {
  const it = phoneStatus([chat('a', 'running', 'One'), chat('b', 'running', 'Two'), chat('c', 'running', 'Old', { archived: true })], name);
  assert.deepEqual([it.title, it.text, it.chip, it.url], ['2 agents working', 'One, Two', '2 busy', '/console']);
  // Android shows a chip of up to six letters whole.
  for (const n of [1, 2, 12]) assert.ok(phoneStatus(Array.from({ length: n }, (_, i) => chat(String(i), 'running')), name).chip.length <= 7);
});

test('nothing at work is not in progress', () => {
  assert.equal(phoneStatus([chat('a', 'idle')], name), null);
  assert.equal(phoneStatus(null, name), null);
});

test('it is off until the person turns it on, and only what changed is told', async () => {
  const kept = new Map();
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) };
  const told = [];
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: { setStatus: async (it) => { told.push(it.json ? JSON.parse(it.json).title : null); return { on: Boolean(it.json) }; } } } };
  const working = phoneStatus([chat('a', 'running')], name);
  assert.equal(stayMode(), 'off');
  await showPhoneStatus(working, 'Laptop');
  assert.deepEqual(told, []);
  setStayMode('working');
  await showPhoneStatus(working, 'Laptop');
  await showPhoneStatus(working, 'Laptop');
  await showPhoneStatus(null, 'Laptop');
  assert.deepEqual(told, ['Codex is working', null]);
  // Always keeps it, and says it is only the connection.
  setStayMode('always');
  await showPhoneStatus(null, 'Laptop');
  assert.equal(told.at(-1), 'Connected to Laptop');
  setStayMode('off');
  await showPhoneStatus(working, 'Laptop');
  assert.equal(told.at(-1), null);
  delete globalThis.Capacitor;
});

test('a start Android refused in the background is tried again', async () => {
  const kept = new Map([['noyce-stay-connected', 'working']]);
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) };
  let asked = 0;
  globalThis.Capacitor = { isNativePlatform: () => true, Plugins: { WidgetBridge: { setStatus: async () => ({ on: ++asked > 1 }) } } };
  const working = phoneStatus([chat('z', 'running')], name);
  for (let i = 0; i < 3; i += 1) await showPhoneStatus(working, 'Laptop');
  assert.equal(asked, 2);
  delete globalThis.Capacitor;
});

test('the Android app shows it the way Android asks for', () => {
  const app = 'mobile/android/app/src/main/';
  const manifest = read(`../${app}AndroidManifest.xml`);
  for (const it of ['FOREGROUND_SERVICE', 'FOREGROUND_SERVICE_REMOTE_MESSAGING', 'POST_PROMOTED_NOTIFICATIONS']) assert.match(manifest, new RegExp(`android\\.permission\\.${it}"`));
  assert.match(manifest, /name="\.StayConnectedService"[^>]*foregroundServiceType="remoteMessaging"/);
  const service = read(`../${app}java/dev/gnomcode/app/StayConnectedService.java`);
  assert.match(service, /setRequestPromotedOngoing/);
  assert.match(service, /setOngoing\(true\)/);
  // Any of these and Android no longer shows it as a live update.
  assert.doesNotMatch(service, /setColorized|setCustom\w*View|setGroupSummary|IMPORTANCE_MIN/);
  for (const face of ['watching', 'working', 'waiting']) assert.match(read(`../${app}res/drawable/ic_jake_${face}.xml`), /<vector/);
});
