// Quote and Ask in side chat: the toolbar over text selected in a chat's history. These helpers
// are kept free of React so tests can drive them; SelectionToolbar.tsx draws the toolbar and
// Chat.tsx starts the side chat (the desktop links it and adds the brief: crates/daemon/src/side_chat.rs).

import type { Chat } from '../data/source';

export type SelectionAction = 'quote' | 'side';

/** The selected text as a Markdown quote: `> ` on every line, then a blank line. */
export function quoteMarkdown(text: string): string {
  const lines = text.replace(/\r\n?/g, '\n').replace(/ /g, ' ').split('\n').map((line) => line.replace(/\s+$/, ''));
  while (lines.length && !lines[0].trim()) lines.shift();
  while (lines.length && !lines[lines.length - 1].trim()) lines.pop();
  // Runs of blank lines (rendered Markdown leaves several) become one quoted blank line.
  const kept = lines.filter((line, i) => line.trim() || (i > 0 && lines[i - 1].trim()));
  if (!kept.length) return '';
  return `${kept.map((line) => (line.trim() ? `> ${line}` : '>')).join('\n')}\n\n`;
}

/**
 * Puts a quote into the message box text at the cursor (or at the end when the box has no
 * cursor), keeping what was typed. A blank line separates it from text before it; the text after
 * the cursor follows the quote's own blank line. Returns the new text and where the cursor goes:
 * just after the quote, ready to type.
 */
export function insertQuote(current: string, quote: string, cursor?: { start: number; end: number } | null): { text: string; caret: number } {
  if (!quote) return { text: current, caret: cursor?.end ?? current.length };
  const start = cursor ? Math.max(0, Math.min(cursor.start, current.length)) : current.length;
  const end = cursor ? Math.max(start, Math.min(cursor.end, current.length)) : current.length;
  let before = current.slice(0, start);
  const after = current.slice(end).replace(/^\s+/, '');
  if (before.trim()) before = `${before.replace(/\s+$/, '')}\n\n`;
  else before = '';
  const text = `${before}${quote}${after}`;
  return { text, caret: before.length + quote.length };
}

/** True on a Mac or iPhone, where shortcuts use Cmd. */
export function isMacLike(platform: string = typeof navigator === 'undefined' ? '' : navigator.platform || navigator.userAgent): boolean {
  return /mac|iphone|ipad|ipod/i.test(platform);
}

/** Ctrl+L quotes into this chat, Ctrl+Shift+L asks in a side chat (Cmd on a Mac). */
export function selectionShortcut(event: { key: string; code?: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }, mac = isMacLike()): SelectionAction | null {
  if (event.altKey) return null;
  if (mac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) return null;
  const letter = event.code === 'KeyL' || event.key.toLowerCase() === 'l';
  if (!letter) return null;
  return event.shiftKey ? 'side' : 'quote';
}

/** The visible hint and the `aria-keyshortcuts` value for each action. */
export function shortcutHint(action: SelectionAction, mac = isMacLike()): { label: string; aria: string } {
  const mod = mac ? 'Cmd' : 'Ctrl';
  const ariaMod = mac ? 'Meta' : 'Control';
  return action === 'side'
    ? { label: `${mod}+Shift+L`, aria: `${ariaMod}+Shift+L` }
    : { label: `${mod}+L`, aria: `${ariaMod}+L` };
}

export type Rect = { left: number; top: number; right: number; bottom: number };

/**
 * Where the toolbar goes: centred just above the selection, or below it when there is no room
 * above (or on a touch screen, where the phone's own copy menu sits above the selection). It always
 * stays inside the viewport, `margin` pixels from its edges.
 */
