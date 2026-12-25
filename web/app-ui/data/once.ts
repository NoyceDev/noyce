// The few actions that hurt when they happen twice carry an id. The computer does each id once and
// answers a repeat with the first result (crates/daemon/src/receipts.rs has the same list).
import { CommandError } from './source';

/** Pressed again after a lost answer, these would make a second thing: the press keeps the first id.
 * Asked for twice while the first still runs they are two, such as two side chats of one chat. */
const MAKES = new Set<unknown>(['launch', 'worktree_open_pr', 'git_open_pr', 'pr_loop_create_stacked']);
const ONCE = new Set<unknown>([...MAKES, 'worktree_merge', 'git_merge_pr', 'git_push', 'git_sync', 'git_force_push']);
/** How long a second press counts as the same one. */
const SAME_PRESS_MS = 2 * 60 * 1000;

const unanswered = new Map<string, { id: string; at: number }>();

/** Runs `ask` with the request, which gets an id when it is one of those actions. */
export async function doOnce<T>(request: Record<string, unknown>, ask: (request: Record<string, unknown>) => Promise<T>): Promise<T> {
  if (!ONCE.has(request.type) || request.once !== undefined) return ask(request);
  const key = MAKES.has(request.type) ? JSON.stringify(request) : '';
  const before = unanswered.get(key);
  unanswered.delete(key);
  // Not the wall clock: that one jumps.
  const at = performance.now();
  const once = before && at - before.at < SAME_PRESS_MS ? before.id : `do-${crypto.randomUUID()}`;
  try {
    return await ask({ ...request, once });
  } catch (error) {
    // Where the computer answered nothing is open: the next press is a new one.
    if (key && !(error instanceof CommandError) && typeof (error as { status?: unknown }).status !== 'number') unanswered.set(key, { id: once, at });
    throw error;
  }
}
