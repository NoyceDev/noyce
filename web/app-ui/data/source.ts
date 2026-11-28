// The one data interface every screen uses. Two implementations read it:
// LocalSource (desktop daemon: Electron and the local browser console) and
// AccountSource (cloud snapshot plus encrypted Remote: website and phone app).
// Screens never call an API directly, so desktop, web and phone cannot drift apart.

export type Agent = 'claude-code' | 'codex' | 'antigravity' | string;
export type ChatState = 'running' | 'waiting' | 'idle';
export type Trust = 'exact' | 'api' | 'estimated' | 'unknown';

export interface Chat {
  id: string;
  title: string;
  agent: Agent;
  model?: string;
  project: string;
  state: ChatState;
  lastAt: string;
  subagents: Chat[];
  costUsd?: number;
  costBasis?: Trust;
}

export interface LimitWindow {
  label: string;
  leftPct: number | null;
  resetsAt: string | null;
  runsOutAt: string | null;
  basis: Trust;
  stale: boolean;
}

export interface ProviderLimits {
  provider: Agent;
  name: string;
  plan: string | null;
  headline: LimitWindow | null;
  windows: LimitWindow[];
  /** Plain reason when limits are not tracked, e.g. "Limits are off". */
  note: string | null;
}

export interface Today {
  tokens: number;
  costUsd: number;
  basis: Trust;
}

export interface Source {
  /** "local" on the desktop, "account" on the website and phone. */
  readonly kind: 'local' | 'account';
  chats(): Promise<Chat[]>;
  limits(): Promise<ProviderLimits[]>;
  today(): Promise<Today>;
  /** Display name for the greeting, or null when unknown. */
  userName(): Promise<string | null>;
}

const NOT_A_PROJECT = /^(scratch-|agent-a[0-9a-f]{6,}|Temporary folders$|Codex chats$|unknown$)/i;

/** Scratch, temp and per-agent folders are hidden from the project tree by default. */
export function isHiddenProject(name: string): boolean {
  return NOT_A_PROJECT.test(name);
}
