// A small confirmation dialog for destructive actions. Cancel is focused first.
import { type ButtonHTMLAttributes, type ReactNode, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useFocusTrap } from './focus-trap';

export function Confirm({ title, body, action, onConfirm, onCancel, tone = 'danger', cancelLabel = 'Cancel', children, disabled, busyAction }: { title: string; body: string; action: string; /** Return the work's promise to keep the dialog's action pressed once until it settles. */ onConfirm: () => void | Promise<unknown>; onCancel: () => void; /** What the action button says while that work runs, such as "Merging...". */ busyAction?: string; /** Danger fills the action red; use primary for a change that loses nothing. */ tone?: 'danger' | 'primary'; /** What the other button says when it is an answer of its own, such as "Keep waiting". */ cancelLabel?: string; /** Extra fields, such as typing a name to confirm. */ children?: ReactNode; /** Holds the action until the fields are right or the work is done. */ disabled?: boolean }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  useFocusTrap(box);
  // A second press (or Enter) while the confirmed work runs does nothing.
  const pressed = useRef(false);
  const [working, setWorking] = useState(false);
  const confirm = () => {
    if (pressed.current || disabled) return;
    const work = onConfirm() as Promise<unknown> | undefined;
    if (!work || typeof work.then !== 'function') return;
    pressed.current = true;
    setWorking(true);
    void Promise.resolve(work).catch(() => undefined).finally(() => { pressed.current = false; setWorking(false); });
  };
  // A ref, so a new onCancel from the parent does not move focus back to Cancel.
  const cancelled = useRef(onCancel);
  cancelled.current = onCancel;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    cancel.current?.focus();
    // Captured first and stopped, so Escape closes only this dialog, not the one beneath it.
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); cancelled.current(); } };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      // Focus goes back to whatever opened the dialog, if it is still on the page.
      if (before && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onCancel(); }}>
      <div ref={box} className="modal confirm" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-body">
        <h2 id="confirm-title">{title}</h2>
        <p id="confirm-body">{body}</p>
        {children}
        <div className="confirm-actions">
          <button type="button" ref={cancel} className="btn outline lg" onClick={onCancel}>{cancelLabel}</button>
          <button type="button" className={`btn ${tone === 'danger' ? 'danger-solid' : 'primary'} lg`} disabled={disabled || working} onClick={confirm}>{working && busyAction ? busyAction : action}</button>
        </div>
      </div>
    </div>, document.body
  );
}

/** A button for something that cannot be brought back: it says what goes, and asks first. */
export function AskButton({ title, body, action, tip, onConfirm, ...button }: { title: string; body: string; action: string; /** The tooltip of a button that shows only an icon. */ tip?: string; onConfirm: () => void | Promise<unknown> } & ButtonHTMLAttributes<HTMLButtonElement>) {
  const [asking, setAsking] = useState(false);
  return (
    <>
      <button type="button" title={tip} {...button} onClick={() => setAsking(true)} />
      {asking && <Confirm title={title} body={body} action={action} onCancel={() => setAsking(false)} onConfirm={() => { setAsking(false); void onConfirm(); }} />}
    </>
  );
}

/** For something that can be brought back: it goes at once, and a line offers it back. */
export function useUndo(): { offer: (text: string, undo: () => void) => void; line: ReactNode } {
  const [last, setLast] = useState<{ text: string; undo: () => void } | null>(null);
  return {
    offer: (text, undo) => setLast({ text, undo }),
    line: last && (
      <div className="set-row" role="status">
        <span className="grow">{last.text}</span>
        <button type="button" className="btn sm outline" onClick={() => { last.undo(); setLast(null); }}>Undo</button>
      </div>
    ),
  };
}
