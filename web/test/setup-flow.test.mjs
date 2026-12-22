import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  NUDGE_EVERY_MS,
  STEPS,
  afterInstallNote,
  checklistItems,
  composerAgent,
  decideGate,
  detectedSelection,
  noAgentsNudge,
  firstChatAgent,
  freshState,
  listedTerminalAgents,
  parseState,
  phoneDone,
  terminalVerdict,
  verdict,
  agentKeyOf,
  nextStep,
  previousStep,
} from '../app-ui/ui/setup-flow.ts';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { desktopBackend } = await import(new URL('../app-ui/data/onboarding.ts', import.meta.url));

const step = (id, state, extra = {}) => ({ id, label: id, note: '', state, optional: false, command: null, ...extra });
const provider = (key, name, steps) => ({ provider: key, name, ready: false, steps });

const claudeReady = provider('claude', 'Claude Code', [step('installed', 'done'), step('signed_in', 'done'), step('integrated', 'done'), step('limits', 'todo', { optional: true }), step('first_data', 'waiting')]);
const claudeNoHook = provider('claude', 'Claude Code', [step('installed', 'done'), step('signed_in', 'done'), step('integrated', 'todo')]);
const codexSignedOut = provider('codex', 'Codex', [step('installed', 'done'), step('signed_in', 'todo'), step('protocol_approvals', 'todo', { optional: true })]);
const agyMissing = provider('antigravity', 'Antigravity', [step('installed', 'todo'), step('signed_in', 'todo')]);
const opencodeInstalled = provider('opencode', 'OpenCode', [step('installed', 'done'), step('signed_in', 'unknown'), step('first_data', 'waiting')]);

test('three steps in order, each with a plain sentence-case name', () => {
  assert.deepEqual(STEPS.map((s) => s.id), ['agents', 'project', 'phone']);
  assert.deepEqual(STEPS.map((s) => s.label), ['Your agents', 'Your first project', 'Phone and notifications']);
  assert.equal(nextStep('agents'), 'project');
  assert.equal(nextStep('phone'), null);
  assert.equal(previousStep('agents'), null);
  assert.equal(previousStep('phone'), 'project');
});

test('setup opens on a fresh install only, resumes unfinished progress, and never forces an existing install', () => {
  // Never used Noyce (outside Claude Code or Codex history does not count): setup opens.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: false, legacy: false }), { open: true, mode: 'new' });
  // A chat started from Noyce, a saved project, or data carried over from ~/.gnomcode: no setup.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: true, legacy: false }), { open: false, mode: 'existing' });
  // An older build already ran setup in this browser.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: false, legacy: true }), { open: false, mode: 'existing' });
  // The desktop did not answer: do not guess.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: null, legacy: false }), { open: false, mode: 'unknown' });
  const saved = { ...freshState(), step: 'project' };
  assert.deepEqual(decideGate({ saved, noyceUsed: true, legacy: false }), { open: true, mode: 'returning' });
  assert.equal(decideGate({ saved: { ...saved, closed: true }, noyceUsed: false, legacy: false }).open, false);
  assert.equal(decideGate({ saved: { ...saved, finished: true }, noyceUsed: false, legacy: false }).open, false);
});

test('setup opens while it was never saved and no agent can start a chat, whatever data is left over', () => {
  const saved = { ...freshState(), step: 'project' };
  // Gnomcode or older-build data or earlier chats no longer keep it shut.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: true, legacy: true, usable: false }), { open: true, mode: 'new' });
  // Unfinished and not closed: it resumes.
  assert.deepEqual(decideGate({ saved, noyceUsed: true, legacy: false, usable: false }), { open: true, mode: 'returning' });
  // Closed: it stays closed on launch; only the daily nudge reopens it (issue #719).
  assert.deepEqual(decideGate({ saved: { ...saved, closed: true }, noyceUsed: true, legacy: false, usable: false }), { open: false, mode: 'returning' });
  // Finished once: only the daily nudge reopens it.
  assert.equal(decideGate({ saved: { ...saved, finished: true }, noyceUsed: true, legacy: false, usable: false }).open, false);
  // One agent usable, or no answer: the usual rules.
  assert.deepEqual(decideGate({ saved: null, noyceUsed: true, legacy: true, usable: true }), { open: false, mode: 'existing' });
  assert.deepEqual(decideGate({ saved: null, noyceUsed: true, legacy: false, usable: null }), { open: false, mode: 'existing' });
  // A place the desktop could not read (a stopped WSL distro after a reboot, a machine never
  // tested) is unknown: setup the person closed stays closed.
  assert.deepEqual(decideGate({ saved: { ...saved, closed: true }, noyceUsed: true, legacy: false, usable: null }), { open: false, mode: 'returning' });
});

