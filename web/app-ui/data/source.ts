// The one data interface every screen uses. Two implementations read it:
// LocalSource (desktop daemon: Electron and the local browser console) and
// AccountSource (cloud snapshot plus encrypted Remote: website and phone app).
// Screens never call an API directly, so desktop, web and phone cannot drift apart.

export type Agent = 'claude-code' | 'codex' | 'antigravity' | string;
export type ChatState = 'running' | 'waiting' | 'idle';
export type Trust = 'exact' | 'api' | 'estimated' | 'unknown';

export type HandoffSummaryMode = 'ask' | 'ai' | 'noyce';

/** `afterTurn`: the agent is mid-turn and the new model applies from its next turn. */
export type SwitchResult = { sessionId?: string; afterTurn?: boolean } | void;

export type HandoffPrepare = {
  needs_question: boolean;
  trimmed: boolean;
  mode: HandoffSummaryMode;
  outgoing_agent: string;
  outgoing_agent_name: string;
  ai_available: boolean;
  ai_unavailable_reason: string | null;
  /** The outgoing agent can also answer from a throwaway copy of this chat. */
  ai_in_chat?: boolean;
  /** What the next agent gets; missing on desktops before 2.5. */
  brief?: string;
  approx_tokens?: number;
  /** Messages the brief shortens or leaves out. */
  shortened_messages?: number;
};

/** What the person prepared for the next agent. Empty fields clear what waited before. */
export type PreparedHandoff = { handoff_goal?: string; handoff_summary?: string; handoff_brief?: string };

export type HandoffSummaryResult = {
  ok: boolean;
  summary: string;
  agent: string;
  agent_name: string;
  fallback: boolean;
  note: string | null;
};

export interface Chat {
  archived?: boolean;
  /** On top of its project, and always in the list. */
  pinned?: boolean;
  /** Out of the list until then (RFC 3339); it comes back earlier when it needs the person. */
  snoozedUntil?: string;
  id: string;
  title: string;
  agent: Agent;
  model?: string;
  /** False for chats running in another app: Noyce can watch them but not send to them. */
  managed?: boolean;
  /** False when an outside chat cannot move into Noyce, e.g. it started in an IDE or the desktop app. */
  canContinueHere?: boolean;
  /** Where an outside chat runs, e.g. "Claude desktop app". */
  surface?: string;
  /** The chat's one lasting id, the same whichever id it is listed under (from Rust). */
  conversationId?: string;
  /** False for chats that cannot change agent or model (OpenCode). */
  canSwitchModel?: boolean;
  /** The id Noyce gave the chat when it started it, before the agent's own history existed. */
  hostedId?: string;
  /** Other ids this chat answers to (hosts, native sessions); a phone holding an older id still finds it. */
  aliasIds?: string[];
  project: string;
  /** The project's id; older desktops send none. Two projects may share a name. */
  projectId?: string;
  workspace?: string;
  state: ChatState;
  lastAt: string;
  /** When it began. */
  startedAt?: string;
  subagents: Chat[];
  parentSessionId?: string;
  parent?: { id: string; title: string };
  subagentDescription?: string;
  /** True when this chat belongs to a one-task worker or orchestration plan worker. */
  isWorker?: boolean;
  /** Jake started this chat's agent: the first message is his. */
  byJake?: boolean;
  /** Short worker label preferred over a truncated plan title or prompt. */
  workerLabel?: string;
  costUsd?: number;
  costBasis?: Trust;
  profileId?: string;
  profileLabel?: string;
  /** True when the session's PTY process was stopped to free memory. */
  hibernated?: boolean;
  /** Resident memory freed when hibernated, in bytes, if measurable. */
  freedMemoryBytes?: number | null;
  /** How `Send now` delivers into an active turn: background, steer, or interrupt. */
  sendNowMode?: string;
  /** True when the session host can move the active foreground task to the background. */
  canBackground?: boolean;
  /** Number of pending scheduled/queued prompts on this chat. */
  queuedCount?: number;
  /** Whether this chat is exposed to paired Remote/mobile devices when Desktop Remote is on. */
  remoteExposed?: boolean;
}

