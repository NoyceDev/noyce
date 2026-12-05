// Project trust: one setting per project folder that decides whether agents ask before they
// edit files or run commands there. The desktop keeps it (`project_trust` commands); this file
// holds the words and the reply handling every screen shares, so phone, web and desktop agree.

export type TrustLevel = 'ask' | 'edits' | 'full';

export interface TrustOption {
  level: TrustLevel;
  title: string;
  description: string;
  /** Shown beside the title: why this one is suggested. */
  recommended?: string;
  /** Shown when this option is selected. */
  warning?: string;
}

export const TRUST_OPTIONS: TrustOption[] = [
  {
    level: 'ask',
    title: 'Ask',
    description: 'Each agent follows its own permission settings, as it does outside Noyce. Most ask before edits and commands.',
  },
  {
    level: 'edits',
    title: 'Trust edits',
    description: 'Agents edit files in this project and its worktrees without asking. They still ask before running commands. Codex runs commands without asking, but they can only change this project and cannot use the network.',
    recommended: 'Every edit shows in Changes, and git can undo it.',
  },
  {
    level: 'full',
    title: 'Trust fully',
    description: 'Agents edit files and run commands without asking.',
    warning: 'Commands run without asking and can affect this computer, not just this project. Worktrees only protect your code from edits.',
  },
];

/** Which agents follow the setting, in one plain sentence. */
export const TRUST_AGENTS_NOTE = 'Applies to Claude Code, Codex and Antigravity. OpenCode and other CLI agents keep their own settings.';

/** A running agent that started before the setting changed. */
export interface TrustRunning {
  host: string;
  chat: string;
  agent: string;
  launched: TrustLevel;
}

export interface TrustState {
  /** The folder that was asked about. */
  folder: string;
  /** The project folder the setting belongs to (a worktree or subfolder reports its project). */
  projectFolder: string;
  /** The saved level; null when nobody chose one yet (the first-open question shows). */
  level: TrustLevel | null;
  running: TrustRunning[];
}

function isLevel(value: unknown): value is TrustLevel {
  return value === 'ask' || value === 'edits' || value === 'full';
}

/** Reads the desktop's `project_trust` reply; anything unexpected reads as never chosen. */
export function parseTrust(reply: Record<string, unknown>): TrustState {
  const folder = typeof reply.folder === 'string' ? reply.folder : '';
  const projectFolder = typeof reply.project_folder === 'string' && reply.project_folder ? reply.project_folder : folder;
  const running = Array.isArray(reply.running)
    ? (reply.running as Record<string, unknown>[])
      .filter((item) => item && typeof item.host === 'string' && isLevel(item.launched))
      .map((item) => ({
        host: item.host as string,
        chat: typeof item.chat === 'string' ? item.chat : (item.host as string),
        agent: typeof item.agent === 'string' ? item.agent : '',
        launched: item.launched as TrustLevel,
      }))
    : [];
  return { folder, projectFolder, level: isLevel(reply.level) ? reply.level : null, running };
}

/** The short label for the chat header. */
export function trustBadge(level: TrustLevel | null): string {
  if (level === 'edits') return 'Trusted: edits';
  if (level === 'full') return 'Trusted: fully';
  return 'Trust: ask';
}

/** The title of a level, for sentences. */
export function trustTitle(level: TrustLevel | null): string {
  return TRUST_OPTIONS.find((option) => option.level === (level ?? 'ask'))?.title ?? 'Ask';
}

/** True when the desktop is too old to know project trust: launch as before, without asking. */
export function trustUnsupported(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error ?? '');
  return /unsupported remote command|answered unexpectedly/i.test(message);
}

/** A folder's last part, for titles. */
export function folderName(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).pop() || folder;
}

const AGENT_NAMES: Record<string, string> = { claude: 'Claude Code', 'claude-code': 'Claude Code', codex: 'Codex', agy: 'Antigravity', antigravity: 'Antigravity' };

/** Rows for agents that keep their old mode until restarted, named by their chat when known. */
export function restartRows(running: TrustRunning[], chats: { id: string; title: string; hostedId?: string }[]): { chat: string; label: string; launched: string }[] {
  return running.map((item) => {
    const chat = chats.find((c) => [item.chat, item.host].includes(c.id) || (c.hostedId && [item.chat, item.host].includes(c.hostedId)));
    const agent = AGENT_NAMES[item.agent] ?? (item.agent || 'Agent');
    return { chat: chat?.id ?? item.chat, label: chat ? `${chat.title} (${agent})` : agent, launched: trustTitle(item.launched) };
  });
}

/** Event that opens the Project trust dialog from anywhere in the app. */
export const OPEN_TRUST_EVENT = 'noyce:open-project-trust';
/** Event sent after a level is saved, so other views can refresh what they show. */
export const TRUST_CHANGED_EVENT = 'noyce:project-trust-changed';
