// LocalSource: reads the desktop daemon's API on this computer (Electron and the local console).
import { CHAT_PAGE, modelCatalogOf, type ModelCatalog, projectTotals, reportCost, type ProjectReportRow, type AddProofInput, type DeleteChatOptions, type ProofAttachment, type ProofListResponse, type ProofReviewState, type ProofSummary, type ActivityFeedPage, type ActivityFeedQuery, type ActivityDismissRequest, activityDismissBody, type ProviderModels, type Agent, type Approval, type ApprovalWire, approvalFromWire, type QuestionAnswer, type Change, type Chat, type ChatState, type LimitWindow, type Insights, type Message, type Model, type Project, type Range, type ProviderLimits, type Reply, type Source, type Today, type Trust, nothingToStop, CommandError, ReadFailure, type HandoffPrepare, type HandoffSummaryResult, type PreparedHandoff, type SwitchResult } from './source';
import { normalizeNativeQueue } from '../ui/queue';
import { projectsFromRows, type ProjectRow } from './new-chat-place';

function token(): string {
  try {
    return new URLSearchParams(window.location.search).get('token') || '';
  } catch {
    return '';
  }
}

/** Plain words for a failed request that carried no message of its own, with what to do next. */
export function failedRequestMessage(status: number): string {
  if (status === 401) return 'Noyce could not confirm your sign-in (401). Sign in again under Settings > Account, then try again.';
  if (status === 403) return 'This computer refused the request (403). Check that you are signed in to the same account on both devices, then try again.';
  if (status === 404) return 'Noyce on this computer does not support this yet (404). Update Noyce on that computer, then try again.';
  if (status === 408 || status === 504) return `The computer took too long to answer (${status}). Check that it is awake and online, then try again.`;
  if (status === 429) return 'Too many requests in a short time (429). Wait a minute, then try again.';
  if (status >= 500) return `Noyce on this computer hit an error (${status}). Try again; if it keeps happening, restart Noyce.`;
  return `The request failed (${status}). Try again; if it keeps happening, restart Noyce.`;
}

/** Plain words for a request the background service did not answer in time, with what to do next. */
export function timedOutMessage(timeoutMs: number): string {
  const seconds = Math.round(timeoutMs / 1000);
  return `Noyce's background service took more than ${seconds} seconds to answer. It may be busy importing chat history. Wait a moment and try again; if it keeps happening, restart Noyce.`;
}

/** Runs `fetch`, turning a timeout or abort into {@link timedOutMessage} instead of the browser's raw "signal timed out". */
async function fetchWithin(path: string, init: RequestInit, timeoutMs: number): Promise<Response> {
  try {
    return await fetch(path, { ...init, signal: AbortSignal.timeout(timeoutMs) });
  } catch (error) {
    const name = (error as { name?: unknown } | null)?.name;
    if (name === 'TimeoutError' || name === 'AbortError') {
      const failure = new Error(timedOutMessage(timeoutMs)) as Error & { code?: string };
      failure.code = 'timeout';
      throw failure;
    }
    throw error;
  }
}

async function get<T>(path: string, timeoutMs = 15000): Promise<T> {
  const response = await fetchWithin(path, {
    headers: token() ? { Authorization: `Bearer ${token()}` } : {},
  }, timeoutMs);
  const text = await response.text();
  let data: any = {};
  if (text) {
    try { data = JSON.parse(text); } catch { if (response.ok) throw new Error(`Request failed (${response.status}): the computer sent an unexpected answer.`); throw new Error(failedRequestMessage(response.status)); }
  }
  if (!response.ok) {
    const msg = typeof data?.error === 'string' ? data.error : typeof data?.message === 'string' ? data.message : failedRequestMessage(response.status);
    const failure = new Error(msg) as Error & { code?: string; status?: number };
    failure.status = response.status;
    if (typeof data?.code === 'string') failure.code = data.code;
    throw failure;
  }
  return data as T;
}

async function send<T>(path: string, method: string, body?: unknown, timeoutMs = 60000): Promise<T> {
  const headers: Record<string, string> = token() ? { Authorization: `Bearer ${token()}` } : {};
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const response = await fetchWithin(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) }, timeoutMs);
  const text = await response.text();
  let data: any = {};
  if (text) {
    try { data = JSON.parse(text); } catch { throw new Error(`Request failed (${response.status}): the computer sent an unexpected answer.`); }
  }
  if (!response.ok) {
    const msg = typeof data?.error === 'string' ? data.error : typeof data?.message === 'string' ? data.message : failedRequestMessage(response.status);
    const failure = new Error(msg) as Error & { code?: string; status?: number };
    failure.status = response.status;
    if (typeof data?.code === 'string') failure.code = data.code;
    throw failure;
  }
  return data as T;
}

