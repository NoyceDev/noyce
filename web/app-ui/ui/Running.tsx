import { useEffect, useId, useState, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Confirm } from './Confirm';
import { Icon } from './Icon';
import { EmptyState } from './Primitives';
import { LoadError } from './Skeleton';
import { Elapsed } from './Elapsed';
import { agentName } from './format';
import { useTransientNotice } from './live';
import { Toast } from './Toast';

type Task = { id: string; label: string; state: string; elapsed_seconds: number | null; trust: string };
type RunningChat = { session_id: string; agent: string; title?: string | null; busy?: boolean; place?: string; place_name?: string;
  tasks: Task[]; tasks_notice: string | null;
  processes: { pid: number; name: string; started_at: number }[];
  ports: { pid: number; address: string }[]; process_notice: string | null };
type Container = { id: string; name: string; image: string; state: string; status: string; ports: string[];
  project?: string; age_seconds?: number; engine?: string; stoppable: boolean };
type Pod = { name: string; namespace: string; ready_containers: number; total_containers: number;
  restarts: number; status_text: string; age_seconds?: number };
type Docker = { available: boolean; containers: Container[]; notice?: string };
type Kubernetes = { available: boolean; context?: string; pods: Pod[]; notice?: string };
type Machine = { id: string; name: string; checking?: boolean; checked_at?: string; docker?: Docker; kubernetes?: Kubernetes };
type Places = { docker?: Docker; kubernetes?: Kubernetes; machines: Machine[] };
/** One place things run: this computer, a WSL distribution or an SSH machine. */
type Place = { key: string; name: string; chats: RunningChat[]; containers: Container[]; kube?: Kubernetes; note?: string; checking?: boolean; checkedAt?: string };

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

/** The port a listener or a published container port is reached at, such as "3000". */
function hostPort(address: string) {
  return /:(\d+)->/.exec(address)?.[1] ?? (address.includes('->') ? null : /:(\d+)$/.exec(address)?.[1] ?? null);
}

function plural(n: number, one: string, many = `${one}s`) { return `${n} ${n === 1 ? one : many}`; }

function taskTime(task: Task) {
  if (task.elapsed_seconds === null) return `${task.state}, duration unknown`;
  return <>{task.state}, {task.trust === 'exact' ? '' : 'about '}<Elapsed seconds={task.elapsed_seconds} live={task.state === 'running'} /></>;
}

function placeName(key: string, name?: string) {
  if (key === 'computer') return 'This computer';
  if (key.startsWith('wsl:')) return `WSL: ${key.slice(4)}`;
  return name || 'SSH machine';
}

/** A read from yesterday carries its date, so it never passes for today's. */
function checkedAt(iso: string) {
  const at = new Date(iso);
  return at.toDateString() === new Date().toDateString()
    ? at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
    : at.toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
}

