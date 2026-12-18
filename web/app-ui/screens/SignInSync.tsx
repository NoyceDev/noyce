// Settings > Machines > Sign-in sync: keeps each chosen agent's sign-in the same on your machines.
// The desktop does the work (crates/daemon/src/credential_sync.rs); this shows it and changes it,
// on the desktop or, for a VM, on the host picked over Remote.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { loadMachines, machineName, type SshTarget } from '../data/machines';
import { Group, Row, Switch } from './Settings';

type Agent = { id: string; name: string; on: boolean; available: boolean; note?: string | null };
type Host = { id: string; name: string; items: string[]; approved: boolean; fingerprint: string };
type View = {
  enabled: boolean;
  /** Asked from a phone or browser for a computer with a screen: shown, not changed. */
  read_only: boolean;
  /** Turned off, but this machine's key is still listed in the account. */
  withdrawing: boolean;
  /** This machine's own code, once it is listed in the account. */
  fingerprint?: string | null;
  agents: Agent[];
  hosts: Host[];
  /** SSH machines turned on, and ones turned off because their address changed (`on` false). */
  machines: { target_id: string; on?: boolean; note?: string | null }[];
  /** WSL distros on this computer that hold a project or an agent, and the ones turned on. */
  distros?: { name: string; on: boolean; note?: string | null }[];
  account_note?: string | null;
};

const POLL_MS = 20000;

/** `host` names the computer the phone or website is connected to; the desktop leaves it out. */
export function SignInSync({ source, host }: { source: Source; host?: string }) {
  const [view, setView] = useState<View | null>(null);
  const [targets, setTargets] = useState<SshTarget[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  // A background read and a change can both be in flight: only the newest answer shows, so an
  // older one landing last never flips a switch back.
  const latest = useRef(0);
  // A change in flight (up to 15 s for a machine or distro): the background read skips its turn,
  // or its answer would make the change's own answer, or its error, look stale and be dropped.
  const changing = useRef(false);
  const send = useCallback(async (change: Record<string, unknown> = {}) => {
    // A background refresh leaves the switches usable.
    const acting = Object.keys(change).length > 0;
    if (!acting && changing.current) return;
    const mine = ++latest.current;
    if (acting) { changing.current = true; setBusy(true); }
    try {
      const next = await source.command({ type: 'credential_sync', ...change }, 'credential_sync', 15000) as unknown as View;
      if (mine !== latest.current) return;
      setView(next);
      setError('');
    } catch (e) {
      if (mine !== latest.current) return;
      setError(e instanceof Error && e.message ? e.message : 'Noyce did not answer. Try again.');
    } finally {
      if (acting) { changing.current = false; setBusy(false); }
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
  const distros = view.distros ?? [];
  const locked = busy || view.read_only;
  return (
    <>
      <Group title={title}>
        <Row
          title="Keep agent sign-ins the same on my machines"
          desc={<>Copies the sign-ins you pick to the machines you approve, so each agent stays signed in everywhere and a renewed sign-in reaches the others. Between computers and VMs that run Noyce, they travel through your account end-to-end encrypted: the account stores only ciphertext it cannot open. SSH machines and WSL distros get them from this computer. Turning this on is your request for Noyce to write those agents&apos; sign-in files here and on the machines you turn on; the first file it replaces is kept beside it as <code>.noyce-backup</code>. If a provider allows one active copy of a sign-in, using it on two machines at once can sign one of them out.</>}
        >
          <Switch label="Keep agent sign-ins the same on my machines" disabled={locked} on={view.enabled} onChange={(on) => void send({ action: 'set', enabled: on })} />
        </Row>
        {view.read_only && <p className="set-desc">Sign-in sync on a computer is changed in Noyce on that computer.</p>}
        {!view.enabled && view.withdrawing && <p className="set-desc">Turning off: this machine&apos;s key stays listed in your account until Noyce reaches it again.</p>}
        {view.enabled && <p className="set-desc">{view.fingerprint ? <>This machine&apos;s code: <code>{view.fingerprint}</code></> : 'This machine gets its code after its first sync with your account.'}</p>}
        {view.enabled && view.agents.map((a) => (
          <Row key={a.id} title={a.name} desc={a.note || (a.on ? 'Waiting for the next sync.' : 'Not synced.')}>
            <Switch label={`Sync the ${a.name} sign-in`} disabled={locked || (!a.available && !a.on)} on={a.on} onChange={(on) => void send({ action: 'set', items: on ? [...chosen, a.id] : chosen.filter((id) => id !== a.id) })} />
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
              : `Its code here: ${h.fingerprint}. Approve only if ${h.name} shows exactly this code as its own, then approve this machine there after checking this machine's code the same way. Wants ${names(h.items)}.`}>
              <button type="button" className={h.approved ? 'btn outline sm' : 'btn primary sm'} disabled={locked} onClick={() => void send(h.approved ? { action: 'forget', host_id: h.id } : { action: 'approve', host_id: h.id, fingerprint: h.fingerprint })}>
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
              <Switch label={`Sync sign-ins to ${machineName(t)}`} disabled={locked} on={machine(t.id)?.on !== false && Boolean(machine(t.id))} onChange={(on) => void send({ action: 'machine', target_id: t.id, on })} />
            </Row>
          ))}
        </Group>
      )}
      {view.enabled && distros.length > 0 && (
        <Group title="WSL distros">
          {distros.map((d) => (
            <Row key={d.name} title={d.name} desc={d.note || 'Gets the sign-ins from this computer through WSL, and sends back the ones its agents renew. Synced only while the distro runs.'}>
              <Switch label={`Sync sign-ins to ${d.name}`} disabled={locked} on={d.on} onChange={(on) => void send({ action: 'distro', distro: d.name, on })} />
            </Row>
          ))}
        </Group>
      )}
    </>
  );
}
