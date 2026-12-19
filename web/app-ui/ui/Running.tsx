import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { Confirm } from './Confirm';
import { formatElapsedSeconds } from './live-activity';
import { agentName } from './format';

type Task = { id: string; label: string; state: string; elapsed_seconds: number | null; trust: string };
type RunningChat = { session_id: string; agent: string; title?: string | null; tasks: Task[]; tasks_notice: string | null;
  processes: { pid: number; name: string; started_at: number }[];
  ports: { pid: number; address: string }[]; process_notice: string | null };
type Container = { id: string; name: string; image: string; state: string; status: string; ports: string[];
  project?: string; age_seconds?: number; engine?: string; stoppable: boolean };
type Pod = { name: string; namespace: string; ready_containers: number; total_containers: number;
  restarts: number; status_text: string; age_seconds?: number };
type Docker = { available: boolean; containers: Container[]; notice?: string };
type Kubernetes = { available: boolean; context?: string; pods: Pod[]; notice?: string };
type Machine = { id: string; name: string; checking?: boolean; checked_at?: string; docker?: Docker; kubernetes?: Kubernetes };
type Snapshot = { chats: RunningChat[]; observedAt: string; docker?: Docker; kubernetes?: Kubernetes; machines: Machine[] };

const UNAVAILABLE = 'Running status unavailable. Refresh to retry.';

function groups<T>(items: T[], key: (item: T) => string): [string, T[]][] {
  const out = new Map<string, T[]>();
  for (const item of items) out.set(key(item), [...(out.get(key(item)) ?? []), item]);
  return [...out];
}

/** Whole minutes, hours or days, so it reads right next to Docker's own "Up 3 hours". */
function since(seconds: number) {
  const [n, unit] = seconds < 3600 ? [Math.floor(seconds / 60), 'minute'] : seconds < 86400 ? [Math.floor(seconds / 3600), 'hour'] : [Math.floor(seconds / 86400), 'day'];
  return n < 1 ? 'less than a minute ago' : `${n} ${unit}${n === 1 ? '' : 's'} ago`;
}

/** The time, with the date too once it is not today: a machine's last read may be from yesterday. */
function checkedAt(iso: string) {
  const at = new Date(iso);
  return at.toDateString() === new Date().toDateString()
    ? at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
    : at.toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
}

type Heading = 'h3' | 'h4';

/** One place's containers, grouped by Compose project. Which ones may stop is decided in Rust. */
function DockerList({ docker, onStop, H }: { docker?: Docker; onStop: (c: Container) => void; H: Heading }) {
  if (!docker) return <p className="faint small">Not checked.</p>;
  if (!docker.available) return <p className="faint small">{docker.notice || 'Docker status unknown.'}</p>;
  if (docker.containers.length === 0) return <p className="faint small">No running containers.</p>;
  return <>
    {groups(docker.containers, c => c.project ?? '').map(([project, list]) => <div key={project} className="running-group">
      <H>{project ? `Compose project ${project}` : 'Not in a Compose project'}</H>
      <ul>{list.map(c => <li key={`${c.engine ?? ''}:${c.id}`}>
        <div className="running-what"><span className="running-name">{c.name}</span><span className="faint small ellipsis">{c.image}</span></div>
        <div className="running-meta faint small">
          <span>{c.status}</span>{c.age_seconds != null && <span>Created {since(c.age_seconds)}</span>}
          {c.engine?.startsWith('wsl:') && <span>WSL: {c.engine.slice(4)}</span>}
          {c.ports.map(p => <code key={p}>{p}</code>)}
        </div>
        {c.stoppable && <button type="button" className="btn sm outline" aria-label={`Stop ${c.name}`} onClick={() => onStop(c)}>Stop</button>}
      </li>)}</ul>
    </div>)}
    <p className="faint small">Stop is offered only for containers one of your projects started (Compose, Dev Containers or Supabase CLI in a project folder).</p>
  </>;
}