test('with no agent that can start a chat anywhere chats run, setup opens on the agents step at most once a day', () => {
  const now = Date.UTC(2026, 11, 5, 12);
  // The desktop decides `agent_usable` over this computer, WSL distros with projects and SSH machines.
  assert.equal(noAgentsNudge({ usable: false, nudgedAt: null, now }), true);
  assert.equal(noAgentsNudge({ usable: true, nudgedAt: null, now }), false);
  // Unknown (a sign-in Noyce cannot read, an older desktop): never treated as missing.
  assert.equal(noAgentsNudge({ usable: null, nudgedAt: null, now }), false);
  // Once a day at most.
  assert.equal(noAgentsNudge({ usable: false, nudgedAt: now - 60_000, now }), false);
  assert.equal(noAgentsNudge({ usable: false, nudgedAt: now - NUDGE_EVERY_MS, now }), true);
  assert.equal(parseState({ version: 1, nudgedAt: now }).nudgedAt, now);
  assert.equal(parseState({ version: 1, nudgedAt: 'soon' }).nudgedAt, null);
});

test('setup checks agents where the desktop says projects and the chosen folder live', async () => {
  const asked = [];
  const source = {
    kind: 'local',
    desktop: { get: async () => ({}) },
    projects: async () => [
      { id: 'a', name: 'a', folder: 'C:\\a', archived: false, place: { kind: 'local' } },
      { id: 'b', name: 'b', folder: '\\\\wsl.localhost\\Ubuntu-22.04\\b', archived: false, place: { kind: 'wsl', distro: 'Ubuntu-22.04' } },
      // The daemon names the place; the folder's spelling does not decide it.
      { id: 'c', name: 'c', folder: '/srv/app', archived: false, place: { kind: 'wsl', distro: 'Debian' } },
      { id: 'd', name: 'd', folder: '/home/dev/app', archived: false, place: { kind: 'ssh', machine_id: 't1', machine: 'vm', folder: '/home/dev/app' } },
      { id: 'e', name: 'e', folder: '\\\\wsl$\\Old\\e', archived: true, place: { kind: 'wsl', distro: 'Old' } },
      { id: 'f', name: 'f', folder: 'C:\\f', archived: false },
    ],
    command: async (request) => {
      asked.push(request);
      if (request.folder === 'C:\\boom') throw new Error('no answer');
      const place = request.folder.startsWith('/') ? { kind: 'wsl', distro: 'kali-linux' } : { kind: 'local' };
      return { type: 'folder_place', folder: request.folder, place };
    },
  };
  const backend = desktopBackend(source);
  // The place of the most recent project comes first, this computer included; SSH and archived projects are not checked here.
  assert.deepEqual(await backend.projectPlaces(), [null, 'Ubuntu-22.04', 'Debian']);
  assert.equal(await backend.distroOf('/home/kali/shop'), 'kali-linux');
  assert.equal(await backend.distroOf('C:\\code'), null);
  assert.equal(await backend.distroOf('C:\\boom'), null);
  assert.deepEqual(asked.map((r) => r.type), ['folder_place', 'folder_place', 'folder_place']);
});

test('a missing agent in a WSL distro names it', () => {
  const codexMissing = provider('codex', 'Codex', [step('installed', 'todo', { note: 'Not installed in WSL: Ubuntu-22.04', command: 'npm install -g @openai/codex' })]);
  assert.equal(verdict({ ...codexMissing, distro: 'Ubuntu-22.04' }).label, 'Not installed in WSL: Ubuntu-22.04');
  assert.equal(verdict(codexMissing).label, 'Not installed');
  const broken = { ...codexMissing, distro: 'Ubuntu', steps: codexMissing.steps.map((s) => (s.id === 'installed' ? { ...s, missing: 'Needs reinstalling.' } : s)) };
  assert.deepEqual([verdict(broken).label, verdict(broken).canStart], ['Needs reinstalling', false]);
});

