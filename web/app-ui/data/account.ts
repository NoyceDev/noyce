// AccountSource: the website and phone app. Live over the encrypted Remote channel while the
// desktop is reachable; otherwise the last snapshot the desktop published to the account.
import { supabase } from '../../lib/supabase';
import { clearWidgets, hasWidgets, publishWidgetSnapshot, type WidgetJake } from '../../lib/widget-bridge';
import { forgetDevice, forgetJake } from '../../lib/remote-device';
import { keepPushSealed, removeDevicePushBeforeSignOut } from '../../lib/notifications';
import { RECONNECT_AFTER_AWAY_MS, RemoteLink } from './remote';
import { remoteTiming } from './remote-timing';
import { announceChange } from './changes';
import { mergeMessagesDelta, mergeSessionsDelta } from './delta-sync';
import { chatFromRow, limitsFromViews, type RawProvider, type RawSession, type RawWindow } from './local';
import {
  isOfflineHistoryEnabled,
  offlineChatStore,
  OFFLINE_ATTACHMENT_MAX_BYTES,
  OFFLINE_CHAT_LIMIT,
  type CachedAttachmentPayload,
  type OfflineSave,
  type OfflineScope,
} from './offline-history';
import { attachmentPreviewKind, browserDraws } from '../shell/sources';
import { ReadFailure, CHAT_PAGE, modelCatalogOf, type ModelCatalog, isHiddenProject, projectTotals, reportCost, type ProjectReportRow, type ProviderModels, type ActivityDismissRequest, type ActivityFeedPage, type ActivityFeedQuery, activityDismissBody, type Agent, type Approval, type Change, type Chat, type DeleteChatOptions, type DesktopApi, type Insights, type Message, type Model, type Project, type ProviderLimits, type Range, type Reply, type Source, type Today, type Trust, nothingToStop, type ApprovalWire, approvalFromWire, type QuestionAnswer, type HandoffPrepare, type HandoffSummaryResult, type PreparedHandoff, type SwitchResult } from './source';
import { diffStats } from './local';
import { drafts } from '../ui/drafts';
import type { HostCapabilities } from './host-selection';
import { timeZone } from './jake';
import { JakeSealed } from './jake-sealed';
import { doOnce } from './once';
import { clearOutbox, Outbox } from './outbox';
import { chatMatches, mergeSnapshotChats } from './snapshot-chats';
import { pushedByJake, takePushed } from './pushed-chat';
import { keepPushed } from '../../lib/pushed';
import { tappedOn } from '../../lib/tapped';
import { projectsFromRows, type ProjectRow } from './new-chat-place';

const ARTIFACT_IMAGES_KEY = '\u0000artifact-images';

type Snapshot = {
  generated_at?: string;
  host_name?: string;
  headless?: boolean;
  remote_enabled?: boolean;
  active_profile_id?: string;
  active_profile_name?: string;
  sessions?: RawSession[];
  waiting?: { id?: string; agent?: string; session_id?: string; host_name?: string; profile_name?: string; remaining_secs?: number }[];
  projects_by_timeline?: Record<string, ProjectReportRow[] | undefined>;
  quota?: (RawWindow & { provider: string; plan?: string | null; state?: string; expired?: boolean; used_pct?: number | null })[];
  timelines?: Record<string, { total_tokens?: number; total_cost_usd?: number; priced_turns?: number; unpriced_turns?: number; cost_basis?: string; total_cache_savings_usd?: number; providers?: { provider: string; total_cost_usd: number; priced_turns?: number; unpriced_turns?: number }[] } | undefined>;
  activity_heatmap?: { days: { date: string; total_tokens: number; level: number }[]; stats: { active_days: number; current_streak: number } };
  roi_by_timeline?: Record<string, { roi_by_provider?: { provider: string; plan_usd: number; monthly_plan_usd?: number; multiplier: number }[] }>;
};

const NAMES: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };
/** Said instead of zero when neither the desktop nor its published snapshot has usage totals. */
const USAGE_UNAVAILABLE = 'Usage is not available here. Connect to your desktop, or turn on Settings > Account > Publish usage to your account in Noyce on it.';
const LAST_LINK_KEY = 'noyce-last-link';

function readLastLink(): OfflineScope | null {
  try {
    const raw = typeof localStorage !== 'undefined' ? localStorage.getItem(LAST_LINK_KEY) : null;
    if (!raw) return null;
    // The link keeps its last one in the same place, under its own name for the computer.
    const parsed = JSON.parse(raw) as Partial<OfflineScope> & { desktop?: string };
    const desktopId = parsed.desktopId ?? parsed.desktop;
    if (typeof parsed.owner === 'string' && parsed.owner && typeof desktopId === 'string' && desktopId) {
      return { owner: parsed.owner, desktopId };
    }
  } catch { /* localStorage unavailable */ }
  return null;
}

function writeLastLink(scope: OfflineScope | null): void {
  try {
    if (typeof localStorage === 'undefined') return;
    if (scope) localStorage.setItem(LAST_LINK_KEY, JSON.stringify(scope));
    else localStorage.removeItem(LAST_LINK_KEY);
  } catch { /* localStorage unavailable */ }
}

/** The conversation with Jake, among the chats a message can wait for. */
const JAKE = 'jake';

/** Whether the Noyce there tells Jake that a message waited. Remembered, for while it is away. */
function jakeTakesLate(desktopId: string | undefined, now: HostCapabilities | null): boolean {
  const key = `noyce-jake-late:${desktopId}`;
  try {
    if (now) localStorage.setItem(key, String(now.features.jake_late === true));
    return localStorage.getItem(key) === 'true';
  } catch { return now?.features.jake_late === true; }
}

export class AccountSource implements Source {
  readonly kind = 'account' as const;
  readonly link: RemoteLink;
  readonly connection: RemoteLink;
  readonly desktop: DesktopApi | null = null;
  readonly account = {
    email: async () => (await supabase.auth.getSession()).data.session?.user.email ?? null,
    signOut: async () => {
      const { data: { session } } = await supabase.auth.getSession();
      if (session) {
        // First, while the session can still authorize it; a failure or timeout never blocks signing out.
        await removeDevicePushBeforeSignOut();
        await forgetDevice(session.user.id, this.link.desktopId || undefined).catch(() => undefined);
      }
      this.jake = null;
      this.jakeHere = null;
      this.sealedJake.forget();
      await forgetJake().catch(() => undefined);
      await offlineChatStore?.clearAll?.().catch(() => undefined);
      await clearOutbox();
      drafts.clearAll();
      writeLastLink(null);
      this.widgetJake = null;
      clearWidgets();
      // This device only. Ending every sign-in is a step of its own that says so (lost-device.ts).
      await supabase.auth.signOut({ scope: 'local' });
      this.chatCursors.clear();
      this.ownerId = '';
      this.forgetHost({ owner: '', desktopId: '' });
      this.link.reconnect();
    },
  };
  private snapshot: Snapshot | null = null;
  private snapshotAt = 0;
  private snapshotHostId = '';
  private ownerId = '';
  private offlineSavedAt: Record<string, string> = {};
  private offlineHasMore: Record<string, boolean> = {};
  private newestOfflineSavedAt: string | undefined;
  private dirtyChats = new Set<string>();
  private syncing = false;
  private saving: Promise<void> = Promise.resolve();
  private sessionsCursor = '';
  private chatCursors = new Map<string, { desktopId: string; cursor: string; lastTurn?: number; lastSeq?: number; messages: Message[] }>();
  /** The account and computer the list, cursor, titles and saved-copy state below belong to. */
  private host: OfflineScope = { owner: '', desktopId: '' };
  /** Chats on the selected computer that exist but are not shown on phones; null until it says. */
  private unsharedCount: number | null = null;
  /** The last live chat list request failed (timed out or errored), so an empty list says nothing. */
  private chatsFailed = false;
  /** Why a chat's latest messages are not saved for offline reading, by chat. */
  private saveFailures = new Map<string, string>();

