// The spending limit of a plan: what its workers used against it, and the box that changes it.
import { useId, useState } from 'react';
import { parseLimit, planNearLimit, planSpendText, type Plan } from './workers';

/** One amount in dollars; empty means no limit. */
export function LimitField({ value, onChange, disabled, autoFocus }: { value: string; onChange: (text: string) => void; disabled?: boolean; autoFocus?: boolean }) {
  const id = useId();
  const wrong = parseLimit(value) === undefined;
  return (
    <div className="ov-field">
      <label className="ov-field-label" htmlFor={id}>Spending limit in US dollars</label>
      <input id={id} type="text" inputMode="decimal" maxLength={12} placeholder="No limit" value={value} disabled={disabled} autoFocus={autoFocus}
        aria-invalid={wrong || undefined} aria-describedby={`${id}-hint`} onChange={(e) => onChange(e.target.value)} />
      <p className="wk-hint" id={`${id}-hint`}>{wrong
        ? 'Enter an amount above 0, or leave it empty for no limit.'
        : 'You are told at 80 percent. At the limit nothing new starts, and workers at work go on.'}</p>
    </div>
  );
}

/** What the plan used. `onChange` saves another limit and resolves to why it could not, or ''. */
export function PlanLimit({ plan, busy, onChange }: { plan: Plan; busy: boolean; onChange?: (usd: number | null) => Promise<string> }) {
  const [text, setText] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const spend = planSpendText(plan);
  const limit = text === null ? null : parseLimit(text);
  const close = () => { setText(null); setError(''); };
  const save = () => {
    if (!onChange || limit === undefined || saving) return;
    setSaving(true); setError('');
    void onChange(limit).then((why) => { setSaving(false); if (why) setError(why); else close(); });
  };
  if (text === null) {
    if (!spend && !onChange) return null;
    return (
      <div className="wk-spend">
        <p className="wk-hint" role={planNearLimit(plan) ? 'status' : undefined}>{spend || 'No spending limit'}</p>
        {onChange && <button type="button" className="btn sm ghost" aria-label={`${plan.budget_usd == null ? 'Set' : 'Change'} the spending limit of ${plan.title}`} disabled={busy}
          onClick={() => setText(plan.budget_usd == null ? '' : String(plan.budget_usd))}>{plan.budget_usd == null ? 'Set limit' : 'Change limit'}</button>}
      </div>
    );
  }
  return (
    <form className="wk-message" aria-label={`Spending limit of ${plan.title}`} onSubmit={(e) => { e.preventDefault(); save(); }}
      onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } }}>
      <LimitField value={text} onChange={setText} disabled={saving} autoFocus />
      {error && <p className="error" role="alert">{error}</p>}
      <div className="wk-actions">
        <button type="submit" className="btn sm primary" disabled={saving || limit === undefined}>{saving ? 'Saving...' : 'Save limit'}</button>
        <button type="button" className="btn sm ghost" disabled={saving} onClick={close}>Cancel</button>
      </div>
    </form>
  );
}