/**
 * A read that failed, as opposed to one that found nothing: queued messages or a chat's changes
 * that could not be read are never shown as an empty list. The message says what happened and
 * how to recover.
 */
export class ReadFailure extends Error {
  readonly readFailure = true;
}

export interface RemoteToggleState {
  enabled: boolean;
  auto_on_lock: boolean;
  /** Phones show every chat (true) or only the picked ones; null until chosen, missing from an older desktop. */
  share_all?: boolean | null;
  screen_locked: boolean;
  effective_enabled: boolean;
  headless: boolean;
  host_name: string;
}

export interface HibernationSettings {
  enabled: boolean;
  idle_minutes: number;
}

export interface ProviderProfile {
  id: string;
  label: string;
  agent: string;
  config_root: string;
  env_var: string;
  status: 'ready' | 'unavailable';
  sign_in: 'signed_in' | 'signed_out' | 'unavailable' | 'unknown';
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
  /** Plain reason when limits are not tracked, e.g. "Limits are off for Antigravity.". */
  note: string | null;
  /** No reading because exact limits are off for this provider; Settings turns them on. */
  limitsOff?: boolean;
  /** Account label, set only when the provider has more than one signed-in account. */
  account?: string;
  /** Quota origins this card covers: "" for this computer, "wsl:<distro>" for a distro. */
  origins?: string[];
  /** Non-transient subscription expiration or revoked auth status. */
  authState?: 'expired' | 'auth_required' | null;
  /** User-facing explanation when live quota refresh is failing. */
  sourceIssue?: string | null;
  /** Whether this agent is enabled in the selected profile. */
  enabled?: boolean;
}

export interface Today extends Cost {
  tokens: number;
}

/** How many events one page of a chat holds; older pages load as the reader scrolls up. */
export const CHAT_PAGE = 150;

export interface Message {
  id: string;
  role: 'user' | 'assistant' | 'tool' | 'system';
  text: string;
  tool: string | null;
  at: string;
  /** What the agent said while thinking: shown in a quieter style, between its replies. */
  thought?: boolean;
  /** The main chat of this worker sent it, not the person. The daemon says so from its own record, never from the text. */
  fromLead?: boolean;
  /** Jake wrote it here for the person. */
  fromJake?: boolean;
  /** Monotonic SQLite row sequence for persistent Remote catch-up. */
  seq?: number;
  /** Known from its notification only: what the computer sends takes its place. */
  pushed?: boolean;
  /** Only the start of it. */
  cut?: boolean;
}

/** One option an agent offers in a question. */
export interface QuestionChoice { label: string; description?: string }

/** A question an agent asks. The card shows only what the agent declared it supports. */
export interface Question {
  id: string;
  header?: string;
  text: string;
  options: QuestionChoice[];
  multi: boolean;
  /** The agent takes an answer in the person's own words. */
  free_text: boolean;
}

/** The answer to one question: chosen option labels, or one value in the person's own words. */
export interface QuestionAnswer { question_id: string; values: string[] }

export interface Approval {
  id: string;
  chatId: string;
  summary: string;
  nativeSessionScope?: string;
  /** The whole request when one line cannot hold it: an agent's write to GitHub, Slack and the
   * like names the service, the account, the target and the full text. Read it before allowing;
   * no "always" answer covers it. */
  detail?: string;
  /** A request someone sent a bot from Slack, Discord, GitHub or Linear (not an agent tool call). */
  bot?: boolean;
  /** What Jake finished and wants to send; the buttons are under his message about it. */
  jake?: boolean;
  /** Noyce asks before an agent uses an app on the computer. */
  desktop?: boolean;
  /** Set when the agent asks questions instead of asking to run a tool. */
  questions?: Question[];
}

/** An approval as the daemon lists it, locally and over Remote. */
export interface ApprovalWire { id: string; session_id: string; summary?: string; tool?: string; agent?: string; native_session_scope?: string; detail?: string; questions?: Question[] }

