// The one template every integration settings page uses: a status line, then stacked fields,
// then one action row with a single primary, secondaries and a quiet destructive action last.
import type { ReactNode } from 'react';
import { StatusBadge } from './Primitives';

/** One sentence about where a secret lives, so every page says it the same way. */
export const TOKEN_STORAGE = 'Saved on this computer, never in logs. Only whether it is set is shown here.';

export function IntegrationStatus({ connected, detail }: { connected: boolean | null; detail?: ReactNode }) {
  if (connected === null) return null;
  return (
    <div className="int-status">
      <StatusBadge tone={connected ? 'ok' : 'muted'}>{connected ? 'Connected' : 'Not connected'}</StatusBadge>
      {detail ? <span className="set-desc">{detail}</span> : null}
    </div>
  );
}

/** A labelled field with its hint underneath, always stacked and the same width. */
export function Field({ label, htmlFor, hint, children }: { label: string; htmlFor?: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="int-field">
      <label htmlFor={htmlFor}>{label}</label>
      {children}
      {hint ? <p className="set-desc">{hint}</p> : null}
    </div>
  );
}

export function IntegrationActions({ children }: { children: ReactNode }) {
  return <div className="int-actions">{children}</div>;
}

export function IntegrationCard({ title, intro, children }: { title?: string; intro?: ReactNode; children: ReactNode }) {
  return (
    <section className="set-group">
      {title ? <h2>{title}</h2> : null}
      <div className="set-card">
        <div className="int-body">
          {intro ? <p className="set-desc">{intro}</p> : null}
          {children}
        </div>
      </div>
    </section>
  );
}
