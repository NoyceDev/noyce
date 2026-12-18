// The chat's notice when it passed one of the person's spending limits, with Resume and a way
// to raise the limit. The desktop works the state out; this only shows it.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { type SpendHit, shownHit } from '../screens/automations/spending';
import { money } from './format';

// The chat's cost is an estimate; the limit is the person's own amount.
const cost = (n: number) => money(n, 'estimated');
const plain = (n: number) => `$${n.toFixed(2)}`;

export function SpendLimitNotice({ source, chatId }: { source: Source; chatId: string }) {
  const [hits, setHits] = useState<SpendHit[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const load = useCallback(() => source.command({ type: 'spending_limit_hits', session_id: chatId }, 'spending_limit_hits', 8000)
    .then((reply) => setHits(Array.isArray(reply.hits) ? (reply.hits as SpendHit[]) : []))
    .catch(() => undefined), [source, chatId]);
  useEffect(() => {
    if (source.kind !== 'local') return undefined;
    void load();
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, 5000);
    return () => window.clearInterval(timer);
  }, [load, source.kind]);

  const hit = shownHit(hits);
  if (!hit) return null;
  const resume = () => {
    setBusy(true);
    setError('');
    source.command({ type: 'spending_limit_resume', session_id: chatId }, 'spending_limit_resumed', 8000)
      .then(load)
      .catch((e: Error) => setError(`Could not resume: ${e.message || 'the desktop did not answer'}. Check that Noyce is running, then try again.`))
      .finally(() => setBusy(false));
  };
  if (hit.stop && hit.outside) {
    return <div className="notice" role="status"><span className="grow">This chat has cost {cost(hit.cost)}, past your {plain(hit.limit)} stop limit. Noyce is not running this chat, so it cannot end its turns.</span><a className="btn" href="#/insights">Change limits</a></div>;
  }
  if (!hit.stop) {
    return <div className="notice" role="status"><span className="grow">This chat has cost {cost(hit.cost)}, more than your {plain(hit.limit)} warning. It keeps going.</span><a className="btn" href="#/insights">Change limits</a></div>;
  }
  return (
    <div className="notice" role="alert">
      <span className="grow">Stopped: reached your {plain(hit.limit)} limit. This chat has cost {cost(hit.cost)}. Noyce ends the agent&apos;s turns until you resume.{error && <span className="auto-field-error"> {error}</span>}</span>
      <button type="button" className="btn" disabled={busy} onClick={resume}>{busy ? 'Resuming...' : 'Resume'}</button>
      <a className="btn" href="#/insights">Raise limit</a>
    </div>
  );
}