  /** The account and computer selected now, as far as this device knows. */
  private currentHost(): OfflineScope {
    const last = readLastLink();
    return { owner: this.ownerId || last?.owner || '', desktopId: this.link.desktopId || last?.desktopId || '' };
  }

  private static sameHost(a: OfflineScope, b: OfflineScope): boolean {
    return a.desktopId === b.desktopId && (!a.owner || !b.owner || a.owner === b.owner);
  }

  /** Clears everything kept about the previous computer so another one never shows it. */
  private forgetHost(next: OfflineScope) {
    this.host = next;
    this.liveChats = null;
    this.sessionsCursor = '';
    this.unsharedCount = null;
    this.chatsFailed = false;
    this.titles.clear();
    this.dirtyChats.clear();
    this.saveFailures.clear();
    this.offlineSavedAt = {};
    this.offlineHasMore = {};
    this.newestOfflineSavedAt = undefined;
  }

  /** The selected host, after dropping state that belonged to a different one. */
  private syncHost(): OfflineScope {
    const now = this.currentHost();
    if (!AccountSource.sameHost(this.host, now)) this.forgetHost(now);
    else if (now.owner && !this.host.owner) this.host = now;
    return this.host;
  }

  /** Whether `host` is still the selected one: an answer for another computer is dropped. */
  private stillHost(host: OfflineScope): boolean {
    return AccountSource.sameHost(host, this.currentHost()) && AccountSource.sameHost(host, this.host);
  }

  /**
   * Saves a chat for offline reading and records the result. The saved time and retry state change
   * only once the copy is committed; a failure keeps the chat marked for the next save.
   */
  private async persistChat(scope: OfflineScope, chatId: string, hasMore: boolean, write: () => Promise<OfflineSave>): Promise<boolean> {
    let result: OfflineSave;
    try {
      result = await write();
    } catch (error) {
      if (this.stillHost(scope)) {
        this.dirtyChats.add(chatId);
        const detail = error instanceof Error && error.message ? ` (${error.message.replace(/\.$/, '')})` : '';
        this.saveFailures.set(chatId, `This chat could not be saved on this device for offline reading${detail}. Free some storage on this device; Noyce tries again on the next update.`);
      }
      return false;
    }
    if (!this.stillHost(scope)) return result.saved;
    if (result.saved) {
      this.offlineSavedAt[chatId] = result.savedAt;
      this.offlineHasMore[chatId] = hasMore;
      this.saveFailures.delete(chatId);
      return true;
    }
    if (result.reason === 'unavailable') {
      this.saveFailures.set(chatId, 'This browser cannot store chats for offline reading, so this chat is only available while your computer is connected.');
    }
    return false;
  }

  /** Why the latest messages of a chat (or, without one, any chat) are not saved for offline reading. */
  offlineSaveProblem(chatId?: string): string | undefined {
    this.syncHost();
    if (chatId) return this.saveFailures.get(chatId);
    return this.saveFailures.values().next().value;
  }

  /** How many chats on the selected computer are not shown on phones, once it has said. */
  remoteSharing(): { unshared: number; failed?: boolean } | null {
    this.syncHost();
    if (this.chatsFailed) return { unshared: this.unsharedCount ?? 0, failed: true };
    return this.unsharedCount === null ? null : { unshared: this.unsharedCount };
  }

  /** Messages written while the computer cannot be reached; see data/outbox.ts. */
  readonly outbox: Outbox;

  /**
   * What is Jake's goes to a computer sealed with his key when this device has it, and a notification
   * of his is sealed only for a push key that arrived that way: the key is handed over again whenever
   * a session with his key starts.
   */
  private readonly sealedJake = new JakeSealed({
    host: () => this.link.desktopId,
    opened: () => { void keepPushSealed((request, reply) => this.command(request, reply)).catch(() => undefined); },
  });

  constructor(link = new RemoteLink()) {
    this.link = link;
    this.connection = link;
    link.jake = (value, type, timeoutMs, raw) => this.sealedJake.ask(value, type, timeoutMs, raw);
    // Signed out, here or from another device: whoever signs in next may be another account.
    link.onChange(() => { if (link.state === 'signed-out') this.sealedJake.forget(); });
    this.outbox = new Outbox({
      scope: () => this.resolveScopeSync(),
      // A yes to Jake counts only when it goes out as it is written: while the link comes back the
      // request itself waits those few seconds, as every one does.
      // With his key on this device a message waits in the account instead, where any of his computers finds it.
      ready: (chatId) => this.live || (chatId === JAKE && (this.jakeHere?.useful === true || ['connecting', 'finding'].includes(this.link.state))),
      receipts: () => this.link.capabilities?.features.receipts === true,
      keeps: (chatId) => chatId !== JAKE || jakeTakesLate(this.resolveScopeSync()?.desktopId, this.link.capabilities),
      deliver: ({ id, chatId, text, at, replyTo }) => (chatId === JAKE
        ? this.link.request({ type: 'jake', op: 'say_late', id, text, written: new Date(at).toISOString(), zone: timeZone(), ...(replyTo ? { reply_to: replyTo } : {}) }, 'jake')
        : this.deliver(chatId, text, id)),
    });
    const waiting = () => { jakeTakesLate(this.link.desktopId, this.link.capabilities ?? null); void this.outbox.reload(); if (this.live) void this.outbox.flush(); };
    this.link.onChange(waiting);
    waiting();
    this.link.start();
  }

  private resolveScopeSync(): OfflineScope | null {
    const last = readLastLink();
    const desktopId = this.link.desktopId || last?.desktopId || '';
    const owner = this.ownerId || last?.owner || '';
    return owner && desktopId ? { owner, desktopId } : null;
  }

  private async resolveScope(): Promise<OfflineScope | null> {
    const desktopId = this.link.desktopId;
    if (!desktopId) return null;
    if (!this.ownerId) {
      const { data: { session } } = await supabase.auth.getSession().catch(() => ({ data: { session: null } }));
      if (session?.user.id) this.ownerId = session.user.id;
    }
    if (!this.ownerId) return null;
    const scope = { owner: this.ownerId, desktopId };
    writeLastLink(scope);
    return scope;
  }

  dataAsOf(chatId?: string): string | undefined {
    this.syncHost();
    if (chatId && this.offlineSavedAt[chatId]) return this.offlineSavedAt[chatId];
    if (!this.live && this.newestOfflineSavedAt) return this.newestOfflineSavedAt;
    return this.snapshot?.generated_at;
  }

  hasMoreOfflineMessages(chatId: string): boolean {
    return Boolean(this.offlineHasMore[chatId]);
  }

  get live(): boolean {
    return this.link.state === 'ready';
  }

  /**
   * Changes the desktop announces over the live link, plus one "reload everything" each time
   * the link comes back, since changes made while it was down were not heard.
   */
  onDataChanged(fn: (change: { topics: string[]; deleted?: string[]; chats?: string[] }) => void): () => void {
    let wasLive = this.live;
    const stopLink = this.link.onChange(() => {
      const live = this.live;
      if (live && !wasLive) fn({ topics: ['*'] });
      wasLive = live;
    });
    const stopNotices = this.link.onDataChanged((change) => {
      if (change.cursor && change.cursor === this.sessionsCursor && !change.deleted.length && !change.chats?.length) return;
      // A deleted chat must not come back from the last list this phone kept.
      if (change.deleted.length && this.liveChats) this.liveChats = this.liveChats.filter((c) => !change.deleted.includes(c.id) && !change.deleted.includes(c.hostedId || ''));
      if (change.deleted.length) {
        void this.resolveScope().then((scope) => {
          if (!scope) return;
          for (const id of change.deleted) {
            this.chatCursors.delete(id);
            void offlineChatStore.deleteChat(scope, id).catch(() => undefined);
          }
        });
      }
      if (change.topics.includes('messages') && change.chats?.length) {
        for (const id of change.chats) this.dirtyChats.add(id);
      }
      fn(change);
    });
    return () => { stopLink(); stopNotices(); };
  }