const enc = encodeURIComponent;

/** Counts added and removed lines per file in a unified diff. */
export function diffStats(diff: string): Change[] {
  const out: Change[] = [];
  let current: Change | null = null;
  for (const line of diff.split('\n')) {
    const head = /^diff --git a\/(.+?) b\//.exec(line);
    if (head) {
      current = { file: head[1], added: 0, removed: 0, patch: '' };
      out.push(current);
      continue;
    }
    if (!current) continue;
    if (line.startsWith('@@') || current.patch) current.patch += `${line}\n`;
    if (line.startsWith('+') && !line.startsWith('+++')) current.added++;
    else if (line.startsWith('-') && !line.startsWith('---')) current.removed++;
  }
  return out;
}

/** Each file's hunks in a unified diff, keyed by its new path (a rename shows under its new name). */
export function patchesByFile(diff: string): Map<string, string> {
  const out = new Map<string, string>();
  let path: string | null = null;
  for (const line of diff.split('\n')) {
    const head = /^diff --git a\/.+ b\/(.+)$/.exec(line);
    if (head) { path = head[1]; out.set(path, ''); continue; }
    if (path === null) continue;
    const patch = out.get(path) || '';
    if (line.startsWith('@@') || patch) out.set(path, `${patch}${line}\n`);
  }
  return out;
}

type RawFile = { path: string; old_path?: string | null; state: string; staged: boolean; unstaged: boolean; added: number; removed: number; binary: boolean; counted?: boolean };

/** The daemon's git file list (state, staged, counts) joined with each file's hunks. */
export function changesFromFiles(files: RawFile[], diff: string, truncated: boolean): Change[] {
  const patches = patchesByFile(diff);
  return files.map((f) => {
    const patch = patches.get(f.path) || '';
    const legacy: Change['state'] = f.state === 'untracked' || f.state === 'added' ? 'new' : f.state === 'deleted' ? 'deleted' : f.state === 'renamed' ? 'renamed' : 'changed';
    return {
      file: f.path,
      added: f.added,
      removed: f.removed,
      patch,
      // Its diff was left out (too big, or the whole diff was): it loads when the file is opened.
      pending: !patch && !f.binary && (truncated || f.counted === false) ? true : undefined,
      countsKnown: !patch && !f.binary && f.counted !== true && (truncated || f.counted === false) ? false : undefined,
      state: legacy,
      git: { state: f.state, staged: f.staged, unstaged: f.unstaged, oldPath: f.old_path || undefined, binary: f.binary },
    };
  });
}

/** The changed files from `git status --short` lines, for when the full diff was too big to send. */
export function changesFromStatus(status: string): Change[] {
  return status.split(/\r?\n/).filter((line) => line.length > 3).map((line) => {
    const code = line.slice(0, 2).trim() || 'M';
    let file = line.slice(3).trim();
    if (file.includes(' -> ')) file = file.split(' -> ').pop() || file;
    file = file.replace(/^"|"$/g, '');
    const state = code === '??' || code.startsWith('A') ? 'new' : code.startsWith('D') ? 'deleted' : code.startsWith('R') ? 'renamed' : 'changed';
    return { file, added: 0, removed: 0, patch: '', pending: true, countsKnown: false, state } as Change;
  });
}

/** The Electron bridge, when running in the desktop app. */
function bridge(): { chooseWorkspace?: () => Promise<string | null> } | undefined {
  return (window as unknown as { noyceDesktop?: { chooseWorkspace?: () => Promise<string | null> } }).noyceDesktop;
}

export type RawSession = {
  repo_path?: string | null;
  surface?: string | null;
  managed?: boolean;
  /** True when Noyce can reopen this outside chat in its own terminal (it started in a terminal). */
  can_continue_here?: boolean;
  hosted_id?: string | null;
  conversation_id?: string | null;
  can_switch_model?: boolean;
  alias_ids?: string[] | null;
  surface_label?: string | null;
  profile_id?: string | null;
  profile_label?: string | null;
  id: string;
  agent?: string;
  title?: string | null;
  /** Rust-derived display name of a nested subagent. */
  name?: string | null;
  model?: string | null;
  project_name?: string;
  project_id?: string;
  home_group?: string | null;
  archived?: boolean;
  is_worker?: boolean;
  by_jake?: boolean;
  worker_label?: string | null;
  hibernated?: boolean;
  freed_memory_bytes?: number | null;
  live?: { state?: string; send_now_mode?: string | null; can_background?: boolean; native_queue?: unknown };
  status?: string;
  send_now_mode?: string | null;
  can_background?: boolean;
  native_queue?: unknown;
  delivery_capability?: { queued_count?: number };
  last_event_at?: string;
  total_cost_usd?: number;
  priced_turns?: number;
  unpriced_turns?: number;
  /** Measured session tokens with cache counted once. */
  total_tokens?: number | null;
  cost_basis?: string;
  subagents?: RawSession[];
  parent_session_id?: string | null;
  remote_exposed?: boolean;
};

