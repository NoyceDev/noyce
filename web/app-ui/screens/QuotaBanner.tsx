import { useEffect, useState } from 'react';
import type { ProviderLimits } from '../data/source';
import { when } from '../ui/format';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';

type Preference = { dismissedBefore: boolean; mode: 'normal' | 'snoozed' | 'muted' };
const DEFAULT: Preference = { dismissedBefore: false, mode: 'normal' };

export function QuotaBanner({ preference, current, next, switching, onSwitch }: {
  preference: string;
  current: ProviderLimits;
  next?: ProviderLimits;
  switching: boolean;
  onSwitch: (provider: ProviderLimits['provider']) => void;
}) {
  const [saved, setSaved] = usePref(preference, DEFAULT);
  const [closed, setClosed] = useState(false);
  const reading = current.headline;
  const used = reading?.leftPct == null ? null : 100 - reading.leftPct;
  const snoozed = saved.mode === 'snoozed';
  const threshold = used != null && used >= 90 && !reading?.stale && reading?.basis !== 'unknown';
  const available = saved.mode !== 'muted' && (snoozed ? threshold : Boolean(next && reading?.runsOutAt));

  useEffect(() => {
    if (!available) setClosed(false);
  }, [available]);

  if (!available || closed) return null;
  const nextRemaining = next?.headline?.leftPct;
  const estimate = reading?.basis === 'estimated' ? 'about ' : '';
  const nextEstimate = next?.headline?.basis === 'estimated' ? 'about ' : '';

  return (
    <div className="notice quota-banner" role="group" aria-label="Usage warning">
      <div className="quota-banner-row">
        <p className="quota-banner-copy" role="status">
          <strong>{snoozed && used != null
            ? `${current.name} has used ${estimate}${Math.round(used)}% of its limit.`
            : `${current.name} may run out around ${when(reading?.runsOutAt ?? null)}.`}</strong>
          {next && nextRemaining != null && ` ${next.name} has ${nextEstimate}${Math.round(nextRemaining)}% left.`}
        </p>
        {next && <button type="button" className="btn primary quota-switch" disabled={switching} onClick={() => onSwitch(next.provider)}>
          {switching ? 'Switching...' : `Switch to ${next.name}`}
        </button>}
        <button type="button" className="icon-btn quota-close" aria-label="Dismiss usage warning" onClick={() => {
          setClosed(true);
          setSaved({ ...saved, dismissedBefore: true });
        }}><Icon name="close" size={16} /></button>
      </div>
      {saved.dismissedBefore && (
        <div className="quota-banner-actions">
          {!threshold && <button type="button" className="btn" onClick={() => setSaved({ ...saved, mode: 'snoozed' })}>
            <Icon name="clock" size={14} />Remind me at 90%
          </button>}
          <button type="button" className="btn" onClick={() => setSaved({ ...saved, mode: 'muted' })}>Don’t show again</button>
        </div>
      )}
    </div>
  );
}
