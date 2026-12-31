import { shownName } from '../ui/send-to-agent';
import { readDataUrl } from '../ui/attachment-upload';
export { withAttachments } from '../ui/attachment-upload';
import { buildListGallery, cacheBounded, type ImageGallery } from '../data/image-gallery';
import { MetaState } from '../ui/MetaState';
import { agentTerminalAvailable, terminalNote } from './terminal-note';
import { attachmentPreviewKind, browserDraws, collectSessionSources, splitAttachmentsText } from '../shell/sources';
import { OpenExternalFile } from '../ui/OpenExternalFile';
import { openLink, showLinkMenu } from '../ui/links';
import { linksOnRow } from '../ui/terminal-links.mjs';
import { isRemoteChat } from '../shell/RemoteSession';
// Everything a chat can do beyond messages: the agent terminal, files, artifacts, the
// queue and schedules, folder setup, resume and worktree actions. Every call goes through
// source.command, the desktop's one protocol, so desktop, web and phone behave the same.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useViewportMenu } from '../ui/use-viewport-menu';
import type { Chat, Reply, Source } from '../data/source';
import { commandReply } from '../data/source';
import { announceSshAttached, SSH_ATTACHED } from '../data/machines';
import { canUseTerminalPush, startTerminalTransport } from '../data/terminal-push';
import { Confirm } from '../ui/Confirm';
import { useFocusTrap } from '../ui/focus-trap';
import { Select, SelectOption } from '../ui/Select';
import { GitConflicts } from '../ui/GitConflicts';
import type { RepoState } from '../ui/git-actions';
import { when, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import type { ReadFile } from '../ui/DocumentView';
import { FileContents } from '../ui/FileContents';
import type { LoadPicture } from '../ui/MarkdownHtml';
import { ImageViewer } from '../ui/ImageViewer';
import type { EditorPick } from '../ui/SendToAgent';
import { MonacoEditor, type MonacoDiagnostic } from '../ui/MonacoEditor';
import { saveToDevice } from '../ui/save';
import { readTextSize, watchEffectiveTheme } from '../../lib/theme';
import { LoadError, LoadingState, SkRows } from '../ui/Skeleton';
import { unwrapWholePaste } from '../ui/side-chat';
import { conversationKey } from '../data/snapshot-chats';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

const str = (v: unknown, fallback = '') => (typeof v === 'string' ? v : fallback);

/**
 * A chat with no project folder (started outside any repository) is a normal state, not a failure:
 * its folder-based panels show this calmly instead of a red error with a Retry that cannot work.
 */
export const hasNoFolder = (message: string) => /no (workspace|project) folder/i.test(message);

/* ---------- Setup: trust the folder, finish sign-in, limit reached ---------- */

export interface Setup {
  blocker: 'trust_folder' | 'setup' | 'permission' | null;
  folder: string;
  agent: string;
  limitMessage: string;
  nativeTerminal: boolean;
  busy: boolean | null;
  /** When this reading was taken. A `busy: false` from before a message was sent says nothing
   * about the turn that message started, and hiding the Stop button on it left a send with no
   * sign anything was happening until the next poll. */
  at: number;
  /** Why this agent's prompt is answered in its terminal, from the shared prompt route. */
  fallbackReason: string;
  /** Plan mode, when the agent offers one: whether turns start in it. Null when it has none. */
  planMode: boolean | null;
  /** This agent suggests the next message by itself (`capabilities.suggestions`). */
  suggests: boolean;
  /** The message it suggests now, while it offers one; empty otherwise. */
  suggestion: string;
}

export function useSetup(source: Source, chat: Chat): [Setup | null, () => void] {
  const [setup, setSetup] = useState<Setup | null>(null);
  const load = useCallback(() => {
    if (source.connection && source.connection.state !== 'ready') return Promise.resolve();
    // Stamped when the request goes out, not when it lands: `busy` describes the agent at the
    // moment it was sampled, and a reply that arrives after a message was sent still describes
    // the moment before it. Stamping on arrival made a fresh send look already finished.
    const asked = Date.now();
    source.command({ type: 'setup', session_id: chat.id }, 'setup')
      .then((r) => setSetup({
        blocker: (r.blocker as Setup['blocker']) || null,
        busy: typeof r.busy === 'boolean' ? r.busy : r.hosted === false && chat.hostedId ? false : null,
        at: asked,
        folder: str(r.folder),
        agent: str(r.agent, 'The agent'),
        limitMessage: str(r.limit_message),
        // Setup for a bound PTY reports no protocol turn state. Unbound replies omit both fields.
        nativeTerminal: r.native_terminal === true || (r.native_terminal === undefined && typeof r.agent === 'string' && r.busy === null),
        fallbackReason: str((r.route as { fallback_reason?: unknown } | undefined)?.fallback_reason),
        planMode: typeof (r.plan_mode as { on?: unknown } | null | undefined)?.on === 'boolean' ? Boolean((r.plan_mode as { on: boolean }).on) : null,
        suggests: (r.capabilities as { suggestions?: unknown } | undefined)?.suggestions === true,
        suggestion: str(r.suggestion),
      }))
      .catch(() => setSetup(null));
  }, [source, chat.id, chat.hostedId]);
  const waiting = Boolean(setup?.blocker);
  const suggests = Boolean(setup?.suggests);
  const suggested = Boolean(setup?.suggestion);
  // A different chat's reading says nothing about this one, and keeping it would judge the new
  // chat by the old chat's turn for a whole round-trip.
  const conversation = conversationKey(chat);
  useEffect(() => { setSetup(null); }, [conversation]);
  useEffect(() => {
    load();
    // A suggestion on show is read again sooner: the agent may stop offering it.
    const t = window.setInterval(load, waiting ? 2000 : chat.state === 'idle' && !suggested ? 15000 : 4000);
    return () => window.clearInterval(t);
  }, [load, chat.state, waiting, suggested]);
  // The agent writes its suggestion in the seconds after its turn.
  useEffect(() => {
    if (!suggests || chat.state !== 'idle') return;
    const timers = [2000, 5000].map((ms) => window.setTimeout(load, ms));
    return () => timers.forEach((timer) => window.clearTimeout(timer));
  }, [load, chat.state, suggests]);
  return [setup, load];
}

export function SetupNotice({ source, chat, setup, onDone, onTerminal }: { source: Source; chat: Chat; setup: Setup; onDone: () => void; onTerminal: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  if (setup.blocker === 'trust_folder') {
    return (
      <div className="notice" role="status">
        <span className="grow">{setup.agent} needs you to trust <b>{setup.folder || 'this folder'}</b> before it can start.</span>
        <button type="button" className="btn primary" disabled={busy} onClick={() => {
          setBusy(true); setError('');
          source.command({ type: 'trust_folder', session_id: chat.id }, 'trust_folder_ack').then(onDone).catch((e: Error) => setError(e.message)).finally(() => setBusy(false));
        }}>{busy ? 'Trusting...' : 'Trust folder'}</button>
        {error && <span className="error" role="alert">{error}</span>}
      </div>
    );
  }
  if (setup.blocker === 'permission') {
    // Asked in the agent's own terminal, so only an answer there lets it continue.
    return (
      <div className="notice" role="alert">
        <span className="grow"><b>{setup.agent} is waiting for your permission.</b> It asked in its terminal and will not continue until you answer there.{setup.fallbackReason && <span className="set-desc"> No card here: {setup.fallbackReason}.</span>}</span>
        <button type="button" className="btn primary" onClick={onTerminal}>Answer in terminal</button>
      </div>
    );
  }
  if (setup.blocker === 'setup') {
    return (
      <div className="notice" role="status">
        <span className="grow"><b>{setup.agent} is waiting for you.</b> Respond to the prompt in its terminal to continue.{setup.fallbackReason && <span className="set-desc"> No card here: {setup.fallbackReason}.</span>}</span>
        <button type="button" className="btn primary" onClick={onTerminal}>Answer in terminal</button>
      </div>
    );
  }
  if (setup.limitMessage) return <div className="notice" role="status"><span className="grow">{setup.limitMessage}</span></div>;
  return null;
}

/** Plan mode toggle, shown only for an agent that offers one (decided by its capability). */
export function PlanModeToggle({ source, chat, on, onChanged, onError }: { source: Source; chat: Chat; on: boolean; onChanged: () => void; onError: (message: string) => void }) {
  const [busy, setBusy] = useState(false);
  const label = busy ? 'Switching...' : on ? 'Plan mode on' : 'Plan mode';
  return (
    <button type="button" className="btn plan-toggle" aria-pressed={on} aria-label={label} disabled={busy}
      title={on ? 'Plan mode is on: the agent plans and asks before it changes anything' : 'Turn on plan mode: the agent plans and asks before it changes anything'}
      onClick={() => {
        setBusy(true);
        source.command({ type: 'plan_mode', session_id: chat.id, on: !on }, 'plan_mode_ack')
          .then(onChanged)
          .catch((e: Error) => onError(`Could not ${on ? 'turn off' : 'turn on'} plan mode: ${reason(e, 'no answer')}. Nothing changed; try again.`))
          .finally(() => setBusy(false));
      }}>
      <Icon name="plan" size={15} /><span className="sr-only">{label}</span>
    </button>
  );
}

/* ---------- Agent terminal ---------- */

type XTerm = { options: { theme?: Record<string, string> }; open: (el: HTMLElement) => void; write: (d: Uint8Array | string, callback?: () => void) => void; scrollToBottom: () => void; scrollToLine: (line: number) => void; reset: () => void; dispose: () => void; onData: (fn: (d: string) => void) => void; cols: number; rows: number; resize: (cols: number, rows: number) => void; loadAddon: (a: unknown) => void; modes?: { applicationCursorKeysMode?: boolean };
  attachCustomKeyEventHandler: (fn: (e: KeyboardEvent) => boolean) => void; getSelection: () => string; hasSelection: () => boolean; clearSelection: () => void; paste: (text: string) => void;
  input: (data: string) => void; textarea?: HTMLTextAreaElement;
  buffer: { active: { viewportY: number; baseY: number; getLine: (y: number) => { isWrapped: boolean; getCell: (x: number) => { getChars: () => string } | undefined } | undefined } };
  registerLinkProvider: (provider: { provideLinks: (line: number, give: (links: TermLink[] | undefined) => void) => void }) => void };
type TermLink = { text: string; range: { start: { x: number; y: number }; end: { x: number; y: number } } } & TermLinkActs;
type TermLinkActs = { activate: (event: MouseEvent, url: string) => void; hover: (event: MouseEvent, url: string) => void; leave: () => void };

/** Keys a phone keyboard lacks, with what each sends (arrows depend on the terminal's cursor mode). */
const TERM_KEYS: { key: string; label: string; name: string }[] = [
  { key: 'esc', label: 'Esc', name: 'Escape' },
  { key: 'tab', label: 'Tab', name: 'Tab' },
  { key: 'shift-tab', label: 'Shift Tab', name: 'Shift Tab' },
  { key: 'up', label: '↑', name: 'Up arrow' },
  { key: 'down', label: '↓', name: 'Down arrow' },
  { key: 'left', label: '←', name: 'Left arrow' },
  { key: 'right', label: '→', name: 'Right arrow' },
  { key: 'enter', label: 'Enter', name: 'Enter' },
  { key: 'ctrl-c', label: 'Ctrl C', name: 'Control C' },
];
function keySequence(key: string, appCursor: boolean): string {
  const arrow = (c: string) => (appCursor ? `\x1bO${c}` : `\x1b[${c}`);
  switch (key) {
    case 'esc': return '\x1b';
    case 'tab': return '\t';
    case 'shift-tab': return '\x1b[Z';
    case 'up': return arrow('A');
    case 'down': return arrow('B');
    case 'right': return arrow('C');
    case 'left': return arrow('D');
    case 'enter': return '\r';
    case 'ctrl-c': return '\x03';
    default: return '';
  }
}
type TerminalFit = { proposeDimensions: () => { cols: number; rows: number } | undefined };
type XTermGlobal = { Terminal: new (o: Record<string, unknown>) => XTerm; FitAddon?: { FitAddon: new () => TerminalFit } };

let xtermLoad: Promise<XTermGlobal> | null = null;
/** xterm ships as a vendored file on both the daemon and the website; load it on first use. */
function loadXterm(): Promise<XTermGlobal> {
  xtermLoad ??= new Promise((resolve, reject) => {
    const css = document.createElement('link');
    css.rel = 'stylesheet';
    css.href = '/vendor/xterm.css';
    document.head.appendChild(css);
    const add = (src: string) => new Promise<void>((ok, fail) => {
      const s = document.createElement('script');
      s.src = src; s.onload = () => ok(); s.onerror = () => fail(new Error('The terminal could not load.'));
      document.head.appendChild(s);
    });
    add('/vendor/xterm.js').then(() => add('/vendor/xterm-addon-fit.js').catch(() => undefined)).then(() => resolve(window as unknown as XTermGlobal)).catch(reject);
  });
  return xtermLoad;
}

/** A live terminal: the agent's own, or a plain shell in the chat's folder (`workspace`). */
/** One live terminal, drawn with xterm and fed by `terminal_screen`. */
export function XTermView({ source, terminalId }: { source: Source; terminalId: string }) {
  const host = useRef<HTMLDivElement>(null);
  const [error, setError] = useState('');
  const [pushReady, setPushReady] = useState(() => canUseTerminalPush(source));
  useEffect(() => {
    setPushReady(canUseTerminalPush(source));
    return source.connection?.onChange(() => setPushReady(canUseTerminalPush(source)));
  }, [source]);
  // Set once the terminal is up; sends one of TERM_KEYS through the same ordered input as typing.
  const sendKey = useRef<(key: string) => void>(() => undefined);
  const retryInput = useRef<() => void>(() => undefined);
  const reattach = useRef<() => void>(() => undefined);
  useEffect(() => {
    let alive = true;
    let term: XTerm | null = null;
    let stopTheme = () => {};
    let fit: TerminalFit | null = null;
    let transport: ReturnType<typeof startTerminalTransport> | null = null;
    let onContextMenu: ((e: MouseEvent) => void) | null = null;
    const hostEl = host.current;
    // The agent draws for one size. The viewer that opened the terminal, typed in it last or whose own
    // pane changed size sets it; the others take that size. Sending the size on every poll made two
    // viewers (a laptop and a phone) resize the agent back and forth, which garbled both screens.
    let claim = true;
    // A scrollbar appearing after taking a wider size must not count as this viewer resizing.
    let seen = '';
    const toLatest = () => { if (alive) term?.scrollToBottom(); };
    // Someone who scrolled up to read stays there while the agent writes. Going back down, or typing,
    // follows the newest output again.
    const atLatest = () => { const it = term?.buffer.active; return !it || it.viewportY >= it.baseY; };
    let following = true;
    // How much is still being drawn, and the line someone was reading when a redraw began.
    let drawing = 0;
    let reading = 0;
    const followLatest = () => {
      if (!drawing) following = atLatest();
      if (following) toLatest();
    };
    const paneObserver = new MutationObserver(followLatest);
    const observer = new ResizeObserver(([entry]) => {
      const size = `${(entry.target as HTMLElement).offsetWidth}x${(entry.target as HTMLElement).offsetHeight}`;
      if (size === seen) return;
      const first = !seen;
      seen = size;
      followLatest();
      if (first) return;
      claim = true;
      transport?.resize();
    });
    const id = terminalId;
    // Keys go out strictly in the order they were typed: one request at a time, and whatever was typed
    // while it was on its way goes in the next one. Separate requests in flight together can arrive in
    // any order, which typed "hey" into the agent as "yeh". Wired before xterm finishes loading so
    // taps on the touch key bar right after opening are never dropped.
    let pending = '';
    let sending = false;
    // A chunk that failed keeps its id, so sending it again cannot type it twice.
    let failed: { text: string; id: string } | null = null;
    const flush = () => {
      if (sending || !alive) return;
      if (!failed && !pending) return;
      // The computer takes at most 4096 bytes at once: a long paste goes in pieces, in order.
      let chunk = failed;
      if (!chunk) {
        let end = Math.min(pending.length, 1024);
        if (end < pending.length && /[\uD800-\uDBFF]/.test(pending[end - 1])) end -= 1;
        chunk = { text: pending.slice(0, end), id: `t-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}` };
        pending = pending.slice(end);
      }
      const sendingChunk = chunk;
      failed = null;
      sending = true;
      source.command({ type: 'terminal_input', session_id: id, text: sendingChunk.text, request_id: sendingChunk.id }, 'terminal_input_ack')
        .then(() => { setError(''); sending = false; transport?.nudge(); flush(); })
        .catch((e: Error) => {
          sending = false;
          failed = sendingChunk;
          const waiting = sendingChunk.text.length + pending.length;
          setError(`${waiting} typed character${waiting === 1 ? ' was' : 's were'} not sent: ${e.message} They are kept and go out when you type again or press Reattach.`);
        });
    };
    retryInput.current = flush;
    sendKey.current = (key) => {
      const seq = keySequence(key, Boolean(term?.modes?.applicationCursorKeysMode));
      if (seq) { following = true; toLatest(); pending += seq; claim = true; flush(); }
    };
    loadXterm().then((x) => {
      if (!alive || !host.current) return;
      const colors = () => { const { color, backgroundColor } = getComputedStyle(host.current!); return { background: backgroundColor, foreground: color, cursor: color }; };
      // The address under the pointer, for the right-click menu.
      let pointed = '';
      const links: TermLinkActs = {
        // Over Settings or a sheet a chat's Browser pane would open out of sight.
        activate: (event, url) => { if (event.button === 0) openLink(url, { external: modifierHeld(event) || Boolean(hostEl?.closest('[aria-modal="true"], [role="dialog"]')) }); },
        hover: (_, url) => { pointed = url; if (hostEl) hostEl.title = 'Click to open. Ctrl or Cmd and click for your own browser, right-click for more.'; },
        leave: () => { pointed = ''; hostEl?.removeAttribute('title'); },
      };
      term = new x.Terminal({ fontSize: 13 * Number(readTextSize()), fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace', cursorBlink: true, scrollback: 5000, convertEol: false, theme: colors(), linkHandler: links });
      stopTheme = watchEffectiveTheme(() => { if (term && host.current) term.options.theme = colors(); });
      if (x.FitAddon) { fit = new x.FitAddon.FitAddon(); term.loadAddon(fit); }
      term.open(host.current);
      term.registerLinkProvider({
        provideLinks: (line, give) => {
          const cols = term?.cols ?? 0;
          const row = (y: number) => {
            const it = term?.buffer.active.getLine(y);
            // One character for each cell: what takes more room is never part of an address.
            return it && { wrapped: it.isWrapped, text: Array.from({ length: cols }, (_, x) => { const c = it.getCell(x)?.getChars() ?? ''; return c.length === 1 ? c : ' '; }).join('') };
          };
          const found = linksOnRow(row, line - 1, cols);
          give(found.length ? found.map((it) => ({ ...links, text: it.url, range: { start: { x: it.start.x + 1, y: it.start.y + 1 }, end: { x: it.end.x + 1, y: it.end.y + 1 } } })) : undefined);
        },
      });
      const pane = host.current.closest('[data-pane]');
      if (pane) paneObserver.observe(pane, { attributes: true, attributeFilter: ['style'] });
      observer.observe(host.current, { box: 'border-box' });
      term.onData((text) => { following = true; toLatest(); pending += text; claim = true; flush(); });
      // Copy and paste the way Windows Terminal does: Ctrl+C copies a selection and interrupts
      // otherwise, Ctrl+V, Ctrl+Shift+V and Shift+Insert paste, and right-click copies a selection
      // or pastes. Cmd does the same on a Mac.
      const copySelection = () => {
        const text = term?.getSelection() ?? '';
        if (!text) return false;
        void navigator.clipboard?.writeText(text).catch(() => setError('Noyce could not copy to the clipboard. Select the text again and press Ctrl+Shift+C.'));
        term?.clearSelection();
        return true;
      };
      const pasteClipboard = () => {
        const read = navigator.clipboard?.readText?.();
        if (!read) { setError('This browser does not let Noyce read the clipboard. Press Ctrl+V to paste.'); return; }
        read.then((text) => { if (text) term?.paste(text); }).catch(() => setError('Noyce could not read the clipboard. Press Ctrl+V to paste.'));
      };
      // An Android keyboard sends each key as keydown 229 followed by the text in an input event.
      // xterm compares the whole textarea before and after on a timer, so keys that arrive before
      // the timer runs are sent again ("hello" became "hellellolloloo"). Send the input's own text.
      let imeKey = false;
      const onImeInput = (e: Event) => {
        const ev = e as InputEvent;
        if (!imeKey || ev.isComposing) return;
        if (ev.inputType === 'insertText' && ev.data) term?.input(ev.data);
        else if (ev.inputType === 'deleteContentBackward') term?.input('\x7f');
      };
      term.textarea?.addEventListener('input', onImeInput);
      term.attachCustomKeyEventHandler((e) => {
        if (e.type === 'keyup') imeKey = false;
        if (e.type === 'keydown' && e.keyCode === 229 && !e.isComposing) { imeKey = true; return false; }
        if (e.type !== 'keydown') return true;
        const key = e.key.toLowerCase();
        const mod = e.ctrlKey || e.metaKey;
        if (mod && key === 'c') {
          if (copySelection()) { e.preventDefault(); return false; }
          // Plain Ctrl+C with nothing selected is the interrupt; Ctrl+Shift+C and Cmd+C only copy.
          return !e.shiftKey && !e.metaKey;
        }
        if ((mod && key === 'v') || (e.shiftKey && key === 'insert')) {
          // The browser's own paste lands in xterm and keeps bracketed paste. A Mac window without
          // an Edit menu has no Cmd+V paste, so read the clipboard there.
          if (e.metaKey) { e.preventDefault(); pasteClipboard(); }
          return false;
        }
        return true;
      });
      // On a Mac xterm selects the word under a right-click; what counts is what was selected before.
      let selected = false;
      onContextMenu = (e: MouseEvent) => {
        if (e.eventPhase === Event.CAPTURING_PHASE) { selected = Boolean(term?.hasSelection()); return; }
        e.preventDefault();
        if (pointed && !selected) showLinkMenu(pointed, e.clientX, e.clientY);
        else if (!copySelection()) pasteClipboard();
      };
      host.current.addEventListener('contextmenu', onContextMenu, true);
      host.current.addEventListener('contextmenu', onContextMenu);
      transport = startTerminalTransport({
        source,
        sessionId: id,
        getSizing: () => {
          if (!claim || !term) return {};
          claim = false;
          return fit?.proposeDimensions() ?? { cols: term.cols, rows: term.rows };
        },
        onFrame: (bytes, meta) => {
          if (!alive || !term) return;
          if (!drawing) { following = atLatest(); reading = term.buffer.active.viewportY; }
          // Draw at the size the agent drew for, before writing what it drew.
          if (typeof meta.cols === 'number' && typeof meta.rows === 'number' && (meta.cols !== term.cols || meta.rows !== term.rows)) term.resize(meta.cols, meta.rows);
          if (meta.reset) term.reset();
          if (bytes && bytes.length) {
            const redrawn = Boolean(meta.reset);
            drawing += 1;
            term.write(bytes, () => {
              drawing -= 1;
              if (!alive) return;
              if (following) toLatest();
              // Everything was drawn anew: back to the line that was read.
              else if (redrawn) term?.scrollToLine(reading);
            });
          } else if (meta.resized && following) toLatest();
        },
        onError: (msg) => { if (alive) setError(msg); },
        onSizingRejected: () => { claim = true; },
      });
      reattach.current = () => {
        claim = true;
        transport?.reattach();
      };
    }).catch((e: Error) => setError(e.message));
    return () => { alive = false; sendKey.current = () => undefined; reattach.current = () => undefined; retryInput.current = () => undefined; transport?.stop(); observer.disconnect(); paneObserver.disconnect(); stopTheme(); if (onContextMenu) { hostEl?.removeEventListener('contextmenu', onContextMenu, true); hostEl?.removeEventListener('contextmenu', onContextMenu); } term?.dispose(); };
  }, [source, terminalId, pushReady]);
  // An SSH chat reattached from its chat card: connect again without another tap.
  useEffect(() => {
    const onAttached = (e: Event) => {
      if ((e as CustomEvent<string>).detail !== terminalId) return;
      setError('');
      reattach.current();
      retryInput.current();
    };
    window.addEventListener(SSH_ATTACHED, onAttached);
    return () => window.removeEventListener(SSH_ATTACHED, onAttached);
  }, [terminalId]);
  // A detached SSH agent needs its machine reattached first; anything else only reconnects the stream.
  const ssh = /^ssh-\d+$/.test(terminalId);
  const reconnect = () => {
    if (!ssh) { reattach.current(); retryInput.current(); return; }
    setError('Reattaching...');
    source.command({ type: 'ssh_reattach', session_id: terminalId }, 'ssh_reattached', 60000)
      .then(() => announceSshAttached(terminalId))
      .catch((e: Error) => setError(`Could not reattach: ${reason(e, 'no answer')}. The shell may have ended; open a new one.`));
  };

  return (
    <>
      {error && (
        <p className="term-note" role="alert">
          <span className="grow">{error}</span>
          <button type="button" className="btn sm" onClick={reconnect}>Reattach</button>
        </p>
      )}
      <div ref={host} className="term-host" />
      {/* Shown on touch screens. A press must not take focus, or the phone keyboard closes. */}
      <div className="term-keys" role="toolbar" aria-label="Terminal keys">
        {TERM_KEYS.map((k) => (
          <button key={k.key} type="button" className="term-key" aria-label={k.name} onPointerDown={(e) => e.preventDefault()} onClick={() => sendKey.current(k.key)}>{k.label}</button>
        ))}
      </div>
    </>
  );
}

type ShellChoice = { id: string; label: string };

/**
 * New terminal: lists the shells installed for this folder (PowerShell, cmd, Git Bash, WSL distros,
 * or bash, zsh and fish) and keeps the project's default. Changing the default leaves open shells.
 */
function ShellMenu({ source, chatId, onNew }: { source: Source; chatId: string; onNew: (shell?: string) => void }) {
  const [open, setOpen] = useState(false);
  const [shells, setShells] = useState<ShellChoice[] | null>(null);
  const [fallback, setFallback] = useState('');
  const [message, setMessage] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const box = useRef<HTMLSpanElement>(null);
  const menu = useViewportMenu<HTMLDivElement>(open);
  useEffect(() => {
    if (!open) return;
    let alive = true;
    setMessage('');
    source.command({ type: 'terminal_shells', session_id: chatId }, 'terminal_shells')
      .then((reply) => {
        if (!alive) return;
        const list = Array.isArray(reply.shells) ? (reply.shells as unknown[]).filter((s): s is ShellChoice => typeof (s as ShellChoice)?.id === 'string' && typeof (s as ShellChoice)?.label === 'string') : [];
        setShells(list);
        setFallback(typeof reply.default === 'string' ? reply.default : list[0]?.id ?? '');
      })
      .catch((e: Error) => { if (alive) { setShells([]); setMessage(`Could not list shells: ${reason(e, 'no answer')}. You can still open the default shell.`); } });
    const away = (e: MouseEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') setOpen(false); };
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', key);
    return () => { alive = false; document.removeEventListener('mousedown', away); document.removeEventListener('keydown', key); };
  }, [open, source, chatId]);
  const start = (shell?: string) => { setOpen(false); onNew(shell); };
  const choose = (shell: string) => {
    const before = fallback;
    setFallback(shell);
    source.command({ type: 'terminal_shell_default', session_id: chatId, shell }, 'terminal_shell_default')
      .then(() => say('Saved. New terminals in this project open this shell; open ones keep running.'))
      .catch((e: Error) => { setFallback(before); setMessage(`Could not save the default: ${reason(e, 'no answer')}. The one before is still used; try again.`); });
  };
  return (
    <span ref={box} style={{ position: 'relative' }}>
      <button type="button" className="icon-btn" aria-label="New terminal" title="New terminal" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((v) => !v)}><Icon name="plus" size={16} /></button>
      {open && (
        <div ref={menu} className="menu" role="menu" aria-label="New terminal" style={{ right: 0, top: '100%' }}>
          <div className="label">New terminal</div>
          {shells === null && <p className="small faint" style={{ padding: '6px 12px' }}>Looking for shells...</p>}
          {shells?.length === 0 && !message && <button type="button" role="menuitem" className="menu-item" onClick={() => start()}><span className="grow">Default shell</span></button>}
          {shells?.map((s) => (
            <button key={s.id} type="button" role="menuitem" className="menu-item" onClick={() => start(s.id)}>
              <span className="grow ellipsis">{s.label}</span>
              {s.id === fallback && <span className="sub">Default</span>}
            </button>
          ))}
          {shells && shells.length > 1 && (
            <div className="small" style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '8px 12px 4px' }}>
              <span className="grow faint">Default for this project</span>
              <Select aria-label="Default for this project" value={fallback} onValueChange={choose}>
                {shells.map((s) => <SelectOption key={s.id} value={s.id}>{s.label}</SelectOption>)}
              </Select>
            </div>
          )}
          {message && <p className="small" role="status" style={{ padding: '6px 12px' }}>{message}</p>}
          <Toast of={toast} />
        </div>
      )}
    </span>
  );
}

/**
 * One terminal pane: the agent's own terminal, or one workspace shell (`workspace` with its
 * `terminalId`). Each shell is its own pane, so shells group as tabs or sit side by side like any
 * pane. Hide keeps the process running; End shell stops a workspace shell for good.
 */
export function TerminalPane({ source, chat, workspace = false, terminalId, label, onNew, onClose, onEnded, layoutControl }: { source: Source; chat: Chat; workspace?: boolean; terminalId?: string; label?: string; /** Starts another shell, `shell` naming which (else the project default). */ onNew?: (shell?: string) => void; onClose: () => void; /** A workspace shell was ended. */ onEnded?: () => void; layoutControl?: React.ReactNode }) {
  const chatId = chat.hostedId || chat.id;
  const id = terminalId ?? chatId;
  const title = label ?? (workspace ? 'Workspace terminal' : 'Agent terminal');
  const [error, setError] = useState('');
  const [ending, setEnding] = useState<'ask' | 'busy' | null>(null);
  const canEnd = workspace && Boolean(terminalId);
  // A shell that is already gone (the computer restarted) counts as ended instead of sticking.
  const end = () => {
    setEnding('busy');
    setError('');
    source.command({ type: 'close_workspace_terminal', session_id: chatId, terminal_id: id }, 'close_workspace_terminal_ack')
      .then(() => (onEnded ?? onClose)())
      .catch((e: Error) => (/not open/i.test(e.message) ? (onEnded ?? onClose)() : setError(`Could not end this shell: ${e.message} It is still running. Try End shell again, or type exit in it.`)))
      .finally(() => setEnding(null));
  };
  return (
    <section className="panel term-pane" aria-label={title}>
      <header className="diff-head">
        {layoutControl}
        <span className="grow ellipsis"><b>{title}</b> <span className="faint">{chat.project}</span></span>
        {workspace && onNew && <ShellMenu source={source} chatId={chatId} onNew={onNew} />}
        {canEnd && <button type="button" className="btn sm" disabled={ending === 'busy'} title="Stop this shell and anything running in it" onClick={() => setEnding('ask')}>{ending === 'busy' ? 'Ending...' : 'End shell'}</button>}
        <button type="button" className="icon-btn" aria-label="Hide terminal" title={workspace ? 'Hide. The shell keeps running.' : 'Hide. The agent keeps running.'} onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <p className="term-note small">
        {terminalNote(chat, workspace)}
      </p>
      {error && <p className="term-note" role="alert">{error}</p>}
      {ending === 'ask' && <Confirm
        title={`End ${title}?`}
        body="The shell closes and anything still running in it stops. Other shells and the agent keep running."
        action="End shell"
        onCancel={() => setEnding(null)}
        onConfirm={end}
      />}
      {(workspace || agentTerminalAvailable(chat)) && <XTermView key={id} source={source} terminalId={id} />}
    </section>
  );
}

/* ---------- Files and artifacts ---------- */

export interface Preview { /** Found by name before a large folder's search finished. */ searchIncomplete?: boolean; path: string; name: string; kind: string; language: string; content?: string; dataUrl?: string; revision?: string; truncated: boolean; /** A file in the chat's folder: it can be edited and opened in an IDE. */ inRepo?: boolean; /** Chosen for the next message; the desktop does not have it yet. */ unsent?: boolean; /** Images in the opening scope, with keys that restore thumbnail focus. */ gallery?: ImageGallery; chatGallery?: ImageGallery }

/** Opens a file in the chat's folder for the file pane; rejects when it is not there. */
export function openWorkspaceFile(source: Source, chatId: string, path: string, lookupByName = false): Promise<Preview> {
  return source.command({ type: 'repo_file', session_id: chatId, path, ...(lookupByName ? { lookup_by_name: true } : {}) }, 'repo_file').then((r) => ({ ...toPreview(r), inRepo: r.attachment !== true, ...(r.search_incomplete === true && { searchIncomplete: true }) }));
}

/** Resolves "./a/../b.md" against a folder ("docs") into a path inside the chat's folder, or null if it escapes. */
export function resolveWorkspacePath(href: string, folder = ''): string | null {
  let target = href.split('#')[0].split('?')[0];
  try { target = decodeURIComponent(target); } catch { return null; }
  target = target.replace(/:\d+(:\d+)?$/, '');
  const parts = target.startsWith('/') ? [] : folder.split('/').filter(Boolean);
  for (const part of target.split('/')) {
    if (part === '' || part === '.') continue;
    if (part === '..') { if (!parts.length) return null; parts.pop(); } else parts.push(part);
  }
  return parts.length ? parts.join('/') : null;
}

/**
 * A file:/// link or an absolute path, for the computer to map into the chat's folder or to refuse;
 * null for any other link. "/home/..." is absolute in a WSL chat, and elsewhere when it is in the
 * chat's folder: agents also write "/docs/x.md" for a file of the project.
 */
function absoluteFile(href: string, chat: Chat): string | null {
  if (/^file:\/\//i.test(href) || /^[a-z]:[\\/]/i.test(href)) return href;
  const folder = chat.workspace || '';
  const wsl = /^[\\/]{2}wsl(?:\.localhost|\$)[\\/]/i.test(folder);
  const own = /^\/(?!\/)/.test(folder) && href.startsWith(`${encodeURI(folder.replace(/\/+$/, ''))}/`);
  return /^\/(?!\/)/.test(href) && (wsl || own) ? `file://${href}` : null;
}

/** Loads the pictures a reply or a Markdown file of this chat names. */
export const loadPicture = (source: Source, chat: Chat, folder?: string): LoadPicture => async (href) => {
  const path = absoluteFile(href, chat) ?? resolveWorkspacePath(href, folder);
  const file = path ? await openWorkspaceFile(source, chat.hostedId || chat.id, path) : null;
  return file?.dataUrl?.startsWith('data:image/') ? file.dataUrl : undefined;
};

/** Asks the desktop what the document at `path` says (DocumentView.tsx), or shows and says in a video (MediaView.tsx). */
const loadFile = (source: Source, chatId: string, { path, kind }: Preview): ReadFile => (ask) => {
  const [type, answer] = kind === 'video' || kind === 'audio' ? ['read_media', 'media'] : ['read_document', 'document'];
  return source.command({ type, session_id: chatId, path, ...ask }, answer, 120000);
};

/**
 * What a click on a link inside chat or file text does. The page itself never navigates: a web
 * address opens in a new tab, a path opens in the file pane, and anything else does nothing.
 */
const modifierHeld = (event: unknown) => { const e = event as { ctrlKey?: boolean; metaKey?: boolean }; return Boolean(e.ctrlKey || e.metaKey); };

export function followLink(event: { target: EventTarget | null; preventDefault: () => void }, options: { source: Source; chat: Chat; folder?: string; onOpen: (p: Preview) => void; onBrowser?: (url: string) => void; onError: (message: string) => void; onChoose?: (name: string, paths: string[], open: (path: string) => void) => void }): void {
  const anchor = (event.target as HTMLElement | null)?.closest?.('a');
  if (!anchor) return;
  event.preventDefault();
  const href = (anchor.getAttribute('href') || '').trim();
  const inlineFile = anchor.hasAttribute('data-inline-file');
  if (/^https?:\/\//i.test(href)) { openLink(href, { external: modifierHeld(event), pane: options.onBrowser }); return; }
  const absolute = absoluteFile(href, options.chat);
  if (absolute) {
    openWorkspaceFile(options.source, options.chat.hostedId || options.chat.id, absolute)
      .then(options.onOpen)
      .catch((error: Error) => options.onError(error.message || 'Could not open that file.'));
    return;
  }
  if (href === '' || href.startsWith('#') || (!inlineFile && /^[a-z][a-z0-9+.-]*:/i.test(href))) return;
  const path = resolveWorkspacePath(href, options.folder);
  if (!path) { options.onError("That link points outside this chat's folder."); return; }
  const lookupByName = inlineFile && !href.includes('/');
  const chatId = options.chat.hostedId || options.chat.id;
  const open = (target: string, byName: boolean) => openWorkspaceFile(options.source, chatId, target, byName)
    .then((preview) => {
      options.onOpen(preview);
      // Found before the search budget ran out: another copy deeper down is possible.
      if (preview.searchIncomplete) options.onError(`Opened ${preview.path}. The folder is too large to check for other files with this name.`);
    })
    .catch((error: Error) => {
      const candidates = commandReply(error)?.candidates;
      if (Array.isArray(candidates) && candidates.length > 1 && options.onChoose) {
        options.onChoose(path, candidates.filter((c): c is string => typeof c === 'string'), (picked) => { void open(picked, false); });
        return;
      }
      options.onError(error.message || `Could not open ${target}.`);
    });
  void open(path, lookupByName);
}

export function toPreview(r: Reply): Preview {
  return { path: str(r.path), name: str(r.name) || str(r.title) || str(r.path).split(/[\\/]/).pop() || '', kind: str(r.kind), language: str(r.language), content: typeof r.content === 'string' ? r.content : undefined, dataUrl: typeof r.data_url === 'string' ? r.data_url : undefined, revision: typeof r.revision === 'string' ? r.revision : undefined, truncated: Boolean(r.truncated) };
}

const EDITABLE = new Set(['text', 'code', 'markdown', 'json', 'csv']);

export function FileView({ source, chat, preview, width, onClose, onOpenFile, onOpenUrl, onDirtyChange, tabs, layoutControl }: { source: Source; chat: Chat; preview: Preview; width: number; onClose: () => void; onOpenFile?: (p: Preview) => void; onOpenUrl?: (url: string) => void; onDirtyChange?: (dirty: boolean) => void; tabs?: React.ReactNode; layoutControl?: React.ReactNode }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [saved, setSaved] = useState(preview.content);
  const [revision, setRevision] = useState(preview.revision);
  const [note, setNote] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const done = (text: string) => { setNote(''); say(text); };
  const [conflict, setConflict] = useState(false);
  const [ask, setAsk] = useState<'discard' | 'reload' | 'overwrite' | null>(null);
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [diagnostics, setDiagnostics] = useState<MonacoDiagnostic[]>([]);
  const [scope, setScope] = useState<'reply' | 'chat'>('reply');
  const [imageKey, setImageKey] = useState<string>();
  const gallery = scope === 'chat' ? preview.chatGallery : preview.gallery;
  const selectedIndex = gallery?.items.findIndex((item) => item.focusKey === imageKey) ?? -1;
  const shownIndex = selectedIndex < 0 ? gallery?.index ?? 0 : selectedIndex;
  const folder = preview.path.split('/').slice(0, -1).join('/');
  // Not the chat itself: it is a new object on every refresh, and the pictures would load again.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const picture = useMemo(() => loadPicture(source, chat, folder), [source, chat.id, chat.hostedId, chat.workspace, folder]);
  const chatId = chat.hostedId || chat.id;
  const read = useMemo(() => (preview.unsent ? undefined : loadFile(source, chatId, preview)), [source, chatId, preview, revision]);
  const prevPath = useRef(preview.path);
  useEffect(() => {
    if (prevPath.current !== preview.path) {
      prevPath.current = preview.path;
      setScope('reply');
      setImageKey(undefined);
    }
  }, [preview]);
  const shown = gallery?.items[shownIndex];
  const step = (by: number) => {
    if (!gallery?.items.length) return;
    const next = (shownIndex + by + gallery.items.length) % gallery.items.length;
    setImageKey(gallery.items[next]?.focusKey);
  };
  const closeAndRefocus = () => {
    const key = shown?.focusKey ?? preview.gallery?.items[preview.gallery.index]?.focusKey;
    onClose();
    if (key) requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-thumb-key="${CSS.escape(key)}"]`)?.focus());
  };
  const diagnosticRequest = useRef('');
  const editorPick = useRef<EditorPick | null>(null);
  const [source_, setSource] = useState(false);
  const draftKey = `noyce-file-draft:${chat.workspace || chat.id}:${preview.path}`;
  useEffect(() => {
    let restored: { content?: unknown; revision?: unknown } | null = null;
    try { restored = JSON.parse(localStorage.getItem(draftKey) || 'null'); } catch { /* ignore damaged local recovery data */ }
    const content = typeof restored?.content === 'string' ? restored.content : null;
    const stale = content != null && typeof restored?.revision === 'string' && restored.revision !== preview.revision;
    setDraft(content);
    setSaved(preview.content);
    setRevision(content != null && typeof restored?.revision === 'string' ? restored.revision : preview.revision);
    setNote(content == null ? '' : stale ? 'Recovered unsaved changes, but the file also changed on disk.' : 'Recovered unsaved changes.');
    setConflict(stale);
    setDiagnostics([]);
    setSource(false);
  }, [draftKey, preview]);
  useEffect(() => {
    try {
      if (draft == null) localStorage.removeItem(draftKey);
      else localStorage.setItem(draftKey, JSON.stringify({ version: 1, content: draft, revision }));
    } catch { /* editing still works when storage is unavailable */ }
  }, [draft, draftKey, revision]);
  useEffect(() => { onDirtyChange?.(draft != null && draft !== saved); }, [draft, saved, onDirtyChange]);
  const canEdit = Boolean(preview.inRepo && saved != null && !preview.truncated && EDITABLE.has(preview.kind));
  const dirty = draft != null && draft !== saved;
  // `overwrite` saves without the expected revision: the person chose their version over the disk's.
  const save = (overwrite = false) => {
    if (draft == null || (draft === saved && !overwrite) || busy) return;
    setBusy(true);
    source.command({ type: 'save_repo_file', session_id: chat.id, path: preview.path, content: draft, ...(revision && !overwrite && { expected_revision: revision }) }, 'save_repo_file_ack')
      .then((reply) => { setSaved(draft); setRevision(str(reply.revision) || revision); setDraft(null); setConflict(false); done(overwrite ? 'Saved your version over the file on disk.' : 'Saved.'); })
      .catch((e: Error) => {
        const changed = e.message.startsWith('File changed on disk.');
        setConflict(changed);
        setNote(changed ? 'This file changed on disk after you started editing. Your edits are kept here: overwrite the file with them, or reload the disk version (your edits are discarded).' : `Could not save: ${e.message} Your edits are kept here; try again.`);
      })
      .finally(() => setBusy(false));
  };
  // The draft is dropped only once the disk version has loaded, so a failed reload loses nothing.
  const reload = () => {
    setBusy(true);
    openWorkspaceFile(source, chat.hostedId || chat.id, preview.path, false)
      .then((next) => {
        try { localStorage.removeItem(draftKey); } catch { /* storage may be unavailable */ }
        setDraft(null);
        setConflict(false);
        onOpenFile?.(next);
      })
      .catch((e: Error) => setNote(`Could not reload from disk: ${e.message} Your edits are kept.`))
      .finally(() => setBusy(false));
  };
  const openIde = () => source.command({ type: 'open_in_editor', session_id: chat.id, path: preview.path }, 'open_in_editor_ack')
    .then((r) => done(`Opened in ${str(r.app) || 'your editor'}.`))
    .catch((e: Error) => setNote(e.message));
  const checkDiagnostics = () => {
    const requestId = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    diagnosticRequest.current = requestId;
    setChecking(true); setNote('Starting rust-analyzer...');
    source.command({ type: 'lsp_diagnostics', session_id: chat.id, path: preview.path, content: draft ?? saved ?? '', request_id: requestId, document_revision: requestId }, 'lsp_diagnostics', 30000)
      .then((reply) => {
        if (diagnosticRequest.current !== str(reply.document_revision)) return;
        const next = Array.isArray(reply.diagnostics) ? reply.diagnostics as MonacoDiagnostic[] : [];
        setDiagnostics(next);
        done(next.length ? `${next.length} local ${next.length === 1 ? 'diagnostic' : 'diagnostics'}.` : 'No local diagnostics.');
      })
      .catch((error: Error) => { if (diagnosticRequest.current === requestId) setNote(error.message); })
      .finally(() => { if (diagnosticRequest.current === requestId) setChecking(false); });
  };
  const cancelDiagnostics = () => {
    const requestId = diagnosticRequest.current;
    diagnosticRequest.current = '';
    setChecking(false); done('Diagnostics cancelled.');
    void source.command({ type: 'lsp_cancel', session_id: chat.id, request_id: requestId }, 'lsp_cancel_ack').catch(() => undefined);
  };
  return (
    <section className="panel diff-pane" style={{ width }} aria-label={`File ${shownName(preview.path)}`}>
      {tabs}
      <header className="diff-head">
        {layoutControl}
        <span className="grow ellipsis" title={shown?.name ?? preview.path}><b>{shown?.name ?? shownName(preview.path)}</b>{!shown && preview.path !== preview.name && <span className="faint"> {preview.path}</span>}</span>
        {preview.chatGallery && preview.chatGallery.items.length > (preview.gallery?.items.length ?? 0) && (
          <Select aria-label="Image browsing scope" value={scope} onValueChange={(value) => {
            setImageKey(shown?.focusKey);
            setScope(value === 'chat' ? 'chat' : 'reply');
          }}>
            <SelectOption value="reply">Reply</SelectOption>
            <SelectOption value="chat">Whole chat</SelectOption>
          </Select>
        )}
        {draft != null ? (
          <>
            {preview.inRepo && !isRemoteChat(chat) && preview.path.endsWith('.rs') && <button type="button" className="btn" onClick={checking ? cancelDiagnostics : checkDiagnostics}>{checking ? 'Cancel diagnostics' : 'Check diagnostics'}</button>}
            <button type="button" className="btn" onClick={() => (dirty ? setAsk('discard') : setDraft(null))}>Discard</button>
            <button type="button" className="btn primary" disabled={busy || draft === saved} onClick={() => save()}>{busy ? 'Saving...' : 'Save'}</button>
          </>
        ) : (
          <>
            {(['markdown', 'html'].includes(preview.kind) || (preview.kind === 'csv' && !preview.unsent)) && saved != null && <button type="button" className="btn" aria-pressed={source_} onClick={() => setSource((v) => !v)}>{source_ ? 'Preview' : 'Source'}</button>}
            {(preview.kind === 'svg' || preview.kind === 'image') && read && (!shown || shown.dataUrl === preview.dataUrl) && <button type="button" className="btn" aria-pressed={source_} title={source_ ? 'Show the picture' : 'Show the words in this picture'} onClick={() => setSource((v) => !v)}>Text</button>}
            {canEdit && <button type="button" className="icon-btn" aria-label="Edit" title="Edit" onClick={() => { setDraft(saved ?? ''); setNote(''); }}><Icon name="pencil" size={16} /></button>}
            {preview.inRepo && !isRemoteChat(chat) && <button type="button" className="btn file-ide" aria-label="Open in IDE" title="Open in IDE" onClick={openIde}><Icon name="external" size={15} /><span>Open in IDE</span></button>}
            {(preview.dataUrl || saved != null) && <button type="button" className="icon-btn" aria-label="Save to device" title="Save to device" onClick={() => {
              const name = shown?.name ?? shownName(preview.path);
              void saveToDevice(name, { dataUrl: shown?.dataUrl ?? preview.dataUrl, text: saved }).then((r) => (r === 'failed' ? setNote('Could not save this file. Check that this device has free space, then try again.') : done(r === 'shared' ? '' : `Saved ${name}.`)));
            }}><Icon name="download" size={16} /></button>}
          </>
        )}
        <button type="button" className="icon-btn" aria-label="Close file" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      {note && <p className="term-note" role="status">{note}{conflict && <>
        {draft != null && <button type="button" className="btn" disabled={busy} onClick={() => setAsk('overwrite')}>Overwrite with my edits</button>}
        <button type="button" className="btn" disabled={busy} onClick={() => (dirty ? setAsk('reload') : reload())}>Reload from disk</button>
      </>}</p>}
      <Toast of={toast} />
      {ask && <Confirm
        title={ask === 'overwrite' ? `Overwrite ${shownName(preview.path)}?` : ask === 'reload' ? 'Reload from disk?' : 'Discard your edits?'}
        body={ask === 'overwrite' ? 'The version on disk is replaced with your edits. Changes made on disk since you opened the file are lost.' : `Your unsaved edits to ${shownName(preview.path)} are deleted. This cannot be undone.`}
        action={ask === 'overwrite' ? 'Overwrite' : 'Discard edits'}
        onCancel={() => setAsk(null)}
        onConfirm={() => { const a = ask; setAsk(null); if (a === 'overwrite') save(true); else if (a === 'reload') reload(); else { setDraft(null); setNote(''); } }}
      />}
      <FileContents file={preview} text={draft ?? saved} asCode={source_} editor={editorPick} note={dirty ? 'with edits not saved yet' : undefined}
        onLink={(e) => followLink(e, { source, chat, folder, onOpen: (p) => onOpenFile?.(p), onBrowser: onOpenUrl, onError: setNote })}
        picture={picture}
        onEscape={preview.gallery ? closeAndRefocus : undefined}
        read={read}
        otherwise={preview.unsent ? <p className="ov-empty small faint">{UNSENT}</p> : <OpenExternalFile source={source} sessionId={chat.id} path={preview.path} remote={isRemoteChat(chat)} />}>
        {draft != null
          ? <MonacoEditor value={draft} language={preview.language} path={preview.path} readOnly={busy} diagnostics={diagnostics} selected={editorPick} onChange={(value) => { diagnosticRequest.current = ''; setDiagnostics([]); setDraft(value); }} onSave={() => save()} />
          : shown && gallery && !source_ ? <ImageViewer src={shown.dataUrl} alt={shown.name} path={shown.dataUrl === preview.dataUrl ? preview.path : shown.name} autoFocus position={gallery.items.length > 1 ? `${shownIndex + 1} of ${gallery.items.length}` : undefined} onPrev={gallery.items.length > 1 ? () => step(-1) : undefined} onNext={gallery.items.length > 1 ? () => step(1) : undefined} onEscape={closeAndRefocus} />
          : undefined}
      </FileContents>
      {preview.truncated && saved != null && <p className="term-note">This file is too large to edit here. Open it in your IDE to edit it.</p>}
    </section>
  );
}

type Entry = { name: string; path: string; kind: string };

export function FilesSection({ source, chat, onOpen }: { source: Source; chat: Chat; onOpen: (p: Preview) => void }) {
  const [open, setOpen] = useState(false);
  const [path, setPath] = useState('');
  const [shownPath, setShownPath] = useState('');
  const [loading, setLoading] = useState(false);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [error, setError] = useState('');
  const [retryTick, setRetryTick] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  // Keep the current directory visible while navigating. Publish its label and rows together,
  // and discard responses from a directory or conversation left behind.
  const conversation = conversationKey(chat);
  useEffect(() => { setEntries(null); setPath(''); setShownPath(''); setScrollTop(0); }, [conversation]);
  useEffect(() => {
    if (!open) return;
    let live = true;
    setError('');
    setLoading(true);
    source.command({ type: 'repo_files', session_id: chat.id, path }, 'repo_files')
      .then((r) => { if (live) { setEntries(((r.entries as Entry[]) || []).sort((a, b) => (a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === 'dir' ? -1 : 1))); setShownPath(path); setScrollTop(0); } })
      .catch((e: Error) => { if (live) { setEntries((v) => v ?? []); setError(e.message); } })
      .finally(() => { if (live) setLoading(false); });
    return () => { live = false; };
  }, [open, path, source, chat.id, retryTick, conversation]);
  const read = (p: string) => source.command({ type: 'repo_file', session_id: chat.id, path: p }, 'repo_file').then((r) => onOpen({ ...toPreview(r), inRepo: r.attachment !== true })).catch((e: Error) => setError(e.message));
  return (
    <>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}><Icon name="folder" /><span className="grow">Files</span><Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} /></button>
      {open && (
        <div className="ov-tree" aria-busy={loading}>
          {shownPath && <button type="button" className="ov-file" title="Up one folder" aria-label={`Up one folder from ${shownPath}`} onClick={() => setPath(shownPath.split('/').slice(0, -1).join('/'))}><Icon name="back" size={14} /><span className="grow ellipsis">{shownPath}</span></button>}
          {hasNoFolder(error) && <EmptyState size="inline" title="This chat has no project folder, so there are no files to browse." />}
          <LoadingState
            loading={entries === null}
            error={hasNoFolder(error) ? '' : error}
            what="folder contents"
            recovery={/not found|no such file|cannot find/i.test(error) ? (path ? 'This folder may have been moved or deleted. Go back, then retry.' : 'The project folder may have been moved or deleted. Restore it, then retry.') : undefined}
            onRetry={() => setRetryTick((n) => n + 1)}
            compact
            skeleton={<SkRows n={6} />}
          />
          {entries?.length === 0 && !error && <EmptyState size="inline" title="This folder is empty." />}
          {entries && entries.length > 80 ? (
            <div key={shownPath} className="ov-tree-window" onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
              // Only the rows on screen exist, so Tab alone cannot reach the rest: arrows, Page
              // Up/Down, Home and End move through every row and scroll it into view.
              onKeyDown={(event) => {
                const at = Number((document.activeElement as HTMLElement | null)?.dataset.row ?? -1);
                const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : event.key === 'PageDown' ? 10 : event.key === 'PageUp' ? -10 : 0;
                const next = event.key === 'Home' ? 0 : event.key === 'End' ? entries.length - 1 : step && at >= 0 ? Math.min(entries.length - 1, Math.max(0, at + step)) : -1;
                if (next < 0) return;
                event.preventDefault();
                const box = event.currentTarget;
                const top = next * 32;
                if (top < box.scrollTop) box.scrollTop = top;
                else if (top + 32 > box.scrollTop + box.clientHeight) box.scrollTop = top + 32 - box.clientHeight;
                setScrollTop(box.scrollTop);
                requestAnimationFrame(() => box.querySelector<HTMLElement>(`[data-row="${next}"]`)?.focus({ preventScroll: true }));
              }}>
              <div style={{ height: entries.length * 32, position: 'relative' }}>
                {entries.slice(Math.max(0, Math.floor(scrollTop / 32) - 5), Math.min(entries.length, Math.ceil((scrollTop + 320) / 32) + 5)).map((e, offset) => {
                  const index = Math.max(0, Math.floor(scrollTop / 32) - 5) + offset;
                  return <button key={e.path} type="button" className="ov-file" data-row={index} style={{ position: 'absolute', top: index * 32, width: '100%', height: 32 }} onClick={() => (e.kind === 'dir' ? setPath(e.path) : read(e.path))}>
                    <Icon name={e.kind === 'dir' ? 'folder' : 'file'} size={14} /><span className="grow ellipsis">{e.name}</span>
                  </button>;
                })}
              </div>
            </div>
          ) : entries?.map((e) => (
            <button key={e.path} type="button" className="ov-file" onClick={() => (e.kind === 'dir' ? setPath(e.path) : read(e.path))}>
              <Icon name={e.kind === 'dir' ? 'folder' : 'file'} size={14} /><span className="grow ellipsis">{e.name}</span>
            </button>
          ))}
        </div>
      )}
    </>
  );
}

const MAX_SOURCE_IMAGE_BYTES = 2 * 1024 * 1024;
const MAX_SOURCE_IMAGE_CACHE = 24;
const SOURCE_NEIGHBOUR_RADIUS = 2;
const SOURCE_CONCURRENCY = 2;

export function SourcesSection({ source, chat, messages, onOpen, onUpdatePreview }: { source: Source; chat: Chat; messages: { role: string; text: string }[] | null; onOpen: (p: Preview) => void; onUpdatePreview?: (p: Preview) => void }) {
  const [known, setKnown] = useState<string[]>([]);
  const conversation = conversationKey(chat);
  useEffect(() => setKnown([]), [conversation]);
  const connected = !source.connection || source.connection.state === 'ready';
  useEffect(() => {
    if (!connected) return;
    let live = true;
    // An older desktop does not know the question: the messages on screen are what there is.
    source.command({ type: 'chat_sources', session_id: chat.id }, 'chat_sources', 15000).then((r) => { if (live && Array.isArray(r.files)) setKnown(r.files as string[]); }, () => undefined);
    return () => { live = false; };
  }, [source, chat.id, connected]);
  const items = useMemo(() => collectSessionSources(messages || [], known), [messages, known]);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState('');
  const [lastPath, setLastPath] = useState('');
  const loadedImages = useRef(new Map<string, string>());
  const lazyToken = useRef(0);
  useEffect(() => {
    loadedImages.current.clear();
    lazyToken.current += 1;
    return () => { lazyToken.current += 1; };
  }, [chat.id]);
  const show = (path: string) => {
    setError('');
    setLastPath(path);
    const token = ++lazyToken.current;
    const chatId = chat.hostedId || chat.id;
    const imageItems = items.filter((it) => it.kind === 'image');
    const buildSourcesGallery = () => buildListGallery(
      imageItems.map((it) => ({ name: it.name, dataUrl: loadedImages.current.get(it.path), focusKey: `source:${it.path}` })),
      `source:${path}`,
    );
    openWorkspaceFile(source, chatId, path)
      .then((opened) => {
        if ((opened.kind === 'image' || opened.kind === 'svg') && opened.dataUrl) {
          if (opened.dataUrl.length <= MAX_SOURCE_IMAGE_BYTES) {
            cacheBounded(loadedImages.current, path, opened.dataUrl, MAX_SOURCE_IMAGE_CACHE);
          }
          onOpen({ ...opened, gallery: buildSourcesGallery() });
          const clickedIdx = imageItems.findIndex((it) => it.path === path);
          if (clickedIdx >= 0 && imageItems.length > 1) {
            const queue = imageItems
              .map((it, idx) => ({ it, dist: Math.abs(idx - clickedIdx) }))
              .filter(({ it, dist }) => dist > 0 && dist <= SOURCE_NEIGHBOUR_RADIUS && !loadedImages.current.has(it.path))
              .sort((a, b) => a.dist - b.dist)
              .map(({ it }) => it);
            let cursor = 0;
            const runWorker = async () => {
              while (cursor < queue.length && token === lazyToken.current) {
                const next = queue[cursor++];
                if (!next) break;
                try {
                  const p = await openWorkspaceFile(source, chatId, next.path);
                  if (token !== lazyToken.current) return;
                  if (p.dataUrl && p.dataUrl.length <= MAX_SOURCE_IMAGE_BYTES) {
                    cacheBounded(loadedImages.current, next.path, p.dataUrl, MAX_SOURCE_IMAGE_CACHE);
                    onUpdatePreview?.({ ...opened, gallery: buildSourcesGallery() });
                  }
                } catch {
                  // Ignore failed neighbour preload; clicked image is already open.
                }
              }
            };
            const workers = Math.min(SOURCE_CONCURRENCY, queue.length);
            for (let i = 0; i < workers; i++) void runWorker();
          }
        } else {
          onOpen(opened);
        }
      })
      .catch((e: Error) => {
        const offline = Boolean(source.connection && source.connection.state !== 'ready');
        setError(offline
          ? 'This file is not saved on this device. Connect to your desktop to view it.'
          : hasNoFolder(e.message || '')
            ? 'This chat has no project folder, so its files cannot open here.'
            : `Could not open ${path}: ${e.message || 'no answer'}. It may have been moved or deleted.`);
      });
  };
  return (
    <>
      <button type="button" className="ov-row" aria-expanded={open} title="Files attached to this chat" onClick={() => setOpen((v) => !v)}>
        <Icon name="attach" /><span className="grow">Sources</span>
        <MetaState text={items.length ? String(items.length) : 'None yet'} empty={!items.length} />
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {(open || error) && (
        <div className="ov-tree">
          {error && <p className="ov-empty" role="alert">{error}</p>}
          {error && lastPath && !hasNoFolder(error) && <button type="button" className="ov-file" onClick={() => show(lastPath)}>Retry opening source</button>}
          {open && items.length === 0 && <EmptyState size="inline" title="No sources yet." reason="Files attached to this chat show here." />}
          {open && items.map((item) => (
            <button key={item.path} type="button" className="ov-file" data-thumb-key={`source:${item.path}`} title={item.path} onClick={() => show(item.path)}>
              <Icon name="attach" size={14} /><span className="grow ellipsis">{item.name}</span>
              {item.kind !== 'text' && <span className="meta">{item.kind}</span>}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

export function ArtifactsSection({ source, chat, onOpen }: { source: Source; chat: Chat; onOpen: (p: Preview) => void }) {
  const [items, setItems] = useState<Reply[] | null>(null);
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const [failed, setFailed] = useState('');
  const [retry, setRetry] = useState(0);
  // A chat on another machine has no transcript here to link files from.
  const remote = isRemoteChat(chat);
  useEffect(() => {
    if (remote) return;
    let current = true;
    source.command({ type: 'artifacts', session_id: chat.id }, 'artifacts', 30000)
      .then((r) => {
        if (!current) return;
        setItems(((r.artifacts as Reply[]) || []).filter((item) => item.status === 'referenced'));
        setFailed('');
      })
      .catch((e: Error) => {
        if (!current) return;
        // No project folder, or it is missing: nothing to link, which reads the same as no artifacts.
        // The Changes row already says the folder is missing, so this row does not repeat it in red.
        if (hasNoFolder(e.message || '') || /project folder is missing/i.test(e.message || '')) { setItems([]); setFailed(''); return; }
        setFailed(e.message || 'Noyce did not answer.');
      });
    return () => { current = false; };
  }, [source, chat.id, chat.lastAt, retry, remote]);
  // Only shown once a reply links a file (or the list could not be read): no row for nothing.
  if (!failed && !items?.length) return null;
  const visible = items || [];
  return (
    <>
      <button type="button" className="ov-row" aria-expanded={open} title="Files linked in agent replies" onClick={() => setOpen((v) => !v)}>
        <Icon name="file" /><span className="grow">Artifacts</span>
        <span className="meta">{failed && !visible.length ? 'Not loaded' : String(visible.length)}</span>
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {(open || failed) && (
        <div className="ov-tree">
          {failed && <LoadError what="artifacts" reason={failed} recovery="" onRetry={() => setRetry((n) => n + 1)} compact />}
          {open && (all ? visible : visible.slice(0, 5)).map((a) => {
            const p = toPreview(a);
            const openArtifact = () => {
              if ((p.kind === 'image' || p.kind === 'svg') && p.dataUrl) {
                const gallery = buildListGallery(
                  visible.map((item) => {
                    const ip = toPreview(item);
                    return { name: ip.name, dataUrl: (ip.kind === 'image' || ip.kind === 'svg') ? ip.dataUrl : undefined, focusKey: `artifact:${str(item.path)}` };
                  }),
                  `artifact:${str(a.path)}`,
                );
                onOpen({ ...p, gallery });
              } else {
                onOpen(p);
              }
            };
            return (
              <button key={str(a.id) || str(a.path)} type="button" className="ov-file" data-thumb-key={`artifact:${str(a.path)}`} title={str(a.path)} onClick={openArtifact}>
                <Icon name="file" size={14} /><span className="grow ellipsis">{str(a.title) || str(a.path)}</span>{str(a.kind) !== 'other' && <span className="meta">{str(a.kind)}</span>}
              </button>
            );
          })}
          {open && visible.length > 5 && <button type="button" className="ov-file" onClick={() => setAll((v) => !v)}><span className="grow">{all ? 'Show fewer' : `Show all ${visible.length}`}</span></button>}
        </div>
      )}
    </>
  );
}

/* ---------- Resume, continue here, worktree ---------- */

type WorktreeAction = 'merge' | 'discard' | 'archive' | 'recover';
type WorktreeState = { exists: boolean; archived: boolean };

/** What each worktree action asks before it runs, says while it runs, and reports when it is done. */
const WORKTREE_ACTIONS: Record<WorktreeAction, { request: string; title: (b: string) => string; body: string; action: string; tone: 'danger' | 'primary'; working: string; done: string; failed: string }> = {
  merge: {
    request: 'worktree_merge', title: (b) => `Merge ${b}?`, tone: 'primary', action: 'Merge',
    body: 'The changes on this branch are merged into your project folder. The worktree is removed afterwards.',
    working: 'Merging into the project...', done: 'Merged into the project.', failed: 'Could not merge',
  },
  discard: {
    request: 'worktree_discard', title: (b) => `Discard ${b}?`, tone: 'danger', action: 'Discard',
    body: 'The branch and its changes are deleted. This cannot be undone.',
    working: 'Discarding the branch...', done: 'Branch discarded.', failed: 'Could not discard the branch',
  },
  archive: {
    request: 'worktree_archive', title: (b) => `Archive ${b}?`, tone: 'primary', action: 'Archive',
    body: 'Noyce marks this worktree as archived. Its folder and branch stay on disk, so nothing is deleted.',
    working: 'Archiving the worktree...', done: 'Worktree archived. Its folder and branch are kept.', failed: 'Could not archive the worktree',
  },
  recover: {
    request: 'worktree_recover', title: (b) => `Recover ${b}?`, tone: 'primary', action: 'Recover',
    body: 'The worktree folder is missing, so Noyce clears its record and tidies the list git keeps. The branch itself is kept. The chat then works in the project folder.',
    working: 'Recovering the worktree...', done: 'Worktree recovered.', failed: 'Could not recover the worktree',
  },
};

export function ActionsSection({ source, chat, branch }: { source: Source; chat: Chat; branch: string | null }) {
  const [busy, setBusy] = useState('');
  const [confirm, setConfirm] = useState<WorktreeAction | null>(null);
  // Shown here, not over the chat: on a phone the Overview covers it.
  const [problem, setProblem] = useState('');
  const toast = useTransientNotice();
  const [, onDone] = toast;
  const [worktree, setWorktree] = useState<WorktreeState | null>(null);
  const [statusTick, setStatusTick] = useState(0);
  // A merge into the project that stopped on conflicts stays open until it is continued or aborted.
  const [mergeConflict, setMergeConflict] = useState<RepoState | null>(null);
  useEffect(() => {
    // A refresh keeps the last reading on screen until the new one arrives.
    if (!branch) { setWorktree(null); return; }
    let live = true;
    source.command({ type: 'worktree_status', session_id: chat.id }, 'worktree_status', 10000)
      .then((r) => {
        const wt = r.worktree as Partial<WorktreeState> | undefined;
        if (live && wt) setWorktree({ exists: wt.exists !== false, archived: wt.archived === true });
      })
      .catch(() => undefined);
    source.command({ type: 'git_repo_state', session_id: chat.id, target: 'base' }, 'git_repo_state', 10000)
      .then((r) => {
        const state = r.state as RepoState | undefined;
        if (live) setMergeConflict(state?.operation === 'merge' ? { ...state, target: 'base' } : null);
      })
      .catch(() => undefined);
    return () => { live = false; };
  }, [source, chat.id, branch, statusTick]);
  const run = (key: string, req: Record<string, unknown>, reply: string, done: (r: Reply) => string) => {
    setBusy(key);
    setProblem('');
    source.command(req, reply, 90000).then((r) => onDone(done(r))).catch((e: Error) => setProblem(e.message)).finally(() => setBusy(''));
  };
  const runWorktree = (action: WorktreeAction) => {
    const text = WORKTREE_ACTIONS[action];
    setBusy(action);
    setProblem('');
    source.command({ type: text.request, session_id: chat.id }, 'worktree_action_ack', 90000)
      .then((r) => onDone(str(r.message, text.done)))
      .catch((e: Error) => {
        const reply = commandReply(e);
        if (reply?.code === 'conflicts' && reply.conflict && typeof reply.conflict === 'object') {
          setMergeConflict({ ...(reply.conflict as RepoState), target: 'base' });
          setProblem(reason(e, 'The merge stopped on conflicts'));
          return;
        }
        setProblem(`${text.failed}: ${reason(e, 'Noyce did not answer')}. Fix what it says, then try again. The Git pane shows where the branch stands now.`);
      })
      .finally(() => { setBusy(''); setStatusTick((n) => n + 1); });
  };
  // A chat on an SSH target resumes from its own bar, and its worktree lives on that host.
  const remote = isRemoteChat(chat);
  const idle = chat.state === 'idle' && !remote;
  // Only chats running in another app can move here; a chat Noyce already hosts has nothing to continue.
  const canContinue = chat.managed === false && !chat.hostedId && chat.canContinueHere !== false;
  const missing = worktree?.exists === false;
  const row = (action: WorktreeAction, icon: Parameters<typeof Icon>[0]['name'], label: string, danger = false) => (
    <button type="button" className={`ov-row${danger ? ' danger' : ''}`} disabled={!!busy} aria-busy={busy === action || undefined} onClick={() => setConfirm(action)}>
      <Icon name={icon} /><span className="grow">{busy === action ? WORKTREE_ACTIONS[action].working : label}</span>
    </button>
  );
  return (
    <>
      <div className="ov-label">Actions</div>
      {idle && (
        <>
          <button type="button" className="ov-row" disabled={!!busy} onClick={() => run('resume', { type: 'resume_session', session_id: chat.id }, 'resume_session_ack', () => 'Resumed. The agent is picking up where it stopped.')}>
            <Icon name="send" /><span className="grow">{busy === 'resume' ? 'Resuming...' : 'Resume this chat'}</span>
          </button>
          {canContinue && <button type="button" className="ov-row" disabled={!!busy} onClick={() => run('here', { type: 'continue_here', session_id: chat.id }, 'continue_here_ack', () => 'This chat now runs in Noyce, so you can reply from anywhere.')}>
            <Icon name="computer" /><span className="grow">{busy === 'here' ? 'Moving...' : 'Continue in Noyce'}</span>
          </button>}
        </>
      )}
      {branch && (
        <>
          <p className="ov-empty">Working on branch <b>{branch}</b>{worktree?.archived ? ' (archived)' : ''}.</p>
          {missing ? (
            <>
              <p className="ov-empty" role="status">The worktree folder is missing. It may have been deleted outside Noyce. Recover clears it so this chat works again.</p>
              {!remote && row('recover', 'back', 'Recover worktree')}
            </>
          ) : (
            <>
              {row('merge', 'diff', 'Merge into the project')}
              <button type="button" className="ov-row" disabled={!!busy} onClick={() => run('pr', { type: 'worktree_open_pr', session_id: chat.id }, 'worktree_action_ack', (r) => str(r.message, 'Pull request opened.'))}><Icon name="external" /><span className="grow">{busy === 'pr' ? 'Opening...' : 'Open a pull request'}</span></button>
              {worktree && !worktree.archived && !remote && row('archive', 'folder', 'Archive worktree')}
              {row('discard', 'trash', 'Discard the branch', true)}
            </>
          )}
          {mergeConflict && (
            <GitConflicts
              source={source}
              chatId={chat.id}
              state={mergeConflict}
              onSendToAgent={chat.managed === false ? undefined : (prompt) => source.send(chat.id, prompt).then(() => true, () => false)}
              onDone={(message) => { setProblem(''); onDone(message); setStatusTick((n) => n + 1); }}
              onState={setMergeConflict}
            />
          )}
        </>
      )}
      <Toast of={toast} />
      {(problem || (busy && busy in WORKTREE_ACTIONS)) && (
        <p className={`ov-empty${problem ? ' error' : ''}`} role={problem ? 'alert' : 'status'} aria-live="polite">
          {busy && busy in WORKTREE_ACTIONS ? WORKTREE_ACTIONS[busy as WorktreeAction].working : problem}
        </p>
      )}
      {!idle && !branch && <p className="ov-empty">{remote ? 'This chat has no worktree. Start one with Isolate in worktree to merge, discard or open a pull request from here.' : 'Resume and other actions appear when the agent is idle.'}</p>}
      {confirm && branch && (
        <Confirm
          title={WORKTREE_ACTIONS[confirm].title(branch)}
          body={WORKTREE_ACTIONS[confirm].body}
          action={WORKTREE_ACTIONS[confirm].action}
          tone={WORKTREE_ACTIONS[confirm].tone}
          onCancel={() => setConfirm(null)}
          onConfirm={() => { const c = confirm; setConfirm(null); runWorktree(c); }}
        />
      )}
    </>
  );
}

/* ---------- Attachments ---------- */

/** Said for a file only the desktop can read, before it is there. */
export const UNSENT = "Noyce shows what is in this file once you send it. It is attached, and the agent can read it then.";

/** Builds an isolated local preview for a file selected before send. */
export async function previewLocalFile(file: File): Promise<Preview> {
  const { kind, language } = attachmentPreviewKind(file.name);
  if (kind === 'document' || kind === 'binary' || !browserDraws(file.name)) return { path: file.name, name: file.name, kind, language, truncated: false, inRepo: false, unsent: true };
  if (['image', 'svg', 'pdf', 'video', 'audio'].includes(kind)) {
    return { unsent: true, path: file.name, name: file.name, kind, language, dataUrl: await readDataUrl(file), truncated: false, inRepo: false };
  }
  return { path: file.name, name: file.name, kind, language, content: await file.text(), truncated: false, inRepo: false, unsent: true };
}

/** Saves files in Noyce's data folder on the desktop (never in the project) and returns the message to send. */
/** Files as an `ssh_launch` carries them: the host gets them before the agent starts. */
export async function attachmentPayload(files: File[]): Promise<{ filename: string; data_base64: string }[]> {
  const out: { filename: string; data_base64: string }[] = [];
  for (const file of files) out.push({ filename: file.name, data_base64: (await readDataUrl(file)).split(',')[1] || '' });
  return out;
}

/** Lists files at the top of a chat's folder whose names match the query, for "@" mentions. */
/**
 * Files to mention for `@query`. The part before the last "/" picks the folder (so "src/co"
 * lists src/ and filters by "co"); files come before folders, and a folder ends in "/" so
 * choosing it opens it.
 */
export function mentionFiles(source: Source, chatId: string): (query: string) => Promise<string[]> {
  const cache = new Map<string, Promise<Entry[]>>();
  const list = (dir: string) => {
    if (!cache.has(dir)) cache.set(dir, source.command({ type: 'repo_files', session_id: chatId, path: dir }, 'repo_files').then((r) => (r.entries as Entry[]) || []).catch(() => []));
    return cache.get(dir)!;
  };
  return async (query) => {
    const cut = query.lastIndexOf('/');
    const dir = cut >= 0 ? query.slice(0, cut) : '';
    const q = query.slice(cut + 1).toLowerCase();
    const entries = (await list(dir)).filter((e) => e.name.toLowerCase().includes(q) && (q.startsWith('.') || !e.name.startsWith('.') || dir !== ''));
    const rank = (e: Entry) => (e.name.toLowerCase().startsWith(q) ? 0 : 1) + (e.kind === 'dir' ? 2 : 0);
    return entries.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name)).map((e) => (e.kind === 'dir' ? `${e.path}/` : e.path));
  };
}

/* ---------- Folder browser (works from the phone too) ---------- */

export function FolderBrowser({ source, start, onPick, onClose }: { source: Source; start?: string; onPick: (path: string) => void; onClose: () => void }) {
  const [path, setPath] = useState<string | null>(start ?? null);
  const [typed, setTyped] = useState('');
  const [listing, setListing] = useState<{ path: string; parent: string | null; roots: string[]; folders: { path: string; name: string }[] } | null>(null);
  const [error, setError] = useState('');
  const [retryTick, setRetryTick] = useState(0);
  useEffect(() => {
    // A newer path supersedes a listing still in flight, so a late reply cannot overwrite it.
    let current = true;
    setError('');
    setListing(null);
    source.command(path ? { type: 'workspaces', path } : { type: 'workspaces' }, 'workspaces')
      .then((r) => { if (!current) return; const l = { path: str(r.path), parent: typeof r.parent === 'string' ? r.parent : null, roots: (r.roots as string[]) || [], folders: ((r.folders as { path: string; name: string }[]) || []).sort((a, b) => Number(a.name.startsWith('.')) - Number(b.name.startsWith('.'))) }; setListing(l); setTyped(l.path); })
      .catch((e: Error) => { if (current) setError(e.message); });
    return () => { current = false; };
  }, [path, source, retryTick]);
  // Focus moves in and stays in; Escape or Cancel gives it back to where it was.
  const dialog = useRef<HTMLDivElement>(null);
  useFocusTrap(dialog);
  // The parent passes a new onClose each render; a ref keeps focus from jumping back on every one.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented) close.current(); };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      if (before && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  return (
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={dialog} className="modal browser" role="dialog" aria-modal="true" aria-labelledby="browser-title" tabIndex={-1}>
        <header className="diff-head"><h2 id="browser-title" className="grow">Choose a folder</h2><button type="button" className="icon-btn" aria-label="Close" onClick={onClose}><Icon name="close" size={16} /></button></header>
        <form className="browser-path" onSubmit={(e) => { e.preventDefault(); if (typed.trim()) setPath(typed.trim()); }}>
          <label htmlFor="browser-input" className="sr">Folder path</label>
          <input id="browser-input" value={typed} onChange={(e) => setTyped(e.target.value)} placeholder="Type a folder path" />
          <button type="submit" className="btn outline">Go</button>
        </form>
        <div className="browser-list">
          {listing?.parent && <button type="button" className="ov-file" onClick={() => setPath(listing.parent)}><Icon name="back" size={14} /><span className="grow">Up one folder</span></button>}
          <LoadingState
            loading={!listing && !error}
            error={error}
            what="this folder"
            onRetry={() => setRetryTick((n) => n + 1)}
            compact
            skeleton={<SkRows n={7} />}
          />
          {listing?.folders.map((f) => <button key={f.path} type="button" className="ov-file" onClick={() => setPath(f.path)}><Icon name="folder" size={14} /><span className="grow ellipsis">{f.name}</span></button>)}
          {listing && listing.folders.length === 0 && <EmptyState size="inline" title="No folders inside." />}
          {listing && listing.roots.length > 1 && <div className="ov-label">Drives</div>}
          {listing && listing.roots.length > 1 && listing.roots.map((r) => <button key={r} type="button" className="ov-file" onClick={() => setPath(r)}><Icon name="computer" size={14} /><span className="grow ellipsis">{r}</span></button>)}
        </div>
        <footer className="confirm-actions">
          <button type="button" className="btn outline lg" onClick={onClose}>Cancel</button>
          <button type="button" className="btn primary lg" disabled={!listing?.path} onClick={() => listing && onPick(listing.path)}>Use this folder</button>
        </footer>
      </div>
    </div>
  );
}

/** Splits "Attached files:" off a message sent from Noyce: the words, then the file paths. */
export function splitAttachments(raw: string): { body: string; files: string[] } {
  // A message Noyce typed into Claude Code comes back as one paste. Show the words without the
  // wrapper (from any agent), and keep its closing tag from reading as the last file path.
  return splitAttachmentsText(unwrapWholePaste(raw));
}

export const IMAGE = /\.(png|jpe?g|gif|webp|bmp)$/i;

/** Files attached to a message: images as thumbnails, others as chips; both open in the file view. */
export function Attachments({ source, chat, files, onOpen }: { source: Source; chat: Pick<Chat, 'id'>; files: string[]; onOpen: (p: Preview) => void }) {
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const [missing, setMissing] = useState<Record<string, boolean>>({});
  const [failed, setFailed] = useState('');
  const isOffline = Boolean(source.connection && source.connection.state !== 'ready');
  useEffect(() => {
    let alive = true;
    for (const path of files.filter((f) => IMAGE.test(f))) {
      source.command({ type: 'repo_file', session_id: chat.id, path }, 'repo_file')
        .then((r) => { if (alive && typeof r.data_url === 'string') setThumbs((t) => ({ ...t, [path]: r.data_url as string })); })
        .catch(() => { if (alive && isOffline) setMissing((m) => ({ ...m, [path]: true })); });
    }
    return () => { alive = false; };
  }, [source, chat.id, files, isOffline]);
  const open = (path: string) => {
    setFailed('');
    source.command({ type: 'repo_file', session_id: chat.id, path }, 'repo_file')
      .then((r) => onOpen({ ...toPreview(r), inRepo: r.attachment !== true }))
      .catch((e: Error) => {
        if (isOffline) {
          setMissing((m) => ({ ...m, [path]: true }));
          setFailed('Connect to your desktop to view this attachment.');
        } else {
          setFailed(`Could not open ${shownName(path)}: ${reason(e, 'no answer')}. It may have been moved or deleted.`);
        }
      });
  };
  return (
    <div className="attachments">
      {files.map((path) => {
        const name = shownName(path);
        if (thumbs[path]) {
          return <button key={path} type="button" className="attach-thumb" title={name} onClick={() => open(path)}><img src={thumbs[path]} alt={name} /></button>;
        }
        if (missing[path]) {
          return <button key={path} type="button" className="attach-chip is-missing" title="Connect to your desktop to view this attachment." onClick={() => open(path)}><Icon name={IMAGE.test(path) ? 'file' : 'attach'} size={13} /><span className="ellipsis">{name}</span><span className="meta">Needs desktop</span></button>;
        }
        return <button key={path} type="button" className="attach-chip" title={path} onClick={() => open(path)}><Icon name={IMAGE.test(path) ? 'file' : 'attach'} size={13} /><span className="ellipsis">{name}</span></button>;
      })}
      {failed && <p className="error small" role="alert">{failed}</p>}
    </div>
  );
}

