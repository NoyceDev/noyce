// Let somebody else see one chat: make a link, compare a code, let them in, take it away again.
// `GuestBar` above the message box says who asks to come in and what guests suggest.
import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useDataChanged } from '../data/changes';
import { GUEST_HOURS, GUEST_LEVELS, type Guest, type GuestLevel, type Guests, guestDo, guestsOf, guestStatus, spokenCode } from '../data/guests';
import type { Chat, DesktopApi, Source } from '../data/source';
import { useBusy } from './busy';
import { CopyButton } from './Copy';
import { useFocusTrap } from './focus-trap';
import { reason } from './format';
import { Icon } from './Icon';
import { Select, SelectOption } from './Select';

/** The guests of a chat and what they suggest, kept current. `null` until it is read. */
function useGuests(source: Source, chat: string): [Guests | null, () => void] {
  const [all, setAll] = useState<Guests | null>(null);
  const api = source.desktop;
  // An answer that was overtaken by a newer question is not shown.
  const asked = useRef(0);
  const load = useCallback(() => {
    if (!api) return;
    const mine = asked.current += 1;
    guestsOf(api, chat).then((it) => { if (asked.current === mine) setAll(it); }, () => undefined);
  }, [api, chat]);
  useEffect(() => { setAll(null); load(); return () => { asked.current += 1; }; }, [load]);
  useDataChanged(source, ['guests'], load);
  return [all, load];
}

function useGuestAction(api: DesktopApi | null | undefined, load: () => void) {
  const busy = useBusy();
  const [problem, setProblem] = useState('');
  const run = (key: string, op: string, fields: object) => busy.run(key, async () => {
    setProblem('');
    try {
      await guestDo(api!, op, fields);
    } catch (cause) {
      setProblem(reason(cause, 'This did not work. Check that Noyce is still running, then try again.'));
    }
    load();
  });
  return { run, busy, problem, setProblem };
}

/** Who asks to come in. The person compares the code with what the guest reads out. */
function Asking({ guest, act }: { guest: Guest; act: ReturnType<typeof useGuestAction> }) {
  const busy = act.busy.busy(guest.id);
  return (
    <div className="guest-ask">
      <p><b>{guest.name}</b> asks to see this chat. {guest.code
        ? <>Let them in only if they read out this code: <b className="guest-code">{spokenCode(guest.code)}</b></>
        : 'They are not connected now, so there is no code to compare.'}</p>
      <div className="guest-actions">
        <button type="button" className="btn outline sm" disabled={busy} onClick={() => void act.run(guest.id, 'end', { id: guest.id })}>Refuse</button>
        <button type="button" className="btn primary sm" disabled={busy || !guest.code} onClick={() => void act.run(guest.id, 'admit', { id: guest.id, code: guest.code })}>Let in</button>
      </div>
    </div>
  );
}

function GuestRow({ guest, act }: { guest: Guest; act: ReturnType<typeof useGuestAction> }) {
  const name = guest.name || 'Invitation';
  const busy = act.busy.busy(guest.id);
  if (guest.state === 'asking') return <li><Asking guest={guest} act={act} /></li>;
  return (
    <li className="guest-row">
      <span className="grow"><b className="ellipsis">{name}</b><span className="faint small">{guestStatus(guest)}</span></span>
      {guest.state !== 'ended' && <>
        <Select aria-label={`What ${name} may do`} value={guest.level} disabled={busy} onValueChange={(level) => void act.run(guest.id, 'level', { id: guest.id, level })}>
          {GUEST_LEVELS.map((it) => <SelectOption key={it.id} value={it.id}>{it.label}</SelectOption>)}
        </Select>
        <button type="button" className="icon-btn" aria-label={`End access: ${name}`} title="End access" disabled={busy} onClick={() => void act.run(guest.id, 'end', { id: guest.id })}><Icon name="trash" size={15} /></button>
      </>}
    </li>
  );
}

