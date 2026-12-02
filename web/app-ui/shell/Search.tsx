// Quick open and command palette. Opens from the title bar search button, Ctrl/Cmd+K, Ctrl/Cmd+P, or Ctrl/Cmd+Shift+P.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat, Project } from '../data/source';
import type { WorkspacePane } from '../ui/workspace-layout';
import { Icon } from '../ui/Icon';
import { paneLabels } from '../ui/WorkspaceLayout';
import { buildPaletteItems, createFileSearcher, type PaletteMode, type RepoEntry } from './quick-open';

export type SearchCommand = { id?: string; title: string; detail?: string; action: () => void };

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


export function Search({
  mode = 'search',
  chats,
  projects = [],
  commands = [],
  workspace = null,
  onOpen,
  onOpenProject,
  onClose,
}: {
  mode?: PaletteMode;
  chats: Chat[];
  projects?: Project[];
  commands?: SearchCommand[];
  workspace?: WorkspaceBridge | null;
  onOpen: (id: string) => void;
  onOpenProject?: (project: Project) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState(mode === 'commands' ? '>' : '');
  const [active, setActive] = useState(0);
  const [files, setFiles] = useState<RepoEntry[]>([]);
  const [searching, setSearching] = useState(false);
  const [fileError, setFileError] = useState('');
  const [retryTick, setRetryTick] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const activated = useRef(false);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    input.current?.focus();
    return () => { if (!activated.current) before?.focus(); };
  }, []);

  const searcher = useMemo(
    () => (workspace ? createFileSearcher((_chatId, dir) => workspace.searchDir(dir)) : null),
    [workspace],
  );

  const isCommandQuery = mode === 'commands' || query.trimStart().startsWith('>');
  useEffect(() => {
    if (!searcher || !workspace || isCommandQuery || !query.trim()) {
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
  }, [searcher, workspace, isCommandQuery, query, retryTick]);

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
      ? projects.filter((p) => !p.archived).map((p) => ({ id: p.id, name: p.name, activate: () => onOpenProject(p) }))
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
      activate: c.action,
    })),
  }), [query, mode, workspace, projects, onOpenProject, chats, onOpen, files, commands]);

  useEffect(() => setActive(0), [query, mode]);

  const open = (result: (typeof results)[number] | undefined) => {
    if (!result) return;
    const pending = result.activate();
    if (!(pending instanceof Promise)) { onClose(); return; }
    // Stay open on failure so the error and a retry are visible.
    setFileError('');
    void pending.then(() => { activated.current = true; onClose(); }, (err) => {
      setFileError(`Could not open ${result.title}: ${err instanceof Error ? err.message : 'unknown error'}. Check the file still exists, then try again.`);
    });
  };

  const placeholder = isCommandQuery
    ? 'Type a command'
    : workspace
      ? 'Search files, tabs, chats and commands (> for commands)'
      : 'Search chats, workspaces and commands (> for commands)';

  const dialogLabel = isCommandQuery ? 'Command palette' : mode === 'quick-open' ? 'Quick open' : 'Search chats';
  return (
    <div className="modal-backdrop search-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal search" role="dialog" aria-modal="true" aria-label={dialogLabel} onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
        <div className="search-field">
          <Icon name="search" size={16} />
          <input
            ref={input}
            value={query}
            placeholder={placeholder}
            aria-label={dialogLabel}
            aria-controls="search-results"
            aria-activedescendant={results[active] ? `search-${active}` : undefined}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') { e.preventDefault(); setActive((i) => Math.max(0, Math.min(i + 1, results.length - 1))); }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
              else if (e.key === 'Home') { e.preventDefault(); setActive(0); }
              else if (e.key === 'End') { e.preventDefault(); setActive(Math.max(0, results.length - 1)); }
              else if (e.key === 'Enter') { e.preventDefault(); open(results[active]); }
            }}
          />
          <button type="button" className="icon-btn" aria-label="Close search" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>
        <div className="sr-only" role="status" aria-live="polite">
          {searching ? 'Searching files' : `${results.length} ${results.length === 1 ? 'result' : 'results'}`}
        </div>
        <div id="search-results" role="listbox" aria-label={dialogLabel} className="search-results">
          {searching && <p className="set-desc">Searching workspace files...</p>}
          {fileError && (
            <div className="search-error" role="status">
              <span className="set-desc">{fileError}</span>
              <button type="button" className="btn" onClick={() => setRetryTick((n) => n + 1)}>Retry</button>
            </div>
          )}
          {!searching && results.length === 0 && <p className="set-desc">No results.</p>}
          {results.map((c, i) => (
            <button key={c.id} id={`search-${i}`} type="button" role="option" aria-selected={i === active} className="menu-item" data-active={i === active} onPointerMove={() => setActive(i)} onClick={() => open(c)}>
              <span className="grow ellipsis">{c.title}</span>
              <span className="sub ellipsis">{c.detail}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
