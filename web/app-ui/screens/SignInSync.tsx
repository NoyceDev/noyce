// Settings > Machines > Sign-in sync: keeps each chosen agent's sign-in the same on your machines.
// The desktop does the work (crates/daemon/src/credential_sync.rs); this shows it and changes it,
// on the desktop or, for a VM, on the host picked over Remote.
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { CommandError, type Source } from '../data/source';
import { loadMachines, machineName, type SshTarget } from '../data/machines';
import { Group, Row, Switch } from './Settings';
import { SkSettings } from '../ui/Skeleton';

type Agent = { id: string; name: string; on: boolean; available: boolean; note?: string | null };
/** Another host on the account. It carries no code: the person types the one that host shows. */
type Host = { id: string; name: string; items: string[]; approved: boolean; since?: string; same_name?: boolean };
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
/** After a change the desktop syncs with the account in the background: read again soon after, so
 * this machine's code and the account's note show without waiting for the next poll. */
const AFTER_CHANGE_MS = [2000, 6000];
/** What a desktop from before sign-in sync answers. */
const UNSUPPORTED = 'Unsupported remote command';

/** A host's code: 20 hex digits, read in groups of four. Paste, spaces, dashes and capitals are fine. */
const CODE_DIGITS = 20;
const codeDigits = (text: string) => text.toLowerCase().replace(/[^0-9a-f]/g, '').slice(0, CODE_DIGITS);
const grouped = (digits: string) => digits.replace(/(.{4})(?=.)/g, '$1 ');

function listed(since?: string) {
  const at = since ? new Date(since) : null;
  return at && !Number.isNaN(at.getTime()) ? `Added ${at.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}. ` : '';
}

/** Approving a host takes the code that host shows as its own, typed here; the desktop compares it. */
function ApproveHost({ source, host, locked, onApproved }: { source: Source; host: Host; locked: boolean; onApproved: () => void }) {
  const [code, setCode] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const id = `pair-code-${host.id}`;
  const complete = code.length === CODE_DIGITS;
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!complete || busy || locked) return;
    setBusy(true);
    setError('');
    try {
      await source.command({ type: 'credential_sync', action: 'approve', host_id: host.id, code }, 'credential_sync', 15000);
      onApproved();
    } catch (e) {
      setError(e instanceof Error && e.message ? e.message : 'Noyce did not answer. Try again.');
      field.current?.focus();
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="pair-form" noValidate onSubmit={(e) => void submit(e)}>
      <input
        ref={field} id={id} className="pair-code" value={grouped(code)} readOnly={busy} disabled={locked}
        onChange={(e) => { setCode(codeDigits(e.target.value)); setError(''); }}
        aria-label={`Code shown on ${host.name}`} aria-invalid={Boolean(error)} aria-describedby={error ? `${id}-error` : undefined}
        placeholder="0000 0000 0000 0000 0000" autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false}
      />
      <button type="submit" className="btn primary sm" disabled={locked || busy || !complete}>{busy ? 'Approving...' : 'Approve'}</button>
      {error && <p id={`${id}-error`} className="error small pair-error" role="alert">{error}</p>}
    </form>
  );
}

/** `host` names the computer the phone or website is connected to; the desktop leaves it out. */
export function SignInSync({ source, host }: { source: Source; host?: string }) {
  const [view, setView] = useState<View | null>(null);
  const [targets, setTargets] = useState<SshTarget[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  // A desktop too old for sign-in sync: said once, and not asked again.
  const [unsupported, setUnsupported] = useState(false);
  const followUps = useRef<number[]>([]);

  // A background read and a change can both be in flight: only the newest answer shows, so an
  // older one landing last never flips a switch back.
  const latest = useRef(0);
  // A change in flight (up to 15 s for a machine or distro): the background read skips its turn,
  // or its answer would make the change's own answer, or its error, look stale and be dropped.
  const changing = useRef(false);
  // A change's error stays until the next change: a background read replaces or clears only its own.
  const changeFailed = useRef(false);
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
      if (acting || !changeFailed.current) { setError(''); changeFailed.current = false; }
      if (acting) {
        followUps.current.forEach((t) => window.clearTimeout(t));
        followUps.current = AFTER_CHANGE_MS.map((ms) => window.setTimeout(() => void send(), ms));
      }
    } catch (e) {
      if (mine !== latest.current) return;
      if (e instanceof CommandError && e.message === UNSUPPORTED) { setUnsupported(true); return; }
      if (!acting && changeFailed.current) return;
      changeFailed.current = acting;
      setError(e instanceof Error && e.message ? e.message : 'Noyce did not answer. Try again.');
    } finally {
      if (acting) { changing.current = false; setBusy(false); }
    }
  }, [source]);

  useEffect(() => {
    if (unsupported) return undefined;
    void send();
    loadMachines(source).then((m) => setTargets(m.targets), () => setTargets([]));
    const timer = setInterval(() => void send(), POLL_MS);
    return () => { clearInterval(timer); followUps.current.forEach((t) => window.clearTimeout(t)); };
  }, [source, send, unsupported]);

  const title = host ? `Sign-in sync on ${host}` : 'Sign-in sync';
  if (unsupported) {
    return <Group title={title}><p className="set-desc">{host ?? 'This desktop'} runs a Noyce from before sign-in sync. Update Noyce there to see and change it from here.</p></Group>;
  }
  if (!view) {
    // The same place the setting will take, so nothing below it jumps when it arrives.
    return error
      ? <Group title={title}><p className="set-desc" role="alert">{error}</p></Group>
      : <section className="set-group"><h2>{title}</h2><SkSettings rows={1} /></section>;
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
        {view.enabled && (
          <Row
            title="This machine's code"
            desc={view.fingerprint
              ? <>Type it on your other computers and VMs to approve this machine there. On a machine without a screen, run <code>noyce sign-in-code</code>.</>
              : 'This machine gets its code after its first sync with your account.'}
          >
            {view.fingerprint && <code className="pair-own">{view.fingerprint}</code>}
          </Row>
        )}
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
          {view.hosts.map((h) => (h.approved ? (
            <Row key={h.id} title={h.name} desc={`Approved. Syncs ${names(h.items)}.`}>
              <button type="button" className="btn outline sm" disabled={locked} onClick={() => void send({ action: 'forget', host_id: h.id })}>Stop syncing</button>
            </Row>
          ) : (
            <Row key={h.id} title={h.name} desc={<>
              {listed(h.since)}Wants {names(h.items)}. To approve it, type the code {h.name} shows as its own under Settings &gt; Machines &gt; Sign-in sync, or by running <code>noyce sign-in-code</code> on a machine without a screen.
              {h.same_name && <span className="pair-warn"> Another host on your account has this name. Only the code on the machine itself tells them apart.</span>}
            </>}>
              <ApproveHost source={source} host={h} locked={locked} onApproved={() => void send()} />
            </Row>
          )))}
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
