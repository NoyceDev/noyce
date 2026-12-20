// One list of the machines agents can run on: this computer and the saved SSH targets with what
// their last Test found. The new-chat Runs on menu, a chat's Overview, the chat list and
// Settings > Machines all read it, so a machine reads the same everywhere. Rust owns the data
// (ssh.rs, ssh_remote.rs); this file only shapes it for display.
import type { Source } from './source';

export interface SshTarget { id: string; host: string; user?: string | null; port?: number | null; cwd: string; name?: string | null }
export interface SshCheck {
  reachable: boolean;
  checked_at: string;
  agents: { id: string; path: string; signed_in?: 'yes' | 'no' | 'timeout' }[];
  /** Every agent Noyce can run there, with its setup state and the commands to run on that machine. */
  setup?: AgentSetupRow[];
  tmux?: string | null;
  git: boolean;
  folder?: string | null;
  folder_exists: boolean;
  git_repo: boolean;
  system?: string | null;
  error_code?: string | null;
  error?: string | null;
}
export type AgentSetupState = 'ready' | 'sign_in_required' | 'not_checked' | 'not_installed' | 'error';
export interface AgentSetupRow { cli: string; name: string; state: AgentSetupState; install: string; sign_in: string; status_check?: string | null }
export type AlwaysOnRunState = 'not_configured' | 'awaiting_sign_in' | 'running' | 'stopped' | 'error';
export type AlwaysOnServiceKind = 'systemd_user' | 'launchd' | 'windows_scheduled_task' | 'tmux_fallback';
export interface AlwaysOnStatus {
  state: AlwaysOnRunState;
  platform?: 'linux' | 'macos' | 'windows' | null;
  version?: string | null;
  desktop_id?: string | null;
  service_kind?: AlwaysOnServiceKind | null;
  service_active?: boolean;
  daemon_running?: boolean;
  signed_in?: boolean;
  enrolled?: boolean;
  linger_enabled?: boolean;
  installed_by_noyce?: boolean;
  install_path?: string | null;
  last_seen?: string | null;
  checked_at?: string | null;
  sign_in_url?: string | null;
  note?: string | null;
  error?: string | null;
}
export interface AlwaysOnStep { id: string; title: string; detail: string }
export interface AlwaysOnPlan {
  version: string;
  platform: 'linux' | 'macos' | 'windows';
  arch: 'x86_64' | 'aarch64';
  install_method: 'release_archive' | 'npm';
  already_installed: boolean;
  service_kind: AlwaysOnServiceKind;
  service_note?: string | null;
  already_signed_in: boolean;
  include_sign_in_sync: boolean;
  steps: AlwaysOnStep[];
}
export interface AlwaysOnSignInSyncInfo {
  enabled: boolean;
  read_only: boolean;
  machine_on: boolean;
  agents?: { id: string; name: string; on: boolean; available: boolean }[];
}

export const SERVICE_KIND_LABEL: Record<AlwaysOnServiceKind, string> = {
  systemd_user: 'systemd user service',
  launchd: 'launchd agent',
  windows_scheduled_task: 'Windows scheduled task',
  tmux_fallback: 'tmux session',
};

export interface SshTunnel { id: string; target_id: string; host: string; local_port: number; remote_port: number; status: 'active' | 'stale' }
/** Connection state of a chat whose agent runs on an SSH target. */
export type RemoteState = 'connected' | 'reconnecting' | 'detached' | 'disconnected' | 'ended';
/** Which machine a remote chat runs on, as `ssh_targets` lists it. */
export interface RemoteSessionSummary { session_id: string; target_id: string; state: RemoteState }

/**
 * Agents Noyce can start on a remote host, by the CLI the check finds there (same list as
 * AGENTS in ssh_remote.rs). `resume` says whether End can be undone with Resume.
 */
export const REMOTE_AGENTS: { agent: string; cli: string; name: string; resume: boolean }[] = [
  { agent: 'claude-code', cli: 'claude', name: 'Claude Code', resume: true },
  { agent: 'codex', cli: 'codex', name: 'Codex', resume: true },
  { agent: 'antigravity', cli: 'agy', name: 'Antigravity', resume: false },
  { agent: 'opencode', cli: 'opencode', name: 'OpenCode', resume: false },
  { agent: 'generic-cli:aider', cli: 'aider', name: 'Aider', resume: false },
  { agent: 'generic-cli:goose', cli: 'goose', name: 'Goose', resume: false },
  { agent: 'generic-cli:cline', cli: 'cline', name: 'Cline', resume: false },
  { agent: 'generic-cli:gemini', cli: 'gemini', name: 'Gemini CLI', resume: false },
];