/** One place's pods in kubectl's current context, grouped by namespace. Read only. */
function PodList({ kube, H }: { kube?: Kubernetes; H: Heading }) {
  if (!kube) return <p className="faint small">Not checked.</p>;
  if (!kube.available) return <p className="faint small">{kube.notice || 'Kubernetes status unknown.'}</p>;
  return <>
    <p className="faint small">{kube.context ? `Context ${kube.context}.` : "kubectl's current context."} Read only: Noyce does not stop or delete pods.</p>
    {kube.pods.length === 0 ? <p className="faint small">No pods.</p> : groups(kube.pods, p => p.namespace).map(([namespace, list]) => <div key={namespace} className="running-group">
      <H>Namespace {namespace}</H>
      <ul>{list.map(p => <li key={p.name}>
        <div className="running-what"><span className="running-name">{p.name}</span></div>
        <div className="running-meta faint small">
          <span>{p.status_text}</span><span>{p.ready_containers}/{p.total_containers} ready</span>
          {p.restarts > 0 && <span>{p.restarts} restarts</span>}{p.age_seconds != null && <span>Started {since(p.age_seconds)}</span>}
        </div>
      </li>)}</ul>
    </div>)}
  </>;
}

/** What runs on this computer and the SSH machines chats run on. Attribution, job lifecycle and which containers may stop are decided in Rust. */
export function Running({ source, onOpenChat }: { source: Source; onOpenChat?: (id: string) => void }) {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [error, setError] = useState('');
  const [refresh, setRefresh] = useState(0);
  const [stopping, setStopping] = useState<Container | null>(null);
  const [notice, setNotice] = useState('');
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    // Each read runs docker and kubectl, so a hidden page does not read.
    const onVisible = () => { if (!document.hidden) setRefresh(n => n + 1); };
    document.addEventListener('visibilitychange', onVisible);
    const load = async () => {
      if (document.hidden) return;
      try {
        const reply = await source.command({ type: 'running', include_containers: true }, 'running', 15000);
        if (stopped) return;
        if (!Array.isArray(reply.chats)) throw new Error(typeof reply.message === 'string' ? reply.message : UNAVAILABLE);
        setSnap({ chats: reply.chats as RunningChat[], observedAt: typeof reply.observed_at === 'string' ? reply.observed_at : '',
          docker: reply.docker as Docker | undefined, kubernetes: reply.kubernetes as Kubernetes | undefined,
          machines: Array.isArray(reply.machines) ? reply.machines as Machine[] : [] });
        setError('');
      } catch (cause) {
        if (stopped) return;
        // The last snapshot stays, under the error, until a read works again.
        setError(cause instanceof Error ? cause.message : UNAVAILABLE);
      }
      if (!stopped) timer = setTimeout(load, 10000);
    };
    void load();
    return () => { stopped = true; clearTimeout(timer); document.removeEventListener('visibilitychange', onVisible); };
  }, [source, refresh]);

  const stop = async (container: Container) => {
    try {
      const reply = await source.command({ type: 'running_container_stop', id: container.id, engine: container.engine ?? '' }, 'running_container_stop', 30000);
      if (reply.type === 'error') throw new Error(typeof reply.message === 'string' ? reply.message : 'Docker did not stop the container.');
      setNotice(`Stopped ${container.name}.`);
    } catch (cause) {
      setNotice(cause instanceof Error ? cause.message : 'Docker did not stop the container.');
    }
    setStopping(null);
    setRefresh(n => n + 1);
  };

  const askStop = (c: Container) => { setNotice(''); setStopping(c); };
  return (
    <main className="panel page" aria-labelledby="running-title">
      <div className="page-inner running-page">
        <div className="page-head">
          <div><h1 id="running-title">Running</h1>
            <p className="set-desc">What is running on this computer: agent jobs, processes and ports, Docker containers and Kubernetes pods, then the containers and pods on each SSH machine your chats run on. Refreshes every 10 seconds while this page is open.</p></div>
          <button type="button" className="btn outline" onClick={() => setRefresh(n => n + 1)}>Refresh</button>
        </div>
        {notice && <p role="status" className="small">{notice}</p>}
        {error && <p role="status">{error}{snap && ' Showing the last snapshot.'}</p>}
        {snap === null ? !error && <p role="status">Checking what is running...</p> : <>
          {snap.observedAt && <p className="faint small">Snapshot at <time dateTime={snap.observedAt}>{new Date(snap.observedAt).toLocaleTimeString()}</time>. Which chat a process belongs to is worked out from its parent processes.</p>}
          <section className="running-section" aria-labelledby="running-chats">
            <h2 id="running-chats">Chats</h2>
            {snap.chats.length === 0 ? <p className="faint small">{source.kind === 'account' ? 'No running chats shared with Remote. A chat you have not shared with Remote is not listed here.' : 'No chats are running.'}</p> : snap.chats.map(chat => <div className="running-chat" key={chat.session_id}>
              <div className="running-row"><div className="running-what"><span className="running-name ellipsis" title={chat.title || undefined}>{chat.title || agentName(chat.agent)}</span>{chat.title && <span className="faint small">{agentName(chat.agent)}</span>}</div><button type="button" className="btn sm outline" aria-label={`Open chat: ${chat.title || agentName(chat.agent)}`} onClick={() => onOpenChat?.(chat.session_id)}>Open chat</button></div>
              {chat.tasks_notice && <p className="faint small">{chat.tasks_notice}</p>}
              {chat.tasks.length > 0 && <ul aria-label="Background tasks">{chat.tasks.map(task => <li key={task.id}><span>{task.label}</span><span className="faint">{task.state}{task.elapsed_seconds !== null ? `, ${task.trust === 'exact' ? '' : 'about '}${formatElapsedSeconds(task.elapsed_seconds)}` : ', duration unknown'}</span></li>)}</ul>}
              {chat.process_notice && <p className="faint small">{chat.process_notice}</p>}
              {chat.processes.length > 0 && <ul aria-label="Processes">{chat.processes.map(process => <li key={process.pid}><span>{process.name}</span><span className="faint">PID {process.pid}</span></li>)}</ul>}
              {chat.ports.length > 0 && <ul aria-label="Listening TCP ports">{chat.ports.map(port => <li key={`${port.pid}:${port.address}`}><code>{port.address}</code><span className="faint">PID {port.pid}</span></li>)}</ul>}
            </div>)}
          </section>
          <section className="running-section" aria-labelledby="running-docker">
            <h2 id="running-docker">Docker containers</h2>
            <DockerList docker={snap.docker} onStop={askStop} H="h3" />
          </section>
          <section className="running-section" aria-labelledby="running-pods">
            <h2 id="running-pods">Kubernetes pods</h2>
            <PodList kube={snap.kubernetes} H="h3" />
          </section>
          {snap.machines.map(machine => <section key={machine.id} className="running-section" aria-labelledby={`running-machine-${machine.id}`}>
            <h2 id={`running-machine-${machine.id}`}>On {machine.name}</h2>
            {machine.checking ? <p role="status" className="faint small">Still checking {machine.name}. Its containers and pods show here once it answers.</p> : <>
            {machine.checked_at && <p className="faint small">Checked at <time dateTime={machine.checked_at}>{checkedAt(machine.checked_at)}</time>.</p>}
            <h3 className="running-sub">Containers</h3>
            <DockerList docker={machine.docker} onStop={askStop} H="h4" />
            <h3 className="running-sub">Kubernetes pods</h3>
            <PodList kube={machine.kubernetes} H="h4" />
            </>}
          </section>)}
        </>}
      </div>
      {stopping && <Confirm title={`Stop ${stopping.name}?`}
        body="Docker asks it to shut down and stops it after 10 seconds if it has not. The container and its data stay, so your project can start it again."
        action="Stop container" busyAction="Stopping..." onConfirm={() => stop(stopping)} onCancel={() => setStopping(null)} />}
    </main>
  );
}
