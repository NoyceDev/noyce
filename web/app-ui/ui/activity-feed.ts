// Pure helpers for the Activity feed pane and the top-bar Activity count.
import type { ActivityItem } from '../data/source';

export type ActivityTone = 'neutral' | 'warn' | 'danger' | 'ok';

const KINDS: Record<string, { label: string; tone: ActivityTone }> = {
  started: { label: 'Started', tone: 'neutral' },
  approval_waiting: { label: 'Approval needed', tone: 'warn' },
  input_waiting: { label: 'Waiting for you', tone: 'warn' },
  finished: { label: 'Finished', tone: 'ok' },
  failed: { label: 'Failed', tone: 'danger' },
  approval_requested: { label: 'Approval asked', tone: 'neutral' },
  error_logged: { label: 'Error logged', tone: 'neutral' },
  files_changed: { label: 'Edits', tone: 'neutral' },
  run_waiting: { label: 'Scheduled task waiting for you', tone: 'warn' },
  run_limit: { label: 'Scheduled task paused at a limit', tone: 'warn' },
  spend_warn: { label: 'Spending warning', tone: 'warn' },
  spend_stop: { label: 'Stopped at your spending limit', tone: 'danger' },
  bot_request: { label: 'Bot request waiting for you', tone: 'warn' },
  bot_offline: { label: "Bot can't connect", tone: 'danger' },
};

/** Sentence-case label and tone for a feed item kind. Unknown kinds get a readable label. */
export function kindMeta(kind: string): { label: string; tone: ActivityTone } {
  if (KINDS[kind]) return KINDS[kind];
  const words = kind.replace(/_/g, ' ').trim().toLowerCase();
  return { label: words ? words.charAt(0).toUpperCase() + words.slice(1) : 'Activity', tone: 'neutral' };
}

/**
 * Status dot for a feed row, using the sidebar's dot colours: open items that need the person
 * get the waiting dot, failures the danger dot, everything else no dot.
 */
export function rowDot(item: Pick<ActivityItem, 'kind' | 'needs_attention'>): 'waiting' | 'failed' | 'none' {
  if (!item.needs_attention) return 'none';
  return item.kind === 'failed' || item.kind === 'bot_offline' ? 'failed' : 'waiting';
}

// Kinds whose summary only repeats the chat title; their second line names agent and place.
const LIFECYCLE = new Set(['started', 'finished', 'input_waiting', 'failed']);

/**
 * The muted second line: status label, then what happened (with a count for grouped repeats),
 * or for lifecycle events the agent and worktree.
 */
export function rowDetail(item: Pick<ActivityItem, 'kind' | 'summary' | 'repeat' | 'worktree'>, agent: string): string {
  const { label } = kindMeta(item.kind);
  const times = item.repeat && item.repeat > 1 ? ` (${item.repeat} times)` : '';
  if (LIFECYCLE.has(item.kind)) return [label + times, agent, item.worktree].filter(Boolean).join(' · ');
  const what = (item.summary || '').trim() || item.worktree;
  return what ? `${label}${times} · ${what}` : `${label}${times}`;
}

/** True when the item happened after the pane was last opened. */
export function isUnread(item: Pick<ActivityItem, 'timestamp'>, seenAt: number | null): boolean {
  if (seenAt == null) return false;
  const at = Date.parse(item.timestamp);
  return Number.isFinite(at) && at > seenAt;
}

/** The count circle on the top-bar Activity button: nothing at 0, capped at "9+". */
export function activityBadge(count: number): { text: string; label: string } | null {
  if (!Number.isFinite(count) || count < 1) return null;
  const n = Math.floor(count);
  return { text: n > 9 ? '9+' : String(n), label: `${n} need${n === 1 ? 's' : ''} you` };
}

/** Accessible name for the top-bar Activity button. */
export function activityButtonLabel(open: boolean, count: number): string {
  const badge = activityBadge(count);
  return `${open ? 'Hide' : 'Show'} activity${badge ? `, ${badge.label}` : ''}`;
}
