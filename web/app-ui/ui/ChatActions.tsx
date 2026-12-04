import { type ReactNode, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Confirm } from './Confirm';
import { Icon } from './Icon';

type Action = 'rename' | 'archive' | 'restore' | 'delete' | 'hibernate' | 'wake';

export function ChatActions({ chat, source, onChanged, phoneItems }: {
  chat: Chat;
  source: Source;
  onChanged: (id: string, action: Action) => Promise<unknown>;
  /**
   * Controls the phone header has no room for. They show only in the phone sheet, above the chat
   * actions; `close` shuts the sheet first so the next thing (a dialog, a sheet) takes focus.
   */
  phoneItems?: (close: () => void) => ReactNode;
}) {
  const menu = useRef<HTMLDetailsElement>(null);
  const trigger = useRef<HTMLElement>(null);
  const [renaming, setRenaming] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const close = () => {
    if (menu.current) menu.current.open = false;
    setConfirming(false);
    setRenaming(false);
    trigger.current?.focus();
  };
  const apply = async (action: Action) => {
    setBusy(true);
    setError('');
    try {
      if (action === 'hibernate' || action === 'wake') {
        if (!source.desktop) throw new Error('Connect to your desktop to hibernate or wake sessions.');
        await source.desktop.post(`sessions/${encodeURIComponent(chat.id)}/${action}`, {});
      } else {
        await source.command({
          type: 'chat_presentation', session_id: chat.id, action,
          ...(action === 'rename' && { title: title.trim() }),
        }, 'chat_presentation_ack');
      }
      await onChanged(chat.id, action);
      close();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not update this chat. Try again.');
    } finally {
      setBusy(false);
    }
  };
  return <details className="folder-menu chat-actions" ref={menu}
    onKeyDown={(event) => {
      if (event.key === 'Escape' && !confirming) { event.stopPropagation(); close(); }
    }}>
    <summary ref={trigger} className="icon-btn folder-menu-btn" aria-label={`Actions for ${chat.title}`} title="Chat actions"
      onClick={() => { setError(''); setRenaming(false); }}>
      <Icon name="more" size={16} />
    </summary>
    {/* On a phone the menu is a sheet: a dimmed backdrop closes it, a titled head names it. It closes
        on click, after the press: hiding the pressed backdrop and moving focus during pointerdown
        crashed current Chromium (Playwright 1.64 build 1248), the engine family the apps embed. */}
    <div className="menu-backdrop sheet-only" aria-hidden="true" onClick={close} />
    <div className="menu folder-popup" role="group" aria-label="Chat actions">
      <div className="label menu-head sheet-only"><span className="grow">Chat actions</span><button type="button" className="menu-close" aria-label="Close menu" onClick={close}><Icon name="close" size={16} /></button></div>
      {!renaming && phoneItems && <div className="sheet-only">{phoneItems(close)}<hr /></div>}
      {renaming ? <form onSubmit={(event) => { event.preventDefault(); void apply('rename'); }}>
        <label>Chat title <input className="filter-search" autoFocus maxLength={120} value={title}
          onChange={(event) => setTitle(event.target.value)} /></label>
        <button type="submit" className="btn" disabled={busy || !title.trim()}>Save title</button>
        <button type="button" className="btn" onClick={close}>Cancel</button>
      </form> : <>
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => { setTitle(chat.title); setRenaming(true); }}>Rename</button>
        {source.desktop && chat.managed !== false && (
          <button type="button" className="menu-item" disabled={busy}
            onClick={() => void apply(chat.hibernated ? 'wake' : 'hibernate')}>
            {chat.hibernated ? 'Wake session' : 'Hibernate'}
          </button>
        )}
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => void apply(chat.archived ? 'restore' : 'archive')}>{chat.archived ? 'Restore' : 'Archive'}</button>
        <button type="button" className="menu-item danger" disabled={busy} onClick={() => setConfirming(true)}>Delete</button>
      </>}
      {error && <p role="alert">{error}</p>}
    </div>
    {confirming && <Confirm title={`Delete ${chat.title}?`}
      body="This removes the chat from Gnomcode. The agent keeps its own history and your repository files stay in place."
      action="Delete chat" onCancel={() => { setConfirming(false); trigger.current?.focus(); }}
      onConfirm={() => { setConfirming(false); void apply('delete'); }} />}
  </details>;
}