test('saved progress is validated: unknown steps, agents and shapes are dropped', () => {
  assert.equal(parseState(null), null);
  assert.equal(parseState({ version: 2 }), null);
  assert.equal(parseState([1]), null);
  const s = parseState({ version: 1, step: 'nope', selected: ['claude', 'evil;rm', 'cli:aider', 'claude'], project: { folder: 'C:\\code\\shop' }, skipped: ['phone', 'x'], finished: 'yes', dismissed: ['phone', 3] });
  assert.equal(s.step, 'agents');
  assert.deepEqual(s.selected, ['claude', 'cli:aider']);
  assert.deepEqual(s.project, { folder: 'C:\\code\\shop', name: 'shop' });
  assert.deepEqual(s.skipped, ['phone']);
  assert.equal(s.finished, false);
  assert.deepEqual(s.dismissed, ['phone']);
});

test('only a real check counts as done: unknown is said as not checked, never as ready', () => {
  assert.deepEqual([verdict(claudeReady).label, verdict(claudeReady).canStart], ['Ready', true]);
  assert.deepEqual([verdict(claudeNoHook).label, verdict(claudeNoHook).canStart], ['Can chat, 1 step left', true]);
  assert.deepEqual([verdict(codexSignedOut).label, verdict(codexSignedOut).canStart], ['Sign-in needed', false]);
  assert.deepEqual([verdict(agyMissing).label, verdict(agyMissing).canStart], ['Not installed', false]);
  const oc = verdict(opencodeInstalled);
  assert.equal(oc.label, 'Installed, sign-in not checked');
  assert.equal(oc.tone, 'unknown');
  assert.equal(oc.unchecked.length, 1);
  // Optional extras and "first session" are not setup steps.
  assert.deepEqual(verdict(claudeReady).missing, []);
  assert.deepEqual(terminalVerdict({ id: 'aider', name: 'Aider', binary: 'aider', installed: true }).label, 'Installed, sign-in not checked');
});

test('installed agents are pre-selected; OpenCode is not listed twice as a terminal agent', () => {
  const terminal = [{ id: 'opencode', name: 'OpenCode', binary: 'opencode', installed: true }, { id: 'aider', name: 'Aider', binary: 'aider', installed: true }, { id: 'goose', name: 'Goose', binary: 'goose', installed: false }];
  const listed = listedTerminalAgents(terminal);
  assert.deepEqual(listed.map((t) => t.id), ['aider']);
  assert.deepEqual(detectedSelection([agyMissing, codexSignedOut, claudeReady, opencodeInstalled], listed), ['claude', 'codex', 'opencode', 'cli:aider']);
});

test('the first chat opens with the first selected agent that can start, under the id the message box uses', () => {
  const verdicts = { claude: verdict(claudeReady), codex: verdict(codexSignedOut), 'cli:aider': terminalVerdict({ id: 'aider', name: 'Aider', binary: 'aider', installed: true }) };
  assert.equal(firstChatAgent(['codex', 'claude'], verdicts), 'claude');
  assert.equal(firstChatAgent(['codex'], verdicts), null);
  assert.equal(firstChatAgent(['codex', 'cli:aider'], verdicts), 'cli:aider');
  assert.equal(composerAgent('claude'), 'claude-code');
  assert.equal(composerAgent('opencode'), 'opencode');
  assert.equal(composerAgent('cli:aider'), 'generic-cli:aider');
  assert.equal(agentKeyOf('claude-code'), 'claude');
  assert.equal(agentKeyOf('agy'), 'antigravity');
  assert.equal(agentKeyOf('generic-cli'), null);
});

