import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { buildInventory, chatMachine, chatMachineLine, machineName, parseInventory } from '../app-ui/data/machines.ts';

const target = (over = {}) => ({ id: 't1', host: 'devbox', user: 'dev', port: 22, cwd: '~/app', ...over });
const check = (over = {}) => ({ reachable: true, checked_at: '2026-12-16T10:00:00Z', agents: [{ id: 'claude', path: '/usr/bin/claude' }], tmux: 'tmux', git: true, folder: '/home/dev/app', folder_exists: true, git_repo: true, ...over });

const ready = { agents: ['claude-code'], blocked: null };

test('the inventory lists this computer first, then every saved machine with its status in words', () => {
  const machines = buildInventory([target(), target({ id: 't2', host: 'gpu', name: 'GPU box' }), target({ id: 't3', host: 'old' })], {
    t1: check(),
    t2: check({ reachable: false, agents: [] }),
  }, { t1: ready });
  assert.deepEqual(machines.map((m) => [m.id, m.name, m.status, m.statusText]), [
    ['local', 'This computer', 'online', 'Online'],
    ['t1', 'dev@devbox', 'online', 'Online'],
    ['t2', 'GPU box', 'offline', 'Offline'],
    ['t3', 'dev@old', 'untested', 'Not tested'],
  ]);
  assert.deepEqual(machines[1].agents, ['claude-code']);
  assert.equal(machines[1].folder, '/home/dev/app');
  assert.equal(machines[3].folder, '~/app');
});

test('a machine names the agents its last Test found not signed in (finding 19)', () => {
  const [, m] = buildInventory([target()], { t1: check() }, { t1: { agents: ['codex', 'claude-code'], signed_out: ['claude-code'], blocked: null } });
  assert.deepEqual([m.agents, m.signedOut], [['codex', 'claude-code'], ['claude-code']]);
  // An older desktop does not say: nothing is called signed out.
  const [, old] = buildInventory([target()], { t1: check() }, { t1: ready });
  assert.deepEqual(old.signedOut, []);
});

test('whether a new chat may start on a machine, and with which agents, is the daemon answer as it is', () => {
  // The daemon decides from the last Test (ssh_remote.rs launch_view); the console only shows it.
  const { machines } = parseInventory({
    targets: [target(), target({ id: 't2' })],
    checks: { t1: check(), t2: check() },
    launch: { t1: { agents: ['codex'], blocked: null }, t2: { agents: [], blocked: 'Offline at the last Test.' } },
  });
  assert.deepEqual([machines[1].agents, machines[1].blocked], [['codex'], null]);
  assert.deepEqual([machines[2].agents, machines[2].blocked], [[], 'Offline at the last Test.']);
  // A desktop too old to answer offers no agent there and says so, rather than guessing from the check.
  const [, old] = buildInventory([target()], { t1: check() });
  assert.deepEqual(old.agents, []);
  assert.match(old.blocked, /Update Noyce/);
  const [, junk] = buildInventory([target()], { t1: check() }, { t1: { agents: 'claude-code', blocked: 3 } });
  assert.deepEqual(junk.agents, []);
  assert.match(junk.blocked, /Update Noyce/);
});

test('a machine is called by its name, or by its address when it has none', () => {
  assert.equal(machineName(target({ name: '  Build server ' })), 'Build server');
  assert.equal(machineName(target({ name: '' })), 'dev@devbox');
  assert.equal(machineName(target({ port: 2200, user: null })), 'devbox:2200');
});

test('a malformed reply reads as an empty list and drops sessions it cannot place', () => {
  const empty = parseInventory({ type: 'ssh_targets' });
  assert.deepEqual(empty.machines.map((m) => m.id), ['local']);
  assert.deepEqual(empty.sessions, []);
  const parsed = parseInventory({ targets: [target()], checks: {}, sessions: [{ session_id: 'ssh-1', target_id: 't1', state: 'connected' }, { session_id: 'ssh-2', state: 'connected' }, { session_id: 'ssh-3', target_id: 't1', state: 'weird' }, null] });
  assert.deepEqual(parsed.sessions.map((s) => s.session_id), ['ssh-1']);
});

const inventory = (state) => ({
  machines: buildInventory([target({ name: 'Build server' })], { t1: check() }, { t1: ready }),
  sessions: [{ session_id: 'ssh-42', target_id: 't1', state }],
});
const remoteChat = { id: 'native-1', hostedId: 'ssh-42', agent: 'generic-cli' };