export type RawWindow = {
  label?: string;
  window_label?: string;
  remaining_pct?: number | null;
  resets_at?: string | null;
  basis?: string;
  stale?: boolean;
  reset_passed?: boolean;
  pace?: { runs_out_at?: string | null; stale?: boolean } | null;
};

export type RawProvider = {
  provider: string;
  display_name: string;
  plan: string | null;
  windows: RawWindow[];
  headline_window: number | null;
  enable_hint: string | null;
  /** Set when exact limits are off and turning them on is the way to get a reading. */
  enable_command?: string | null;
  account?: string;
  origins?: string[];
  auth_state?: 'expired' | 'auth_required' | null;
  source_issue?: string | null;
  enabled?: boolean;
};

function state(raw: RawSession): ChatState {
  if (raw.live?.state === 'waiting_for_you' || raw.home_group === 'needs_you' || raw.status === 'waiting_for_you' || raw.status === 'waiting') return 'waiting';
  if (raw.live?.state === 'working' || raw.status === 'working') return 'running';
  return 'idle';
}

export function chatFromRow(raw: RawSession): Chat {
  const rawTitle = raw.title?.trim();
  const rawName = raw.name?.trim();
  const rawWorkerLabel = raw.worker_label?.trim();
  const title = rawWorkerLabel || (rawTitle && rawTitle !== 'Subagent' ? rawTitle : rawName) || rawTitle || 'Untitled chat';
  const project = raw.project_name || raw.repo_path?.split(/[\\/]/).filter(Boolean).pop() || 'No project';
  return {
    id: raw.id,
    ...(raw.conversation_id && { conversationId: raw.conversation_id }),
    ...(raw.can_switch_model === false && { canSwitchModel: false }),
    ...(raw.hosted_id && { hostedId: raw.hosted_id }),
    ...(raw.alias_ids?.length && { aliasIds: raw.alias_ids }),
    title,
    parentSessionId: raw.parent_session_id || undefined,
    subagentDescription: rawTitle === 'Subagent' ? undefined : rawTitle,
    ...(raw.by_jake && { byJake: true }),
    ...(raw.is_worker && { isWorker: true }),
    ...(rawWorkerLabel && { workerLabel: rawWorkerLabel }),
    archived: raw.archived,
    ...(typeof raw.remote_exposed === 'boolean' && { remoteExposed: raw.remote_exposed }),
    hibernated: Boolean(raw.hibernated),
    freedMemoryBytes: raw.freed_memory_bytes ?? null,
    ...((raw.send_now_mode || raw.live?.send_now_mode) && { sendNowMode: (raw.send_now_mode || raw.live?.send_now_mode) as string }),
    ...((typeof raw.can_background === 'boolean' || typeof raw.live?.can_background === 'boolean') && {
      canBackground: Boolean(raw.can_background ?? raw.live?.can_background),
    }),
    ...((raw.native_queue || raw.live?.native_queue) ? { nativeQueue: normalizeNativeQueue(raw.native_queue ?? raw.live?.native_queue) } : {}),
    ...(typeof raw.delivery_capability?.queued_count === 'number' && { queuedCount: raw.delivery_capability.queued_count }),
    agent: (raw.agent || 'unknown') as Agent,
    model: raw.model || undefined,
    // Older desktops send no project name to the phone; the folder's name is the same thing.
    project,
    ...(raw.project_id && { projectId: raw.project_id }),
    workspace: raw.repo_path || undefined,
    state: state(raw),
    lastAt: raw.last_event_at || '',
    subagents: (raw.subagents || []).map((child) => ({
      ...chatFromRow({ ...child, parent_session_id: raw.id, agent: child.agent || raw.agent, project_name: project, project_id: raw.project_id, repo_path: raw.repo_path || child.repo_path }),
      parent: { id: raw.id, title },
    })),
    costUsd: raw.total_cost_usd,
    costBasis: (raw.cost_basis || 'unknown') as Trust,
    ...(raw.profile_id ? { profileId: raw.profile_id } : {}),
    ...(raw.profile_label ? { profileLabel: raw.profile_label } : {}),
    managed: typeof raw.managed === 'boolean' ? raw.managed : undefined,
    canContinueHere: typeof raw.can_continue_here === 'boolean' ? raw.can_continue_here : undefined,
    // Where an outside chat runs, in words that finish "This chat runs in ...".
    surface: raw.surface_label || (raw.surface === 'cli' ? 'a terminal' : raw.surface === 'ide' ? 'an IDE' : undefined),
  };
}

