// Where a new chat runs and which folder it starts in, kept in step (issue #711). The daemon says
// where each project's folder lives (Rust: noyce_core::place, ssh_remote::project_rows); this file
// only keeps the Home screen's target and folder from disagreeing.
import type { Machine } from './machines';
import type { Project } from './source';
import { isHiddenProject } from './source';

/** Where a project's folder lives, as the daemon reports it. */
export type Place =
  | { kind: 'local' }
  | { kind: 'wsl'; distro: string }
  | { kind: 'ssh'; machine_id: string; machine: string; folder: string; workspace?: string };

/** Where a new chat runs: this computer, a WSL distribution on it, or a saved SSH machine. */
export interface Target {
  distro: string | null;
  label: string;
  /** An SSH target: its project folder there, and the agents its last Test found (null until the
   * machine list is read, so nothing says "no agent found" before it is known). */
  ssh?: { id: string; address?: string | null; folder: string; agents: string[] | null; signedOut?: string[] };
}

/** A WSL distribution as `wsl_distros` lists it. `running` is absent from older desktops. */
export interface Distro { name: string; label: string; running?: boolean }

export const THIS_COMPUTER: Target = { distro: null, label: 'This computer' };

/** One row of `GET /api/v1/projects` or the Remote `projects` reply. */
export interface ProjectRow { id: string; name: string; repo_root?: string; last_active?: string | null; archived?: boolean; place?: Place | null }

/** The projects a new chat can start in, newest first: folders on this computer and in WSL, and
 * folders on SSH machines (which have no local folder; theirs comes with their place). */
export function projectsFromRows(rows: readonly ProjectRow[]): Project[] {
  return rows
    .map((p) => ({ p, folder: p.repo_root || (p.place?.kind === 'ssh' ? p.place.folder : '') }))
    .filter(({ p, folder }) => folder && !isHiddenProject(p.name))
    .sort((a, b) => (Date.parse(b.p.last_active || '') || 0) - (Date.parse(a.p.last_active || '') || 0))
    .map(({ p, folder }) => ({ id: p.id, name: p.name, folder, archived: Boolean(p.archived), ...(p.place ? { place: p.place } : {}) }));
}

/**
 * The place of a folder, as the daemon named it: in the project list, or for a folder picked by
 * browsing or from an old link through `folder_place` (Home asks). A folder it has not named (an
 * older desktop) counts as this computer's.
 */
export function placeOf(project: { folder: string; place?: Place | null }): Place {
  return project.place ?? { kind: 'local' };
}

/** The name a folder's project trust is kept under: the folder itself, or for a folder on an SSH
 * machine its `ssh://` workspace, as that machine's chats record it. */
export function trustFolder(project: { folder: string; place?: Place | null }): string {
  const place = placeOf(project);
  return place.kind === 'ssh' && place.workspace ? place.workspace : project.folder;
}

/** True for a folder that lives on another computer, which only that machine can open. */
export function isRemoteProject(project: { folder: string; place?: Place | null }): boolean {
  return placeOf(project).kind === 'ssh';
}

/** The listed project for a folder on this computer or in WSL (setup's first project): a folder on
 * an SSH machine can have the same path, but it is that machine's. */
export function projectHere<T extends { folder: string; place?: Place | null }>(projects: readonly T[], folder: string): T | undefined {
  return projects.find((p) => p.folder === folder && !isRemoteProject(p));
}

function placeKey(place: Place): string {
  if (place.kind === 'wsl') return `wsl:${place.distro.toLowerCase()}`;
  if (place.kind === 'ssh') return `ssh:${place.machine_id}`;
  return 'local';
}

/** The place a target runs in. */
function placeOfTarget(target: Target): Place {
  if (target.ssh) return { kind: 'ssh', machine_id: target.ssh.id, machine: target.label, folder: target.ssh.folder };
  if (target.distro) return { kind: 'wsl', distro: target.distro };
  return { kind: 'local' };
}

/** True when the folder lives where the target runs. */
export function belongsTo(project: { folder: string; place?: Place | null }, target: Target): boolean {
  return placeKey(placeOf(project)) === placeKey(placeOfTarget(target));
}