export const approvalFromWire = (i: ApprovalWire): Approval => ({
  id: i.id,
  chatId: i.session_id,
  summary: i.questions?.length ? (i.questions.length === 1 ? 'The agent is asking a question' : `The agent is asking ${i.questions.length} questions`) : i.summary || i.tool || 'The agent wants to continue',
  nativeSessionScope: i.native_session_scope,
  ...(i.detail ? { detail: i.detail } : {}),
  bot: i.agent === 'bot',
  ...(i.tool === 'jake_publish' ? { jake: true } : {}),
  ...(i.tool === 'noyce_desktop' ? { desktop: true } : {}),
  ...(i.questions?.length ? { questions: i.questions } : {}),
});

export interface ActivityAttention {
  what: string;
  why: string;
  next_step: string;
}

export interface ActivityItem {
  id: string;
  kind: 'started' | 'approval_waiting' | 'input_waiting' | 'finished' | 'failed' | 'pr_opened' | 'tests_passed' | 'tests_failed' | 'files_changed' | string;
  timestamp: string;
  agent: Agent;
  session_id: string;
  session_title: string;
  worktree: string;
  project: string;
  summary: string;
  files_changed?: number;
  target: 'chat' | 'diff' | string;
  needs_attention: boolean;
  attention?: ActivityAttention;
  /** How many events of this chat the row stands for, when repeats were grouped. */
  repeat?: number;
}

export interface ActivityFeedQuery {
  agent?: string;
  worktree?: string;
  needsAttention?: boolean;
  page?: number;
  limit?: number;
}

export interface ActivityFeedPage {
  items: ActivityItem[];
  total: number;
  page: number;
  limit: number;
  has_more: boolean;
  worktrees: string[];
  agents: string[];
  /** Open items that need the person among those matching the agent and worktree filters. */
  attention?: number;
}

/** Dismiss feed rows by id, or with no ids every row the filters show (Clear all). */
export interface ActivityDismissRequest {
  ids?: string[];
  agent?: string;
  worktree?: string;
  needsAttention?: boolean;
}

/** The daemon's body for a dismiss request (REST and Remote share it). */
export function activityDismissBody(request: ActivityDismissRequest): Record<string, unknown> {
  return {
    ids: request.ids || [],
    ...(request.agent && request.agent !== 'all' ? { agent: request.agent } : {}),
    ...(request.worktree && request.worktree !== 'all' ? { worktree: request.worktree } : {}),
    needs_attention: Boolean(request.needsAttention),
  };
}

interface ReasoningEffort {
  levels: string[];
  default?: string | null;
}

export interface ProviderModels {
  agent: string;
  /** authenticated, configured, signed_out, unavailable or unknown. */
  status?: string;
  /** Why the provider lists what it lists (sign-in, install, catalog state), in plain words. */
  message?: string;
  models?: { model: string; display_name: string; reasoning_effort?: ReasoningEffort; aliases?: string[] }[];
  name?: string;
  /** Whether the CLI is installed where the chat runs; null or absent when Noyce could not check. */
  installed?: boolean | null;
  /** The official install command for that place. */
  install_command?: string;
}

export interface Model {
  agent: Agent;
  id: string;
  name: string;
  reasoningEffort?: ReasoningEffort;
  /** Full model IDs this entry stands for (`claude-opus-5-5` for `opus`), as chats record them. */
  aliases?: string[];
}

export function catalogModels(providers: ProviderModels[] = []): Model[] {
  return providers.flatMap(({ agent, models = [] }) =>
    models.filter(({ model }) => model !== '@default').map(({ model, display_name, reasoning_effort, aliases }) => ({
      agent: agent === 'claude' ? 'claude-code' : agent,
      id: model,
      name: display_name,
      ...(reasoning_effort && { reasoningEffort: reasoning_effort }),
      ...(aliases?.length && { aliases }),
    })),
  );
}

/** Each agent's catalog explanation, for an agent that lists no models, keyed like `Model.agent`. */
export function catalogNotes(providers: ProviderModels[] = []): Record<string, string> {
  const notes: Record<string, string> = {};
  for (const { agent, models = [], message } of providers) {
    if (message && !models.some((m) => m.model !== '@default')) notes[agent === 'claude' ? 'claude-code' : agent] = message;
  }
  return notes;
}

/** Whether an agent's CLI is where a chat runs, keyed like `Model.agent`. */
export type CatalogAgent = { name: string; installed: boolean | null; install: string; message: string };

