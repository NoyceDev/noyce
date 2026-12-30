/** A message the new-chat box sent, so its Up arrow can bring it back. */
export interface SentStart { text: string; at: number; chat?: string; paths?: string[] }

/** How many messages are kept for each project. */
const SENT_KEPT = 30;

/** What this window alone remembers: the files of unsent messages, and for the Up arrow what it sent, files included, and where each box is in it. */
export const inWindow = {
  files: new Map<string, File[]>(),
  sent: new Map<string, (SentStart & { files?: File[] })[]>(),
  walks: new Map<string, unknown>(),
};

function readSent(key: string): SentStart[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    return Array.isArray(list) ? list.filter((it) => typeof it?.text === 'string') : [];
  } catch { return []; }
}

/** Every stored key with one of these prefixes. */
function keysFrom(...prefixes: string[]): string[] {
  const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i));
  return keys.filter((key): key is string => prefixes.some((prefix) => key?.startsWith(prefix)));
}

/** Unsent text per conversation, kept on this device: it outlives the message box, a reload and a restart.
 * Attached files are kept in this window: they outlive the message box only. */
export const drafts = {
  get: (key: string): string => {
    try { return localStorage.getItem(`noyce-draft:${key}`) ?? ''; } catch { return ''; }
  },
  set: (key: string, text: string): void => {
    try {
      if (text) localStorage.setItem(`noyce-draft:${key}`, text); else localStorage.removeItem(`noyce-draft:${key}`);
    } catch { /* storage unavailable: the box still holds the text */ }
  },
  files: (key: string): File[] => inWindow.files.get(key) ?? [],
  setFiles: (key: string, files: File[]): void => { if (files.length) inWindow.files.set(key, files); else inWindow.files.delete(key); },
  /** The chat now goes by `to`: its text moves, and `from` keeps no copy that could come back after a send. */
  move: (from: string, to: string, text: string): void => {
    drafts.set(from, '');
    drafts.set(to, text);
    for (const map of [inWindow.files, inWindow.sent, inWindow.walks] as Map<string, unknown>[]) {
      if (map.has(from)) { map.set(to, map.get(from)); map.delete(from); }
    }
  },
  /** A chat may have got another id while its box was closed: what waits under one of `ids` is now under `key`. */
  claim: (key: string, ids: readonly (string | undefined)[]): void => {
    const waits = (id: string) => Boolean(drafts.get(id)) || drafts.files(id).length > 0;
    if (waits(key)) return;
    const from = ids.find((id) => id && id !== key && waits(id));
    if (from) drafts.move(from, key, drafts.get(from));
  },
  /** What the new-chat box sent for this project, newest first. Chats keep no list: their messages are one. */
  sent: (project: string): SentStart[] => readSent(`noyce-sent:${project}`),
  addSent: (project: string, entry: SentStart): void => {
    // A message this long is not typed; keeping it would fill the storage drafts need.
    if (entry.text.length > 32 * 1024) return;
    const key = `noyce-sent:${project}`;
    try { localStorage.setItem(key, JSON.stringify([entry, ...readSent(key)].slice(0, SENT_KEPT))); } catch { /* storage unavailable: only this window remembers it */ }
  },
  /** A deleted chat leaves no text behind, under any id it went by. */
  forget: (chat: { id: string; conversationId?: string; aliasIds?: string[] }): void => {
    const ids = new Set([chat.id, chat.conversationId, ...(chat.aliasIds ?? [])]);
    for (const key of ids) if (key) { drafts.set(key, ''); inWindow.files.delete(key); inWindow.sent.delete(key); inWindow.walks.delete(key); }
    for (const [key, list] of inWindow.sent) inWindow.sent.set(key, list.filter((it) => !it.chat || !ids.has(it.chat)));
    try {
      for (const key of keysFrom('noyce-sent:')) {
        const list = readSent(key);
        const kept = list.filter((it) => !it.chat || !ids.has(it.chat));
        if (kept.length !== list.length) localStorage.setItem(key, JSON.stringify(kept));
      }
    } catch { /* storage unavailable: nothing was kept */ }
  },
  /** Signing out leaves no typed text on this device: unsent and sent messages, and unsaved file edits. */
  clearAll: (): void => {
    inWindow.files.clear();
    inWindow.sent.clear();
    inWindow.walks.clear();
    try {
      for (const key of keysFrom('noyce-draft:', 'noyce-file-draft:', 'noyce-sent:')) localStorage.removeItem(key);
    } catch { /* storage unavailable: nothing was kept */ }
  },
};
