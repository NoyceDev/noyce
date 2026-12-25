// Built-in slash command catalog per provider, merged with any commands discovered by the daemon.
import type { AgentCommand } from '../shell/slash-menu';

export type SlashProvider = 'claude-code' | 'codex' | 'antigravity' | 'opencode' | 'acp' | 'generic-cli';

type CommandSpec = readonly [name: string, description: string, hint?: string];

const cmd = ([name, description, hint]: CommandSpec): AgentCommand => ({
  kind: 'command',
  name,
  insert: `/${name} `,
  description,
  source: 'builtin',
  ...(hint ? { hint } : {}),
});

const BTW: CommandSpec = ['btw', 'Ask a quick side question without interrupting context', '<question>'];
const COMPACT: CommandSpec = ['compact', 'Summarize conversation to free up context'];
const CLEAR: CommandSpec = ['clear', 'Clear conversation history'];
const PLAN: CommandSpec = ['plan', 'Switch to plan mode'];
const REVIEW: CommandSpec = ['review', 'Review recent changes'];
const STATUS: CommandSpec = ['status', 'Show agent and session status'];
const MODEL: CommandSpec = ['model', 'Switch or inspect the active model'];

const CATALOG: Record<SlashProvider, readonly CommandSpec[]> = {
  'claude-code': [
    BTW,
    COMPACT,
    CLEAR,
    PLAN,
    ['cost', 'Show session token usage and cost'],
    MODEL,
    STATUS,
    REVIEW,
  ],
  codex: [
    BTW,
    COMPACT,
    CLEAR,
    PLAN,
    REVIEW,
    STATUS,
    MODEL,
    ['diff', 'Show current git diff'],
  ],
  antigravity: [
    BTW,
    COMPACT,
    ['plan', 'Plan carefully before executing'],
    ['goal', 'Run a long-running goal until achieved'],
    ['schedule', 'Run on a recurring schedule or timer'],
    ['browser', 'Browse or interact with web apps'],
    ['grill-me', 'Align on a plan via interactive interview'],
    ['teamwork', 'Coordinate a team of agents'],
    ['learn', 'Persist a behavior or fix for future tasks'],
    ['boost', 'Deep thinking and rigorous verification'],
  ],
  opencode: [BTW, ['help', 'Show available commands']],
  // Its own commands are in its documentation; a side chat needs an agent Noyce can start apart.
  acp: [],
  'generic-cli': [BTW],
};

/** Maps provider aliases and custom CLI ids to their slash-command catalog key. */
export function normalizeSlashProvider(agent: string): SlashProvider {
  if (agent === 'claude' || agent === 'claude-code') return 'claude-code';
  if (agent === 'codex') return 'codex';
  if (agent === 'antigravity' || agent === 'agy') return 'antigravity';
  if (agent === 'opencode') return 'opencode';
  if (agent === 'acp') return 'acp';
  return 'generic-cli';
}

/** Built-in slash commands for the active provider. */
export function providerSlashCommands(agent: string): AgentCommand[] {
  return CATALOG[normalizeSlashProvider(agent)].map(cmd);
}

/** Built-in slash commands matching a query (prefix matches ranked first). */
export function filterProviderSlashCommands(agent: string, query: string): AgentCommand[] {
  const q = query.trim().replace(/^\//, '').toLowerCase();
  const list = providerSlashCommands(agent);
  if (!q) return list;
  return list
    .filter((c) => c.name.toLowerCase().includes(q))
    .sort((a, b) => Number(b.name.toLowerCase().startsWith(q)) - Number(a.name.toLowerCase().startsWith(q)));
}

/**
 * The commands to offer. What the agent reported through Noyce is the list: the built-in catalog
 * fills in only while that list is not available (still loading, offline) or empty, so a command
 * the agent does not have is never offered. `/btw` runs in Noyce, so it is always there.
 */
export function mergeProviderCommands(agent: string, daemonCommands: AgentCommand[] | null): AgentCommand[] {
  const builtin = providerSlashCommands(agent);
  if (!daemonCommands?.length) return builtin;
  const seen = new Set(daemonCommands.map((c) => c.name.toLowerCase()));
  return [...daemonCommands, ...builtin.filter((c) => c.name === 'btw' && !seen.has('btw'))];
}

/**
 * Returns true when pressing Enter should send the typed slash command directly rather than
 * inserting an autocomplete option (i.e., the typed command already matches the selected/sole option,
 * or multiple options match with none highlighted).
 */
export function shouldSendSlashOnEnter(text: string, choices: string[], activeIndex: number): boolean {
  const trimmed = text.trim();
  if (activeIndex >= 0 && choices[activeIndex]) return choices[activeIndex].trim() === trimmed;
  if (choices.length === 1) return choices[0].trim() === trimmed;
  return true;
}