export function catalogAgents(providers: ProviderModels[] = []): Record<string, CatalogAgent> {
  const agents: Record<string, CatalogAgent> = {};
  for (const p of providers) {
    agents[p.agent === 'claude' ? 'claude-code' : p.agent] = { name: p.name || p.agent, installed: typeof p.installed === 'boolean' ? p.installed : null, install: p.install_command || '', message: p.message || '' };
  }
  return agents;
}

const OFFICIAL_AGENTS: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };

/**
 * The agent picker's rows, one per agent: those with limits, plus every official agent the model
 * catalog knows where the chat runs. Limits only decorate a row, so an agent with no limit
 * reading (a phone without the published snapshot) is still offered.
 */
export function agentRows(limits: readonly { provider: string; name: string }[] | null, catalog: Record<string, CatalogAgent> | null): { provider: string; name: string }[] {
  const rows = [
    ...(limits || []).map((p) => ({ provider: p.provider, name: p.name })),
    ...Object.keys(catalog ?? {}).filter((key) => key in OFFICIAL_AGENTS).map((key) => ({ provider: key, name: OFFICIAL_AGENTS[key] })),
  ];
  return rows.filter((r, i) => rows.findIndex((q) => q.provider === r.provider) === i);
}

/**
 * The catalog's reply in the console's terms. `agentFound` is the desktop's answer to whether any
 * agent can start where the chat runs (Rust: model_catalog::agent_found); an older desktop sends
 * none, which counts as not known, so "no agent" is never said on a guess.
 */
export function modelCatalogOf(providers: ProviderModels[] = [], agentFound?: unknown): ModelCatalog {
  const agents = catalogAgents(providers);
  // A list that names an installed agent has found one, whatever else the reply says.
  const found = Object.values(agents).some((a) => a.installed === true) || (typeof agentFound === 'boolean' ? agentFound : null);
  return { models: catalogModels(providers), notes: catalogNotes(providers), agents, agentFound: found };
}

/**
 * How the agent picker shows an agent: a CLI surely missing where the chat runs is left out, but
 * an existing chat keeps its own agent, shown disabled with the reason. Unknown is shown.
 */
export function pickerRow(installed: boolean | null | undefined, own: boolean, existingChat: boolean): 'show' | 'disabled' | 'hidden' {
  if (installed !== false) return 'show';
  return own && existingChat ? 'disabled' : 'hidden';
}

/** Models plus the reason an agent lists none, and which CLIs are there, for where a chat runs. */
export type ModelCatalog = { models: Model[]; notes: Record<string, string>; agents?: Record<string, CatalogAgent>; agentFound?: boolean | null };

export interface Change {
  file: string;
  added: number;
  removed: number;
  /** Unified diff hunks for this file. */
  patch: string;
  /** Listed from the file status only (the whole diff was too big); its diff loads when opened. */
  pending?: boolean;
  /** False when the daemon listed a file without measuring its line counts. */
  countsKnown?: boolean;
  /** For a pending file: what happened to it. */
  state?: 'changed' | 'new' | 'deleted' | 'renamed';
  /** Git's view of the file, as a git client shows it. */
  git?: { state: string; staged: boolean; unstaged: boolean; oldPath?: string; binary: boolean };
  /** Set for what one turn of a chat changed, which is not what the folder holds now. */
  turn?: { id: string; chat: string; note: string; changes: Change[] };
}

/** The checked-out branch of a chat's folder. */
export interface GitBranch {
  name: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
}

export interface GitBranchDetail {
  name: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  current: boolean;
}

export interface GitStashEntry {
  reference: string;
  sha: string;
  message: string;
  branch: string;
  created_at: string;
  noyce: boolean;
}

export interface GitLogEntry {
  sha: string;
  full_sha: string;
  subject: string;
  author: string;
  committed_at: string;
}

export interface Project {
  id: string;
  name: string;
  folder: string;
  archived: boolean;
  /** Where the folder lives (this computer, a WSL distro or an SSH machine), as the desktop says. */
  place?: Place;
}

export type Range = 'today' | '7d' | '30d' | 'all';

/** A cost total: null when none of its usage has a known price, with how many turns have none. */
export interface Cost { costUsd: number | null; basis: Trust; unpriced?: number }

