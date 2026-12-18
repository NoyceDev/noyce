// Scheduling for requests over the Remote link: transport only. The desktop answers requests in
// roughly the order it hears them, so a screen that fires a dozen reads at once (the Overview)
// delays the one the person is waiting for (the chat they tapped). This lane sends interactive
// requests at once, lets only a few bulk reads be outstanding, and shares one answer between
// identical reads that are already in flight.

/** Interactive: sent at once, never queued behind bulk reads. */
export const HIGH = 0;
export const NORMAL = 1;
/** Bulk reads that can wait for the interactive ones. */
export const LOW = 2;

/** How many normal and low reads may be outstanding together. */
export const MAX_BULK_IN_FLIGHT = 4;

const READ_ONLY = new Set([
  'sessions', 'chat', 'session_changes', 'provider_usage', 'insights', 'agent_graph', 'repo_files', 'repo_file', 'changes',
  'artifacts', 'host_capabilities', 'approvals', 'git_pr_status', 'git_repo_state', 'git_branches', 'git_stashes', 'worktree_status',
  'conflicts', 'workers_list', 'workers_of', 'workers_settings', 'running', 'profiles', 'quick_actions', 'notification_settings',
  'project_trust_get', 'project_trust', 'schedules', 'terminal_shells', 'workspace_terminals', 'ssh_targets', 'generic_clis',
  'review_drafts', 'wsl_distros', 'worktree_ports', 'spending_limit_hits', 'side_chat_info', 'setup', 'browser_waiting', 'projects',
  'remote_toggle_get', 'unified_profiles', 'unified_profile_resolve',
]);

const BULK = new Set(['insights', 'provider_usage', 'agent_graph', 'repo_files', 'artifacts', 'changes', 'git_stashes', 'git_branches', 'conflicts', 'workers_list', 'workers_of', 'workers_settings', 'schedules', 'review_drafts', 'quick_actions', 'notification_settings', 'generic_clis', 'ssh_targets', 'wsl_distros', 'worktree_ports', 'profiles']);

/** Which lane a request type belongs to. Anything that changes something or is typed is interactive. */
export function requestPriority(type: unknown): number {
  if (typeof type !== 'string') return NORMAL;
  if (BULK.has(type)) return LOW;
  if (READ_ONLY.has(type)) return type === 'chat' || type === 'host_capabilities' || type === 'approvals' || type === 'sessions' ? HIGH : NORMAL;
  return HIGH;
}

/** Reads that are not in `READ_ONLY` (they need no dedupe) but change nothing on the desktop. */
const HARMLESS = new Set(['terminal_screen', 'terminal_subscribe', 'terminal_unsubscribe']);

/** True for any request that changes something on the desktop (a prompt, an approval, a launch, keystrokes). */
export function isWrite(type: unknown): boolean {
  return typeof type !== 'string' || !(READ_ONLY.has(type) || HARMLESS.has(type));
}

/** A key for a read that may share an in-flight answer; null for anything else. */
export function dedupeKey(value: Record<string, unknown>, replyType: string): string | null {
  const type = value.type;
  if (typeof type !== 'string' || !READ_ONLY.has(type) || typeof value.request_id === 'string') return null;
  const entries = Object.keys(value).sort().map((k) => [k, value[k]]);
  return `${replyType}|${JSON.stringify(entries)}`;
}

type Job = { priority: number; start: () => void };

export class RequestLane {
  private queue: Job[] = [];
  private bulk = 0;
  private readonly max: number;

  constructor(max = MAX_BULK_IN_FLIGHT) { this.max = max; }

  get queued(): number { return this.queue.length; }

  run<T>(priority: number, task: () => Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const start = () => {
        const counted = priority !== HIGH;
        if (counted) this.bulk += 1;
        let result: Promise<T>;
        try { result = task(); } catch (e) { result = Promise.reject(e); }
        result.then(resolve, reject).finally(() => {
          if (counted) this.bulk -= 1;
          this.pump();
        });
      };
      if (priority === HIGH || this.bulk < this.max) start();
      else {
        const at = this.queue.findIndex((j) => j.priority > priority);
        this.queue.splice(at < 0 ? this.queue.length : at, 0, { priority, start });
      }
    });
  }

  private pump() {
    while (this.bulk < this.max && this.queue.length) this.queue.shift()!.start();
  }
}
