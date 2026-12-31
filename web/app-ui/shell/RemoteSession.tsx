// Agents on SSH targets: the bar a remote chat shows (connection, tmux, reattach) and the panel
// in Settings > Machines that adds, tests, renames, edits and removes targets, lists agents still
// running there and removes worktrees. Rust does the work (ssh.rs, ssh_remote.rs).
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { EmptyState } from '../ui/Primitives';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { useBusy } from '../ui/busy';
import { SectionHelp } from '../ui/SectionHelp';
import { Icon } from '../ui/Icon';
import { CopyButton } from '../ui/Copy';
import { Confirm } from '../ui/Confirm';
import { InstallQuestion, type InstallKind } from '../ui/AgentInstall';
import { useKept } from '../data/kept';
import { SkRows } from '../ui/Skeleton';
import { Select, SelectOption } from '../ui/Select';
import { ago, reason } from '../ui/format';
import { XTermView } from '../screens/ChatTools';

import { announceSshAttached, loadMachines, machineName, machineStatus, REMOTE_AGENTS, SERVICE_KIND_LABEL, STATUS_TEXT, targetLabel, type AlwaysOnPlan, type AlwaysOnSignInSyncInfo, type AlwaysOnStatus, type RemoteState, type AgentSetupRow, type AgentSetupState, type SshCheck, type SshTarget, type SshTunnel } from '../data/machines';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

export { REMOTE_AGENTS, isRemoteChat, machineName, targetLabel } from '../data/machines';
export type { SshCheck, SshTarget } from '../data/machines';
export interface RemoteChat {
  session_id: string;
  target_id: string;
  agent: string;
  folder: string;
  tmux: string | null;
  worktree?: { path: string; branch: string } | null;
  title: string;
  state: RemoteState;
  note?: string | null;
  attempts: number;
}

export async function loadTargets(source: Source): Promise<{ targets: SshTarget[]; checks: Record<string, SshCheck>; alwaysOn: Record<string, AlwaysOnStatus>; tunnels: SshTunnel[] }> {
  const { targets, checks, alwaysOn, tunnels } = await loadMachines(source);
  return { targets, checks, alwaysOn, tunnels };
}

const STATE_TEXT: Record<RemoteChat['state'], string> = {
  connected: 'Connected',
  reconnecting: 'Reconnecting',
  detached: 'Detached',
  disconnected: 'Disconnected',
  ended: 'Ended',
};

/**
 * The bar under a remote chat: where it runs, whether the connection is up, and Detach,
 * Reattach and End. Shown instead of the message box, since the agent takes input in its terminal.
 */
export function RemoteChatBar({ source, sessionId, onOpenTerminal, onChanged }: { source: Source; sessionId: string; onOpenTerminal: () => void; onChanged?: () => void }) {
  const [info, setInfo] = useState<{ session: RemoteChat | null; host: string | null; client: boolean; resumable: boolean; agentName: string } | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');
  const [ending, setEnding] = useState(false);
  const load = useCallback(() => source.command({ type: 'ssh_session', session_id: sessionId }, 'ssh_session', 10000)
    .then((r) => setInfo({ session: (r.session as RemoteChat | null) ?? null, host: typeof r.host === 'string' ? r.host : null, client: Boolean(r.client_running), resumable: Boolean(r.resumable), agentName: typeof r.agent_name === 'string' ? r.agent_name : 'The agent' }))
    .catch((e: Error) => setError(`Could not read the connection state: ${reason(e, 'no answer')}.`)), [source, sessionId]);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 3000);
    return () => window.clearInterval(timer);
  }, [load]);
  const run = (kind: 'ssh_reattach' | 'ssh_resume' | 'ssh_detach' | 'ssh_end', reply: string, label: string) => {
    setBusy(label);
    setError('');
    source.command({ type: kind, session_id: sessionId }, reply, 60000)
      .then(() => { void load(); onChanged?.(); if (kind === 'ssh_reattach' || kind === 'ssh_resume') { announceSshAttached(sessionId); onOpenTerminal(); } })
      .catch((e: Error) => setError(reason(e, `${label} did not finish`)))
      .finally(() => setBusy(''));
  };
  if (!info) return <div className="watch-bar" role="status"><span className="grow">Reading the connection...</span></div>;
  const s = info.session;
  if (!s) return <div className="watch-bar" role="status"><span className="grow">This chat ran on an SSH target, but Noyce no longer has its connection details.</span></div>;
  const host = info.host || 'the remote host';
  const kept = s.tmux ? 'Kept running in tmux, so closing Noyce or a network drop does not stop it.' : 'Runs without tmux: it stops when this connection closes.';
  const state = s.state === 'connected' && !info.client ? 'reconnecting' : s.state;
  const detail = state === 'connected' ? kept
    : state === 'reconnecting' ? `The connection dropped. Noyce is reconnecting${s.attempts ? ` (try ${s.attempts})` : ''}; the agent keeps running on ${host}.${s.note ? ` ${s.note}` : ''}`
      : state === 'detached' ? (s.note || `Detached. The agent keeps running on ${host}. Reattach to see its terminal again.`)
        : state === 'disconnected' ? (s.note || `Not connected. The agent may still run on ${host} in tmux. Reattach to try again.`)
          : `${s.note || 'The remote agent ended.'}${info.resumable ? ` Resume starts ${info.agentName} again in this folder and reopens its most recent conversation there.` : ` ${info.agentName} cannot reopen a conversation from the command line, so start a new chat to continue.`}`;
  return (
    <div className="watch-bar remote-bar" role="status" aria-live="polite">
      <span className="grow">
        <span className="remote-state" data-state={state}><span className="remote-dot" aria-hidden="true" />{STATE_TEXT[state]}</span>
        {' '}Runs on <strong>{host}</strong> in {s.folder}{s.worktree ? ` (worktree branch ${s.worktree.branch})` : ''}. {detail}
        {error && <span className="error" role="alert"> {error}</span>}
      </span>
      {state !== 'ended' && <button type="button" className="btn" onClick={onOpenTerminal}>Open agent terminal</button>}
      {s.tmux && (state === 'detached' || state === 'disconnected' || state === 'reconnecting') && (
        <button type="button" className="btn primary" disabled={Boolean(busy)} onClick={() => run('ssh_reattach', 'ssh_reattached', 'Reattach')}>{busy === 'Reattach' ? 'Reattaching...' : 'Reattach'}</button>
      )}
      {s.tmux && state === 'connected' && (
        <button type="button" className="btn" disabled={Boolean(busy)} title="Closes the connection here. The agent keeps running on the host." onClick={() => run('ssh_detach', 'ssh_detached', 'Detach')}>{busy === 'Detach' ? 'Detaching...' : 'Detach'}</button>
      )}
      {state === 'ended' && info.resumable && (
        <button type="button" className="btn primary" disabled={Boolean(busy)} onClick={() => run('ssh_resume', 'ssh_resumed', 'Resume')}>{busy === 'Resume' ? 'Resuming...' : 'Resume'}</button>
      )}
      {state !== 'ended' && <button type="button" className="btn" disabled={Boolean(busy)} onClick={() => setEnding(true)}>{busy === 'End' ? 'Ending...' : 'End agent'}</button>}
      {ending && <Confirm title="End the remote agent?" body={s.tmux ? `This stops the agent on ${host} and closes its tmux session. Its files and any worktree stay there.` : `This closes the connection, which stops the agent on ${host}. Its files stay there.`}
        action="End agent" onCancel={() => setEnding(false)} onConfirm={() => { setEnding(false); run('ssh_end', 'ssh_ended', 'End'); }} />}
    </div>
  );
}