export interface Insights extends Cost {
  tokens: number;
  cacheSavedUsd: number;
  days: { date: string; tokens: number; level: number }[];
  activeDays: number;
  streak: number;
  agents: (Cost & { name: string; planUsd: number; multiplier: number | null })[];
  projects: (Cost & { name: string; chats: number; tokens: number })[];
  /** The person's computers, where there are several. */
  computers?: InsightsComputer[];
}

/** One of the computers Insights adds up. */
export interface InsightsComputer {
  id: string;
  name: string;
  /** Whether it answered now. */
  on: boolean;
  /** One that did not counts as it was then; null when it never told what it used. */
  as_of: string | null;
}

/** The desktop's settings API. Local on the desktop; relayed over encrypted Remote elsewhere. */
export interface DesktopApi {
  /** The source this is the settings side of, when it has one. */
  owner?: ChangeFeed;
  get<T>(path: string): Promise<T>;
  /** `timeoutMs` replaces the usual minute for work that takes longer, like a download. */
  post<T>(path: string, body?: unknown, timeoutMs?: number): Promise<T>;
  put<T>(path: string, body?: unknown): Promise<T>;
  del<T>(path: string, body?: unknown): Promise<T>;
  /** Raw file download (for exports). */
  file(path: string): Promise<Blob>;
}

import type { ChangeFeed } from './changes';
import type { HostCapabilities, PairedHost, SwitchOffer } from './host-selection';
import type { Place } from './new-chat-place';
import type { Outbox } from './outbox';
export type { HostCapabilities, PairedHost, SwitchOffer };

/** How the account source reaches the desktop; absent for the local source. */
export interface Connection {
  readonly state: 'signed-out' | 'finding' | 'no-desktop' | 'approving' | 'connecting' | 'ready' | 'offline';
  readonly desktopName: string;
  readonly desktopId?: string;
  readonly hosts?: PairedHost[];
  readonly capabilities?: HostCapabilities | null;
  /** Why the link is not ready, in plain words (empty when it is, or when nothing is known). */
  readonly reason?: string;
  /** Why this device is signed out, when nobody pressed Sign out here. */
  readonly signedOutNote?: string;
  /** Drops the current link and builds a new one now. */
  reconnect?(): void;
  /** Switches to another paired desktop host. */
  selectHost?(desktopId: string): void;
  /** Whether a computer is in the account now. Rejects when the account does not answer. */
  hasHost?(desktopId: string): Promise<boolean>;
  /** Another computer to ask about while the selected one does not answer; set once per outage. */
  readonly switchOffer?: SwitchOffer | null;
  /** Stays with the selected computer: nothing more is asked until it has answered and gone again. */
  keepWaiting?(): void;
  /** Removes a desktop from the account (one that is gone or was set up again). */
  forgetHost?(desktopId: string): Promise<void>;
  onChange(fn: () => void): () => void;
}

/** The signed-in account on the website and phone. */
export interface AccountInfo {
  email(): Promise<string | null>;
  signOut(): Promise<void>;
}

/** A reply in the desktop command protocol. */
export type Reply = Record<string, unknown> & { type: string };

/** A refusal from the desktop that keeps the whole reply, so `code` and extra fields reach the screen. */
export class CommandError extends Error {
  readonly reply: Reply;
  constructor(reply: Reply) {
    super(typeof reply.message === 'string' ? reply.message : 'Your desktop refused that.');
    this.name = 'CommandError';
    this.reply = reply;
  }
}

/** The structured reply behind a failed command, when the desktop sent one. */
export function commandReply(cause: unknown): Reply | null {
  return cause instanceof CommandError ? cause.reply : null;
}

/** True when the desktop refused because the agent is mid-turn (code `busy`), which the turn's end settles. */
export function isBusyRefusal(cause: unknown): boolean {
  return errorCode(cause) === 'busy';
}

/** The code the computer gave with a refusal, over the link or over HTTP; '' without one. */
export function errorCode(cause: unknown): string {
  return String(commandReply(cause)?.code ?? (cause as { code?: unknown } | null)?.code ?? '');
}

export interface MessageSearchFilters {
  project?: string;
  agent?: string;
  from?: string;
  to?: string;
  limit?: number;
  offset?: number;
}

