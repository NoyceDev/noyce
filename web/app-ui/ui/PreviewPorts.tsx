import { useEffect, useId, useRef, useState } from 'react';
import type { Reply, Source } from '../data/source';
import { copyText } from './Copy';
import { Icon } from './Icon';
import { clickedDialogBackdrop } from './dismiss';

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

export function PreviewPorts({ source, sessionId, onOpenPane }: {
  source: Source;
  sessionId: string;
  onOpenPane: (url: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  return <>
    <button ref={trigger} type="button" className="btn sm st-preview" aria-haspopup="dialog" aria-label="Preview ports" title="Preview ports" onClick={() => setOpen(true)}><Icon name="open" size={13} /><span className="st-label">Preview ports</span></button>
    {open && <PortSheet source={source} sessionId={sessionId} close={() => {
      setOpen(false);
      requestAnimationFrame(() => trigger.current?.focus());
    }} onOpenPane={onOpenPane} />}
  </>;
}

function PortSheet({ source, sessionId, close, onOpenPane }: {
  source: Source;
  sessionId: string;
  close: () => void;
  onOpenPane: (url: string) => void;
}) {
  const title = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const [revision, setRevision] = useState(0);
  const [result, setResult] = useState<PortReply | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [clipboard, setClipboard] = useState('');
  const local = source.kind === 'local';
  const desktop = (window as unknown as { noyceDesktop?: { browser?: { open?: unknown } } }).noyceDesktop;
  const embedded = local && Boolean(desktop?.browser?.open);

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  useEffect(() => {
    let active = true;
    void source.command({ type: 'worktree_ports', session_id: sessionId }, 'worktree_ports', 10000)
      .then((reply) => {
        if (!Array.isArray(reply.previews) || !Array.isArray(reply.busy) || reply.range === undefined) {
          throw new Error('The desktop returned an incomplete port list. Update Noyce and refresh.');
        }
        if (active) setResult(reply as PortReply);
      })
      .catch((cause: unknown) => {
        if (active) setError(`Could not load preview ports. ${cause instanceof Error ? cause.message : 'The desktop did not return port information.'} Refresh to try again.`);
      })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [source, sessionId, revision]);

  const previews = result?.previews.filter((item) => safeUrl(item.url)) || [];
  const busy = result?.busy || [];
  return (
    <dialog ref={dialog} className="modal port-sheet" aria-labelledby={title} onCancel={(event) => { event.preventDefault(); close(); }}
      onClick={(event) => { if (clickedDialogBackdrop(event)) close(); }}>
      <header className="port-sheet-head">
        <h2 id={title} className="grow">Preview ports</h2>
        <button type="button" className="btn sm" onClick={() => { setLoading(true); setResult(null); setError(''); setClipboard(''); setRevision((value) => value + 1); }} disabled={loading}>Refresh</button>
        <button type="button" className="btn sm" onClick={close}>Close</button>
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
          {!result.notice && previews.length === 0 && <p className="faint">No listening servers detected in this worktree. Start a dev server that uses PORT, then refresh.</p>}
          {!local && previews.length > 0 && <p className="faint">These URLs point to services on your desktop. Copy a URL to open it there.</p>}
          {previews.length > 0 && <ul className="preview-port-list" aria-label="Listening servers">
            {previews.map((item) => <li key={item.url}>
              <span className="preview-port-url">{item.url}</span>
              {item.outside_range && <p className="port-note">Port {item.port} is outside this worktree’s range because the server chose a different port. Set its port to a free one in the range and restart it to avoid another lane’s ports.</p>}
              <div className="row-actions">
                {embedded && <button type="button" className="btn sm outline" onClick={() => { close(); onOpenPane(item.url); }}>Open in pane</button>}
                {local && /* External: this button is the explicit "Open in browser". */ <a className="btn sm outline" data-external href={item.url} target="_blank" rel="noopener noreferrer">Open in browser</a>}
                <button type="button" className="btn sm outline" onClick={() => { void copyText(item.url, dialog.current ?? undefined).then((ok) => setClipboard(ok ? 'URL copied.' : 'Could not copy the URL because clipboard access is blocked. Select the URL and copy it manually.')); }}>Copy URL</button>
              </div>
            </li>)}
          </ul>}
          <div className="small faint" role="status">{clipboard}</div>
        </>}
      </div>
    </dialog>
  );
}
