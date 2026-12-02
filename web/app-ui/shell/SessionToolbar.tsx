import { useEffect, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { Change, Chat, GitBranch, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { JiraPicker } from './JiraPicker';
import type { JiraSessionLink } from '../ui/jira';

export function SessionToolbar({
  source,
  chat,
  changes,
  gitBranch,
  worktreeBranch,
  stashCount = 0,
  gitPaneOpen = false,
  onOpenGit,
  previewPorts,
  onRefresh,
  onToast,
}: {
  source: Source;
  chat: Chat;
  changes: Change[];
  gitBranch: GitBranch | null;
  worktreeBranch: string | null;
  stashCount?: number;
  gitPaneOpen?: boolean;
  onOpenGit: () => void;
  previewPorts?: ReactNode;
  onRefresh: () => void;
  onToast: (m: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [jiraLink, setJiraLink] = useState<JiraSessionLink | null>(null);
  const [jiraPickerOpen, setJiraPickerOpen] = useState(false);

  useEffect(() => {
    setJiraPickerOpen(false);
    const api = source.desktop;
    setJiraLink(null);
    if (!api) return;
    let live = true;
    api.get<{ issue: JiraSessionLink | null }>(`sessions/${encodeURIComponent(chat.id)}/jira`)
      .then((res) => { if (live) setJiraLink(res.issue ?? null); })
      .catch(() => { /* keep what is shown: a brief daemon hiccup must not hide a real link */ });
    return () => { live = false; };
  }, [source.desktop, chat.id]);

  const branch = worktreeBranch || gitBranch?.name || '';
  const isDirty = changes.length > 0;
  const repoLabel = chat.project || (chat.workspace ? chat.workspace.split(/[\\/]/).filter(Boolean).pop() : 'Workspace');

  const sync = async () => {
    setBusy(true);
    try {
      const reply = await source.command({ type: 'git_sync', session_id: chat.id }, 'git_action_ack', 60000);
      onToast(typeof reply.message === 'string' ? reply.message : 'Synced.');
      onRefresh();
    } catch (cause) {
      onToast(cause instanceof Error ? cause.message : 'Sync failed. Check your network and remote access, then try again.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="session-toolbar" role="region" aria-label="Session Git toolbar">
      <div className="st-left">
        <span className="st-repo ellipsis" title={chat.workspace || repoLabel}>
          <Icon name="folder" size={14} />
          <span className="ellipsis">{repoLabel}</span>
        </span>
      </div>

      <div className="st-right">
        {previewPorts}
        <button
          type="button"
          className="btn sm st-git-btn"
          aria-pressed={gitPaneOpen}
          aria-label={`Git: ${branch || 'no branch'}${isDirty ? ', uncommitted changes' : ''}${stashCount > 0 ? `, ${stashCount} stash${stashCount === 1 ? '' : 'es'}` : ''}`}
          title={`Open Git pane (${branch || 'No branch'}) · Ctrl+Shift+G`}
          onClick={onOpenGit}
        >
          <Icon name="branch" size={13} />
          <span className="ellipsis mono">{branch || 'Git'}</span>
          {isDirty && <span className="st-dirty-dot" aria-hidden="true" title="Uncommitted changes" />}
          {stashCount > 0 && <span className="badge st-stash-badge" aria-label={`${stashCount} stashes`}>{stashCount}</span>}
        </button>

        {source.desktop && (jiraLink ? (
          <span className="jira-session-badge" data-testid="session-jira-badge">
            <a href={jiraLink.url} target="_blank" rel="noreferrer" className="jira-session-link" title={jiraLink.summary}>
              {jiraLink.key}
            </a>
            <span className="pill">{jiraLink.status}</span>
            <button
              type="button"
              className="icon-btn jira-unlink-btn"
              aria-label={`Unlink Jira issue ${jiraLink.key}`}
              title="Unlink Jira issue"
              onClick={() => {
                source.desktop?.del(`sessions/${encodeURIComponent(chat.id)}/jira`)
                  .then(() => { setJiraLink(null); onToast(`Unlinked ${jiraLink.key}.`); })
                  .catch(() => onToast('Could not unlink the Jira issue. Check that Gnomcode is still running, then try again.'));
              }}
            >
              <Icon name="close" size={12} />
            </button>
          </span>
        ) : (
          <button type="button" className="btn sm" aria-label="Link Jira issue" onClick={() => setJiraPickerOpen(true)}>
            Jira
          </button>
        ))}

        {jiraPickerOpen && source.desktop && createPortal(
          <JiraPicker
            source={source}
            projects={[]}
            sessionId={chat.id}
            onClose={() => setJiraPickerOpen(false)}
            onLinked={(link) => { setJiraLink(link); onToast(`Linked ${link.key}.`); }}
          />,
          document.body,
        )}

        {gitBranch?.upstream && (
          <button
            type="button"
            className="btn sm st-sync"
            disabled={busy}
            aria-label={`Sync with ${gitBranch.upstream}: ${gitBranch.behind} to pull, ${gitBranch.ahead} to push`}
            title={`Sync with ${gitBranch.upstream}: fetch, then pull ${gitBranch.behind} and push ${gitBranch.ahead} commit(s)${isDirty && gitBranch.behind > 0 ? '. You have uncommitted changes; commit or stash first if they overlap.' : ''}`}
            onClick={() => void sync()}
          >
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className={busy ? 'spin' : undefined}>
              <path d="M13.5 6.5A5.5 5.5 0 0 0 3.2 4.6M2.5 9.5a5.5 5.5 0 0 0 10.3 1.9" />
              <path d="M3 2v3h3M13 14v-3h-3" />
            </svg>
            <span className="tabular">{gitBranch.behind}&darr; {gitBranch.ahead}&uarr;</span>
          </button>
        )}
      </div>
    </div>
  );
}
