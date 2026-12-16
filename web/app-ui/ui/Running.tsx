import { useEffect, useState } from 'react';
import type { Source } from '../data/source';

type Task = { id: string; label: string; state: string; elapsed_seconds: number | null; trust: string };
type RunningChat = { session_id: string; agent: string; tasks: Task[]; tasks_notice: string | null;
  processes: { pid: number; name: string; started_at: number }[];
  ports: { pid: number; address: string }[]; process_notice: string | null };

/** A read-only snapshot. All attribution and job lifecycle decisions belong to Rust. */
export function Running({ source, sessionId, onOpenChat }: { source: Source; sessionId?: string; onOpenChat?: (id: string) => void }) {
  const [chats, setChats] = useState<RunningChat[] | null>(null);
  const [error, setError] = useState('');
  const [observedAt, setObservedAt] = useState('');
  const [refresh, setRefresh] = useState(0);
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    setChats(null);
    setError('');
    setObservedAt('');
    const load = async () => {
      try {
        const reply = await source.command({ type: 'running', ...(sessionId ? { session_id: sessionId } : {}) }, 'running', 15000);
        if (stopped) return;
        if (!Array.isArray(reply.chats)) throw new Error(typeof reply.message === 'string' ? reply.message : 'Running status unavailable. Refresh to retry.');
        setChats(reply.chats as RunningChat[]);
        setObservedAt(typeof reply.observed_at === 'string' ? reply.observed_at : '');
        setError('');
      } catch (cause) {
        if (stopped) return;
        setChats(null);
        setObservedAt('');
        setError(cause instanceof Error ? cause.message : 'Running status unavailable. Refresh to retry.');
      }
      if (!stopped) timer = setTimeout(load, 10000);
    };
    void load();
    return () => { stopped = true; clearTimeout(timer); };
  }, [source, sessionId, refresh]);
  const body = <>
    <div className="running-toolbar"><span className="faint small">Snapshot{observedAt && <> at <time dateTime={observedAt}>{new Date(observedAt).toLocaleTimeString()}</time></>}; which chat a process belongs to is worked out from its parent processes.</span>
      <button type="button" className="btn sm" onClick={() => setRefresh(n => n + 1)}>Refresh</button></div>
    {error ? <p role="status">{error}</p> : chats === null ? <p role="status">Checking running work...</p> : chats.length === 0 ?
      <p className="faint">No running work observed. Background jobs without lifecycle evidence remain unknown.</p> : chats.map(chat => <div className="running-chat" key={chat.session_id}>
        {!sessionId && <div className="running-toolbar"><span>{chat.agent}</span><button type="button" className="btn sm" onClick={() => onOpenChat?.(chat.session_id)}>Open chat</button></div>}
        <h3>Background tasks</h3>
        {chat.tasks_notice && <p className="faint small">{chat.tasks_notice}</p>}
        {chat.tasks.length > 0 && <ul>{chat.tasks.map(task => <li key={task.id}><span>{task.label}</span><span>{task.state}{task.elapsed_seconds !== null ? ` | ${task.elapsed_seconds} s (${task.trust})` : ' | duration unknown'}</span></li>)}</ul>}
        <h3>Processes and ports</h3>
        <p className="faint small">A running process does not by itself mean the agent is making progress.</p>
        {chat.process_notice && <p className="faint small">{chat.process_notice}</p>}
        {chat.processes.length === 0 ? <p className="faint small">No attributed processes in this snapshot.</p> : <ul>{chat.processes.map(process => <li key={process.pid}><span>{process.name}</span><span>PID {process.pid}</span></li>)}</ul>}
        {chat.ports.length > 0 && <ul aria-label="Listening TCP ports">{chat.ports.map(port => <li key={`${port.pid}:${port.address}`}><code>{port.address}</code><span>PID {port.pid}</span></li>)}</ul>}
      </div>)}
  </>;
  return sessionId ? <details className="running-monitor" role="group" aria-label="Running in this chat"><summary>Running in this chat</summary>{body}</details> :
    <details className="running-monitor" role="region" aria-label="Running"><summary>Running</summary>{body}</details>;
}

