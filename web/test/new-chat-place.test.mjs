// Issue #711: a new chat's target and folder never disagree.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const {
  THIS_COMPUTER, belongsTo, browseStart, foldersFor, isRemoteProject, pickFolder, pickTarget, placeBlock, placeOf, projectHere, projectsChanged,
  projectsFromRows, recentFolders, seedPlace, settlePlace, stoppedDistro, targetFor, trustFolder,
} = await import(new URL('../app-ui/data/new-chat-place.ts', import.meta.url));

const UNC = '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\shop';
const ssh = (id, folder, machine = id) => ({ kind: 'ssh', machine_id: id, machine, folder, workspace: `ssh://dev@${id}${folder}` });
const project = (id, folder, place) => ({ id, name: id, folder, archived: false, ...(place ? { place } : {}) });
const machine = (id, over = {}) => ({ id, kind: 'ssh', name: id, address: `dev@${id}`, folder: `/home/dev`, status: 'online', statusText: 'Online', checkedAt: null, agents: ['claude-code', 'codex'], signedOut: [], blocked: null, ...over });

const local = project('site', 'C:\\work\\site', { kind: 'local' });
const wsl = project('shop', UNC, { kind: 'wsl', distro: 'Ubuntu-22.04' });
const remote = project('api', '/home/dev/api', ssh('vm1', '/home/dev/api', 'oracle-vm'));
const distros = [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }, { name: 'Debian', label: 'WSL: Debian', running: false }];
const machines = [{ id: 'local', kind: 'local', name: 'This computer', agents: [], blocked: null }, machine('vm1', { name: 'oracle-vm' }), machine('t2', { blocked: 'Offline at the last Test.' })];

test('a folder\'s place is the daemon\'s word; a folder it has not named counts as this computer\'s', () => {
  assert.deepEqual(placeOf(wsl), { kind: 'wsl', distro: 'Ubuntu-22.04' });
  // The console never reads a place out of a path (Rust: noyce_core::place, `folder_place`).
  assert.deepEqual(placeOf({ folder: UNC }), { kind: 'local' });
  assert.deepEqual(placeOf({ folder: '/Users/a/site' }), { kind: 'local' });
  // An SSH folder looks like a local path; only its place says otherwise.
  assert.equal(placeOf(remote).kind, 'ssh');
  assert.equal(isRemoteProject(remote), true);
  assert.equal(isRemoteProject(local), false);
  assert.equal(trustFolder(remote), 'ssh://dev@vm1/home/dev/api');
  assert.equal(trustFolder(local), 'C:\\work\\site');
});

test('the project list keeps SSH folders, newest first, and drops rows with no folder', () => {
  const rows = [
    { id: 'a', name: 'site', repo_root: 'C:\\work\\site', last_active: '2026-12-01T00:00:00Z', place: { kind: 'local' } },
    { id: 'b', name: 'api', repo_root: '', last_active: '2026-12-03T00:00:00Z', place: ssh('vm1', '/home/dev/api') },
    { id: 'c', name: 'scratch', repo_root: '', last_active: '2026-12-04T00:00:00Z', place: null },
    { id: 'd', name: 'shop', repo_root: UNC, last_active: '2026-12-02T00:00:00Z' },
  ];
  assert.deepEqual(projectsFromRows(rows).map((p) => [p.id, p.folder, p.place?.kind ?? 'none']), [
    ['b', '/home/dev/api', 'ssh'], ['d', UNC, 'none'], ['a', 'C:\\work\\site', 'local'],
  ]);
});

test('each target lists only its own folders', () => {
  const all = [local, wsl, remote];
  assert.deepEqual(foldersFor(all, THIS_COMPUTER), [local]);
  assert.deepEqual(foldersFor(all, { distro: 'ubuntu-22.04', label: 'WSL: Ubuntu-22.04' }), [wsl]);
  assert.deepEqual(foldersFor(all, { distro: 'Debian', label: 'WSL: Debian' }), []);
  assert.deepEqual(foldersFor(all, { distro: null, label: 'oracle-vm', ssh: { id: 'vm1', folder: '/home/dev', agents: [] } }), [remote]);
  assert.equal(belongsTo(remote, { distro: null, label: 'x', ssh: { id: 't2', folder: '', agents: [] } }), false);
});

test('setup\'s first project is the one on this computer or in WSL, never an SSH folder with the same path (#719)', () => {
  // Setup picks folders here; a VM's /home/dev/api is another computer's folder.
  const here = project('api-here', '/home/dev/api', { kind: 'local' });
  assert.equal(projectHere([remote, here], '/home/dev/api'), here);
  assert.equal(projectHere([remote], '/home/dev/api'), undefined);
  assert.equal(projectHere([remote, wsl, local], UNC), wsl);
  assert.equal(projectHere([local], 'C:\\work\\site'), local);
});