/** A chat whose agent runs on an SSH target (ids made by ssh_remote.rs). */
export function isRemoteChat(chat: { id: string; hostedId?: string; agent: string }): boolean {
  return chat.agent === 'generic-cli' && /^ssh-\d+$/.test(chat.hostedId || chat.id);
}

/** Tells open terminal panes that an SSH chat is attached again, so a pane that failed while it was
 * detached connects without another tap. */
export function announceSshAttached(sessionId: string): void {
  window.dispatchEvent(new CustomEvent(SSH_ATTACHED, { detail: sessionId }));
}

/** The window event [`announceSshAttached`] sends; its detail is the chat's session id. */
export const SSH_ATTACHED = 'noyce:ssh-attached';

/** The address of a target: user@host, with the port when it is not 22. */
export function targetLabel(t: SshTarget): string {
  const who = t.user ? `${t.user}@${t.host}` : t.host;
  return t.port && t.port !== 22 ? `${who}:${t.port}` : who;
}

/** What a target is called: the name the person gave it, otherwise its address. */
export function machineName(t: SshTarget): string {
  return t.name?.trim() || targetLabel(t);
}

/**
 * Whether a new chat may start on a target, as the daemon decided from its last Test
 * (ssh_remote.rs launch_view): the agents it can start there and otherwise why not.
 */
export interface SshLaunch { agents: string[]; signedOut: string[]; blocked: string | null }

/** What a desktop too old to decide says: no agent is offered there, and why. */
const UNDECIDED: SshLaunch = { agents: [], signedOut: [], blocked: 'Update Noyce on the computer it runs on to start chats on this machine.' };

function launchOf(value: unknown): SshLaunch {
  const v = value as (Partial<SshLaunch> & { signed_out?: unknown }) | null | undefined;
  if (!v || !Array.isArray(v.agents) || !v.agents.every((a) => typeof a === 'string') || !(v.blocked === null || typeof v.blocked === 'string')) return UNDECIDED;
  // Agents whose sign-in check failed there; an older desktop does not say.
  const signedOut = Array.isArray(v.signed_out) ? v.signed_out.filter((a): a is string => typeof a === 'string') : [];
  return { agents: v.agents, signedOut, blocked: v.blocked };
}

export type MachineStatus = 'online' | 'offline' | 'untested';
export const STATUS_TEXT: Record<MachineStatus, string> = { online: 'Online', offline: 'Offline', untested: 'Not tested' };

export function machineStatus(check: SshCheck | undefined): MachineStatus {
  return !check ? 'untested' : check.reachable ? 'online' : 'offline';
}

export const LOCAL_MACHINE_ID = 'local';

export interface Machine {
  /** `local` for this computer, otherwise the SSH target id. */
  id: string;
  kind: 'local' | 'ssh';
  name: string;
  /** user@host[:port] for an SSH target. */
  address: string | null;
  /** The project folder agents start in there (with ~ expanded once tested). */
  folder: string | null;
  status: MachineStatus;
  statusText: string;
  checkedAt: string | null;
  /** Agents a new chat can start there, signed-in ones first. Empty for this computer, which has its own agent list. */
  agents: string[];
  /** Agents found there that its last Test found not signed in. */
  signedOut: string[];
  /** Why a new chat cannot start there; null when it can. */
  blocked: string | null;
  target?: SshTarget;
  check?: SshCheck;
}

export interface MachineInventory {
  machines: Machine[];
  sessions: RemoteSessionSummary[];
  tunnels: SshTunnel[];
}

export function localMachine(): Machine {
  return { id: LOCAL_MACHINE_ID, kind: 'local', name: 'This computer', address: null, folder: null, status: 'online', statusText: STATUS_TEXT.online, checkedAt: null, agents: [], signedOut: [], blocked: null };
}