  onTerminalOutput(fn: (frame: { session_id: string; data_b64: string; cols?: number; rows?: number }) => void): () => void {
    return this.link.onTerminalOutput(fn);
  }

  private snapRead: { host: string; promise: Promise<Snapshot> } | null = null;

  /**
   * The newest snapshot for the selected desktop (or newest desktop), cached for 20 seconds. The
   * lists, limits, totals and projects all ask for it together on a refresh: one lookup serves them.
   */
  private snap(): Promise<Snapshot> {
    const activeHostId = this.link.desktopId || '';
    if (this.snapshot && this.snapshotHostId === activeHostId && Date.now() - this.snapshotAt < 20000) return Promise.resolve(this.snapshot);
    if (this.snapRead && this.snapRead.host === activeHostId) return this.snapRead.promise;
    const read = { host: activeHostId, promise: this.readSnap(activeHostId) };
    this.snapRead = read;
    const done = () => { if (this.snapRead === read) this.snapRead = null; };
    read.promise.then(done, done);
    return read.promise;
  }

  private async readSnap(activeHostId: string): Promise<Snapshot> {
    const { data: { session } } = await supabase.auth.getSession();
    if (!session) throw new Error('Sign in to see your desktop.');
    this.ownerId = session.user.id;
    let query = supabase.from('spawnt_desktops').select('live_snapshot,last_seen_at').eq('user_id', session.user.id);
    if (activeHostId) query = query.eq('id', activeHostId);
    const { data, error } = await query.order('last_seen_at', { ascending: false }).limit(1);
    if (error) throw new Error('Your account could not be reached.');
    this.snapshot = (data?.[0]?.live_snapshot as Snapshot) || {};
    this.snapshotHostId = activeHostId;
    this.snapshotAt = Date.now();
    // The Android home-screen widgets read this copy (a no-op outside the app).
    const s = this.snapshot;
    const sessionProjects = new Map<string, string>();
    for (const sess of s.sessions || []) {
      const name = sess.project_name || sess.repo_path?.split(/[\\/]/).filter(Boolean).pop() || '';
      if (sess.id && name) sessionProjects.set(sess.id, name);
    }
    publishWidgetSnapshot(
      s.generated_at,
      s.activity_heatmap as Parameters<typeof publishWidgetSnapshot>[1],
      (s.quota || []) as unknown as Parameters<typeof publishWidgetSnapshot>[2],
      (s.sessions || []) as Parameters<typeof publishWidgetSnapshot>[3],
      s.timelines?.today,
      {
        host_name: s.host_name ?? null,
        profile_name: s.active_profile_name ?? null,
        remote_enabled: s.remote_enabled ?? null,
        headless: s.headless ?? null,
        // The account's copy says nothing about him.
        jake: this.widgetJake,
        ...(Array.isArray(s.waiting)
          ? {
              waiting: s.waiting.map((item) => ({
                agent: item.agent,
                project: (item.session_id && sessionProjects.get(item.session_id)) || '',
                host_name: item.host_name,
                profile_name: item.profile_name,
                remaining_secs: item.remaining_secs,
              })),
            }
          : {}),
      },
    );
    return this.snapshot;
  }

  /** Titles seen over the live link this session. Kept in memory only, never stored. */
  private titles = new Map<string, string>();

  /** The last list read over the live link this session, in memory only. */
  private liveChats: Chat[] | null = null;

  /** The live list read under way. Another `chats()` joins it rather than asking the desktop again. */
  private liveRead: { host: OfflineScope; done: Promise<Chat[] | null> } | null = null;

  async chats(): Promise<Chat[]> {
    const host = this.syncHost();
    const syncScope = this.resolveScopeSync();
    if (this.live) {
      // Every list read costs the desktop a full build, so polls, focus and change notices that
      // come while one is outstanding share it instead of stacking more on a slow computer.
      const open = this.liveRead;
      const chats = await (open && AccountSource.sameHost(open.host, host) ? open.done : this.startLiveRead(host, syncScope));
      if (!this.stillHost(host)) return this.chats();
      this.chatsFailed = !chats;
      if (chats) return chats;
    }
    // What a saved copy says an agent is doing was true when it was saved, also over a live link that
    // has not answered yet: only the computer says "working" or "needs you".
    const idle = (list: Chat[]): Chat[] => list.map((c) => ({ ...c, state: c.state === 'running' || c.state === 'waiting' ? 'idle' : c.state }));
    await this.takeIn();
    if (!this.stillHost(host)) return this.chats();
    // While the link is down or reconnecting, keep the live list already on screen: the snapshot is
    // older and leaves out titles and just-started chats, so swapping to it reshuffles everything.
    if (this.liveChats) return this.live ? this.liveChats : idle(this.liveChats);
    const cacheScope = syncScope ?? await this.resolveScope();
    if (cacheScope) {
      const topic = await offlineChatStore.getTopic<Chat[]>(cacheScope, 'sessions').catch(() => null);
      if (!this.stillHost(host)) return this.chats();
      if (topic?.data?.length) {
        if (topic.cursor) this.sessionsCursor = topic.cursor;
        this.newestOfflineSavedAt = topic.savedAt;
        remoteTiming.markFirstData();
        void this.snap().catch(() => undefined);
        return idle(topic.data);
      }
    }
    const offline = cacheScope ? await offlineChatStore.listChats(cacheScope).catch(() => ({ chats: [], savedAtByChat: {}, newestSavedAt: undefined })) : { chats: [], savedAtByChat: {}, newestSavedAt: undefined };
    if (!this.stillHost(host)) return this.chats();
    this.offlineSavedAt = offline.savedAtByChat;
    this.newestOfflineSavedAt = offline.newestSavedAt;
    if (offline.chats.length > 0) {
      remoteTiming.markFirstData();
      void this.snap().catch(() => undefined);
      return idle(offline.chats);
    }
    const snap = await this.snap();
    if (!this.stillHost(host)) return this.chats();
    // Snapshots omit titles for privacy. A title already seen over the live link or saved in the
    // encrypted local copy is kept; otherwise name the chat by its agent.
    const snapChats = (snap.sessions || []).filter((s) => !s.parent_session_id).map((s) => ({ ...chatFromRow(s), title: s.title ? chatFromRow(s).title : '' }));
    return idle(mergeSnapshotChats(snapChats, offline.chats, this.titles, (agent) => NAMES[agent] || agent));
  }

  private taking: Promise<void> | null = null;
  /** Puts what notifications brought into the saved chats, before one of them is read. */
  private takeIn(): Promise<void> {
    return (this.taking ??= (async () => {
      const { owner, desktopId } = this.currentHost();
      if (!owner || !isOfflineHistoryEnabled()) return;
      const added = await takePushed(owner, desktopId);
      if (!added.length || !this.liveChats || this.currentHost().desktopId !== desktopId) return;
      this.liveChats = [...added, ...this.liveChats];
      this.sessionsCursor = '';
    })().catch(() => undefined).finally(() => { this.taking = null; }));
  }

  /** Whether `desktopId` is the selected computer. */
  isSelected(desktopId: string): boolean {
    return this.currentHost().desktopId === desktopId;
  }

