import { useEffect, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { withAttachments } from '../screens/ChatTools';
import { agentName } from './format';
import { Icon } from './Icon';
import { ariaKeys, inBrackets, keysOf, useOverrides } from './shortcuts';
import { agentSeesImages, ANNOTATE_TOGGLE, buildAnnotationMessage, COMPOSER_HANDOFF, dataUrlToFile, notesLabel, sentLabel, type AnnotationNote, type ComposerHandoff } from './annotate';
import { conversationKey } from '../data/snapshot-chats';

export type AnnotateState = { active: boolean; count: number; revision: number };
export type AnnotateBridge = {
  setAnnotate?(enabled: boolean, paneId: string, colors?: Record<string, string>): Promise<boolean>;
  annotations?(paneId: string): Promise<AnnotationNote[]>;
  updateAnnotation?(paneId: string, id: string, note: string): Promise<void>;
  removeAnnotation?(paneId: string, id: string): Promise<void>;
  clearAnnotations?(paneId: string): Promise<void>;
};

const HINT_KEY = 'noyce-annotate-hint-seen';
const reasonOf = (cause: unknown) => String(cause instanceof Error ? cause.message : cause)
  .replace(/^Error invoking remote method '[^']+': (?:Error: )?/, '');

/** The app's own theme colours, so the note box on the page matches the rest of Noyce. */
function themeColors(): Record<string, string> {
  const css = getComputedStyle(document.documentElement);
  const read = (name: string) => css.getPropertyValue(name).trim();
  return { accent: read('--accent'), onAccent: read('--on-accent'), surface: read('--raised'), text: read('--text'), muted: read('--muted'), line: read('--line-strong') };
}

/** Annotate for one browser tab: on/off, the notes on its page, and sending them to the chat's agent. */
export function useAnnotate({ bridge, nativeId, state, chat, source, ready, visible, onToast }: {
  bridge?: AnnotateBridge; nativeId: string; state?: AnnotateState; chat: Chat; source: Source;
  /** A web page is loaded and can be annotated. */
  ready: boolean; visible: boolean; onToast?: (message: string) => void;
}) {
  const available = !!bridge?.setAnnotate && !!bridge.annotations;
  const active = !!state?.active;
  const [notes, setNotes] = useState<AnnotationNote[]>([]);
  const [error, setError] = useState('');
  const [sending, setSending] = useState<'send' | 'fill' | null>(null);
  const [hintSeen, setHintSeen] = useState(() => { try { return localStorage.getItem(HINT_KEY) === '1'; } catch { return true; } });
  const revision = state?.revision ?? 0;

  useEffect(() => {
    if (!available || !state) return;
    let alive = true;
    bridge!.annotations!(nativeId).then((list) => {
      if (!alive) return;
      setNotes(list);
      // A failed send said the notes were kept; once they are gone (the page changed), that is no longer true.
      if (list.length === 0) setError((current) => current.includes('Your notes are kept') ? '' : current);
    }).catch(() => undefined);
    return () => { alive = false; };
  }, [available, bridge, nativeId, revision, !state]); // eslint-disable-line react-hooks/exhaustive-deps

  const seeHint = () => { setHintSeen(true); try { localStorage.setItem(HINT_KEY, '1'); } catch { /* The tip shows again next time. */ } };
  const toggle = async (on = !active) => {
    if (!available) return;
    setError('');
    if (on) seeHint();
    try { await bridge!.setAnnotate!(on, nativeId, on ? themeColors() : undefined); }
    catch (cause) { setError(reasonOf(cause)); }
  };
  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;
  useEffect(() => {
    if (!visible || !available) return;
    const onToggle = () => { if (ready || active) void toggleRef.current(); };
    window.addEventListener(ANNOTATE_TOGGLE, onToggle);
    return () => window.removeEventListener(ANNOTATE_TOGGLE, onToggle);
  }, [visible, available, ready, active]);

  const refresh = async () => setNotes(await bridge!.annotations!(nativeId));
  const run = async (action: () => Promise<unknown>) => {
    setError('');
    try { await action(); await refresh(); }
    catch (cause) { setError(reasonOf(cause)); }
  };

  const send = async (mode: 'send' | 'fill', prompt: string): Promise<boolean> => {
    if (!available || sending) return false;
    setError('');
    if (chat.managed === false) {
      setError(`Could not send the notes because this chat runs in ${chat.surface || 'another app'}, and only that app can send it messages. Your notes are kept. Choose Continue in Noyce in the chat, then send again.`);
      return false;
    }
    setSending(mode);
    try {
      const list = await bridge!.annotations!(nativeId);
      if (list.length === 0) throw new Error('There are no notes to send. Turn on Annotate and click something on the page to add one.');
      const built = buildAnnotationMessage({ prompt, notes: list, agent: chat.agent, stamp: Date.now().toString(36) });
      const files = built.images.map((image) => dataUrlToFile(image.dataUrl, image.name));
      let queued = mode === 'send' && chat.state === 'running';
      // The chat's own message box sends it, so it shows in the chat like anything typed there.
      const detail: ComposerHandoff = { key: conversationKey(chat), mode, text: built.text, files };
      window.dispatchEvent(new CustomEvent(COMPOSER_HANDOFF, { detail }));
      if (detail.result) {
        if (!await detail.result) throw new Error('The chat did not take the message. The reason is shown above its message box.');
      } else if (mode === 'fill') {
        throw new Error('The chat\'s message box is not open. Show the chat pane, then choose Put in message box again.');
      } else {
        // No message box on screen: deliver it the same way the box would.
        const message = await withAttachments(source, chat.id, built.text, files);
        const receipt = source.sendWithReceipt ? await source.sendWithReceipt(chat.id, message) : (await source.send(chat.id, message), null);
        if (receipt?.status === 'queued') queued = true;
      }
      await bridge!.clearAnnotations?.(nativeId).catch(() => undefined);
      await bridge!.setAnnotate!(false, nativeId).catch(() => undefined);
      setNotes([]);
      onToast?.(sentLabel(list.length, agentName(chat.agent), mode, queued));
      return true;
    } catch (cause) {
      setError(`Could not ${mode === 'fill' ? 'put the notes in the message box' : 'send the notes'}. ${reasonOf(cause)} Your notes are kept, so nothing is lost.`);
      return false;
    } finally {
      setSending(null);
    }
  };

  return {
    available, active, notes, error, sending, setError,
    showHint: available && ready && !hintSeen && !active && notes.length === 0, seeHint,
    toggle: () => void toggle(),
    update: (id: string, note: string) => run(() => bridge!.updateAnnotation!(nativeId, id, note)),
    remove: (id: string) => run(() => bridge!.removeAnnotation!(nativeId, id)),
    clear: () => run(() => bridge!.clearAnnotations!(nativeId)),
    send,
  };
}

export type Annotate = ReturnType<typeof useAnnotate>;

/** The toolbar button: icon and label, pressed while annotating. */
export function AnnotateButton({ annotate, ready }: { annotate: Annotate; ready: boolean }) {
  const keys = keysOf('annotate', useOverrides());
  if (!annotate.available) return null;
  const why = ready || annotate.active ? `Annotate: leave notes on the page for the agent${inBrackets(keys)}` : 'Annotate works once a web page has loaded';
  return <button type="button" className="btn sm browser-annotate-btn" aria-pressed={annotate.active} title={why} aria-label="Annotate"
    aria-keyshortcuts={keys ? ariaKeys(keys) : undefined} disabled={!ready && !annotate.active} onClick={annotate.toggle}>
    <Icon name="pointer" size={14} /><span className="browser-btn-text browser-annotate-label">Annotate</span>
  </button>;
}

/** What shows above the page: the first-time tip, or the bar that says how to annotate and has Done. */
export function AnnotateBar({ annotate }: { annotate: Annotate }) {
  if (annotate.active) {
    return <div className="browser-toolbar annotate-bar" role="status">
      <Icon name="pointer" size={14} />
      <span className="grow annotate-bar-text">Click anything on the page to leave a note. Drag to mark an area. <span className="faint">Esc to stop.</span></span>
      <button type="button" className="btn sm" onClick={annotate.toggle}>Done</button>
    </div>;
  }
  if (annotate.showHint) {
    return <div className="browser-toolbar annotate-bar annotate-hint" role="note">
      <Icon name="info" size={14} />
      <span className="grow annotate-bar-text">New: Annotate. Click anything on the page to leave a note for the agent. Drag to mark an area.</span>
      <button type="button" className="btn sm" onClick={annotate.toggle}>Try it</button>
      <button type="button" className="icon-btn annotate-dismiss" aria-label="Dismiss tip" onClick={annotate.seeHint}><Icon name="close" size={14} /></button>
    </div>;
  }
  if (annotate.error && annotate.notes.length === 0) {
    return <p className="error browser-message" role="alert">{annotate.error} <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" onClick={() => annotate.setError('')}><Icon name="close" size={15} /></button></p>;
  }
  return null;
}

/** The notes on this page, under it: collapsed to a count and Send, expanded to edit each note. */
export function AnnotateTray({ annotate, chat }: { annotate: Annotate; chat: Chat }) {
  const [open, setOpen] = useState(false);
  const [prompt, setPrompt] = useState('');
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const { notes, sending } = annotate;
  useEffect(() => { if (notes.length === 0) { setConfirmClear(false); setEditing(null); } }, [notes.length]);
  if (notes.length === 0) return null;
  const name = agentName(chat.agent);
  const watchOnly = chat.managed === false;
  const send = async (mode: 'send' | 'fill') => { if (await annotate.send(mode, prompt)) { setPrompt(''); setOpen(false); } };
  const saveEdit = async () => {
    if (!editing) return;
    await annotate.update(editing.id, editing.text);
    setEditing(null);
  };
  return <section className="annotate-tray" aria-label="Notes for the agent" data-open={open}>
    <div className="annotate-tray-head">
      <button type="button" className="btn sm annotate-count" aria-expanded={open} aria-controls="annotate-notes" onClick={() => setOpen(!open)}>
        <Icon name="forward" size={13} /><span>{notesLabel(notes.length)}</span>
      </button>
      <span className="grow small faint annotate-tray-sub">{open ? '' : notes.map((note) => note.note).join(' · ')}</span>
      <button type="button" className="btn sm primary" disabled={!!sending || watchOnly} onClick={() => void send('send')}>
        {sending === 'send' ? 'Sending...' : `Send to ${name}`}
      </button>
    </div>
    {annotate.error && <p className="error annotate-error" role="alert">{annotate.error}</p>}
    {watchOnly && <p className="small annotate-info">This chat runs in {chat.surface || 'another app'}, so only that app can send it messages. Your notes stay here. Choose Continue in Noyce in the chat to send them.</p>}
    {!agentSeesImages(chat.agent) && <p className="small faint annotate-info">{name} may not be able to look at pictures. It gets each note's words and code, and the screenshots are saved as files it can open.</p>}
    {open && <div id="annotate-notes" className="annotate-body">
      <ol className="annotate-list">
        {notes.map((note, index) => <li key={note.id} className="annotate-item">
          <span className="annotate-thumb">
            {note.image ? <img src={note.image} alt={`Screenshot for note ${index + 1}`} /> : <span className="small faint">No picture</span>}
            <span className="annotate-num" aria-hidden="true">{index + 1}</span>
          </span>
          <div className="grow annotate-item-body">
            {editing?.id === note.id
              ? <textarea className="annotate-edit" aria-label={`Note ${index + 1}`} value={editing.text} autoFocus rows={2}
                  onChange={(event) => setEditing({ id: note.id, text: event.target.value })}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); void saveEdit(); }
                    else if (event.key === 'Escape') { event.preventDefault(); setEditing(null); }
                  }} />
              : <p className="annotate-note"><span className="sr-only">Note {index + 1}: </span>{note.note}</p>}
            <p className="small faint annotate-where">{note.kind === 'area' ? 'Area of the page' : <code>{note.selector}</code>}{note.partial ? ' · picture shows the visible part' : ''}</p>
          </div>
          <div className="annotate-item-actions">
            {editing?.id === note.id
              ? <><button type="button" className="btn sm" disabled={!editing.text.trim()} onClick={() => void saveEdit()}>Save</button>
                <button type="button" className="btn sm" onClick={() => setEditing(null)}>Cancel</button></>
              : <><button type="button" className="icon-btn" aria-label={`Edit note ${index + 1}`} title="Edit" onClick={() => setEditing({ id: note.id, text: note.note })}><Icon name="pencil" size={15} /></button>
                <button type="button" className="icon-btn danger" aria-label={`Remove note ${index + 1}`} title="Remove" onClick={() => void annotate.remove(note.id)}><Icon name="trash" size={15} /></button></>}
          </div>
        </li>)}
      </ol>
      <label className="annotate-prompt">
        <span className="small">Message for all notes (optional)</span>
        <textarea rows={1} value={prompt} maxLength={4000} placeholder="For example: match the style of the header" onChange={(event) => setPrompt(event.target.value)} />
      </label>
      <div className="annotate-tray-foot">
        <button type="button" className="btn sm" disabled={!!sending || watchOnly} onClick={() => void send('fill')}>{sending === 'fill' ? 'Adding...' : 'Put in message box instead'}</button>
        <span className="grow" />
        {confirmClear
          ? <><span className="small">Remove all {notesLabel(notes.length)}?</span>
            <button type="button" className="btn sm" onClick={() => { setConfirmClear(false); void annotate.clear(); }}>Remove all</button>
            <button type="button" className="btn sm" onClick={() => setConfirmClear(false)}>Keep</button></>
          : <button type="button" className="btn sm" onClick={() => setConfirmClear(true)}>Remove all</button>}
      </div>
    </div>}
  </section>;
}