/** One table row: workload, type/agent, status, ports, uptime, action, with details behind a disclosure. */
function Row({ name, subtitle, title, kind, status, ports, uptime, actions, children }: {
  name: string;
  subtitle?: string;
  title?: string;
  kind: ReactNode;
  status: ReactNode;
  ports?: string[];
  uptime?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return <li className="run-item">
    <div className="op-tbl-row op-run-grid" data-selected={open || undefined}>
      <button type="button" className="run-toggle" aria-expanded={open} aria-controls={id} onClick={() => setOpen(o => !o)}>
        <svg className="run-chevron" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
        <span className="grow ellipsis" style={{ textAlign: 'left' }}>
          <span className="op-row-title ellipsis" style={{ display: 'block' }} title={title}>{name}</span>
          {subtitle && <span className="op-row-sub ellipsis">{subtitle}</span>}
        </span>
      </button>
      <div className="ellipsis">{kind}</div>
      <div>{status}</div>
      <div className="op-ports">
        {ports && ports.length > 0 ? <>
          {ports.slice(0, 3).map(p => <code key={p} className="op-port-tag">:{p}</code>)}
          {ports.length > 3 && <span className="faint small">+{ports.length - 3}</span>}
        </> : <span className="faint">-</span>}
      </div>
      <div className="op-row-sub op-num">{uptime || '-'}</div>
      <div style={{ display: 'flex', justifyContent: 'flex-end' }}>{actions}</div>
    </div>
    <div id={id} className="op-run-sub" hidden={!open}>{children}</div>
  </li>;
}

function ChatRow({ chat, onOpenChat }: { chat: RunningChat; onOpenChat?: (id: string) => void }) {
  const name = chat.title || agentName(chat.agent);
  const running = chat.tasks.filter(t => t.state === 'running');
  const failed = chat.tasks.filter(t => t.state === 'failed').length;
  const ports = [...new Set(chat.ports.map(p => hostPort(p.address)).filter((p): p is string => !!p))];
  const doing = running.length === 1 ? running[0].label : running.length > 1 ? `${running.length} jobs running` : chat.busy ? 'Working' : '';
  const firstElapsed = running[0]?.elapsed_seconds;
  return <Row
    name={name}
    subtitle={doing || undefined}
    title={chat.title || undefined}
    kind={agentName(chat.agent)}
    status={failed > 0
      ? <span className="op-status danger"><span className="op-dot" aria-hidden="true" />{failed} failed</span>
      : <span className="op-status lime"><span className="op-dot" aria-hidden="true" />Working</span>}
    ports={ports}
    uptime={firstElapsed != null ? <Elapsed seconds={firstElapsed} live /> : undefined}
    actions={<button type="button" className="btn sm outline" aria-label={`Open chat: ${name}`} onClick={() => onOpenChat?.(chat.session_id)}>Open chat</button>}
  >
    {chat.tasks.length > 0 && <ul aria-label="Background tasks">{chat.tasks.map(task => <li key={task.id} className="op-run-sub-row op-run-grid">
      <span className="op-run-sub-name ellipsis" title={task.label}>{task.label}</span>
      <span className="faint small">Background job</span>
      <span className="faint small">{taskTime(task)}</span>
      <span /><span /><span />
    </li>)}</ul>}
    {chat.ports.length > 0 && <ul aria-label="Listening TCP ports">{chat.ports.map(port => <li key={`${port.pid}:${port.address}`} className="op-run-sub-row op-run-grid">
      <span className="op-run-sub-name"><code className="op-mono">{port.address}</code></span>
      <span className="faint small">TCP port</span>
      <span className="faint small op-num">PID {port.pid}</span>
      <span /><span /><span />
    </li>)}</ul>}
    {chat.processes.length > 0 && <ul aria-label="Processes">{chat.processes.map(process => <li key={process.pid} className="op-run-sub-row op-run-grid">
      <span className="op-run-sub-name">{process.name}</span>
      <span className="faint small">Process</span>
      <span className="faint small op-num">PID {process.pid}</span>
      <span /><span /><span />
    </li>)}</ul>}
    {[chat.tasks_notice, chat.process_notice].filter(Boolean).map(note => <p key={note} className="faint small" style={{ padding: '8px 20px 10px 54px' }}>{note}</p>)}
  </Row>;
}

/** A Compose project (or the containers in none) as one row; each container in its details. */
function ContainerRow({ project, list, onStop }: { project: string; list: Container[]; onStop: (c: Container[], name: string) => void }) {
  const statuses = new Set(list.map(c => c.status.replace(/\s*\(healthy\)/i, '')));
  const healthy = list.every(c => /\(healthy\)/i.test(c.status));
  const unhealthy = list.filter(c => /unhealthy/i.test(c.status)).length;
  const ports = [...new Set(list.flatMap(c => c.ports.map(hostPort)).filter((p): p is string => !!p))];
  const name = project || 'Other containers';
  const stoppable = (project !== '' || list.length === 1) && list.every(c => c.stoppable);
  return <Row
    name={name}
    subtitle={plural(list.length, 'container')}
    title={project ? `Compose project ${project}` : undefined}
    kind={project ? 'Compose stack' : 'Container'}
    status={unhealthy > 0
      ? <span className="op-status danger"><span className="op-dot" aria-hidden="true" />{unhealthy} unhealthy</span>
      : healthy ? <span className="op-status ok"><span className="op-dot" aria-hidden="true" />{list.length === 1 ? 'Healthy' : 'All healthy'}</span>
        : <span className="op-status muted"><span className="op-dot" aria-hidden="true" />Running</span>}
    ports={ports}
    uptime={statuses.size === 1 ? [...statuses][0] : undefined}
    actions={stoppable ? <button type="button" className="btn sm outline" aria-label={`Stop ${list.length === 1 ? list[0].name : `project ${project}`}`}
      title="Noyce stops only containers one of your projects started." onClick={() => onStop(list, list.length === 1 ? list[0].name : project)}>Stop</button> : undefined}
  >
    <ul aria-label={project ? `Containers in ${project}` : 'Containers'}>{list.map(c => <li key={`${c.engine ?? ''}:${c.id}`} className="op-run-sub-row op-run-grid">
      <div className="op-run-sub-name"><span className="op-mono">{c.name}</span><span className="faint small ellipsis">{c.image}</span></div>
      <span className="faint small">Container</span>
      <span className={`op-status ${/unhealthy/i.test(c.status) ? 'danger' : /\(healthy\)/i.test(c.status) ? 'ok' : 'muted'}`}><span className="op-dot" aria-hidden="true" />{/unhealthy/i.test(c.status) ? 'Unhealthy' : /\(healthy\)/i.test(c.status) ? 'Healthy' : 'Running'}</span>
      <div className="op-ports">{c.ports.map(p => hostPort(p)).filter((p): p is string => !!p).map(p => <code key={p} className="op-port-tag">:{p}</code>)}</div>
      <span className="faint small op-num">{c.age_seconds != null ? since(c.age_seconds) : c.status}</span>
      <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
        {c.stoppable && list.length > 1 && <button type="button" className="btn sm ghost" aria-label={`Stop ${c.name}`} onClick={() => onStop([c], c.name)}>Stop</button>}
      </div>
    </li>)}</ul>
  </Row>;
}

/** Pods of one kubectl context, one row per namespace. Read only. */
function PodRows({ kube }: { kube: Kubernetes }) {
  return <>{groups(kube.pods, p => p.namespace).map(([namespace, list]) => {
    const waiting = list.filter(p => p.ready_containers < p.total_containers).length;
    return <Row
      key={namespace}
      name={`Pods in ${namespace}`}
      subtitle={kube.context ? `${kube.context} · read-only` : 'read-only'}
      kind={plural(list.length, 'pod')}
      status={waiting > 0
        ? <span className="op-status danger"><span className="op-dot" aria-hidden="true" />{waiting} not ready</span>
        : <span className="op-status ok"><span className="op-dot" aria-hidden="true" />All ready</span>}
    >
      <ul aria-label={`Pods in ${namespace}`}>{list.map(p => <li key={p.name} className="op-run-sub-row op-run-grid">
        <span className="op-run-sub-name op-mono ellipsis">{p.name}</span>
        <span className="faint small">Pod</span>
        <span className={`op-status ${p.ready_containers < p.total_containers ? 'danger' : 'ok'}`}><span className="op-dot" aria-hidden="true" />{p.ready_containers}/{p.total_containers} ready</span>
        <span className="faint small">{p.status_text}</span>
        <span className="faint small op-num">{p.age_seconds != null ? since(p.age_seconds) : '-'}</span>
        <span />
      </li>)}</ul>
    </Row>;
  })}</>;
}

/** Groups what runs by where it runs. Only what has something in it is shown. */
function placesOf(chats: RunningChat[], places: Places | null): { list: Place[]; unchecked: string[] } {
  const list: Place[] = [];
  const at = (key: string, name?: string) => {
    let place = list.find(p => p.key === key);
    if (!place) { place = { key, name: placeName(key, name), chats: [], containers: [] }; list.push(place); }
    return place;
  };
  at('computer');
  for (const chat of chats) at(chat.place || 'computer', chat.place_name).chats.push(chat);
  const unchecked: string[] = [];
  if (places) {
    for (const c of places.docker?.containers ?? []) at(c.engine?.startsWith('wsl:') ? c.engine : 'computer').containers.push(c);
    if (places.docker && !places.docker.available && places.docker.notice) unchecked.push(places.docker.notice);
    const kube = places.kubernetes;
    if (kube?.available) at('computer').kube = kube;
    // Without a cluster set up there is nothing to say; a configured one that failed is said once.
    else if (kube?.context && kube.notice) unchecked.push(kube.notice);
    for (const m of places.machines) {
      const place = at(`ssh:${m.id}`, m.name);
      place.checking = m.checking;
      if (m.checked_at && new Date(m.checked_at).toDateString() !== new Date().toDateString()) place.checkedAt = m.checked_at;
      place.containers.push(...(m.docker?.containers ?? []));
      if (m.kubernetes?.available) place.kube = m.kubernetes;
      place.note = m.docker && !m.docker.available ? m.docker.notice : m.kubernetes?.context && !m.kubernetes.available ? m.kubernetes.notice : undefined;
    }
  }
  const order = (key: string) => key === 'computer' ? 0 : key.startsWith('wsl:') ? 1 : 2;
  list.sort((a, b) => order(a.key) - order(b.key));
  return { list, unchecked };
}

/** What runs now, by place: chats at work, Compose projects and pods. Attribution, job lifecycle and which containers may stop are decided in Rust. */
export function Running({ source, onOpenChat }: { source: Source; onOpenChat?: (id: string) => void }) {
  const [chats, setChats] = useState<RunningChat[] | null>(null);
  const [places, setPlaces] = useState<Places | null>(null);
  const [error, setError] = useState('');
  const [refresh, setRefresh] = useState(0);
  const [stopping, setStopping] = useState<{ list: Container[]; name: string } | null>(null);
  const [notice, setNotice] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    // Each read runs docker and kubectl, so a hidden page does not read.
    const onVisible = () => { if (!document.hidden) setRefresh(n => n + 1); };
    document.addEventListener('visibilitychange', onVisible);
    const failed = (cause: unknown) => { if (!stopped) setError(cause instanceof Error ? cause.message : UNAVAILABLE); };
    const load = async () => {
      if (document.hidden) return;
      // Chats and containers are two reads, so chats show without waiting on Docker, kubectl or WSL.
      const chatRead = source.command({ type: 'running', include_containers: false }, 'running', 15000).then(reply => {
        if (stopped) return;
        if (!Array.isArray(reply.chats)) throw new Error(typeof reply.message === 'string' ? reply.message : UNAVAILABLE);
        setChats(reply.chats as RunningChat[]);
        setError('');
      }).catch(failed);
      const placeRead = source.command({ type: 'running', chats: false, include_containers: true }, 'running', 20000).then(reply => {
        if (stopped) return;
        if (reply.type !== 'running') throw new Error(typeof reply.message === 'string' ? reply.message : UNAVAILABLE);
        setPlaces({ docker: reply.docker as Docker | undefined, kubernetes: reply.kubernetes as Kubernetes | undefined,
          machines: Array.isArray(reply.machines) ? reply.machines as Machine[] : [] });
      }).catch(failed);
      await Promise.all([chatRead, placeRead]);
      if (!stopped) timer = setTimeout(load, 10000);
    };
    void load();
    return () => { stopped = true; clearTimeout(timer); document.removeEventListener('visibilitychange', onVisible); };
  }, [source, refresh]);

  const stop = async ({ list, name }: { list: Container[]; name: string }) => {
    try {
      for (const container of list) {
        const reply = await source.command({ type: 'running_container_stop', id: container.id, engine: container.engine ?? '' }, 'running_container_stop', 30000);
        if (reply.type === 'error') throw new Error(typeof reply.message === 'string' ? reply.message : 'Docker did not stop the container.');
      }
      say(`Stopped ${name}.`);
    } catch (cause) {
      setNotice(cause instanceof Error ? cause.message : 'Docker did not stop the container.');
    }
    setStopping(null);
    setRefresh(n => n + 1);
  };

  const askStop = (list: Container[], name: string) => { setNotice(''); setStopping({ list, name }); };
  const [kindFilter, setKindFilter] = useState<'all' | 'chats' | 'containers' | 'pods'>('all');
  const { list, unchecked } = placesOf(chats ?? [], places);
  const shown = list.filter(p => p.chats.length || p.containers.length || p.kube?.pods.length || p.note || p.checking);
  const loaded = chats !== null && places !== null;
  const totalChats = shown.reduce((n, p) => n + p.chats.length, 0);
  const totalContainers = shown.reduce((n, p) => n + p.containers.length, 0);
  const unhealthyContainers = shown.reduce((n, p) => n + p.containers.filter(c => /unhealthy/i.test(c.status)).length, 0);
  const totalPods = shown.reduce((n, p) => n + (p.kube?.pods.length ?? 0), 0);
  const readyPods = shown.reduce((n, p) => n + (p.kube?.pods.filter(pod => pod.ready_containers >= pod.total_containers).length ?? 0), 0);
  const totalPorts = new Set([
    ...shown.flatMap(p => p.chats.flatMap(c => c.ports.map(pt => hostPort(pt.address)))),
    ...shown.flatMap(p => p.containers.flatMap(c => c.ports.map(hostPort))),
  ].filter(Boolean)).size;

  return (
    <main className="panel page" aria-labelledby="running-title">
      <div className="op-page running-page">
        <header className="op-toolbar">
          <h1 id="running-title">Running</h1>
          <div className="op-seg" role="group" aria-label="Filter workloads">
            {([['all', 'All', totalChats + totalContainers + totalPods], ['chats', 'Agent chats', totalChats], ['containers', 'Containers', totalContainers], ['pods', 'Pods', totalPods]] as const).map(([id, label, count]) => (
              <button key={id} type="button" className="op-seg-btn" aria-pressed={kindFilter === id} onClick={() => setKindFilter(id)}>
                {label}<span className="op-count">{count}</span>
              </button>
            ))}
          </div>
          <span className="op-toolbar-spacer" />
          <button type="button" className="btn sm outline" onClick={() => setRefresh(n => n + 1)}><Icon name="refresh" size={14} />Refresh</button>
        </header>

        {shown.length > 0 && (
          <section className="op-spec" aria-label="Running summary">
            <div className="op-spec-cell"><span className="op-spec-label">Agent chats</span><span className="op-spec-val">{totalChats} <span className="op-spec-sub">working</span></span></div>
            <div className="op-spec-cell"><span className="op-spec-label">Listening ports</span><span className="op-spec-val">{totalPorts} <span className="op-spec-sub">active</span></span></div>
            <div className="op-spec-cell"><span className="op-spec-label">Containers</span><span className={`op-spec-val${unhealthyContainers > 0 ? ' danger' : ''}`}>{totalContainers} <span className="op-spec-sub">{unhealthyContainers > 0 ? `${unhealthyContainers} unhealthy` : 'healthy'}</span></span></div>
            {shown.some(p => p.kube) && <div className="op-spec-cell"><span className="op-spec-label">Kubernetes pods</span><span className="op-spec-val">{readyPods} / {totalPods} <span className="op-spec-sub">ready</span></span></div>}
          </section>
        )}

        {notice && <div className="op-attention-bar" role="alert"><span className="op-attention-msg">{notice}</span></div>}
        <Toast of={toast} />
        {error && (chats || places ? (
          <div className="op-attention-bar" role="status">
            <span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span>
            <span className="op-attention-msg">{error} Showing the last snapshot.</span>
            <button type="button" className="btn sm outline" onClick={() => setRefresh(n => n + 1)}>Retry</button>
          </div>
        ) : <LoadError what="what is running" reason={error} onRetry={() => setRefresh(n => n + 1)} />)}

        <div className="op-scroll">
          {shown.map(place => {
            const showChats = kindFilter === 'all' || kindFilter === 'chats';
            const showContainers = kindFilter === 'all' || kindFilter === 'containers';
            const showPods = kindFilter === 'all' || kindFilter === 'pods';
            const hasRows = (showChats && place.chats.length > 0) || (showContainers && place.containers.length > 0) || (showPods && (place.kube?.pods.length ?? 0) > 0);
            if (!hasRows && !place.note && !place.checking) return null;
            return (
              <section key={place.key} className="run-place" aria-labelledby={`run-${place.key}`}>
                <div className="op-place-head">
                  <h2 id={`run-${place.key}`} className="op-spec-label" style={{ margin: 0 }}>
                    {place.name}
                    {place.checkedAt && <span className="faint small-inline"> last read <time dateTime={place.checkedAt}>{checkedAt(place.checkedAt)}</time></span>}
                  </h2>
                  <span className="op-toolbar-meta">{[place.chats.length ? plural(place.chats.length, 'chat') : '', place.containers.length ? plural(place.containers.length, 'container') : '', place.kube?.pods.length ? plural(place.kube.pods.length, 'pod') : ''].filter(Boolean).join(' · ')}</span>
                </div>
                {hasRows && (
                  <>
                    <div className="op-tbl-head op-run-grid" aria-hidden="true">
                      <span>Workload</span><span>Type / Agent</span><span>Status</span><span>Ports</span><span>Uptime</span><span style={{ textAlign: 'right' }}>Action</span>
                    </div>
                    <ul className="run-items">
                      {showChats && place.chats.map(chat => <ChatRow key={chat.session_id} chat={chat} onOpenChat={onOpenChat} />)}
                      {showContainers && groups(place.containers, c => c.project ?? '').sort(([a], [b]) => (a === '' ? 1 : 0) - (b === '' ? 1 : 0))
                        .map(([project, items]) => <ContainerRow key={project} project={project} list={items} onStop={askStop} />)}
                      {showPods && place.kube && <PodRows kube={place.kube} />}
                    </ul>
                  </>
                )}
                {place.checking && <p role="status" className="faint small" style={{ padding: '10px 20px' }}>Checking {place.name}...</p>}
                {place.note && <p className="faint small" style={{ padding: '10px 20px' }}>{place.note}</p>}
              </section>
            );
          })}
          {chats === null && !error && <p role="status" className="faint" style={{ padding: '24px 20px' }}>Checking what is running...</p>}
          {chats !== null && places === null && !error && <p role="status" className="faint small" style={{ padding: '12px 20px' }}>Checking containers...</p>}
          {loaded && shown.length === 0 && <EmptyState size="fill" icon={<Icon name="running" size={22} />} title="Nothing is running"
            reason={source.kind === 'account' ? 'A chat you do not show on your phone is not listed.' : 'Chats show here while an agent works, and so do your containers and pods.'} action={<a className="btn primary" href="#/home">New chat</a>} />}
          {unchecked.length > 0 && <details className="run-unchecked" style={{ padding: '12px 20px' }}>
            <summary className="faint small">Not checked</summary>
            {unchecked.map(text => <p key={text} className="faint small">{text}</p>)}
          </details>}
        </div>
      </div>
      {stopping && <Confirm title={`Stop ${stopping.list.length === 1 ? stopping.name : `project ${stopping.name}`}?`}
        body={`Docker asks ${stopping.list.length === 1 ? 'it' : `its ${stopping.list.length} containers`} to shut down and stops ${stopping.list.length === 1 ? 'it' : 'them'} after 10 seconds if needed. Containers and their data stay, so your project can start them again.`}
        action={stopping.list.length === 1 ? 'Stop container' : 'Stop project'} busyAction="Stopping..." onConfirm={() => stop(stopping)} onCancel={() => setStopping(null)} />}
    </main>
  );
}
