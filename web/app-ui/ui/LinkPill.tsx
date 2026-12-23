// The one sign of a missing link to the desktop, on every screen: a small pill under the bar.
// It keeps quiet while a connection that was just started or lost comes back, and says why and
// what can be done only when it is pressed.
import { useEffect, useState } from 'react';
import type { Connection } from '../data/source';
import { ago } from './format';
import { linkBannerText, linkPillWord, linkTone } from './link-status';
import { useSlowLoading } from './Skeleton';

/** A link that is being made is mentioned only once it takes this long. */
const PATIENCE_MS = 4000;

export function LinkPill({ id, connection, link, asOf }: { id: string; connection: Connection; link: string; asOf?: string }) {
  const [open, setOpen] = useState(false);
  const pending = link === 'connecting' || link === 'finding';
  const slow = useSlowLoading(pending, PATIENCE_MS);
  useEffect(() => { if (link === 'ready') setOpen(false); }, [link]);
  if (link === 'ready' || link === 'signed-out') return null;
  // The message box points here to say why it cannot send yet.
  if (pending && !slow) return <span className="sr-only" id={id}>{linkPillWord(link)}</span>;
  const age = asOf ? ago(asOf) : '';
  const why = linkBannerText(link, connection.desktopName, connection.reason);
  return (
    <div className="link-pill" id={id}>
      <button type="button" className="link-pill-word" aria-expanded={open} onClick={() => setOpen(!open)}>
        {linkTone(link) === 'pending' ? <span className="link-spin" aria-hidden="true" /> : <span className="host-dot" aria-hidden="true" />}
        <span role="status">{linkPillWord(link)}</span>
      </button>
      {open && (
        <div className="link-why">
          <p>{why}{age && ` What you see is from ${age === 'now' ? 'just now' : `${age} ago`}.`}</p>
          {connection.reconnect && <button type="button" className="btn sm" onClick={() => { setOpen(false); connection.reconnect!(); }}>Try again</button>}
        </div>
      )}
    </div>
  );
}
