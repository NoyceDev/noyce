import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Agent, HandoffPrepare, HandoffSummaryMode, Source, SwitchResult } from '../data/source';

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

type Step = 'choose' | 'generating' | 'preview';

export function HandoffSummaryDialog({
  source,
  chatId,
  targetAgent,
  targetAgentName,
  targetModel,
  prep,
  onCancel,
  onSwitched,
}: HandoffDialogProps) {
  const initialStep: Step =
    prep.mode === 'ask'
      ? 'choose'
      : prep.mode === 'ai' && prep.ai_available
        ? 'generating'
        : 'preview';

  const initialNotice =
    prep.mode === 'ai' && !prep.ai_available && prep.ai_unavailable_reason
      ? `${prep.ai_unavailable_reason} Using Noyce summary instead.`
      : '';

  const [step, setStep] = useState<Step>(initialStep);
  const [remember, setRemember] = useState(false);
  const [summary, setSummary] = useState(prep.noyce_summary);
  const [notice, setNotice] = useState(initialNotice);
  const [error, setError] = useState('');
  const [switching, setSwitching] = useState(false);
  const [canRetry, setCanRetry] = useState(false);
  const cancelledRef = useRef(false);
  const requestRef = useRef(0);
  const generatingRef = useRef(false);
  const cancelBtnRef = useRef<HTMLButtonElement>(null);

  // A ref, so a new onCancel from the parent does not move focus back to Cancel.
  const cancelFn = useRef(onCancel);
  cancelFn.current = onCancel;
  useEffect(() => {
    cancelledRef.current = false;
    cancelBtnRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        cancelledRef.current = true;
        cancelFn.current();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      cancelledRef.current = true;
      requestRef.current++;
      window.removeEventListener('keydown', onKey, true);
    };
  }, []);

  const persistChoice = async (mode: HandoffSummaryMode) => {
    if (!remember || !source.desktop) return;
    try {
      const current = await source.desktop.get<{ policy?: string }>('routing/policy');
      await source.desktop.post('routing/policy', {
        policy: current.policy || 'ask_first',
        handoff_summary: mode,
      });
    } catch {
      // Saving preference is best-effort and must not block the switch.
    }
  };

  const startAiSummary = async () => {
    if (generatingRef.current) return;
    generatingRef.current = true;
    cancelledRef.current = false;
    const request = ++requestRef.current;
    setError('');
    setNotice('');
    setCanRetry(false);
    setStep('generating');
    try {
      if (!source.generateAiHandoffSummary) {
        setSummary(prep.noyce_summary);
        setNotice('AI summary is not available here. Using Noyce summary instead.');
        setStep('preview');
        return;
      }
      const result = await source.generateAiHandoffSummary(chatId);
      if (cancelledRef.current || request !== requestRef.current) return;
      if (!result.fallback) setSummary(result.summary || prep.noyce_summary);
      setNotice(
        result.note ||
          (result.fallback
            ? 'Using Noyce summary instead.'
            : `Written by ${result.agent_name || prep.outgoing_agent_name}.`),
      );
      setCanRetry(result.fallback);
      setStep('preview');
    } catch {
      if (cancelledRef.current || request !== requestRef.current) return;
      setNotice('Could not get an AI summary. Using Noyce summary instead.');
      setCanRetry(true);
      setStep('preview');
    } finally {
      if (request === requestRef.current) generatingRef.current = false;
    }
  };

  useEffect(() => {
    // Defer until after mount so StrictMode's effect replay cannot start two paid calls.
    const timer = initialStep === 'generating' ? window.setTimeout(() => void startAiSummary(), 0) : undefined;
    return () => window.clearTimeout(timer);
    // Run once on mount when mode === 'ai' and ai_available is true.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const chooseNoyce = () => {
    void persistChoice('noyce');
    setSummary(prep.noyce_summary);
    setNotice('');
    setStep('preview');
  };

  const chooseAi = () => {
    void persistChoice('ai');
    void startAiSummary();
  };

  const editHandoff = (draft: string) => {
    requestRef.current++;
    generatingRef.current = false;
    setSummary(draft);
    setNotice('');
    setCanRetry(false);
    setStep('preview');
  };

  const confirmSwitch = async () => {
    if (switching) return;
    setSwitching(true);
    setError('');
    try {
      const result = await source.switchModel(chatId, targetAgent, targetModel, summary);
      onSwitched(result);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not switch agents.');
      setSwitching(false);
    }
  };

  const outgoingLabel = prep.outgoing_agent_name || 'the outgoing agent';

  return createPortal(
    <div
      className="modal-backdrop"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) {
          cancelledRef.current = true;
          onCancel();
        }
      }}
    >
      <div
        className="modal confirm handoff-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="handoff-dialog-title"
      >
        <h2 id="handoff-dialog-title">Carry over long chat</h2>

        {step === 'choose' && (
          <>
            <p className="set-desc">
              This chat is longer than the handoff window, so the middle would be trimmed. Choose how to summarize earlier turns for {targetAgentName}.
            </p>
            <div className="handoff-choices">
              <button
                type="button"
                className="btn outline lg handoff-choice"
                onClick={chooseNoyce}
              >
                <span className="handoff-choice-title">Noyce summary (no tokens)</span>
                <span className="handoff-choice-desc">
                  Keeps your original goal, key decisions, latest plan, and recent turns.
                </span>
              </button>
              <button
                type="button"
                className="btn outline lg handoff-choice"
                disabled={!prep.ai_available}
                onClick={chooseAi}
              >
                <span className="handoff-choice-title">AI summary</span>
                <span className="handoff-choice-desc">
                  {prep.ai_available
                    ? `Uses tokens on ${outgoingLabel}'s plan to summarize the dropped middle.`
                    : prep.ai_unavailable_reason || `${outgoingLabel} cannot write a summary right now.`}
                </span>
              </button>
            </div>
            <label className="handoff-remember">
              <input
                type="checkbox"
                className="control-check"
                checked={remember}
                onChange={(e) => setRemember(e.target.checked)}
              />
              <span>Remember my choice</span>
            </label>
            <div className="confirm-actions">
              <button type="button" className="btn outline lg" onClick={() => editHandoff('')}>Paste my own handoff</button>
              <button type="button" ref={cancelBtnRef} className="btn outline lg" onClick={onCancel}>
                Cancel
              </button>
            </div>
          </>
        )}

        {step === 'generating' && (
          <>
            <progress className="handoff-progress" aria-label="Generating summary" />
            <p className="set-desc" role="status">
              Generating summary with {outgoingLabel}. This uses tokens on {outgoingLabel}&apos;s plan. You can use the Noyce summary while you wait.
            </p>
            <div className="confirm-actions">
              <button
                type="button"
                ref={cancelBtnRef}
                className="btn outline lg"
                onClick={() => {
                  cancelledRef.current = true;
                  onCancel();
                }}
              >
                Cancel
              </button>
              <button type="button" className="btn primary lg" onClick={() => editHandoff(prep.noyce_summary)}>
                Use Noyce summary
              </button>
            </div>
          </>
        )}

        {step === 'preview' && (
          <>
            {notice && (
              <p className="set-desc" role="status">
                {notice}
              </p>
            )}
            <label className="handoff-preview-label" htmlFor="handoff-summary-editor">
              Summary for {targetAgentName}
            </label>
            <textarea
              id="handoff-summary-editor"
              className="input handoff-summary-editor"
              rows={7}
              value={summary}
              placeholder="Optional summary of earlier turns. Noyce will also carry over your original goal and recent turns."
              onChange={(e) => setSummary(e.target.value)}
            />
            <p className="set-desc small">
              Edit this summary or replace it with your own handoff. Secrets are redacted automatically.
            </p>
            {!!prep.recent_messages?.length && (
              <details className="handoff-recent">
                <summary>Recent messages carried over ({prep.recent_messages.length})</summary>
                <p className="set-desc small">These travel with your summary in conversation order. Long messages show where they were clipped.</p>
                <div className="handoff-recent-messages" role="region" aria-label="Recent messages carried over" tabIndex={0}>
                  {prep.recent_messages.map((message, index) => (
                    <div className="handoff-recent-message" key={index}>
                      <b>{message.role === 'user' ? 'You' : 'Assistant'}</b>
                      <p>{message.content}</p>
                    </div>
                  ))}
                </div>
              </details>
            )}
            {error && (
              <p className="error small" role="alert">
                {error}
              </p>
            )}
            <div className="confirm-actions">
              {canRetry && prep.ai_available && (
                <button type="button" className="btn outline lg" disabled={switching} onClick={() => void startAiSummary()}>
                  Retry AI summary
                </button>
              )}
              <button
                type="button"
                ref={cancelBtnRef}
                className="btn outline lg"
                disabled={switching}
                onClick={onCancel}
              >
                Cancel
              </button>
              <button
                type="button"
                className="btn primary lg"
                disabled={switching}
                onClick={() => void confirmSwitch()}
              >
                {switching ? 'Switching...' : `Switch to ${targetAgentName}`}
              </button>
            </div>
          </>
        )}
      </div>
    </div>,
    document.body,
  );
}
