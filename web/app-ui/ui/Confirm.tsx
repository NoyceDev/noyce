// A small confirmation dialog for destructive actions. Cancel is focused first.
import { type ReactNode, useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';

export function Confirm({ title, body, action, onConfirm, onCancel, tone = 'danger', children, disabled }: { title: string; body: string; action: string; onConfirm: () => void; onCancel: () => void; /** Danger fills the action red; use primary for a change that loses nothing. */ tone?: 'danger' | 'primary'; /** Extra fields, such as typing a name to confirm. */ children?: ReactNode; /** Holds the action until the fields are right or the work is done. */ disabled?: boolean }) {
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    cancel.current?.focus();
    // Captured first and stopped, so Escape closes only this dialog, not the one beneath it.
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); onCancel(); } };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onCancel]);
  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onCancel(); }}>
      <div className="modal confirm" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-body">
        <h2 id="confirm-title">{title}</h2>
        <p id="confirm-body">{body}</p>
        {children}
        <div className="confirm-actions">
          <button type="button" ref={cancel} className="btn outline lg" onClick={onCancel}>Cancel</button>
          <button type="button" className={`btn ${tone === 'danger' ? 'danger-solid' : 'primary'} lg`} disabled={disabled} onClick={onConfirm}>{action}</button>
        </div>
      </div>
    </div>, document.body
  );
}
