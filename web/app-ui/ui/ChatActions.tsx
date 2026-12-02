import { useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Confirm } from './Confirm';
import { Icon } from './Icon';

type Action = 'rename' | 'archive' | 'restore' | 'delete';

export function ChatActions({ chat, source, onChanged }: {
  chat: Chat;
  source: Source;
  onChanged: (id: string, action: Action) => Promise<unknown>;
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
      await source.command({
        type: 'chat_presentation', session_id: chat.id, action,
        ...(action === 'rename' && { title: title.trim() }),
      }, 'chat_presentation_ack');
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
    <div className="menu folder-popup" aria-label="Chat actions">
      {renaming ? <form onSubmit={(event) => { event.preventDefault(); void apply('rename'); }}>
        <label>Chat title <input className="filter-search" autoFocus maxLength={120} value={title}
          onChange={(event) => setTitle(event.target.value)} /></label>
        <button type="submit" className="btn" disabled={busy || !title.trim()}>Save title</button>
        <button type="button" className="btn" onClick={close}>Cancel</button>
      </form> : <>
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => { setTitle(chat.title); setRenaming(true); }}>Rename</button>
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
