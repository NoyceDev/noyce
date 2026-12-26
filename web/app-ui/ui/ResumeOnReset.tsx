import { useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { changeResume, type ResumeFeedback } from '../data/resume';

/** Durable reset continuation, shared by chat and automation runs on every console. */
export function ResumeOnReset({ source, sessionId, offer = false }: { source: Source; sessionId: string; offer?: boolean }) {
  const [feedback, setFeedback] = useState<ResumeFeedback | null>(null);
  const [supported, setSupported] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const sequence = useRef(0);
  const changing = useRef(false);
  const [linkState, setLinkState] = useState(source.connection?.state ?? 'ready');
  const offline = linkState !== 'ready';
  const load = useCallback(async () => {
    if (changing.current || (source.connection && source.connection.state !== 'ready')) return;
    const current = ++sequence.current;
    try {
      const reply = await source.command({ type: 'schedules', session_id: sessionId }, 'schedules');
      if (current !== sequence.current) return;
      setFeedback((reply.resume as ResumeFeedback | null) ?? null);
      setSupported(reply.resume_supported === true);
      setLoaded(true);
      setError('');
    } catch (e) {
      if (current === sequence.current) setError(`Could not refresh resume status: ${e instanceof Error ? e.message.replace(/\.$/, '') : 'the desktop did not answer'}. Retry before changing it.`);
    }
  }, [source, sessionId]);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 5000);
    const refresh = () => void load();
    const disconnect = source.connection?.onChange(() => { setLinkState(source.connection?.state ?? 'ready'); refresh(); });
    window.addEventListener('noyce:resume-changed', refresh);
    return () => { ++sequence.current; window.clearInterval(timer); disconnect?.(); window.removeEventListener('noyce:resume-changed', refresh); };
  }, [load, source]);
  const change = async (enabled: boolean) => {
    if (changing.current) return;
    changing.current = true;
    ++sequence.current;
    setBusy(true);
    setError('');
    try {
      setFeedback(await changeResume((...args) => source.command(...args), sessionId, enabled));
      window.dispatchEvent(new Event('noyce:resume-changed'));
    } catch (e) {
      setError(`Could not ${enabled ? 'arm' : 'cancel'} resume: ${e instanceof Error ? e.message : 'the desktop did not answer'}. Refresh status before retrying.`);
    } finally { changing.current = false; setBusy(false); }
  };
  // A failed check alone says nothing about this chat; the next one comes in seconds.
  if (!offer && !feedback) return null;
  const armed = feedback?.state === 'waiting' || feedback?.state === 'checking';
  return <div className="notice" aria-label="Resume on reset">
    <div className="grow" role="status">
      {offline ? 'This may be out of date.' : !loaded ? 'Loading resume status...' : feedback?.message || (supported ? 'Resume when it resets sends one continuation after quota is available. Continue opens the chat now.' : 'Automatic resume is not available for this chat. Send a message after the limit resets.')}
      {feedback?.eligible_after && <span> Reset time: {new Date(feedback.eligible_after).toLocaleString()}.</span>}
      {error && <p role="alert">{error}</p>}
    </div>
    {error && <button type="button" className="btn" disabled={offline || busy} onClick={() => void load()}>Refresh status</button>}
    {armed ? <button type="button" className="btn" disabled={offline || busy || Boolean(error)} onClick={() => void change(false)}>{busy ? 'Cancelling...' : 'Cancel resume'}</button>
      : offer && supported && feedback?.state !== 'resuming' && <button type="button" className="btn" disabled={offline || busy || !loaded || Boolean(error)} onClick={() => void change(true)}>{busy ? 'Saving...' : 'Resume when it resets'}</button>}
  </div>;
}