test('the last project picks the place it lives in, for every place', () => {
  assert.deepEqual(seedPlace(local).target, THIS_COMPUTER);
  assert.deepEqual(seedPlace(wsl).target, { distro: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04' });
  // Before the machine list is read, what the machine has is not known (never "none found").
  assert.deepEqual(seedPlace(remote).target, { distro: null, label: 'oracle-vm', ssh: { id: 'vm1', folder: '/home/dev/api', agents: null } });
  assert.deepEqual(seedPlace(remote, distros, machines).target, { distro: null, label: 'oracle-vm', ssh: { id: 'vm1', address: 'dev@vm1', folder: '/home/dev', agents: ['claude-code', 'codex'], signedOut: [] } });
  assert.deepEqual(seedPlace(null), { target: THIS_COMPUTER, folder: null, touched: false });
});

test('a stopped distro keeps its folder; a missing distro or machine falls back to this computer', () => {
  const debian = project('db', '\\\\wsl.localhost\\Debian\\srv\\db', { kind: 'wsl', distro: 'Debian' });
  const kept = settlePlace(seedPlace(debian), distros, machines);
  assert.equal(kept.folder, debian);
  assert.equal(kept.target.distro, 'Debian');
  assert.equal(stoppedDistro(kept.target, distros), 'WSL: Debian');
  assert.equal(stoppedDistro(seedPlace(wsl).target, distros), null);
  // Not registered (or WSL off, or not Windows): nothing to start there.
  assert.deepEqual(settlePlace(seedPlace(wsl), [], machines), { target: THIS_COMPUTER, folder: null, touched: false });
  assert.deepEqual(settlePlace(seedPlace(wsl), [], machines, [wsl, local]), { target: THIS_COMPUTER, folder: local, touched: false });
  // A list not read yet never counts against the folder.
  assert.equal(settlePlace(seedPlace(wsl), null, null).folder, wsl);
  // A removed machine, or one that cannot take a chat now.
  assert.deepEqual(settlePlace(seedPlace(remote), distros, [machines[0]], [remote, local]), { target: THIS_COMPUTER, folder: local, touched: false });
  const blocked = project('b', '/srv/b', ssh('t2', '/srv/b'));
  assert.deepEqual(settlePlace(seedPlace(blocked), distros, machines, [blocked, wsl, local]), { target: THIS_COMPUTER, folder: local, touched: false });
  // A place the person chose (or a chat asked for in that project) stays, and says why it cannot
  // start a chat (issue #719): it never silently runs elsewhere.
  const chosen = settlePlace({ ...seedPlace(blocked), touched: true }, distros, machines, [local]);
  assert.equal(chosen.folder, blocked);
  assert.equal(chosen.target.ssh?.id, 't2');
  assert.equal(chosen.target.ssh?.agents, null);
  assert.match(placeBlock(chosen.target, distros, machines), /^New chats cannot start on t2 now\. Offline at the last Test\. /);
  const gone = settlePlace({ ...seedPlace(remote), touched: true }, distros, [machines[0]], [local]);
  assert.equal(gone.target.label, 'oracle-vm');
  assert.match(placeBlock(gone.target, distros, [machines[0]]), /removed from Settings, Machines/);
  const noDistro = settlePlace({ ...seedPlace(wsl), touched: true }, [], machines, [local]);
  assert.equal(noDistro.target.distro, 'Ubuntu-22.04');
  assert.match(placeBlock(noDistro.target, [], machines), /^New chats cannot start in WSL: Ubuntu-22\.04: that distribution is not installed/);
  // A list not read yet, a stopped distro, this computer and a machine that can: nothing to say.
  assert.equal(placeBlock(seedPlace(remote).target, distros, null), null);
  assert.equal(placeBlock(kept.target, distros, machines), null);
  assert.equal(placeBlock(THIS_COMPUTER, [], []), null);
  assert.equal(placeBlock(seedPlace(remote, distros, machines).target, distros, machines), null);
  assert.equal(targetFor({ kind: 'local' }, [], []), THIS_COMPUTER);
});

test('changing where to run brings that place\'s newest folder, never one from elsewhere', () => {
  const all = [local, wsl, remote];
  const start = seedPlace(local);
  const inWsl = pickTarget(start, { distro: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04' }, all);
  assert.equal(inWsl.folder, wsl);
  const inDebian = pickTarget(start, { distro: 'Debian', label: 'WSL: Debian' }, all);
  assert.equal(inDebian.folder, null);
  const onVm = pickTarget(start, { distro: null, label: 'oracle-vm', ssh: { id: 'vm1', folder: '/home/dev', agents: [] } }, all);
  assert.equal(onVm.folder, remote);
  // A later project-list change does not refill a folder from this computer.
  assert.equal(projectsChanged(inDebian, all, distros, machines), inDebian);
});

test('picking a folder from another place moves the target there', () => {
  const start = seedPlace(local);
  const picked = pickFolder(start, project('typed', UNC, { kind: 'wsl', distro: 'Ubuntu-22.04' }), distros, machines);
  assert.equal(picked.target.distro, 'Ubuntu-22.04');
  const toVm = pickFolder(start, remote, distros, machines);
  assert.equal(toVm.target.ssh?.id, 'vm1');
  const back = pickFolder(toVm, project('c', 'C:\\c'), distros, machines);
  assert.deepEqual(back.target, THIS_COMPUTER);
  // A folder whose place cannot take a chat is still the person's choice; Home says why it cannot.
  const gone = project('d', '\\\\wsl.localhost\\Gone\\x', { kind: 'wsl', distro: 'Gone' });
  const kept = pickFolder(start, gone, distros, machines);
  assert.equal(kept.folder, gone);
  assert.deepEqual(kept.target, { distro: 'Gone', label: 'WSL: Gone' });
  assert.notEqual(placeBlock(kept.target, distros, machines), null);
});

test('before anything is chosen, the newest project fills in with its place', () => {
  const empty = seedPlace(null);
  const filled = projectsChanged(empty, [remote, local], distros, machines);
  assert.equal(filled.folder, remote);
  assert.equal(filled.target.ssh?.id, 'vm1');
  assert.equal(projectsChanged(empty, [], distros, machines), empty);
});

test('the newest project on a machine that cannot take a chat gives way to the newest folder here', () => {
  const blocked = project('b', '/srv/b', ssh('t2', '/srv/b'));
  assert.deepEqual(projectsChanged(seedPlace(null), [blocked, local], distros, machines), { target: THIS_COMPUTER, folder: local, touched: false });
  assert.deepEqual(seedPlace(blocked, distros, machines, [blocked, wsl]), { target: THIS_COMPUTER, folder: null, touched: false });
  // Nothing chosen yet: a folder here that shows up later still fills in.
  const later = projectsChanged(seedPlace(blocked, distros, machines, [blocked]), [blocked, local], distros, machines);
  assert.equal(later.folder, local);
});

// Live test: the folder sheet listed "repo" twice with nothing to tell them apart, and temp folders.

const folderRow = (folder, archived = false) => ({ folder, name: folder.split(/[\\/]/).filter(Boolean).pop(), archived });
const rows = (list) => recentFolders(list).map(({ project, hint }) => [project.folder, hint]);

test('one row per folder, whichever slash or Windows case it was written with', () => {
  assert.deepEqual(rows([folderRow('C:\\code\\noyce'), folderRow('c:/code/noyce/'), folderRow('/home/u/app'), folderRow('/home/u/app')]), [
    ['C:\\code\\noyce', ''], ['/home/u/app', ''],
  ]);
  // Linux folders differing in case are different folders.
  assert.equal(recentFolders([folderRow('/home/u/App'), folderRow('/home/u/app')]).length, 2);
});

test('folders sharing a name get the parent folders that tell them apart', () => {
  assert.deepEqual(rows([folderRow('/home/u/work/repo'), folderRow('/home/u/play/repo'), folderRow('/srv/x/work/repo'), folderRow('/home/u/noyce')]), [
    ['/home/u/work/repo', 'u/work'], ['/home/u/play/repo', 'play'], ['/srv/x/work/repo', 'x/work'], ['/home/u/noyce', ''],
  ]);
});

test('scratch, temp, agent and archived folders are left out, and at most eight are kept', () => {
  const temp = ['C:\\Users\\u\\antigravity-3f9a2c1b7d', '/tmp/codex-cwd', '/home/u/scratch-1', '/home/u/agent-a1b2c3d4'].map((f) => folderRow(f));
  assert.deepEqual(rows([...temp, folderRow('/home/u/old', true), folderRow('/home/u/antigravity-cli')]), [['/home/u/antigravity-cli', '']]);
  assert.equal(recentFolders(Array.from({ length: 12 }, (_, i) => folderRow(`/home/u/p${i}`))).length, 8);
});

test('Browse starts at the WSL share root on this computer and at the project list over Remote', () => {
  assert.equal(browseStart('local', 'Ubuntu-22.04'), '\\\\wsl.localhost\\Ubuntu-22.04\\');
  assert.equal(browseStart('local', null), undefined);
  // A phone may browse only inside known projects; the distro root is refused there.
  assert.equal(browseStart('account', 'Ubuntu-22.04'), undefined);
});
