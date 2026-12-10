// Shared presentation primitives: status badge, empty state and list row. Rendering only; the
// state they show is decided by the caller (and by the daemon).
import type { ReactNode } from 'react';

export type BadgeTone = 'ok' | 'warn' | 'danger' | 'info' | 'muted' | 'neutral';

// Fixed colours per tone, always with a text label so colour is never the only signal.
export function StatusBadge({ tone = 'neutral', children, title }: { tone?: BadgeTone; children: ReactNode; title?: string }) {
  return <span className={`status-badge${tone === 'neutral' ? '' : ` ${tone}`}`} title={title}>{children}</span>;
}

// An empty list says why it is empty and what to do next.
export function EmptyState({ title, reason, action }: { title: string; reason?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty-state" role="status">
      <h3>{title}</h3>
      {reason ? <p>{reason}</p> : null}
      {action}
    </div>
  );
}

export function ListRow({ title, meta, lead, trail, quiet, onClick, selected }: {
  title: ReactNode; meta?: ReactNode; lead?: ReactNode; trail?: ReactNode; quiet?: boolean; onClick?: () => void; selected?: boolean;
}) {
  const body = (
    <>
      {lead}
      <span className="grow"><span className="title" style={{ display: 'block' }}>{title}</span>{meta ? <span className="meta" style={{ display: 'block' }}>{meta}</span> : null}</span>
    </>
  );
  return (
    <div className={`list-row${quiet ? ' row-quiet-actions' : ''}`} aria-current={selected ? 'true' : undefined}>
      {onClick ? <button type="button" className="list-row-main" onClick={onClick} style={{ all: 'unset', display: 'flex', alignItems: 'center', gap: 12, flex: 1, minWidth: 0, cursor: 'pointer' }}>{body}</button> : body}
      {trail}
    </div>
  );
}
