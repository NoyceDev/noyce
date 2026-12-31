// Settings > Jake > Computers and phones: the devices that have his key. A new one shows a code;
// a device that has him lets it in with that code and one yes. The rules are the computer's
// (crates/daemon/src/jake/devices.rs); a phone keeps its own key (data/jake-devices.ts). A
// removal first shows every device that stays, as this device itself knows it, and asks.
import { useCallback, useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { jakeDevices, type JakeConfirm, type JakeDevice, type JakeDevicesView, type JakeRenamed } from '../data/jake-devices';
import type { Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { Icon } from '../ui/Icon';
import { LostDevice } from './LostDevice';
import { Group, Row } from './Settings';

type Asked = { title: string; body: string; action: string; danger?: boolean; typed?: string; op: string; more?: Record<string, unknown> };
type Code = { title: string; code: string };
/** A removal the person is asked about: the devices that stay, and the ones they said are not theirs. */
export type Leaving = { confirm: JakeConfirm; out: string[]; again?: string };
/** The question as it starts. One that was reported lost is not ticked: it stays only when the person says so. */
export const leavingFrom = (next?: { confirm?: JakeConfirm; again?: string } | null): Leaving | null => (next?.confirm
  ? { confirm: next.confirm, out: (next.confirm.lost ?? []).filter((id) => id !== next.confirm!.me && id !== next.confirm!.by), again: next.again } : null);
const CONFIRM = 'start over';
export const KINDS: Record<string, string> = { computer: 'Computer', phone: 'Phone', browser: 'Browser' };
// What a removal does not do. The step that does all of it is right below the list (LostDevice.tsx).
const ONLY_JAKE = 'This removed it from Jake only: its sign-in to your Noyce account, Remote and connected services are separate. If you lost it, use Remove a device everywhere.';
const NOT_YOU = 'If that was not you, look at Computers and phones on a second device first, and remove there what is not yours.';
const FROM_SITE = 'This page comes from noyce.dev, so a phone or browser trusts that site with Jake. A computer with Noyce installed does not.';
/** A time this device keeps, in seconds since 1970, in the person's own time. */
const when = (seconds: number) => new Date(seconds * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const listedAs = (it?: JakeRenamed | null) => (it ? ` The list in your account calls it "${it.name}" since ${when(it.since)}.` : '');
const TITLE = 'Computers and phones';
export const failed = (error: unknown) => (error instanceof Error && error.message ? error.message : 'Noyce did not answer. Try again.');

/** How long a code still holds, in words. */
export function holds(until: string | undefined, now: number) {
  const left = Math.ceil((Date.parse(until ?? '') - now) / 60_000);
  return !(left > 0) ? 'It has run out. Show a new one.' : left === 1 ? 'Holds for less than a minute.' : `Holds for ${left} minutes.`;
}

/** What the list shows about where he lives (JakeComputers). */
export type JakeHomes = {
  /** The computers he can run on, in the order they take over. */
  order: string[];
  /** Another device took this computer off, and what he had here is still here. */
  takenOff?: boolean;
  about: (it: JakeDevice) => string | undefined;
  first: (it: JakeDevice) => ReactNode;
  /** Rows for computers that the list of devices does not have. */
  rest: (listed: string[]) => ReactNode;
  /** Rows under the list; `computers` is how many of the devices are computers. */
  after: (computers: number) => ReactNode;
};

export function JakeDevices({ source, computers: homes }: { source: Source; computers?: JakeHomes }) {
  const phone = source.kind === 'account';
  const [view, setView] = useState<JakeDevicesView | null>(null);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [typed, setTyped] = useState('');
  const [shown, setShown] = useState<Code | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [said, setSaid] = useState('');
  const [now, setNow] = useState(() => Date.now());
  const [recovering, setRecovering] = useState(false);
  const [leaving, setLeaving] = useState<Leaving | null>(null);
  const [lost, setLost] = useState<{ id: string; name: string } | null>(null);
  const alive = useRef(true);
  useEffect(() => () => { alive.current = false; }, []);

  const ask = useCallback(async (op: string, more: Record<string, unknown> = {}, quiet = false) => {
    if (!quiet) { setBusy(true); setError(''); }
    try {
      const next = await jakeDevices(source, op, more);
      if (!alive.current) return null;
      setView(next);
      setNow(Date.now());
      return next;
    } catch (e) {
      if (!quiet && alive.current) setError(failed(e));
      return null;
    } finally {
      if (!quiet && alive.current) setBusy(false);
    }
  }, [source]);
  useEffect(() => { void ask('look', {}, true); }, [ask]);

  const mine = phone ? view?.phone?.state : view?.state;
  const waiting = mine === 'joining' || mine === 'arriving';
  // A device that waits looks every few seconds whether it was let in.
  useEffect(() => {
    if (!waiting) return undefined;
    const timer = setInterval(() => { void ask('state', {}, true); }, 4000);
    return () => clearInterval(timer);
  }, [waiting, ask]);

  if (!view?.on) return homes ? <Group title={TITLE}>{homes.rest([])}{homes.after(0)}</Group> : null;
  const { devices = [], recovery, note, asks } = view;
  const here = phone ? 'device' : 'computer';
  const code = phone ? view.phone?.code : view.code;
  const until = phone ? view.phone?.until : view.until;
  const wrong = phone ? view.phone?.wrong : view.wrong;
  // A phone asks through the computer it is connected to, which has to read Jake itself.
  const reads = view.state === 'ready';
  const may = !phone || view.phone?.state === 'ready';
  const name = (it: JakeDevice) => (it.id === view.phone?.id ? `${it.name} (this device)` : it.me && !phone ? `${it.name} (this computer)` : it.name);
  // His computers first, in the order they take over, then what only reads him.
  const at = (it: JakeDevice) => { const n = homes?.order.indexOf(it.id) ?? -1; return n < 0 ? (it.kind === 'computer' ? 1000 : 2000) : n; };
  const listed = reads ? [...devices].sort((a, b) => at(a) - at(b)) : [];
  const where = (it: JakeDevice) => (!homes || it.kind === 'computer' ? homes?.about(it) ?? `${KINDS[it.kind] ?? 'Device'}.` : `${KINDS[it.kind] ?? 'Device'}. Reads him; he never runs on it.`);
  const codeFrom = async (title: string, op: string, more: Record<string, unknown> = {}) => {
    const next = await ask(op, more);
    if (next?.recovery_code) setShown({ title, code: next.recovery_code });
    return next;
  };
  // At a computer the code stays in what it answers until the person says that it is saved, so
  // one that was made while the account's answer was lost is shown too.
  const showing = view.recovery_code ? { title: shown?.title ?? 'Your recovery code', code: view.recovery_code } : shown;
  const confirm = async () => {
    if (!asked) return;
    const next = asked.op === 'approve' ? await ask('approve', asked.more) : await codeFrom('Your new recovery code', asked.op, asked.more);
    setSaid(next?.approved ? `${next.approved} can read Jake now.` : '');
    setAsked(null);
    setTyped('');
  };
  const gone = (name: string) => `${name} was removed from Jake's devices. Each device that stays gets the new key when it next looks. ${ONLY_JAKE}`;
  // Nothing is removed before the person has seen who stays. Pressed again while a removal is
  // not finished, it finishes that one.
  const remove = async (it: JakeDevice, keep?: { id: string; key: string }[]) => {
    const next = await codeFrom('Your recovery code has changed', 'remove', keep ? { device: it.id, keep } : { device: it.id });
    setLeaving(leavingFrom(next));
    setSaid(next?.removed ? gone(it.name) : '');
  };

  return (
    <><Group title={TITLE}>
      {reads && <div className="set-row set-desc">Only your devices can read him. Your account sees your devices and their names, which one runs him, and when and how much is written.</div>}
      {view.state === 'signed_out' && <Row title="Keep him when this computer is off" desc={`Without an account he stays here. Signed in, he is kept in your account, sealed for your devices, and another computer of yours goes on with him.${note ? ` ${note}` : ''}`} />}

      {showing && (
        <Row title={showing.title} desc="Write it down and keep it away from your devices. With it and your account, Jake comes back when every device is gone.">
          <code className="pair-own wraps" aria-label="Recovery code">{showing.code}</code>
          <button type="button" className="btn sm primary" disabled={busy} onClick={() => void ask('recovery_saved').then((next) => { if (next) setShown(null); })}>I saved it</button>
        </Row>
      )}

      {waiting && code && (
        <Row title={`Type this code on a device that has Jake`} desc={<><span role="status">{holds(until, now)}</span> There: Settings, Jake, Computers and phones, Add a device. Do not send the code to anybody.</>}>
          {view.qr && !phone && <span className="device-qr"><img src={`data:image/svg+xml;utf8,${encodeURIComponent(view.qr)}`} width={132} height={132} alt="The same code as a picture to scan" /></span>}
          <code className="pair-own" aria-label="Code for this device">{code}</code>
          <button type="button" className="btn sm" disabled={busy} onClick={() => void ask('cancel')}>Cancel</button>
        </Row>
      )}
      {waiting && wrong && <p className="set-row error small" role="alert">{wrong}</p>}
      {mine === 'arriving' && <Row title="Getting Jake's key" desc={<span role="status">From the computer that set this one up. This takes a moment.</span>} />}

      {listed.map((it) => (
        <Row key={it.id} title={name(it)} desc={<span role="status">{`${it.removing ? `${KINDS[it.kind] ?? 'Device'}. Being removed.` : where(it)}${listedAs(it.listed_as)}`}</span>}>
          {homes?.first(it)}
          {may && <button type="button" className="icon-btn danger" aria-label={`Remove ${it.name}`} title="Remove" disabled={busy} onClick={() => void remove(it)}><Icon name="trash" size={15} /></button>}
        </Row>
      ))}
      {homes?.rest(listed.map((it) => it.id))}
      {homes?.after(listed.filter((it) => it.kind === 'computer').length)}
      {view.pending && <p className="set-row set-desc" role="status">{view.pending}</p>}

      {reads && may && <AddDevice busy={busy} onFind={async (typedCode) => {
        const found = (await jakeDevices(source, 'find', { code: typedCode })).device;
        if (found) setAsked({ title: `Let ${found.name} read Jake?`, body: 'It can then read everything Jake knows and writes. Say yes only when you took this code from that device\u2019s own screen just now.', action: 'Let it read', op: 'approve', more: { code: typedCode } });
      }} />}
      {said && <p className="set-row set-desc" role="status">{said}</p>}

      {/* After a lost device: a key that this computer did not take. Only the person can say whose it is, here. */}
      {asks && (phone ? (
        <Row title={`That computer did not take a new key from ${asks.name}`} desc={<span role="status">It cannot tell whether that was you. Answer at that computer: Settings, Jake, Computers and phones.</span>} />
      ) : (
        <Row title={`${asks.name} made a new key for Jake`} desc={<span role="status">{`${asks.lost ? 'It was reported lost.' : 'A device was lost, and this computer does not know whether this one is yours.'}${asks.first_seen ? ` First seen here ${when(asks.first_seen)}.` : ' Not seen here before.'} This computer did not take the key. It keeps what it has until you answer.`}</span>}>
          <button type="button" className="btn sm primary" disabled={busy} aria-label={`Take ${asks.name} off Jake`} onClick={() => void remove({ ...asks, me: false })}>Take it off</button>
          <button type="button" className="btn sm" disabled={busy} aria-label={`That was me, with ${asks.name}`} onClick={() => setAsked({ title: `Is ${asks.name} yours, and in your hands?`, body: `${asks.lost ? 'It was reported lost. ' : ''}This computer then takes the key it made, and lets a device into Remote when ${asks.name} says yes. If you are not sure, take it off: it can be added again.`, action: 'It is mine', op: 'trust', more: { device: asks.id } })}>That was me</button>
        </Row>
      ))}

      {!asks && !waiting && !showing && mine !== 'ready' && view.state !== 'signed_out' && (phone ? (
        <Row title={mine === 'cannot' ? 'This device can no longer follow Jake' : mine === 'behind' ? 'This device does not have the newest key yet' : 'This device cannot read Jake yet'}
          desc={!view.phone?.account ? 'Sign in to your Noyce account on this device first.'
            : mine === 'cannot' ? `The next key did not reach it: it may have been removed, or Jake was started over. ${NOT_YOU} To read him here again, show a code and type it on a computer that has him.`
            : mine === 'behind' ? 'It looks again by itself. If this stays, show a code here and type it on a computer that has him.'
            : `Show a code here and type it on a computer that has him. There: Settings, Jake, Computers and phones, Add a device. ${FROM_SITE}`}>
          {view.phone?.account && <button type="button" className="btn sm outline" disabled={busy} onClick={() => void ask('join')}>Show a code</button>}
        </Row>
      ) : mine === 'none' && !view.account_has_jake ? (
        <Row title="Keep Jake in your account" desc="Sealed with a key that only your devices have, so he is there on each of them. Noyce cannot read him. A phone or browser opens him in a page that comes from noyce.dev, so it trusts that site with Jake; a computer with Noyce installed does not. This computer is the first.">
          <button type="button" className="btn sm primary" disabled={busy} onClick={() => void codeFrom('Your recovery code', 'set_up')}>Set up</button>
        </Row>
      ) : (
        <Row title={mine === 'removed' ? 'This computer was removed' : mine === 'cannot' ? 'This computer can no longer follow Jake' : 'This computer cannot read Jake yet'}
          desc={mine === 'cannot' ? `The next key did not reach it: it may have been removed, or Jake was started over. It keeps what it has. ${NOT_YOU} Ways back: a code from a device that has him, your recovery code, or Start over.`
            : mine === 'removed' ? `A device that has Jake took it off. ${NOT_YOU} Then show a code here and type it on a device that has him, or use your recovery code.`
            : 'Show a code here and type it on a device that has him. Or use your recovery code.'}>
          <button type="button" className="btn sm outline" disabled={busy} onClick={() => void ask('join')}>Show a code</button>
          <button type="button" className="btn sm" disabled={busy} aria-expanded={recovering} onClick={() => setRecovering(!recovering)}>Recovery code</button>
        </Row>
      ))}
      {homes?.takenOff && !waiting && view.asked === 'here' && (
        <Row title="What he had here" desc="His conversation, memory, lists and files are still on this computer, and no other device can read them. His sign-ins and the passwords of mail and calendar were taken off. If you did not do this, Start over goes on from this copy with a new key.">
          <button type="button" className="btn sm danger" disabled={busy} onClick={() => setAsked({ danger: true, title: 'Delete what he left here?', body: 'His conversation, memory, lists, tasks and files on this computer are deleted and do not come back. Your other devices keep what they have.', action: 'Delete it', op: 'forget' })}>Delete what he left here</button>
        </Row>
      )}
      {recovering && !phone && mine !== 'ready' && <CodeForm label="Your recovery code" action="Get Jake back" busy={busy} onCode={async (typedCode) => {
        const next = await jakeDevices(source, 'recover', { code: typedCode });
        setView(next); setRecovering(false);
      }} />}

      {reads && recovery !== 'none' && !showing && (
        <Row title="Recovery code" desc={<span role="status">{recovery === 'lost' ? 'The recovery copy in your account is not the one your devices made. Make a new code.' : recovery === 'unsaved' ? 'Your recovery code is not marked as saved. If you wrote it down, say so. If you did not see it, make a new one.' : 'With it and your account, Jake comes back when every device is gone.'}</span>}>
          {may && recovery === 'unsaved' && <button type="button" className="btn sm" disabled={busy} onClick={() => void ask('recovery_saved')}>I saved it</button>}
          {may && <button type="button" className="btn sm outline" disabled={busy} onClick={() => setAsked({ title: 'Make a new recovery code?', body: 'The one you have keeps working until the new one is shown. From then on only the new one opens Jake.', action: 'Make a new code', op: 'recovery_new' })}>New code</button>}
        </Row>
      )}

      {(view.state === 'ready' || view.account_has_jake) && view.asked === 'here' && (
        <Row title="Start over" desc="For when every device and the recovery code are gone. Deletes Jake from your account: every key, every list of his devices and everything sealed with them. Nothing on a computer is deleted. Your account and your chats stay.">
          <button type="button" className="btn sm danger" disabled={busy} onClick={() => setAsked({ danger: true, typed: CONFIRM, title: 'Delete Jake from your account?', body: `The copy of him in your account cannot be read again by any device. Each computer keeps its own copy, and this ${here} begins a new key with what it has. Every other device has to be added again. To remove only one device, use Remove next to it. Type "${CONFIRM}" to go on.`, action: 'Start over', op: 'start_over', more: { confirm: CONFIRM } })}>Start over</button>
        </Row>
      )}

      {note && view.state !== 'signed_out' && <p className="set-row set-desc" role="status">{note}</p>}
      {error && <p className="set-row error small" role="alert">{error}</p>}
      {asked && (
        <Confirm tone={asked.danger ? 'danger' : 'primary'} title={asked.title} body={asked.body} action={asked.action} disabled={Boolean(asked.typed) && typed.trim().toLowerCase() !== asked.typed}
          onCancel={() => { setAsked(null); setTyped(''); }} onConfirm={confirm}>
          {asked.typed && (
            <label className="confirm-field">Type {asked.typed} to confirm
              <input autoComplete="off" autoCapitalize="off" spellCheck={false} value={typed} onChange={(e) => setTyped(e.target.value)} />
            </label>
          )}
        </Confirm>
      )}
      {leaving && (
        <LeaveJake leaving={leaving} here={here} clears={view.asked === 'here' && leaving.confirm.device.id === view.me && leaving.confirm.staying.some((it) => it.kind === 'computer')} onChange={setLeaving} onCancel={() => setLeaving(null)} onRemove={(keep) => remove({ ...leaving.confirm.device, me: false }, keep)}
          onLost={() => { setLost({ ...leaving.confirm.device }); setLeaving(null); }} />
      )}
    </Group>
    <LostDevice source={source} start={lost} /></>
  );
}

/** The question before a device is taken off Jake. `onLost` offers the step that also signs it out. */
export function LeaveJake({ leaving, here, clears, onChange, onCancel, onRemove, onLost }: { leaving: Leaving; here: string; /** It is this computer, and he goes on at another one. */ clears?: boolean; onChange: (leaving: Leaving) => void; onCancel: () => void; onRemove: (keep: { id: string; key: string }[]) => Promise<void>; onLost?: () => void }) {
  return (
    <Confirm tone="danger" title={`Stop ${leaving.confirm.device.name} from reading Jake?`} action="Remove" busyAction="Removing..."
      body={leaving.confirm.staying.length ? 'These devices stay. Each gets his new key when it next looks, and you get a new recovery code: the one you have stops working.' : 'It is the only device that reads him. He stays sealed in your account, and comes back only with your recovery code.'}
      onCancel={onCancel}
      onConfirm={() => onRemove(leaving.confirm.staying.filter((it) => !leaving.out.includes(it.id)).map(({ id, key }) => ({ id, key })))}>
      {clears && <p>What he has on this computer is deleted: his conversation, memory, lists and files.</p>}
      {onLost && <p>Lost or stolen? This takes it off Jake only. <button type="button" className="btn sm outline" onClick={onLost}>Remove it everywhere</button></p>}
      {leaving.confirm.staying.length > 0 && <WhoStays leaving={leaving} here={here} onOut={(out) => onChange({ ...leaving, out })} />}
    </Confirm>
  );
}

/**
 * The devices that stay after a removal, each as this device itself knows it: its name, its kind
 * and when it was first seen here. The ones the removed device could have added come first and
 * are marked. One that is unticked is removed in the same step.
 */
function WhoStays({ leaving: { confirm, out, again }, here, onOut }: { leaving: Leaving; here: string; onOut: (out: string[]) => void }) {
  return (
    <fieldset className="who-stays">
      <legend>Are all of these yours?</legend>
      {again && <p role="alert">{again}</p>}
      <ul>
        {confirm.staying.map((it) => {
          // This device is not in doubt, and the computer that makes the new key has to stay for it.
          const fixed = it.id === confirm.me ? `this ${here}` : it.id === confirm.by ? 'makes the new key' : '';
          const seen = it.id === confirm.me ? '' : it.first_seen ? `First seen here ${when(it.first_seen)}.` : 'Not seen here before.';
          return (
            <li key={it.id}>
              <label>
                <input className="control-check" type="checkbox" checked={!out.includes(it.id)} disabled={Boolean(fixed)} onChange={(e) => onOut(e.target.checked ? out.filter((id) => id !== it.id) : [...out, it.id])} />
                <span>
                  <span className="who-stays-name">{it.name}</span>
                  <span className="set-desc">{KINDS[it.kind] ?? 'Device'}{fixed && `, ${fixed}`}. {seen}{listedAs(it.renamed)}</span>
                  {confirm.lost?.includes(it.id) && <span className="who-stays-check">It was reported lost. Tick it only if you have it back.</span>}
                  {it.since && <span className="who-stays-check">Check this one: {confirm.device.name} could have added it.</span>}
                </span>
              </label>
            </li>
          );
        })}
      </ul>
      {confirm.alone_since != null && <p>This {here} knows the others only since {when(confirm.alone_since)}. If you can, remove from one you have used longer.</p>}
      <p>A device you untick is removed too. One that was added after this list was made is removed as well; it can be added again.</p>
    </fieldset>
  );
}

/** Lets another device in: its code, typed or scanned. Who it belongs to is asked before anything changes. */
function AddDevice({ busy, onFind }: { busy: boolean; onFind: (code: string) => Promise<void> }) {
  const [open, setOpen] = useState(false);
  if (!open) return <Row title="Add a device" desc="With the code the new device shows."><button type="button" className="btn sm outline" disabled={busy} onClick={() => setOpen(true)}>Add</button></Row>;
  return <CodeForm label="Code the new device shows" action="Find it" busy={busy} scan onCode={onFind} onClose={() => setOpen(false)} />;
}

type Detector = new (options: { formats: string[] }) => { detect(from: HTMLVideoElement): Promise<{ rawValue: string }[]> };

/** A code typed in groups, with what went wrong said next to the field. */
function CodeForm({ label, action, busy, scan, onCode, onClose }: { label: string; action: string; busy: boolean; scan?: boolean; onCode: (code: string) => Promise<void>; onClose?: () => void }) {
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [code, setCode] = useState('');
  const [working, setWorking] = useState(false);
  const [error, setError] = useState('');
  const [scanning, setScanning] = useState(false);
  const Barcodes = (globalThis as { BarcodeDetector?: Detector }).BarcodeDetector;
  const canScan = Boolean(scan && Barcodes && navigator.mediaDevices?.getUserMedia);
  useEffect(() => { field.current?.focus(); }, []);
  // The camera reads the picture next to the code: the same characters, nothing else.
  useEffect(() => {
    if (!scanning || !Barcodes) return undefined;
    let stream: MediaStream | null = null;
    let timer: ReturnType<typeof setInterval> | undefined;
    let over = false;
    navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' } }).then(async (got) => {
      stream = got;
      if (over || !video.current) { got.getTracks().forEach((it) => it.stop()); return; }
      video.current.srcObject = got;
      await video.current.play();
      const detector = new Barcodes({ formats: ['qr_code'] });
      timer = setInterval(() => {
        if (video.current) void detector.detect(video.current).then(([found]) => { if (found && !over) { setCode(found.rawValue.slice(0, 40)); setScanning(false); } }, () => undefined);
      }, 300);
    }).catch(() => { if (!over) { setError('The camera is not available here. Type the code.'); setScanning(false); } });
    return () => { over = true; clearInterval(timer); stream?.getTracks().forEach((it) => it.stop()); };
  }, [scanning, Barcodes]);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!code.trim() || busy || working) return;
    setWorking(true); setError('');
    try { await onCode(code.trim()); } catch (e) { setError(failed(e)); field.current?.focus(); } finally { setWorking(false); }
  };
  return (
    <Row title={label}>
      <form className="pair-form" noValidate onSubmit={(e) => void submit(e)}>
        {scanning && <video ref={video} muted playsInline width={220} height={165} aria-label="Camera, looking for the code" />}
        <input ref={field} id={id} className="pair-code" aria-label={label} value={code} onChange={(e) => { setCode(e.target.value.toUpperCase()); setError(''); }} readOnly={working}
          aria-invalid={Boolean(error)} aria-describedby={error ? `${id}-error` : undefined} placeholder="XXXXX-XXXXX-XXXXX-XXXXX" autoComplete="off" autoCapitalize="characters" autoCorrect="off" spellCheck={false} />
        <button type="submit" className="btn primary sm" disabled={busy || working || !code.trim()}>{working ? 'Looking...' : action}</button>
        {canScan && <button type="button" className="btn sm" aria-pressed={scanning} onClick={() => setScanning(!scanning)}>{scanning ? 'Stop the camera' : 'Scan'}</button>}
        {onClose && <button type="button" className="btn sm" onClick={onClose}>Close</button>}
        {error && <p id={`${id}-error`} className="error small pair-error" role="alert">{error}</p>}
      </form>
    </Row>
  );
}
