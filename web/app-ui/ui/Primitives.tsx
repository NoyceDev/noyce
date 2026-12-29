// Shared presentation primitives: status badge, empty state and list row. Rendering only; the
// state they show is decided by the caller (and by the daemon).
import type { ReactNode } from 'react';

export type BadgeTone = 'ok' | 'warn' | 'danger' | 'info' | 'muted' | 'neutral';

// Fixed colours per tone, always with a text label so colour is never the only signal.
export function StatusBadge({ tone = 'neutral', children, title }: { tone?: BadgeTone; children: ReactNode; title?: string }) {
  return <span className={`status-badge${tone === 'neutral' ? '' : ` ${tone}`}`} title={title}>{children}</span>;
}

/**
 * What a place says when it holds nothing. `fill` stands in the middle of a screen or pane that is
 * empty as a whole, `block` heads a list on a page, `inline` is one quiet line in a menu or section.
 * Say which it is: nothing yet, nothing matches, or not available here. A read that failed is
 * never this: that is LoadError (Skeleton.tsx).
 */
export function EmptyState({ title, reason, action, icon, size = 'block' }: { title: ReactNode; reason?: ReactNode; action?: ReactNode; icon?: ReactNode; size?: 'fill' | 'block' | 'inline' }) {
  if (size === 'inline') return <p className="empty-state" data-size="inline">{title}{reason ? <> {reason}</> : null}{action ? <> {action}</> : null}</p>;
  return (
    <div className="empty-state" data-size={size} role="status">
      {icon ? <div className="state-icon" aria-hidden="true">{icon}</div> : null}
      <p className="empty-title">{title}</p>
      {reason ? <p className="empty-desc">{reason}</p> : null}
      {action ? <div className="state-actions">{action}</div> : null}
    </div>
  );
}

export function ListRow({ title, meta, lead, trail, quiet, onClick, selected }: {
  title: ReactNode; meta?: ReactNode; lead?: ReactNode; trail?: ReactNode; quiet?: boolean; onClick?: () => void; selected?: boolean;
}) {
  const body = (
    <>
      {lead}
      <span className="grow"><span className="title">{title}</span>{meta ? <span className="meta">{meta}</span> : null}</span>
    </>
  );
  return (
    <div className={`list-row${quiet ? ' row-quiet-actions' : ''}`} aria-current={selected ? 'true' : undefined}>
      {onClick ? <button type="button" className="list-row-main" onClick={onClick}>{body}</button> : body}
      {trail}
    </div>
  );
}
