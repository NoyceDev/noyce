// Unified cross-worktree activity feed pane (desktop dockable side pane, phone full-screen sheet).
// It works like a notification list: rows can be dismissed one by one or all at once (with Undo),
// and the dismissals live in the desktop's database so every device sees the same list.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ActivityFeedPage, ActivityItem, Source } from '../data/source';
import { agentName, ago, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { useRefreshOnReturn } from '../ui/live';
import { useDataChanged } from '../data/changes';
import { useBusy } from '../ui/busy';
import { isUnread, kindMeta, rowDetail, rowDot } from '../ui/activity-feed';

export { kindMeta } from '../ui/activity-feed';

const SEEN_KEY = 'noyce-activity-seen';
const UNDO_MS = 6000;

function readSeen(): number | null {
  try {
    const raw = window.localStorage.getItem(SEEN_KEY);
    const at = raw ? Number(raw) : NaN;
    return Number.isFinite(at) ? at : null;
  } catch {
    return null;
  }
}

function writeSeen(at: number) {
  try { window.localStorage.setItem(SEEN_KEY, String(at)); } catch { /* private mode: new-item marks are a nicety */ }
}

/** A feed that never answers (a link stuck connecting) becomes an error with Retry instead of skeletons forever. */
const FEED_TIMEOUT_MS = 20000;
function withTimeout<T>(work: Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error('your computer did not answer in time')), FEED_TIMEOUT_MS);
    work.then((v) => { window.clearTimeout(timer); resolve(v); }, (e) => { window.clearTimeout(timer); reject(e); });
  });
}