/** This computer first, then the saved SSH targets in the order they were added. */
export function buildInventory(targets: SshTarget[], checks: Record<string, SshCheck>, launch: Record<string, unknown> = {}): Machine[] {
  return [localMachine(), ...targets.map((t): Machine => {
    const check = checks[t.id];
    const status = machineStatus(check);
    const { agents, signedOut, blocked } = launchOf(launch[t.id]);
    return {
      id: t.id,
      kind: 'ssh',
      name: machineName(t),
      address: targetLabel(t),
      folder: check?.folder || t.cwd,
      status,
      statusText: STATUS_TEXT[status],
      checkedAt: check?.checked_at ?? null,
      agents,
      signedOut,
      blocked,
      target: t,
      check,
    };
  })];
}

const STATES = new Set<RemoteState>(['connected', 'reconnecting', 'detached', 'disconnected', 'ended']);

/** Reads an `ssh_targets` reply; anything malformed becomes an empty list, not a crash. */
export function parseInventory(reply: Record<string, unknown>): MachineInventory & { targets: SshTarget[]; checks: Record<string, SshCheck>; alwaysOn: Record<string, AlwaysOnStatus> } {
  const targets = Array.isArray(reply.targets) ? reply.targets as SshTarget[] : [];
  const checks = reply.checks && typeof reply.checks === 'object' ? reply.checks as Record<string, SshCheck> : {};
  const alwaysOn = reply.always_on && typeof reply.always_on === 'object' ? reply.always_on as Record<string, AlwaysOnStatus> : {};
  const tunnels = Array.isArray(reply.tunnels) ? reply.tunnels as SshTunnel[] : [];
  const launch = reply.launch && typeof reply.launch === 'object' ? reply.launch as Record<string, unknown> : {};
  const sessions = (Array.isArray(reply.sessions) ? reply.sessions : [])
    .filter((s): s is RemoteSessionSummary => Boolean(s) && typeof s.session_id === 'string' && typeof s.target_id === 'string' && STATES.has(s.state));
  return { targets, checks, alwaysOn, tunnels, sessions, machines: buildInventory(targets, checks, launch) };
}

export async function loadMachines(source: Pick<Source, 'command'>): Promise<ReturnType<typeof parseInventory>> {
  return parseInventory(await source.command({ type: 'ssh_targets' }, 'ssh_targets', 10000));
}

export interface ChatMachine {
  name: string;
  /** How the chat's connection to that machine stands; `unknown` when Noyce has no record. */
  connection: RemoteState | 'unknown';
  /** True when the link to the machine is down, which is not the same as the agent having stopped. */
  disconnected: boolean;
  /** The connection in words, empty when there is nothing to add to the name. */
  note: string;
}

const CONNECTION_NOTE: Record<RemoteState | 'unknown', string> = {
  connected: '',
  ended: '',
  reconnecting: 'Reconnecting',
  detached: 'Detached',
  disconnected: 'Disconnected',
  unknown: '',
};

/** Where a chat runs: null for a chat on this computer, otherwise its machine and connection. */
export function chatMachine(chat: { id: string; hostedId?: string; agent: string }, inventory: Pick<MachineInventory, 'machines' | 'sessions'> | null): ChatMachine | null {
  if (!isRemoteChat(chat)) return null;
  const id = chat.hostedId || chat.id;
  const session = inventory?.sessions.find((s) => s.session_id === id || s.session_id === chat.id);
  const machine = session ? inventory?.machines.find((m) => m.id === session.target_id) : undefined;
  const connection = session?.state ?? 'unknown';
  const name = machine?.name ?? (inventory && session ? 'Removed machine' : 'SSH machine');
  return { name, connection, disconnected: connection === 'disconnected' || connection === 'reconnecting', note: CONNECTION_NOTE[connection] };
}

/** The line under a remote chat's title in the chat list, and its tooltip. */
export function chatMachineLine(m: ChatMachine): { text: string; title: string } {
  const text = m.note ? `${m.name}, ${m.note.toLowerCase()}` : m.name;
  const title = m.disconnected
    ? `Runs on ${m.name}. The connection is down; the agent may still be running there.`
    : m.connection === 'detached' ? `Runs on ${m.name}. Detached: the agent keeps running there.`
      : `Runs on ${m.name}`;
  return { text, title };
}