interface RunningAgent { name: string; session_id: string; title?: string | null; state?: string | null; attached: boolean; known: boolean }
interface Worktree { path: string; branch?: string | null; main: boolean; noyce: boolean; session_id?: string | null }

/** What the add and edit forms hold; strings as typed. */
interface TargetDraft { name: string; host: string; user: string; port: string; cwd: string }
const EMPTY_DRAFT: TargetDraft = { name: '', host: '', user: '', port: '', cwd: '' };

function draftProblem(d: TargetDraft): string {
  const portOk = !d.port.trim() || (/^\d+$/.test(d.port.trim()) && Number(d.port) >= 1 && Number(d.port) <= 65535);
  return !d.host.trim() ? 'Enter the host name or an alias from your SSH config.'
    : !d.cwd.trim() ? 'Enter the project folder on that machine, for example ~/code/app.'
      : !portOk ? 'The port is a number from 1 to 65535.' : '';
}

/** Name, address and folder fields, shared by Add a machine and Edit. */
function TargetFields({ uid, draft, onChange }: { uid: string; draft: TargetDraft; onChange: (d: TargetDraft) => void }) {
  const set = (key: keyof TargetDraft) => (e: { target: { value: string } }) => onChange({ ...draft, [key]: e.target.value });
  return (
    <>
      <div className="ov-field">
        <label className="ov-field-label" htmlFor={`${uid}-name`}>Name <span className="faint">(optional)</span></label>
        <input id={`${uid}-name`} type="text" value={draft.name} onChange={set('name')} placeholder="Build server" maxLength={64} />
      </div>
      <div className="ov-field">
        <label className="ov-field-label" htmlFor={`${uid}-host`}>Host</label>
        <input id={`${uid}-host`} type="text" value={draft.host} onChange={set('host')} placeholder="devbox.example.com or an SSH config alias" spellCheck={false} autoCapitalize="off" />
      </div>
      <div className="ov-field-pair ov-field-pair-wide">
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${uid}-user`}>User <span className="faint">(optional)</span></label>
          <input id={`${uid}-user`} type="text" value={draft.user} onChange={set('user')} placeholder="From your SSH config" spellCheck={false} autoCapitalize="off" />
        </div>
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${uid}-port`}>Port <span className="faint">(optional)</span></label>
          <input id={`${uid}-port`} type="text" inputMode="numeric" value={draft.port} onChange={set('port')} placeholder="22" />
        </div>
      </div>
      <div className="ov-field">
        <label className="ov-field-label" htmlFor={`${uid}-cwd`}>Project folder on that machine</label>
        <input id={`${uid}-cwd`} type="text" value={draft.cwd} onChange={set('cwd')} placeholder="~/code/app" spellCheck={false} autoCapitalize="off" />
      </div>
    </>
  );
}

/** A machine's status in words with its own icon shape, so it never depends on colour. */
export function MachineState({ status, checkedAt }: { status: 'online' | 'offline' | 'untested'; checkedAt?: string | null }) {
  const when = checkedAt ? ago(checkedAt) : '';
  return (
    <span className="machine-state" data-state={status}>
      <Icon name={status === 'online' ? 'check' : status === 'offline' ? 'wifi-off' : 'info'} size={13} />
      <span>{STATUS_TEXT[status]}{when && <span className="faint">{when === 'now' ? ', checked just now' : `, checked ${when} ago`}</span>}</span>
    </span>
  );
}

/**
 * The SSH machines in Settings > Machines: each target with Test, Edit (which also renames it)
 * and Remove, running remote agents, worktrees and port forwards.
 */
const SETUP_TEXT: Record<AgentSetupState, string> = {
  ready: 'Ready',
  sign_in_required: 'Sign-in required',
  not_checked: 'Installed, sign-in not checked',
  not_installed: 'Not installed',
  broken: 'Needs reinstalling',
  error: 'Sign-in check did not answer',
};

/**
 * Each agent on a machine: Ready only when the agent's own status check said so there. Install and
 * sign-in run on that machine, in a terminal there; this computer's sign-ins go there only with sign-in sync.
 */
