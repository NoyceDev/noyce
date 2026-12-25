// What the person sent before, for the message box's Up arrow, and the size past which a paste
// is attached as a file. Kept free of React so tests can drive it; use-recall.ts is the box's side.
import type { Message } from '../data/source';
import { shownName } from '../ui/send-to-agent';
import { ownWords, unwrapWholePaste } from '../ui/side-chat';
import { splitAttachmentsText } from './sources';

/** A paste of this many bytes or more becomes a text attachment. */
export const LARGE_PASTE_BYTES = 32 * 1024;

export function isLargePaste(text: string): boolean {
  // A character is at most three bytes here, so short pastes are not encoded at all.
  return text.length * 3 >= LARGE_PASTE_BYTES && new TextEncoder().encode(text).length >= LARGE_PASTE_BYTES;
}

/** The words of each attached file that was a paste, so it can go back into the message. */
export const pastedText = new WeakMap<File, string>();

/** A large paste as a text attachment, with a name none of `existing` has. */
export function pasteFile(text: string, existing: { name: string }[]): File {
  const taken = new Set(existing.map((f) => f.name.toLowerCase()));
  let name = 'Pasted text.txt';
  for (let n = 2; taken.has(name.toLowerCase()); n++) name = `Pasted text (${n}).txt`;
  const file = new File([text], name, { type: 'text/plain' });
  pastedText.set(file, text);
  return file;
}

/** One message the person sent. */
export interface Earlier {
  text: string;
  at: number;
  /** Attached files that can be brought back (pictures and large pastes), as the message named them. */
  paths: string[];
  /** Pictures pasted into the agent itself, kept in the agent's history. */
  images?: { event: string; count: number };
  /** The chat that holds them. */
  chat?: string;
  /** The files themselves, while this window still has them. */
  files?: File[];
}

const PICTURE = /\.(png|jpe?g|gif|webp|bmp)$/i;
/** The desktop saves "Pasted text (2).txt" as "Pasted_text__2_.txt". */
const PASTE = /^pasted[ _]text[ _()0-9]*\.txt$/i;
/** What a message with files and no words says. */
const ONLY_FILES = 'Take a look at the attached files.';

export const isPasteName = (path: string): boolean => PASTE.test(shownName(path));

/** A sent message as it goes back into the box: its words, and the files that can come with it. */
export function sentAs(sent: string): { text: string; paths: string[] } {
  const { body, files } = splitAttachmentsText(unwrapWholePaste(sent));
  const paths = files.filter((path) => PICTURE.test(path) || isPasteName(path));
  // Other files cannot be read back whole: their paths stay in the words, as they were sent.
  const others = files.filter((path) => !paths.includes(path));
  const words = files.length && body.trim() === ONLY_FILES ? '' : body;
  const kept = others.length ? `Attached files:\n${others.map((path) => `- ${path}`).join('\n')}` : '';
  return { text: [words, kept].filter(Boolean).join('\n\n'), paths };
}

/** The person's messages in a chat, newest first. */
export function fromMessages(messages: Message[], chat: string): Earlier[] {
  const out: Earlier[] = [];
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.role !== 'user' || m.fromLead) continue;
    const lines = sentAs(ownWords(m.text));
    const words = lines.text.split('\n');
    let pictures = 0;
    // "[Image]" lines stand for pictures pasted into the agent (see UserMessage in Chat.tsx).
    while (words.length && /^\[Image(?::\s*source:\s*.+)?\]$/.test(words[words.length - 1].trim())) { words.pop(); pictures++; }
    const text = words.join('\n').trimEnd();
    if (!text && !lines.paths.length && !pictures) continue;
    out.push({ text, paths: lines.paths, images: pictures ? { event: m.id, count: pictures } : undefined, chat, at: Date.parse(m.at) || 0 });
  }
  return out;
}

/** The words two copies of a message share: kept path lines and spacing aside. */
const words = (text: string) => splitAttachmentsText(text).body.replace(/\s+/g, ' ').trim();
/** A phone's clock and the computer's differ by no more than this. */
const SKEW_MS = 5 * 60_000;

/**
 * `saved` (the chat's own messages, or what the new-chat box kept) with `here`, what this window
 * sent: a queued message is not in the chat yet, and the window still has the files themselves.
 * Newest first, the same message twice in a row once.
 */
export function merge(saved: Earlier[], here: Earlier[]): Earlier[] {
  const all = [...saved];
  for (const sent of here) {
    const at = all.findIndex((it) => words(it.text) === words(sent.text) && it.at >= sent.at - SKEW_MS && !(it.files && sent.files));
    if (at < 0) all.push(sent);
    else if (sent.files?.length) all[at] = { ...all[at], text: sent.text, files: sent.files };
  }
  all.sort((a, b) => b.at - a.at);
  return all.filter((it, i) => i === 0 || it.text !== all[i - 1].text || it.paths.join() !== all[i - 1].paths.join()
    || it.files?.length !== all[i - 1].files?.length || it.images?.event !== all[i - 1].images?.event);
}

/** A data: URL's bytes as a file. Decoded here: the page's policy does not let it fetch data: URLs. */
export function dataUrlFile(url: string, name: string): File {
  const [head, data = ''] = url.split(',');
  const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
  return new File([bytes], name, { type: /^data:([^;,]*)/.exec(head)?.[1] || '' });
}

/**
 * Whether the cursor at `pos` is on the box's first or last line as drawn, wrapped lines included.
 * The textarea does not say, so its current line is laid out once more in a hidden copy.
 */
export function cursorOnLine(el: HTMLTextAreaElement, pos: number, edge: 'first' | 'last'): boolean {
  const value = el.value;
  const nl = edge === 'first' ? value.indexOf('\n') : value.lastIndexOf('\n');
  if (nl >= 0 && (edge === 'first' ? pos > nl : pos <= nl)) return false;
  const line = edge === 'first' ? value.slice(0, nl < 0 ? value.length : nl) : value.slice(nl + 1);
  const column = edge === 'first' || nl < 0 ? pos : pos - nl - 1;
  const style = getComputedStyle(el);
  const copy = document.createElement('div');
  for (const name of ['paddingLeft', 'paddingRight', 'fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'fontVariant', 'letterSpacing', 'wordSpacing', 'lineHeight', 'textIndent', 'textTransform', 'tabSize', 'overflowWrap', 'wordBreak', 'direction'] as const) copy.style[name] = style[name];
  Object.assign(copy.style, { position: 'absolute', top: '0', left: '0', visibility: 'hidden', boxSizing: 'border-box', width: `${el.clientWidth}px`, whiteSpace: 'pre-wrap' });
  // The zero-width space gives the end of the line a place of its own.
  const node = document.createTextNode(`${line}\u200b`);
  copy.append(node);
  document.body.append(copy);
  const range = document.createRange();
  const top = (i: number) => { range.setStart(node, i); range.setEnd(node, i + 1); return range.getBoundingClientRect().top; };
  const same = Math.abs(top(column) - top(edge === 'first' ? 0 : line.length)) < 2;
  copy.remove();
  return same;
}