export interface MessageSearchHit {
  event_id: string;
  chat_id: string;
  title: string;
  project_id: string;
  project: string;
  agent: string;
  role: string;
  timestamp: string;
  snippet: string;
}

export interface MessageSearchPage {
  query: string;
  hits: MessageSearchHit[];
  total: number;
  has_more: boolean;
  indexing: boolean;
}

/** Options when deleting a chat. */
export interface DeleteChatOptions {
  /** When true, also remove the agent's own local session history files on this computer. */
  deleteEverywhere?: boolean;
}

export interface Source {
  /** "local" on the desktop, "account" on the website and phone. */
  readonly kind: 'local' | 'account';
  /** The signed-in account; only on the website and phone. */
  readonly account?: AccountInfo;
  /** The website demo on made-up data: panes show as on the desktop, with nothing to connect to. */
  readonly demo?: boolean;
  chats(): Promise<Chat[]>;
  limits(): Promise<ProviderLimits[]>;
  today(): Promise<Today>;
  /** Display name for the greeting, or null when unknown. */
  userName(): Promise<string | null>;
  /**
   * The newest page of a chat, or the page just before the event `before` (older history loads as you scroll up).
   * `limit` asks for fewer of the newest events, so a chat already on screen fetches only its end.
   */
  messages(chatId: string, before?: string, limit?: number): Promise<Message[]>;
  /**
   * Part of a chat: up to `lead` messages before the event `id`, then `limit` from that one on.
   * Empty when the chat no longer has it.
   */
  messagesAround?(chatId: string, id: string, lead: number, limit: number): Promise<Message[]>;
  send(chatId: string, text: string): Promise<void>;
  /** Returns the actual delivery receipt so queued work is not shown as already sent. */
  /** `id` makes a retry idempotent: the computer answers a repeated id instead of delivering twice. */
  /** `shell` marks `text` as a `!` shell command: the computer asks the agent to run it under its own sandbox and approvals. */
  /** Status `waiting`: the computer cannot be reached, and the message waits in `outbox`. */
  sendWithReceipt?(chatId: string, text: string, id?: string, shell?: boolean): Promise<Reply>;
  interrupt(chatId: string): Promise<void>;
  /** Moves the conversation to another model, carrying it over. */
  switchModel(chatId: string, agent: Agent, model: string, prepared?: PreparedHandoff): Promise<SwitchResult>;
  prepareHandoffSummary?(chatId: string, agent: Agent, model: string): Promise<HandoffPrepare>;
  generateAiHandoffSummary?(chatId: string, inChat?: boolean): Promise<HandoffSummaryResult>;
  /** Models the CLIs report where a chat runs: `wsl:<distro>` for a WSL distro, this computer otherwise. */
  models(origin?: string): Promise<Model[]>;
  /** The same, with each empty provider's explanation. */
  /** `refresh` checks again for CLIs installed since the last look. */
  modelCatalog?(origin?: string, refresh?: boolean): Promise<ModelCatalog>;
  changes(chatId: string): Promise<Change[]>;
  queue(chatId: string): Promise<{ id: string; text: string }[]>;
  approvals(): Promise<Approval[]>;
  activityFeed?(query?: ActivityFeedQuery): Promise<ActivityFeedPage>;
  /** Hides feed rows on every device; resolves with the batch id that Undo restores. */
  dismissActivity?(request: ActivityDismissRequest): Promise<{ batch: string; dismissed: number }>;
  undoActivityDismiss?(batch: string): Promise<void>;
  decide(id: string, allow: boolean, always: boolean | "provider_session"): Promise<void>;
  /** Answers a question request; the agent receives the answers as if typed in its terminal. */
  answer?(id: string, answers: QuestionAnswer[]): Promise<void>;
  /** Starts a new chat in a folder; returns its id. */
  launch(agent: Agent, folder: string, model?: string, options?: { worktree?: boolean; branch?: string; effort?: string; profileId?: string }): Promise<string>;
  /** Asks the desktop for a folder; null when cancelled or not available here. */
  chooseFolder(): Promise<string | null>;
  /** Recent projects with their folders, most recent first. */
  projects(): Promise<Project[]>;
  /** Hides a project from lists; its usage still counts. */
  archiveProject(id: string, archived: boolean): Promise<void>;
  /** Deletes chats from Noyce. Usage records stay, so totals never change. */
  deleteChat(id: string, options?: DeleteChatOptions): Promise<void>;
  /** Which agent to suggest if `current` runs out, from the user's fallback order (Rust). */
  suggestion(current: Agent): Promise<Agent | null>;
  /** All computers of the person together, or the one with this id. */
  insights(range: Range, computer?: string): Promise<Insights>;
  /**
   * One request in the desktop's command protocol (the same one encrypted Remote speaks),
   * resolved by the reply of type `reply`. Files, artifacts, the agent terminal, attachments,
   * schedules, setup, resume and worktree actions all go through here, so every platform
   * gets the same features. Rejects with the desktop's message on an error reply.
   */
  command(request: Record<string, unknown>, reply: string, timeoutMs?: number): Promise<Reply>;
  /** On a phone or browser: reads Jake from the account while his screen is open. Answers how to stop. */
  openJake?(): () => void;
  connection?: Connection;
  /** Messages that wait on this device until the computer can be reached. */
  outbox?: Pick<Outbox, 'items' | 'sending' | 'editing' | 'onChange' | 'needs' | 'agree' | 'hold' | 'remove' | 'restore' | 'send'>;
  /** When the desktop last produced the data being shown (ISO time), if known. */
  dataAsOf?(chatId?: string): string | undefined;
  /** True when an offline-cached chat has older messages on the desktop that were not saved locally. */
  hasMoreOfflineMessages?(chatId: string): boolean;
  /** The copy of a chat saved on this device, to show until the computer has answered. */
  savedMessages?(chatId: string): Promise<Message[] | null>;
  /** Full-text searches messages across all non-deleted chats on the desktop. */
  searchMessages?(query: string, filters?: MessageSearchFilters): Promise<MessageSearchPage>;
  /** Reads this host's Desktop Remote toggle settings. */
  remoteToggle?(): Promise<RemoteToggleState>;
  /** Updates this host's Desktop Remote toggle settings. */
  setRemoteToggle?(patch: { enabled?: boolean; auto_on_lock?: boolean; share_all?: boolean }): Promise<RemoteToggleState>;
  /** Marks or unmarks a chat as exposed to paired Remote/mobile devices. */
  setChatRemote?(id: string, exposed: boolean): Promise<boolean>;
  /** Over Remote: how many chats on the computer are not shared with it, once known, and whether the last list request failed. */
  remoteSharing?(): { unshared: number; failed?: boolean } | null;
  /** Why a chat's latest messages (or, without one, any chat's) are not saved for offline reading. */
  offlineSaveProblem?(chatId?: string): string | undefined;
  /** Null when the desktop is not reachable from here. */
  desktop: DesktopApi | null;
  /**
   * Changes made anywhere (another window, the phone, an agent's action), as the desktop
   * announces them. Views listen through `useDataChanged` in data/changes.ts.
   */
  onDataChanged?(fn: (change: { topics: string[]; deleted?: string[]; chats?: string[] }) => void): () => void;
  /** Pushed terminal output frames (`terminal_output`) when subscribed over Remote. */
  onTerminalOutput?(fn: (frame: { session_id: string; data_b64: string; cols?: number; rows?: number }) => void): () => void;
}

