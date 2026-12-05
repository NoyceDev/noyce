// Export chat: a small menu on every chat view that copies or saves the whole conversation as
// Markdown, for a manual handoff to another agent or to keep. The desktop builds the file from its
// database, so it holds every message (all pages, every agent the chat went through), not just
// what this view has loaded. Works for chats running outside Noyce too: reading needs no control.
import { useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { copyText } from './Copy';
import { Icon } from './Icon';
import { saveToDevice } from './save';
import { useViewportMenu } from './use-viewport-menu';
import { type ChatExport, type ExportAction, exportError, exportLabel, exportRequest, exportToast, parseExport } from './chat-export';

/** Large chats take a few seconds to read and the phone path relays the file in chunks. */
const EXPORT_TIMEOUT_MS = 120_000;

const HINT: Record<ExportAction, string> = {
  copy: 'Every message, for pasting into another agent',
  save: 'A .md file named after the chat',
  brief: 'Goal, current state, open questions and files',
};

const ICON: Record<ExportAction, string> = { copy: 'copy', save: 'download', brief: 'file' };

/**
 * Starts the copy inside the click, before the export arrives: browsers that only allow a copy
 * during the press (Safari) accept a pending clipboard item. Falls back to a plain copy after.
 */
async function copyWhenReady(text: Promise<string>, container?: HTMLElement): Promise<boolean> {
  const Item = (globalThis as { ClipboardItem?: typeof ClipboardItem }).ClipboardItem;
  if (Item && navigator.clipboard?.write) {
    try {
      await navigator.clipboard.write([new Item({ 'text/plain': text.then((value) => new Blob([value], { type: 'text/plain' })) })]);
      return true;
    } catch { /* fall back below */ }
  }
  try {
    return await copyText(await text, container);
  } catch {
    return false;
  }
}

export function ExportChatMenu({ source, chat, onToast }: { source: Source; chat: Chat; onToast: (message: string) => void }) {
  const menu = useRef<HTMLDetailsElement>(null);
  const trigger = useRef<HTMLElement>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<ExportAction | null>(null);
  const [problem, setProblem] = useState<{ action: ExportAction; message: string } | null>(null);
  // An export that arrived but could not be copied (the browser blocked it): one more press copies it.
  const [ready, setReady] = useState<{ action: ExportAction; data: ChatExport } | null>(null);
  const popup = useViewportMenu<HTMLDivElement>(open);

  const close = () => {
    if (menu.current) menu.current.open = false;
    trigger.current?.focus();
  };

  const run = async (action: ExportAction) => {
    if (busy) return;
    setBusy(action);
    setProblem(null);
    setReady(null);
    const pending = source.command(exportRequest(chat.id, action), 'chat_export', EXPORT_TIMEOUT_MS)
      .then((reply) => parseExport(reply, chat.title));
    // Started now so the copy still counts as part of this press.
    const copied = action === 'save' ? null : copyWhenReady(pending.then((data) => data.markdown), menu.current ?? undefined);
    try {
      const data = await pending;
      if (action === 'save') {
        const saved = await saveToDevice(data.fileName, { text: data.markdown });
        if (saved === 'failed') throw new Error('The export is ready but this device could not save the file. Try again, or use Copy as Markdown instead.');
        onToast(exportToast('save', data, saved));
      } else if (await copied) {
        onToast(exportToast(action, data));
      } else {
        setReady({ action, data });
        setProblem({ action, message: 'The export is ready, but the browser blocked the copy because it took a moment. Press Copy now to copy it.' });
        return;
      }
      close();
    } catch (cause) {
      setProblem({ action, message: exportError(cause) });
    } finally {
      setBusy(null);
    }
  };

  const copyNow = async () => {
    if (!ready) return;
    const ok = await copyText(ready.data.markdown, menu.current ?? undefined);
    if (!ok) {
      setProblem({ action: ready.action, message: 'Copying is blocked here. Use Save as Markdown file instead, then open the file and copy from it.' });
      return;
    }
    onToast(exportToast(ready.action, ready.data));
    setReady(null);
    setProblem(null);
    close();
  };

  return <details className="folder-menu chat-export" ref={menu} data-busy={busy ? 'true' : undefined}
    onToggle={(event) => {
      const isOpen = (event.currentTarget as HTMLDetailsElement).open;
      setOpen(isOpen);
      if (isOpen && !busy) { setProblem(null); setReady(null); }
    }}
    onKeyDown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); close(); } }}>
    <summary ref={trigger} className="icon-btn" aria-label="Export chat" title="Export chat: copy or save the whole chat as Markdown" aria-busy={busy ? true : undefined}>
      <Icon name="export" size={16} />
    </summary>
    <div className="menu-backdrop sheet-only" aria-hidden="true" onClick={close} />
    <div ref={popup} className="menu folder-popup chat-export-menu" role="group" aria-label="Export chat options" aria-busy={busy ? true : undefined}>
      <div className="label menu-head"><span className="grow">Export the whole chat</span><button type="button" className="menu-close" aria-label="Close menu" onClick={close}><Icon name="close" size={16} /></button></div>
      {(['copy', 'save', 'brief'] as const).map((action) => (
        <button key={action} type="button" className="menu-item" disabled={busy !== null} aria-busy={busy === action ? true : undefined}
          onClick={() => void run(action)}>
          <Icon name={ICON[action]} size={16} />
          <span className="grow">{exportLabel(action, busy)}<span className="sub small">{HINT[action]}</span></span>
        </button>
      ))}
      {problem && <div className="chat-export-problem" role="alert">
        <p className="small">{problem.message}</p>
        {ready
          ? <button type="button" className="btn sm" onClick={() => void copyNow()}>Copy now</button>
          : <button type="button" className="btn sm" disabled={busy !== null} onClick={() => void run(problem.action)}>Try again</button>}
      </div>}
      <p className="foot" role="status">{busy ? 'Exporting the whole chat. Long chats take a few seconds.' : 'Includes every message, not just what is loaded here. Secrets are redacted.'}</p>
    </div>
  </details>;
}
