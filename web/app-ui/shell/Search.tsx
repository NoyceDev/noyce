// Quick open, command palette, and full-text message search.
// Opens from the title bar search button or its shortcuts (shortcuts.ts: Ctrl/Cmd+K, Ctrl/Cmd+P and
// Ctrl/Cmd+Shift+P unless changed).
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat, MessageSearchFilters, MessageSearchHit, MessageSearchPage, Project } from '../data/source';
import type { WorkspacePane } from '../ui/workspace-layout';
import { ago } from '../ui/format';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { paneLabels } from '../ui/WorkspaceLayout';
import {
  dateRangeToBounds,
  formatSearchError,
  groupHitsByChat,
  parseSnippetParts,
  type DatePreset,
} from './message-search';
import { keyLabel, keysOf, type ShortcutId, useOverrides } from '../ui/shortcuts';
import { buildPaletteItems, createFileSearcher, type PaletteMode, type RepoEntry } from './quick-open';

/** `shortcut`: the action of shortcuts.ts that runs the same thing; its keys show beside it. */
export type SearchCommand = { id?: string; title: string; detail?: string; shortcut?: ShortcutId; action: () => void };

export type WorkspaceBridge = {
  chatId: string;
  openTabs: { path: string; name: string }[];
  panes: WorkspacePane[];
  searchDir: (dir: string) => Promise<RepoEntry[]>;
  activateTab: (path: string) => void;
  openFile: (path: string) => Promise<void>;
  activatePane: (pane: WorkspacePane) => void;
  commands: SearchCommand[];
};

const AGENT_CHIPS: { id: string; label: string }[] = [
  { id: '', label: 'All agents' },
  { id: 'claude', label: 'Claude' },
  { id: 'codex', label: 'Codex' },
  { id: 'antigravity', label: 'Antigravity' },
];

const DATE_CHIPS: { id: DatePreset; label: string }[] = [
  { id: 'all', label: 'Any time' },
  { id: '24h', label: '24h' },
  { id: '7d', label: '7d' },
  { id: '30d', label: '30d' },
];

const AGENT_LABELS: Record<string, string> = {
  claude: 'Claude',
  'claude-code': 'Claude',
  codex: 'Codex',
  antigravity: 'Antigravity',
};

const ROLE_LABELS: Record<string, string> = {
  user: 'You',
  assistant: 'Agent',
  tool: 'Tool',
};

const PAGE_SIZE = 30;

