// A question an agent asks, answered on a card instead of in its terminal. The card does not
// know which agent asks: it offers exactly what the request declares (options, several at
// once, own words) and nothing else.
import { useId, useState } from 'react';
import type { Approval, Question, QuestionAnswer } from '../data/source';

type Pick = { chosen: string[]; other: string; useOther: boolean };

/** The answers the picks make, or null while a question is still unanswered. */
export function answersFrom(questions: Question[], picks: Record<string, Pick>): QuestionAnswer[] | null {
  const out: QuestionAnswer[] = [];
  for (const q of questions) {
    const p = picks[q.id] ?? { chosen: [], other: '', useOther: false };
    const own = p.other.trim();
    const values = (q.options.length === 0 || p.useOther) ? (own && q.free_text ? [own] : []) : p.chosen;
    if (!values.length) return null;
    out.push({ question_id: q.id, values });
  }
  return out;
}

export function QuestionCard({ approval, busy, onAnswer, onSkip }: {
  approval: Approval;
  busy: boolean;
  onAnswer: (answers: QuestionAnswer[]) => void;
  onSkip: () => void;
}) {
  const base = useId();
  const questions = approval.questions ?? [];
  const [picks, setPicks] = useState<Record<string, Pick>>({});
  const pick = (id: string) => picks[id] ?? { chosen: [], other: '', useOther: false };
  const update = (id: string, next: Partial<Pick>) => setPicks((all) => ({ ...all, [id]: { ...pick(id), ...next } }));
  const answers = answersFrom(questions, picks);
  return (
    <form className="inline-ask question-card" role="group" aria-label="The agent is asking"
      onSubmit={(e) => { e.preventDefault(); if (answers && !busy) onAnswer(answers); }}>
      {questions.map((q, qi) => {
        const p = pick(q.id);
        const name = `${base}-q${qi}`;
        const choose = (label: string, on: boolean) => update(q.id, q.multi
          ? { chosen: on ? [...p.chosen, label] : p.chosen.filter((l) => l !== label), useOther: false }
          : { chosen: [label], useOther: false });
        return (
          <fieldset key={q.id} className="question">
            <legend>{q.header && <b>{q.header}. </b>}{q.text}</legend>
            {q.multi && <span className="set-desc">Choose any that apply.</span>}
            {q.options.map((o) => (
              <label key={o.label} className="question-option">
                <input type={q.multi ? 'checkbox' : 'radio'} name={name} value={o.label}
                  checked={!p.useOther && p.chosen.includes(o.label)} onChange={(e) => choose(o.label, e.target.checked)} />
                <span><span className="question-label">{o.label}</span>{o.description && <span className="set-desc">{o.description}</span>}</span>
              </label>
            ))}
            {q.free_text && q.options.length > 0 && (
              <label className="question-option">
                <input type={q.multi ? 'checkbox' : 'radio'} name={name} checked={p.useOther}
                  onChange={(e) => update(q.id, { useOther: e.target.checked, chosen: [] })} />
                <span className="question-label">Something else</span>
              </label>
            )}
            {q.free_text && (q.options.length === 0 || p.useOther) && (
              <input type="text" className="question-other" aria-label={q.options.length ? `Your answer to: ${q.text}` : q.text}
                value={p.other} maxLength={2000} placeholder="Type your answer"
                onChange={(e) => update(q.id, { other: e.target.value, useOther: q.options.length > 0 })} />
            )}
          </fieldset>
        );
      })}
      <div className="question-actions">
        <button type="submit" className="btn primary" disabled={!answers || busy}>{busy ? 'Sending...' : approval.desktop ? 'Confirm' : 'Send answer'}</button>
        <button type="button" className="btn" disabled={busy} onClick={onSkip}>{approval.desktop ? "Don't allow" : 'Skip'}</button>
      </div>
    </form>
  );
}