  /** The computers with chats saved here, the one of `chatId` alone when only one other has it. */
  async savedOn(chatId?: string): Promise<string[]> {
    await this.takeIn();
    const { owner, desktopId } = this.currentHost();
    const all = await offlineChatStore.computers(owner).catch(() => []);
    if (!chatId) return all;
    const has = await Promise.all(all.map(async (id) => id !== desktopId
      && Boolean((await offlineChatStore.getTopic<Chat[]>({ owner, desktopId: id }, 'sessions').catch(() => null))?.data.some((c) => [c, ...(c.subagents ?? [])].some((it) => chatMatches(it, chatId))))));
    const those = all.filter((_, i) => has[i]);
    return those.length === 1 ? those : [];
  }

  async pushedByJake(): ReturnType<typeof pushedByJake> {
    const { owner } = this.currentHost();
    return owner ? pushedByJake(owner) : null;
  }

  private startLiveRead(host: OfflineScope, syncScope: OfflineScope | null): Promise<Chat[] | null> {
    const entry = { host, done: this.readLiveChats(host, syncScope) };
    this.liveRead = entry;
    const forget = () => { if (this.liveRead === entry) this.liveRead = null; };
    entry.done.then(forget, forget);
    return entry.done;
  }

  /** The list from the desktop merged into what is known, or null if it did not answer or another host is selected now. */
  private async readLiveChats(host: OfflineScope, syncScope: OfflineScope | null): Promise<Chat[] | null> {
    let base = this.liveChats || [];
    let since = base.length > 0 ? this.sessionsCursor : '';
    if (!base.length && syncScope) {
      const cached = await offlineChatStore.getTopic<Chat[]>(syncScope, 'sessions').catch(() => null);
      if (!this.stillHost(host)) return null;
      if (cached?.data?.length) {
        base = cached.data;
        if (cached.cursor) since = cached.cursor;
      }
    }
    if (!base.length) since = '';
    const reply = await this.link.request(
      { type: 'sessions', page: 1, limit: 200, include_subagents: true, own: true, ...(since ? { since } : {}) },
      'sessions',
    ).catch(() => null);
    // Asked of another computer than the one selected now: its answer must not show here.
    if (!this.stillHost(host) || !reply) return null;
    if (typeof reply.unshared_count === 'number') this.unsharedCount = reply.unshared_count;
    const scope = syncScope ?? await this.resolveScope();
    const chats = mergeSessionsDelta(base, reply as { sessions?: RawSession[]; deleted?: unknown; delta?: unknown }, chatFromRow);
    for (const c of chats) this.titles.set(c.id, c.title);
    this.liveChats = chats;
    if (typeof reply.cursor === 'string') this.sessionsCursor = reply.cursor;
    if (scope && isOfflineHistoryEnabled()) {
      void offlineChatStore.saveTopic(scope, 'sessions', chats, this.sessionsCursor || undefined).catch(() => undefined);
    }
    remoteTiming.markFirstData();
    // A read that comes while one is being saved must not hide that one from `wake`.
    this.saving = Promise.all([this.saving, this.reconcileAndSyncOffline(chats)]).then(() => undefined);
    return chats;
  }

  /**
   * A push woke the app while nobody looks at it: makes the link again if it broke, and saves what is
   * new, so it is on screen at once when the person opens the app. The chat the push is about comes
   * first: Android may stop the app before the rest is there.
   */
  async wake(url = ''): Promise<void> {
    this.link.cameBack(RECONNECT_AFTER_AWAY_MS + 1);
    await this.link.back();
    const { chat, desktop } = tappedOn(url);
    if (chat && (!desktop || this.isSelected(desktop))) await this.saveFirst(chat).catch(() => undefined);
    await this.saving;
    const chats = await this.chats();
    await this.saving;
    await this.fillWidgets(chats);
  }

  private async saveFirst(about: string): Promise<void> {
    const scope = await this.resolveScope();
    if (!scope || !isOfflineHistoryEnabled()) return;
    const known = this.liveChats?.flatMap((c) => [c, ...(c.subagents ?? [])]).find((c) => chatMatches(c, about));
    // One not listed yet gets its name when the list is read, which saves it then.
    if (known) await this.fetchAndSaveChat(scope, known);
  }

  /** The slower part of the widgets, usage and limits, as last read from the computer. */
  private widgetUsage: { host: string; at: number; usage: Reply | null; limits: Reply | null } | null = null;
  private widgetJake: WidgetJake | null = null;

  /**
   * Fills the Android home-screen widgets from the computer itself, so they do not need usage to be
   * published to the account. Usage is asked for again after five minutes, the rest is what is known.
   */
  async fillWidgets(chats: Chat[], jake?: WidgetJake | null): Promise<void> {
    if (jake !== undefined) this.widgetJake = jake;
    if (!hasWidgets() || !this.live) return;
    const host = this.link.desktopId || '';
    if (this.widgetUsage?.host !== host || Date.now() - this.widgetUsage.at > 300_000) {
      const ask = (request: Record<string, unknown>, reply: string) => this.link.request(request, reply, undefined, 60000).catch(() => null);
      const [usage, limits] = await Promise.all([ask({ type: 'insights', range: 'today' }, 'insights'), ask({ type: 'provider_usage' }, 'provider_usage')]);
      if ((this.link.desktopId || '') !== host || (!usage && !limits)) return;
      this.widgetUsage = { host, at: Date.now(), usage, limits };
    }
    const { usage, limits } = this.widgetUsage;
    type Sent = Parameters<typeof publishWidgetSnapshot>;
    const quota = ((limits?.providers as RawProvider[] | undefined) ?? []).filter((p) => p.enabled !== false).flatMap((p): Record<string, unknown>[] => {
      if (p.auth_state) return [{ provider: p.provider, expired: true }];
      const tightest = p.headline_window == null ? undefined : p.windows[p.headline_window];
      return tightest && !tightest.reset_passed ? [{ ...tightest, provider: p.provider }] : [];
    });
    publishWidgetSnapshot(new Date().toISOString(), usage?.activity_heatmap as Sent[1], quota as unknown as Sent[2], [], usage?.timeline as Sent[4], {
      host_name: this.link.desktopName || null,
      waiting: chats.filter((c) => c.state === 'waiting' && !c.archived).map((c) => ({ agent: c.agent, project: c.project })),
      jake: this.widgetJake,
    }, true);
  }

  private async reconcileAndSyncOffline(chats: Chat[]): Promise<void> {
    if (!isOfflineHistoryEnabled()) return;
    const scope = await this.resolveScope();
    if (!scope) return;
    await keepPushed(scope.owner);
    const liveIds = new Set<string>();
    for (const c of chats) {
      liveIds.add(c.id);
      for (const s of c.subagents || []) liveIds.add(s.id);
    }
    await offlineChatStore.pruneDeletedChats(scope, liveIds).catch(() => undefined);
    if (this.syncing) return;
    this.syncing = true;
    try {
      const recent = chats
        .filter((c) => !c.archived)
        .sort((a, b) => Date.parse(b.lastAt) - Date.parse(a.lastAt))
        .slice(0, OFFLINE_CHAT_LIMIT);
      for (const chat of recent) {
        if (!this.live || !isOfflineHistoryEnabled()) break;
        const existing = await offlineChatStore.getChat(scope, chat.id).catch(() => null);
        const dirty = this.dirtyChats.has(chat.id);
        const upToDate = existing && !dirty && Date.parse(existing.savedAt) >= Date.parse(chat.lastAt);
        if (upToDate) continue;
        // Still marked until the copy is committed, so a failed save is retried next time.
        if (await this.fetchAndSaveChat(scope, chat).catch(() => false)) this.dirtyChats.delete(chat.id);
        await new Promise((r) => setTimeout(r, 150));
      }
    } finally {
      this.syncing = false;
    }
  }