function window_(raw: RawWindow): LimitWindow {
  return {
    // Rust's label names the pool too when a provider has several ("Gemini Models · Session").
    label: raw.label || raw.window_label || 'Limit',
    // An assumed reset is not a fresh reading: show it as unknown rather than 100%.
    leftPct: raw.reset_passed ? null : raw.remaining_pct ?? null,
    resetsAt: raw.resets_at ?? null,
    runsOutAt: raw.pace && !raw.pace.stale ? raw.pace.runs_out_at ?? null : null,
    basis: (raw.basis || 'unknown') as Trust,
    stale: Boolean(raw.stale),
  };
}

/** Provider overview rows (daemon or snapshot) to the app's limits. */
export function limitsFromViews(rows: RawProvider[]): ProviderLimits[] {
  return rows.map((p) => {
    const authState = p.auth_state ?? null;
    const windows = authState ? [] : p.windows.map(window_);
    const note = authState === 'expired'
      ? 'Expired'
      : authState === 'auth_required'
        ? 'Auth required'
        : windows.length
          ? null
          : p.enable_hint || 'No reading yet';
    return {
      provider: p.provider,
      name: p.display_name,
      plan: p.plan,
      windows,
      headline: p.headline_window == null ? null : windows[p.headline_window] ?? null,
      note,
      ...(p.account ? { account: p.account } : {}),
      ...(p.origins?.length ? { origins: p.origins } : {}),
      ...(authState ? { authState } : {}),
      ...(p.source_issue ? { sourceIssue: p.source_issue } : {}),
      ...(typeof p.enabled === 'boolean' ? { enabled: p.enabled } : {}),
      ...(!authState && !windows.length && p.enable_command ? { limitsOff: true } : {}),
    };
  });
}

export class LocalSource implements Source {
  readonly kind = 'local' as const;

  readonly desktop = {
    get: <T,>(path: string) => get<T>(`/api/v1/${path}`),
    post: <T,>(path: string, body?: unknown) => send<T>(`/api/v1/${path}`, 'POST', body ?? {}),
    put: <T,>(path: string, body?: unknown) => send<T>(`/api/v1/${path}`, 'PUT', body ?? {}),
    del: <T,>(path: string, body?: unknown) => send<T>(`/api/v1/${path}`, 'DELETE', body),
    file: async (path: string) => {
      const response = await fetch(`/api/v1/${path}`, { headers: token() ? { Authorization: `Bearer ${token()}` } : {} });
      if (!response.ok) throw new Error(failedRequestMessage(response.status));
      return response.blob();
    },
  };

  async insights(range: Range): Promise<Insights> {
    type Report = {
      timeline?: { total_tokens?: number; total_cost_usd?: number; priced_turns?: number; unpriced_turns?: number; cost_basis?: string; total_cache_savings_usd?: number; providers?: { provider: string; total_cost_usd: number; priced_turns?: number; unpriced_turns?: number }[] };
      roi_by_provider?: { provider: string; spend_usd: number; plan_usd: number; monthly_plan_usd?: number; multiplier: number }[];
    };
    type Heat = { days: { date: string; total_tokens: number; level: number }[]; stats: { active_days: number; current_streak: number } };
    const [report, heat, projects] = await Promise.all([
      get<Report>(`/api/v1/report?range=${range}`, 60000),
      get<Heat>('/api/v1/activity/heatmap').catch(() => null),
      get<ProjectReportRow[]>(`/api/v1/projects?range=${range}`).catch(() => []),
    ]);
    const t = report.timeline || {};
    const roi = new Map((report.roi_by_provider || []).map((r) => [r.provider, r]));
    return {
      tokens: t.total_tokens ?? 0,
      ...reportCost(t.total_cost_usd, t.priced_turns, t.unpriced_turns, t.cost_basis),
      cacheSavedUsd: t.total_cache_savings_usd ?? 0,
      days: (heat?.days || []).map((d) => ({ date: d.date, tokens: d.total_tokens, level: d.level })),
      activeDays: heat?.stats.active_days ?? 0,
      streak: heat?.stats.current_streak ?? 0,
      agents: (t.providers || []).map((p) => {
        const r = roi.get(p.provider);
        return { name: p.provider, ...reportCost(p.total_cost_usd, p.priced_turns, p.unpriced_turns), planUsd: r?.monthly_plan_usd ?? r?.plan_usd ?? 0, multiplier: r && r.plan_usd > 0 ? r.multiplier : null };
      }),
      projects: projectTotals(projects),
    };
  }

