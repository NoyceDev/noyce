import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from '../ui/Icon';
import type { Source } from '../data/source';

export interface SetupStep {
  kind: string;
  label: string;
  status: 'pending' | 'running' | 'completed' | 'failed' | 'skipped';
  detail?: string;
}

export interface SetupFailure {
  what: string;
  why: string;
  recovery: string;
  needs_overwrite?: boolean;
}

export interface WorktreeSetupState {
  session_id: string;
  repo: string;
  worktree_path: string;
  recipe_hash: string;
  phase: 'idle' | 'awaiting_consent' | 'running' | 'completed' | 'failed' | 'skipped';
  copy: string[];
  setup: string[];
  tabs: string[];
  steps: SetupStep[];
  failure?: SetupFailure | null;
  updated_at: string;
}

const STEP_BADGE: Record<SetupStep['status'], string> = {
  pending: 'Waiting',
  running: 'Running',
  completed: 'Done',
  failed: 'Failed',
  skipped: 'Skipped',
};

export function WorktreeSetupPanel({
  source,
  sessionId,
  onApplyTabs,
  onToast,
}: {
  source: Source;
  sessionId: string;
  onApplyTabs?: (tabs: string[]) => void;
  onToast?: (message: string) => void;
}) {
  const [setup, setSetup] = useState<WorktreeSetupState | null>(null);
  const [busy, setBusy] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [actionError, setActionError] = useState('');
  const [deferred, setDeferred] = useState(false);
  const appliedTabsRef = useRef<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  const fetchStatus = useCallback(async () => {
    try {
      const res = await source.command(
        { type: 'worktree_setup_status', session_id: sessionId },
        'worktree_setup_status',
        10000,
      );
      const next = (res.setup as WorktreeSetupState | null | undefined) ?? null;
      setSetup(next);
    } catch {
      // Sessions without a worktree return NotFound; stay silent.
      setSetup(null);
    }
  }, [source, sessionId]);

  useEffect(() => {
    setSetup(null);
    setDismissed(false);
    setDeferred(false);
    setActionError('');
    appliedTabsRef.current = null;
    void fetchStatus();
  }, [sessionId, fetchStatus]);

  useEffect(() => {
    if (!setup || setup.phase !== 'running') return;
    const timer = window.setInterval(() => {
      void fetchStatus();
    }, 1200);
    return () => window.clearInterval(timer);
  }, [setup, fetchStatus]);

  useEffect(() => {
    if (!setup || !onApplyTabs || !setup.tabs.length) return;
    if (setup.phase !== 'completed' && setup.phase !== 'skipped') return;
    const key = `${sessionId}:${setup.recipe_hash}`;
    if (appliedTabsRef.current === key) return;
    appliedTabsRef.current = key;
    onApplyTabs(setup.tabs);
  }, [setup, sessionId, onApplyTabs]);

  const consentOpen = setup?.phase === 'awaiting_consent' && !deferred;
  useEffect(() => {
    if (!consentOpen) return;
    const opener = document.activeElement as HTMLElement | null;
    dialogRef.current?.querySelector<HTMLButtonElement>('button')?.focus();
    const onKey = (event: KeyboardEvent) => {
      const dialog = dialogRef.current;
      if (!dialog) return;
      if (event.key === 'Escape') {
        // Escape never decides for the user: it only hides the dialog until they choose to review.
        event.preventDefault();
        setDeferred(true);
        return;
      }
      if (event.key !== 'Tab') return;
      const items = Array.from(dialog.querySelectorAll<HTMLElement>('button:not([disabled])'));
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (!dialog.contains(active)) {
        event.preventDefault();
        first.focus();
      } else if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [consentOpen]);

  const sendConsent = async (decision: 'allow_once' | 'always' | 'skip') => {
    setBusy(true);
    setActionError('');
    try {
      const res = await source.command(
        { type: 'worktree_setup_consent', session_id: sessionId, decision },
        'worktree_setup_status',
        15000,
      );
      const next = (res.setup as WorktreeSetupState | null | undefined) ?? null;
      setSetup(next);
      if (decision === 'skip') {
        onToast?.('Worktree setup skipped.');
      } else if (next?.phase === 'completed') {
        onToast?.('Worktree setup finished.');
      }
    } catch (e) {
      // The choice may still have been applied; re-read so the UI shows the real state.
      void fetchStatus();
      setActionError(
        e instanceof Error
          ? `${e.message} Your choice may not have reached Noyce. Check the status below, then try again or skip setup.`
          : 'Could not send your setup choice. Check the status below, then try again or skip setup.',
      );
    } finally {
      setBusy(false);
    }
  };

  const sendRetry = async (overwrite: boolean) => {
    setBusy(true);
    setActionError('');
    try {
      const res = await source.command(
        { type: 'worktree_setup_retry', session_id: sessionId, overwrite },
        'worktree_setup_status',
        15000,
      );
      const next = (res.setup as WorktreeSetupState | null | undefined) ?? null;
      setSetup(next);
      if (next?.phase === 'completed') {
        onToast?.('Worktree setup finished.');
      }
    } catch (e) {
      setActionError(
        e instanceof Error
          ? `${e.message} Check the daemon connection and retry.`
          : 'Could not retry worktree setup. Check the daemon connection and retry.',
      );
    } finally {
      setBusy(false);
    }
  };

  if (!setup || dismissed) return null;

  const consentDialog =
    consentOpen
      ? createPortal(
          <div className="modal-backdrop" role="presentation" onPointerDown={(event) => { if (event.target === event.currentTarget && !busy) setDeferred(true); }}>
            <div
              ref={dialogRef}
              className="modal wt-setup-modal"
              role="dialog"
              aria-modal="true"
              aria-labelledby="wt-setup-consent-title"
              data-testid="worktree-consent-dialog"
            >
              <div className="wt-setup-head">
                <h2 id="wt-setup-consent-title">Run worktree setup recipe?</h2>
                {setup.recipe_hash && (
                  <span className="wt-setup-hash" title={`Recipe SHA-256: ${setup.recipe_hash}`}>
                    {setup.recipe_hash.slice(0, 12)}
                  </span>
                )}
              </div>
              <p className="wt-setup-desc">
                This repository defines a worktree recipe. Review every file and command below before running it. If the recipe changes later, Noyce will ask again.
              </p>

              {setup.copy.length > 0 && (
                <div className="wt-setup-section">
                  <div className="wt-setup-label">Copy from main checkout</div>
                  <ul className="wt-setup-list">
                    {setup.copy.map((item) => (
                      <li key={item}>
                        <code>{item}</code>
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {setup.setup.length > 0 && (
                <div className="wt-setup-section">
                  <div className="wt-setup-label">Commands to run in worktree</div>
                  <ul className="wt-setup-list">
                    {setup.setup.map((cmd) => (
                      <li key={cmd}>
                        <code>{cmd}</code>
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {setup.tabs.length > 0 && (
                <div className="wt-setup-section">
                  <div className="wt-setup-label">Default tabs to open</div>
                  <ul className="wt-setup-list">
                    {setup.tabs.map((tab) => (
                      <li key={tab}>
                        <code>{tab}</code>
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {actionError && (
                <p className="wt-setup-error" role="alert">
                  {actionError}
                </p>
              )}

              <div className="confirm-actions wt-setup-actions">
                <button
                  type="button"
                  className="btn ghost"
                  disabled={busy}
                  onClick={() => setDeferred(true)}
                >
                  Decide later
                </button>
                <button
                  type="button"
                  className="btn ghost"
                  disabled={busy}
                  onClick={() => void sendConsent('skip')}
                >
                  Skip
                </button>
                <button
                  type="button"
                  className="btn"
                  disabled={busy}
                  onClick={() => void sendConsent('allow_once')}
                >
                  Allow once
                </button>
                <button
                  type="button"
                  className="btn primary"
                  disabled={busy}
                  onClick={() => void sendConsent('always')}
                >
                  Always for this repo
                </button>
              </div>
            </div>
          </div>,
          document.body,
        )
      : null;

  const waitingDeferred = setup.phase === 'awaiting_consent' && deferred;
  const showBanner = setup.phase === 'running' || setup.phase === 'failed' || waitingDeferred;

  return (
    <>
      {consentDialog}
      {showBanner && (
        <section
          className={`wt-setup-banner${setup.phase === 'failed' ? ' is-failed' : ''}`}
          role={setup.phase === 'failed' ? 'alert' : 'status'}
          data-testid="worktree-setup-banner"
        >
          <div className="wt-setup-banner-head">
            <span className="wt-setup-banner-title">
              {setup.phase === 'running'
                ? 'Setting up worktree. The agent may start before this finishes.'
                : waitingDeferred
                  ? 'Worktree setup is waiting for your decision. Nothing has run.'
                  : setup.failure?.what || 'Worktree setup failed'}
            </span>
            <div className="wt-setup-banner-actions">
              {waitingDeferred && (
                <button type="button" className="btn sm primary" onClick={() => setDeferred(false)}>
                  Review recipe
                </button>
              )}
              {setup.phase === 'failed' && (
                <>
                  <button
                    type="button"
                    className="btn sm primary"
                    disabled={busy}
                    onClick={() => void sendRetry(false)}
                  >
                    Retry
                  </button>
                  {setup.failure?.needs_overwrite && (
                    <button
                      type="button"
                      className="btn sm"
                      disabled={busy}
                      onClick={() => void sendRetry(true)}
                    >
                      Retry and overwrite
                    </button>
                  )}
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label="Dismiss"
                    title="Dismiss"
                    disabled={busy}
                    onClick={() => setDismissed(true)}
                  >
                    <Icon name="close" size={15} />
                  </button>
                </>
              )}
            </div>
          </div>

          {setup.phase === 'failed' && setup.failure && (
            <div className="wt-setup-failure-detail">
              <p><strong>Why:</strong> {setup.failure.why}</p>
              <p><strong>How to recover:</strong> {setup.failure.recovery}</p>
            </div>
          )}

          {actionError && (
            <p className="wt-setup-error" role="alert">
              {actionError}
            </p>
          )}

          {setup.steps.length > 0 && (
            <ul className="wt-setup-steps">
              {setup.steps.map((step, index) => (
                <li key={`${step.kind}-${index}`} className={`wt-step is-${step.status}`}>
                  <span className="wt-step-badge">{STEP_BADGE[step.status]}</span>
                  <span className="wt-step-label">{step.label}</span>
                  {step.detail && <span className="wt-step-detail">{step.detail}</span>}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </>
  );
}