  private findChatMeta(chatId: string): Chat {
    const found = this.liveChats?.find((c) => c.id === chatId || c.subagents?.some((s) => s.id === chatId));
    if (found) {
      if (found.id === chatId) return found;
      const sub = found.subagents.find((s) => s.id === chatId);
      if (sub) return sub;
    }
    return { id: chatId, title: this.titles.get(chatId) || 'Chat', agent: 'claude-code', project: '', state: 'idle', lastAt: new Date().toISOString(), subagents: [] };
  }

  private async fetchAndSaveChat(scope: OfflineScope, chat: Chat): Promise<boolean> {
    const reply = await this.link.request({ type: 'chat', session_id: chat.id, before: null, limit: CHAT_PAGE }, 'chat', (r) => r.session_id === chat.id);
    const rawEvents = (reply.events as { turn_index?: number; seq?: number }[] | undefined) || [];
    const maxTurn = rawEvents.reduce<number | undefined>((max, e) => (typeof e.turn_index === 'number' ? Math.max(max ?? 0, e.turn_index) : max), undefined);
    const maxSeq = typeof reply.last_seq === 'number'
      ? reply.last_seq
      : rawEvents.reduce<number | undefined>((max, e) => (typeof e.seq === 'number' ? Math.max(max ?? 0, e.seq) : max), undefined);
    const nextCursor = typeof reply.cursor === 'string' ? reply.cursor : undefined;
    const msgs = this.mapMessages(reply);
    const hasMore = msgs.length >= CHAT_PAGE;
    return this.persistChat(scope, chat.id, hasMore, () => offlineChatStore.saveChat(scope, chat, msgs, hasMore, nextCursor, maxTurn, maxSeq));
  }

  /** `sorted`: the computer sent the events in the order of the chat. */
  private mapMessages(reply: Reply, sorted = false): Message[] {
    const events = ((reply.events as { event_id: string; role: string; content: string; tool_name: string | null; created_at: string; turn_index: number; status?: string | null; seq?: number }[]) || []).slice();
    if (sorted) {
      // Nothing to do.
    } else if (events.length > 0 && events.every((e) => typeof e.seq === 'number')) {
      events.sort((a, b) => (a.seq as number) - (b.seq as number));
    } else {
      events.sort((a, b) => a.turn_index - b.turn_index);
    }
    return events.map((e) => ({
      id: e.event_id,
      role: (e.status === 'thinking' ? 'assistant' : ['user', 'assistant', 'tool'].includes(e.role) ? e.role : 'system') as Message['role'],
      text: e.content || '',
      tool: e.tool_name,
      at: e.created_at,
      thought: e.status === 'thinking' || undefined,
      fromLead: (e.role === 'user' && e.status === 'from_lead') || undefined,
      ...(typeof e.seq === 'number' ? { seq: e.seq } : {}),
    }));
  }

  async limits(): Promise<ProviderLimits[]> {
    const syncScope = this.resolveScopeSync();
    if (!this.live && syncScope) {
      const cached = await offlineChatStore.getTopic<ProviderLimits[]>(syncScope, 'limits').catch(() => null);
      if (cached?.data) {
        void this.snap().catch(() => undefined);
        return cached.data;
      }
    }
    const scope = syncScope ?? await this.resolveScope();
    // Over a live link the desktop answers with the same cards its own Limits shows, so they do
    // not depend on the published snapshot (off unless usage is published to the account).
    const live = this.live ? await this.link.request({ type: 'provider_usage' }, 'provider_usage').catch(() => null) : null;
    if (Array.isArray(live?.providers)) {
      const result = limitsFromViews(live.providers as RawProvider[]);
      if (scope && isOfflineHistoryEnabled()) void offlineChatStore.saveTopic(scope, 'limits', result).catch(() => undefined);
      return result;
    }
    try {
      const views = (await this.snap()).quota || [];
      const byProvider = new Map<string, RawProvider>();
      for (const v of views) {
        const p = byProvider.get(v.provider) || { provider: v.provider, display_name: NAMES[v.provider] || v.provider, plan: v.plan ?? null, windows: [], headline_window: null, enable_hint: null };
        p.windows.push(v);
        byProvider.set(v.provider, p);
      }
      for (const p of byProvider.values()) {
        let worst = -1;
        // Same rule as the desktop: the window closest to running out, skipping one whose reset passed.
        const left = (w: RawWindow) => (w.reset_passed ? null : w.remaining_pct) ?? 101;
        p.windows.forEach((w, i) => { if (worst < 0 || left(w) < left(p.windows[worst])) worst = i; });
        p.headline_window = worst >= 0 ? worst : null;
      }
      const result = limitsFromViews([...byProvider.values()]);
      if (scope && isOfflineHistoryEnabled()) {
        void offlineChatStore.saveTopic(scope, 'limits', result).catch(() => undefined);
      }
      return result;
    } catch (err) {
      if (scope) {
        const cached = await offlineChatStore.getTopic<ProviderLimits[]>(scope, 'limits').catch(() => null);
        if (cached?.data) return cached.data;
      }
      throw err;
    }
  }

  async today(): Promise<Today> {
    const live = this.live ? await this.link.request({ type: 'insights', range: 'today' }, 'insights').catch(() => null) : null;
    const t = (live?.timeline as { total_tokens?: number; total_cost_usd?: number; priced_turns?: number; unpriced_turns?: number; cost_basis?: string } | undefined) ?? (await this.snap()).timelines?.today;
    // No reading is not zero usage.
    if (!t) throw new Error(USAGE_UNAVAILABLE);
    return { tokens: t.total_tokens ?? 0, ...reportCost(t.total_cost_usd, t.priced_turns, t.unpriced_turns, t.cost_basis) };
  }

  async userName(): Promise<string | null> {
    const { data: { session } } = await supabase.auth.getSession();
    const meta = session?.user.user_metadata as { full_name?: string; name?: string; user_name?: string } | undefined;
    const name = meta?.full_name || meta?.name || meta?.user_name;
    return name ? name.split(' ')[0] : null;
  }

  async savedMessages(chatId: string): Promise<Message[] | null> {
    const host = this.syncHost();
    const scope = this.resolveScopeSync();
    if (!scope || !isOfflineHistoryEnabled()) return null;
    await this.takeIn();
    const saved = await offlineChatStore.getChat(scope, chatId);
    return saved && this.stillHost(host) ? saved.messages : null;
  }

  async messages(chatId: string, before?: string, limit = CHAT_PAGE): Promise<Message[]> {
    return this.loadMessages(chatId, before, limit, true);
  }

  async messagesAround(chatId: string, id: string, lead: number, limit: number): Promise<Message[]> {
    const reply = await this.link.request({ type: 'chat', session_id: chatId, from: id, lead, limit }, 'chat', (r) => r.session_id === chatId);
    // A computer with an older Noyce does not know `from` and sends the newest messages.
    if (reply.from !== id) throw new Error('Update Noyce on your computer to open older messages from a search.');
    return this.mapMessages(reply, true);
  }