// Scratch and agent work folders, temp folders and home-level folders are not projects.
const NOT_A_PROJECT = /^(scratch-|scratchpad$|agent-a[0-9a-f]{6,}|antigravity-[0-9a-f-]{6,}$|codex-cwd$|Temporary folders$|Codex chats$|unknown$|te?mp$|tmp[-_.]|downloads$|desktop$|documents$|appdata$|system32$|onedrive$|\.)/i;

/** Scratch, temp and per-agent folders are hidden from the project tree by default. */
export function isHiddenProject(name: string): boolean {
  return NOT_A_PROJECT.test(name);
}

export interface ProjectReportRow { name: string; sessions: number; total_tokens?: number | null; cost_usd?: number | null; priced_turns?: number; unpriced_turns?: number }

/** A cost total as the daemon counted it: null when none of its usage has a known price, so it is never shown as zero.
 * Exact only when the daemon says every call was priced exactly (`basis`). A desktop too old to send the counts
 * gives no way to tell a real zero from usage with no price, so a zero from it is not known either. */
export function reportCost(usd: number | null | undefined, priced?: number, unpriced?: number, basis?: string): Cost {
  if (priced == null && unpriced == null) return usd ? { costUsd: usd, basis: 'estimated' } : { costUsd: null, basis: 'unknown' };
  const missing = unpriced ?? 0;
  if (missing > 0) return { costUsd: (priced ?? 0) === 0 ? null : usd ?? 0, basis: 'unknown', unpriced: missing };
  return { costUsd: usd ?? 0, basis: basis === 'exact' ? 'exact' : 'estimated' };
}

