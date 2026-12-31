import { type ReactNode, useRef, useState } from 'react';
import type { Chat, DeleteChatOptions, Source } from '../data/source';
import { Confirm } from './Confirm';
import { useStillInCopies } from './ChatCopies';
import { Icon } from './Icon';
import { useBusy } from './busy';
import { drafts } from './drafts';
import { findShortcut } from './FindInChat';
import { ShareDialog } from './ShareChat';
import { SnoozeMenu } from './SnoozeMenu';
import { type PlaceAction, isSnoozed, placeChat } from './chat-place';

type Action = 'rename' | PlaceAction | 'delete' | 'hibernate' | 'wake';

/** What a busy action button says while its request runs. */
const BUSY_LABEL: Record<Action, string> = {
  pin: 'Pinning...', unpin: 'Unpinning...', snooze: 'Snoozing...', unsnooze: 'Bringing back...',
  rename: 'Saving...', archive: 'Archiving...', restore: 'Restoring...', delete: 'Deleting...', hibernate: 'Hibernating...', wake: 'Waking...',
};

export function ChatActions({ chat, source, onChanged, onFind, phoneItems }: {
  chat: Chat;
  source: Source;
  /** `until` is when a snoozed chat comes back. */
  onChanged: (id: string, action: Action, until?: string) => Promise<unknown>;
  /** Opens Find in chat; only for the chat on screen. */
  onFind?: () => void;
  /**
   * Controls the phone header has no room for. They show only in the phone sheet, above the chat
   * actions; `close` shuts the sheet first so the next thing (a dialog, a sheet) takes focus.
   */
  phoneItems?: (close: () => void) => ReactNode;
}) {
  const menu = useRef<HTMLDetailsElement>(null);
  const trigger = useRef<HTMLElement>(null);
  const [renaming, setRenaming] = useState(false);
  const [snoozing, setSnoozing] = useState(false);
  const [sharing, setSharing] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleteEverywhere, setDeleteEverywhere] = useState(false);
  const inCopies = useStillInCopies(source, confirming ? [chat.id] : null);
  const [title, setTitle] = useState('');
  // One action at a time per chat: a second press (or Enter) while one runs does nothing.
  const actions = useBusy();
  const busy = actions.busy();
  const [running, setRunning] = useState<Action | null>(null);
  const [error, setError] = useState('');
  const close = () => {
    if (menu.current) menu.current.open = false;
    setConfirming(false);
    setDeleteEverywhere(false);
    setRenaming(false);
    setSnoozing(false);
    trigger.current?.focus();
  };
  const apply = (action: Action, options?: DeleteChatOptions, until?: Date) => actions.run('chat', async () => {
    setRunning(action);
    setError('');
    try {
      if (action === 'hibernate' || action === 'wake') {
        if (!source.desktop) throw new Error('Connect to your desktop to hibernate or wake sessions.');
        await source.desktop.post(`sessions/${encodeURIComponent(chat.id)}/${action}`, {});
      } else if (action === 'delete') {
        // The same delete as the sidebar's "Delete chats": a running agent is stopped first.
        await source.deleteChat(chat.id, options);
        drafts.forget(chat);
      } else if (action === 'rename') {
        await source.command({ type: 'chat_presentation', session_id: chat.id, action, title: title.trim() }, 'chat_presentation_ack');
      } else {
        await placeChat(source, chat.id, action, until);
      }
      await onChanged(chat.id, action, until?.toISOString());
      close();
    } catch (cause) {
      setError(actionError(action, cause));
    } finally {
      setRunning(null);
    }
  });
  return <><details className="folder-menu chat-actions" ref={menu}
    onToggle={event => {
      const el = event.currentTarget;
      if (!el.open || !el.closest('.sidebar') || window.innerWidth <= 760) return;
      const popup = el.querySelector<HTMLElement>('.folder-popup');
      if (!popup) return;
      const anchor = el.getBoundingClientRect();
      popup.style.left = Math.max(8, Math.min(anchor.right, window.innerWidth - popup.offsetWidth - 8)) + 'px';
      popup.style.top = Math.max(8, Math.min(anchor.top, window.innerHeight - popup.offsetHeight - 8)) + 'px';
    }}
    onKeyDown={(event) => {
      if (event.key === 'Escape' && !confirming) { event.stopPropagation(); close(); }
    }}>
    <summary ref={trigger} className="icon-btn folder-menu-btn" aria-label={`Actions for ${chat.title}`} title="Chat actions"
      onClick={() => { setError(''); setRenaming(false); setSnoozing(false); }}>
      <Icon name="more" size={16} />
    </summary>
    {/* On a phone the menu is a sheet: a dimmed backdrop closes it, a titled head names it. It closes
        on click, after the press: hiding the pressed backdrop and moving focus during pointerdown
        crashed current Chromium (Playwright 1.64 build 1248), the engine family the apps embed. */}
    <div className="menu-backdrop sheet-only" aria-hidden="true" onClick={close} />
    <div className="menu folder-popup" role="group" aria-label="Chat actions">
      <div className="label menu-head sheet-only"><span className="grow">Chat actions</span><button type="button" className="menu-close" aria-label="Close menu" onClick={close}><Icon name="close" size={16} /></button></div>
      {!renaming && !snoozing && phoneItems && <div className="sheet-only">{phoneItems(close)}<hr /></div>}
      {renaming ? <form onSubmit={(event) => { event.preventDefault(); void apply('rename'); }}>
        <label>Chat title <input className="filter-search" autoFocus maxLength={120} value={title}
          onChange={(event) => setTitle(event.target.value)} /></label>
        <button type="submit" className="btn" disabled={busy || !title.trim()}>{running === 'rename' ? BUSY_LABEL.rename : 'Save title'}</button>
        <button type="button" className="btn" onClick={close}>Cancel</button>
      </form> : snoozing ? <SnoozeMenu busy={busy} onSnooze={(until) => void apply('snooze', undefined, until)} onCancel={close} /> : <>
        {onFind && <button type="button" className="menu-item" onClick={() => { close(); onFind(); }}><span className="grow">Find in chat</span><span className="sub small keys">{findShortcut()}</span></button>}
        {/* The toolbar has a button for it, except where it is too narrow for one more. */}
        {onFind && source.desktop && <button type="button" className="menu-item" onClick={() => { close(); setSharing(true); }}>Share chat</button>}
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => void apply(chat.pinned ? 'unpin' : 'pin')}>{running === 'pin' || running === 'unpin' ? BUSY_LABEL[running] : chat.pinned ? 'Unpin' : 'Pin'}</button>
        {!chat.archived && (isSnoozed(chat)
          ? <button type="button" className="menu-item" disabled={busy} onClick={() => void apply('unsnooze')}>{running === 'unsnooze' ? BUSY_LABEL.unsnooze : 'Bring back now'}</button>
          : <button type="button" className="menu-item" disabled={busy} onClick={() => { setError(''); setSnoozing(true); }}>Snooze...</button>)}
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => { setTitle(chat.title); setRenaming(true); }}>Rename</button>
        {source.desktop && chat.managed !== false && (
          <button type="button" className="menu-item" disabled={busy}
            onClick={() => void apply(chat.hibernated ? 'wake' : 'hibernate')}>
            {running === 'hibernate' || running === 'wake' ? BUSY_LABEL[running] : chat.hibernated ? 'Wake session' : 'Hibernate'}
          </button>
        )}
        <button type="button" className="menu-item" disabled={busy}
          onClick={() => void apply(chat.archived ? 'restore' : 'archive')}>{running === 'archive' || running === 'restore' ? BUSY_LABEL[running] : chat.archived ? 'Restore' : 'Archive'}</button>
        <button type="button" className="menu-item danger" disabled={busy} onClick={() => { setDeleteEverywhere(false); setConfirming(true); }}>{running === 'delete' ? BUSY_LABEL.delete : 'Delete'}</button>
      </>}
      {error && <p role="alert">{error}</p>}
    </div>
    {confirming && <Confirm title={`Delete ${chat.title}?`}
      body={deleteBody(chat, deleteEverywhere) + inCopies}
      action={deleteEverywhere ? 'Delete everywhere' : 'Delete chat'}
      onCancel={() => { setConfirming(false); setDeleteEverywhere(false); trigger.current?.focus(); }}
      onConfirm={() => { const opts = deleteEverywhere ? { deleteEverywhere: true } : undefined; setConfirming(false); setDeleteEverywhere(false); void apply('delete', opts); }}>
      <label className="menu-item check-item confirm-check">
        <input className="control-check" type="checkbox" checked={deleteEverywhere} onChange={(e) => setDeleteEverywhere(e.target.checked)} />
        <span className="grow">Also delete agent&apos;s local history</span>
      </label>
    </Confirm>}
  </details>
  {sharing && <ShareDialog source={source} chat={chat} onClose={() => setSharing(false)} />}</>;
}