  private async loadMessages(chatId: string, before: string | undefined, limit: number, allowDelta: boolean): Promise<Message[]> {
    const host = this.syncHost();
    if (!this.live) await this.takeIn();
    // Over a live link the request goes out at once; looking up which saved copy it belongs to
    // (which may wait on the account session) runs beside it instead of in front of it.
    const desktopId = this.link.desktopId;
    const cachedCursor = allowDelta && !before ? this.chatCursors.get(chatId) : undefined;
    const knownCursor = cachedCursor && cachedCursor.desktopId === desktopId ? cachedCursor : undefined;
    const syncScope = this.resolveScopeSync();
    const preSaved = allowDelta && !before && !knownCursor && limit >= CHAT_PAGE && syncScope && isOfflineHistoryEnabled()
      ? await offlineChatStore.getChat(syncScope, chatId).catch(() => null)
      : null;
    const afterTurn = knownCursor ? knownCursor.lastTurn : preSaved?.lastTurn;
    const afterSeq = knownCursor ? knownCursor.lastSeq : preSaved?.lastSeq;
    const requestLimit = !before && afterSeq !== undefined ? Math.max(limit, CHAT_PAGE) : limit;
    const asking = this.live
      ? this.link.request(
          {
            type: 'chat',
            session_id: chatId,
            before: before ?? null,
            limit: requestLimit,
            ...(allowDelta && knownCursor?.cursor ? { since: knownCursor.cursor } : {}),
            ...(afterTurn !== undefined ? { after_turn: afterTurn } : {}),
            ...(afterSeq !== undefined ? { after_seq: afterSeq } : {}),
          },
          'chat',
          (r) => r.session_id === chatId,
        )
      : null;
    asking?.catch(() => undefined);
    const scope = syncScope ?? await this.resolveScope();
    const saved = preSaved ?? (!before && scope ? await offlineChatStore.getChat(scope, chatId).catch(() => null) : null);
    if (!asking) {
      if (before) return [];
      if (saved) {
        if (saved.cursor || saved.lastSeq !== undefined) {
          this.chatCursors.set(chatId, {
            desktopId,
            cursor: saved.cursor || '',
            lastTurn: saved.lastTurn,
            lastSeq: saved.lastSeq,
            messages: saved.messages,
          });
        }
        if (this.stillHost(host)) {
          this.offlineSavedAt[chatId] = saved.savedAt;
          this.offlineHasMore[chatId] = saved.hasMoreOnDesktop;
        }
        return saved.messages;
      }
      throw new Error('This chat is not saved on this device. Connect to your desktop to read it.');
    }
    const reply = await asking;
    // Asked of the computer selected before a switch: read it again from the one selected now.
    if (!this.stillHost(host)) return this.loadMessages(chatId, before, limit, allowDelta);
    const rawEvents = (reply.events as { turn_index?: number; seq?: number }[] | undefined) || [];
    const maxTurn = rawEvents.reduce<number | undefined>((max, e) => (typeof e.turn_index === 'number' ? Math.max(max ?? 0, e.turn_index) : max), afterTurn ?? saved?.lastTurn);
    const nextSeq = typeof reply.last_seq === 'number'
      ? reply.last_seq
      : rawEvents.reduce<number | undefined>((max, e) => (typeof e.seq === 'number' ? Math.max(max ?? 0, e.seq) : max), afterSeq ?? saved?.lastSeq);
    const incoming = this.mapMessages(reply);
    const isDelta = reply.delta === true;
    // An older daemon can cap an `after_seq` delta at `requestLimit` and return old rows instead
    // of the newest page; drop the stale cursor and fetch the latest page once.
    if (allowDelta && !before && isDelta && afterSeq !== undefined && rawEvents.length >= requestLimit) {
      this.chatCursors.delete(chatId);
      return this.loadMessages(chatId, undefined, Math.max(limit, CHAT_PAGE), false);
    }
    // What a notification brought has no place among them until the computer sends it.
    const base = (knownCursor?.messages ?? saved?.messages)?.filter((m) => !m.pushed);
    if (allowDelta && !before && isDelta && !base) {
      this.chatCursors.delete(chatId);
      return this.loadMessages(chatId, before, limit, true);
    }
    const deleted = Array.isArray(reply.deleted) ? reply.deleted.map(String) : [];
    const msgs = !before && isDelta && base ? mergeMessagesDelta(base, incoming, true, deleted) : incoming;
    const nextCursor = typeof reply.cursor === 'string' ? reply.cursor : undefined;
    const canBeBase = !before && (requestLimit >= CHAT_PAGE || (isDelta && Boolean(base)));
    if (canBeBase && (nextCursor || nextSeq !== undefined)) {
      this.chatCursors.set(chatId, { desktopId, cursor: nextCursor || '', lastTurn: maxTurn, lastSeq: nextSeq, messages: msgs });
    } else if (!before && !nextCursor && nextSeq === undefined) {
      this.chatCursors.delete(chatId);
    }
    // A short read of a chat's end is not a full page: the next full read saves it instead.
    if (scope && isOfflineHistoryEnabled() && (requestLimit >= CHAT_PAGE || isDelta)) {
      const chat = this.findChatMeta(chatId);
      const hasMore = msgs.length >= CHAT_PAGE;
      if (!before) {
        void this.persistChat(scope, chatId, hasMore, () => offlineChatStore.saveChat(scope, chat, msgs, hasMore, nextCursor, maxTurn, nextSeq))
          .then((saved) => { if (saved && this.stillHost(host)) this.dirtyChats.delete(chatId); });
      } else {
        void offlineChatStore.getChat(scope, chatId).then((existing) => {
          if (!existing) return;
          const seen = new Set(existing.messages.map((m) => m.id));
          const merged = [...msgs.filter((m) => !seen.has(m.id)), ...existing.messages].slice(-600);
          return this.persistChat(scope, chatId, hasMore, () => offlineChatStore.saveChat(scope, chat, merged, hasMore, existing.cursor, existing.lastTurn, existing.lastSeq));
        }).catch(() => undefined);
      }
    }
    return msgs;
  }

  async send(chatId: string, text: string): Promise<void> {
    await this.sendWithReceipt(chatId, text);
  }

  /** With an id a message can wait for the computer (`waiting`). A shell command never runs later than asked. */
  async sendWithReceipt(chatId: string, text: string, id?: string, shell?: boolean): Promise<Reply> {
    if (!id || shell) return this.deliver(chatId, text, id, shell);
    return this.outbox.send(chatId, text, id, { title: this.liveChats?.find((it) => it.id === chatId)?.title });
  }

  private deliver(chatId: string, text: string, id?: string, shell?: boolean): Promise<Reply> {
    return this.link.request({ type: 'prompt', session_id: chatId, text, id: id || crypto.randomUUID(), queue_if_busy: true, ...(shell ? { shell: true } : {}) }, 'prompt_ack');
  }

  async interrupt(chatId: string): Promise<void> {
    const reply = await this.link.request({ type: 'interrupt', session_id: chatId, request_id: `ui-${crypto.randomUUID().slice(0, 18)}` }, 'interrupt_ack');
    if (reply.sent === false) throw nothingToStop(reply);
  }

  async switchModel(chatId: string, agent: Agent, model: string, prepared?: PreparedHandoff): Promise<SwitchResult> {
    const res = await this.link.request(
      {
        type: 'switch',
        session_id: chatId,
        agent,
        model,
        ...prepared,
      },
      'switch_ack',
      undefined,
      60000,
    ) as { session_id?: string; new_session_id?: string; after_turn?: boolean } | undefined;
    const sessionId = res?.new_session_id || res?.session_id;
    return sessionId ? { sessionId, ...(res?.after_turn ? { afterTurn: true } : {}) } : undefined;
  }

  async prepareHandoffSummary(chatId: string, agent: Agent, model: string): Promise<HandoffPrepare> {
    return this.link.request(
      { type: 'handoff_prepare', session_id: chatId, agent, model },
      'handoff_prepare',
    ) as unknown as Promise<HandoffPrepare>;
  }

