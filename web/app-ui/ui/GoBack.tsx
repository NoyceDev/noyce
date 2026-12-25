// Under a finished turn: what it changed. On one of your messages: "Edit from here", which goes on
// from before it, with the chat alone or with its files too. Where the chat went back: a line that
// opens what came after, and Undo for the files.
import { createContext, type ReactNode, type RefObject, useCallback, useContext, useEffect, useId, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { useDataChanged } from '../data/changes';
import { changesFromFiles, messageFromEvent, type RawEvent } from '../data/local';
import { hasMessagesFor } from '../data/message-news';
import { conversationKey } from '../data/snapshot-chats';
import type { Change, Chat, Message, Source } from '../data/source';
import type { Block } from '../screens/chat-blocks';
import type { SendOptions, Started } from '../shell/Composer';
import { COMPOSER_HANDOFF, type ComposerHandoff } from './annotate';
import { withAttachments } from './attachment-upload';
import { count } from './chat-state';
import { Confirm } from './Confirm';
import { ringMessage } from './FindInChat';
import { reason, stamp } from './format';
import { type BackFiles, backNotes, type Editable, editable, filesWords, fileWords, type Kept, marksOf, type Turn, turnNote, type Version } from './go-back';
import { Icon } from './Icon';
import { useTicking } from './steady';

/** Starts "Edit from here"; null where a chat cannot go back. */
export const EditFrom = createContext<((message: Message) => void) | null>(null);

export function EditFromHere({ message }: { message: Message }) {
  const edit = useContext(EditFrom);
  // A message still on its way, and one another chat wrote, are not the person's to edit.
  if (!edit || message.fromLead || message.id.startsWith('local-')) return null;
  return (
    <button type="button" className="icon-btn edit-from" aria-label="Edit from here" title="Edit from here" onClick={() => edit(message)}>
      <Icon name="pencil" size={15} /><span className="edit-from-label">Edit from here</span>
    </button>
  );
}

type Edit = {
  event: string;
  /** The message before it, which the chat then ends with. */
  previous: string | null;
  words: Editable;
  /** What was typed in the box before. */
  draft: string;
  withFiles: boolean;
  look: { files: BackFiles | null; why: string } | null;
  /** The chat is back already; only the message is still to be sent. */
  went: boolean;
};
type Send = (text: string, options: SendOptions) => void | Promise<boolean | Started>;

/** Started edits by chat, so another chat can be read in between. Kept for this visit only. */
const edits = new Map<string, Edit>();

/** Puts `text` in the message box and returns what it took the place of; null when no box is open. */
function putInBox(key: string, text: string, mode: 'replace' | 'fill' = 'replace'): string | null {
  const detail: ComposerHandoff = { key, mode, text, files: [] };
  window.dispatchEvent(new CustomEvent(COMPOSER_HANDOFF, { detail }));
  return detail.result ? detail.was ?? '' : null;
}

export function useGoBack({ source, chat, messages, view, whole, offered, cutAfter, onChange, onError, onToast }: {
  source: Source;
  chat: Chat;
  messages: Message[] | null;
  view: Block[];
  /** Whether `messages` begin and end where the chat does. */
  whole: { start: boolean; end: boolean };
  /** Whether Noyce runs this chat's agent and can be reached. */
  offered: boolean;
  /** Drops the messages after this one: the chat goes on from there. */
  cutAfter: (id: string | null) => void;
  onChange?: (change: Change) => void;
  onError: (text: string) => void;
  onToast: (text: string) => void;
}) {
  const key = conversationKey(chat);
  const [kept, setKept] = useState<Kept | null>(null);
  const [, redraw] = useState(0);
  const [asking, setAsking] = useState<{ files: BackFiles; answer: (yes: boolean) => void } | null>(null);
  const [going, setGoing] = useState(false);
  const [found, setFound] = useState<{ version: string; event: string } | null>(null);
  const edit = edits.get(key) ?? null;
  const change = useCallback((next: Edit | null) => {
    if (next) edits.set(key, next); else edits.delete(key);
    redraw((n) => n + 1);
  }, [key]);

  // The newest way back this view knows of: another one was made on another device.
  const known = useRef<string | null | undefined>(undefined);
  const now = useRef({ key, cutAfter });
  now.current = { key, cutAfter };
  const reads = useRef(0);
  const read = useCallback(() => {
    const mine = ++reads.current;
    // Older desktops do not know this command; their chats offer none of it.
    source.command({ type: 'chat_turns', session_id: chat.id, request_id: `turns-${mine}` }, 'chat_turns', 30000).then((reply) => {
      if (mine !== reads.current || now.current.key !== key) return;
      const next = { turns: (reply.turns as Turn[] | undefined) ?? [], versions: (reply.versions as Version[] | undefined) ?? [] };
      setKept(next);
      const last = next.versions.at(-1);
      if (known.current !== undefined && last && last.id !== known.current) {
        const open = edits.get(key);
        // Its answer was lost on the way: the chat is back, and the message is still in the box.
        if (open && open.previous === last.after_event) change({ ...open, went: true });
        now.current.cutAfter(last.after_event);
      }
      known.current = last?.id ?? null;
    }).catch(() => undefined);
  }, [source, chat.id, key, change]);
  useEffect(() => { known.current = undefined; setKept(null); setFound(null); setAsking(null); setGoing(false); }, [key]);
  useEffect(read, [read, chat.state]);
  useDataChanged(source, ['messages'], (news) => { if (chat.state !== 'running' && hasMessagesFor(news, chat.id, chat.hostedId)) read(); }, 300);

  const look = useCallback((event: string) => {
    source.command({ type: 'go_back_look', session_id: chat.id, event_id: event, request_id: `look-${Date.now()}` }, 'go_back_look', 60000)
      .then((reply) => ({ files: (reply.files as BackFiles | null) ?? null, why: String(reply.why ?? '') }), (cause: unknown) => ({ files: null, why: `Noyce could not look at the files: ${reason(cause, 'no answer')}.` }))
      .then((seen) => {
        const open = edits.get(key);
        if (open?.event === event) change({ ...open, look: seen, withFiles: open.withFiles && Boolean(seen.files?.count) });
      });
  }, [source, chat.id, key, change]);

  const start = (message: Message) => {
    const words = editable(message.text);
    const was = putInBox(key, words.text);
    if (was === null) { onError('The message box is not open, so there is nowhere to edit the message. Reopen the chat and try again.'); return; }
    const at = messages?.findIndex((m) => m.id === message.id) ?? -1;
    change({ event: message.id, previous: at > 0 ? messages![at - 1].id : null, words, draft: edit?.draft ?? was, withFiles: false, look: null, went: false });
    look(message.id);
  };
  const latest = useRef(start);
  latest.current = start;
  const steady = useCallback((message: Message) => latest.current(message), []);

  const cancel = () => {
    const draft = edit?.draft ?? '';
    change(null);
    putInBox(key, draft);
  };

  const sender = useRef<Send>(() => undefined);
  /** What the message box sends with: the chat goes back first while a message is being edited. */
  const send = (then: Send): Send => {
    sender.current = then;
    return (text, options) => {
      const open = edits.get(key);
      if (!open || /^\/btw(?:\s|$)/i.test(text)) return then(text, options);
      if (options.shell || options.dueAt) {
        onError('An edited message is sent at once, and to the agent. Cancel the edit to schedule something or to run a command.');
        return Promise.resolve(false);
      }
      return goBack(open, text, options);
    };
  };
  const goBack = async (open: Edit, text: string, options: SendOptions): Promise<boolean | Started> => {
    const files = open.withFiles && !open.went ? open.look?.files ?? null : null;
    if (files && !(await new Promise<boolean>((answer) => { setAsking({ files, answer }); }))) return false;
    setGoing(true);
    try {
      // The files first: a failed upload must not leave the chat gone back with nothing sent.
      const message = open.words.before + await withAttachments(source, chat.id, text, options.files, options.signal) + open.words.after;
      if (!open.went) {
        const reply = await source.command({ type: 'go_back', session_id: chat.id, event_id: open.event, files: files?.token ?? null }, 'go_back', 180000);
        known.current = String(reply.version ?? '');
        // The message goes out from the chat as it is now, not as it was when Send was pressed.
        flushSync(() => { change({ ...open, went: true }); cutAfter(open.previous); });
        read();
      }
      const sent = await sender.current(message, { ...options, files: [] });
      if (!sent) return false;
      change(null);
      // Added to whatever was typed meanwhile.
      if (open.draft) window.setTimeout(() => putInBox(key, open.draft, 'fill'), 0);
      return sent;
    } catch (cause) {
      onError(cause instanceof Error && cause.message ? cause.message : 'The chat could not go back. Try again.');
      if (!edits.get(key)?.went) look(open.event);
      return false;
    } finally {
      setGoing(false);
    }
  };

  const openTurn = async (turn: Turn) => {
    try {
      const reply = await source.command({ type: 'turn_diff', session_id: chat.id, turn: turn.id }, 'turn_diff', 60000);
      const changes = changesFromFiles(reply.files as Parameters<typeof changesFromFiles>[0], String(reply.diff ?? ''), reply.truncated === true);
      const of = { id: turn.id, chat: chat.id, note: turnNote(turn), changes };
      for (const one of changes) one.turn = of;
      if (changes[0]) onChange?.(changes[0]);
    } catch (cause) { onError(`Could not open these changes: ${reason(cause, 'no answer')}.`); }
  };
  const undo = async (version: Version) => {
    try {
      const reply = await source.command({ type: 'go_back_undo', session_id: chat.id, id: version.id }, 'go_back_undo', 120000);
      const stay = (reply.stay as string[] | undefined)?.length ?? 0;
      onToast(`${filesWords(Number(reply.files))} put back as before.${stay ? ` ${filesWords(stay)} stayed, because files that Git ignores are in the way.` : ''} The chat did not change.`);
    } catch (cause) { onError(cause instanceof Error && cause.message ? cause.message : 'The files could not be put back. Try again.'); }
    read();
  };

  /** Opens the earlier version that has this message; false when none has. */
  const show = async (event: string): Promise<boolean> => {
    const reply = await source.command({ type: 'chat_version', session_id: chat.id, event_id: event }, 'chat_version', 30000).catch(() => null);
    if (!reply) return false;
    setFound({ version: String(reply.id), event });
    return true;
  };

  const marks = useMemo(() => (kept && messages ? marksOf(messages, view, kept, whole) : new Map()), [kept, messages, view, whole.start, whole.end]); // eslint-disable-line react-hooks/exhaustive-deps
  /** What shows under the entry `at` of the chat ('' above the first). */
  const under = (at: string, draw: (messages: Message[]) => ReactNode): ReactNode => {
    const here = marks.get(at);
    if (!here) return null;
    return <>
      {here.turn && <TurnFiles turn={here.turn} onOpen={onChange && openTurn} />}
      {here.versions.map((version: Version) => <Earlier key={version.id} source={source} chatId={chat.id} version={version} event={found?.version === version.id ? found.event : null} draw={draw} onUndo={offered ? undo : undefined} />)}
    </>;
  };
  /** A version found by a search that has no line of its own here: it is inside another one, or further up. */
  const other = (draw: (messages: Message[]) => ReactNode): ReactNode => {
    if (!found || [...marks.values()].some((here) => here.versions.some((version: Version) => version.id === found.version))) return null;
    return <Earlier key={found.version} source={source} chatId={chat.id} version={{ id: found.version, at: '', after_event: null, messages: 0, undo: false }} event={found.event} draw={draw} />;
  };

  return {
    start: offered && kept ? steady : null, send, show, under, other,
    bar: edit && <EditBar edit={edit} going={going} onFiles={(withFiles) => change({ ...edit, withFiles })} onCancel={cancel} />,
    dialog: asking && <AskFiles files={asking.files} onAnswer={(yes) => { asking.answer(yes); setAsking(null); }} />,
  };
}

/** "3 files changed", or why that is not known. */
function TurnFiles({ turn, onOpen }: { turn: Turn; onOpen?: (turn: Turn) => Promise<void> }) {
  const [opening, setOpening] = useState(false);
  if (!turn.files) return <p className="turn-files">{turn.note}</p>;
  const words = <>
    <Icon name="diff" size={14} />
    <span>{filesWords(turn.files)} changed{turn.shared ? ' while another chat worked here too' : ''}</span>
    <span className="diff-stat"><span className="add">+{turn.added}</span> <span className="del">-{turn.removed}</span></span>
  </>;
  if (!onOpen) return <p className="turn-files">{words}</p>;
  return <button type="button" className="turn-files" disabled={opening} title="Show what this turn changed"
    onClick={() => { setOpening(true); void onOpen(turn).finally(() => setOpening(false)); }}>{words}</button>;
}

/** The bar over the message box while a message is edited. */
function EditBar({ edit, going, onFiles, onCancel }: { edit: Edit; going: boolean; onFiles: (on: boolean) => void; onCancel: () => void }) {
  const { look, words } = edit;
  const id = useId();
  const n = look?.files?.count ?? 0;
  const why = look && !n ? look.why || ['No file has to go back.', ...backNotes(look.files!)].join(' ') : '';
  return (
    <div className="edit-bar" role="group" aria-label="Edit from here">
      <div className="edit-bar-head">
        <Icon name="pencil" size={14} />
        <span className="grow" role="status">{going ? 'Going back...'
          : edit.went ? 'The chat went back. Send your message to go on from there.'
            : 'When you send this, the chat goes on from here. What came after stays readable as an earlier version.'}</span>
        <button type="button" className="icon-btn" aria-label="Cancel the edit" title="Cancel the edit" disabled={going} onClick={onCancel}><Icon name="close" size={14} /></button>
      </div>
      {!edit.went && (
        <fieldset disabled={going}>
          <legend className="sr-only">What goes back</legend>
          <label><input type="radio" name={id} checked={!edit.withFiles} onChange={() => onFiles(false)} /><span>Only the chat</span></label>
          <label data-off={!n || undefined}>
            <input type="radio" name={id} checked={edit.withFiles} disabled={!n} aria-describedby={why ? `${id}-why` : undefined} onChange={() => onFiles(true)} />
            <span>{n ? `The chat and ${filesWords(n)}` : 'The chat and its files'}{!look && <span className="faint"> Looking at the files...</span>}
              {why && <span id={`${id}-why`} className="faint edit-bar-why">{why}</span>}
              {n > 0 && <span className="faint edit-bar-why">You see the list before anything changes.</span>}</span>
          </label>
        </fieldset>
      )}
      {words.files.length > 0 && <p className="faint">Goes with it again: {words.files.map((path) => path.split(/[\\/]/).pop()).join(', ')}</p>}
      {words.pictures > 0 && <p className="faint">{count(words.pictures, 'pasted picture')} cannot be sent again from here. Attach {words.pictures === 1 ? 'it' : 'them'} again if the agent needs {words.pictures === 1 ? 'it' : 'them'}.</p>}
    </div>
  );
}

/** Which files go back, before any of them does. */
function AskFiles({ files, onAnswer }: { files: BackFiles; onAnswer: (yes: boolean) => void }) {
  return (
    <Confirm title={`Put ${filesWords(files.count)} back?`}
      body={`${files.folder ? `In ${files.folder}, these` : 'These'} files go back to how they were before your message. You can undo this afterwards. Commits and branches stay as they are.`}
      action="Go back and send" tone="primary" onCancel={() => onAnswer(false)} onConfirm={() => onAnswer(true)}>
      <ul className="back-files" tabIndex={0} aria-label="Files that go back">
        {files.list.map((file) => <li key={file.path}><code>{file.path}</code><span className={file.change === 'goes' || file.later ? 'state-bad' : 'faint'}>{fileWords(file)}</span></li>)}
        {files.count > files.list.length && <li>{files.count - files.list.length} more</li>}
      </ul>
      {backNotes(files).map((note) => <p key={note} className="small back-note">{note}</p>)}
      <p className="small faint">Files that Git ignores are not kept, so they stay as they are.</p>
    </Confirm>
  );
}

function When({ at }: { at: string }) {
  return <span className="faint" title={new Date(at).toLocaleString()}> {useTicking(() => stamp(at))}</span>;
}

/** Where the chat went back: opens what came after. */
function Earlier({ source, chatId, version, event, draw, onUndo }: {
  source: Source;
  chatId: string;
  version: Version;
  /** A message in it to go to. */
  event: string | null;
  draw: (messages: Message[]) => ReactNode;
  onUndo?: (version: Version) => Promise<void>;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [page, setPage] = useState<{ messages: Message[]; before: string | null } | null>(null);
  const [error, setError] = useState('');
  const [undoing, setUndoing] = useState(false);
  const reading = useRef(false);
  const read = useCallback(async (before: string | null) => {
    if (reading.current) return;
    reading.current = true;
    setError('');
    try {
      const reply = await source.command({ type: 'chat_version', session_id: chatId, id: version.id, before }, 'chat_version', 30000);
      const messages = ((reply.events as RawEvent[] | undefined) ?? []).map(messageFromEvent);
      setPage((shown) => ({ messages: before ? [...messages, ...(shown?.messages ?? [])] : messages, before: (reply.before as string | null) ?? null }));
    } catch (cause) { setError(`Could not load this version: ${reason(cause, 'no answer')}.`); }
    reading.current = false;
  }, [source, chatId, version.id]);
  useEffect(() => { if (event) setOpen(true); }, [event]);
  useEffect(() => { if (open && !page) void read(null); }, [open, page, read]);
  const gone = useScrollTo(box, page?.messages, event);
  useEffect(() => { if (gone && page?.before) void read(page.before); }, [gone, page, read]);
  return (
    <div className="earlier" ref={box}>
      <div className="earlier-line">
        <button type="button" className="earlier-open" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name={open ? 'chevronUp' : 'chevronDown'} size={14} />
          <span>Earlier version of this chat{version.messages ? `, ${count(version.messages, 'message')}` : ''}{version.at && <When at={version.at} />}</span>
        </button>
        {version.undo && onUndo && <button type="button" className="btn sm" disabled={undoing} onClick={() => { setUndoing(true); void onUndo(version).finally(() => setUndoing(false)); }}>{undoing ? 'Undoing...' : 'Undo the files'}</button>}
      </div>
      {open && (
        <div className="earlier-body" role="group" aria-label="Earlier version of this chat">
          {error && <p className="notice" role="alert"><span className="grow">{error}</span><button type="button" className="btn sm" onClick={() => void read(page?.before ?? null)}>Retry</button></p>}
          {!page && !error && <p className="faint" role="status">Loading...</p>}
          {page?.before && <button type="button" className="btn sm" onClick={() => void read(page.before)}>Load earlier messages</button>}
          {/* It is only to read: the chat goes on from another place. */}
          {page && <EditFrom.Provider value={null}>{draw(page.messages)}</EditFrom.Provider>}
        </div>
      )}
    </div>
  );
}

/** Goes to message `event` once it is drawn in `box`. True while the messages read so far do not have it. */
function useScrollTo(box: RefObject<HTMLElement | null>, messages: Message[] | undefined, event: string | null): boolean {
  const done = useRef<string | null>(null);
  const here = Boolean(event && messages?.some((m) => m.id === event));
  useEffect(() => {
    if (!event || !here || done.current === event) return undefined;
    const timer = window.setTimeout(() => {
      const el = box.current?.querySelector<HTMLElement>(`[data-event-id="${CSS.escape(event)}"]`);
      // A step inside a folded group has no element of its own.
      (el ?? box.current)?.scrollIntoView({ block: 'center' });
      if (el) ringMessage(el);
      done.current = event;
    }, 50);
    return () => window.clearTimeout(timer);
  }, [box, event, here]);
  return Boolean(event && messages && !here);
}