  async suggestion(current: Agent): Promise<Agent | null> {
    // Rust picks it from the user's fallback order and limits (switch_target).
    const r = await this.command({ type: 'switch_target', current }, 'switch_target');
    return typeof r.agent === 'string' ? (r.agent as Agent) : null;
  }

  async chats(): Promise<Chat[]> {
    const [data, hosted] = await Promise.all([
      get<{ sessions?: RawSession[] }>('/api/v1/sessions?page=1&limit=200&include_subagents=true'),
      get<{ sessions?: { session_id: string; agent: string; repo_path: string; started_at: string; title?: string; is_worker?: boolean; by_jake?: boolean; worker_label?: string | null; archived?: boolean; model?: string | null; conversation_id?: string; native_id?: string | null; alias_ids?: string[]; waiting?: string | null; can_switch_model?: boolean }[] }>('/api/v1/sessions/hosted').catch(() => ({ sessions: [] })),
    ]);
    // Subagents are listed under their parent chat, never as chats of their own.
    const chats = (data.sessions || []).map(chatFromRow);
    // A chat Noyce just started has no history yet; list it so it opens right away
    // (the same rule the Remote session list uses).
    for (const h of hosted.sessions || []) {
      // A chat is listed under whichever id its history carries, which for an agent that
      // writes its own transcript is the native one, not the id Noyce started it with. Matching
      // only the host id left those chats without the folder their host is running in, so the
      // composer read limits for the wrong place: a chat working inside a distro was shown the
      // Windows account's usage.
      const existing = chats.find((chat) => chat.id === h.session_id
        || chat.hostedId === h.session_id
        || (!!h.native_id && chat.id === h.native_id));
      if (existing) {
        existing.managed = true;
        existing.hostedId = h.session_id;
        // The hosted row names the chat's lasting id; the list read beside it may predate the
        // daemon linking the agent's own session to its host.
        existing.conversationId = h.conversation_id || h.session_id;
        if (h.alias_ids?.length) existing.aliasIds = h.alias_ids;
        // Only when the host actually knows a folder: an empty one would replace the chat's
        // own workspace with nothing, and the chat then looks like it belongs nowhere.
        if (h.repo_path) existing.workspace = h.repo_path;
        if (h.by_jake) existing.byJake = true;
        if (h.is_worker) existing.isWorker = true;
        if (h.worker_label?.trim()) {
          existing.workerLabel = h.worker_label.trim();
          existing.title = h.worker_label.trim();
        }
      }
      if (
        existing
        || (!['claude', 'claude-code', 'codex', 'antigravity', 'agy', 'opencode', 'generic-cli'].includes(h.agent)
          && !h.agent.startsWith('generic-cli:'))
      ) continue;
      // Once the agent has written its own history the chat is already listed: keep one row,
      // and remember the hosted id so a chat opened by that id stays open.
      const known = h.native_id ? chats.find((c) => c.id === h.native_id || c.id.endsWith(`:${h.native_id}`)) : undefined;
      if (known) {
        known.hostedId = h.session_id;
        known.conversationId = h.conversation_id || h.session_id;
        known.managed = true;
        if (h.by_jake) known.byJake = true;
        if (h.is_worker) known.isWorker = true;
        if (h.worker_label?.trim()) {
          known.workerLabel = h.worker_label.trim();
          known.title = h.worker_label.trim();
        }
        continue;
      }
      const project = h.repo_path.split(/[\\/]/).filter(Boolean).pop() || 'No project';
      const workerLabel = h.worker_label?.trim();
      // Started, but the agent has not written its transcript yet: start as working so the chat
      // does not flash an idle empty state before the first turn flushes to disk.
      chats.unshift({ id: h.session_id, conversationId: h.conversation_id || h.session_id, hostedId: h.session_id, aliasIds: h.alias_ids, title: workerLabel || h.title || project, ...(h.by_jake && { byJake: true }), ...(h.is_worker && { isWorker: true }), ...(workerLabel && { workerLabel }), ...(h.model && { model: h.model }), ...(h.can_switch_model === false && { canSwitchModel: false }), archived: h.archived, agent: (h.agent === 'claude' ? 'claude-code' : h.agent === 'agy' ? 'antigravity' : h.agent) as Agent, project, state: h.waiting ? 'waiting' : 'running', lastAt: h.started_at, subagents: [], managed: true, workspace: h.repo_path });
    }
    return chats;
  }

  async limits(): Promise<ProviderLimits[]> {
    return limitsFromViews(await get<RawProvider[]>('/api/v1/providers/overview'));
  }

