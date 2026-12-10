import { EmptyState } from '../ui/Primitives';
import { tasksEmptyReason } from './tasks-empty';
import { Select, SelectOption } from '../ui/Select';
import { useCallback, useEffect, useId, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { LoadError, LoadingState, SkRows } from '../ui/Skeleton';
import { reason } from '../ui/format';
import { SectionHelp } from '../ui/SectionHelp';
import { useBusy } from '../ui/busy';

interface TaskItem {
  id: string;
  key: string;
  provider: 'github' | 'linear';
  title: string;
  summary: string;
  state: string;
  url: string | null;
  labels: string[];
  assignee: string | null;
  updated_at: string;
}

interface TaskPreview {
  provider: string;
  key: string;
  branch: string;
  context: string;
}

function isSafeExternalUrl(url: string | null, provider: 'github' | 'linear'): boolean {
  if (!url) return false;
  return provider === 'github' ? url.startsWith('https://github.com/') : url.startsWith('https://linear.app/');
}

export function TasksSection({ source, chat, onToast }: {
  source: Source;
  chat: Chat;
  onToast: (message: string) => void;
}) {
  const uid = useId();
  const [open, setOpen] = useState(false);
  const [provider, setProvider] = useState<'github' | 'linear'>('github');
  const [stateFilter, setStateFilter] = useState<'open' | 'closed' | 'all'>('open');
  const [query, setQuery] = useState('');
  const [page, setPage] = useState(0);
  const [tasks, setTasks] = useState<TaskItem[] | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [staleWarning, setStaleWarning] = useState('');
  const [unavailable, setUnavailable] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [selected, setSelected] = useState<TaskItem | null>(null);
  const [preview, setPreview] = useState<TaskPreview | null>(null);
  const [startingWorktree, setStartingWorktree] = useState(false);
  // Each action runs once at a time: a second press before the first answers does nothing.
  const busy = useBusy();

  const loadTasks = useCallback(() => {
    setLoading(true);
    setError('');
    setUnavailable('');
    setStaleWarning('');
    source.command({
      type: 'tasks',
      provider,
      state: stateFilter,
      query,
      page,
      page_size: 10,
      session_id: chat.id,
    }, 'tasks', 15000)
      .then((reply) => {
        if (typeof reply.error === 'string' && reply.error) {
          setError(reply.error);
          setTasks([]);
          setHasMore(false);
          return;
        }
        if (typeof reply.unavailable === 'string' && reply.unavailable) {
          setUnavailable(reply.unavailable);
          setTasks([]);
          setHasMore(false);
          return;
        }
        setTasks(Array.isArray(reply.tasks) ? (reply.tasks as TaskItem[]) : []);
        setHasMore(reply.has_more === true);
        if (reply.stale === true) {
          setStaleWarning(typeof reply.warning === 'string' ? `Cached: ${reply.warning}` : 'Showing cached tasks (offline)');
        }
      })
      .catch((cause) => {
        setError(cause instanceof Error ? cause.message : 'Could not load tasks');
        setTasks((prev) => prev ?? []);
      })
      .finally(() => setLoading(false));
  }, [source, provider, stateFilter, query, page, chat.id]);

  useEffect(() => {
    if (open) loadTasks();
  }, [open, loadTasks]);

  const selectTask = (task: TaskItem) => {
    setSelected(task);
    setPreview(null);
    source.command({
      type: 'task_preview',
      provider: task.provider,
      key: task.key,
      title: task.title,
      summary: task.summary,
    }, 'task_preview', 5000)
      .then((reply) => {
        setPreview({
          provider: String(reply.provider || task.provider),
          key: String(reply.key || task.key),
          branch: String(reply.branch || ''),
          context: String(reply.context || ''),
        });
      })
      .catch((e: Error) => setError(`Could not load this task: ${reason(e, 'no answer')}.`));
  };

  const startWorktree = async () => {
    if (!selected || !chat.workspace || startingWorktree) return;
    setStartingWorktree(true);
    setError('');
    try {
      const reply = await source.command({
        type: 'task_start_worktree',
        provider: selected.provider,
        key: selected.key,
        title: selected.title,
        repo_path: chat.workspace,
      }, 'task_start_worktree_ack', 15000);
      onToast(`Created worktree ${String(reply.branch || '')}`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not create worktree');
    } finally {
      setStartingWorktree(false);
    }
  };

  const sendContext = () => busy.run('send', async () => {
    if (!preview?.context) return;
    setError('');
    try {
      await source.send(chat.id, preview.context);
      onToast(`Sent ${preview.key} context to chat`);
    } catch (cause) {
      setError(`Could not send the task details${cause instanceof Error && cause.message ? `: ${cause.message.replace(/\.$/, '')}` : ''}. Nothing was sent; try again.`);
    }
  });

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="check" /><span className="grow">Tasks</span>
        <span className="meta">{provider === 'github' ? 'GitHub' : 'Linear'}</span>
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {open && (
        <div className="ov-sec-body">
          <SectionHelp doc="tasks" topic="Tasks">
            Start work from a GitHub issue or Linear ticket. Pick one to create a branch and worktree for it, or send its details to the agent in this chat.
          </SectionHelp>
          <div className="dev-tabs-row">
            <div className="ov-seg" role="group" aria-label="Task source">
              <button type="button" className="dev-tab" aria-pressed={provider === 'github'}
                onClick={() => { setProvider('github'); setPage(0); setSelected(null); }}>GitHub</button>
              <button type="button" className="dev-tab" aria-pressed={provider === 'linear'}
                onClick={() => { setProvider('linear'); setPage(0); setSelected(null); }}>Linear</button>
            </div>
            <button type="button" className="icon-btn dev-refresh" aria-label="Refresh tasks" title="Refresh tasks" disabled={loading} onClick={loadTasks}>
              <Icon name="refresh" size={14} />
            </button>
          </div>
          <div className="ov-field-pair ov-field-pair-wide">
            <div className="ov-field">
              <label className="ov-field-label" htmlFor={`${uid}-q`}>Find a task</label>
              <input id={`${uid}-q`} type="search" placeholder="Search" aria-label="Find a task"
                value={query} onChange={(e) => { setQuery(e.target.value); setPage(0); }} />
            </div>
            <div className="ov-field">
              <label className="ov-field-label" htmlFor={`${uid}-state`}>Show</label>
              <Select id={`${uid}-state`} aria-label="Show" value={stateFilter}
                onValueChange={(nextValue) => { setStateFilter(nextValue as 'open' | 'closed' | 'all'); setPage(0); }}>
                <SelectOption value="open">Open</SelectOption>
                <SelectOption value="closed">Closed</SelectOption>
                <SelectOption value="all">All</SelectOption>
              </Select>
            </div>
          </div>
          {staleWarning && <p className="faint small" role="status">{staleWarning}</p>}
          {unavailable && <p className="ov-empty">{unavailable}</p>}
          <LoadingState
            loading={loading && tasks === null}
            error={tasks === null ? error : undefined}
            what="tasks"
            onRetry={loadTasks}
            compact
            skeleton={<SkRows n={3} />}
          />
          {error && tasks !== null && (
            <LoadError what="tasks" reason={error} onRetry={loadTasks} compact />
          )}
          {!loading && !unavailable && !error && tasks && tasks.length === 0 && (
            <EmptyState {...tasksEmptyReason(provider, query, stateFilter)} />
          )}
          {tasks && tasks.map((t) => (
            <button key={`${t.provider}:${t.id}`} type="button" className="ov-file"
              aria-current={selected?.id === t.id ? 'true' : undefined}
              onClick={() => selectTask(t)}>
              <span className="meta">{t.key}</span>
              <span className="grow ellipsis">{t.title}</span>
              <span className="meta">{t.state}</span>
            </button>
          ))}
          {(page > 0 || hasMore) && (
            <div className="row" style={{ gap: 'var(--s2)', justifyContent: 'space-between', alignItems: 'center' }}>
              <button type="button" className="btn sm outline" disabled={page === 0 || loading} onClick={() => setPage((p) => Math.max(0, p - 1))}>Previous</button>
              <span className="faint small">Page {page + 1}</span>
              <button type="button" className="btn sm outline" disabled={!hasMore || loading} onClick={() => setPage((p) => p + 1)}>Next</button>
            </div>
          )}
          {selected && (
            <div className="dev-card">
              <div className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                <strong className="ellipsis grow">{selected.key} {selected.title}</strong>
                {isSafeExternalUrl(selected.url, selected.provider) && (
                  <a href={selected.url!} target="_blank" rel="noopener noreferrer" className="meta">Open</a>
                )}
              </div>
              {selected.summary && <p className="faint small" style={{ margin: 0 }}>{selected.summary}</p>}
              {preview && <p className="faint small" style={{ margin: 0 }}>Branch: <code>{preview.branch}</code></p>}
              <div className="ov-actions">
                <button type="button" className="btn sm primary" disabled={!chat.workspace || startingWorktree} onClick={() => { void busy.run('worktree', startWorktree); }}>
                  {startingWorktree ? 'Creating...' : 'Create worktree'}
                </button>
                <button type="button" className="btn sm outline" disabled={!preview || chat.managed === false || busy.busy('send')} onClick={() => { void sendContext(); }}>
                  {busy.busy('send') ? 'Sending...' : 'Send details to agent'}
                </button>
              </div>
              {!chat.workspace && <p className="ov-field-hint">Open this chat in a project folder to create a worktree.</p>}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
