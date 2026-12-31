import type { Chat } from '../data/source';

export type LiveTask = {
  id: string;
  label: string;
  state: string;
  elapsed_seconds: number | null;
  /** What it prints can be read. An older Noyce does not say. */
  output?: boolean;
};

const STARTING_MS = 90_000;
// An unknown job may have ended long ago (Antigravity never records the end, and any job
// silent for a day turns unknown), so it is never counted as running; Running lists it.
const INACTIVE_TASK_STATES = new Set(['completed', 'done', 'finished', 'stopped', 'failed', 'cancelled', 'canceled', 'unknown']);

/** Returns subagents that are currently working, waiting on input, or just started. */
export function activeSubagentsForChat(subagents: Chat[], now: number = Date.now()): Chat[] {
  const isStarting = (c: Chat) => {
    if (c.state !== 'idle' || !c.lastAt) return false;
    const at = Date.parse(c.lastAt);
    return Number.isFinite(at) && now - at < STARTING_MS;
  };
  return subagents
    .filter((c) => c.state === 'running' || c.state === 'waiting' || isStarting(c))
    .sort((a, b) => {
      const rank = (c: Chat) => (c.state === 'running' ? 0 : c.state === 'waiting' ? 1 : 2);
      return rank(a) - rank(b);
    });
}

/** Filters background tasks to active ones only, omitting finished, stopped or unknown entries. */
export function activeTasksForChat(tasks: LiveTask[]): LiveTask[] {
  return tasks.filter((t) => !INACTIVE_TASK_STATES.has(t.state.toLowerCase()));
}

/** Concise label for the bottom live activity pill. */
export function liveActivityPillLabel(subagentCount: number, taskCount: number): string {
  if (subagentCount <= 0 && taskCount <= 0) return '';
  const subPart = subagentCount > 0 ? `${subagentCount} ${subagentCount === 1 ? 'subagent' : 'subagents'}` : '';
  const taskPart = taskCount > 0 ? `${taskCount} ${taskCount === 1 ? 'background task' : 'background tasks'}` : '';
  if (subPart && taskPart) return `${subPart} · ${taskPart} running`;
  return `${subPart || taskPart} running`;
}

/**
 * When something that has run for `seconds` began. An answer that took long to arrive makes the start
 * look later than it was, so the earliest one stands; fewer seconds than before mean a new run.
 */
export function beganAt(was: number | null, wasSeconds: number | null, seconds: number, now: number): number {
  const start = now - seconds * 1000;
  return was === null || wasSeconds === null || seconds < wasSeconds ? start : Math.min(was, start);
}

/** Milliseconds until the time since `start` shows another second. */
export function untilNextSecond(start: number, now: number): number {
  return 1000 - ((((now - start) % 1000) + 1000) % 1000);
}

/** Formats elapsed seconds compactly for the live activity modal, omitting unknown values. */
export function formatElapsedSeconds(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '';
  const total = Math.floor(seconds);
  if (total < 60) return `${total}s`;
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  if (total < 3600) return secs > 0 ? `${mins}m ${secs}s` : `${mins}m`;
  const hours = Math.floor(total / 3600);
  const remMins = Math.floor((total % 3600) / 60);
  return remMins > 0 ? `${hours}h ${remMins}m` : `${hours}h`;
}
