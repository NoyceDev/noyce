// Up arrow in the message box brings back what the person sent before, newest first; Down goes
// forward again to what was half-written. The messages themselves are the list (message-history.ts).
import { type KeyboardEvent, type RefObject, useEffect, useState } from 'react';
import type { Message, Source } from '../data/source';
import { drafts, inWindow, type SentStart } from '../ui/drafts';
import { shownName } from '../ui/send-to-agent';
import { cursorOnLine, dataUrlFile, type Earlier, fromMessages, isPasteName, merge, pastedText, sentAs } from './message-history';

/** What the box holds: words and attached files. */
export interface Held { text: string; files: File[] }

interface Walk {
  /** Whose list this is: the chat's own, or the new chat's project. */
  scope: string;
  /** -1 is what was half-written; 0 the newest message sent. */
  at: number;
  list: Earlier[];
  /** What was half-written (-1), and what the person changed in messages brought back. */
  slots: Map<number, Held>;
  /** What was put in the box for this place, to tell an edit from it. */
  shown: Held;
  /** What the box holds now, for when it is closed and opened again. */
  live: Held;
  /** The oldest message looked at; the chat may hold more before it. */
  before?: string;
  fetching?: boolean;
}

const walkOf = (draftKey: string) => inWindow.walks.get(draftKey) as Walk | undefined;

/** What a box that opens again shows, when it was closed while going through earlier messages. */
export function recalledAt(draftKey: string): Held | undefined {
  const walk = walkOf(draftKey);
  return walk && walk.at >= 0 ? walk.live : undefined;
}