  async generateAiHandoffSummary(chatId: string, inChat = false): Promise<HandoffSummaryResult> {
    return this.link.request(
      { type: 'handoff_summarize', session_id: chatId, in_chat: inChat },
      'handoff_summarize',
      undefined,
      200000,
    ) as unknown as Promise<HandoffSummaryResult>;
  }

  async models(origin?: string): Promise<Model[]> {
    return (await this.modelCatalog(origin)).models;
  }

  async modelCatalog(origin?: string, refresh = false): Promise<ModelCatalog> {
    const reply = await this.link.request({ type: 'models', ...(origin?.startsWith('wsl:') ? { origin } : {}), ...(refresh ? { refresh: true } : {}) }, 'models');
    return modelCatalogOf(reply.providers as ProviderModels[] | undefined, reply.agent_found);
  }

  async changes(chatId: string): Promise<Change[]> {
    if (!this.live) throw new ReadFailure('Connect to your computer to see what this chat changed.');
    const reply = await this.link.request({ type: 'changes', session_id: chatId }, 'changes', (r) => r.session_id === chatId)
      .catch((error: unknown) => { throw new ReadFailure(`Could not read what this chat changed: ${error instanceof Error ? error.message : 'your computer did not answer'}`); });
    return diffStats(typeof reply.diff === 'string' ? reply.diff : '');
  }

  async queue(): Promise<{ id: string; text: string }[]> {
    return [];
  }

  async approvals(): Promise<Approval[]> {
    if (!this.live) return [];
    const reply = await this.link.request({ type: 'approvals' }, 'approvals');
    return ((reply.items as ApprovalWire[]) || []).map(approvalFromWire);
  }

  async answer(id: string, answers: QuestionAnswer[]): Promise<void> {
    await this.link.request({ type: 'approval', id, answers }, 'approval_ack');
  }

  // The desktop's Activity feed, through the same Remote dispatcher the desktop app uses, so
  // dismissals and Clear all are shared between the phone, the web console and the desktop.
  async activityFeed(query: ActivityFeedQuery = {}): Promise<ActivityFeedPage> {
    const reply = await this.link.request({
      type: 'activity_feed',
      ...(query.agent && query.agent !== 'all' ? { agent: query.agent } : {}),
      ...(query.worktree && query.worktree !== 'all' ? { worktree: query.worktree } : {}),
      needs_attention: Boolean(query.needsAttention),
      page: query.page || 1,
      limit: query.limit || 30,
    }, 'activity_feed');
    return reply as unknown as ActivityFeedPage;
  }

  async dismissActivity(request: ActivityDismissRequest): Promise<{ batch: string; dismissed: number }> {
    const reply = await this.link.request({ type: 'activity_dismiss', ...activityDismissBody(request) }, 'activity_dismiss_ack');
    return { batch: String(reply.batch || ''), dismissed: Number(reply.dismissed) || 0 };
  }

  async undoActivityDismiss(batch: string): Promise<void> {
    await this.link.request({ type: 'activity_undo', batch }, 'activity_undo_ack');
  }

  async decide(id: string, allow: boolean, always: boolean | "provider_session"): Promise<void> {
    await this.link.request({ type: 'approval', id, decision: allow ? 'approve' : 'deny', ...(allow && always === 'provider_session' && { scope: always }) }, 'approval_ack');
  }

  async launch(agent: Agent, folder: string, model?: string, options?: { worktree?: boolean; branch?: string; effort?: string; profileId?: string }): Promise<string> {
    const reply = await doOnce({
      type: 'launch',
      agent,
      repo_path: folder,
      model,
      worktree: Boolean(options?.worktree),
      ...(options?.worktree && options?.branch ? { worktree_branch: options.branch } : {}),
      effort: options?.effort,
      ...(options?.profileId ? { profile_id: options.profileId } : {}),
    }, (request) => this.link.request(request, 'launch_ack', undefined, 60000));
    return typeof reply.session_id === 'string' ? reply.session_id : '';
  }

  /** Jake from the account, once his screen was opened. His code is loaded only then. */
  private jake: Promise<import('./jake-account').JakeAccount | null> | null = null;
  private jakeHere: import('./jake-account').JakeAccount | null = null;

  /** Reads him from the account while his screen is open, for when no computer answers. Answers how to stop. */
  openJake(): () => void {
    this.jake ??= import('./jake-account').then(({ JakeAccount }) => (this.jakeHere = new JakeAccount({
      live: () => this.live,
      host: () => this.link.desktopId ?? '',
      changed: () => announceChange(this, ['jake']),
    })), () => { this.jake = null; return null; });
    let stop: (() => void) | null | undefined;
    void this.jake.then((it) => { if (stop === undefined) stop = it?.open(); });
    return () => { stop?.(); stop = null; };
  }

  async command(request: Record<string, unknown>, reply: string, timeoutMs = 30000): Promise<Reply> {
    const jake = request.type === 'jake' && await this.jake;
    if (jake) return jake.command(request, () => this.ask(request, reply, timeoutMs));
    return this.ask(request, reply, timeoutMs);
  }

  private async ask(request: Record<string, unknown>, reply: string, timeoutMs: number): Promise<Reply> {
    const id = typeof request.session_id === 'string' ? request.session_id : null;
    if (request.type === 'chat_image' && id && typeof request.event_id === 'string' && typeof request.index === 'number') {
      const { event_id, index } = request;
      const key = `\u0000chat-image:${event_id}:${index}`;
      if (!this.live) {
        const scope = this.resolveScopeSync();
        const cached = scope && await offlineChatStore.getAttachment(scope, id, key).catch(() => null);
        if (cached?.data_url) return { type: 'chat_image', event_id, index, data_url: cached.data_url };
        throw new Error('Connect to your desktop to view this image.');
      }
      const image = await this.link.request(request, reply, (r) => r.event_id === event_id && r.index === index, timeoutMs);
      if (typeof image.data_url === 'string' && isOfflineHistoryEnabled()) {
        const data_url = image.data_url;
        void this.resolveScope().then((scope) => scope && offlineChatStore.saveAttachment(scope, id, key, {
          path: key, name: 'Chat image', kind: 'image', language: '', data_url,
        })).catch(() => undefined);
      }
      return image;
    }
    if (!this.live && request.type === 'repo_file' && id && typeof request.path === 'string') {
      const scope = this.resolveScopeSync();
      if (scope) {
        const cached = await offlineChatStore.getAttachment(scope, id, request.path).catch(() => null);
        if (cached) return { type: 'repo_file', session_id: id, ...cached } as Reply;
      }
      throw new Error('Connect to your desktop to view this attachment.');
    }
    if (!this.live && request.type === 'artifacts' && id) {
      const scope = this.resolveScopeSync();
      const saved = scope && await offlineChatStore.getAttachment(scope, id, ARTIFACT_IMAGES_KEY).catch(() => null);
      return { type: 'artifacts', session_id: id, artifacts: saved && saved.content ? JSON.parse(saved.content) : [] };
    }
    const res = (await doOnce(request, (asked) => this.link.request(asked, reply, id ? (r) => r.session_id === undefined || r.session_id === id : undefined, timeoutMs))) as Reply;
    if (this.live && isOfflineHistoryEnabled() && id) {
      if (request.type === 'artifacts' && Array.isArray(res.artifacts)) {
        const rows: string[] = [];
        const encoder = new TextEncoder();
        let budget = OFFLINE_ATTACHMENT_MAX_BYTES - 4096;
        for (const row of res.artifacts as Reply[]) {
          if (row.status !== 'referenced' || !['image', 'svg'].includes(String(row.kind)) || typeof row.data_url !== 'string') continue;
          const { path, title, kind, status, data_url } = row;
          const entry = JSON.stringify({ path, title, kind, status, data_url });
          const bytes = encoder.encode(entry).byteLength + 1;
          if (bytes > budget) continue;
          rows.push(entry);
          budget -= bytes;
        }
        void this.resolveScope().then((scope) => scope && offlineChatStore.saveAttachment(scope, id, ARTIFACT_IMAGES_KEY, {
          path: ARTIFACT_IMAGES_KEY, name: 'Artifact images', kind: 'json', language: 'json', content: '[' + rows.join(',') + ']',
        })).catch(() => undefined);
      } else if (request.type === 'repo_file' && typeof res.path === 'string' && (res.attachment === true
        || ((res.kind === 'image' || res.kind === 'svg') && typeof res.data_url === 'string'))) {
        void this.resolveScope().then((scope) => {
          if (!scope) return;
          const payload: CachedAttachmentPayload = {
            path: String(res.path),
            name: String(res.name || String(res.path).split(/[\\/]/).pop() || 'file'),
            kind: String(res.kind || 'text'),
            language: String(res.language || ''),
            ...(typeof res.content === 'string' ? { content: res.content } : {}),
            ...(typeof res.data_url === 'string' ? { data_url: res.data_url } : {}),
            attachment: res.attachment === true,
            ...(typeof res.truncated === 'boolean' ? { truncated: res.truncated } : {}),
          };
          return offlineChatStore.saveAttachment(scope, id, String(request.path), payload);
        }).catch(() => undefined);
      } else if (request.type === 'upload_attachment' && typeof res.workspace_path === 'string' && typeof request.filename === 'string' && typeof request.data_base64 === 'string') {
        void this.resolveScope().then((scope) => {
          if (!scope) return;
          const name = String(request.filename);
          const preview = attachmentPreviewKind(name);
          const mime = typeof request.mime_type === 'string' && request.mime_type ? request.mime_type : 'application/octet-stream';
          const payload: CachedAttachmentPayload = {
            path: String(res.workspace_path),
            name,
            kind: preview.kind,
            language: preview.language,
            attachment: true,
            // The desktop reads a document or a video; without it there is nothing to show.
            ...(['document', 'binary', 'video', 'audio'].includes(preview.kind) || !browserDraws(name) ? {} : ['image', 'svg', 'pdf'].includes(preview.kind)
              ? { data_url: `data:${mime};base64,${String(request.data_base64)}` }
              : { content: atob(String(request.data_base64)) }),
          };
          return offlineChatStore.saveAttachment(scope, id, String(res.workspace_path), payload);
        }).catch(() => undefined);
      }
    }
    return res;
  }

