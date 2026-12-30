// The copies of the chats that Noyce keeps around updates: the list in Settings > About, and the
// offer to go back when a newer version of Noyce has changed the chats.
import { useCallback, useEffect, useState } from 'react';
import { Icon } from './Icon';
import type { DesktopApi, Source } from '../data/source';
import { type ChatCopies, type ChatCopy, copiesText, copyDate, copyText, findCopy, goBackText, stillInCopies } from './chat-copies';
import { askJake } from '../data/jake';
import { AskButton, Confirm } from './Confirm';

const inApp = () => typeof window !== 'undefined' && Boolean((window as { noyceDesktop?: { restartToUpdate?: unknown } }).noyceDesktop?.restartToUpdate);
const why = (e: unknown) => (e instanceof Error && e.message ? e.message : 'Noyce did not answer. Try again.');

export function useChatCopies(api: DesktopApi | null | undefined) {
  const [status, setStatus] = useState<ChatCopies | null>(null);
  const [error, setError] = useState('');
  const load = useCallback(async () => {
    if (!api) return;
    try { setStatus(await api.get<ChatCopies>('update/copies')); setError(''); } catch (e) { setError(why(e)); }
  }, [api]);
  useEffect(() => { void load(); }, [load]);
  return { status, error, load };
}

/** Goes back to one copy, after asking. */
function useGoBack(api: DesktopApi | null | undefined) {
  const [asking, setAsking] = useState<ChatCopy | null>(null);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState('');
  const dialog = asking && (
    <Confirm title={`Go back to your chats from ${copyDate(asking)}?`} body={goBackText(inApp())} action="Go back" busyAction="Going back..." tone="primary" onCancel={() => setAsking(null)}
      onConfirm={async () => {
        try { await api!.post('update/copies/use', { name: asking.name }); setStopping(true); setError(''); } catch (e) { setError(why(e)); }
        setAsking(null);
      }} />
  );
  return { ask: setAsking, stopping, error, dialog };
}

const stoppingText = () => (inApp() ? 'Noyce restarts with your older chats...' : 'Noyce has stopped. Start it again to finish going back.');

/** The rows in Settings > About. */
export function ChatCopiesRows({ api }: { api: DesktopApi }) {
  const { status, error, load } = useChatCopies(api);
  const back = useGoBack(api);
  const [deleteError, setDeleteError] = useState('');
  const remove = async (copy: ChatCopy) => {
    setDeleteError('');
    try { await api.post('update/copies/delete', { name: copy.name }); } catch (e) { setDeleteError(why(e)); }
    await load();
  };
  const problem = back.error || deleteError || error || status?.problem;
  return (
    <>
      <div className="set-row">
        <div className="grow"><div>Copies of your chats</div>{status && <div className="set-desc">{copiesText(status)}</div>}</div>
      </div>
      {problem && <p className="error" role="alert">{problem}</p>}
      {back.stopping && <div className="set-row" role="status">{stoppingText()}</div>}
      {status?.copies.map((copy) => (
        <div className="set-row" key={copy.name} role="group" aria-label={`Copy from ${copyDate(copy)}`}>
          <div className="grow"><div>{copyDate(copy)}</div><div className="set-desc">{copyText(copy)}</div></div>
          <span className="row-actions">
            {copy.readable && <button type="button" className="btn outline" disabled={back.stopping} onClick={() => back.ask(copy)}>Go back to it</button>}
            <AskButton className="icon-btn danger" aria-label={`Delete the copy from ${copyDate(copy)}`} tip="Delete" disabled={back.stopping} title={`Delete the copy from ${copyDate(copy)}?`} body={copy.kind === 'aside' ? 'It holds what you had when you went back to an older copy. It cannot be brought back. Your chats as they are now stay.' : 'It cannot be brought back. Your chats as they are now stay.'} action="Delete" onConfirm={() => remove(copy)}><Icon name="trash" size={15} /></AskButton>
          </span>
        </div>
      ))}
      {back.dialog}
    </>
  );
}

const KEEP_NEWER = 'noyce_copy_offer_seen';

/** Offers the copy that fits this version when a newer one has changed the chats, wherever the person is. */
export function CopyOffer({ source }: { source: Source }) {
  const api = source.kind === 'local' ? source.desktop : null;
  const { status } = useChatCopies(api);
  const back = useGoBack(api);
  const [seen, setSeen] = useState(() => { try { return localStorage.getItem(KEEP_NEWER) || ''; } catch { return ''; } });
  const copy = findCopy(status, status?.offer ?? null);
  const said = status?.problem || copy?.name || '';
  if (!said || said === seen) return null;
  const hide = () => {
    setSeen(said);
    try { localStorage.setItem(KEEP_NEWER, said); } catch { /* it shows again next time */ }
  };
  return (
    <section className="onboard-card" aria-label="Copy of your chats" data-testid="copy-offer">
      <div className="grow">
        <div className="set-desc" role="status">
          {back.stopping ? stoppingText() : status?.problem
            ? `Noyce did not go back to the copy, and your chats are as they were. ${status.problem}`
            : `A newer version of Noyce changed how your chats are stored, so something may be missing or not work here. Noyce has a copy from ${copyDate(copy!)}, from before that.`}
        </div>
        {back.error && <div className="set-desc error" role="alert">{back.error}</div>}
      </div>
      {copy && !back.stopping && <button type="button" className="btn primary" onClick={() => back.ask(copy)}>{status?.problem ? 'Try again' : 'Go back to the copy'}</button>}
      {!back.stopping && <button type="button" className="btn outline" onClick={hide}>{status?.problem ? 'OK' : 'Keep what I have'}</button>}
      {back.dialog}
    </section>
  );
}

/** Asks before Noyce goes back to an earlier version, when a copy of the chats fits that version. */
export function GoBackConfirm({ version, copy, onConfirm, onCancel }: { version: string; copy: ChatCopy; onConfirm: (copy: string | null) => void; onCancel: () => void }) {
  const [chats, setChats] = useState(false);
  return (
    <Confirm title={`Go back to Noyce ${version}?`} body="Noyce downloads it and installs it at the next restart. Your settings and chats stay as they are, unless you choose the copy." action="Go back" tone="primary" onCancel={onCancel} onConfirm={() => onConfirm(chats ? copy.name : null)}>
      <label className="menu-item check-item confirm-check"><input className="control-check" type="checkbox" checked={chats} onChange={(e) => setChats(e.target.checked)} /><span className="grow">Also go back to my chats and settings from {copyDate(copy)}. What I have now is kept beside it.</span></label>
    </Confirm>
  );
}

/**
 * The sentence for a question about deleting these chats, or the one with Jake, for good; `null`
 * while nothing is asked. Empty until the computer has looked, and when no copy holds them.
 */
export function useStillInCopies(source: Source, chats: string[] | 'jake' | null): string {
  const [copies, setCopies] = useState(0);
  const asked = JSON.stringify(chats);
  useEffect(() => {
    setCopies(0);
    const of = JSON.parse(asked) as string[] | 'jake' | null;
    if (!of) return undefined;
    let live = true;
    const answer = of === 'jake' ? askJake<{ copies?: unknown }>(source, 'copies') : source.command({ type: 'chat_copies', session_ids: of }, 'chat_copies');
    answer.then((it) => { if (live) setCopies(Number(it.copies) || 0); }, () => { /* An older Noyce on the computer keeps no copies. */ });
    return () => { live = false; };
  }, [source, asked]);
  return stillInCopies(copies, chats !== 'jake' && chats && chats.length > 1 ? 'them' : 'it', source.kind === 'local');
}
