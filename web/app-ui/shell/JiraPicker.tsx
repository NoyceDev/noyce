import { useCallback, useEffect, useRef, useState } from 'react';
import type { Project, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { Select, SelectOption } from '../ui/Select';
import {
  branchNameForIssue,
  buildJiraSearchParams,
  formatJiraError,
  initialPromptForIssue,
  type JiraIssue,
  type JiraSessionLink,
} from '../ui/jira';

export function JiraPicker({
  source,
  projects,
  sessionId,
  onClose,
  onOpenSettings,
  onStartedChat,
  onLinked,
}: {
  source: Source;
  projects: Project[];
  /** When set, links the picked issue to this existing session instead of starting a new one. */
  sessionId?: string;
  onClose: () => void;
  onOpenSettings?: () => void;
  onStartedChat?: (chatId: string) => void;
  onLinked?: (link: JiraSessionLink) => void;
}) {
  const api = source.desktop;
  const dialog = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useState('');
  const [jql, setJql] = useState('');
  const [mineOnly, setMineOnly] = useState(true);
  const [showJql, setShowJql] = useState(false);
  const [issues, setIssues] = useState<JiraIssue[] | null>(null);
  const [selected, setSelected] = useState<JiraIssue | null>(null);
  const [folder, setFolder] = useState(() => projects[0]?.folder || '');
  const [loading, setLoading] = useState(false);
  const [starting, setStarting] = useState<'' | 'chat' | 'worktree' | 'link'>('');
  const [error, setError] = useState('');

  useEffect(() => {
    if (!folder && projects[0]?.folder) setFolder(projects[0].folder);
  }, [folder, projects]);

  const search = useCallback(async (opts?: { q?: string; jql?: string; mine?: boolean }) => {
    if (!api) return;
    setLoading(true);
    setError('');
    try {
      const qs = buildJiraSearchParams({
        q: opts?.q ?? query,
        jql: opts?.jql ?? (showJql ? jql : ''),
        mine: opts?.mine ?? mineOnly,
      });
      const res = await api.get<{ issues: JiraIssue[]; jql: string }>(`jira/issues?${qs}`);
      const list = res.issues || [];
      setIssues(list);
      setSelected((prev) => (prev && list.some((i) => i.key === prev.key) ? prev : list[0] ?? null));
    } catch (e) {
      setIssues([]);
      setSelected(null);
      setError(formatJiraError(e, 'Could not load Jira issues. Check your Jira connection in Settings > Jira.'));
    } finally {
      setLoading(false);
    }
  }, [api, jql, mineOnly, query, showJql]);

  useEffect(() => {
    void search();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      before?.focus();
    };
  }, [onClose]);

  const linkIssue = async (targetSessionId: string, issue: JiraIssue): Promise<JiraSessionLink> => {
    if (!api) throw new Error('Desktop daemon is not connected.');
    const payload: JiraSessionLink = {
      key: issue.key,
      summary: issue.summary,
      status: issue.status,
      url: issue.url,
      project_key: issue.project_key,
    };
    const res = await api.put<{ issue: JiraSessionLink }>(
      `sessions/${encodeURIComponent(targetSessionId)}/jira`,
      payload,
    );
    return res.issue || payload;
  };

  const handleLinkExisting = async (issue: JiraIssue) => {
    if (!sessionId) return;
    setStarting('link');
    setError('');
    try {
      const linked = await linkIssue(sessionId, issue);
      onLinked?.(linked);
      onClose();
    } catch (e) {
      setError(formatJiraError(e, 'Could not link this Jira issue to the session. Try again.'));
    } finally {
      setStarting('');
    }
  };

  const handleStart = async (issue: JiraIssue, worktree: boolean) => {
    const targetFolder = folder.trim();
    if (!targetFolder) {
      setError('Choose a project folder before starting a chat from a Jira issue.');
      return;
    }
    setStarting(worktree ? 'worktree' : 'chat');
    setError('');
    try {
      const chatId = await source.launch('claude-code', targetFolder, undefined, { worktree });
      await linkIssue(chatId, issue);
      await source.send(chatId, initialPromptForIssue(issue));
      onStartedChat?.(chatId);
      onClose();
    } catch (e) {
      setError(formatJiraError(e, 'Could not start a session from this Jira issue. Check that the folder is accessible and try again.'));
    } finally {
      setStarting('');
    }
  };

  return (
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal jira-picker" role="dialog" aria-modal="true" aria-labelledby="jira-picker-title" ref={dialog} tabIndex={-1}>
        <div className="set-head">
          <h1 id="jira-picker-title">{sessionId ? 'Link Jira issue' : 'Jira issues'}</h1>
          <button type="button" className="icon-btn" aria-label="Close Jira picker" onClick={onClose}>
            <Icon name="close" size={18} />
          </button>
        </div>

        <form
          className="jira-filter-bar"
          onSubmit={(e) => {
            e.preventDefault();
            void search();
          }}
        >
          <input
            type="search"
            className="input grow"
            aria-label="Search Jira issues"
            placeholder="Filter by key or summary (e.g. ENG-42)"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button
            type="button"
            className="btn"
            aria-pressed={mineOnly}
            onClick={() => {
              const next = !mineOnly;
              setMineOnly(next);
              void search({ mine: next });
            }}
          >
            Assigned to me
          </button>
          <button
            type="button"
            className="btn outline"
            aria-expanded={showJql}
            onClick={() => setShowJql((v) => !v)}
          >
            JQL
          </button>
          <button type="submit" className="btn primary" disabled={loading}>
            {loading ? 'Searching...' : 'Search'}
          </button>
        </form>

        {showJql && (
          <div className="jira-jql-row">
            <input
              type="text"
              className="input grow"
              aria-label="JQL query"
              placeholder="assignee = currentUser() AND resolution = Unresolved ORDER BY updated DESC"
              value={jql}
              onChange={(e) => setJql(e.target.value)}
            />
          </div>
        )}

        {error && (
          <div className="jira-error-box" role="alert">
            <p className="error">{error}</p>
            {onOpenSettings && error.toLowerCase().includes('settings') && (
              <button type="button" className="btn outline" onClick={() => { onClose(); onOpenSettings(); }}>
                Open Jira settings
              </button>
            )}
          </div>
        )}

        <div className="jira-issue-list" role="listbox" aria-label="Jira issues">
          {issues === null && <p className="set-desc">Loading issues...</p>}
          {issues !== null && issues.length === 0 && !error && (
            <p className="empty">No Jira issues matched this filter.</p>
          )}
          {(issues || []).map((issue) => {
            const active = selected?.key === issue.key;
            return (
              <button
                key={issue.key}
                type="button"
                role="option"
                aria-selected={active}
                className={`jira-issue-row${active ? ' active' : ''}`}
                onClick={() => setSelected(issue)}
              >
                <div className="jira-issue-top">
                  <span className="jira-key">{issue.key}</span>
                  <span className="pill">{issue.status}</span>
                  {issue.issue_type && <span className="faint">{issue.issue_type}</span>}
                </div>
                <div className="jira-issue-summary">{issue.summary}</div>
                {issue.description && (
                  <div className="set-desc ellipsis">{issue.description}</div>
                )}
              </button>
            );
          })}
        </div>

        {selected && (
          <div className="jira-picker-footer">
            {!sessionId && (
              <div className="jira-folder-row">
                <label className="set-desc" htmlFor="jira-folder-select">Project folder</label>
                <Select id="jira-folder-select" className="grow" aria-label="Project folder" value={folder} disabled={projects.length === 0} onValueChange={setFolder}>
                  {projects.length === 0
                    ? <SelectOption value="">No projects yet</SelectOption>
                    : projects.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
                </Select>
                <span className="faint jira-branch-hint">Branch: {branchNameForIssue(selected.key)}</span>
              </div>
            )}
            <div className="jira-actions">
              {sessionId ? (
                <button
                  type="button"
                  className="btn primary"
                  disabled={starting !== ''}
                  onClick={() => void handleLinkExisting(selected)}
                >
                  {starting === 'link' ? 'Linking...' : `Link ${selected.key}`}
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    className="btn primary"
                    disabled={starting !== ''}
                    onClick={() => void handleStart(selected, false)}
                  >
                    {starting === 'chat' ? 'Starting...' : 'Start chat'}
                  </button>
                  <button
                    type="button"
                    className="btn"
                    disabled={starting !== ''}
                    onClick={() => void handleStart(selected, true)}
                  >
                    {starting === 'worktree' ? 'Starting...' : 'Start in worktree'}
                  </button>
                </>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