  async today(): Promise<Today> {
    const t = (await get<{ timeline?: { total_tokens?: number; total_cost_usd?: number; priced_turns?: number; unpriced_turns?: number; cost_basis?: string } }>('/api/v1/report?range=today')).timeline || {};
    return { tokens: t.total_tokens ?? 0, ...reportCost(t.total_cost_usd, t.priced_turns, t.unpriced_turns, t.cost_basis) };
  }

  async userName(): Promise<string | null> {
    const data = await get<{ display_name?: string }>('/api/v1/user').catch(() => null);
    const name = data?.display_name?.trim();
    // The daemon's placeholder is not a real name.
    return name && name !== 'Local Developer' ? name.split(' ')[0] : null;
  }

  async messages(chatId: string, before?: string, limit = CHAT_PAGE): Promise<Message[]> {
    const data = await get<{ event_id: string; role: string; content: string; tool_name: string | null; created_at: string; status?: string | null; seq?: number }[]>(`/api/v1/sessions/${enc(chatId)}/chat?limit=${limit}${before ? `&before=${enc(before)}` : ''}`);
    return data.map((e) => ({
      id: e.event_id,
      // A thought is stored as a system event marked "thinking"; it is shown, as the agent's reasoning.
      role: (e.status === 'thinking' ? 'assistant' : ['user', 'assistant', 'tool'].includes(e.role) ? e.role : 'system') as Message['role'],
      text: e.content || '',
      tool: e.tool_name,
      at: e.created_at,
      thought: e.status === 'thinking' || undefined,
      ...(typeof e.seq === 'number' ? { seq: e.seq } : {}),
    }));
  }

  async send(chatId: string, text: string): Promise<void> {
    await this.sendWithReceipt(chatId, text);
  }

  async sendWithReceipt(chatId: string, text: string, id?: string, shell?: boolean): Promise<Reply> {
    return send(`/api/v1/sessions/${enc(chatId)}/prompt`, 'POST', { text, queue_if_busy: true, ...(id ? { id } : {}), ...(shell ? { shell: true } : {}) });
  }

  async interrupt(chatId: string): Promise<void> {
    const reply = await send<{ sent?: boolean; waiting?: string }>(`/api/v1/sessions/${enc(chatId)}/interrupt`, 'POST', { request_id: `ui-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}` });
    if (reply?.sent === false) throw nothingToStop(reply);
  }

  async switchModel(chatId: string, agent: Agent, model: string, prepared?: PreparedHandoff): Promise<SwitchResult> {
    const res = await send<{ session_id?: string; new_session_id?: string; after_turn?: boolean }>(`/api/v1/sessions/${enc(chatId)}/switch`, 'POST', {
      target_model: model,
      agent,
      ...prepared,
    });
    const sessionId = res?.new_session_id || res?.session_id;
    return sessionId ? { sessionId, ...(res?.after_turn ? { afterTurn: true } : {}) } : undefined;
  }

  async prepareHandoffSummary(chatId: string, agent: Agent, model: string): Promise<HandoffPrepare> {
    return send<HandoffPrepare>(`/api/v1/sessions/${enc(chatId)}/handoff/prepare`, 'POST', {
      target_model: model,
      agent,
    });
  }

  async generateAiHandoffSummary(chatId: string, inChat = false): Promise<HandoffSummaryResult> {
    return send<HandoffSummaryResult>(`/api/v1/sessions/${enc(chatId)}/handoff/summarize`, 'POST', { in_chat: inChat }, 200000);
  }

  async models(origin?: string): Promise<Model[]> {
    return (await this.modelCatalog(origin)).models;
  }

  async modelCatalog(origin?: string, refresh = false): Promise<ModelCatalog> {
    const params = new URLSearchParams();
    if (origin?.startsWith('wsl:')) params.set('origin', origin);
    if (refresh) params.set('refresh', 'true');
    const query = params.size ? `?${params}` : '';
    const data = await get<{ providers?: ProviderModels[]; agent_found?: boolean | null }>(`/api/v1/model-catalog${query}`, 25000);
    return modelCatalogOf(data.providers, data.agent_found);
  }

  async changes(chatId: string): Promise<Change[]> {
    const data = await get<{ diff?: string }>(`/api/v1/sessions/${enc(chatId)}/changes`)
      .catch((error: unknown) => { throw new ReadFailure(`Could not read what this chat changed: ${error instanceof Error ? error.message : 'the computer did not answer'}`); });
    return diffStats(data.diff || '');
  }

  async proofList(chatId: string): Promise<ProofListResponse> {
    return get<ProofListResponse>(`/api/v1/sessions/${enc(chatId)}/proof`);
  }

  async proofAdd(chatId: string, input: AddProofInput): Promise<{ item: ProofAttachment; summary: ProofSummary }> {
    return send<{ item: ProofAttachment; summary: ProofSummary }>(`/api/v1/sessions/${enc(chatId)}/proof`, 'POST', input);
  }

