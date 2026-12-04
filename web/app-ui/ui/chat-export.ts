// Export a whole chat as Markdown, for a manual handoff to another agent or to keep. The desktop
// builds the file from its database (every page, every agent the chat went through), so it is the
// whole chat, not just what this view has loaded. These helpers turn its reply into words.

export type ExportAction = 'copy' | 'save' | 'brief';

export interface ChatExport {
  markdown: string;
  fileName: string;
  title: string;
  messages: number;
  toolSteps: number;
  omitted: number;
  truncated: boolean;
  briefOnly: boolean;
}

/** The `export_chat` request for a chat. */
export function exportRequest(chatId: string, action: ExportAction): Record<string, unknown> {
  return { type: 'export_chat', session_id: chatId, brief: action === 'brief' };
}

const count = (value: unknown) => (typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.floor(value) : 0);

/** Reads the desktop's `chat_export` reply; throws when it carries no file. */
export function parseExport(reply: Record<string, unknown>, fallbackTitle = ''): ChatExport {
  if (typeof reply.markdown !== 'string' || !reply.markdown) {
    throw new Error('Your desktop sent back an empty export. Update Noyce on your computer, then try again.');
  }
  const title = typeof reply.title === 'string' && reply.title.trim() ? reply.title : fallbackTitle;
  return {
    markdown: reply.markdown,
    fileName: typeof reply.file_name === 'string' && reply.file_name.trim() ? reply.file_name : exportFileName(title),
    title,
    messages: count(reply.messages),
    toolSteps: count(reply.tool_steps),
    omitted: count(reply.omitted),
    truncated: reply.truncated === true,
    briefOnly: reply.brief_only === true,
  };
}

/** A file name from the chat title and today's date, e.g. `fix-flaky-cart-test-2026-12-04.md`. */
export function exportFileName(title: string, now: Date = new Date()): string {
  const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 60).replace(/-+$/g, '') || 'noyce-chat';
  return `${slug}-${now.toISOString().slice(0, 10)}.md`;
}

const plural = (n: number, word: string) => `${n.toLocaleString('en-US')} ${word}${n === 1 ? '' : 's'}`;

/** What happened, for the toast after an export. */
export function exportToast(action: ExportAction, data: ChatExport, saved: 'saved' | 'shared' = 'saved'): string {
  if (action === 'brief') return 'Copied the handoff brief. Paste it into another agent to pick up where this chat left off.';
  const what = data.messages === 0
    ? 'It has no messages yet.'
    : `${plural(data.messages, 'message')}${data.toolSteps ? ` and ${plural(data.toolSteps, 'tool step')}` : ''}.`;
  const cut = data.truncated ? ' The chat is too long to export whole, so the earliest messages were left out. The brief at the top still has the original request.' : '';
  if (action === 'save') {
    if (saved === 'shared') return `Shared ${data.fileName}.${cut}`;
    return `Saved ${data.fileName} to your downloads: ${what}${cut}`;
  }
  return data.messages === 0 ? `Copied the chat. ${what}` : `Copied the whole chat: ${what}${cut}`;
}

/** Why an export failed, in words that say what to do next. */
export function exportError(cause: unknown): string {
  const message = cause instanceof Error ? cause.message.trim() : '';
  if (/unsupported remote command|answered unexpectedly/i.test(message)) {
    return 'Your desktop cannot export chats yet. Update Noyce on your computer, then try again.';
  }
  if (/timed? ?out|did not answer/i.test(message)) {
    return 'Your desktop took too long to build the export. A very long chat can take a while: try again, and keep Noyce open on your computer.';
  }
  if (!message) return 'Could not export this chat. Check that Noyce is running on your computer, then try again.';
  return /[.!?]$/.test(message) ? message : `${message}.`;
}

/** Menu wording while one action runs. */
export function exportLabel(action: ExportAction, busy: ExportAction | null): string {
  if (busy === action) return 'Exporting...';
  return action === 'copy' ? 'Copy as Markdown' : action === 'save' ? 'Save as Markdown file' : 'Copy handoff brief only';
}
