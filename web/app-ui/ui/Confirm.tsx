// A small confirmation dialog for destructive actions. Cancel is focused first.
import { useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';

export function Confirm({ title, body, action, onConfirm, onCancel }: { title: string; body: string; action: string; onConfirm: () => void; onCancel: () => void }) {
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    cancel.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') onCancel(); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onCancel]);
  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onCancel(); }}>
      <div className="modal confirm" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-body">
        <h2 id="confirm-title">{title}</h2>
        <p id="confirm-body">{body}</p>
        <div className="confirm-actions">
          <button type="button" ref={cancel} className="btn outline lg" onClick={onCancel}>Cancel</button>
          <button type="button" className="btn danger-solid lg" onClick={onConfirm}>{action}</button>
        </div>
      </div>
    </div>, document.body
  );
}
