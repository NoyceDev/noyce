// Settings > Jake > Who can read him: the devices that have his key. A new one shows a code;
// a device that has him lets it in with that code and one yes. The rules are the computer's
// (crates/daemon/src/jake/devices.rs); a phone keeps its own key (data/jake-devices.ts).
import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { jakeDevices, type JakeDevice, type JakeDevicesView } from '../data/jake-devices';
import type { Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { Icon } from '../ui/Icon';
import { Group, Row } from './Settings';

type Asked = { title: string; body: string; action: string; danger?: boolean; typed?: string; op: string; more?: Record<string, unknown> };
type Code = { title: string; code: string };
const CONFIRM = 'start over';
const KINDS: Record<string, string> = { computer: 'Computer', phone: 'Phone', browser: 'Browser' };
const failed = (error: unknown) => (error instanceof Error && error.message ? error.message : 'Noyce did not answer. Try again.');

/** How long a code still holds, in words. */
export function holds(until: string | undefined, now: number) {
  const left = Math.ceil((Date.parse(until ?? '') - now) / 60_000);
  return !(left > 0) ? 'It has run out. Show a new one.' : left === 1 ? 'Holds for less than a minute.' : `Holds for ${left} minutes.`;
}

export function JakeDevices({ source }: { source: Source }) {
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

  if (!view?.on) return null;
  const { devices = [], recovery, note } = view;
  const here = phone ? 'device' : 'computer';
  const code = phone ? view.phone?.code : view.code;
  const until = phone ? view.phone?.until : view.until;
  const wrong = phone ? view.phone?.wrong : view.wrong;
  // A phone asks through the computer it is connected to, which has to read Jake itself.
  const reads = view.state === 'ready';
  const may = !phone || view.phone?.state === 'ready';
  const name = (it: JakeDevice) => (it.id === view.phone?.id ? `${it.name} (this device)` : it.me && !phone ? `${it.name} (this computer)` : it.name);
  const codeFrom = async (title: string, op: string, more: Record<string, unknown> = {}) => {
    const next = await ask(op, more);
    if (next?.recovery_code) setShown({ title, code: next.recovery_code });
    return next;
  };
  const confirm = async () => {
    if (!asked) return;
    const next = asked.op === 'approve' ? await ask('approve', asked.more)
      : await codeFrom(asked.op === 'remove' ? 'Your recovery code has changed' : 'Your new recovery code', asked.op, asked.more);
    setSaid(next?.approved ? `${next.approved} can read Jake now.` : '');
    setAsked(null);
    setTyped('');
  };

  return (
    <Group title="Who can read him">
      {view.state === 'signed_out' && <Row title="Sign in first" desc={note ?? 'Jake is kept in your Noyce account, sealed for your devices.'} />}

      {shown && (
        <Row title={shown.title} desc="Write it down and keep it away from your devices. It is shown once. With it and your account, Jake comes back when every device is gone.">
          <code className="pair-own wraps" aria-label="Recovery code">{shown.code}</code>
          <button type="button" className="btn sm primary" disabled={busy} onClick={() => void ask('recovery_saved').then((next) => { if (next) setShown(null); })}>I saved it</button>
        </Row>
      )}

      {waiting && code && (
        <Row title={`Type this code on a device that has Jake`} desc={<><span role="status">{holds(until, now)}</span> There: Settings, Jake, Who can read him, Add a device. Do not send the code to anybody.</>}>
          {view.qr && !phone && <span className="device-qr"><img src={`data:image/svg+xml;utf8,${encodeURIComponent(view.qr)}`} width={132} height={132} alt="The same code as a picture to scan" /></span>}
          <code className="pair-own" aria-label="Code for this device">{code}</code>
          <button type="button" className="btn sm" disabled={busy} onClick={() => void ask('cancel')}>Cancel</button>
        </Row>
      )}
      {waiting && wrong && <p className="set-row error small" role="alert">{wrong}</p>}
      {mine === 'arriving' && <Row title="Getting Jake's key" desc={<span role="status">From the computer that set this one up. This takes a moment.</span>} />}

      {reads && devices.map((it) => (
        <Row key={it.id} title={name(it)} desc={KINDS[it.kind] ?? 'Device'}>
          {may && <button type="button" className="icon-btn" aria-label={`Remove ${it.name}`} title="Remove" disabled={busy} onClick={() => setAsked({
            danger: true, action: 'Remove', op: 'remove', more: { device: it.id },
            title: `Stop ${it.name} from reading Jake?`,
            body: devices.length > 1 ? 'Your other devices get a new key, and you get a new recovery code. The one you have stops working.' : 'It is the only device that reads him. He stays sealed in your account, and comes back only with your recovery code.',
          })}><Icon name="close" size={15} /></button>}
        </Row>
      ))}

      {reads && may && <AddDevice busy={busy} onFind={async (typedCode) => {
        const found = (await jakeDevices(source, 'find', { code: typedCode })).device;
        if (found) setAsked({ title: `Let ${found.name} read Jake?`, body: 'It can then read everything Jake knows and writes. Say yes only when you took this code from that device\u2019s own screen just now.', action: 'Let it read', op: 'approve', more: { code: typedCode } });
      }} />}
      {said && <p className="set-row set-desc" role="status">{said}</p>}

      {!waiting && !shown && mine !== 'ready' && view.state !== 'signed_out' && (phone ? (
        <Row title={mine === 'behind' ? 'This device has an old key' : 'This device cannot read Jake yet'} desc={!view.phone?.account ? 'Sign in to your Noyce account on this device first.' : mine === 'behind' ? 'A device was removed, and this one did not get the new key. Show a code here and type it on a computer that has him.' : 'Show a code here and type it on a computer that has him. There: Settings, Jake, Who can read him, Add a device.'}>
          {view.phone?.account && <button type="button" className="btn sm outline" disabled={busy} onClick={() => void ask('join')}>Show a code</button>}
        </Row>
      ) : mine === 'none' && !view.account_has_jake ? (
        <Row title="Keep Jake in your account" desc="Sealed with a key that only your devices have, so he is there on each of them. Noyce cannot read him. This computer is the first.">
          <button type="button" className="btn sm primary" disabled={busy} onClick={() => void codeFrom('Your recovery code', 'set_up')}>Set up</button>
        </Row>
      ) : (
        <Row title={mine === 'removed' ? 'This computer was removed' : mine === 'cannot' ? 'This computer can no longer follow Jake' : 'This computer cannot read Jake yet'}
          desc={mine === 'cannot' ? 'It may have been removed, or Jake was started over. Add it again from a device that has him.' : 'Show a code here and type it on a device that has him. Or use your recovery code.'}>
          <button type="button" className="btn sm outline" disabled={busy} onClick={() => void ask('join')}>Show a code</button>
          <button type="button" className="btn sm" disabled={busy} aria-expanded={recovering} onClick={() => setRecovering(!recovering)}>Recovery code</button>
        </Row>
      ))}
      {recovering && !phone && mine !== 'ready' && <CodeForm label="Your recovery code" action="Get Jake back" busy={busy} onCode={async (typedCode) => {
        const next = await jakeDevices(source, 'recover', { code: typedCode });
        setView(next); setRecovering(false);
      }} />}

      {reads && recovery !== 'none' && !shown && (
        <Row title="Recovery code" desc={<span role="status">{recovery === 'lost' ? 'The recovery copy in your account is not the one your devices made. Make a new code.' : recovery === 'unsaved' ? 'Your recovery code has changed. Save the new one.' : 'With it and your account, Jake comes back when every device is gone.'}</span>}>
          {may && <button type="button" className="btn sm outline" disabled={busy} onClick={() => setAsked({ title: 'Make a new recovery code?', body: 'The one you have stops working. The new one is shown once.', action: 'Make a new code', op: 'recovery_new' })}>New code</button>}
        </Row>
      )}

      {(view.state === 'ready' || view.account_has_jake) && view.asked === 'here' && (
        <Row title="Start over" desc="For when every device and the recovery code are gone. Deletes Jake from your account: his key and everything sealed with it. Your account and your chats stay.">
          <button type="button" className="btn sm danger" disabled={busy} onClick={() => setAsked({ danger: true, typed: CONFIRM, title: 'Delete Jake from your account?', body: `What he knows in your account cannot be read again by any device. This ${here} begins a new key. To remove only one device, use Remove next to it. Type "${CONFIRM}" to go on.`, action: 'Start over', op: 'start_over', more: { confirm: CONFIRM } })}>Start over</button>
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
    </Group>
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