export function Search({
  mode = 'search',
  chats,
  projects = [],
  commands = [],
  workspace = null,
  onSearchMessages,
  onOpen,
  onOpenProject,
  onClose,
}: {
  mode?: PaletteMode;
  chats: Chat[];
  projects?: Project[];
  commands?: SearchCommand[];
  workspace?: WorkspaceBridge | null;
  onSearchMessages?: (query: string, filters?: MessageSearchFilters) => Promise<MessageSearchPage>;
  onOpen: (id: string, eventId?: string) => void;
  onOpenProject?: (project: Project) => void;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<'quick' | 'messages'>('quick');
  const [query, setQuery] = useState(mode === 'commands' ? '>' : '');
  const [active, setActive] = useState(0);
  const [files, setFiles] = useState<RepoEntry[]>([]);
  const [searching, setSearching] = useState(false);
  const [fileError, setFileError] = useState('');
  const [retryTick, setRetryTick] = useState(0);

  // Message search state
  const [agentFilter, setAgentFilter] = useState('');
  const [projectFilter, setProjectFilter] = useState('');
  const [dateFilter, setDateFilter] = useState<DatePreset>('all');
  const [msgHits, setMsgHits] = useState<MessageSearchHit[]>([]);
  const [msgTotal, setMsgTotal] = useState(0);
  const [msgHasMore, setMsgHasMore] = useState(false);
  const [msgIndexing, setMsgIndexing] = useState(false);
  const [msgLoading, setMsgLoading] = useState(false);
  const [msgLoadingMore, setMsgLoadingMore] = useState(false);
  const [msgError, setMsgError] = useState('');
  const [msgRetryTick, setMsgRetryTick] = useState(0);
  const [msgMoreError, setMsgMoreError] = useState('');
  const msgGen = useRef(0);

  const input = useRef<HTMLInputElement>(null);
  const activated = useRef(false);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    input.current?.focus();
    return () => { if (!activated.current) before?.focus(); };
  }, []);

  const visibleProjects = useMemo(
    () => projects.filter((p) => !p.archived),
    [projects],
  );

  const searcher = useMemo(
    () => (workspace ? createFileSearcher((_chatId, dir) => workspace.searchDir(dir)) : null),
    [workspace],
  );

  const isCommandQuery = tab === 'quick' && (mode === 'commands' || query.trimStart().startsWith('>'));

  // Workspace file search (Quick open tab)
  useEffect(() => {
    if (tab !== 'quick' || !searcher || !workspace || isCommandQuery || !query.trim()) {
      setFiles([]);
      setSearching(false);
      setFileError('');
      return;
    }
    const token = { cancelled: false };
    setSearching(true);
    setFileError('');
    const timer = window.setTimeout(() => {
      void searcher(workspace.chatId, query, token).then((res) => {
        if (token.cancelled) return;
        setFiles(res.files);
        setFileError(res.error ?? '');
        setSearching(false);
      });
    }, 80);
    return () => {
      token.cancelled = true;
      window.clearTimeout(timer);
    };
  }, [tab, searcher, workspace, isCommandQuery, query, retryTick]);

  // Full-text message search (Messages tab)
  useEffect(() => {
    if (tab !== 'messages' || !onSearchMessages) return;
    const trimmed = query.trim();
    msgGen.current += 1;
    const gen = msgGen.current;
    setMsgMoreError('');
    if (trimmed.length < 2) {
      setMsgHits([]);
      setMsgTotal(0);
      setMsgHasMore(false);
      setMsgError('');
      setMsgLoading(false);
      return;
    }
    let cancelled = false;
    setMsgLoading(true);
    setMsgError('');
    const timer = window.setTimeout(() => {
      const bounds = dateRangeToBounds(dateFilter);
      void onSearchMessages(trimmed, {
        project: projectFilter || undefined,
        agent: agentFilter || undefined,
        from: bounds.from,
        limit: PAGE_SIZE,
        offset: 0,
      }).then(
        (page) => {
          if (cancelled || gen !== msgGen.current) return;
          setMsgHits(page.hits);
          setMsgTotal(page.total);
          setMsgHasMore(page.has_more);
          setMsgIndexing(page.indexing);
          setMsgLoading(false);
        },
        (err) => {
          if (cancelled || gen !== msgGen.current) return;
          setMsgHits([]);
          setMsgTotal(0);
          setMsgHasMore(false);
          setMsgError(formatSearchError(err));
          setMsgLoading(false);
        },
      );
    }, 150);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [tab, onSearchMessages, query, agentFilter, projectFilter, dateFilter, msgRetryTick]);

  const loadMoreMessages = () => {
    if (!onSearchMessages || msgLoadingMore || !msgHasMore) return;
    const trimmed = query.trim();
    if (!trimmed) return;
    setMsgLoadingMore(true);
    setMsgMoreError('');
    const gen = msgGen.current;
    const bounds = dateRangeToBounds(dateFilter);
    void onSearchMessages(trimmed, {
      project: projectFilter || undefined,
      agent: agentFilter || undefined,
      from: bounds.from,
      limit: PAGE_SIZE,
      offset: msgHits.length,
    }).then(
      (page) => {
        if (gen !== msgGen.current) { setMsgLoadingMore(false); return; }
        setMsgHits((prev) => [...prev, ...page.hits]);
        setMsgTotal(page.total);
        setMsgHasMore(page.has_more);
        setMsgIndexing(page.indexing);
        setMsgLoadingMore(false);
      },
      (err) => {
        if (gen === msgGen.current) setMsgMoreError(formatSearchError(err));
        setMsgLoadingMore(false);
      },
    );
  };

  useEffect(() => {
    document.getElementById(`search-${active}`)?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  const overrides = useOverrides();
  const results = useMemo(() => buildPaletteItems({
    query,
    mode,
    tabs: workspace?.openTabs.map((t) => ({
      path: t.path,
      name: t.name,
      activate: () => workspace.activateTab(t.path),
    })) ?? [],
    panes: workspace?.panes.map((p) => ({
      id: p,
      title: paneLabels[p],
      activate: () => workspace.activatePane(p),
    })) ?? [],
    workspaces: onOpenProject
      ? visibleProjects.map((p) => ({ id: p.id, name: p.name, activate: () => onOpenProject(p) }))
      : [],
    chats: chats.map((c) => ({
      id: c.id,
      title: c.title,
      project: c.project,
      lastAt: c.lastAt,
      activate: () => onOpen(c.id),
    })),
    files: workspace
      ? files.map((f) => ({
          path: f.path,
          name: f.name,
          activate: () => workspace.openFile(f.path),
        }))
      : [],
    commands: [...commands, ...(workspace?.commands ?? [])].map((c, idx) => ({
      id: c.id ?? `cmd-${idx}-${c.title}`,
      title: c.title,
      detail: c.detail ?? 'Command',
      keys: c.shortcut && keysOf(c.shortcut, overrides) ? keyLabel(keysOf(c.shortcut, overrides)) : undefined,
      activate: c.action,
    })),
  }), [query, mode, workspace, visibleProjects, onOpenProject, chats, onOpen, files, commands, overrides]);

  const msgGroups = useMemo(() => groupHitsByChat(msgHits), [msgHits]);
  const flatMsgHits = useMemo(() => msgGroups.flatMap((g) => g.hits), [msgGroups]);
  const itemCount = tab === 'messages' ? flatMsgHits.length : results.length;

  useEffect(() => setActive(0), [query, mode, tab, agentFilter, projectFilter, dateFilter]);

  const openQuick = (result: (typeof results)[number] | undefined) => {
    if (!result) return;
    const pending = result.activate();
    if (!(pending instanceof Promise)) { activated.current = true; onClose(); return; }
    setFileError('');
    void pending.then(() => { activated.current = true; onClose(); }, (err) => {
      setFileError(`Could not open ${result.title}: ${err instanceof Error ? err.message : 'unknown error'}. Check the file still exists, then try again.`);
    });
  };

  const openHit = (hit: MessageSearchHit | undefined) => {
    if (!hit) return;
    activated.current = true;
    onOpen(hit.chat_id, hit.event_id);
    onClose();
  };

  const switchTab = (next: 'quick' | 'messages') => {
    setTab(next);
    if (next === 'messages' && query.trimStart().startsWith('>')) {
      setQuery('');
    }
    input.current?.focus();
  };

  const hasActiveFilters = Boolean(agentFilter || projectFilter || dateFilter !== 'all');
  const clearFilters = () => {
    setAgentFilter('');
    setProjectFilter('');
    setDateFilter('all');
  };

  const placeholder = tab === 'messages'
    ? 'Search all chat messages across projects and agents'
    : isCommandQuery
      ? 'Type a command'
      : workspace
        ? 'Search files, tabs, chats and commands (> for commands)'
        : 'Search chats, workspaces and commands (> for commands)';

  const dialogLabel = tab === 'messages'
    ? 'Search messages'
    : isCommandQuery
      ? 'Command palette'
      : mode === 'quick-open'
        ? 'Quick open'
        : 'Search chats';

  let runningIndex = 0;

  return (
    <div className="modal-backdrop search-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div
        className={`modal search${tab === 'messages' ? ' search-messages' : ''}`}
        role="dialog"
        aria-modal="true"
        aria-label={dialogLabel}
        onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose(); } }}
      >
        <div className="search-field">
          <Icon name="search" size={16} />
          <input
            ref={input}
            value={query}
            placeholder={placeholder}
            aria-label={dialogLabel}
            aria-controls="search-results"
            aria-activedescendant={itemCount > 0 ? `search-${active}` : undefined}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                if (tab === 'messages' && active >= itemCount - 1 && msgHasMore) loadMoreMessages();
                setActive((i) => Math.max(0, Math.min(i + 1, itemCount - 1)));
              }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
              else if (e.key === 'Home') { e.preventDefault(); setActive(0); }
              else if (e.key === 'End') { e.preventDefault(); setActive(Math.max(0, itemCount - 1)); }
              else if (e.key === 'Enter') {
                e.preventDefault();
                if (tab === 'messages') openHit(flatMsgHits[active]);
                else openQuick(results[active]);
              }
            }}
          />
          <button type="button" className="icon-btn" aria-label="Close search" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>

        {onSearchMessages && (
          <div className="search-tabs" role="tablist" aria-label="Search mode">
            <button
              type="button"
              role="tab"
              aria-selected={tab === 'quick'}
              className="search-tab"
              data-active={tab === 'quick'}
              onClick={() => switchTab('quick')}
            >
              Quick open
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === 'messages'}
              className="search-tab"
              data-active={tab === 'messages'}
              onClick={() => switchTab('messages')}
            >
              Messages
            </button>
            {tab === 'messages' && query.trim() && !msgLoading && !msgError && (
              <span className="search-count">
                {msgTotal > 1000 ? '1000+' : msgTotal} {msgTotal === 1 ? 'match' : 'matches'}
                {msgIndexing ? ' (indexing history...)' : ''}
              </span>
            )}
          </div>
        )}

        {tab === 'messages' && onSearchMessages && (
          <div className="search-filters" aria-label="Message filters">
            <div className="search-chips" role="group" aria-label="Filter by agent">
              {AGENT_CHIPS.map((a) => (
                <button
                  key={a.id || 'all'}
                  type="button"
                  className="search-chip"
                  data-active={agentFilter === a.id}
                  aria-pressed={agentFilter === a.id}
                  onClick={() => setAgentFilter(a.id)}
                >
                  {a.label}
                </button>
              ))}
            </div>
            <div className="search-chips" role="group" aria-label="Filter by date">
              {DATE_CHIPS.map((d) => (
                <button
                  key={d.id}
                  type="button"
                  className="search-chip"
                  data-active={dateFilter === d.id}
                  aria-pressed={dateFilter === d.id}
                  onClick={() => setDateFilter(d.id)}
                >
                  {d.label}
                </button>
              ))}
              {visibleProjects.length > 0 && (
                <Select
                  className="search-select"
                  aria-label="Filter by project"
                  value={projectFilter}
                  onValueChange={setProjectFilter}
                >
                  <SelectOption value="">All projects</SelectOption>
                  {visibleProjects.map((p) => (
                    <SelectOption key={p.id} value={p.id}>{p.name}</SelectOption>
                  ))}
                </Select>
              )}
              {hasActiveFilters && (
                <button type="button" className="search-chip search-chip-clear" onClick={clearFilters}>
                  Clear
                </button>
              )}
            </div>
          </div>
        )}

        <div className="sr-only" role="status" aria-live="polite">
          {tab === 'messages'
            ? msgLoading
              ? 'Searching messages'
              : `${msgTotal > 1000 ? '1000+' : msgTotal} ${msgTotal === 1 ? 'match' : 'matches'}`
            : searching
              ? 'Searching files'
              : `${results.length} ${results.length === 1 ? 'result' : 'results'}`}
        </div>

        <div id="search-results" role="listbox" aria-label={dialogLabel} className="search-results">
          {tab === 'quick' ? (
            <>
              <LoadingState
                loading={searching}
                error={fileError}
                what="workspace files"
                onRetry={() => setRetryTick((n) => n + 1)}
                compact
                skeleton={<SkRows n={3} />}
              />
              {!searching && !fileError && results.length === 0 && <EmptyState size="inline" title={query.trim() ? <>Nothing matches &ldquo;{query.trim()}&rdquo;.</> : 'Chats, files and commands show here.'} reason={query.trim() ? 'Try fewer letters.' : undefined} />}
              {results.map((c, i) => (
                <button
                  key={c.id}
                  id={`search-${i}`}
                  type="button"
                  role="option"
                  aria-selected={i === active}
                  className="menu-item"
                  data-active={i === active}
                  onPointerMove={() => setActive(i)}
                  onClick={() => openQuick(c)}
                >
                  <span className="grow ellipsis">{c.title}</span>
                  <span className="sub ellipsis">{c.detail}</span>
                  {c.keys && <kbd className="palette-keys">{c.keys}</kbd>}
                </button>
              ))}
            </>
          ) : (
            <>
              {msgLoading && <SkRows n={5} icon={false} />}
              {msgError && (
                <div className="search-error" role="alert">
                  <span className="set-desc">{msgError}</span>
                  <button type="button" className="btn sm" onClick={() => setMsgRetryTick((n) => n + 1)}>Retry</button>
                </div>
              )}
              {!msgLoading && !msgError && query.trim().length < 2 && (
                <EmptyState size="inline" title={query.trim() ? 'Type at least 2 characters to search messages.' : 'Type to search user prompts, agent replies, and tool output across all chats.'} />
              )}
              {!msgLoading && !msgError && query.trim().length >= 2 && msgGroups.length === 0 && (
                <EmptyState size="inline" title={msgIndexing ? 'No matches yet.' : <>No messages match &ldquo;{query.trim()}&rdquo;.</>} reason={msgIndexing ? 'Noyce is still indexing older chats, so try again in a minute.' : undefined}
                  action={hasActiveFilters && <button type="button" className="btn sm" onClick={clearFilters}>Clear filters</button>} />
              )}
              {!msgLoading && !msgError && msgGroups.map((group) => (
                <div key={group.chatId} className="search-group">
                  <div className="search-group-head">
                    <span className="search-group-title ellipsis">{group.title}</span>
                    <span className="search-group-meta">
                      <span>{group.project}</span>
                      <span aria-hidden="true">/</span>
                      <span>{AGENT_LABELS[group.agent] || group.agent}</span>
                    </span>
                  </div>
                  {group.hits.map((hit) => {
                    const idx = runningIndex++;
                    const parts = parseSnippetParts(hit.snippet);
                    return (
                      <button
                        key={hit.event_id}
                        id={`search-${idx}`}
                        type="button"
                        role="option"
                        aria-selected={idx === active}
                        className="search-hit"
                        data-active={idx === active}
                        onPointerMove={() => setActive(idx)}
                        onClick={() => openHit(hit)}
                      >
                        <span className="search-hit-meta">
                          <span className="search-role">{ROLE_LABELS[hit.role] || hit.role}</span>
                          <span className="search-time">{ago(hit.timestamp)}</span>
                        </span>
                        <span className="search-snippet">
                          {parts.map((part, pi) =>
                            part.mark ? (
                              <mark key={pi} className="search-mark">{part.text}</mark>
                            ) : (
                              <span key={pi}>{part.text}</span>
                            ),
                          )}
                        </span>
                      </button>
                    );
                  })}
                </div>
              ))}
              {!msgLoading && !msgError && msgMoreError && (
                <div className="search-error" role="alert">
                  <span className="set-desc">{msgMoreError}</span>
                </div>
              )}
              {!msgLoading && !msgError && msgHasMore && (
                <div className="search-more">
                  <button type="button" className="btn sm" disabled={msgLoadingMore} onClick={loadMoreMessages}>
                    {msgLoadingMore ? 'Loading more...' : 'Load more'}
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