/** The recent folders that live where the target runs. */
export function foldersFor<T extends { folder: string; place?: Place | null }>(projects: readonly T[], target: Target): T[] {
  return projects.filter((p) => belongsTo(p, target));
}

function findDistro(distros: readonly Distro[] | null, name: string): Distro | undefined {
  return distros?.find((d) => d.name.toLowerCase() === name.toLowerCase());
}

function findMachine(machines: readonly Machine[] | null, id: string): Machine | undefined {
  return machines?.find((m) => m.kind === 'ssh' && m.id === id);
}

/** A folder as one key: either slash, no trailing one, and any case on Windows. */
function folderKey(folder: string): string {
  const key = folder.replace(/\\/g, '/').replace(/\/+$/, '');
  return /^([a-z]:|\/\/)/i.test(key) ? key.toLowerCase() : key;
}

/**
 * The folder sheet's recent folders: one row per folder, scratch, temp and agent folders left out,
 * at most `limit`. Where two rows share a name, each gets the parent folders that tell them apart.
 */
export function recentFolders<T extends { folder: string; name: string; archived?: boolean }>(projects: readonly T[], limit = 8): { project: T; hint: string }[] {
  const seen = new Set<string>();
  const kept: T[] = [];
  for (const p of projects) {
    const key = folderKey(p.folder);
    if (p.archived || isHiddenProject(p.name) || seen.has(key)) continue;
    seen.add(key);
    kept.push(p);
    if (kept.length === limit) break;
  }
  const parents = (p: T) => p.folder.split(/[\\/]/).filter(Boolean).slice(0, -1);
  return kept.map((p) => {
    const twins = kept.filter((o) => o !== p && o.name.toLowerCase() === p.name.toLowerCase());
    if (twins.length === 0) return { project: p, hint: '' };
    const mine = parents(p);
    for (let n = 1; n <= mine.length; n++) {
      const hint = mine.slice(-n).join('/');
      if (twins.every((o) => parents(o).slice(-n).join('/') !== hint)) return { project: p, hint };
    }
    return { project: p, hint: mine.join('/') };
  });
}

/** The target a place runs in, whether or not it can take a chat now. What a machine has is
 * known only once its list is read and it can take a chat (null otherwise, never "none"). */
function targetOf(place: Place, distros: readonly Distro[] | null, machines: readonly Machine[] | null): Target {
  if (place.kind === 'local') return THIS_COMPUTER;
  if (place.kind === 'wsl') {
    const found = findDistro(distros, place.distro);
    return found ? { distro: found.name, label: found.label } : { distro: place.distro, label: `WSL: ${place.distro}` };
  }
  const found = findMachine(machines, place.machine_id);
  if (!found) return { distro: null, label: place.machine, ssh: { id: place.machine_id, folder: place.folder, agents: null } };
  return { distro: null, label: found.name, ssh: { id: found.id, address: found.address, folder: found.folder || '', agents: found.blocked ? null : found.agents, signedOut: found.signedOut } };
}

/**
 * Why a new chat cannot start where the target runs, in words; null when it can. A distro that is
 * not registered (or WSL is off) cannot, nor can an SSH machine that was removed or that the
 * daemon says cannot start one now (ssh_remote.rs launch_view). A stopped distro can: the
 * launch starts it. A list not read yet (null) never counts against it.
 */
export function placeBlock(target: Target, distros: readonly Distro[] | null, machines: readonly Machine[] | null): string | null {
  const other = 'To run somewhere else, choose another place in the folder menu.';
  if (target.ssh) {
    if (!machines) return null;
    const found = findMachine(machines, target.ssh.id);
    if (!found) return `New chats cannot start on ${target.label}: it was removed from Settings, Machines. ${other}`;
    return found.blocked ? `New chats cannot start on ${found.name} now. ${found.blocked} ${other}` : null;
  }
  if (target.distro && distros && !findDistro(distros, target.distro)) {
    return `New chats cannot start in ${target.label}: that distribution is not installed on this computer, or WSL is off. ${other}`;
  }
  return null;
}

