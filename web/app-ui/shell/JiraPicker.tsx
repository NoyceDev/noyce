import { useCallback, useEffect, useRef, useState } from 'react';
import type { Model, Project, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { EmptyState, StatusBadge } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { explainServiceError } from '../ui/service-error';
import {
  branchNameForIssue,
  buildJiraSearchParams,
  initialPromptForIssue,
  jiraErrorCode,
  jiraErrorNeedsSettings,
  jiraStatusTone,
  jiraUpdated,
  type JiraIssue,
  type JiraSessionLink,
} from '../ui/jira';

/** Agents a Jira issue can start, in the order the picker offers them. */
const ISSUE_AGENTS: Array<[string, string]> = [['claude-code', 'Claude Code'], ['codex', 'Codex'], ['antigravity', 'Antigravity']];

export function JiraPicker({
  source,
  projects,
  sessionId,
  onClose,
  onOpenSettings,
  onStartedChat,
  onLinked,
  onNotice,
}: {
  source: Source;
  projects: Project[];
  /** When set, links the picked issue to this existing session instead of starting a new one. */
  sessionId?: string;
  onClose: () => void;
  onOpenSettings?: () => void;
  onStartedChat?: (chatId: string) => void;
  onLinked?: (link: JiraSessionLink) => void;
  /** Shown as a toast after the picker closes, for example when a session started but only partly set up. */
  onNotice?: (message: string) => void;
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
  const [agent, setAgent] = useState(ISSUE_AGENTS[0][0]);
  const [models, setModels] = useState<Model[]>([]);
  const [model, setModel] = useState('');
  const [loading, setLoading] = useState(false);
  const [starting, setStarting] = useState<'' | 'chat' | 'worktree' | 'link'>('');
  const [error, setError] = useState('');
  const [errorCode, setErrorCode] = useState('');
  const [errorRetryable, setErrorRetryable] = useState(false);
  // A failed start or link is shown beside the buttons that caused it, with a way to run it again.
  const [actionError, setActionError] = useState<{ text: string; retry: (() => void) | null } | null>(null);
  const customJql = showJql && jql.trim() !== '';

  useEffect(() => {
    if (!folder && projects[0]?.folder) setFolder(projects[0].folder);
  }, [folder, projects]);

  useEffect(() => {
    let alive = true;
    source.models()
      .then((list) => { if (alive) setModels(list); })
      .catch(() => { if (alive) setModels([]); });
    return () => { alive = false; };
  }, [source]);

  const agentModels = models.filter((m) => m.agent === agent && m.id !== '@default');
  const pickedModel = agentModels.some((m) => m.id === model) ? model : '';

  const search = useCallback(async (opts?: { q?: string; jql?: string; mine?: boolean }) => {
    if (!api) return;
    setLoading(true);
    setActionError(null);
    setError('');
    setErrorCode('');
    setErrorRetryable(false);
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
      const explained = explainServiceError(e, 'Jira', 'Could not load Jira issues. Check your Jira connection in Settings > Jira.');
      setError(explained.text);
      setErrorCode(jiraErrorCode(e));
      setErrorRetryable(explained.retryable);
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
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { onClose(); return; }
      if (e.key !== 'Tab' || !dialog.current) return;
      const focusable = Array.from(dialog.current.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])'));
      if (focusable.length === 0) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const current = document.activeElement;
      if (e.shiftKey && (current === first || current === dialog.current)) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && current === last) { e.preventDefault(); first.focus(); }
    };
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
    setActionError(null);
    try {
      const linked = await linkIssue(sessionId, issue);
      onLinked?.(linked);
      onClose();
    } catch (e) {
      const reason = explainServiceError(e, 'Jira', 'Jira did not answer.').text;
      setActionError({
        text: `Could not link ${issue.key} to this session: ${reason}${/[.!?]$/.test(reason) ? '' : '.'} Check your Jira connection, then try again.`,
        retry: () => void handleLinkExisting(issue),
      });
    } finally {
      setStarting('');
    }
  };

  const handleStart = async (issue: JiraIssue, worktree: boolean) => {
    const targetFolder = folder.trim();
    if (!targetFolder) {
      setActionError({ text: 'No project folder is chosen, so there is nowhere to start the chat. Choose a project folder above, then start again.', retry: null });
      return;
    }
    setStarting(worktree ? 'worktree' : 'chat');
    setActionError(null);
    let chatId = '';
    try {
      chatId = await source.launch(agent, targetFolder, pickedModel || undefined, {
        worktree,
        ...(worktree ? { branch: branchNameForIssue(issue.key) } : {}),
      });
    } catch (e) {
      const reason = explainServiceError(e, 'Jira', 'the session did not start.').text;
      setActionError({
        text: `Could not start a chat for ${issue.key}: ${reason}${/[.!?]$/.test(reason) ? '' : '.'} Check that the project folder is accessible${worktree ? ` and that branch ${branchNameForIssue(issue.key)} does not already exist` : ''}, then try again.`,
        retry: () => void handleStart(issue, worktree),
      });
      setStarting('');
      return;
    }
    // The session exists from here on. Open it even if a later step fails, so a retry never
    // creates a second, duplicate session.
    let problem = '';
    try {
      await linkIssue(chatId, issue);
    } catch (e) {
      problem = `The session started but ${issue.key} could not be linked: ${explainServiceError(e, 'Jira', 'Jira did not answer.').text} Use the Jira button in the session header to link it again.`;
    }
    if (!problem) {
      try {
        await source.send(chatId, initialPromptForIssue(issue));
      } catch (e) {
        problem = `The session started and ${issue.key} is linked, but the issue text could not be sent: ${explainServiceError(e, 'Jira', 'the agent did not answer.').text} Paste the issue details into the chat to continue.`;
      }
    }
    if (problem) onNotice?.(problem);
    onStartedChat?.(chatId);
    onClose();
    setStarting('');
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
          className="jira-filter-form"
          onSubmit={(e) => {
            e.preventDefault();
            void search();
          }}
        >
          <div className="jira-filter-bar">
            <input
              type="search"
              className="input grow"
              aria-label="Search Jira issues"
              placeholder="Filter by key or summary (e.g. ENG-42)"
              disabled={customJql}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <button
              type="button"
              className="btn"
              aria-pressed={mineOnly}
              disabled={customJql}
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
            <button type="submit" className="btn" disabled={loading}>
              {loading ? 'Searching...' : 'Search'}
            </button>
          </div>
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
        </form>
        {customJql && (
          <p className="set-desc jira-jql-note">Your JQL is being used, so the search box and Assigned to me are paused. Clear the JQL to use them again.</p>
        )}

        {error && (
          <div className="jira-error-box" role="alert">
            <p className="error">{error}</p>
            <div className="jira-actions">
              {errorRetryable && <button type="button" className="btn outline" disabled={loading} onClick={() => void search()}>Retry</button>}
              {onOpenSettings && jiraErrorNeedsSettings(errorCode) && (
                <button type="button" className="btn outline" onClick={() => { onClose(); onOpenSettings(); }}>
                  Open Jira settings
                </button>
              )}
            </div>
          </div>
        )}

        <p className="sr-only" role="status" aria-live="polite">
          {loading ? 'Loading Jira issues.' : issues === null ? '' : `${issues.length} ${issues.length === 1 ? 'issue' : 'issues'} found.`}
        </p>
        <div className="jira-split">
        <div className="jira-issue-list" aria-label="Jira issues" aria-busy={loading}>
          {issues === null && <p className="set-desc">Loading issues...</p>}
          {issues !== null && issues.length === 0 && !error && (
            <EmptyState
              title="No Jira issues found"
              reason={customJql ? 'Your JQL matched nothing. Edit it or clear it.' : mineOnly ? 'Nothing unresolved is assigned to you. Turn off Assigned to me to see the rest.' : 'Nothing matched this search. Try a different key or word.'}
            />
          )}
          {(issues || []).map((issue) => {
            const active = selected?.key === issue.key;
            return (
              <button
                key={issue.key}
                type="button"
                aria-pressed={active}
                className={`jira-issue-row${active ? ' active' : ''}`}
                onClick={() => { setSelected(issue); setActionError(null); }}
              >
                <div className="jira-issue-top">
                  <span className="jira-key">{issue.key}</span>
                  <StatusBadge tone={jiraStatusTone(issue.status)}>{issue.status}</StatusBadge>
                  {issue.assignee && <span className="faint jira-assignee">{issue.assignee}</span>}
                </div>
                <div className="jira-issue-summary" title={issue.summary}>{issue.summary}</div>
                {(issue.priority || issue.updated) && <div className="faint jira-issue-sub">{[issue.priority, issue.updated ? `Updated ${jiraUpdated(issue.updated)}` : ''].filter(Boolean).join(' - ')}</div>}
              </button>
            );
          })}
        </div>
        <aside className="jira-preview" aria-label="Issue preview">
          {selected ? (
            <>
              <div className="jira-preview-meta">
                <span className="jira-key">{selected.key}</span>
                <StatusBadge tone={jiraStatusTone(selected.status)}>{selected.status}</StatusBadge>
                {selected.issue_type && <span className="faint">{selected.issue_type}</span>}
              </div>
              <h2 className="jira-preview-title">{selected.summary}</h2>
              <p className="faint">{[selected.assignee ? `Assigned to ${selected.assignee}` : 'Unassigned', selected.priority ? `Priority ${selected.priority}` : '', selected.updated ? `Updated ${jiraUpdated(selected.updated)}` : ''].filter(Boolean).join(' - ')}</p>
              {selected.description.trim()
                ? <div className="jira-preview-body">{selected.description}</div>
                : <p className="set-desc">This issue has no description.</p>}
              {selected.url && <a className="set-desc" href={selected.url} target="_blank" rel="noopener noreferrer">Open in Jira</a>}
            </>
          ) : <p className="set-desc">Select an issue to preview it here.</p>}
        </aside>
        </div>

        {selected && (
          <div className="jira-picker-footer">
            {actionError && (
              <div className="jira-error-box" role="alert">
                <p className="error">{actionError.text}</p>
                {actionError.retry && <button type="button" className="btn outline" disabled={starting !== ''} onClick={actionError.retry}>Retry</button>}
              </div>
            )}
            {!sessionId && (
              <div className="jira-folder-row">
                <label className="set-desc" htmlFor="jira-folder-select">Project folder</label>
                <Select id="jira-folder-select" className="grow" aria-label="Project folder" value={folder} disabled={projects.length === 0} onValueChange={(next) => { setFolder(next); setActionError(null); }}>
                  {projects.length === 0
                    ? <SelectOption value="">No projects yet</SelectOption>
                    : projects.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
                </Select>
                <label className="set-desc" htmlFor="jira-agent-select">Agent</label>
                <Select id="jira-agent-select" aria-label="Agent" value={agent} onValueChange={(next) => { setAgent(next); setModel(''); setActionError(null); }}>
                  {ISSUE_AGENTS.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}
                </Select>
                <label className="set-desc" htmlFor="jira-model-select">Model</label>
                <Select id="jira-model-select" aria-label="Model" value={pickedModel} onValueChange={(next) => { setModel(next); setActionError(null); }}>
                  <SelectOption value="">Default (agent&apos;s own)</SelectOption>
                  {agentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
                </Select>
                <span className="faint jira-branch-hint">Creates branch {branchNameForIssue(selected.key)} when started in a worktree.</span>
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
