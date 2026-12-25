// A text too long to load whole, such as a large log: the desktop sends some lines at a time and
// searches it where it is.

import { useEffect, useRef, useState } from 'react';
import type { ReadDocument } from './DocumentView';
import { reason } from './format';
import { highlightLines } from './highlight';
import { LoadError, SkRows } from './Skeleton';

interface Lines { lines: [number, string][]; total: number | null; next: number | null }

export function TextWindow({ path, name, language, read }: { path: string; name: string; language: string; read: ReadDocument }) {
  const [typed, setTyped] = useState('');
  const [ask, setAsk] = useState({ from: 1, find: '' });
  const [shown, setShown] = useState<Lines | null>(null);
  const [failed, setFailed] = useState('');
  const [busy, setBusy] = useState(false);
  const token = useRef(0);
  const load = (want: { from: number; find: string }, old: Lines | null) => {
    const mine = ++token.current;
    setAsk(want);
    setShown(old);
    setBusy(true);
    setFailed('');
    read({ text: true, ...want }).then((reply) => {
      if (mine !== token.current) return;
      const next = reply.window as Lines;
      setShown({ ...next, total: next.total ?? old?.total ?? null, lines: [...(old?.lines ?? []), ...next.lines] });
    }).catch((error: unknown) => { if (mine === token.current) setFailed(reason(error, 'The desktop did not answer.')); })
      .finally(() => { if (mine === token.current) setBusy(false); });
  };
  // Only a new file starts again.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => { setTyped(''); load({ from: 1, find: '' }, null); return () => { token.current += 1; }; }, [read]);
  const lines = shown?.lines ?? [];
  const count = (n: number) => n.toLocaleString('en');
  const status = !shown ? '' : ask.find
    ? `${count(lines.length)}${shown.next ? '+' : ''} ${lines.length === 1 ? 'line has' : 'lines have'} "${ask.find}"`
    : lines.length ? `Lines ${count(lines[0][0])} to ${count(lines[lines.length - 1][0])}${shown.total ? ` of ${count(shown.total)}` : ''}` : 'No lines here';
  const go = () => {
    const text = typed.trim();
    const line = /^:(\d+)$/.exec(text);
    load(line ? { from: Math.max(1, Number(line[1])), find: '' } : { from: 1, find: text }, null);
  };
  return (
    <div className="doc-view">
      <form className="doc-bar" role="search" onSubmit={(event) => { event.preventDefault(); go(); }}>
        <input type="search" className="input text-find" aria-label={`Search ${name}`} placeholder="Search, or :500 for line 500" value={typed} onChange={(event) => { setTyped(event.target.value); if (!event.target.value && ask.find) load({ from: 1, find: '' }, null); }} />
        <button type="submit" className="btn">Search</button>
        <span className="faint small" role="status">{busy ? 'Reading...' : status}</span>
      </form>
      <div className="code-view" role="region" aria-label={`${name} contents`} tabIndex={0} style={{ ['--gutter' as string]: `${String(lines[lines.length - 1]?.[0] ?? 1).length + 1}ch` }}>
        {lines.map(([number, line]) => (
          <div key={number} className="cl" data-line={number}><span className="ln" aria-hidden="true">{number}</span><code dangerouslySetInnerHTML={{ __html: highlightLines(line, language, path)[0] || ' ' }} />
            {ask.find && <button type="button" className="link-btn text-around" aria-label={`Show line ${number} with the lines around it`} onClick={() => { setTyped(''); load({ from: Math.max(1, number - 20), find: '' }, null); }}>Show around</button>}
          </div>
        ))}
        {!shown && busy && <SkRows n={8} icon={false} />}
        {failed && <LoadError what={name} reason={failed} recovery="Choose Retry." onRetry={() => load(shown?.next ? { ...ask, from: shown.next } : ask, shown)} compact />}
        {shown?.next && !failed && <p className="doc-more"><button type="button" className="btn" disabled={busy} onClick={() => load({ ...ask, from: shown.next! }, shown)}>{busy ? 'Loading...' : ask.find ? 'Find more' : 'Show more'}</button></p>}
      </div>
    </div>
  );
}