  async proofReview(chatId: string, proofId: string, state: ProofReviewState, note?: string): Promise<{ item: ProofAttachment; summary: ProofSummary }> {
    return send<{ item: ProofAttachment; summary: ProofSummary }>(
      `/api/v1/sessions/${enc(chatId)}/proof/${enc(proofId)}/review`,
      'PATCH',
      { review_state: state, review_note: note ?? null },
    );
  }

  async proofDelete(chatId: string, proofId: string): Promise<{ deleted: boolean; summary: ProofSummary }> {
    return send<{ deleted: boolean; summary: ProofSummary }>(
      `/api/v1/sessions/${enc(chatId)}/proof/${enc(proofId)}`,
      'DELETE',
    );
  }

  async proofContentBlobUrl(chatId: string, proofId: string): Promise<string> {
    const response = await fetch(`/api/v1/sessions/${enc(chatId)}/proof/${enc(proofId)}/content`, {
      headers: token() ? { Authorization: `Bearer ${token()}` } : {},
      signal: AbortSignal.timeout(15000),
    });
    if (!response.ok) {
      throw new Error(`Could not load proof image (${response.status}). Refresh the proof list and retry.`);
    }
    const blob = await response.blob();
    return URL.createObjectURL(blob);
  }

  async proofContentText(chatId: string, proofId: string): Promise<string> {
    const response = await fetch(`/api/v1/sessions/${enc(chatId)}/proof/${enc(proofId)}/content`, {
      headers: token() ? { Authorization: `Bearer ${token()}` } : {},
      signal: AbortSignal.timeout(15000),
    });
    if (!response.ok) {
      throw new Error(`Could not load proof output (${response.status}). Refresh the proof list and retry.`);
    }
    return response.text();
  }

  async queue(chatId: string): Promise<{ id: string; text: string }[]> {
    const data = await get<{ items?: { id: string; text: string }[] }>(`/api/v1/sessions/${enc(chatId)}/queue`)
      .catch((error: unknown) => { throw new ReadFailure(`Could not read the queued messages: ${error instanceof Error ? error.message : 'the computer did not answer'}`); });
    return data.items || [];
  }

  async approvals(): Promise<Approval[]> {
    const data = await get<{ items?: ApprovalWire[] }>('/api/v1/approvals');
    return (data.items || []).map(approvalFromWire);
  }

  async answer(id: string, answers: QuestionAnswer[]): Promise<void> {
    await send(`/api/v1/approvals/${enc(id)}/answer`, 'POST', { answers });
  }

  async activityFeed(query: ActivityFeedQuery = {}): Promise<ActivityFeedPage> {
    const qs = new URLSearchParams();
    if (query.agent && query.agent !== 'all') qs.set('agent', query.agent);
    if (query.worktree && query.worktree !== 'all') qs.set('worktree', query.worktree);
    if (query.needsAttention) qs.set('needs_attention', 'true');
    if (query.page) qs.set('page', String(query.page));
    if (query.limit) qs.set('limit', String(query.limit));
    const suffix = qs.toString() ? `?${qs.toString()}` : '';
    return get<ActivityFeedPage>(`/api/v1/activity/feed${suffix}`);
  }

  async dismissActivity(request: ActivityDismissRequest): Promise<{ batch: string; dismissed: number }> {
    return send<{ batch: string; dismissed: number }>('/api/v1/activity/dismiss', 'POST', activityDismissBody(request));
  }

  async undoActivityDismiss(batch: string): Promise<void> {
    await send('/api/v1/activity/undo', 'POST', { batch });
  }

  async decide(id: string, allow: boolean, always: boolean | "provider_session"): Promise<void> {
    await send(`/api/v1/approvals/${enc(id)}/decision`, 'POST', { decision: allow ? 'allow' : 'deny', scope: allow && always === 'provider_session' ? 'provider_session' : allow && always ? 'session' : 'once' });
  }

  async launch(agent: Agent, folder: string, model?: string, options?: { worktree?: boolean; branch?: string; effort?: string; profileId?: string }): Promise<string> {
    const data = await send<{ session_id?: string; id?: string }>('/api/v1/sessions/launch', 'POST', {
      agent,
      repo_path: folder,
      model,
      worktree: Boolean(options?.worktree),
      ...(options?.worktree && options?.branch ? { worktree_branch: options.branch } : {}),
      effort: options?.effort,
      ...(options?.profileId ? { profile_id: options.profileId } : {}),
    });
    return data.session_id || data.id || '';
  }

  async projects(): Promise<Project[]> {
    // Every folder a chat can start in, SSH machines and VMs included, each with where it lives.
    return projectsFromRows(await get<ProjectRow[]>('/api/v1/projects?range=all&ssh=true'));
  }

