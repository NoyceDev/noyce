// Scheduling for requests over the Remote link, and for the few connections a window has to Noyce
// on its own computer: transport only. Over the link the desktop answers requests in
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
  'sessions', 'chat', 'session_changes', 'provider_usage', 'insights', 'agent_graph', 'repo_files', 'repo_file', 'read_document', 'read_media', 'changes',
  'artifacts', 'chat_sources', 'host_capabilities', 'approvals', 'git_pr_status', 'git_repo_state', 'git_branches', 'git_stashes', 'worktree_status',
  'conflicts', 'workers_list', 'workers_of', 'workers_settings', 'running', 'profiles', 'quick_actions', 'notification_settings',
  'project_trust_get', 'project_trust', 'schedules', 'terminal_shells', 'workspace_terminals', 'ssh_targets', 'generic_clis',
  'review_drafts', 'wsl_distros', 'worktree_ports', 'spending_limit_hits', 'side_chat_info', 'chat_state', 'chat_handoff', 'chat_turns', 'turn_diff', 'chat_version', 'go_back_look', 'setup', 'browser_waiting', 'projects',
  'remote_toggle_get', 'unified_profiles', 'unified_profile_resolve', 'workspaces', 'tasks', 'task_preview', 'jira_issues', 'models',
  'agent_commands', 'agent_activity', 'agent_graph_session', 'activity_feed', 'habit_notices', 'chat_mcp_servers', 'orchestration_list',
  'automation_jobs_list', 'automation_runs_list', 'bot_connectors_list', 'bot_memory_get', 'discord_settings', 'dictation_status',
  'plugin_list', 'plugin_contributions', 'android_devices', 'ios_simulators', 'device_binding', 'device_readiness', 'local_ports',
  'git_log', 'git_commit_diff', 'git_file_diff', 'git_conflict_details', 'git_force_push_preview', 'pr_review_view', 'pr_review_diff',
  'pr_review_check_log', 'repo_sources', 'repo_list', 'repo_branches', 'repo_prep_status', 'ssh_sessions', 'ssh_worktrees',
  'worktree_setup_status', 'integrations', 'agent_tool_policy', 'workers_read', 'reopen_list', 'turns_list', 'pull_requests',
]);

/** Reads the person is waiting on (a chat, the agent picker, the / menu): never queued behind bulk reads. */
const INTERACTIVE = new Set(['chat', 'host_capabilities', 'approvals', 'sessions', 'models', 'agent_commands', 'workspaces']);

const BULK = new Set(['insights', 'provider_usage', 'agent_graph', 'repo_files', 'artifacts', 'chat_sources', 'changes', 'git_stashes', 'git_branches', 'conflicts', 'workers_list', 'turns_list', 'workers_of', 'workers_settings', 'review_drafts', 'quick_actions', 'notification_settings', 'generic_clis', 'ssh_targets', 'wsl_distros', 'worktree_ports', 'profiles']);

/** Which lane a request type belongs to. Anything that changes something or is typed is interactive. */
export function requestPriority(type: unknown): number {
  if (typeof type !== 'string') return NORMAL;
  if (BULK.has(type)) return LOW;
  if (READ_ONLY.has(type)) return INTERACTIVE.has(type) ? HIGH : NORMAL;
  return HIGH;
}

/** Reads that are not in `READ_ONLY` (they need no dedupe, or wait for news) but change nothing on the desktop. */
const HARMLESS = new Set(['message_being_written', 'task_output', 'terminal_screen', 'terminal_subscribe', 'terminal_unsubscribe']);

/** True for any request that changes something on the desktop (a prompt, an approval, a launch, keystrokes). */
export function isWrite(type: unknown): boolean {
  return typeof type !== 'string' || !(READ_ONLY.has(type) || HARMLESS.has(type));
}

/** True for what can wait for a link that is just coming back: everything but a terminal, which shows what it took. */
export function canWait(type: unknown): boolean {
  return type !== 'terminal_input' && !HARMLESS.has(String(type));
}

/** True for what may be asked twice: a read, and a message, which the desktop knows again by its id. */
export function canRepeat(value: Record<string, unknown>): boolean {
  return value.type === 'prompt' ? typeof value.id === 'string' : READ_ONLY.has(String(value.type));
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
