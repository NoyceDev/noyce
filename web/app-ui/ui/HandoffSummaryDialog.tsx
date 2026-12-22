import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Agent, HandoffPrepare, Source, SwitchResult } from '../data/source';

export type HandoffDialogProps = {
  source: Source;
  chatId: string;
  targetAgent: Agent;
  targetAgentName: string;
  targetModel: string;
  prep: HandoffPrepare;
  onCancel: () => void;
  onSwitched: (result: SwitchResult) => void;
};

/** How long the daemon waits for a summary: written from the brief, or in a copy of the chat. */
const WAIT = { fresh: 45, chat: 90 } as const;
type Way = keyof typeof WAIT;
/** Sent for a brief the person emptied: an empty one would mean "not edited". */
const EMPTIED = 'The person chose to send no brief of the chat so far.';

/**
 * Asked when a chat is too long to carry over whole: shows the brief the next agent gets, and
 * takes a next step, an edit of the brief, or a summary written by the agent that is leaving.
 */
export function HandoffSummaryDialog({ source, chatId, targetAgent, targetAgentName, targetModel, prep, onCancel, onSwitched }: HandoffDialogProps) {
  const [goal, setGoal] = useState('');
  const [brief, setBrief] = useState(prep.brief ?? '');
  const [summary, setSummary] = useState('');
  const [writing, setWriting] = useState<Way | null>(null);
  const [left, setLeft] = useState(0);
  const [notice, setNotice] = useState(prep.mode === 'ai' && !prep.ai_available ? prep.ai_unavailable_reason ?? '' : '');
  const [skip, setSkip] = useState(false);
  const [error, setError] = useState('');
  const [switching, setSwitching] = useState(false);
  // The summary request whose answer still counts; a stopped or replaced one is ignored.
  const asked = useRef(0);
  const goalInput = useRef<HTMLInputElement>(null);
  const cancel = useRef(onCancel);
  cancel.current = onCancel;
  const outgoing = prep.outgoing_agent_name || 'the outgoing agent';

  useEffect(() => {
    goalInput.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      cancel.current();
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      asked.current++;
      window.removeEventListener('keydown', onKey, true);
    };
  }, []);

  useEffect(() => {
    if (!writing) return;
    setLeft(WAIT[writing]);
    const timer = window.setInterval(() => setLeft((seconds) => Math.max(0, seconds - 1)), 1000);
    return () => window.clearInterval(timer);
  }, [writing]);

  const write = async (way: Way) => {
    if (!source.generateAiHandoffSummary) return;
    const request = ++asked.current;
    setNotice('');
    setWriting(way);
    try {
      const result = await source.generateAiHandoffSummary(chatId, way === 'chat');
      if (request !== asked.current) return;
      if (!result.fallback) setSummary(result.summary);
      setNotice(result.note || (result.fallback ? `No summary from ${outgoing}. The brief goes without one.` : ''));
    } catch {
      if (request === asked.current) setNotice(`No summary from ${outgoing}. The brief goes without one.`);
    }
    if (request === asked.current) setWriting(null);
  };
  const stop = () => { asked.current++; setWriting(null); };

  useEffect(() => {
    // After mount, so StrictMode's effect replay cannot start two paid runs.
    const timer = prep.mode === 'ai' && prep.ai_available ? window.setTimeout(() => void write('fresh'), 0) : undefined;
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const confirm = async () => {
    if (switching) return;
    stop();
    setSwitching(true);
    setError('');
    try {
      if (skip && source.desktop) {
        // A preference: failing to save it must not block the switch.
        await source.desktop.get<{ policy?: string }>('routing/policy')
          .then((now) => source.desktop?.post('routing/policy', { policy: now.policy || 'ask_first', handoff_summary: 'noyce' }))
          .catch(() => undefined);
      }
      // Desktops before 2.5 take a summary only, so the next step goes in it.
      onSwitched(await source.switchModel(chatId, targetAgent, targetModel, prep.brief ? {
        handoff_goal: goal.trim(),
        handoff_summary: summary.trim(),
        // Only an edit replaces the brief Noyce writes when the next message goes out.
        ...(brief !== prep.brief ? { handoff_brief: brief.trim() || EMPTIED } : {}),
      } : { handoff_summary: [summary.trim(), goal.trim() && `Next: ${goal.trim()}`].filter(Boolean).join('\n\n') }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not switch agents.');
      setSwitching(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onPointerDown={(event) => { if (event.target === event.currentTarget) onCancel(); }}>
      <form className="modal confirm handoff-modal" role="dialog" aria-modal="true" aria-labelledby="handoff-dialog-title"
        onSubmit={(event) => { event.preventDefault(); void confirm(); }}>
        <h2 id="handoff-dialog-title">Hand this chat to {targetAgentName}</h2>
        <p className="set-desc">
          This chat is too long to carry over whole. With your next message, {targetAgentName} gets a brief: what is still open, what changed, what failed, and the latest conversation.
          {prep.shortened_messages ? ` ${prep.shortened_messages} older ${prep.shortened_messages === 1 ? 'message is' : 'messages are'} shortened or left out.` : ''}
        </p>
        <label className="ov-field">
          <span className="ov-field-label">What should {targetAgentName} do next? <span className="faint">Optional</span></span>
          <input ref={goalInput} className="input" type="text" maxLength={500} value={goal} onChange={(event) => setGoal(event.target.value)} />
        </label>
        {prep.brief && (
          <details className="handoff-brief">
            <summary>{brief === prep.brief ? `Read or edit the brief, about ${(prep.approx_tokens ?? 0).toLocaleString()} tokens` : 'Your edited brief'}</summary>
            <textarea className="input handoff-summary-editor" aria-label={`Brief for ${targetAgentName}`} rows={12} value={brief} onChange={(event) => setBrief(event.target.value)} />
            {brief !== prep.brief && <button type="button" className="btn sm" onClick={() => setBrief(prep.brief ?? '')}>Undo my edits</button>}
          </details>
        )}
        {summary ? (
          <label className="ov-field">
            <span className="ov-field-label">Summary by {outgoing}, sent with the brief</span>
            <textarea className="input handoff-summary-editor" rows={7} value={summary} onChange={(event) => setSummary(event.target.value)} />
          </label>
        ) : writing ? (
          <div className="handoff-writing">
            <progress className="handoff-progress" aria-label={`${outgoing} is writing a summary`} />
            <span className="grow" role="status">{outgoing} is writing a summary.</span>
            <span className="faint" aria-hidden="true">{left > 0 ? `up to ${left} s` : 'finishing'}</span>
            <button type="button" className="btn sm" onClick={stop}>Stop</button>
          </div>
        ) : prep.ai_available ? (
          <div className="handoff-ask">
            <p className="set-desc small">{outgoing} can add why things were decided and what was tried. This uses {outgoing} tokens.</p>
            <div className="ov-actions">
              <button type="button" className="btn sm" onClick={() => void write('fresh')}>Add a summary</button>
              {prep.ai_in_chat && <button type="button" className="btn sm" title="It rereads the whole chat first, in a copy that is thrown away" onClick={() => void write('chat')}>Ask in this chat (more tokens)</button>}
            </div>
          </div>
        ) : null}
        {notice && <p className="set-desc small" role="status">{notice}</p>}
        {source.desktop && (
          <label className="handoff-remember">
            <input type="checkbox" className="control-check" checked={skip} onChange={(event) => setSkip(event.target.checked)} />
            <span>Switch right away next time</span>
          </label>
        )}
        {error && <p className="error small" role="alert">{error}</p>}
        <div className="confirm-actions">
          <button type="button" className="btn outline lg" disabled={switching} onClick={onCancel}>Cancel</button>
          <button type="submit" className="btn primary lg" disabled={switching}>{switching ? 'Switching...' : `Switch to ${targetAgentName}`}</button>
        </div>
      </form>
    </div>,
    document.body,
  );
}