export function ShareDialog({ source, chat, onClose }: { source: Source; chat: Chat; onClose: () => void }) {
  const api = source.desktop!;
  const [all, load] = useGuests(source, chat.id);
  const act = useGuestAction(api, load);
  const [level, setLevel] = useState<GuestLevel>('view');
  const [hours, setHours] = useState(24);
  const [link, setLink] = useState('');
  const box = useRef<HTMLDivElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  useFocusTrap(box);
  const closing = useRef(onClose);
  closing.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    first.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); closing.current(); } };
    window.addEventListener('keydown', onKey);
    return () => { window.removeEventListener('keydown', onKey); if (before?.isConnected) before.focus({ preventScroll: true }); };
  }, []);

  const make = () => act.busy.run('invite', async () => {
    act.setProblem('');
    try {
      const made = await guestDo<{ link: string }>(api, 'invite', { chat: chat.id, level, hours });
      setLink(made.link);
    } catch (cause) {
      act.setProblem(reason(cause, 'The link could not be made. Check that Noyce is still running, then try again.'));
    }
    load();
  });
  const guests = (all?.guests ?? []).filter((it) => it.state !== 'ended');

  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={box} className="modal confirm share-chat" role="dialog" aria-modal="true" aria-labelledby="share-title" aria-describedby="share-body">
        <h2 id="share-title">Share this chat</h2>
        <p id="share-body">Somebody else can see every message in this chat, also the earlier ones, and new ones as they come. They do not see your files, what tools printed, or your other chats. They need no account.</p>
        {link
          ? <div className="share-link">
              <label htmlFor="share-link">Send this link to one person. It works once.</label>
              <span className="share-link-box"><input id="share-link" readOnly value={link} onFocus={(e) => e.currentTarget.select()} /><CopyButton text={link} label="Copy link" /></span>
              <p className="small">They then see a code and ask to come in. Nobody sees anything before you let them in here.</p>
              <div><button type="button" className="btn outline sm" onClick={() => setLink('')}>Invite somebody else</button></div>
            </div>
          : <>
              <div className="share-choice">
                <div className="segmented" role="radiogroup" aria-label="What they may do">
                  {GUEST_LEVELS.map((it, n) => (
                    <button key={it.id} ref={n === 0 ? first : undefined} type="button" role="radio" className="segment-btn" aria-checked={level === it.id} tabIndex={level === it.id ? 0 : -1}
                      onClick={() => setLevel(it.id)}
                      onKeyDown={(e) => {
                        const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
                        if (!step) return;
                        e.preventDefault();
                        const next = (n + step + GUEST_LEVELS.length) % GUEST_LEVELS.length;
                        setLevel(GUEST_LEVELS[next].id);
                        (e.currentTarget.parentElement?.children[next] as HTMLElement | undefined)?.focus();
                      }}>{it.label}</button>
                  ))}
                </div>
                <Select aria-label="How long they have access" value={String(hours)} onValueChange={(it) => setHours(Number(it))}>
                  {GUEST_HOURS.map((it) => <SelectOption key={it.hours} value={String(it.hours)}>{it.label}</SelectOption>)}
                </Select>
              </div>
              <p className="small">{GUEST_LEVELS.find((it) => it.id === level)?.hint}</p>
            </>}
        {guests.length > 0 && <ul className="guest-list" aria-label="People with access">{guests.map((it) => <GuestRow key={it.id} guest={it} act={act} />)}</ul>}
        {act.problem && <p className="notice" role="alert">{act.problem}</p>}
        <div className="confirm-actions">
          <button type="button" className="btn outline lg" onClick={onClose}>Close</button>
          {!link && <button type="button" className="btn primary lg" disabled={act.busy.busy('invite')} onClick={() => void make()}>{act.busy.busy('invite') ? 'Making the link...' : 'Make a link'}</button>}
        </div>
      </div>
    </div>, document.body
  );
}

/** The button that opens it. Only on the computer the chat is on. */
export function ShareChat({ source, chat }: { source: Source; chat: Chat }) {
  const [open, setOpen] = useState(false);
  if (!source.desktop) return null;
  return <>
    <button type="button" className="icon-btn share-open" aria-label="Share chat" title="Share: let somebody else see this chat" onClick={() => setOpen(true)}><Icon name="user" size={16} /></button>
    {open && <ShareDialog source={source} chat={chat} onClose={() => setOpen(false)} />}
  </>;
}

/** Above the message box: who asks to come in, and what guests suggest to send. */
export function GuestBar({ source, chat }: { source: Source; chat: Chat }) {
  const [all, load] = useGuests(source, chat.id);
  const act = useGuestAction(source.desktop, load);
  const asking = (all?.guests ?? []).filter((it) => it.state === 'asking' && it.here);
  const suggestions = all?.suggestions ?? [];
  if (!asking.length && !suggestions.length && !act.problem) return null;
  return (
    <div className="composer-notice guest-bar" role="region" aria-label="Guests">
      {asking.map((it) => <Asking key={it.id} guest={it} act={act} />)}
      {suggestions.map((it) => {
        const busy = act.busy.busy(it.id);
        return (
          <div key={it.id} className="guest-ask">
            <p><b>{it.name}</b> suggests this message:</p>
            <p className="guest-text">{it.text}</p>
            <div className="guest-actions">
              <button type="button" className="btn outline sm" disabled={busy} onClick={() => void act.run(it.id, 'decline', { id: it.id })}>Decline</button>
              {/* The text goes along, so only what stands here can be sent. */}
              <button type="button" className="btn primary sm" disabled={busy} onClick={() => void act.run(it.id, 'accept', { id: it.id, text: it.text })}>{busy ? 'Sending...' : 'Send to the agent'}</button>
            </div>
          </div>
        );
      })}
      {act.problem && <p className="notice" role="alert"><span className="grow">{act.problem}</span><button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => act.setProblem('')}><Icon name="close" size={14} /></button></p>}
    </div>
  );
}