export function toolbarPosition(selection: Rect, size: { width: number; height: number }, viewport: { width: number; height: number }, options: { touch?: boolean; gap?: number; margin?: number } = {}): { left: number; top: number; placement: 'above' | 'below' } {
  const gap = options.gap ?? 8;
  const margin = options.margin ?? 8;
  const centre = (selection.left + selection.right) / 2;
  const maxLeft = Math.max(margin, viewport.width - size.width - margin);
  const left = Math.round(Math.min(Math.max(centre - size.width / 2, margin), maxLeft));
  const above = selection.top - gap - size.height;
  const below = selection.bottom + gap;
  const roomAbove = above >= margin;
  const roomBelow = below + size.height <= viewport.height - margin;
  const placement: 'above' | 'below' = options.touch ? (roomBelow || !roomAbove ? 'below' : 'above') : roomAbove || !roomBelow ? 'above' : 'below';
  const raw = placement === 'above' ? above : below;
  const top = Math.round(Math.min(Math.max(raw, margin), Math.max(margin, viewport.height - size.height - margin)));
  return { left, top, placement };
}

/** Elements whose selected text is not chat history: the message box, terminals and editors. */
export const NOT_HISTORY = 'input, textarea, select, [contenteditable=""], [contenteditable="true"], .xterm, .monaco-editor, .chat-composer, .side-toolbar';

/** Whether a chat can only be watched: one Noyce did not start, or a subagent, which only its parent chat drives. */
export function watchOnly(chat: Pick<Chat, 'managed' | 'parentSessionId'>, knownManaged?: boolean): boolean {
  return Boolean(chat.parentSessionId) || (chat.managed ?? knownManaged) === false;
}

/** Whether a chat has a message box to quote into, and if not, why, in plain words. */
export function quoteBlocked(chat: Pick<Chat, 'agent' | 'managed' | 'surface' | 'canContinueHere' | 'parentSessionId'>, remote: boolean): string | null {
  if (remote || chat.agent === 'generic-cli') return 'This chat runs in its terminal, so it has no message box to quote into. Copy the text and paste it into the agent terminal, or ask in a side chat.';
  if (chat.parentSessionId) return 'This subagent is run by its parent chat, so it has no message box to quote into. Quote it in the parent chat, or ask in a side chat.';
  if (chat.managed === false) {
    const where = chat.surface || 'another app';
    return chat.canContinueHere === false
      ? `This chat runs in ${where}, so only that app can send it messages. Ask in a side chat instead.`
      : `This chat runs in ${where}, so Noyce cannot send it messages yet. Continue it in Noyce first, or ask in a side chat.`;
  }
  return null;
}

/** Why a side chat could not start, in words that say what to do next. */
export function sideChatError(cause: unknown, agent: string): string {
  const message = cause instanceof Error ? cause.message.trim() : typeof cause === 'string' ? cause.trim() : '';
  if (/unsupported remote command|unknown side chat|answered unexpectedly/i.test(message)) {
    return 'Your desktop cannot start side chats yet. Update Noyce on your computer, then try again.';
  }
  if (/timed? ?out|did not answer/i.test(message)) {
    return `${agent} took too long to start. Check that Noyce is running on your computer, then try again.`;
  }
  if (/not (installed|found)|no such file|cannot find|enoent/i.test(message)) {
    return `${agent} is not installed on this computer, or Noyce cannot find it. Install it or add it to your PATH, then try again.`;
  }
  if (/sign(ed)? ?in|log ?in|auth/i.test(message)) {
    return `${agent} is not signed in. Sign in to it in a terminal, then try again.`;
  }
  if (!message) return `The side chat did not start. Check that ${agent} is installed and signed in on your computer, then try again.`;
  return /[.!?]$/.test(message) ? message : `${message}.`;
}

/** The side chat's name: "Side chat: <main chat title>". */
export function sideChatTitle(mainTitle: string): string {
  const title = mainTitle.replace(/\s+/g, ' ').trim() || 'Untitled chat';
  return `Side chat: ${title.length > 120 ? `${title.slice(0, 117)}...` : title}`;
}

