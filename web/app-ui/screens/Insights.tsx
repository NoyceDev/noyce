// Insights: what you spent and how much your plans were worth. Totals read as a sentence,
// not stat tiles; the heatmap and tables carry the detail.
import { useEffect, useState } from 'react';
import type { Insights as Data, Range, Source } from '../data/source';
import { compact, money } from '../ui/format';
import { Segmented } from './Settings';

const RANGES: [Range, string][] = [['today', 'Today'], ['7d', '7 days'], ['30d', '30 days'], ['all', 'All time']];
const RANGE_TEXT: Record<Range, string> = { today: 'Today', '7d': 'In the last 7 days', '30d': 'In the last 30 days', all: 'Since you started' };

export function Insights({ source }: { source: Source }) {
  const [range, setRange] = useState<Range>(() => {
    try { const v = localStorage.getItem('gnomcode-app-range'); return (RANGES.some(([r]) => r === v) ? v : '30d') as Range; } catch { return '30d'; }
  });
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    try { localStorage.setItem('gnomcode-app-range', range); } catch { /* storage unavailable */ }
    setData(null);
    setError(false);
    source.insights(range).then(setData).catch(() => setError(true));
  }, [source, range]);

  return (
    <main className="panel page" aria-labelledby="insights-title">
      <div className="page-inner">
        <div className="page-head">
          <h1 id="insights-title">Insights</h1>
          <Segmented label="Period" value={range} options={RANGES} onChange={setRange} />
        </div>
        {error && <p className="error">Insights could not load. They come back when the desktop is reachable.</p>}
        {!data && !error && <><div className="skeleton" style={{ height: 120 }} /><p className="set-desc" role="status">Adding up your usage{range === 'all' ? '. All time can take a few seconds.' : '.'}</p></>}
        {data && (
          <>
            <p className="summary">
              {RANGE_TEXT[range]} your agents used <b>{compact(data.tokens)} tokens</b>, worth about <b>{money(data.costUsd, data.basis)}</b> at API prices
              {data.cacheSavedUsd > 0 && <>. Caching saved another <b>{money(data.cacheSavedUsd, 'estimated')}</b></>}.
            </p>

            {data.days.length > 0 && (
              <section aria-label="Activity" className="heat-wrap">
                <div className="heat" role="img" aria-label={`Activity over ${data.days.length} days`} style={{ ['--weeks' as string]: Math.ceil(data.days.length / 7) }}>
                  {data.days.map((d) => <span key={d.date} className={`cell l${d.level}`} title={`${d.date}: ${compact(d.tokens)} tokens`} />)}
                </div>
                <div className="heat-foot"><span>{data.activeDays} active days · {data.streak} day streak</span><span className="legend" aria-hidden="true">Less <i className="cell l0" /><i className="cell l1" /><i className="cell l2" /><i className="cell l3" /><i className="cell l4" /> More</span></div>
              </section>
            )}

            <section aria-label="By agent">
              <h2>By agent</h2>
              <table className="table">
                <thead><tr><th scope="col">Agent</th><th scope="col">Spend at API prices</th><th scope="col">Your plan</th><th scope="col">Value</th></tr></thead>
                <tbody>
                  {data.agents.map((a) => (
                    <tr key={a.name}><td>{a.name}</td><td>{money(a.costUsd, a.basis)}</td><td>{a.planUsd ? `$${Math.round(a.planUsd)}/mo` : 'Not set'}</td><td>{a.multiplier ? `${Math.round(a.multiplier)}x your plan` : '-'}</td></tr>
                  ))}
                </tbody>
              </table>
              <p className="faint small">Value compares API prices with what you pay. Set your plan prices in Settings, Advanced.</p>
            </section>

            {data.projects.length > 0 && (
              <section aria-label="Projects">
                <h2>Projects</h2>
                <table className="table">
                  <thead><tr><th scope="col">Project</th><th scope="col">Chats</th><th scope="col">Tokens</th><th scope="col">Spend</th></tr></thead>
                  <tbody>
                    {data.projects.map((p) => <tr key={p.name}><td>{p.name}</td><td>{p.chats}</td><td>{compact(p.tokens)}</td><td>{money(p.costUsd, 'estimated')}</td></tr>)}
                  </tbody>
                </table>
              </section>
            )}
          </>
        )}
      </div>
    </main>
  );
}