/** Insights project list from report rows. Desktop and Remote both use it so they cannot disagree:
 * folders sharing a name are added up, scratch folders hidden, the twelve costliest kept. */
export function projectTotals(rows: ProjectReportRow[]): Insights['projects'] {
  const byName = new Map<string, { name: string; chats: number; tokens: number; usd: number; priced: number; unpriced: number; counted: boolean }>();
  for (const row of rows) {
    if (isHiddenProject(row.name)) continue;
    const p = byName.get(row.name) || { name: row.name, chats: 0, tokens: 0, usd: 0, priced: 0, unpriced: 0, counted: false };
    p.chats += row.sessions;
    p.tokens += row.total_tokens || 0;
    p.usd += row.cost_usd || 0;
    p.priced += row.priced_turns || 0;
    p.unpriced += row.unpriced_turns || 0;
    // Desktops before the counts send none: their zero cannot be told from usage with no price.
    p.counted ||= row.priced_turns != null || row.unpriced_turns != null;
    byName.set(row.name, p);
  }
  return [...byName.values()]
    .sort((a, b) => b.usd - a.usd)
    .slice(0, 12)
    .map(({ name, chats, tokens, usd, priced, unpriced, counted }) => ({ name, chats, tokens, ...(counted ? reportCost(usd, priced, unpriced) : reportCost(usd)) }));
}

/** What the daemon says about usage, as the Insights page shows it. */
export function insightsFrom(raw: object): Insights {
  type Totals = { total_cost_usd?: number; priced_turns?: number; unpriced_turns?: number };
  const said = raw as {
    timeline?: Totals & { total_tokens?: number; cost_basis?: string; total_cache_savings_usd?: number; providers?: (Totals & { provider: string })[] };
    roi_by_provider?: { provider: string; plan_usd: number; monthly_plan_usd?: number; multiplier: number }[];
    activity_heatmap?: { days: { date: string; total_tokens: number; level: number }[]; stats: { active_days: number; current_streak: number } };
    projects?: ProjectReportRow[];
    computers?: InsightsComputer[];
  };
  const t = said.timeline || {};
  const heat = said.activity_heatmap;
  const roi = new Map((said.roi_by_provider || []).map((r) => [r.provider, r]));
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
    projects: projectTotals(said.projects || []),
    computers: said.computers,
  };
}

/** Whose usage the widgets show, or null for that of one computer. One that never told what it used is not in it. */
export function countedComputers(computers: InsightsComputer[] | undefined): string | null {
  if (!computers || computers.length < 2) return null;
  const counted = computers.filter((it) => it.on || it.as_of).length;
  return counted === computers.length ? 'All computers' : `${counted} of ${computers.length} computers`;
}

/** Why Stop had nothing to stop. An agent waiting on a question in its terminal is not working, and
 *  Stop does not answer the question for it, so the message says where to answer it. */
export function nothingToStop(reply: Record<string, unknown> | null | undefined): Error {
  switch (reply?.waiting) {
    case 'permission': return new Error('The agent is not working: it is waiting for your permission in its terminal. Open the agent terminal to allow or deny it.');
    case 'trust_folder': return new Error('The agent is not working: it is waiting for you to trust this folder. Use Trust folder, or answer in the agent terminal.');
    case 'setup': return new Error('The agent is not working: it is waiting for an answer in its terminal (an update, sign-in or folder question). Open the agent terminal to answer it.');
    default: return new Error('Nothing was running to stop. The agent had already finished its turn, or its terminal is closed.');
  }
}