export function useRecall({ source, sessionId, place, history, draftKey, area, text, files, setFiles, setTextState, onError }: {
  source: Source;
  sessionId?: string;
  /** The folder or repository a new chat starts in. */
  place: string;
  /** The open chat's messages, oldest first. */
  history?: Message[] | null;
  draftKey: string;
  area: RefObject<HTMLTextAreaElement | null>;
  text: string;
  files: File[];
  setFiles: (next: File[] | ((current: File[]) => File[])) => void;
  setTextState: (text: string) => void;
  onError: (message: string) => void;
}) {
  // What this window sent is kept per chat or project. A walk is already per box, and a chat that
  // goes by a new key takes its walk with it.
  const sentKey = sessionId ? draftKey : `new:${place}`;
  const scope = sessionId ? 'chat' : sentKey;
  const [restoring, setRestoring] = useState(false);
  // Read out to a screen reader: a text box that changes by itself is not announced.
  const [said, setSaid] = useState('');
  useEffect(() => {
    const walk = walkOf(draftKey);
    if (walk) walk.live = { text, files };
  }, [draftKey, text, files]);

  /** Whether what is typed is the chat's draft: not while something half-written is set aside. */
  const keepsDraft = (key = draftKey) => {
    const walk = walkOf(key);
    return !walk || walk.at < 0 || !walk.slots.get(-1)?.text;
  };

  const show = (walk: Walk, held: Held) => {
    walk.shown = held;
    walk.live = held;
    const el = area.current;
    if (el) { el.value = held.text; el.setSelectionRange(held.text.length, held.text.length); }
    if (keepsDraft()) drafts.set(draftKey, held.text);
    setTextState(held.text);
    setFiles(held.files);
  };

  const listFor = (): Earlier[] => {
    const here = (inWindow.sent.get(sentKey) ?? []).map((it) => ({ ...it, paths: it.paths ?? [] }));
    const saved = sessionId
      ? fromMessages(history ?? [], sessionId)
      : drafts.sent(place).map((it: SentStart) => ({ ...it, paths: it.paths ?? [] }));
    return merge(saved, here);
  };

  /** A message's pictures and large pastes, read back from the computer that has them. */
  const bringBack = async (entry: Earlier): Promise<{ files: File[]; missing: number }> => {
    const found: File[] = [];
    let missing = 0;
    for (const path of entry.paths) {
      try {
        const reply = await source.command({ type: 'repo_file', session_id: entry.chat, path }, 'repo_file', 30000);
        if (typeof reply.data_url === 'string') found.push(dataUrlFile(reply.data_url, shownName(path)));
        else if (isPasteName(path) && typeof reply.content === 'string' && reply.truncated !== true) {
          const file = new File([reply.content], shownName(path), { type: 'text/plain' });
          pastedText.set(file, reply.content);
          found.push(file);
        } else missing++;
      } catch { missing++; }
    }
    for (let index = 0; index < (entry.images?.count ?? 0); index++) {
      try {
        const reply = await source.command({ type: 'chat_image', session_id: entry.chat, event_id: entry.images!.event, index }, 'chat_image', 30000);
        const url = String(reply.data_url);
        found.push(dataUrlFile(url, `Image ${index + 1}.${/^data:image\/(\w+)/.exec(url)?.[1] ?? 'png'}`));
      } catch { missing++; }
    }
    return { files: found, missing };
  };

  const go = (walk: Walk, next: number) => {
    const el = area.current;
    if (!el) return;
    if (el.value !== walk.shown.text || files !== walk.shown.files) walk.slots.set(walk.at, { text: el.value, files });
    walk.at = next;
    const slot = walk.slots.get(next);
    const entry = walk.list[next];
    const held = slot ?? { text: entry.text, files: entry.files ?? [] };
    setRestoring(false);
    onError('');
    show(walk, held);
    setSaid(next < 0 ? 'Back to what you were writing.' : `Earlier message: ${held.text.slice(0, 200) || 'attached files only'}`);
    // Back where it began, with nothing changed on the way: nothing to remember.
    if (next < 0 && walk.slots.size === 1) inWindow.walks.delete(draftKey);
    if (slot || next < 0 || entry.files || !(entry.paths.length || entry.images)) return;
    setRestoring(true);
    void bringBack(entry).then(({ files: found, missing }) => {
      if (!missing) entry.files = found;
      if (walkOf(draftKey) !== walk || walk.shown !== held) return;
      setRestoring(false);
      walk.shown = { text: held.text, files: found };
      setFiles((current) => (current.length ? [...found, ...current] : found));
      if (missing) onError(`${missing === 1 ? 'One attached file' : `${missing} attached files`} of this message could not be brought back. It may have been removed, or the computer is not connected.`);
    });
  };

  /** Reads further back in the chat until there is one more message of the person's, or none. */
  const older = async (walk: Walk) => {
    const at = walk.at;
    const was = area.current?.value;
    walk.fetching = true;
    try {
      for (let page = 0; page < 10 && walk.before && !walk.list[at + 1]; page++) {
        const messages = await source.messages(sessionId!, walk.before);
        walk.before = messages[0]?.id;
        // One sent from this window is listed already.
        walk.list.push(...fromMessages(messages, sessionId!).filter((it) => !walk.list.some((have) => have.text === it.text && Math.abs(have.at - it.at) < 5 * 60_000)));
      }
    } catch {
      // Not reachable now: the next press asks again.
    } finally {
      walk.fetching = false;
    }
    // Typed or moved on while waiting: the box is left alone.
    if (walkOf(draftKey) !== walk || walk.at !== at || area.current?.value !== was) return;
    if (walk.list[at + 1]) go(walk, at + 1);
    else if (at < 0 && walk.slots.size === 1) inWindow.walks.delete(draftKey);
  };

  /** Up and Down. True when the key was taken; `menuOpen` keeps it for the menu. */
  const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>, menuOpen: boolean): boolean => {
    const up = event.key === 'ArrowUp';
    if (!up && event.key !== 'ArrowDown') return false;
    const el = event.currentTarget;
    if (menuOpen || event.shiftKey || event.altKey || event.ctrlKey || event.metaKey || event.nativeEvent.isComposing) return false;
    if (el.selectionStart !== el.selectionEnd || !cursorOnLine(el, el.selectionStart, up ? 'first' : 'last')) return false;
    let walk = walkOf(draftKey);
    if (!up) {
      if (!walk || walk.scope !== scope || walk.at < 0) return false;
      event.preventDefault();
      go(walk, walk.at - 1);
      return true;
    }
    if (!walk || walk.scope !== scope) {
      const now = { text: el.value, files };
      const aside = walk?.slots.get(-1) ?? now;
      walk = { scope, at: -1, list: listFor(), slots: new Map([[-1, aside]]), shown: now, live: now, before: before() };
    }
    if (!walk.list[walk.at + 1] && !walk.before) return false;
    event.preventDefault();
    inWindow.walks.set(draftKey, walk);
    if (walk.list[walk.at + 1]) go(walk, walk.at + 1);
    else if (!walk.fetching) void older(walk);
    return true;
  };

  /** A message is being sent: the walk ends, and what was set aside for it comes back. */
  const end = (): Held | null => {
    const walk = walkOf(draftKey);
    inWindow.walks.delete(draftKey);
    setRestoring(false);
    setSaid('');
    return walk && walk.scope === scope && walk.at >= 0 ? walk.slots.get(-1) ?? null : null;
  };

  const before = () => (sessionId ? history?.find((m) => !m.id.startsWith('local-'))?.id : undefined);

  /** The send did not happen: the message is in the box again, and Down still leads to `aside`. */
  const again = (aside: Held, sent: Held) => {
    const list = [{ text: sent.text, at: Date.now(), paths: [], files: sent.files }, ...listFor()];
    const walk: Walk = { scope, at: 0, list, slots: new Map([[-1, aside], [0, sent]]), shown: sent, live: sent, before: before() };
    inWindow.walks.set(draftKey, walk);
    show(walk, sent);
  };

  /** The send did not happen while the person was already going through earlier messages: it
   * waits where what was half-written does, if nothing is there. */
  const giveBack = (sent: Held) => {
    const walk = walkOf(draftKey);
    const aside = walk?.slots.get(-1);
    if (!walk || walk.at < 0 || aside?.text || aside?.files.length) return;
    walk.slots.set(-1, sent);
    drafts.set(draftKey, sent.text);
  };

  /** Keeps a delivered message. `start` says which chat a new-chat box started, and with what. */
  const sent = (message: Held, start?: { chat: string; body: string }) => {
    const entry = { text: message.text.trim(), at: Date.now(), chat: start?.chat ?? sessionId };
    inWindow.sent.set(sentKey, [{ ...entry, files: message.files }, ...(inWindow.sent.get(sentKey) ?? [])].slice(0, 30));
    if (!sessionId) drafts.addSent(place, { ...entry, paths: start ? sentAs(start.body).paths : [] });
  };

  const walk = walkOf(draftKey);
  return {
    keyDown, keepsDraft, end, again, giveBack, sent, said, restoring,
    /** The box shows an earlier message unchanged: "/" and "@" menus stay shut over it. */
    recalled: Boolean(walk && walk.scope === scope && walk.at >= 0 && text === walk.shown.text),
  };
}
