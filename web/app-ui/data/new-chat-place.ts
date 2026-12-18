// Where a new chat runs and which folder it starts in, kept in step (issue #711). The daemon says
// where each project's folder lives (Rust: noyce_core::place, ssh_remote::project_rows); this file
// only keeps the Home screen's target and folder from disagreeing.
import type { Machine } from './machines';
import type { Project } from './source';
import { isHiddenProject } from './source';
import { originOfWorkspace } from './limits-origin';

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
  ssh?: { id: string; folder: string; agents: string[] | null };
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
 * The place of a folder: the daemon's own answer when the folder came from the project list, else
 * (a folder picked by browsing, or an old link) a WSL share path belongs to that distro and anything
 * else to this computer, which is how the agent launcher routes it.
 */
export function placeOf(project: { folder: string; place?: Place | null }): Place {
  if (project.place) return project.place;
  const origin = originOfWorkspace(project.folder);
  return origin ? { kind: 'wsl', distro: origin.slice('wsl:'.length) } : { kind: 'local' };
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

/**
 * The target for a place, or null when the place cannot take a chat: a distro that is not
 * registered (or WSL is off), or an SSH machine that was removed or cannot start a chat now. A
 * stopped distro can: the launch starts it. A list not read yet (null) never counts against it.
 */
export function targetFor(place: Place, distros: readonly Distro[] | null, machines: readonly Machine[] | null): Target | null {
  if (place.kind === 'local') return THIS_COMPUTER;
  if (place.kind === 'wsl') {
    if (!distros) return { distro: place.distro, label: `WSL: ${place.distro}` };
    const found = distros.find((d) => d.name.toLowerCase() === place.distro.toLowerCase());
    return found ? { distro: found.name, label: found.label } : null;
  }
  if (!machines) return { distro: null, label: place.machine, ssh: { id: place.machine_id, folder: place.folder, agents: null } };
  const found = machines.find((m) => m.kind === 'ssh' && m.id === place.machine_id);
  if (!found || found.blocked) return null;
  return { distro: null, label: found.name, ssh: { id: found.id, folder: found.folder || '', agents: found.agents } };
}

/** The distro the target runs in when it is registered but not running now; null otherwise. */
export function stoppedDistro(target: Target, distros: readonly Distro[] | null): string | null {
  if (!target.distro || !distros) return null;
  const found = distros.find((d) => d.name.toLowerCase() === target.distro?.toLowerCase());
  return found && found.running === false ? found.label : null;
}

/** Home's choice of where to run and which folder, and whether the person has changed either. */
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

/** The distros or machines were read: a target that cannot take a chat gives way to this computer
 * and its newest folder; a machine's agents and folder are filled in from its last Test. */
export function settlePlace(state: NewChatPlace, distros: readonly Distro[] | null, machines: readonly Machine[] | null, projects: readonly Project[] = []): NewChatPlace {
  const place = placeOfTarget(state.target);
  if (place.kind === 'local') return state;
  const target = targetFor(place, distros, machines);
  if (!target) return onThisComputer(projects, state.touched);
  return sameTarget(target, state.target) ? state : { ...state, target };
}

/** The person picked a folder: the target follows it to where the folder lives. */
export function pickFolder(state: NewChatPlace, folder: Project, distros: readonly Distro[] | null, machines: readonly Machine[] | null): NewChatPlace {
  if (belongsTo(folder, state.target)) return { ...state, folder, touched: true };
  const target = targetFor(placeOf(folder), distros, machines);
  return target ? { target, folder, touched: true } : { ...state, touched: true };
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