test('the Home checklist lists skipped or unfinished items from live checks and clears itself', () => {
  const state = { ...freshState(), finished: true, selected: ['claude', 'codex', 'opencode'], skipped: ['project', 'phone'] };
  const base = { mode: 'returning', state, providers: [claudeNoHook, codexSignedOut, opencodeInstalled], trustChosen: false, usedAgents: [], hasChats: false, notificationsOn: false, phone: { signedIn: false, email: null, access: false, devices: 0 } };
  const items = checklistItems(base);
  assert.deepEqual(items.map((i) => i.id), ['agent:claude', 'agent:codex', 'project', 'notifications', 'phone']);
  assert.equal(items[0].detail, 'The Noyce hook is not added yet.');
  assert.equal(items[1].detail, 'Not signed in yet.');
  // A hook whose Noyce moved uses the daemon's words, not "not added yet".
  const moved = { ...claudeNoHook, steps: claudeNoHook.steps.map((s) => (s.id === 'integrated' ? { ...s, missing: 'Noyce moved since its hook was added. Set it up again.' } : s)) };
  assert.equal(checklistItems({ ...base, providers: [moved, codexSignedOut, opencodeInstalled] })[0].detail, 'Noyce moved since its hook was added. Set it up again.');
  // OpenCode's sign-in cannot be checked, so it is not listed as missing either.
  assert.ok(!items.some((i) => i.id === 'agent:opencode'));
  const done = checklistItems({ ...base, providers: [claudeReady, { ...codexSignedOut, steps: [step('installed', 'done'), step('signed_in', 'done')] }, opencodeInstalled], trustChosen: true, notificationsOn: true, phone: { signedIn: true, email: 'a@b.c', access: true, devices: 1 } });
  assert.deepEqual(done, []);
  // Not now hides one item; Hide hides the whole list.
  assert.ok(!checklistItems({ ...base, state: { ...state, dismissed: ['phone'] } }).some((i) => i.id === 'phone'));
  // Folding the list keeps every item: it stays until each is done or set aside.
  assert.equal(checklistItems({ ...base, state: { ...state, checklistCollapsed: true } }).length, checklistItems({ ...base, state }).length);
  assert.equal(parseState({ version: 1, checklistHidden: true }).checklistCollapsed, true);
});

test('an existing install only hears about agents it already uses that are blocked', () => {
  const items = checklistItems({ mode: 'existing', state: null, providers: [claudeReady, codexSignedOut, agyMissing], trustChosen: false, usedAgents: ['codex', 'antigravity'], hasChats: true, notificationsOn: false, phone: null });
  assert.deepEqual(items.map((i) => i.id), ['agent:codex']);
  // Nothing can start a chat: the existing install is asked to set up an agent.
  const none = checklistItems({ mode: 'existing', state: null, providers: [agyMissing], trustChosen: false, usedAgents: ['antigravity'], hasChats: true, notificationsOn: false, phone: null, usable: false });
  assert.deepEqual(none.map((i) => i.id), ['agents']);
  assert.deepEqual(checklistItems({ mode: 'existing', state: null, providers: [agyMissing], trustChosen: false, usedAgents: ['antigravity'], hasChats: true, notificationsOn: false, phone: null, usable: null }), []);
  assert.deepEqual(checklistItems({ mode: 'unknown', state: null, providers: [codexSignedOut], trustChosen: false, usedAgents: ['codex'], hasChats: true, notificationsOn: false, phone: null }), []);
});

test('phone setup is done only when signed in, access is on and a device has signed in', () => {
  assert.equal(phoneDone(null), false);
  assert.equal(phoneDone({ signedIn: true, email: null, access: true, devices: 0 }), false);
  assert.equal(phoneDone({ signedIn: true, email: null, access: true, devices: 2 }), true);
});

test('setup copy is plain: no em dashes, no banned words', () => {
  for (const text of STEPS.map((s) => s.label)) {
    assert.ok(!text.includes('\u2014'), text);
    assert.ok(!/coming soon|Noyce (IDE|ADE)/i.test(text), text);
    assert.equal((text.match(/\.\s/g) || []).length, 0, `one sentence: ${text}`);
  }
});

test('a step that needs the agent installed says to install first instead of offering its command', () => {
  const signIn = agyMissing.steps.find((s) => s.id === 'signed_in');
  assert.equal(afterInstallNote(agyMissing, signIn), 'Install Antigravity first, then sign in.');
  assert.equal(afterInstallNote(agyMissing, agyMissing.steps[0]), null);
  assert.equal(afterInstallNote(codexSignedOut, codexSignedOut.steps[1]), null);
  // A sign-in assumed from files an earlier install left is not shown as done.
  const leftover = provider('antigravity', 'Antigravity', [step('installed', 'todo'), step('signed_in', 'done')]);
  assert.equal(afterInstallNote(leftover, leftover.steps[1]), 'Install Antigravity first, then sign in.');
});