function MachineAgents({ machine, rows, onRun }: { machine: string; rows: AgentSetupRow[]; onRun?: (command: string, installs?: boolean) => void }) {
  const [asking, setAsking] = useState<{ kind: InstallKind; name: string; command: string } | null>(null);
  const [showAll, setShowAll] = useState(false);
  const installed = rows.filter((row) => row.state !== 'not_installed');
  // With nothing installed yet, the main agents are offered first and the rest stay folded.
  const main = ['claude', 'codex', 'agy', 'opencode'];
  const shown = installed.length ? installed : rows.filter((row) => main.includes(row.cli));
  const missing = rows.filter((row) => row.state === 'not_installed' && !shown.includes(row));
  // An install is asked about first; signing in is a conversation in the terminal itself.
  const command = (text: string, what: string, install?: { kind: InstallKind; name: string }) => /^[a-z]/.test(text) && !text.startsWith('Install ') && !text.startsWith('Set ') && !text.startsWith('Follow ')
    ? <span className="setup-cmd-line"><code>{text}</code><CopyButton text={text.replace(/ {2}\(.*\)$/, '')} label={`Copy ${what}`} />
      {onRun && <button type="button" className="btn sm outline" aria-label={`Run the ${what} in a terminal on ${machine}`} onClick={() => (install ? setAsking({ ...install, command: text.replace(/ {2}\(.*\)$/, '') }) : onRun(text.replace(/ {2}\(.*\)$/, '')))}>Run in terminal</button>}</span>
    : <span>{text}</span>;
  return (
    <div className="machine-agents" role="list" aria-label={`Agents on ${machine}`}>
      {installed.length === 0 && <EmptyState size="inline" title="No agents found there yet." />}
      {[...shown, ...(showAll ? missing : [])].map((row) => (
        <div key={row.cli} role="listitem" className="machine-agent" data-state={row.state}>
          <span className="machine-agent-head"><strong>{row.name}</strong><span className={`status ${row.state === 'ready' ? 'ok' : row.state === 'not_installed' || row.state === 'not_checked' ? 'muted' : 'warn'}`}>{SETUP_TEXT[row.state]}</span></span>
          {row.state === 'not_installed' && <span className="setup-cmd"><span>To install it on {machine}, run:</span>{command(row.install, `${row.name} install command`, { kind: 'install', name: row.name })}</span>}
          {row.state === 'broken' && <span className="setup-cmd"><span>{row.problem} To reinstall it on {machine}, run:</span>{command(row.install, `${row.name} reinstall command`, { kind: 'reinstall', name: row.name })}</span>}
          {row.update && onRun && <button type="button" className="btn sm outline install-button" aria-label={`Update ${row.name} on ${machine}`} onClick={() => setAsking({ kind: 'update', name: row.name, command: row.update || '' })}>Update</button>}
          {(row.state === 'sign_in_required' || row.state === 'error') && <span className="setup-cmd"><span>To sign in on {machine}, run:</span>{command(row.sign_in, `${row.name} sign-in command`)}</span>}
          {row.state === 'not_checked' && <span className="setup-cmd"><span>Noyce cannot check this agent's sign-in. If it asks, sign in on {machine}:</span>{command(row.sign_in, `${row.name} sign-in command`)}</span>}
        </div>
      ))}
      {missing.length > 0 && (
        <button type="button" className="btn sm ghost" aria-expanded={showAll} onClick={() => setShowAll((v) => !v)}>{showAll ? 'Show fewer agents' : `${installed.length ? 'Install another agent' : 'Other agents'} (${missing.length})`}</button>
      )}
      {asking && <InstallQuestion {...asking} place={`on ${machine}`} onCancel={() => setAsking(null)} onConfirm={() => { setAsking(null); onRun?.(asking.command, true); }} />}
      <p className="faint small">Noyce copies this computer's sign-ins to other machines only when you turn on sign-in sync for that machine. Noyce looks again by itself while an install runs there. After signing in, press Test.</p>
    </div>
  );
}

const ALWAYS_ON_TEXT: Record<AlwaysOnStatus['state'], string> = {
  not_configured: 'Off',
  awaiting_sign_in: 'Waiting for sign-in',
  running: 'Running',
  stopped: 'Stopped',
  error: 'Needs attention',
};

function AlwaysOnSummary({ status }: { status: AlwaysOnStatus }) {
  const serviceLabel = status.service_kind ? SERVICE_KIND_LABEL[status.service_kind] : '';
  const seen = status.last_seen ? ago(status.last_seen) : '';
  const parts = [
    status.version ? `v${status.version}` : '',
    serviceLabel,
    seen ? (seen === 'now' ? 'last seen just now' : `last seen ${seen} ago`) : '',
  ].filter(Boolean);
  return (
    <div className="always-on-summary">
      <span className={`status ${status.state === 'running' ? 'ok' : status.state === 'awaiting_sign_in' ? 'warn' : 'muted'}`}>
        {ALWAYS_ON_TEXT[status.state]}
      </span>
      {parts.length > 0 && <span className="faint" title={status.last_seen || undefined}> · {parts.join(' · ')}</span>}
      {status.note && <p className="faint small always-on-note">{status.note}</p>}
      {status.error && <p className="error small always-on-note" role="alert">{status.error}</p>}
    </div>
  );
}

interface AlwaysOnModal {
  target: SshTarget;
  plan: AlwaysOnPlan;
  signInSync: AlwaysOnSignInSyncInfo | null;
  provider: 'github' | 'google';
  syncSignIns: boolean;
  syncAgents: string[];
}

const NONE = {};

export function SshPanel({ source, refreshKey = 0, onLoading }: { source: Source; refreshKey?: number; onLoading?: (loading: boolean) => void }) {
  const uid = useId();
  const [targets, setTargets] = useKept<SshTarget[] | null>(source, 'ssh targets', null);
  const [checks, setChecks] = useKept<Record<string, SshCheck>>(source, 'ssh checks', NONE);
  const [alwaysOn, setAlwaysOn] = useKept<Record<string, AlwaysOnStatus>>(source, 'ssh always on', NONE);
  const [tunnels, setTunnels] = useKept<SshTunnel[]>(source, 'ssh tunnels', []);
  const [testing, setTesting] = useState<string[]>([]);
  const [alwaysOnBusy, setAlwaysOnBusy] = useState<Record<string, string>>({});
  const [alwaysOnModal, setAlwaysOnModal] = useState<AlwaysOnModal | null>(null);
  const [signInCodes, setSignInCodes] = useState<Record<string, string>>({});
  const [signInErrors, setSignInErrors] = useState<Record<string, string>>({});
  const [draft, setDraft] = useState<TargetDraft>(EMPTY_DRAFT);
  const [editing, setEditing] = useState<{ id: string; draft: TargetDraft } | null>(null);
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, setOutput] = toast;
  const [open, setOpen] = useState<{ id: string; kind: 'agents' | 'worktrees' } | null>(null);
  const [agents, setAgents] = useState<RunningAgent[] | null>(null);
  const [worktrees, setWorktrees] = useState<Worktree[] | null>(null);
  const [listNote, setListNote] = useState('');
  // A full shell on the machine; it lives in tmux there, so hiding it keeps it running.
  const [term, setTerm] = useState<{ id: string; terminalId: string } | null>(null);
  const [termNote, setTermNote] = useState<{ id: string; text: string } | null>(null);
  // The machine an install was started on.
  const [installed, setInstalled] = useState('');
  const openTerminal = (id: string, line?: string) => {
    if (term?.id === id && !line) { setTerm(null); return; }
    const type = (terminalId: string) => line && source.command({ type: 'terminal_input', session_id: terminalId, text: `${line}\r` }, 'terminal_input_ack', 15000)
      .catch((e: Error) => setTermNote({ id, text: `Could not type the command: ${reason(e, 'no answer')}. Copy it into the terminal instead.` }));
    if (term?.id === id) { void type(term.terminalId); return; }
    setTermNote({ id, text: 'Connecting...' });
    source.command({ type: 'ssh_machine_terminal', target_id: id }, 'ssh_machine_terminal', 45000)
      .then((r) => { const terminalId = String(r.terminal_id); setTermNote(null); setTerm({ id, terminalId }); void type(terminalId); })
      .catch((e: Error) => setTermNote({ id, text: `Could not open a terminal there: ${reason(e, 'no answer')}. Press Test to check the connection, then try again.` }));
  };
  const closeTerminal = (id: string) => {
    setTerm(null);
    if (installed === id) { setInstalled(''); test(id); }
    source.command({ type: 'ssh_machine_terminal_close', target_id: id }, 'ssh_machine_terminal_closed', 20000)
      .catch((e: Error) => setTermNote({ id, text: `Could not end the shell there: ${reason(e, 'no answer')}.` }));
  };
  const [confirm, setConfirm] = useState<null | { title: string; body: string; action: string; run: () => void }>(null);
  const [forwardTarget, setForwardTarget] = useState('');
  const [localPort, setLocalPort] = useState('18080');
  const [remotePort, setRemotePort] = useState('3000');

  const load = useCallback(() => {
    onLoading?.(true);
    return loadTargets(source)
      .then((r) => { setTargets(r.targets); setChecks(r.checks); setAlwaysOn(r.alwaysOn); setTunnels(r.tunnels); setForwardTarget((v) => v || r.targets[0]?.id || ''); })
      .catch((e: Error) => { setError(`Could not load your machines: ${reason(e, 'no answer')}.`); setTargets((t) => t ?? []); })
      .finally(() => onLoading?.(false));
  }, [source, onLoading, setTargets, setChecks, setAlwaysOn, setTunnels]);
  useEffect(() => { void load(); }, [load, refreshKey]);
  // A target saved or removed on another device shows here at once.
  useDataChanged(source, ['ssh'], () => void load());
  const test = (id: string) => {
    setTesting((list) => [...list, id]);
    setError('');
    source.command({ type: 'ssh_check', target_id: id }, 'ssh_check', 45000)
      .then((r) => setChecks((c) => ({ ...c, [id]: r.check as SshCheck })))
      .catch((e: Error) => setError(`Test did not finish: ${reason(e, 'no answer')}.`))
      .finally(() => setTesting((list) => list.filter((item) => item !== id)));
  };

  // While an install runs in the open terminal, the machine is checked again until the terminal
  // is closed, so the agent shows up by itself.
  const testNow = useRef(test);
  testNow.current = test;
  const watched = term?.id === installed ? installed : '';
  useEffect(() => {
    if (!watched) return;
    const timer = window.setInterval(() => testNow.current(watched), 20000);
    return () => window.clearInterval(timer);
  }, [watched]);

  // Adding or removing a target runs once per press; a double click never saves it twice.
  const actions = useBusy();
  const saveTarget = (d: TargetDraft, id?: string) => source.command({
    type: 'ssh_target_save', ...(id ? { id } : {}), name: d.name.trim(), host: d.host.trim(), user: d.user.trim() || undefined,
    port: d.port.trim() ? Number(d.port) : undefined, cwd: d.cwd.trim(),
  }, 'ssh_target_saved', 20000);
  const add = () => actions.run('add', async () => {
    setError('');
    setOutput('');
    try {
      const r = await saveTarget(draft);
      const saved = r.target as SshTarget | undefined;
      setTargets(Array.isArray(r.targets) ? r.targets as SshTarget[] : []);
      setDraft({ ...EMPTY_DRAFT, cwd: draft.cwd });
      if (saved) { setForwardTarget((v) => v || saved.id); test(saved.id); }
    } catch (e) {
      setError(`Could not add the machine: ${reason(e, 'no answer')}. Nothing was saved; check the address and try again.`);
    }
  });
  const startEdit = (t: SshTarget) => setEditing({ id: t.id, draft: { name: t.name || '', host: t.host, user: t.user || '', port: t.port ? String(t.port) : '', cwd: t.cwd } });
  const saveEdit = () => actions.run('edit', async () => {
    if (!editing) return;
    const before = targets?.find((t) => t.id === editing.id);
    setError('');
    setOutput('');
    try {
      const r = await saveTarget(editing.draft, editing.id);
      const saved = r.target as SshTarget | undefined;
      setTargets(Array.isArray(r.targets) ? r.targets as SshTarget[] : []);
      setEditing(null);
      // A new address or folder makes the last Test stale, so test again; a new name alone does not.
      if (saved && before && (saved.host !== before.host || (saved.user || '') !== (before.user || '') || (saved.port || 22) !== (before.port || 22) || saved.cwd !== before.cwd)) {
        setChecks((c) => { const next = { ...c }; delete next[saved.id]; return next; });
        test(saved.id);
      }
    } catch (e) {
      setError(`Could not save the changes: ${reason(e, 'no answer')}. The machine keeps its old details.`);
    }
  });

  const remove = (t: SshTarget) => setConfirm({
    title: `Remove ${machineName(t)}?`,
    body: 'Noyce forgets this machine and closes its port forwards. Agents already running there keep running, your chats and their history stay in Noyce, and nothing on that machine is deleted: its repositories and worktrees stay where they are.',
    action: 'Remove machine',
    run: () => {
      void actions.run(`remove:${t.id}`, () => source.command({ type: 'ssh_target_delete', id: t.id }, 'ssh_target_deleted', 5000)
        .then(() => load())
        .catch((e: Error) => setError(`Could not remove the machine: ${reason(e, 'no answer')}. It is still listed; try again.`)));
    },
  });

  const showList = (id: string, kind: 'agents' | 'worktrees') => {
    if (open?.id === id && open.kind === kind) { setOpen(null); return; }
    setOpen({ id, kind });
    setListNote('');
    setAgents(null);
    setWorktrees(null);
    const request = kind === 'agents' ? { type: 'ssh_sessions', target_id: id } : { type: 'ssh_worktrees', target_id: id };
    source.command(request, request.type, 45000)
      .then((r) => {
        if (kind === 'agents') {
          if (r.tmux === false) setListNote('tmux is not installed there, so no agent keeps running after a disconnect.');
          setAgents(Array.isArray(r.sessions) ? r.sessions as RunningAgent[] : []);
        } else {
          if (typeof r.note === 'string') setListNote(r.note);
          setWorktrees(Array.isArray(r.worktrees) ? r.worktrees as Worktree[] : []);
        }
      })
      .catch((e: Error) => { setListNote(reason(e, 'The host did not answer')); setAgents([]); setWorktrees([]); });
  };

  const reattach = (a: RunningAgent) => {
    setError('');
    source.command({ type: 'ssh_reattach', session_id: a.session_id }, 'ssh_reattached', 60000)
      .then(() => { setOutput(`Reattached "${a.title || a.name}". Open that chat to see its terminal.`); if (open) showList(open.id, 'agents'); })
      .catch((e: Error) => setError(`Could not reattach: ${reason(e, 'no answer')}.`));
  };

  const endAgent = (a: RunningAgent, t: SshTarget) => setConfirm({
    title: 'End this remote agent?',
    body: `This stops "${a.title || a.name}" on ${targetLabel(t)} and closes its tmux session. Its files stay there.`,
    action: 'End agent',
    run: () => {
      source.command({ type: 'ssh_end', session_id: a.session_id }, 'ssh_ended', 60000)
        .then(() => { setAgents((list) => (list || []).filter((item) => item.session_id !== a.session_id)); })
        .catch((e: Error) => setError(`Could not end the agent: ${reason(e, 'no answer')}.`));
    },
  });

  const removeWorktree = (w: Worktree, t: SshTarget, force = false) => {
    setError('');
    source.command({ type: 'ssh_worktree_remove', target_id: t.id, path: w.path, force }, 'ssh_worktree_removed', 120000)
      .then(() => { setWorktrees((list) => (list || []).filter((item) => item.path !== w.path)); setOutput(`Removed the worktree ${w.path}.${w.branch ? ` The branch ${w.branch} stays, so no commits are lost.` : ''}`); })
      .catch((e: Error) => {
        if (!force && /not committed/.test(e.message)) {
          setConfirm({ title: 'Delete uncommitted changes?', body: `${w.path} has changes that are not committed. Removing it deletes them on ${targetLabel(t)}.`, action: 'Remove anyway', run: () => removeWorktree(w, t, true) });
        } else setError(`Could not remove the worktree: ${reason(e, 'no answer')}.`);
      });
  };

  const forward = () => {
    setError('');
    source.command({ type: 'ssh_tunnel_open', target_id: forwardTarget, local_port: Number(localPort), remote_port: Number(remotePort) }, 'ssh_tunnel_opened', 15000)
      .then(() => load())
      .catch((e: Error) => setError(`Could not forward the port: ${reason(e, 'no answer')}.`));
  };
  const closeTunnel = (id: string) => source.command({ type: 'ssh_tunnel_close', id }, 'ssh_tunnel_closed', 5000).then(() => load()).catch((e: Error) => setError(`Could not close the forward: ${reason(e, 'no answer')}.`));

  const setCardBusy = (id: string, labelText: string) => setAlwaysOnBusy((prev) => {
    const next = { ...prev };
    if (labelText) next[id] = labelText;
    else delete next[id];
    return next;
  });

  const openAlwaysOnPlan = (t: SshTarget) => {
    setError('');
    setOutput('');
    setCardBusy(t.id, 'Checking...');
    source.command({ type: 'ssh_always_on_plan', target_id: t.id }, 'ssh_always_on_plan', 45000)
      .then((r) => {
        const plan = r.plan as AlwaysOnPlan;
        const signInSync = (r.sign_in_sync as AlwaysOnSignInSyncInfo | null) ?? null;
        const defaultAgents = (signInSync?.agents || [])
          .filter((a) => a.available && (a.on || (!signInSync?.enabled && a.id !== 'claude-code')))
          .map((a) => a.id);
        setAlwaysOnModal({ target: t, plan, signInSync, provider: 'github', syncSignIns: false, syncAgents: defaultAgents });
      })
      .catch((e: Error) => setError(`Could not inspect ${machineName(t)} for always-on setup: ${reason(e, 'no answer')}.`))
      .finally(() => setCardBusy(t.id, ''));
  };

  const runAlwaysOnSetup = async (modal: AlwaysOnModal) => {
    setError('');
    setOutput('');
    setSignInErrors((prev) => { const next = { ...prev }; delete next[modal.target.id]; return next; });
    try {
      const r = await source.command({
        type: 'ssh_always_on_setup',
        target_id: modal.target.id,
        confirmed: true,
        provider: modal.provider,
        sync_sign_ins: modal.syncSignIns,
        sync_agents: modal.syncSignIns ? modal.syncAgents : undefined,
      }, 'ssh_always_on_setup', 240000);
      const status = r.status as AlwaysOnStatus | undefined;
      if (status) {
        setAlwaysOn((prev) => ({ ...prev, [modal.target.id]: status }));
        if (status.state === 'running') {
          setOutput(`${machineName(modal.target)} is now always on from your phone.`);
        }
      }
      setAlwaysOnModal(null);
    } catch (e) {
      setAlwaysOnModal(null);
      setError(`Always-on setup on ${machineName(modal.target)} did not finish: ${reason(e as Error, 'no answer')}.`);
    }
  };

  const finishAlwaysOnSignIn = (t: SshTarget) => {
    const code = (signInCodes[t.id] || '').trim();
    if (!code) {
      setSignInErrors((prev) => ({ ...prev, [t.id]: 'Paste the one-time code from the sign-in page first.' }));
      return;
    }
    setCardBusy(t.id, 'Finishing sign-in...');
    setSignInErrors((prev) => { const next = { ...prev }; delete next[t.id]; return next; });
    source.command({ type: 'ssh_always_on_finish_signin', target_id: t.id, code }, 'ssh_always_on_finish_signin', 60000)
      .then((r) => {
        const status = r.status as AlwaysOnStatus | undefined;
        if (status) setAlwaysOn((prev) => ({ ...prev, [t.id]: status }));
        setSignInCodes((prev) => { const next = { ...prev }; delete next[t.id]; return next; });
        setOutput(`${machineName(t)} is signed in and enrolled. Open Noyce on your phone to reach it directly.`);
      })
      .catch((e: Error) => setSignInErrors((prev) => ({ ...prev, [t.id]: reason(e, 'Could not finish sign-in') })))
      .finally(() => setCardBusy(t.id, ''));
  };

  const refreshAlwaysOnStatus = (t: SshTarget) => {
    setError('');
    setCardBusy(t.id, 'Checking status...');
    source.command({ type: 'ssh_always_on_status', target_id: t.id }, 'ssh_always_on_status', 45000)
      .then((r) => {
        const status = r.status as AlwaysOnStatus | undefined;
        setAlwaysOn((prev) => {
          const next = { ...prev };
          if (!status || status.state === 'not_configured') delete next[t.id];
          else next[t.id] = status;
          return next;
        });
      })
      .catch((e: Error) => setError(`Could not refresh always-on status for ${machineName(t)}: ${reason(e, 'no answer')}.`))
      .finally(() => setCardBusy(t.id, ''));
  };

  const turnOffAlwaysOn = (t: SshTarget, ao: AlwaysOnStatus) => setConfirm({
    title: `Turn off always-on Remote on ${machineName(t)}?`,
    body: ao.installed_by_noyce
      ? `This revokes Remote access for ${machineName(t)}, signs out its headless daemon, stops and removes the background service, and removes the Noyce binary that Noyce installed there. Your repositories, worktrees and chats stay untouched.`
      : `This revokes Remote access for ${machineName(t)}, signs out its headless daemon, and stops and removes the background service. Your existing Noyce install, repositories and chats stay untouched.`,
    action: 'Turn off',
    run: () => {
      setError('');
      setCardBusy(t.id, 'Turning off...');
      void source.command({ type: 'ssh_always_on_teardown', target_id: t.id, confirmed: true }, 'ssh_always_on_teardown', 60000)
        .then(() => {
          setAlwaysOn((prev) => { const next = { ...prev }; delete next[t.id]; return next; });
          setOutput(`Turned off always-on Remote on ${machineName(t)}.`);
        })
        .catch((e: Error) => setError(`Could not turn off always-on Remote on ${machineName(t)}: ${reason(e, 'no answer')}.`))
        .finally(() => setCardBusy(t.id, ''));
    },
  });

  const missing = draftProblem(draft);
  const editMissing = editing ? draftProblem(editing.draft) : '';
  const portsValid = [localPort, remotePort].every((v) => /^\d+$/.test(v) && Number(v) >= 1 && Number(v) <= 65535);

  return (
    <>
      {error && <p className="error" role="alert">{error}</p>}
      {targets === null && <SkRows n={2} />}
      {targets?.length === 0 && <EmptyState size="inline" title="No SSH machines yet." reason="Add one below; Noyce connects with your own SSH config, keys and ssh-agent." />}
      {(targets || []).map((t) => {
        const c = checks[t.id];
        const ao = alwaysOn[t.id];
        const aoActive = ao && ao.state !== 'not_configured';
        const aoBusy = alwaysOnBusy[t.id] || '';
        const busy = testing.includes(t.id);
        const found = c?.agents.map((a) => REMOTE_AGENTS.find((r) => r.cli === a.id)?.name || a.id) || [];
        return (
          <div key={t.id} className="dev-card ssh-card" aria-label={machineName(t)} role="group">
            <div className="dev-item">
              <Icon name="server" size={16} />
              <span className="grow">
                <strong>{machineName(t)}</strong><br />
                <span className="faint small">{t.name ? `${targetLabel(t)} · ` : ''}{c?.folder || t.cwd}</span><br />
                <span className="small">{busy ? <span className="machine-state" data-state="testing"><Icon name="refresh" size={13} />Testing</span> : <MachineState status={machineStatus(c)} checkedAt={c?.checked_at} />}</span>
              </span>
              <button type="button" className="btn sm outline" disabled={busy} onClick={() => test(t.id)}>{busy ? 'Testing...' : 'Test'}</button>
              <button type="button" className="icon-btn" aria-label={`Edit ${machineName(t)}`} title="Edit machine" aria-expanded={editing?.id === t.id} onClick={() => (editing?.id === t.id ? setEditing(null) : startEdit(t))}><Icon name="pencil" size={15} /></button>
              <button type="button" className="icon-btn danger" aria-label={`Remove ${machineName(t)}`} title="Remove machine" onClick={() => remove(t)}><Icon name="trash" size={15} /></button>
            </div>
            {editing?.id === t.id && (
              <form className="ov-form" aria-label={`Edit ${machineName(t)}`} onSubmit={(e) => { e.preventDefault(); if (!editMissing) void saveEdit(); }}>
                <TargetFields uid={`${uid}-edit`} draft={editing.draft} onChange={(d) => setEditing({ id: t.id, draft: d })} />
                <div className="ov-actions">
                  <button type="submit" className="btn sm primary" disabled={Boolean(editMissing) || actions.busy('edit')} aria-describedby={editMissing ? `${uid}-edit-hint` : undefined}>{actions.busy('edit') ? 'Saving...' : 'Save'}</button>
                  <button type="button" className="btn sm outline" onClick={() => setEditing(null)}>Cancel</button>
                </div>
                {editMissing && <p className="ov-field-hint" id={`${uid}-edit-hint`}>{editMissing}</p>}
              </form>
            )}
            {!c && !busy && <p className="dev-note">Not tested yet. Press Test to check the connection and what is installed there.</p>}
            {(c || aoActive) && (
              <dl className="ssh-facts">
                {c?.reachable && <>
                  <dt>Agents</dt>
                  <dd>{c.setup ? <MachineAgents machine={machineName(t)} rows={c.setup} onRun={(line, installs) => { openTerminal(t.id, line); if (installs) setInstalled(t.id); }} /> : found.length ? found.join(', ') : 'None found. Install Claude Code or Codex there, then press Test.'}</dd>
                  <dt>tmux</dt>
                  <dd>{c.tmux ? 'Found: agents keep running after a disconnect' : 'Not found: agents stop when the connection closes'}</dd>
                  <dt>Folder</dt>
                  <dd>{!c.folder_exists ? 'Not found on that machine. Create it there or add the target again with the right folder.' : c.git_repo ? 'Found, git repository' : 'Found, not a git repository (no worktrees or changes)'}</dd>
                </>}
                {aoActive && <>
                  <dt>Always on</dt>
                  <dd><AlwaysOnSummary status={ao} /></dd>
                </>}
              </dl>
            )}
            {c?.error && <p className="dev-note ssh-error" role="alert">{c.error}</p>}
            {ao?.state === 'awaiting_sign_in' && ao.sign_in_url && (
              <form className="always-on-signin" aria-label={`Sign in on ${machineName(t)}`} onSubmit={(e) => { e.preventDefault(); finishAlwaysOnSignIn(t); }}>
                <p className="dev-note">
                  Open the sign-in link in your browser, sign in, and paste the one-time code the page shows within 5 minutes.
                  This machine gets its own session; this computer&apos;s sign-in is never copied.
                </p>
                <div className="ov-actions">
                  <button type="button" className="btn sm primary" onClick={() => window.open(ao.sign_in_url || '', '_blank', 'noopener')}><Icon name="external" size={14} /> Open sign-in link</button>
                  <CopyButton text={ao.sign_in_url} label="Copy sign-in link" />
                </div>
                <div className="always-on-code-row">
                  <input
                    type="text"
                    value={signInCodes[t.id] || ''}
                    onChange={(e) => setSignInCodes((prev) => ({ ...prev, [t.id]: e.target.value }))}
                    placeholder="Paste one-time code"
                    aria-label={`One-time sign-in code for ${machineName(t)}`}
                    autoComplete="off"
                    autoCapitalize="off"
                    spellCheck={false}
                    disabled={Boolean(aoBusy)}
                  />
                  <button type="submit" className="btn sm primary" disabled={Boolean(aoBusy) || !(signInCodes[t.id] || '').trim()}>{aoBusy || 'Finish sign-in'}</button>
                </div>
                {signInErrors[t.id] && <p className="error small" role="alert">{signInErrors[t.id]}</p>}
              </form>
            )}
            <div className="ov-actions">
              {(!aoActive || ao.state === 'stopped' || ao.state === 'error') && (
                <button type="button" className="btn sm primary" disabled={Boolean(aoBusy) || busy} onClick={() => openAlwaysOnPlan(t)}>
                  <Icon name="phone" size={14} /> {aoBusy || 'Always on from your phone'}
                </button>
              )}
              {aoActive && (
                <>
                  <button type="button" className="btn sm outline icon-only" aria-label="Refresh status" title={aoBusy === 'Checking status...' ? 'Checking...' : 'Refresh status'} disabled={Boolean(aoBusy)} onClick={() => refreshAlwaysOnStatus(t)}>
                    <Icon name="refresh" size={14} />
                  </button>
                  <button type="button" className="btn sm outline" disabled={Boolean(aoBusy)} onClick={() => turnOffAlwaysOn(t, ao)}>
                    {aoBusy === 'Turning off...' ? 'Turning off...' : 'Turn off'}
                  </button>
                </>
              )}
              <button type="button" className="btn sm outline" aria-expanded={term?.id === t.id} onClick={() => openTerminal(t.id)}><Icon name="terminal" size={14} /> Terminal</button>
              {c?.reachable && <button type="button" className="btn sm outline" aria-expanded={open?.id === t.id && open.kind === 'agents'} onClick={() => showList(t.id, 'agents')}>Running agents</button>}
              {c?.reachable && c.git_repo && <button type="button" className="btn sm outline" aria-expanded={open?.id === t.id && open.kind === 'worktrees'} onClick={() => showList(t.id, 'worktrees')}>Worktrees</button>}
            </div>
            {termNote?.id === t.id && <p className="dev-note" role="status">{termNote.text}</p>}
            {term?.id === t.id && (
              <div className="machine-terminal" aria-label={`Terminal on ${machineName(t)}`}>
                <p className="dev-note">A full shell on {machineName(t)}, starting in <code>{t.cwd || '~'}</code>. Hiding it keeps it running, so you can come back to it. End shell closes it.</p>
                <XTermView source={source} terminalId={term.terminalId} />
                <div className="ov-actions">
                  <button type="button" className="btn sm outline" onClick={() => setTerm(null)}>Hide terminal</button>
                  <button type="button" className="btn sm outline" onClick={() => closeTerminal(t.id)}>End shell</button>
                </div>
              </div>
            )}
            {open?.id === t.id && (
              <div className="ssh-list" aria-label={open.kind === 'agents' ? 'Agents running on this host' : 'Worktrees on this host'}>
                {listNote && <p className="dev-note">{listNote}</p>}
                {open.kind === 'agents' && agents === null && <SkRows n={1} icon={false} />}
                {open.kind === 'agents' && agents?.length === 0 && !listNote && <EmptyState size="inline" title="No Noyce agents are running there." />}
                {open.kind === 'agents' && agents?.filter((a) => a.known).map((a) => (
                  <div key={a.name} className="dev-item">
                    <span className="grow small">{a.title || a.name}<span className="faint">{a.attached ? ' (connected)' : ' (detached)'}</span></span>
                    {!a.attached && <button type="button" className="btn sm outline" onClick={() => reattach(a)}>Reattach</button>}
                    <button type="button" className="btn sm outline" onClick={() => endAgent(a, t)}>End</button>
                  </div>
                ))}
                {open.kind === 'agents' && (agents || []).some((a) => !a.known) && (
                  <p className="dev-note">{(agents || []).filter((a) => !a.known).length} more Noyce sessions there belong to no chat on this computer. To stop one, run <code>tmux kill-session -t NAME</code> on that machine: {(agents || []).filter((a) => !a.known).map((a) => a.name).join(', ')}.</p>
                )}
                {open.kind === 'worktrees' && worktrees === null && <SkRows n={1} icon={false} />}
                {open.kind === 'worktrees' && worktrees?.filter((w) => !w.main).length === 0 && !listNote && <EmptyState size="inline" title="No worktrees besides the main folder." />}
                {open.kind === 'worktrees' && worktrees?.filter((w) => !w.main).map((w) => (
                  <div key={w.path} className="dev-item">
                    <span className="grow small" title={w.path}>{w.branch || 'detached'}<br /><span className="faint">{w.path}</span></span>
                    <button type="button" className="icon-btn danger" aria-label={`Remove worktree ${w.branch || w.path}`} title="Remove worktree" onClick={() => setConfirm({ title: 'Remove this worktree?', body: `This deletes the folder ${w.path} on ${targetLabel(t)}.${w.branch ? ` The branch ${w.branch} stays, so its commits are kept.` : ''}`, action: 'Remove worktree', run: () => removeWorktree(w, t) })}><Icon name="trash" size={15} /></button>
                  </div>
                ))}
              </div>
            )}
          </div>
        );
      })}

      <form className="ov-form ov-form-sep" aria-label="Add SSH machine" onSubmit={(e) => { e.preventDefault(); if (!missing) void add(); }}>
        <p className="ov-subhead">Add a machine</p>
        <SectionHelp doc="remote-ssh" topic="setting up SSH">The machine needs your SSH key first. New to SSH? The guide walks through making a key and copying it there.</SectionHelp>
        <TargetFields uid={uid} draft={draft} onChange={setDraft} />
        <div className="ov-actions">
          <button type="submit" className="btn sm primary" disabled={Boolean(missing) || actions.busy('add')} aria-describedby={missing ? `${uid}-hint` : undefined}>{actions.busy('add') ? 'Adding...' : 'Add and test'}</button>
        </div>
        {missing && <p className="ov-field-hint" id={`${uid}-hint`}>{missing}</p>}
      </form>

      {targets && targets.length > 0 && (
        <form className="ov-form ov-form-sep" aria-label="Forward a port" onSubmit={(e) => { e.preventDefault(); if (forwardTarget && portsValid) forward(); }}>
          <p className="ov-subhead">Forward a port</p>
          <p className="ov-field-hint">Open a dev server running on the remote machine at localhost on this computer.</p>
          <div className="ov-field">
            <label className="ov-field-label" htmlFor={`${uid}-target`}>Machine</label>
            <Select id={`${uid}-target`} aria-label="Machine" value={forwardTarget} onValueChange={setForwardTarget}>
              {targets.map((t) => <SelectOption key={t.id} value={t.id}>{machineName(t)}</SelectOption>)}
            </Select>
          </div>
          <div className="ov-field-pair">
            <div className="ov-field">
              <label className="ov-field-label" htmlFor={`${uid}-rport`}>Port there</label>
              <input id={`${uid}-rport`} type="number" min={1} max={65535} value={remotePort} onChange={(e) => setRemotePort(e.target.value)} />
            </div>
            <div className="ov-field">
              <label className="ov-field-label" htmlFor={`${uid}-lport`}>Port here</label>
              <input id={`${uid}-lport`} type="number" min={1024} max={65535} value={localPort} onChange={(e) => setLocalPort(e.target.value)} />
            </div>
          </div>
          <div className="ov-actions">
            <button type="submit" className="btn sm outline" disabled={!forwardTarget || !portsValid}>Forward port</button>
          </div>
          {!portsValid && <p className="ov-field-hint">Ports are numbers from 1 to 65535; the port here must be 1024 or higher.</p>}
        </form>
      )}
      {tunnels.map((tun) => (
        <div key={tun.id} className="dev-item">
          <span className="grow small">localhost:{tun.local_port} to {tun.host}:{tun.remote_port} ({tun.status === 'active' ? 'open' : 'closed'})</span>
          <button type="button" className="icon-btn" aria-label={`Close localhost:${tun.local_port}`} title="Close" onClick={() => { void closeTunnel(tun.id); }}><Icon name="close" size={15} /></button>
        </div>
      ))}
      <Toast of={toast} />
      {alwaysOnModal && (
        <Confirm
          title={`Set up always-on Remote on ${machineName(alwaysOnModal.target)}?`}
          body={`Noyce will run these steps over SSH on ${targetLabel(alwaysOnModal.target)}. No network port is opened; the daemon listens on 127.0.0.1 only and your phone connects through the encrypted relay.`}
          action="Set up always-on"
          busyAction="Setting up..."
          tone="primary"
          onCancel={() => setAlwaysOnModal(null)}
          onConfirm={() => runAlwaysOnSetup(alwaysOnModal)}
        >
          <ol className="always-on-steps">
            {alwaysOnModal.plan.steps.map((step) => (
              <li key={step.id}>
                <strong>{step.title}</strong>
                <span className="faint small">{step.detail}</span>
              </li>
            ))}
            {alwaysOnModal.syncSignIns && !alwaysOnModal.plan.steps.some((s) => s.id === 'sign_in_sync') && (
              <li key="sign_in_sync">
                <strong>Turn on agent sign-in sync</strong>
                <span className="faint small">Enable sign-in sync for this machine so your chosen coding agents stay signed in there (backups are written before replacing any sign-in file).</span>
              </li>
            )}
          </ol>
          {alwaysOnModal.plan.service_note && <p className="dev-note">{alwaysOnModal.plan.service_note}</p>}
          {!alwaysOnModal.plan.already_signed_in && (
            <div className="always-on-provider">
              <span className="small faint">Sign-in provider for the one-time code:</span>
              <div className="ov-seg" role="group" aria-label="Sign-in provider">
                <button type="button" className="dev-tab" aria-pressed={alwaysOnModal.provider === 'github'} onClick={() => setAlwaysOnModal({ ...alwaysOnModal, provider: 'github' })}>GitHub</button>
                <button type="button" className="dev-tab" aria-pressed={alwaysOnModal.provider === 'google'} onClick={() => setAlwaysOnModal({ ...alwaysOnModal, provider: 'google' })}>Google</button>
              </div>
            </div>
          )}
          {alwaysOnModal.signInSync && !alwaysOnModal.signInSync.read_only && !alwaysOnModal.signInSync.machine_on && (
            <label className="always-on-sync-opt">
              <input
                type="checkbox"
                className="control-check"
                checked={alwaysOnModal.syncSignIns}
                onChange={(e) => setAlwaysOnModal({ ...alwaysOnModal, syncSignIns: e.target.checked })}
              />
              <span>
                <strong>Also sync my agent sign-ins to this machine</strong>
                <span className="faint small">Copies your chosen agent sign-ins over SSH and keeps renewals in sync. Claude Code stays off by default because its single-use refresh tokens can sign out both machines; run claude auth login on each machine instead.</span>
              </span>
            </label>
          )}
        </Confirm>
      )}
      {confirm && <Confirm title={confirm.title} body={confirm.body} action={confirm.action} onCancel={() => setConfirm(null)} onConfirm={() => { const go = confirm.run; setConfirm(null); go(); }} />}
    </>
  );
}
