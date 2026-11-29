// Insights: what you spent and how much your plans were worth. Totals read as a sentence,
// not stat tiles; the heatmap and tables carry the detail.
import { useEffect, useState } from 'react';
import type { Insights as Data, ProviderLimits, Range, Source } from '../data/source';
import { compact, leftTone, money, when } from '../ui/format';
import { Segmented } from './Settings';

const RANGES: [Range, string][] = [['today', 'Today'], ['7d', '7 days'], ['30d', '30 days'], ['all', 'All time']];
const RANGE_TEXT: Record<Range, string> = { today: 'Today', '7d': 'In the last 7 days', '30d': 'In the last 30 days', all: 'Since you started' };

function Limits({ limits }: { limits: ProviderLimits[] | null }) {
  return (
    <aside className="limits-col" aria-labelledby="limits-title">
      <h2 id="limits-title">Limits</h2>
      {!limits && <div className="skeleton" style={{ height: 160 }} />}
      {limits?.map((p) => (
        <section key={p.provider} className="limit-card" aria-label={p.name}>
          <div className="limit-head"><b>{p.name}</b>{p.plan && <span className="faint small">{p.plan}</span>}</div>
          {p.windows.length === 0 && <p className="faint small">{p.note || 'No limits reported yet.'}</p>}
          {p.windows.map((w, i) => (
            <div key={i} className="limit-row">
              <div className="limit-line"><span className="grow">{w.label}</span><span className={`left ${leftTone(w.leftPct)}`}>{w.leftPct == null ? 'Not reported' : `${Math.round(w.leftPct)}% left`}</span></div>
              {w.leftPct != null && <div className="meter" role="img" aria-label={`${Math.round(w.leftPct)}% left`}><span className={leftTone(w.leftPct)} style={{ width: `${Math.max(0, Math.min(100, w.leftPct))}%` }} /></div>}
              {(w.runsOutAt || w.resetsAt) && <div className="faint small">{w.runsOutAt ? `Runs out ~${when(w.runsOutAt)}` : `Resets ${when(w.resetsAt!)}`}</div>}
            </div>
          ))}
        </section>
      ))}
      {limits && <p className="faint small">Run-out times are estimates at your current pace.</p>}
    </aside>
  );
}

export function Insights({ source, limits }: { source: Source; limits: ProviderLimits[] | null }) {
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
      <div className="page-inner insights-page">
        <div className="page-head">
          <h1 id="insights-title">Insights</h1>
          <Segmented label="Period" value={range} options={RANGES} onChange={setRange} />
        </div>
        <div className="insights-grid">
        <div className="insights-main">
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
        <Limits limits={limits} />
        </div>
      </div>
    </main>
  );
}
