// Settings > Report a problem: a short form that sends one report to the Noyce team. Logs and device
// details are separate opt-ins, off by default, and each shows the exact text before it is attached.
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { Icon } from '../ui/Icon';
import {
  MAX_DESCRIPTION, REPORT_KINDS, buildRequest, diagnosticsFailureMessage, diagnosticsPath, draftProblems, emptyDraft,
  failureMessage, isEmail, loadSavedDraft, missingDiagnostics, saveDraft, successMessage, type Diagnostics, type Draft,
} from '../ui/report-problem';
import { Group, Row, Segmented } from './Settings';

type Sent = { title: string; detail: string };

export function ReportProblem({ api }: { api: DesktopApi }) {
  const id = useId();
  const [draft, setDraft] = useState<Draft>(() => loadSavedDraft() ?? emptyDraft());
  const [diag, setDiag] = useState<Diagnostics | null>(null);
  const [diagState, setDiagState] = useState<'idle' | 'loading' | 'failed'>('idle');
  const [diagError, setDiagError] = useState('');
  const [tried, setTried] = useState(false);
  const [emailLeft, setEmailLeft] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState('');
  const [sent, setSent] = useState<Sent | null>(null);
  const description = useRef<HTMLTextAreaElement>(null);
  const emailTouched = useRef(Boolean(draft.email));
  const update = (patch: Partial<Draft>) => setDraft((d) => { const next = { ...d, ...patch }; saveDraft(next); return next; });

  // The signed-in account's email is the likeliest reply address; the person can change or clear it.
  useEffect(() => {
    let alive = true;
    api.get<{ paired?: boolean; email?: string | null }>('auth/session')
      .then((s) => { if (alive && s.paired && s.email && !emailTouched.current) setDraft((d) => (d.email ? d : { ...d, email: s.email as string })); })
      .catch(() => undefined);
    return () => { alive = false; };
  }, [api]);

  const loadDiag = useCallback((email: string) => {
    setDiagState('loading'); setDiagError('');
    api.get<Diagnostics & { device_details: string }>(diagnosticsPath(email))
      .then((d) => { setDiag(d); setDiagState('idle'); })
      .catch((e: unknown) => { setDiagState('failed'); setDiagError(diagnosticsFailureMessage(e, 'logs and device details')); });
  }, [api]);

  // Read what would be attached as soon as either box is ticked or a preview is opened, and again
  // when the reply address changes (it is the one email the redaction leaves in place).
  const wantDiag = draft.includeLogs || draft.includeDevice || diag !== null;
  const replyKey = isEmail(draft.email.trim()) ? draft.email.trim() : '';
  useEffect(() => {
    if (!wantDiag) return;
    const t = window.setTimeout(() => loadDiag(replyKey), diag ? 600 : 0);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantDiag, replyKey, loadDiag]);

  const problems = draftProblems(draft);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (sending) return;
    setTried(true); setError('');
    if (problems.description) { description.current?.focus(); return; }
    if (problems.email) return;
    if (missingDiagnostics(draft, diag)) {
      setError(diagState === 'loading'
        ? 'Still reading your logs and device details. Wait a moment, then send again; your text is kept.'
        : `${diagError || 'Couldn\'t read the logs or device details on this computer.'} Your text is kept.`);
      return;
    }
    setSending(true);
    try {
      const reply = await api.post<{ ok?: boolean; confirmation_sent?: boolean }>('support/report', buildRequest(draft, diag));
      if (reply.ok !== true) throw new Error('Noyce did not confirm the report was sent. Send again; your text is kept.');
      setSent(successMessage(draft.email, reply.confirmation_sent === true));
      saveDraft(null);
    } catch (err) {
      setError(failureMessage(err));
    } finally {
      setSending(false);
    }
  };

  const again = () => { setSent(null); setTried(false); setEmailLeft(false); setDiag(null); setDiagState('idle'); setDraft(emptyDraft()); };

  if (sent) {
    return (
      <Group>
        <div className="report-sent" role="status">
          <span className="report-sent-icon" aria-hidden="true"><Icon name="check" size={18} /></span>
          <div className="grow">
            <div className="report-sent-title">{sent.title}</div>
            <p className="set-desc">{sent.detail}</p>
          </div>
          <button type="button" className="btn outline" onClick={again}>Send another report</button>
        </div>
      </Group>
    );
  }

  const showDescriptionError = Boolean(problems.description) && (tried || draft.description.length > MAX_DESCRIPTION);
  const showEmailError = Boolean(problems.email) && (tried || emailLeft);
  return (
    <form onSubmit={submit} noValidate aria-label="Report a problem">
      <Group title="What happened">
        <div className="report-form">
          <div className="report-field">
            <span id={`${id}-type`}>Type</span>
            <Segmented label="Type of report" value={draft.kind} options={REPORT_KINDS} onChange={(kind) => update({ kind })} />
          </div>
          <div className="report-field">
            <label htmlFor={`${id}-desc`}>Description</label>
            <textarea
              id={`${id}-desc`} ref={description} rows={6} value={draft.description} required aria-required="true"
              aria-invalid={showDescriptionError} aria-describedby={`${id}-desc-hint${showDescriptionError ? ` ${id}-desc-err` : ''}`}
              placeholder="What did you do, what did you expect, and what happened instead?"
              onChange={(e) => update({ description: e.target.value })}
            />
            <div className="set-desc" id={`${id}-desc-hint`}>{draft.description.trim().length.toLocaleString('en-US')} of 10,000 characters</div>
            {showDescriptionError && <p className="error small" id={`${id}-desc-err`} role="alert">{problems.description}</p>}
          </div>
          <div className="report-field">
            <label htmlFor={`${id}-email`}>Reply email (optional)</label>
            <input
              id={`${id}-email`} type="email" className="input" autoComplete="email" inputMode="email" value={draft.email}
              aria-invalid={showEmailError} aria-describedby={`${id}-email-hint${showEmailError ? ` ${id}-email-err` : ''}`}
              placeholder="you@example.com"
              onBlur={() => setEmailLeft(true)} onChange={(e) => { emailTouched.current = true; update({ email: e.target.value }); }}
            />
            <div className="set-desc" id={`${id}-email-hint`}>Replies go to this address, and we email you a copy of your report. Leave it empty to send without a reply address.</div>
            {showEmailError && <p className="error small" id={`${id}-email-err`} role="alert">{problems.email}</p>}
          </div>
        </div>
      </Group>

      <Group title="Add more detail (optional)">
        <Attachment
          id={`${id}-logs`} label="Include Noyce logs" checked={draft.includeLogs} onChange={(includeLogs) => update({ includeLogs })}
          desc="Recent lines from Noyce's own log files on this computer. Tokens, keys, email addresses and your user name in file paths are removed first."
          preview={diag?.logs} state={diagState} error={diagError} onOpen={() => { if (!diag && diagState !== 'loading') loadDiag(replyKey); }} what="logs"
        />
        <Attachment
          id={`${id}-device`} label="Include device details" checked={draft.includeDevice} onChange={(includeDevice) => update({ includeDevice })}
          desc="Operating system, architecture, Noyce version, installed agents and their versions, and your settings with secrets removed."
          preview={diag?.device_details} state={diagState} error={diagError} onOpen={() => { if (!diag && diagState !== 'loading') loadDiag(replyKey); }} what="device details"
        />
        <div className="set-row"><p className="set-desc grow">Without these boxes ticked, only your description, your reply email if you add one, and the Noyce version are sent.</p></div>
      </Group>

      <div className="report-actions">
        <button type="submit" className="btn primary" disabled={sending} aria-busy={sending}>{sending ? 'Sending...' : 'Send report'}</button>
        <p className="set-desc grow">Reports go to the Noyce team at noyce.dev. <a href="https://noyce.dev/privacy#reports" target="_blank" rel="noopener noreferrer">What a report contains and how long we keep it<span className="sr-only"> (opens in your browser)</span></a></p>
      </div>
      {error && <p className="error report-error" role="alert">{error}</p>}
    </form>
  );
}