/** What deleting removes, said plainly for the kind of chat it is. */
export function deleteBody(chat: Pick<Chat, 'managed' | 'state' | 'agent'>, deleteEverywhere = false): string {
  const running = chat.state === 'running' || chat.state === 'waiting';
  if (deleteEverywhere) {
    return `${running ? 'Noyce stops its agent first, then removes the chat from Noyce' : 'This removes the chat from Noyce'} and deletes the agent's local history files on this computer. Your repository files and any worktree stay in place.`;
  }
  if (chat.managed === false) {
    return 'This chat was started outside Noyce, so deleting hides it in Noyce for good. Its history stays in the agent\'s own files and your repository files stay in place.';
  }
  return `${running ? 'Noyce stops its agent first, then removes the chat. ' : 'This removes the chat from Noyce. '}The agent keeps its own history, and your repository files and any worktree stay in place.`;
}

/** A failed chat action in plain words: what failed, why, and what to do. The chat is left as it was. */
export function actionError(action: Action, cause: unknown): string {
  const why = (cause instanceof Error && cause.message ? cause.message : 'The computer did not answer.').trim();
  const sentence = /[.!?]$/.test(why) ? why : `${why}.`;
  return `Could not ${action === 'unsnooze' ? 'bring back' : action} this chat. ${sentence}${/try again/i.test(why) ? '' : ' Nothing changed; try again.'}`;
}