/** A stand-in row for a side chat that just started, until the chat list has it. */
export function provisionalSideChat(id: string, main: Chat, title: string, now: Date = new Date()): Chat {
  return {
    id,
    hostedId: id,
    title,
    agent: main.agent,
    model: main.model,
    managed: true,
    project: main.project,
    workspace: main.workspace,
    state: 'idle',
    lastAt: now.toISOString(),
    subagents: [],
  };
}

/** The requests that start a side chat, in order: what to launch, then the link and brief. */
export function sideChatRequests(mainId: string, sideId?: string): { plan: Record<string, unknown>; link: Record<string, unknown> | null } {
  return {
    plan: { type: 'side_chat_plan', session_id: mainId },
    link: sideId ? { type: 'side_chat_link', session_id: sideId, main_id: mainId } : null,
  };
}

/** Tag around the note and brief the desktop puts in front of a side chat's first message (crates/core/src/redact.rs). */
const SIDE_TAG = 'noyce_side_chat';

export type SideContext = {
  /** The main chat's title when the side chat started. */
  mainTitle: string;
  /** The brief of the main chat, as Markdown. */
  brief: string;
};

const unescapeAttribute = (value: string) => value.replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');

/**
 * Splits a side chat's first message into the context block the desktop sent with it and the
 * person's own words. Found by its tag, the same way in every agent's transcript (a paste wrapper
 * around the whole message is looked through). Null when the message has no such block.
 */
export function splitSideContext(text: string): { context: SideContext; text: string } | null {
  let body = text.trimStart();
  let wrapped = false;
  const paste = /^<pasted_content[\s][^>]*>/.exec(body);
  if (paste) { body = body.slice(paste[0].length).trimStart(); wrapped = true; }
  const open = new RegExp(`^<${SIDE_TAG}(?=[>\\s])([^>]*)>`).exec(body);
  if (!open) return null;
  const close = `</${SIDE_TAG}>`;
  const end = body.indexOf(close);
  if (end < 0) return null;
  const inner = body.slice(open[0].length, end).replace(new RegExp(`<\\\\/${SIDE_TAG}`, 'g'), `</${SIDE_TAG}`);
  let rest = body.slice(end + close.length).trim();
  // Claude Code closes the paste bare, or (newer versions) with its id: </pasted_content id="3ecc">.
  if (wrapped) rest = rest.replace(/<\/pasted_content(?:[ \t][^<>]*)?>\s*$/, '').trim();
  const title = /\bmain="([^"]*)"/.exec(open[1]);
  const from = inner.indexOf('<main-chat-brief>');
  const to = inner.lastIndexOf('</main-chat-brief>');
  const brief = from >= 0 && to > from ? inner.slice(from + '<main-chat-brief>'.length, to).trim() : inner.trim();
  return { context: { mainTitle: title ? unescapeAttribute(title[1]).trim() : '', brief }, text: rest };
}

/**
 * The inside of a paste wrapper around the whole message, or the text unchanged. Claude Code
 * saves a message Noyce typed into it as one paste; a paste that is only part of the message,
 * or several pastes, is left alone.
 */
export function unwrapWholePaste(text: string): string {
  const trimmed = text.trim();
  const open = /^<pasted_content(?:[\s][^<>]*)?>/.exec(trimmed);
  if (!open) return text;
  const body = trimmed.slice(open[0].length);
  const inner = body.replace(/<\/pasted_content(?:[ \t][^<>]*)?>\s*$/, '');
  if (inner === body || inner.includes('<pasted_content')) return text;
  return inner.trim();
}

/** Text compared by its words alone: the terminal may change line endings, tabs and spacing. */
function comparable(text: string): string {
  return text.replace(/\s+/g, ' ').trim();
}

/** Whether a saved user message is the one shown as pending while it was being sent. */
export function isSentMessage(saved: string, sent: string): boolean {
  const own = comparable(ownWords(unwrapWholePaste(saved)));
  return own !== '' && own === comparable(sent);
}

/** A message's own words: without a side chat's context block in front. */
export function ownWords(text: string): string {
  return splitSideContext(text)?.text ?? text;
}