function Attachment({ id, label, desc, checked, onChange, preview, state, error, onOpen, what }: {
  id: string; label: string; desc: string; checked: boolean; onChange: (on: boolean) => void;
  preview: string | undefined; state: 'idle' | 'loading' | 'failed'; error: string; onOpen: () => void; what: string;
}) {
  return (
    <div className="report-attach">
      <Row title={label} desc={desc}>
        <input id={id} className="control-check" type="checkbox" checked={checked} aria-label={label} onChange={(e) => onChange(e.target.checked)} />
      </Row>
      <details className="report-preview" onToggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open) onOpen(); }}>
        <summary><Icon name="chevronRight" size={14} />Preview what is sent<span className="sr-only"> for {what}</span></summary>
        {preview !== undefined
          ? <pre className="report-pre" tabIndex={0} aria-label={`Exact ${what} that would be attached`}>{preview}</pre>
          : state === 'failed'
            ? <p className="error small" role="alert">{error} <button type="button" className="btn outline sm" onClick={onOpen}>Try again</button></p>
            : <p className="set-desc" role="status">Reading {what} on this computer...</p>}
        <p className="set-desc">{checked ? 'This exact text is attached when you send.' : 'Nothing is attached unless you tick the box above.'}</p>
      </details>
    </div>
  );
}
