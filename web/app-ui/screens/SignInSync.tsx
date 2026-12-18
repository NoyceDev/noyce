// Settings > Machines > Sign-in sync: keeps each chosen agent's sign-in the same on your machines.
// The desktop does the work (crates/daemon/src/credential_sync.rs); this shows it and changes it,
// on the desktop or, for a VM, on the host picked over Remote.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { loadMachines, machineName, type SshTarget } from '../data/machines';
import { Group, Row, Switch } from './Settings';

type Agent = { id: string; name: string; on: boolean; note?: string | null };
type Host = { id: string; name: string; items: string[]; approved: boolean; code?: string | null };
type View = {
  enabled: boolean;
  agents: Agent[];
  hosts: Host[];
  machines: { target_id: string; note?: string | null }[];
  account_note?: string | null;
};

const POLL_MS = 20000;

/** `host` names the computer the phone or website is connected to; the desktop leaves it out. */
export function SignInSync({ source, host }: { source: Source; host?: string }) {
  const [view, setView] = useState<View | null>(null);
  const [targets, setTargets] = useState<SshTarget[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const send = useCallback(async (change: Record<string, unknown> = {}) => {
    // A background refresh leaves the switches usable.
    const acting = Object.keys(change).length > 0;
    if (acting) setBusy(true);
    try {
      setView(await source.command({ type: 'credential_sync', ...change }, 'credential_sync', 15000) as unknown as View);
      setError('');
    } catch (e) {
      setError(e instanceof Error && e.message ? e.message : 'Noyce did not answer. Try again.');
    } finally {
      if (acting) setBusy(false);
    }
  }, [source]);

  useEffect(() => {
    void send();
    loadMachines(source).then((m) => setTargets(m.targets), () => setTargets([]));
    const timer = setInterval(() => void send(), POLL_MS);
    return () => clearInterval(timer);
  }, [source, send]);

  const title = host ? `Sign-in sync on ${host}` : 'Sign-in sync';
  if (!view) {
    return error ? <Group title={title}><p className="set-desc" role="alert">{error}</p></Group> : null;
  }
  const names = (ids: string[]) => view.agents.filter((a) => ids.includes(a.id)).map((a) => a.name).join(', ') || 'nothing yet';
  const chosen = view.agents.filter((a) => a.on).map((a) => a.id);
  const machine = (id: string) => view.machines.find((m) => m.target_id === id);
  return (
    <>
      <Group title={title}>
        <Row
          title="Keep agent sign-ins the same on my machines"
          desc={<>Copies the sign-ins you pick to the machines you approve, so each agent stays signed in everywhere and a renewed sign-in reaches the others. Between computers and VMs that run Noyce, they travel through your account end-to-end encrypted: the account stores only ciphertext it cannot open. SSH machines get them from this computer over SSH. Turning this on is your request for Noyce to write those agents&apos; sign-in files here and on the machines you turn on; each file it replaces is kept beside it as <code>.noyce-backup</code>.</>}
        >
          <Switch label="Keep agent sign-ins the same on my machines" disabled={busy} on={view.enabled} onChange={(on) => void send({ action: 'set', enabled: on })} />
        </Row>
        {view.enabled && view.agents.map((a) => (
          <Row key={a.id} title={a.name} desc={a.note || (a.on ? 'Waiting for the next sync.' : 'Not synced.')}>
            <Switch label={`Sync the ${a.name} sign-in`} disabled={busy} on={a.on} onChange={(on) => void send({ action: 'set', items: on ? [...chosen, a.id] : chosen.filter((id) => id !== a.id) })} />
          </Row>
        ))}
        {view.enabled && view.account_note && <p className="set-desc">{view.account_note}</p>}
        {error && <p className="error" role="alert">{error}</p>}
      </Group>
      {view.enabled && (
        <Group title="Noyce hosts on your account">
          {view.hosts.length === 0 && <p className="set-desc">Turn on sign-in sync in Settings &gt; Machines on your other computers and VMs; they appear here to approve.</p>}
          {view.hosts.map((h) => (
            <Row key={h.id} title={h.name} desc={h.approved
              ? `Approved. Syncs ${names(h.items)}.`
              : `Code ${h.code ?? 'unavailable'}. Approve only if ${h.name} shows the same code for this machine, and approve this machine there too. Wants ${names(h.items)}.`}>
              <button type="button" className={h.approved ? 'btn outline sm' : 'btn primary sm'} disabled={busy || (!h.approved && !h.code)} onClick={() => void send({ action: h.approved ? 'forget' : 'approve', host_id: h.id })}>
                {h.approved ? 'Stop syncing' : 'Approve'}
              </button>
            </Row>
          ))}
        </Group>
      )}
      {view.enabled && targets.length > 0 && (
        <Group title="SSH machines">
          {targets.map((t) => (
            <Row key={t.id} title={machineName(t)} desc={machine(t.id)?.note || 'Gets the sign-ins from this computer over SSH, and sends back the ones its agents renew.'}>
              <Switch label={`Sync sign-ins to ${machineName(t)}`} disabled={busy} on={Boolean(machine(t.id))} onChange={(on) => void send({ action: 'machine', target_id: t.id, on })} />
            </Row>
          ))}
        </Group>
      )}
    </>
  );
}
