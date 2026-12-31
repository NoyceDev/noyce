// Spending limits for every chat: warn, or stop, when a chat's estimated cost passes an amount.
// Shown in Insights next to cost and limits. Stored as the desktop's guardrail rules.
import { type FormEvent, useCallback, useEffect, useRef, useState } from 'react';
import { Icon } from '../../ui/Icon';
import type { DesktopApi } from '../../data/source';
import { useKept } from '../../data/kept';
import { type Rule, STOP_ID, WARN_ID, parseAmount, ruleText, spendingErrors } from './spending';
import { useTransientNotice } from '../../ui/live';
import { Toast } from '../../ui/Toast';

/** The amount of one rule as it stands in its field. */
const amountOf = (rules: Rule[] | null, id: string) => String(rules?.find((rule) => rule.id === id)?.max_spend_usd || '');

export function SpendingRules({ api }: { api: DesktopApi }) {
  const [rules, setRules] = useKept<Rule[] | null>(api, 'spending rules', null);
  const [loadError, setLoadError] = useState('');
  const [warn, setWarn] = useState(() => amountOf(rules, WARN_ID));
  const [stop, setStop] = useState(() => amountOf(rules, STOP_ID));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;

  // What is being typed is never replaced by an answer that was still on its way.
  const typed = useRef(false);
  const load = useCallback(() => {
    setLoadError('');
    api.get<Rule[]>('rules').then((items) => {
      setRules(items);
      if (typed.current) return;
      setWarn(amountOf(items, WARN_ID));
      setStop(amountOf(items, STOP_ID));
    }).catch((e: Error) => setLoadError(e.message || 'the desktop did not answer'));
  }, [api, setRules]);
  useEffect(load, [load]);

  const errors = spendingErrors(warn, stop);
  const invalid = Boolean(errors.warn || errors.stop);
  const others = (rules ?? []).filter((rule) => rule.id !== WARN_ID && rule.id !== STOP_ID);

  const save = (event: FormEvent) => {
    event.preventDefault();
    if (invalid || busy) return;
    setBusy(true);
    setProblem(''); say('');
    const write = (id: string, amount: number | null, action: string) => amount === null
      ? api.del(`rules/${id}`)
      : api.post('rules', { id, project_id: null, agent: null, max_spend_usd: amount, max_turns: null, action });
    Promise.all([write(WARN_ID, parseAmount(warn), 'Warn'), write(STOP_ID, parseAmount(stop), 'HardStop')])
      .then(() => { typed.current = false; say('Saved.'); load(); })
      .catch((e: Error) => setProblem(`Could not save: ${e.message || 'the desktop did not answer'}. Check that Noyce is running, then try again.`))
      .finally(() => setBusy(false));
  };

  return (
    <section className="spend-limits" aria-labelledby="spend-title" onInput={() => { typed.current = true; }}>
      <h2 id="spend-title">Spending limits</h2>
      <p className="faint small">For every chat, using the estimated cost shown in Insights. Leave a box empty to turn that limit off.</p>
      {loadError ? (
        <div role="alert" className="auto-load-error">
          <p>Could not load your spending limits: {loadError}. Check that Noyce is running, then retry.</p>
          <button type="button" className="btn outline sm" onClick={load}>Retry</button>
        </div>
      ) : (
        <form className="spend-form" onSubmit={save} noValidate>
          <label className="auto-field">
            <span>Warn me when a chat costs more than</span>
            <span className="money-input">$<input inputMode="decimal" aria-label="Warning amount in dollars" aria-invalid={Boolean(errors.warn)} aria-describedby={errors.warn ? 'spend-warn-error' : undefined} placeholder="10" value={warn} disabled={rules === null} onChange={(e) => { setWarn(e.target.value); setProblem(''); say(''); }} /></span>
            {errors.warn && <span id="spend-warn-error" className="auto-field-error">{errors.warn}</span>}
          </label>
          <label className="auto-field">
            <span>Stop a chat when it costs more than</span>
            <span className="money-input">$<input inputMode="decimal" aria-label="Stop amount in dollars" aria-invalid={Boolean(errors.stop)} aria-describedby={errors.stop ? 'spend-stop-error' : undefined} placeholder="25" value={stop} disabled={rules === null} onChange={(e) => { setStop(e.target.value); setProblem(''); say(''); }} /></span>
            {errors.stop && <span id="spend-stop-error" className="auto-field-error">{errors.stop}</span>}
          </label>
          <ul className="spend-explain faint small">
            <li>A chat&apos;s cost adds up all its sessions, including earlier ones after you switch model or agent.</li>
            <li>Warn: you get one notification and an item in Activity. The chat keeps going.</li>
            <li>Stop: Noyce ends the agent&apos;s turn, as the Stop button does, and keeps ending new turns until you choose Resume in the chat or raise the limit.</li>
            <li>Works for Claude Code, Codex, Antigravity and OpenCode chats that run in Noyce. Costs are estimates from each agent&apos;s token use and current prices. Chats Noyce is not running, such as ones started in a terminal or IDE, are reported but cannot be stopped. Custom terminal agents report no usage, so these limits cannot apply to them.</li>
          </ul>
          <div className="auto-form-footer">
            {problem && <span role="alert" className="auto-field-error">{problem}</span>}
            <Toast of={toast} />
            <button type="submit" className="btn primary" disabled={busy || invalid || rules === null}>{busy ? 'Saving...' : 'Save limits'}</button>
          </div>
        </form>
      )}
      {others.length > 0 && (
        <div className="spend-others">
          <h3>Other limits</h3>
          {others.map((rule) => (
            <div key={rule.id} className="spend-other">
              <span className="grow">{ruleText(rule)}</span>
              <button type="button" className="icon-btn danger" aria-label={`Remove limit: ${ruleText(rule)}`} title="Remove" disabled={busy} onClick={() => { setBusy(true); api.del(`rules/${encodeURIComponent(rule.id)}`).then(load).catch((e: Error) => setProblem(`Could not remove it: ${e.message || 'the desktop did not answer'}.`)).finally(() => setBusy(false)); }}><Icon name="trash" size={15} /></button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
