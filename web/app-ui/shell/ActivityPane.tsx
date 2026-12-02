// Unified cross-worktree activity feed pane (desktop dockable side pane, phone full-screen sheet).
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ActivityFeedPage, ActivityItem, Source } from '../data/source';
import { agentName, ago, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { useRefreshOnReturn } from '../ui/live';

const KIND_BADGE: Record<string, { label: string; tone: 'neutral' | 'warn' | 'danger' | 'ok' }> = {
  started: { label: 'Started', tone: 'neutral' },
  approval_waiting: { label: 'Approval needed', tone: 'warn' },
  input_waiting: { label: 'Waiting for you', tone: 'warn' },
  finished: { label: 'Finished', tone: 'ok' },
  failed: { label: 'Failed', tone: 'danger' },
  approval_requested: { label: 'Approval asked', tone: 'neutral' },
  error_logged: { label: 'Error logged', tone: 'neutral' },
  files_changed: { label: 'Edits', tone: 'neutral' },
};

export function kindMeta(kind: string): { label: string; tone: 'neutral' | 'warn' | 'danger' | 'ok' } {
  return KIND_BADGE[kind] || { label: kind.charAt(0).toUpperCase() + kind.slice(1).replace(/_/g, ' '), tone: 'neutral' };
}

export function ActivityPane({
  source,
  onOpenChat,
  onOpenDiff,
  onClose,
}: {
  source: Source;
  onOpenChat: (chatId: string) => void;
  onOpenDiff?: (chatId: string) => void;
  onClose: () => void;
}) {
  const [agent, setAgent] = useState('all');
  const [worktree, setWorktree] = useState('all');
  const [needsAttention, setNeedsAttention] = useState(false);
  const [page, setPage] = useState(1);
  const [feed, setFeed] = useState<ActivityFeedPage | null>(null);
  const [items, setItems] = useState<ActivityItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState('');
  // Filter options only ever grow, so choosing one filter never hides the others.
  const [agentOptions, setAgentOptions] = useState<string[]>([]);
  const [worktreeOptions, setWorktreeOptions] = useState<string[]>([]);
  const latest = useRef(0);
  const pageRef = useRef(1);
  const paneRef = useRef<HTMLElement>(null);
  const isPhone = typeof window !== 'undefined' && window.matchMedia('(max-width: 760px)').matches;
  const supported = !!source.activityFeed;

  // Loads page 1, or the next page when `append`. A refresh re-reads every page already shown
  // so older items stay visible. Only the most recent request may write state.
  const load = useCallback(
    async (append = false) => {
      if (!source.activityFeed) {
        setLoading(false);
        return;
      }
      const id = ++latest.current;
      const query = {
        agent: agent === 'all' ? undefined : agent,
        worktree: worktree === 'all' ? undefined : worktree,
        needsAttention,
        limit: 30,
      };
      if (append) setLoadingMore(true);
      else setRefreshing(true);
      try {
        const first = append ? pageRef.current + 1 : 1;
        const last = append ? first : pageRef.current;
        let res = await source.activityFeed({ ...query, page: first });
        let all = res.items;
        for (let p = first + 1; p <= last; p += 1) {
          if (!res.has_more) break;
          res = await source.activityFeed({ ...query, page: p });
          all = all.concat(res.items);
        }
        if (id !== latest.current) return;
        const merged = (prev: ActivityItem[]) => {
          const base = append ? [...prev, ...all] : all;
          const seen = new Set<string>();
          return base.filter((i) => (seen.has(i.id) ? false : (seen.add(i.id), true)));
        };
        setFeed(res);
        setItems(merged);
        pageRef.current = res.page;
        setPage(res.page);
        const grow = (prev: string[], next: string[]) => (next.every((n) => prev.includes(n)) ? prev : [...new Set([...prev, ...next])].sort());
        setAgentOptions((prev) => grow(prev, res.agents));
        setWorktreeOptions((prev) => grow(prev, res.worktrees));
        setError('');
      } catch (e) {
        if (id !== latest.current) return;
        setError(reason(e as Error, 'the local daemon did not respond'));
      } finally {
        if (id === latest.current) {
          setLoading(false);
          setLoadingMore(false);
          setRefreshing(false);
        }
      }
    },
    [source, agent, worktree, needsAttention],
  );

  const resetAndLoad = () => { pageRef.current = 1; setPage(1); };

  useEffect(() => {
    pageRef.current = 1;
    void load(false);
  }, [load]);

  // Live updates: the daemon has no push stream for activity, so refresh every 5s and when
  // the window returns. Loaded older pages are kept.
  useEffect(() => {
    if (!supported) return undefined;
    const timer = window.setInterval(() => void load(false), 5000);
    return () => window.clearInterval(timer);
  }, [load, supported]);

  useRefreshOnReturn(() => void load(false));

  // Phone sheet behaves as a modal dialog: focus moves in, Escape closes, focus returns.
  useEffect(() => {
    if (!isPhone) return undefined;
    const opener = document.activeElement as HTMLElement | null;
    paneRef.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      opener?.focus?.();
    };
  }, [isPhone, onClose]);

  const handleOpen = (item: ActivityItem) => {
    if (item.target === 'diff' && onOpenDiff) {
      onOpenDiff(item.session_id);
      return;
    }
    onOpenChat(item.session_id);
  };

  const attentionCount = items.filter((i) => i.needs_attention).length;
  const agents = agentOptions;
  const worktrees = worktreeOptions;

  return (
    <aside
      ref={paneRef}
      tabIndex={-1}
      className="activity-pane"
      aria-label="Activity feed"
      role={isPhone ? 'dialog' : undefined}
      aria-modal={isPhone ? true : undefined}
      data-testid="activity-pane"
    >
      <header className="activity-head">
        <div className="activity-title-row">
          <h2 className="activity-title">Activity</h2>
          {feed && (
            <span className="activity-count">
              <span aria-hidden="true">{feed.total}</span>
              <span className="sr-only">{feed.total} {feed.total === 1 ? 'item' : 'items'}</span>
            </span>
          )}
          {attentionCount > 0 && (
            <span className="activity-badge tone-warn" data-testid="activity-attention-count">
              {attentionCount} needs you
            </span>
          )}
        </div>
        <div className="activity-head-actions">
          <button
            type="button"
            className="icon-btn"
            aria-label="Refresh activity"
            title="Refresh activity"
            onClick={() => void load(false)}
          >
            <Icon name="refresh" size={16} />
          </button>
          <button
            type="button"
            className="icon-btn"
            aria-label="Close activity"
            title="Close activity"
            onClick={onClose}
          >
            <Icon name="close" size={16} />
          </button>
        </div>
      </header>

      <div className="activity-filters" role="region" aria-label="Activity filters">
        <div className="activity-filter-row">
          <Select
            className="activity-select"
            aria-label="Filter by agent"
            value={agent}
            onValueChange={(v) => { setAgent(v); resetAndLoad(); }}
          >
            <SelectOption value="all">All agents</SelectOption>
            {agents.map((a) => (
              <SelectOption key={a} value={a}>{agentName(a)}</SelectOption>
            ))}
          </Select>
          <Select
            className="activity-select"
            aria-label="Filter by worktree"
            value={worktree}
            onValueChange={(v) => { setWorktree(v); resetAndLoad(); }}
          >
            <SelectOption value="all">All worktrees</SelectOption>
            {worktrees.map((w) => (
              <SelectOption key={w} value={w}>{w}</SelectOption>
            ))}
          </Select>
        </div>
        <div className="activity-filter-row">
          <button
            type="button"
            className="pill-btn"
            aria-pressed={needsAttention}
            onClick={() => { setNeedsAttention((v) => !v); resetAndLoad(); }}
          >
            Needs attention only
          </button>
          {(agent !== 'all' || worktree !== 'all' || needsAttention) && (
            <button
              type="button"
              className="btn ghost sm"
              onClick={() => { setAgent('all'); setWorktree('all'); setNeedsAttention(false); resetAndLoad(); }}
            >
              Clear
            </button>
          )}
        </div>
      </div>

      <div className="activity-body" aria-busy={loading || refreshing} data-pending={refreshing && !loading ? 'true' : undefined}>
        {!supported && (
          <div className="activity-empty" role="status">
            <p className="activity-empty-title">Activity is not available on this connection.</p>
            <p className="activity-empty-sub">
              This connection (phone link, account or demo) does not carry the activity feed, so an empty list would be misleading. Open Gnomcode on the computer that runs your agents to see activity across worktrees.
            </p>
          </div>
        )}

        {supported && (
          <LoadingState
            loading={loading && !feed}
            error={error}
            what="the activity feed"
            recovery="Check that Gnomcode is running, then select Retry."
            onRetry={() => void load(false)}
            skeleton={<SkRows n={6} />}
          />
        )}
        {supported && error && items.length > 0 && (
          <p className="activity-empty-sub" role="status">The items below are from the last successful load and may be out of date.</p>
        )}

        {supported && !loading && !error && items.length === 0 && (
          <div className="activity-empty" role="status">
            <p className="activity-empty-title">
              {agent !== 'all' || worktree !== 'all' || needsAttention ? 'No activity matches these filters.' : 'No activity yet.'}
            </p>
            <p className="activity-empty-sub">
              {needsAttention
                ? 'Nothing is waiting for your approval, input, or recovery right now.'
                : 'Start an agent session or clear filters to see recent events across worktrees.'}
            </p>
          </div>
        )}

        {items.length > 0 && (
          <ul className="activity-list" aria-label="Activity items">
            {items.map((item) => {
              const meta = kindMeta(item.kind);
              const when = ago(item.timestamp);
              return (
                <li key={item.id} className={`activity-item${item.needs_attention ? ' is-attention' : ''}`}>
                  <div className="activity-item-top">
                    <span className={`activity-badge tone-${meta.tone}`}>{meta.label}</span>
                    <span className="activity-meta ellipsis">{agentName(item.agent)}</span>
                    <span className="activity-sep" aria-hidden="true">·</span>
                    <span className="activity-meta ellipsis" title={item.worktree}>{item.worktree}</span>
                    <span className="spacer" />
                    <span className="activity-time">{when === 'now' ? 'now' : `${when} ago`}</span>
                  </div>

                  <button
                    type="button"
                    className="activity-item-btn"
                    onClick={() => handleOpen(item)}
                  >
                    <span className="activity-item-title ellipsis">{item.session_title}</span>
                    <span className="sr-only">{item.target === 'diff' ? ', open diff' : ', open chat'}</span>
                  </button>
                  {!item.needs_attention && <div className="activity-item-summary">{item.summary}</div>}

                  {item.files_changed !== undefined && item.files_changed > 0 && (
                    <div className="activity-item-files">
                      {item.files_changed} {item.files_changed === 1 ? 'edit' : 'edits'} · Open diff
                    </div>
                  )}

                  {item.needs_attention && item.attention && (
                    <div className="activity-attention-box">
                      <div><strong>What:</strong> {item.attention.what}</div>
                      <div><strong>Why:</strong> {item.attention.why}</div>
                      <div><strong>Next step:</strong> {item.attention.next_step}</div>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}

        {feed?.has_more && (
          <div className="activity-more">
            <button
              type="button"
              className="btn outline sm"
              disabled={loadingMore}
              onClick={() => void load(true)}
            >
              {loadingMore ? 'Loading older activity...' : 'Load older activity'}
            </button>
          </div>
        )}
      </div>
    </aside>
  );
}
