// AccountSource: the website and phone app. Live over the encrypted Remote channel while the
// desktop is reachable; otherwise the last snapshot the desktop published to the account.
import { supabase } from '../../lib/supabase';
import { publishWidgetSnapshot } from '../../lib/widget-bridge';
import { forgetDevice } from '../../lib/remote-device';
import { removeDevicePushBeforeSignOut } from '../../lib/notifications';
import { RemoteLink } from './remote';
import { chatFromRow, limitsFromViews, type RawProvider, type RawSession, type RawWindow } from './local';
import { CHAT_PAGE, catalogModels, isHiddenProject, projectTotals, type ProviderModels, type ActivityDismissRequest, type ActivityFeedPage, type ActivityFeedQuery, activityDismissBody, type Agent, type Approval, type Change, type Chat, type DesktopApi, type Insights, type Message, type Model, type Project, type ProviderLimits, type Range, type Reply, type Source, type Today, type Trust, nothingToStop } from './source';
import { diffStats } from './local';

type Snapshot = {
  generated_at?: string;
  sessions?: RawSession[];
  projects_by_timeline?: Record<string, { name: string; sessions: number; total_tokens?: number | null; cost_usd?: number | null }[] | undefined>;
  quota?: (RawWindow & { provider: string; plan?: string | null })[];
  timelines?: Record<string, { total_tokens?: number; total_cost_usd?: number; cost_basis?: string; total_cache_savings_usd?: number; providers?: { provider: string; total_cost_usd: number }[] } | undefined>;
  activity_heatmap?: { days: { date: string; total_tokens: number; level: number }[]; stats: { active_days: number; current_streak: number } };
  roi_by_timeline?: Record<string, { roi_by_provider?: { provider: string; plan_usd: number; monthly_plan_usd?: number; multiplier: number }[] }>;
};

const NAMES: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };

export class AccountSource implements Source {
  readonly kind = 'account' as const;
  readonly link = new RemoteLink();
  readonly connection = this.link;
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
      await supabase.auth.signOut();
      this.liveChats = null;
      this.link.reconnect();
    },
  };
  private snapshot: Snapshot | null = null;
  private snapshotAt = 0;
  private snapshotHostId = '';

  constructor() {
    this.link.start();
  }

  dataAsOf(): string | undefined {
    return this.snapshot?.generated_at;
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
      // A deleted chat must not come back from the last list this phone kept.
      if (change.deleted.length && this.liveChats) this.liveChats = this.liveChats.filter((c) => !change.deleted.includes(c.id) && !change.deleted.includes(c.hostedId || ''));
      fn(change);
    });
    return () => { stopLink(); stopNotices(); };
  }

  /** The newest snapshot for the selected desktop (or newest desktop), cached for 20 seconds. */
  private async snap(): Promise<Snapshot> {
    const activeHostId = this.link.desktopId || '';
    if (this.snapshot && this.snapshotHostId === activeHostId && Date.now() - this.snapshotAt < 20000) return this.snapshot;
    const { data: { session } } = await supabase.auth.getSession();
    if (!session) throw new Error('Sign in to see your desktop.');
    let query = supabase.from('spawnt_desktops').select('live_snapshot,last_seen_at').eq('user_id', session.user.id);
    if (activeHostId) query = query.eq('id', activeHostId);
    const { data, error } = await query.order('last_seen_at', { ascending: false }).limit(1);
    if (error) throw new Error('Your account could not be reached.');
    this.snapshot = (data?.[0]?.live_snapshot as Snapshot) || {};
    this.snapshotHostId = activeHostId;
    this.snapshotAt = Date.now();
    // The Android home-screen widgets read this copy (a no-op outside the app).
    const s = this.snapshot;
    publishWidgetSnapshot(s.generated_at, s.activity_heatmap as Parameters<typeof publishWidgetSnapshot>[1], (s.quota || []) as unknown as Parameters<typeof publishWidgetSnapshot>[2], (s.sessions || []) as Parameters<typeof publishWidgetSnapshot>[3], s.timelines?.today);
    return this.snapshot;
  }

  /** Titles seen over the live link this session. Kept in memory only, never stored. */
  private titles = new Map<string, string>();

  /** The last list read over the live link this session, in memory only. */
  private liveChats: Chat[] | null = null;

  async chats(): Promise<Chat[]> {
    if (this.live) {
      const reply = await this.link.request({ type: 'sessions', page: 1, limit: 200, include_subagents: true }, 'sessions').catch(() => null);
      if (reply) {
        const chats = ((reply.sessions as RawSession[]) || []).map(chatFromRow);
        for (const c of chats) this.titles.set(c.id, c.title);
        this.liveChats = chats;
        return chats;
      }
    }
    const idle = (list: Chat[]): Chat[] => this.live ? list : list.map((c) => ({ ...c, state: c.state === 'running' || c.state === 'waiting' ? 'idle' : c.state }));
    // While the link is down or reconnecting, keep the live list already on screen: the snapshot is
    // older and leaves out titles and just-started chats, so swapping to it reshuffles everything.
    if (this.liveChats) return idle(this.liveChats);
    // Snapshots omit titles for privacy. A title already seen over the live link this session is
    // kept; otherwise name the chat by its agent.
    return idle(((await this.snap()).sessions || []).filter((s) => !s.parent_session_id).map((s) => {
      const chat = chatFromRow(s);
      if (s.title) return chat;
      return { ...chat, title: this.titles.get(chat.id) || `${NAMES[chat.agent] || chat.agent} chat` };
    }));
  }

  async limits(): Promise<ProviderLimits[]> {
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
    return limitsFromViews([...byProvider.values()]);
  }

  async today(): Promise<Today> {
    const t = (await this.snap()).timelines?.today || {};
    return { tokens: t.total_tokens ?? 0, costUsd: t.total_cost_usd ?? 0, basis: (t.cost_basis || 'estimated') as Trust };
  }

  async userName(): Promise<string | null> {
    const { data: { session } } = await supabase.auth.getSession();
    const meta = session?.user.user_metadata as { full_name?: string; name?: string; user_name?: string } | undefined;
    const name = meta?.full_name || meta?.name || meta?.user_name;
    return name ? name.split(' ')[0] : null;
  }

  async messages(chatId: string, before?: string, limit = CHAT_PAGE): Promise<Message[]> {
    const reply = await this.link.request({ type: 'chat', session_id: chatId, before: before ?? null, limit }, 'chat', (r) => r.session_id === chatId);
    return ((reply.events as { event_id: string; role: string; content: string; tool_name: string | null; created_at: string; turn_index: number; status?: string | null }[]) || [])
      .sort((a, b) => a.turn_index - b.turn_index)
      .map((e) => ({ id: e.event_id, role: (e.status === 'thinking' ? 'assistant' : ['user', 'assistant', 'tool'].includes(e.role) ? e.role : 'system') as Message['role'], text: e.content || '', tool: e.tool_name, at: e.created_at, thought: e.status === 'thinking' || undefined }));
  }

  async send(chatId: string, text: string): Promise<void> {
    await this.sendWithReceipt(chatId, text);
  }

  async sendWithReceipt(chatId: string, text: string, id?: string): Promise<Reply> {
    return this.link.request({ type: 'prompt', session_id: chatId, text, id: id || crypto.randomUUID(), queue_if_busy: true }, 'prompt_ack');
  }

  async interrupt(chatId: string): Promise<void> {
    const reply = await this.link.request({ type: 'interrupt', session_id: chatId, request_id: `ui-${crypto.randomUUID().slice(0, 18)}` }, 'interrupt_ack');
    if (reply.sent === false) throw nothingToStop(reply);
  }

  async switchModel(chatId: string, agent: Agent, model: string): Promise<void> {
    await this.link.request({ type: 'switch', session_id: chatId, agent, model }, 'switch_ack', undefined, 60000);
  }

  async models(): Promise<Model[]> {
    const reply = await this.link.request({ type: 'models' }, 'models');
    return catalogModels(reply.providers as ProviderModels[] | undefined);
  }

  async changes(chatId: string): Promise<Change[]> {
    const reply = await this.link.request({ type: 'changes', session_id: chatId }, 'changes', (r) => r.session_id === chatId).catch(() => null);
    return diffStats(typeof reply?.diff === 'string' ? reply.diff : '');
  }

  async queue(): Promise<{ id: string; text: string }[]> {
    return [];
  }

  async approvals(): Promise<Approval[]> {
    if (!this.live) return [];
    const reply = await this.link.request({ type: 'approvals' }, 'approvals');
    return ((reply.items as { id: string; session_id: string; summary?: string; tool?: string; agent?: string; native_session_scope?: string }[]) || []).map((i) => ({ id: i.id, chatId: i.session_id, summary: i.summary || i.tool || 'The agent wants to continue', nativeSessionScope: i.native_session_scope, bot: i.agent === 'bot' }));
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
    const reply = await this.link.request({
      type: 'launch',
      agent,
      repo_path: folder,
      model,
      worktree: Boolean(options?.worktree),
      ...(options?.worktree && options?.branch ? { worktree_branch: options.branch } : {}),
      effort: options?.effort,
      ...(options?.profileId ? { profile_id: options.profileId } : {}),
    }, 'launch_ack', undefined, 60000);
    return typeof reply.session_id === 'string' ? reply.session_id : '';
  }

  async command(request: Record<string, unknown>, reply: string, timeoutMs = 30000): Promise<Reply> {
    const id = typeof request.session_id === 'string' ? request.session_id : null;
    return (await this.link.request(request, reply, id ? (r) => r.session_id === undefined || r.session_id === id : undefined, timeoutMs)) as Reply;
  }

  async chooseFolder(): Promise<string | null> {
    return null;
  }

  async projects(): Promise<Project[]> {
    if (!this.live) return [];
    const reply = await this.link.request({ type: 'workspaces' }, 'workspaces');
    return ((reply.folders as { path: string; name: string }[]) || []).filter((f) => !isHiddenProject(f.name)).map((f) => ({ id: f.path, name: f.name, folder: f.path, archived: false }));
  }

  async archiveProject(): Promise<void> {
    throw new Error('Archive projects from the desktop app.');
  }

  async deleteChat(id: string): Promise<void> {
    // The same delete the desktop runs: a running agent is stopped first.
    await this.command({ type: 'chat_presentation', session_id: id, action: 'delete' }, 'chat_presentation_ack');
  }

  async suggestion(current: Agent): Promise<Agent | null> {
    // Rust picks it from the user's fallback order and limits (switch_target).
    const r = await this.command({ type: 'switch_target', current }, 'switch_target');
    return typeof r.agent === 'string' ? (r.agent as Agent) : null;
  }

  async insights(range: Range): Promise<Insights> {
    const s = await this.snap();
    const t = s.timelines?.[range === 'all' ? 'all' : range] || {};
    const basis = (t.cost_basis || 'estimated') as Trust;
    const roi = new Map((s.roi_by_timeline?.[range]?.roi_by_provider || []).map((r) => [r.provider, r]));
    // Desktops from 1.4.1 send the real per-range totals; older ones only the newest sessions.
    const reported = s.projects_by_timeline?.[range === 'all' ? 'all' : range];
    const projects = projectTotals(reported || (s.sessions || []).map((row) => ({ name: row.project_name || 'No project', sessions: 1, total_tokens: row.total_tokens, cost_usd: row.total_cost_usd })));
    return {
      tokens: t.total_tokens ?? 0,
      costUsd: t.total_cost_usd ?? 0,
      basis,
      cacheSavedUsd: t.total_cache_savings_usd ?? 0,
      days: (s.activity_heatmap?.days || []).map((d) => ({ date: d.date, tokens: d.total_tokens, level: d.level })),
      activeDays: s.activity_heatmap?.stats.active_days ?? 0,
      streak: s.activity_heatmap?.stats.current_streak ?? 0,
      agents: (t.providers || []).map((p) => {
        const r = roi.get(p.provider);
        return { name: p.provider, costUsd: p.total_cost_usd, basis, planUsd: r?.monthly_plan_usd ?? r?.plan_usd ?? 0, multiplier: r && r.plan_usd > 0 ? r.multiplier : null };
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
}