  async archiveProject(id: string, archived: boolean): Promise<void> {
    await send(`/api/v1/projects/${enc(id)}/archive`, 'POST', { archived });
  }

  async deleteChat(id: string, options?: DeleteChatOptions): Promise<void> {
    const query = options?.deleteEverywhere ? '?delete_everywhere=1' : '';
    await send(`/api/v1/sessions/${enc(id)}${query}`, 'DELETE');
  }

  /**
   * The desktop's change notices (see data/changes.ts) over one long-lived request that reopens
   * on its own. After it reopens, everything reloads once: changes may have happened meanwhile.
   * A desktop too old to send notices answers 404 and is asked again rarely.
   */
  onDataChanged(fn: (change: { topics: string[]; deleted?: string[]; chats?: string[] }) => void): () => void {
    let stopped = false;
    let controller: AbortController | null = null;
    const run = async () => {
      let opened = false;
      let wait = 1000;
      while (!stopped) {
        controller = new AbortController();
        try {
          const response = await fetch('/api/v1/changes', { headers: token() ? { Authorization: `Bearer ${token()}` } : {}, signal: controller.signal });
          if (response.status === 404) wait = 60000;
          if (!response.ok || !response.body) throw new Error(`changes ${response.status}`);
          if (opened) fn({ topics: ['*'] });
          opened = true;
          wait = 1000;
          const reader = response.body.getReader();
          const decoder = new TextDecoder();
          let buffer = '';
          for (;;) {
            const { value, done } = await reader.read();
            if (done) break;
            buffer += decoder.decode(value, { stream: true });
            for (let cut = buffer.indexOf('\n\n'); cut >= 0; cut = buffer.indexOf('\n\n')) {
              const block = buffer.slice(0, cut);
              buffer = buffer.slice(cut + 2);
              const data = block.split('\n').filter((line) => line.startsWith('data: ')).map((line) => line.slice(6)).join('\n');
              if (!data) continue;
              try {
                const notice = JSON.parse(data) as { type?: string; topics?: unknown; deleted?: unknown; chats?: unknown };
                if (notice.type === 'changed' && Array.isArray(notice.topics)) {
                  fn({ topics: notice.topics.map(String), deleted: Array.isArray(notice.deleted) ? notice.deleted.map(String) : [], chats: Array.isArray(notice.chats) ? notice.chats.map(String) : undefined });
                }
              } catch { /* a garbled notice is skipped; the next one still arrives */ }
            }
          }
        } catch { /* the desktop is restarting or the link dropped: try again below */ }
        if (stopped) return;
        await new Promise((resolve) => setTimeout(resolve, wait));
        wait = Math.min(wait * 2, 60000);
      }
    };
    void run();
    return () => { stopped = true; controller?.abort(); };
  }

  async command(request: Record<string, unknown>, reply: string, timeoutMs?: number): Promise<Reply> {
    const answer = await send<Reply>('/api/v1/command', 'POST', request, timeoutMs);
    if (answer.type === 'error') throw new CommandError(answer);
    if (answer.type !== reply) throw new Error('Your desktop answered unexpectedly. Update Noyce.');
    return answer;
  }

  async chooseFolder(): Promise<string | null> {
    return (await bridge()?.chooseWorkspace?.()) ?? null;
  }

  async searchMessages(query: string, filters: import('./source').MessageSearchFilters = {}): Promise<import('./source').MessageSearchPage> {
    const params = new URLSearchParams({ q: query });
    if (filters.project) params.set('project', filters.project);
    if (filters.agent) params.set('agent', filters.agent);
    if (filters.from) params.set('from', filters.from);
    if (filters.to) params.set('to', filters.to);
    if (filters.limit != null) params.set('limit', String(filters.limit));
    if (filters.offset != null) params.set('offset', String(filters.offset));
    return get<import('./source').MessageSearchPage>(`/api/v1/search/messages?${params.toString()}`);
  }

  async remoteToggle(): Promise<import('./source').RemoteToggleState> {
    return get<import('./source').RemoteToggleState>('/api/v1/remote/toggle');
  }

  async setRemoteToggle(patch: { enabled?: boolean; auto_on_lock?: boolean }): Promise<import('./source').RemoteToggleState> {
    return send<import('./source').RemoteToggleState>('/api/v1/remote/toggle', 'POST', patch);
  }

  async setChatRemote(id: string, exposed: boolean): Promise<boolean> {
    const res = await send<{ remote_exposed?: boolean }>(`/api/v1/sessions/${enc(id)}/remote`, 'POST', { remote_exposed: exposed });
    return Boolean(res?.remote_exposed);
  }
}
