import { useCallback, useEffect, useMemo, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { ago, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { Segmented } from './Settings';

interface TaskRow {
  id: string;
  key: string;
  provider: 'github' | 'linear';
  title: string;
  summary?: string;
  state: string;
  url: string | null;
  labels?: string[];
  updated_at?: string;
}

interface PrRow {
  number: number;
  title: string;
  state?: string;
  url?: string;
  branch?: string;
}

type FilterMode = 'github' | 'linear';

export function MobilePrsLinear({
  source,
  chats,
  onOpenChat,
  onOpenSettings,
}: {
  source: Source;
  chats: Chat[] | null;
  onOpenChat: (id: string) => void;
  onOpenSettings: (section: 'GitHub' | 'Linear') => void;
}) {
  const [tab, setTab] = useState<FilterMode>('github');
  const [selectedChatId, setSelectedChatId] = useState('');
  const [tasks, setTasks] = useState<TaskRow[]>([]);
  const [prs, setPrs] = useState<PrRow[]>([]);
  const [unavailable, setUnavailable] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  const repoChats = useMemo(
    () => (chats || []).filter((c) => !c.archived && Boolean(c.workspace || c.project)),
    [chats],
  );
  const activeChat = repoChats.find((c) => c.id === selectedChatId) || repoChats[0] || null;

  const load = useCallback(async () => {
    if (!activeChat) {
      setTasks([]);
      setPrs([]);
      setUnavailable('');
      setError('');
      return;
    }
    setLoading(true);
    setError('');
    setUnavailable('');
    try {
      const [tasksRes, prRes] = await Promise.allSettled([
        source.command(
          {
            type: 'tasks',
            provider: tab,
            state: 'open',
            query: '',
            page: 0,
            page_size: 15,
            session_id: activeChat.id,
          },
          'tasks',
          15000,
        ),
        tab === 'github'
          ? source.command({ type: 'git_pr_status', session_id: activeChat.id }, 'git_pr_status', 10000)
          : Promise.resolve(null),
      ]);

      if (prRes.status === 'fulfilled' && prRes.value && typeof prRes.value.pr === 'object' && prRes.value.pr) {
        const pr = prRes.value.pr as { number?: number; title?: string; state?: string; url?: string; head_ref?: string };
        setPrs(pr.number ? [{ number: pr.number, title: pr.title || `Pull request #${pr.number}`, state: pr.state, url: pr.url, branch: pr.head_ref }] : []);
      } else {
        setPrs([]);
      }

      if (tasksRes.status === 'fulfilled') {
        const reply = tasksRes.value;
        if (typeof reply.unavailable === 'string' && reply.unavailable) {
          setUnavailable(reply.unavailable);
          setTasks([]);
        } else if (typeof reply.error === 'string' && reply.error) {
          setError(reply.error);
          setTasks([]);
        } else {
          setTasks(Array.isArray(reply.tasks) ? (reply.tasks as TaskRow[]) : []);
        }
      } else {
        setError(reason(tasksRes.reason, 'Could not load items'));
        setTasks([]);
      }
    } finally {
      setLoading(false);
    }
  }, [source, tab, activeChat]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <main className="panel page mobile-hub-page" aria-labelledby="prs-linear-title">
      <div className="page-inner">
        <div className="page-head">
          <h1 id="prs-linear-title">PRs &amp; Linear</h1>
          <Segmented
            label="Source"
            value={tab}
            options={[['github', 'Pull Requests'], ['linear', 'Linear']]}
            onChange={setTab}
          />
        </div>

        {repoChats.length > 0 && (
          <div className="mobile-hub-toolbar">
            <label className="grow">
              <span className="sr-only">Project context</span>
              <Select
                className="set-input"
                aria-label="Workspace chat"
                value={activeChat?.id || ''}
                onValueChange={setSelectedChatId}
              >
                {repoChats.map((c) => (
                  <SelectOption key={c.id} value={c.id}>{c.project} — {c.title}</SelectOption>
                ))}
              </Select>
            </label>
            <button type="button" className="btn outline" onClick={() => void load()} disabled={loading}>
              <Icon name="refresh" size={14} />Refresh
            </button>
          </div>
        )}

        {!activeChat && (
          <EmptyState
            title="No synced repository chats yet"
            reason="Share a workspace chat with Remote on your desktop to browse pull requests and Linear issues from here."
          />
        )}

        {activeChat && (
          <>
            <LoadingState
              loading={loading && tasks.length === 0 && prs.length === 0}
              error={error}
              what={tab === 'github' ? 'pull requests' : 'Linear issues'}
              onRetry={() => void load()}
              skeleton={<SkRows n={4} />}
            />

            {unavailable && (
              <div className="set-group" style={{ padding: 16 }}>
                <p className="set-desc" style={{ margin: '0 0 10px' }}>{unavailable}</p>
                <button type="button" className="btn outline" onClick={() => onOpenSettings(tab === 'github' ? 'GitHub' : 'Linear')}>
                  Open {tab === 'github' ? 'GitHub' : 'Linear'} settings
                </button>
              </div>
            )}

            {tab === 'github' && prs.length > 0 && (
              <section className="mobile-hub-section" aria-label="Open branch pull request">
                <h2>Current branch PR</h2>
                <div className="set-group">
                  <div className="set-card">
                    {prs.map((pr) => (
                      <div key={pr.number} className="set-row">
                        <div className="grow">
                          <div><strong>#{pr.number}</strong> {pr.title}</div>
                          <div className="set-desc">{[pr.state, pr.branch].filter(Boolean).join(' · ')}</div>
                        </div>
                        <button type="button" className="btn outline" onClick={() => onOpenChat(activeChat.id)}>Open chat</button>
                      </div>
                    ))}
                  </div>
                </div>
              </section>
            )}

            {!loading && !error && !unavailable && tasks.length === 0 && prs.length === 0 && (
              <EmptyState
                title={tab === 'github' ? 'No open GitHub items' : 'No open Linear issues'}
                reason={`Nothing open right now for ${activeChat.project}.`}
              />
            )}

            {tasks.length > 0 && (
              <section className="mobile-hub-section" aria-label={tab === 'github' ? 'GitHub issues' : 'Linear issues'}>
                <h2>{tab === 'github' ? 'GitHub Issues' : 'Linear Issues'}</h2>
                <div className="set-group">
                  <div className="set-card">
                    {tasks.map((item) => (
                      <div key={item.id} className="set-row">
                        <div className="grow">
                          <div><span className="faint" style={{ marginRight: 6 }}>{item.key}</span>{item.title}</div>
                          <div className="set-desc">
                            {[item.state, item.updated_at ? ago(item.updated_at) : ''].filter(Boolean).join(' · ')}
                          </div>
                        </div>
                        <button type="button" className="btn outline" onClick={() => onOpenChat(activeChat.id)}>Open chat</button>
                      </div>
                    ))}
                  </div>
                </div>
              </section>
            )}
          </>
        )}
      </div>
    </main>
  );
}