export function ActivityPane({
  source,
  onOpenChat,
  onOpenDiff,
  onClose,
  onChanged,
}: {
  source: Source;
  onOpenChat: (chatId: string) => void;
  onOpenDiff?: (chatId: string) => void;
  onClose: () => void;
  /** Called after a dismiss, Clear all or Undo so the top-bar count can refresh. */
  onChanged?: () => void;
}) {
  const [agent, setAgent] = useState('all');
  const [worktree, setWorktree] = useState('all');
  const [needsAttention, setNeedsAttention] = useState(false);
  const [feed, setFeed] = useState<ActivityFeedPage | null>(null);
  const [items, setItems] = useState<ActivityItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState('');
  const [actionError, setActionError] = useState('');
  const [undo, setUndo] = useState<{ batch: string; text: string } | null>(null);
  // Filter options only ever grow, so choosing one filter never hides the others.
  const [agentOptions, setAgentOptions] = useState<string[]>([]);
  const [worktreeOptions, setWorktreeOptions] = useState<string[]>([]);
  // Items newer than the last time the pane was opened are marked new.
  const [seenAt] = useState(readSeen);
  const latest = useRef(0);
  const pageRef = useRef(1);
  const paneRef = useRef<HTMLElement>(null);
  const isPhone = typeof window !== 'undefined' && window.matchMedia('(max-width: 760px)').matches;
  const supported = !!source.activityFeed;
  const canDismiss = !!source.dismissActivity;
  const filtered = agent !== 'all' || worktree !== 'all' || needsAttention;

  useEffect(() => {
    writeSeen(Date.now());
    return () => writeSeen(Date.now());
  }, []);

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
        let res = await withTimeout(source.activityFeed({ ...query, page: first }));
        let all = res.items;
        for (let p = first + 1; p <= last; p += 1) {
          if (!res.has_more) break;
          res = await withTimeout(source.activityFeed({ ...query, page: p }));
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

  const resetPage = () => { pageRef.current = 1; };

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
  // A chat deleted or answered anywhere, or a dismiss on another device, shows here at once.
  useDataChanged(source, ['activity', 'chats', 'approvals', 'worktrees'], () => void load(false));
  // Agent progress shows as it is stored, not on the next five-second check.
  useDataChanged(source, ['messages'], () => void load(false), 800);
  const busy = useBusy();

  // The Undo offer goes away by itself after a few seconds.
  useEffect(() => {
    if (!undo) return undefined;
    const timer = window.setTimeout(() => setUndo(null), UNDO_MS);
    return () => window.clearTimeout(timer);
  }, [undo]);

  // Phone sheet behaves as a modal dialog: focus moves in, Escape closes, focus returns.
  // onClose sits in a ref so a new one from the parent does not pull focus back to the sheet.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    if (!isPhone) return undefined;
    const opener = document.activeElement as HTMLElement | null;
    paneRef.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') close.current(); };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      opener?.focus?.();
    };
  }, [isPhone]);

  const handleOpen = (item: ActivityItem) => {
    // Bot rows have no chat yet: they open Automations, where requests and bots live.
    if (item.target === 'automations') {
      window.location.hash = '#/automations';
      return;
    }
    if (item.target === 'diff' && onOpenDiff) {
      onOpenDiff(item.session_id);
      return;
    }
    onOpenChat(item.session_id);
  };

  const dismiss = async (item: ActivityItem) => {
    if (!source.dismissActivity) return;
    setActionError('');
    // Keep keyboard focus in the list: the next row (or the previous one) takes it.
    const rows = [...(paneRef.current?.querySelectorAll<HTMLButtonElement>('.activity-row-main') || [])];
    const at = rows.findIndex((b) => b.dataset.id === item.id);
    const next = rows[at + 1] || rows[at - 1];
    // Hide the row at once; a failure brings it back with the reload and says why.
    setItems((prev) => prev.filter((i) => i.id !== item.id));
    next?.focus();
    try {
      const res = await source.dismissActivity({ ids: [item.id], agent, worktree, needsAttention });
      setUndo({ batch: res.batch, text: `Dismissed ${item.session_title}.` });
    } catch (e) {
      setActionError(`Could not dismiss that item: ${reason(e as Error, 'the desktop did not answer')}. It is still in the list; try again.`);
    }
    void load(false);
    onChanged?.();
  };

  const clearAll = () => busy.run('clear', async () => {
    if (!source.dismissActivity) return;
    setActionError('');
    try {
      const res = await source.dismissActivity({ agent, worktree, needsAttention });
      setItems([]);
      resetPage();
      if (res.dismissed > 0) setUndo({ batch: res.batch, text: `Cleared ${res.dismissed} ${res.dismissed === 1 ? 'item' : 'items'}.` });
    } catch (e) {
      setActionError(`Could not clear the list: ${reason(e as Error, 'the desktop did not answer')}. Nothing was removed; try again.`);
    }
    void load(false);
    onChanged?.();
  });

  const undoLast = async () => {
    if (!undo || !source.undoActivityDismiss) return;
    const { batch } = undo;
    setUndo(null);
    try {
      await source.undoActivityDismiss(batch);
    } catch (e) {
      setActionError(`Could not bring those items back: ${reason(e as Error, 'the desktop did not answer')}.`);
    }
    void load(false);
    onChanged?.();
  };

  const total = feed?.total ?? 0;
  const attentionCount = feed?.attention ?? items.filter((i) => i.needs_attention).length;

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
        <h2 className="activity-title">Activity</h2>
        {feed && total > 0 && (
          <span className="activity-count">
            <span aria-hidden="true">{total}</span>
            <span className="sr-only">{total} {total === 1 ? 'item' : 'items'}</span>
          </span>
        )}
        {attentionCount > 0 && (
          <span className="activity-needs" data-testid="activity-attention-count">
            {attentionCount} need{attentionCount === 1 ? 's' : ''} you
          </span>
        )}
        <span className="grow" />
        {canDismiss && (
          <button
            type="button"
            className="btn ghost sm"
            disabled={items.length === 0 || busy.busy('clear')}
            title={filtered ? 'Dismiss everything these filters show' : 'Dismiss everything in the list'}
            onClick={() => void clearAll()}
          >
            {busy.busy('clear') ? 'Clearing...' : 'Clear all'}
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Refresh activity" title="Refresh activity" onClick={() => void load(false)}>
          <Icon name="refresh" size={16} />
        </button>
        <button type="button" className="icon-btn" aria-label="Close activity" title="Close activity" onClick={onClose}>
          <Icon name="close" size={16} />
        </button>
      </header>

      {supported && (
        <div className="activity-filters" role="region" aria-label="Activity filters">
          <Select
            className="activity-select"
            aria-label="Filter by agent"
            value={agent}
            onValueChange={(v) => { setAgent(v); resetPage(); }}
          >
            <SelectOption value="all">All agents</SelectOption>
            {agentOptions.map((a) => (
              <SelectOption key={a} value={a}>{agentName(a)}</SelectOption>
            ))}
          </Select>
          <Select
            className="activity-select"
            aria-label="Filter by worktree"
            value={worktree}
            onValueChange={(v) => { setWorktree(v); resetPage(); }}
          >
            <SelectOption value="all">All worktrees</SelectOption>
            {worktreeOptions.map((w) => (
              <SelectOption key={w} value={w}>{w}</SelectOption>
            ))}
          </Select>
          <button
            type="button"
            className="pill-btn activity-chip"
            aria-pressed={needsAttention}
            onClick={() => { setNeedsAttention((v) => !v); resetPage(); }}
          >
            Needs attention only
          </button>
          {filtered && (
            <button
              type="button"
              className="btn ghost sm"
              onClick={() => { setAgent('all'); setWorktree('all'); setNeedsAttention(false); resetPage(); }}
            >
              Clear filters
            </button>
          )}
        </div>
      )}

      <div className="activity-body" aria-busy={loading || refreshing} data-pending={refreshing && !loading ? 'true' : undefined}>
        {!supported && (
          <div className="activity-empty" role="status">
            <p className="activity-empty-title">Activity shows on your computer</p>
            <p className="activity-empty-sub">
              Open Noyce on the computer that runs your agents to see activity across all worktrees.
            </p>
          </div>
        )}

        {supported && (
          <LoadingState
            loading={loading && !feed}
            error={error}
            what="the activity feed"
            recovery="Check that Noyce is running, then select Retry."
            onRetry={() => void load(false)}
            skeleton={<SkRows n={6} />}
            compact
          />
        )}
        {supported && error && items.length > 0 && (
          <p className="activity-note" role="status">The items below are from the last successful load and may be out of date.</p>
        )}
        {actionError && <p className="activity-note activity-action-error" role="alert">{actionError}</p>}

        {supported && !loading && !error && items.length === 0 && (
          <div className="activity-empty" role="status">
            <p className="activity-empty-title">
              {filtered ? 'No activity matches these filters.' : 'Nothing to show.'}
            </p>
            <p className="activity-empty-sub">
              {needsAttention
                ? 'Nothing is waiting for your approval, input, or recovery right now.'
                : filtered
                  ? 'Clear filters to see everything, or wait for new events.'
                  : 'New events from your agents across all worktrees show here. Items you dismiss or clear stay hidden until something new happens.'}
            </p>
          </div>
        )}

        {items.length > 0 && (
          <ul className="activity-list" aria-label="Activity items">
            {items.map((item) => {
              const meta = kindMeta(item.kind);
              const when = ago(item.timestamp);
              const fresh = isUnread(item, seenAt);
              return (
                <li
                  key={item.id}
                  className={`activity-row${item.needs_attention ? ' is-attention' : ''}${fresh ? ' is-unread' : ''}`}
                  data-tone={meta.tone}
                >
                  <button type="button" className="activity-row-main" data-id={item.id} onClick={() => handleOpen(item)}>
                    <span className={`dot ${rowDot(item)}`} aria-hidden="true" />
                    <span className="activity-row-text">
                      <span className="activity-row-line">
                        <span className="activity-row-title ellipsis" title={item.session_title}>{item.session_title}</span>
                        <span className="activity-row-time">{when === 'now' ? 'now' : when ? `${when} ago` : ''}</span>
                      </span>
                      <span className="activity-row-detail ellipsis" title={item.summary}>{rowDetail(item, agentName(item.agent))}</span>
                      {item.needs_attention && item.attention && (
                        <span className="activity-row-next">{item.attention.why} {item.attention.next_step}</span>
                      )}
                    </span>
                    <span className="sr-only">
                      {fresh ? ', new' : ''}{item.needs_attention ? ', needs you' : ''}{item.target === 'diff' ? ', open diff' : item.target === 'automations' ? ', open Automations' : ', open chat'}
                    </span>
                  </button>
                  {canDismiss && (
                    <button
                      type="button"
                      className="icon-btn activity-row-dismiss"
                      aria-label={`Dismiss: ${item.session_title}`}
                      title="Dismiss"
                      onClick={() => void dismiss(item)}
                    >
                      <Icon name="close" size={14} />
                    </button>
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

      {undo && (
        <div className="activity-undo" role="status">
          <span className="grow ellipsis">{undo.text}</span>
          <button type="button" className="btn sm" onClick={() => void undoLast()}>Undo</button>
        </div>
      )}
    </aside>
  );
}
