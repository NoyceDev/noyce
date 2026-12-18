/** Unsent text per conversation, kept on this device: it outlives the message box, a reload and a restart. */
export const drafts = {
  get: (key: string): string => {
    try { return localStorage.getItem(`noyce-draft:${key}`) ?? ''; } catch { return ''; }
  },
  set: (key: string, text: string): void => {
    try {
      if (text) localStorage.setItem(`noyce-draft:${key}`, text); else localStorage.removeItem(`noyce-draft:${key}`);
    } catch { /* storage unavailable: the box still holds the text */ }
  },
  /** The chat now goes by `to`: its text moves, and `from` keeps no copy that could come back after a send. */
  move: (from: string, to: string, text: string): void => {
    drafts.set(from, '');
    drafts.set(to, text);
  },
  /** A deleted chat leaves no text behind, under any id it went by. */
  forget: (chat: { id: string; conversationId?: string; aliasIds?: string[] }): void => {
    for (const key of new Set([chat.id, chat.conversationId, ...(chat.aliasIds ?? [])])) if (key) drafts.set(key, '');
  },
  /** Signing out leaves no typed text on this device: unsent messages and unsaved file edits. */
  clearAll: (): void => {
    try {
      const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i));
      for (const key of keys) if (key?.startsWith('noyce-draft:') || key?.startsWith('noyce-file-draft:')) localStorage.removeItem(key);
    } catch { /* storage unavailable: nothing was kept */ }
  },
};
