// Loading placeholders shaped like what they stand in for, so content settles into place
// instead of a line of "Loading..." text. All shimmer together and stop for reduced motion.
// Also provides the shared slow-loading notice (after ~12s) and failure+Retry state.
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react';
import { Icon } from './Icon';
import { SLOW_LOADING_MS, loadErrorMessage, slowLoadingMessage } from './loading';

const Bar = ({ w = '100%', h = 12, style }: { w?: string | number; h?: number; style?: CSSProperties }) => (
  <span className="sk" style={{ width: w, height: h, ...style }} />
);

/** Becomes true after `delayMs` (default 12s) while `active` stays true; resets as soon as loading ends. */
export function useSlowLoading(active: boolean, delayMs = SLOW_LOADING_MS): boolean {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!active) { setSlow(false); return; }
    setSlow(false);
    const timer = window.setTimeout(() => setSlow(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [active, delayMs]);
  return active && slow;
}

/** Calm notice shown beneath a skeleton once loading has taken longer than usual. */
export function SlowNotice({ what, hint, compact = false }: { what?: string; hint?: string; compact?: boolean }) {
  return (
    <p className={compact ? 'sk-slow compact' : 'sk-slow'} role="status">
      {slowLoadingMessage(what, hint)}
    </p>
  );
}

/** Shared failure state: calm centered layout with icon, clear heading, plain-English recovery, and actions. */
export function LoadError({ what, title, reason, recovery, onRetry, retryLabel = 'Retry', action, icon, tone = 'danger', compact = false }: {
  what: string;
  title?: ReactNode;
  reason?: string;
  recovery?: string;
  onRetry?: () => void;
  retryLabel?: string;
  action?: ReactNode;
  icon?: ReactNode;
  tone?: 'danger' | 'neutral';
  compact?: boolean;
}) {
  const target = what.trim() || 'this view';
  const heading = title ?? `Could not load ${target}`;
  const full = loadErrorMessage(what, reason, recovery);
  const prefix = `Could not load ${target}: `;
  const detail = title && reason
    ? `${reason.trim().replace(/[.!?]+$/, '')}.${recovery ? ` ${recovery.trim().replace(/[.!?]+$/, '')}.` : ''}`
    : full.startsWith(prefix) ? full.slice(prefix.length) : full;
  return (
    <div className={compact ? 'load-error compact' : 'load-error'} data-tone={tone} role="alert">
      {!compact && (
        <div className={`state-icon${tone === 'danger' ? ' danger' : ''}`} aria-hidden="true">
          {icon ?? <Icon name="alert-triangle" size={20} />}
        </div>
      )}
      <p className="state-title">{heading}</p>
      <p className={compact ? 'state-desc small' : 'state-desc'}>{detail}</p>
      {(onRetry || action) && (
        <div className="state-actions">
          {action}
          {onRetry && (
            <button type="button" className={compact ? 'btn outline sm' : 'btn outline'} onClick={onRetry} aria-label={retryLabel === 'Retry' ? `Retry loading ${what}` : undefined}>
              {retryLabel}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Composes skeleton + 12s slow-loading notice + failure/Retry into one consistent pattern. */
export function LoadingState({ loading, error, what, slowHint, recovery, onRetry, retryLabel, skeleton, compact = false, delayMs = SLOW_LOADING_MS }: {
  loading: boolean;
  error?: string;
  what: string;
  slowHint?: string;
  recovery?: string;
  onRetry?: () => void;
  retryLabel?: string;
  skeleton: ReactNode;
  compact?: boolean;
  delayMs?: number;
}) {
  const slow = useSlowLoading(loading && !error, delayMs);
  if (error) {
    return <LoadError what={what} reason={error} recovery={recovery} onRetry={onRetry} retryLabel={retryLabel} compact={compact} />;
  }
  if (!loading) return null;
  return (
    <div className="sk-wrap">
      {skeleton}
      {slow && <SlowNotice what={what} hint={slowHint} compact={compact} />}
    </div>
  );
}

/** Rows with an icon and a label of varying length: lists, file trees, menus. */
export function SkRows({ n = 5, icon = true }: { n?: number; icon?: boolean }) {
  return (
    <div className="sk-rows" role="status" aria-label="Loading">
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="sk-row">
          {icon && <Bar w={16} h={16} style={{ borderRadius: 4 }} />}
          <Bar w={`${[72, 54, 66, 40, 60, 48][i % 6]}%`} />
        </div>
      ))}
    </div>
  );
}

/** A conversation: a request on the right, a reply of a few lines on the left. */
export function SkChat() {
  return (
    <div className="sk-chat" role="status" aria-label="Loading the conversation">
      <Bar w="42%" h={40} style={{ alignSelf: 'flex-end', borderRadius: 14 }} />
      <div className="sk-lines"><Bar w="92%" /><Bar w="86%" /><Bar w="64%" /></div>
      <Bar w="30%" h={14} />
      <Bar w="36%" h={40} style={{ alignSelf: 'flex-end', borderRadius: 14 }} />
      <div className="sk-lines"><Bar w="88%" /><Bar w="72%" /></div>
    </div>
  );
}

/** A settings card: title and description on the left, a control on the right. */
export function SkSettings({ rows = 3 }: { rows?: number }) {
  return (
    <div className="set-card sk-card" role="status" aria-label="Loading settings">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="set-row">
          <div className="grow sk-lines"><Bar w={`${[38, 46, 30][i % 3]}%`} h={14} /><Bar w={`${[62, 70, 54][i % 3]}%`} h={11} /></div>
          <Bar w={44} h={24} style={{ borderRadius: 12 }} />
        </div>
      ))}
    </div>
  );
}

/** Insights: the summary sentence, the activity grid and a table. */
export function SkInsights() {
  return (
    <div className="sk-insights" role="status" aria-label="Adding up your usage">
      <div className="sk-lines"><Bar w="88%" h={18} /><Bar w="52%" h={18} /></div>
      <div className="sk-heat">{Array.from({ length: 7 * 26 }, (_, i) => <span key={i} className="sk" />)}</div>
      <div className="sk-lines" style={{ gap: 'var(--s4)' }}>{Array.from({ length: 4 }, (_, i) => <Bar key={i} w="100%" h={16} />)}</div>
    </div>
  );
}

/** Limit cards: a name, a bar and a reset line each. */
export function SkLimits({ n = 3 }: { n?: number }) {
  return (
    <>
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="limit-card" role="status" aria-label="Loading limits">
          <Bar w="40%" h={14} />
          <div className="sk-lines"><Bar w="100%" h={4} /><Bar w="45%" h={11} /></div>
        </div>
      ))}
    </>
  );
}

/** An image frame placeholder that matches the viewer's resting dimensions. */
export function SkImage({ w = 160, h = 120, label = 'Loading image' }: { w?: number | string; h?: number; label?: string }) {
  return <span className="sk sk-image" role="status" aria-label={label} style={{ width: w, height: h }} />;
}

/** A short inline placeholder for a value that is still arriving, such as a count. */
export const SkInline = ({ w = 28 }: { w?: number }) => <Bar w={w} h={10} style={{ display: 'inline-block', verticalAlign: 'middle' }} />;