/** The target for a place, or null when the place cannot take a chat now (see placeBlock). */
export function targetFor(place: Place, distros: readonly Distro[] | null, machines: readonly Machine[] | null): Target | null {
  const target = targetOf(place, distros, machines);
  return placeBlock(target, distros, machines) ? null : target;
}

/** The distro the target runs in when it is registered but not running now; null otherwise. */
export function stoppedDistro(target: Target, distros: readonly Distro[] | null): string | null {
  if (!target.distro || !distros) return null;
  const found = distros.find((d) => d.name.toLowerCase() === target.distro?.toLowerCase());
  return found && found.running === false ? found.label : null;
}

/** Home's choice of where to run and which folder, and whether the person chose either (here,
 * or by asking for a new chat in a project): a choice is kept even when its place cannot take a
 * chat now, and the reason is shown instead. */
export interface NewChatPlace { target: Target; folder: Project | null; touched: boolean }

/** A place that cannot take a chat gives way to this computer and its newest folder. */
function onThisComputer(projects: readonly Project[], touched: boolean): NewChatPlace {
  return { target: THIS_COMPUTER, folder: foldersFor(projects, THIS_COMPUTER)[0] ?? null, touched };
}

/** The starting choice: a folder (given, or the newest project) and the place it belongs to. */
export function seedPlace(folder: Project | null, distros: readonly Distro[] | null = null, machines: readonly Machine[] | null = null, projects: readonly Project[] = []): NewChatPlace {
  if (!folder) return { target: THIS_COMPUTER, folder: null, touched: false };
  const target = targetFor(placeOf(folder), distros, machines);
  return target ? { target, folder, touched: false } : onThisComputer(projects, false);
}

function sameTarget(a: Target, b: Target): boolean {
  return a.distro === b.distro && a.label === b.label && a.ssh?.id === b.ssh?.id && a.ssh?.folder === b.ssh?.folder
    && JSON.stringify(a.ssh?.agents) === JSON.stringify(b.ssh?.agents);
}

/** The distros or machines were read: a machine's agents and folder are filled in from its last
 * Test. Only the automatic pick (the newest project) gives way to this computer and its newest
 * folder when its place cannot take a chat; a chosen place stays, and Home says why it cannot. */
export function settlePlace(state: NewChatPlace, distros: readonly Distro[] | null, machines: readonly Machine[] | null, projects: readonly Project[] = []): NewChatPlace {
  const place = placeOfTarget(state.target);
  if (place.kind === 'local') return state;
  const target = targetOf(place, distros, machines);
  if (!state.touched && placeBlock(target, distros, machines)) return onThisComputer(projects, false);
  return sameTarget(target, state.target) ? state : { ...state, target };
}

/** The person picked a folder: the target follows it to where the folder lives, even a place
 * that cannot take a chat now (Home says why and holds the send). */
export function pickFolder(state: NewChatPlace, folder: Project, distros: readonly Distro[] | null, machines: readonly Machine[] | null): NewChatPlace {
  const target = belongsTo(folder, state.target) ? state.target : targetOf(placeOf(folder), distros, machines);
  return { target, folder, touched: true };
}

/** The person chose where to run: a folder from elsewhere gives way to the newest folder there. */
export function pickTarget(state: NewChatPlace, target: Target, projects: readonly Project[]): NewChatPlace {
  const folder = state.folder && belongsTo(state.folder, target) ? state.folder : foldersFor(projects, target)[0] ?? null;
  return { target, folder, touched: true };
}

/** The project list changed. Until the person chooses anything, an empty choice takes the newest
 * project and its place; after that a list change never fills in a folder from another place. */
export function projectsChanged(state: NewChatPlace, projects: readonly Project[], distros: readonly Distro[] | null, machines: readonly Machine[] | null): NewChatPlace {
  if (state.folder || state.touched || !projects[0]) return state;
  return seedPlace(projects[0], distros, machines, projects);
}

/** Where Browse folders starts: the WSL share root while a distro is chosen on this computer. Over
 * Remote it starts at the project list, because a phone may browse only inside known projects. */
export function browseStart(kind: 'local' | 'account', distro: string | null | undefined): string | undefined {
  return distro && kind === 'local' ? `\\\\wsl.localhost\\${distro}\\` : undefined;
}
