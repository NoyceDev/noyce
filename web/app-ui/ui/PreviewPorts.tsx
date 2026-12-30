import { useEffect, useId, useRef, useState } from 'react';
import { EmptyState } from './Primitives';
import type { Reply, Source } from '../data/source';
import { copyText } from './Copy';
import { Icon } from './Icon';
import { clickedDialogBackdrop } from './dismiss';
import { useTransientNotice } from './live';
import { Toast, toastIsProblem } from './Toast';

type Preview = { port: number; url: string; outside_range: boolean };
type PortReply = Reply & {
  range: { base: number; end: number } | null;
  previews: Preview[];
  busy: number[];
  notice?: string;
};

function safeUrl(url: string): boolean {
  try {
    const address = new URL(url);
    return address.protocol === 'http:' && !address.username && !address.password;
  } catch {
    return false;
  }
}

function parsePortReply(reply: Reply): PortReply | null {
  if (!Array.isArray(reply.previews) || !Array.isArray(reply.busy) || reply.range === undefined) {
    return null;
  }
  return reply as PortReply;
}

export function PreviewPorts({ source, sessionId, onOpenPane }: {
  source: Source;
  sessionId: string;
  onOpenPane: (url: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [probe, setProbe] = useState<PortReply | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    setOpen(false);
    setProbe(null);
    let active = true;
    void source.command({ type: 'worktree_ports', session_id: sessionId }, 'worktree_ports', 10000)
      .then((reply) => {
        if (!active) return;
        setProbe(parsePortReply(reply));
      })
      .catch(() => {
        if (active) setProbe(null);
      });
    return () => { active = false; };
  }, [source, sessionId]);

  if (!probe || (probe.range === null && probe.previews.length === 0)) return null;
  const activePreviews = probe.previews.some((item) => safeUrl(item.url));

  return <>
    <button ref={trigger} type="button" className="btn sm st-preview" aria-haspopup="dialog" aria-label="Preview ports" title="Preview ports" onClick={() => setOpen(true)}>
      <Icon name="open" size={13} />
      <span className="st-label">Preview ports</span>
      {activePreviews && <span className="st-preview-dot" aria-hidden="true" />}
    </button>
    {open && <PortSheet source={source} sessionId={sessionId} initialResult={probe} onUpdated={setProbe} close={() => {
      setOpen(false);
      requestAnimationFrame(() => trigger.current?.focus());
    }} onOpenPane={onOpenPane} />}
  </>;
}

function PortSheet({ source, sessionId, initialResult, onUpdated, close, onOpenPane }: {
  source: Source;
  sessionId: string;
  initialResult?: PortReply | null;
  onUpdated?: (reply: PortReply) => void;
  close: () => void;
  onOpenPane: (url: string) => void;
}) {
  const title = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const [revision, setRevision] = useState(0);
  const [result, setResult] = useState<PortReply | null>(initialResult ?? null);
  const [loading, setLoading] = useState(!initialResult);
  const [error, setError] = useState('');
  const toast = useTransientNotice(toastIsProblem);
  const [, setClipboard] = toast;
  const local = source.kind === 'local';
  const desktop = (window as unknown as { noyceDesktop?: { browser?: { open?: unknown } } }).noyceDesktop;
  const embedded = local && Boolean(desktop?.browser?.open);

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  useEffect(() => {
    if (revision === 0 && initialResult) {
      setResult(initialResult);
      setLoading(false);
      return;
    }
    let active = true;
    void source.command({ type: 'worktree_ports', session_id: sessionId }, 'worktree_ports', 10000)
      .then((reply) => {
        const parsed = parsePortReply(reply);
        if (!parsed) {
          throw new Error('The desktop returned an incomplete port list. Update Noyce and refresh.');
        }
        if (active) {
          setResult(parsed);
          onUpdated?.(parsed);
        }
      })
      .catch((cause: unknown) => {
        if (active) setError(`Could not load preview ports. ${cause instanceof Error ? cause.message : 'The desktop did not return port information.'} Refresh to try again.`);
      })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [source, sessionId, revision, initialResult, onUpdated]);

  const previews = result?.previews.filter((item) => safeUrl(item.url)) || [];
  const busy = result?.busy || [];
  return (
    <dialog ref={dialog} className="modal port-sheet" aria-labelledby={title} onCancel={(event) => { event.preventDefault(); close(); }}
      onClick={(event) => { if (clickedDialogBackdrop(event)) close(); }}>
      <header className="port-sheet-head">
        <h2 id={title} className="grow">Preview ports</h2>
        <button type="button" className="icon-btn" aria-label="Refresh" title="Refresh" onClick={() => { setLoading(true); setResult(null); setError(''); setClipboard(''); setRevision((value) => value + 1); }} disabled={loading}><Icon name="refresh" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={close}><Icon name="close" size={16} /></button>
      </header>
      <div className="port-sheet-body">
        {loading && <p className="faint" role="status">Checking for listening servers...</p>}
        {error && <p className="error" role="alert">{error}</p>}
        {result && !result.range && <p className="faint">This workspace has no reserved ports. Open a chat in a managed worktree to use preview ports.</p>}
        {result?.range && <>
          <div className="port-range">
            <span>Reserved TCP ports</span>
            <strong className="tabular">{result.range.base}–{result.range.end}</strong>
          </div>
          {result.notice && <p className="port-note" role="status">{result.notice}</p>}
          {busy.length > 0 && <p className="port-note" role="status">
            {busy.length === 1 ? 'Another or unidentified process is listening on port ' : 'Other or unidentified processes are listening on ports '}{busy.join(', ')}. Stop the service using the port or configure your dev server to use a free port in the reserved range.
          </p>}
          {!result.notice && previews.length === 0 && <EmptyState size="inline" title="No listening servers detected in this worktree." reason="Start a dev server that uses PORT, then refresh." />}
          {!local && previews.length > 0 && <p className="faint">These URLs point to services on your desktop. Copy a URL to open it there.</p>}
          {previews.length > 0 && <ul className="preview-port-list" aria-label="Listening servers">
            {previews.map((item) => <li key={item.url}>
              <span className="preview-port-url">{item.url}</span>
              {item.outside_range && <p className="port-note">Port {item.port} is outside this worktree’s range because the server chose a different port. Set its port to a free one in the range and restart it to avoid another lane’s ports.</p>}
              <div className="row-actions">
                {embedded && <button type="button" className="btn sm outline" onClick={() => { close(); onOpenPane(item.url); }}>Open in pane</button>}
                {local && /* External: this button is the explicit "Open in browser". */ <a className="btn sm outline" data-external href={item.url} target="_blank" rel="noopener noreferrer">Open in browser</a>}
                <button type="button" className="btn sm outline icon-only" aria-label={`Copy URL ${item.url}`} title="Copy URL" onClick={() => { void copyText(item.url, dialog.current ?? undefined).then((ok) => setClipboard(ok ? 'URL copied.' : 'Could not copy the URL because clipboard access is blocked. Select the URL and copy it manually.')); }}><Icon name="copy" size={15} /></button>
              </div>
            </li>)}
          </ul>}
          <Toast of={toast} />
        </>}
      </div>
    </dialog>
  );
}