  async chooseFolder(): Promise<string | null> {
    return null;
  }

  async projects(): Promise<Project[]> {
    if (!this.live) return [];
    try {
      // The desktop's own project list, each folder with where it lives, as the desktop app reads it.
      const reply = await this.link.request({ type: 'projects' }, 'projects');
      if (Array.isArray(reply.projects)) return projectsFromRows(reply.projects as ProjectRow[]);
    } catch {
      // A desktop from before the project list was readable over Remote: its home folders.
    }
    const reply = await this.link.request({ type: 'workspaces' }, 'workspaces');
    return ((reply.folders as { path: string; name: string }[]) || []).filter((f) => !isHiddenProject(f.name)).map((f) => ({ id: f.path, name: f.name, folder: f.path, archived: false }));
  }

  async archiveProject(): Promise<void> {
    throw new Error('Archive projects from the desktop app.');
  }

  async deleteChat(id: string, options?: DeleteChatOptions): Promise<void> {
    // The same delete the desktop runs: a running agent is stopped first.
    await this.command({
      type: 'chat_presentation',
      session_id: id,
      action: 'delete',
      ...(options?.deleteEverywhere ? { delete_everywhere: true } : {}),
    }, 'chat_presentation_ack');
  }

  async suggestion(current: Agent): Promise<Agent | null> {
    // Rust picks it from the user's fallback order and limits (switch_target).
    const r = await this.command({ type: 'switch_target', current }, 'switch_target');
    return typeof r.agent === 'string' ? (r.agent as Agent) : null;
  }

  async insights(range: Range): Promise<Insights> {
    type Timeline = NonNullable<NonNullable<Snapshot['timelines']>[string]>;
    type Roi = NonNullable<NonNullable<Snapshot['roi_by_timeline']>[string]['roi_by_provider']>;
    let t: Timeline | undefined;
    let roiList: Roi = [];
    let heat: Snapshot['activity_heatmap'];
    let reported: ProjectReportRow[] | undefined;
    let sessions: RawSession[] = [];
    // Over a live link the desktop answers for itself, so Insights does not depend on the
    // published snapshot, which is off unless usage is published to the account.
    const live = this.live
      ? await this.link.request({ type: 'insights', range }, 'insights', undefined, 60000).catch(() => null)
      : null;
    if (live?.timeline) {
      t = live.timeline as Timeline;
      roiList = (live.roi_by_provider as Roi | undefined) || [];
      heat = live.activity_heatmap as Snapshot['activity_heatmap'];
      reported = live.projects as ProjectReportRow[] | undefined;
    } else {
      const s = await this.snap();
      t = s.timelines?.[range];
      roiList = s.roi_by_timeline?.[range]?.roi_by_provider || [];
      heat = s.activity_heatmap;
      // Desktops from 1.4.1 send the real per-range totals; older ones only the newest sessions.
      reported = s.projects_by_timeline?.[range];
      sessions = s.sessions || [];
    }
    // No reading is not zero usage: say it is not available instead of showing 0 tokens.
    if (!t) throw new Error(USAGE_UNAVAILABLE);
    const roi = new Map(roiList.map((r) => [r.provider, r]));
    const projects = projectTotals(reported || sessions.map((row) => ({ name: row.project_name || 'No project', sessions: 1, total_tokens: row.total_tokens, cost_usd: row.total_cost_usd, priced_turns: row.priced_turns, unpriced_turns: row.unpriced_turns })));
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
      projects,
    };
  }

  async searchMessages(query: string, filters: import('./source').MessageSearchFilters = {}): Promise<import('./source').MessageSearchPage> {
    const reply = await this.command(
      {
        type: 'search',
        query,
        ...(filters.project ? { project: filters.project } : {}),
        ...(filters.agent ? { agent: filters.agent } : {}),
        ...(filters.from ? { from: filters.from } : {}),
        ...(filters.to ? { to: filters.to } : {}),
        ...(filters.limit != null ? { limit: filters.limit } : {}),
        ...(filters.offset != null ? { offset: filters.offset } : {}),
      },
      'search',
    );
    return {
      query: typeof reply.query === 'string' ? reply.query : query,
      hits: Array.isArray(reply.hits) ? (reply.hits as import('./source').MessageSearchHit[]) : [],
      total: typeof reply.total === 'number' ? reply.total : 0,
      has_more: Boolean(reply.has_more),
      indexing: Boolean(reply.indexing),
    };
  }

  async remoteToggle(): Promise<import('./source').RemoteToggleState> {
    const reply = await this.command({ type: 'remote_toggle_get' }, 'remote_toggle');
    return reply as unknown as import('./source').RemoteToggleState;
  }

  async setRemoteToggle(patch: { enabled?: boolean; auto_on_lock?: boolean; share_all?: boolean }): Promise<import('./source').RemoteToggleState> {
    const reply = await this.command({ type: 'remote_toggle_set', ...patch }, 'remote_toggle');
    return reply as unknown as import('./source').RemoteToggleState;
  }

  async setChatRemote(id: string, exposed: boolean): Promise<boolean> {
    const reply = await this.command({ type: 'set_chat_remote', session_id: id, remote_exposed: exposed }, 'chat_remote_ack');
    return Boolean(reply.remote_exposed);
  }
}
