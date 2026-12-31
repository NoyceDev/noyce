import { useEffect, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { Change, Chat, GitBranch, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { keyLabel, keysOf, useOverrides } from '../ui/shortcuts';
import { ProjectTrustBadge } from '../ui/ProjectTrust';
import { JiraPicker } from './JiraPicker';
import { ExportChatMenu } from '../ui/ExportChat';
import { ShareChat } from '../ui/ShareChat';
import { jiraLink, type JiraSessionLink } from '../ui/jira';

export function SessionToolbar({
  source,
  chat,
  changes,
  gitBranch,
  worktreeBranch,
  stashCount = 0,
  gitPaneOpen = false,
  onOpenGit,
  onOpenSettings,
  previewPorts,
  onRefresh,
  onToast,
  leading,
  trailing,
  renderTrailing,
  remoteHost,
}: {
  source: Source;
  chat: Chat;
  changes: Change[];
  gitBranch: GitBranch | null;
  worktreeBranch: string | null;
  stashCount?: number;
  gitPaneOpen?: boolean;
  onOpenGit: () => void;
  onOpenSettings?: () => void;
  previewPorts?: ReactNode;
  onRefresh: () => void;
  onToast: (m: string) => void;
  /** Shown first in the row, before the folder (the pane's drag handle). */
  leading?: ReactNode;
  /** Shown last in the row (the Add pane button). */
  trailing?: ReactNode;
  /** Optional builder receiving secondary toolbar triggers (such as Jira linking). */
  renderTrailing?: (helpers: { openJiraPicker: () => void }) => ReactNode;
  /** The agent runs on this SSH host: the Git pane and Sync work on local folders, so they are hidden. */
  remoteHost?: string;
}) {
  const gitKeys = keysOf('git', useOverrides());
  const [busy, setBusy] = useState(false);
  const [jiraLinked, setJiraLink] = useState<JiraSessionLink | null>(null);
  const [jiraPickerOpen, setJiraPickerOpen] = useState(false);

  useEffect(() => {
    setJiraPickerOpen(false);
    setJiraLink(null);
    let live = true;
    jiraLink(source, chat.id)
      .then((link) => { if (live) setJiraLink(link); })
      .catch(() => { /* keep what is shown: a brief daemon hiccup must not hide a real link */ });
    return () => { live = false; };
  }, [source, chat.id]);

  const branch = worktreeBranch || gitBranch?.name || '';
  const isDirty = changes.length > 0;
  const repoLabel = chat.project || (chat.workspace ? chat.workspace.split(/[\\/]/).filter(Boolean).pop() : 'Workspace');
  const hasSyncDelta = Boolean(gitBranch && (gitBranch.behind > 0 || gitBranch.ahead > 0));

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
        {leading}
        <span className="st-repo ellipsis" title={chat.workspace || repoLabel}>
          <Icon name="folder" size={14} />
          <span className="ellipsis">{repoLabel}</span>
        </span>
        <ProjectTrustBadge source={source} chat={chat} />
      </div>

      <div className="st-right">
        {previewPorts}
        <button
          type="button"
          className="btn sm st-git-btn"
          aria-pressed={gitPaneOpen}
          aria-label={`Git: ${branch || 'no branch'}${remoteHost ? ` on ${remoteHost}` : ''}${isDirty ? ', uncommitted changes' : ''}${stashCount > 0 ? `, ${stashCount} stash${stashCount === 1 ? '' : 'es'}` : ''}`}
          title={`Open Git pane (${branch || 'No branch'}${remoteHost ? ` on ${remoteHost}` : ''})${gitKeys ? ` · ${keyLabel(gitKeys)}` : ''}`}
          onClick={onOpenGit}
        >
          <Icon name="branch" size={13} />
          <span className="ellipsis mono st-label">{remoteHost ? (branch ? `${branch} on ${remoteHost}` : `On ${remoteHost}`) : branch || 'Git'}</span>
          {isDirty && <span className="st-dirty-dot" aria-hidden="true" title="Uncommitted changes" />}
          {stashCount > 0 && <span className="badge st-stash-badge" aria-label={`${stashCount} stashes`}>{stashCount}</span>}
        </button>

        {jiraLinked && (
          <span className="jira-session-badge" data-testid="session-jira-badge">
            <a href={jiraLinked.url} target="_blank" rel="noreferrer" className="jira-session-link" title={jiraLinked.summary}>
              {jiraLinked.key}
            </a>
            <span className="jira-status-badge">{jiraLinked.status}</span>
            <button
              type="button"
              className="icon-btn jira-unlink-btn"
              aria-label={`Unlink Jira issue ${jiraLinked.key}`}
              title="Unlink Jira issue"
              onClick={() => {
                jiraLink(source, chat.id, null)
                  .then(() => { setJiraLink(null); onToast(`Unlinked ${jiraLinked.key}.`); })
                  .catch(() => onToast('Could not unlink the Jira issue. Check that Noyce is still running, then try again.'));
              }}
            >
              <Icon name="close" size={12} />
            </button>
          </span>
        )}

        {jiraPickerOpen && createPortal(
          <JiraPicker
            source={source}
            projects={[]}
            sessionId={chat.id}
            onClose={() => setJiraPickerOpen(false)}
            onOpenSettings={onOpenSettings}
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
            {hasSyncDelta && (
              <span className="tabular st-label">
                {gitBranch.behind > 0 && <>{gitBranch.behind}&darr;</>}
                {gitBranch.behind > 0 && gitBranch.ahead > 0 && ' '}
                {gitBranch.ahead > 0 && <>{gitBranch.ahead}&uarr;</>}
              </span>
            )}
          </button>
        )}

        <ShareChat source={source} chat={chat} />
        <ExportChatMenu source={source} chat={chat} onToast={onToast} />
        {renderTrailing ? renderTrailing({ openJiraPicker: () => setJiraPickerOpen(true) }) : trailing}
      </div>
    </div>
  );
}