test('a local chat has no machine line; a remote chat names its machine', () => {
  assert.equal(chatMachine({ id: 'c1', agent: 'claude-code' }, inventory('connected')), null);
  const where = chatMachine(remoteChat, inventory('connected'));
  assert.equal(where.name, 'Build server');
  assert.equal(where.disconnected, false);
  assert.deepEqual(chatMachineLine(where), { text: 'Build server', title: 'Runs on Build server' });
});

test('a dropped connection reads as disconnected, which is not the same as the agent ending', () => {
  const down = chatMachine(remoteChat, inventory('disconnected'));
  assert.equal(down.disconnected, true);
  assert.equal(chatMachineLine(down).text, 'Build server, disconnected');
  assert.match(chatMachineLine(down).title, /agent may still be running/);
  assert.equal(chatMachine(remoteChat, inventory('reconnecting')).disconnected, true);
  const ended = chatMachine(remoteChat, inventory('ended'));
  assert.equal(ended.disconnected, false);
  assert.equal(chatMachineLine(ended).text, 'Build server');
  assert.equal(chatMachineLine(chatMachine(remoteChat, inventory('detached'))).text, 'Build server, detached');
});

test('before the list loads, and after its machine was removed, a remote chat still says where it ran', () => {
  assert.equal(chatMachine(remoteChat, null).name, 'SSH machine');
  assert.equal(chatMachine(remoteChat, { machines: buildInventory([], {}), sessions: [{ session_id: 'ssh-42', target_id: 'gone', state: 'ended' }] }).name, 'Removed machine');
});

test('machine administration lives in Settings, not in a chat Overview', () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8');
  const devices = read('../app-ui/shell/DeviceSection.tsx');
  assert.doesNotMatch(devices, /SshPanel|'ssh'/);
  const settings = read('../app-ui/screens/Settings.tsx');
  assert.match(settings, /'Agents', 'Machines'/);
  assert.match(read('../app-ui/screens/MachinesSettings.tsx'), /<SshPanel/);
  // The Runs on menu and the Overview read the one inventory.
  assert.match(read('../app-ui/shell/Composer.tsx'), /loadMachines\(source\)/);
  assert.match(read('../app-ui/shell/MachineRow.tsx'), /useMachines\(source/);
  assert.match(read('../app-ui/shell/Sidebar.tsx'), /useMachines\(source/);
  // Always-on SSH Remote lives on the machine card with one-time code sign-in and Turn off.
  const remoteSession = read('../app-ui/shell/RemoteSession.tsx');
  assert.match(remoteSession, /Always on from your phone/);
  assert.match(remoteSession, /ssh_always_on_plan/);
  assert.match(remoteSession, /ssh_always_on_setup/);
  assert.match(remoteSession, /ssh_always_on_finish_signin/);
  assert.match(remoteSession, /ssh_always_on_teardown/);
});

test('parseInventory preserves always_on status per SSH target', () => {
  const parsed = parseInventory({
    targets: [target()],
    checks: { t1: check() },
    always_on: {
      t1: {
        state: 'running',
        version: '2.4.1',
        service_kind: 'systemd_user',
        last_seen: '2026-12-20T12:00:00Z',
        installed_by_noyce: true,
      },
    },
  });
  assert.equal(parsed.alwaysOn.t1.state, 'running');
  assert.equal(parsed.alwaysOn.t1.version, '2.4.1');
  assert.equal(parsed.alwaysOn.t1.service_kind, 'systemd_user');
  assert.equal(parsed.alwaysOn.t1.last_seen, '2026-12-20T12:00:00Z');
});

test('Claude Code sign-in sync stays optional and warns about single-use refresh tokens', () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8');
  const signInSync = read('../app-ui/screens/SignInSync.tsx');
  assert.match(signInSync, /a\.id === 'claude-code'/);
  assert.match(signInSync, /single-use/);
  assert.match(signInSync, /claude auth login/);
  assert.match(signInSync, /claude setup-token/);
  const remoteSession = read('../app-ui/shell/RemoteSession.tsx');
  assert.match(remoteSession, /a\.id !== 'claude-code'/);
  assert.match(remoteSession, /Claude Code stays off by default/);
});
