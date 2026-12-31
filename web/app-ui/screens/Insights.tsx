// Insights: what you spent and how much your plans were worth. Totals read as a sentence,
// not stat tiles; the heatmap and tables carry the detail.
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { heatSlice, type Span } from '../ui/heat';
import type { Cost, Insights as Data, InsightsComputer, ProviderLimits, Range, Source } from '../data/source';
import { ago, compact, costTotal, money, unpricedNote, usedTone, when } from '../ui/format';
import { Icon } from '../ui/Icon';
import { Segmented } from './Settings';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkInsights, SkLimits } from '../ui/Skeleton';
import { EmptyState } from '../ui/Primitives';
import { SpendingRules } from './automations/SpendingRules';
import { useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';

const RANGES: [Range, string][] = [['today', 'Today'], ['7d', '7 days'], ['30d', '30 days'], ['all', 'All time']];
const SPANS: [Span, string][] = [['6m', '6 months'], ['1y', 'Year']];
const RANGE_TEXT: Record<Range, string> = { today: 'Today', '7d': 'In the last 7 days', '30d': 'In the last 30 days', all: 'Since you started' };

/** One short month name above the first week of each month. Columns are whole weeks starting on Sunday. */
function monthLabels(days: { date: string }[]): [number, string][] {
  const out: [number, string][] = [];
  let last = -1;
  for (let col = 0; col * 7 < days.length; col += 1) {
    const d = new Date(`${days[col * 7].date}T00:00:00Z`);
    const month = d.getUTCMonth();
    if (month !== last) { if (last !== -1 || d.getUTCDate() <= 7) out.push([col, d.toLocaleString(undefined, { month: 'short', timeZone: 'UTC' })]); last = month; }
  }
  return out;
}

/** A reading that is out of date says so in plain words; how it was measured is not shown. */
function trustChip(w: ProviderLimits['windows'][number]): string | null {
  return w.stale ? 'Last reading may be out of date' : null;
}

function Limits({ limits, error, onRetry, onOpenLimitsSettings, children }: { limits: ProviderLimits[] | null; error?: string; onRetry?: () => void; onOpenLimitsSettings?: () => void; children?: ReactNode }) {
  return (
    <aside className="limits-col" aria-labelledby="limits-title">
      <h2 id="limits-title">Limits</h2>
      <LoadingState
        loading={!limits}
        error={!limits ? error : ''}
        what="limits"
        onRetry={onRetry}
        compact
        skeleton={<SkLimits />}
      />
      {limits?.map((p) => (
        <section key={`${p.provider}:${p.account ?? ''}`} className="limit-card" aria-label={p.account ? `${p.name} ${p.account}` : p.name}>
          <div className="limit-head"><b>{p.name}</b>{p.account && <span className="faint small">{p.account}</span>}{p.plan && <span className="faint small">{p.plan}</span>}{p.authState && <span className="status warn">{p.authState === 'expired' ? 'Expired' : 'Auth required'}</span>}</div>
          {p.windows.length === 0 && <p className="faint small">{p.sourceIssue || (p.note === 'No reading yet' ? 'No reading yet. Run the agent once, or turn on its limits source in Settings > Agents.' : p.note || 'No limits reported yet.')}{p.limitsOff && (onOpenLimitsSettings ? ` Turn them on in Settings > Agents > ${p.name}.` : ` Turn them on in Noyce on your computer, in Settings > Agents > ${p.name}.`)}</p>}
          {p.windows.length === 0 && p.limitsOff && onOpenLimitsSettings && <button type="button" className="btn sm outline" style={{ alignSelf: 'flex-start' }} onClick={onOpenLimitsSettings}>Open {p.name} settings</button>}
          {p.windows.map((w, i) => (
            <div key={i} className="limit-row">
              <div className="limit-line"><span className="grow">{w.label}</span><span className={`left ${usedTone(w.leftPct == null ? null : usedPct(w.leftPct))}`}>{w.leftPct == null ? 'Not reported' : `${usedPct(w.leftPct)}% used`}</span></div>
              {w.leftPct != null && <div className="meter" role="img" aria-label={`${usedPct(w.leftPct)}% used`}><span className={usedTone(usedPct(w.leftPct))} style={{ width: `${usedPct(w.leftPct)}%` }} /></div>}
              {w.leftPct == null && w.resetsAt && new Date(w.resetsAt).getTime() < Date.now()
                ? <div className="faint small">Reset passed, waiting for a new reading</div>
                : (w.runsOutAt || w.resetsAt || (w.leftPct != null && trustChip(w))) && <div className="faint small">{[w.leftPct != null && trustChip(w), w.resetsAt && `Resets ${when(w.resetsAt)}`, w.runsOutAt && `Runs out ~${when(w.runsOutAt)} (estimate)`].filter(Boolean).join(' \u00b7 ')}</div>}
            </div>
          ))}
        </section>
      ))}
      {limits?.length === 0 && <EmptyState size="inline" title="No limit readings are available." />}
      {limits && limits.length > 0 && <p className="faint small">Run-out times are estimates at your current pace.</p>}
      {children}
    </aside>
  );
}

/** Share of a limit used, 0-100: the meter fills as the limit is used, like the status bar. */
const usedPct = (leftPct: number) => Math.round(Math.max(0, Math.min(100, 100 - leftPct)));

/** A cost whose asterisk says on hover how many turns are unpriced. */
function Spend({ cost }: { cost: Cost }) {
  const note = unpricedNote(cost);
  return <span title={note}>{costTotal(cost)}{note && <span className="sr-only"> {note}</span>}</span>;
}

/** What the numbers leave out or have from earlier, because a computer did not answer. */
function Silent({ computers }: { computers: InsightsComputer[] }) {
  const silent = computers.filter((it) => !it.on);
  if (!silent.length) return null;
  return <p className="faint small">{silent.map((it) => {
    if (!it.as_of) return `${it.name} did not answer and is not counted yet.`;
    const age = ago(it.as_of);
    return `${it.name} did not answer. It counts with what it used until ${age === 'now' ? 'just now' : `${age} ago`}.`;
  }).join(' ')}</p>;
}

export function Insights({ source, limits, limitsError, onRetryLimits, onOpenLimitsSettings }: { source: Source; limits: ProviderLimits[] | null; limitsError?: string; onRetryLimits?: () => void; onOpenLimitsSettings?: () => void }) {
  const [range, setRange] = useState<Range>(() => {
    try { const v = localStorage.getItem('noyce-app-range'); return (RANGES.some(([r]) => r === v) ? v : '30d') as Range; } catch { return '30d'; }
  });
  const [error, setError] = useState('');
  const [reload, setReload] = useState(0);
  /** Empty: all of them. */
  const [computer, setComputer] = useState('');
  const [computers, setComputers] = useKept<InsightsComputer[]>(source, 'insights computers', []);
  const [data, setData] = useKept<Data | null>(source, `insights ${range} ${computer}`, null);

  const [span, setSpan] = useState<Span>('6m');
  const used = data ? data.tokens > 0 || data.agents.length > 0 : false;
  const ever = data?.days.some((d) => d.tokens > 0) ?? false;
  const shown = useMemo(() => (data ? heatSlice(data.days, span) : []), [data, span]);

  /** Which question the page shows the answer to. */
  const now = useRef('');
  now.current = `${range} ${computer}`;

  useEffect(() => {
    try { localStorage.setItem('noyce-app-range', range); } catch { /* storage unavailable */ }
    setError('');
    let current = true;
    source.insights(range, computer || undefined).then((result) => { if (current) { setData(result); setComputers(result.computers ?? []); } }).catch((e: unknown) => { if (current) setError(e instanceof Error && e.message ? e.message : 'the desktop did not answer'); });
    return () => { current = false; };
  }, [source, range, computer, reload, setData, setComputers]);
  // A chat or project changed anywhere: refresh the numbers in place, without blanking them.
  useDataChanged(source, ['chats', 'projects'], () => {
    const asked = now.current;
    source.insights(range, computer || undefined).then((result) => {
      // Another period or computer was chosen in the meantime.
      if (now.current === asked) { setData(result); setComputers(result.computers ?? []); }
    }).catch(() => undefined);
  }, 400);

  return (
    <main className="panel page" aria-labelledby="insights-title">
      <div className="op-page insights-page">
        <header className="op-toolbar">
          <h1 id="insights-title">Insights</h1>
          <div className="op-seg" role="group" aria-label="Period">
            {RANGES.map(([id, label]) => (
              <button key={id} type="button" className="op-seg-btn" aria-pressed={range === id} onClick={() => setRange(id)}>{label}</button>
            ))}
          </div>
          <span className="op-toolbar-spacer" />
          {computers.length > 1 && (
            <Select aria-label="Computer" value={computer} onValueChange={setComputer}>
              <SelectOption value="">All computers</SelectOption>
              {computers.map((it) => <SelectOption key={it.id} value={it.id}>{it.name}</SelectOption>)}
            </Select>
          )}
          <button type="button" className="btn sm outline icon-only" aria-label="Refresh insights" title="Refresh" onClick={() => setReload((n) => n + 1)}><Icon name="refresh" size={14} /></button>
        </header>

        {data && (used || ever) && (
          <section className="op-spec aligned-360" aria-label="Usage summary">
            <div className="op-spec-cell">
              <span className="op-spec-label">API value ({RANGE_TEXT[range]})</span>
              <span className="op-spec-val">{data.costUsd == null ? 'Unknown' : <Spend cost={data} />}</span>
            </div>
            <div className="op-spec-cell">
              <span className="op-spec-label">Total tokens</span>
              <span className="op-spec-val">{compact(data.tokens)}</span>
            </div>
            <div className="op-spec-cell">
              <span className="op-spec-label">Cache savings</span>
              <span className="op-spec-val">{data.cacheSavedUsd > 0 ? money(data.cacheSavedUsd, 'estimated') : '-'}</span>
            </div>
            <div className="op-spec-cell">
              <span className="op-spec-label">Active days</span>
              <span className="op-spec-val">{data.activeDays} <span className="op-spec-sub">{data.streak} day streak</span></span>
            </div>
          </section>
        )}

        <div className="op-auto-split">
        <div className="op-auto-left" style={{ padding: '20px 24px', gap: 20 }}>
        <LoadingState
          loading={!data}
          error={error}
          what="insights"
          slowHint={range === 'all' ? 'All time can take a few seconds.' : undefined}
          onRetry={() => setReload((n) => n + 1)}
          skeleton={<SkInsights />}
        />
        {data && !used && <EmptyState size="fill" icon={<Icon name="insights" size={22} />} title={ever ? 'No usage in this period' : 'No usage yet'} reason={ever ? 'Choose a longer period to see earlier work.' : 'Tokens, cost and activity show here after an agent answers in a chat.'}
          action={ever ? undefined : <a className="btn primary" href="#/home">New chat</a>} />}
        {data && (used || ever) && (
          <>
            <Silent computers={computers.filter((it) => !computer || it.id === computer)} />

            {data.days.length > 0 && (
              <section aria-label="Activity" className="heat-wrap">
                <div className="heat-head"><h2 className="op-spec-label" style={{ margin: 0 }}>Activity</h2><Segmented label="Activity span" value={span} options={SPANS} onChange={setSpan} /></div>
                <div className="heat-scroll" tabIndex={0} role="region" aria-label="Activity heatmap">
                <div className="heat-frame" style={{ ['--weeks' as string]: Math.ceil(shown.length / 7) }}>
                  <div className="heat-months" aria-hidden="true">
                    {monthLabels(shown).map(([col, name]) => <span key={col} style={{ gridColumn: col + 1 }}>{name}</span>)}
                  </div>
                  <div className="heat-weekdays" aria-hidden="true"><span>Mon</span><span>Wed</span><span>Fri</span></div>
                  <div className="heat" role="img" aria-label={`Activity over ${shown.length} days`}>
                    {shown.map((d) => <span key={d.date} className={`cell l${d.level}`} title={`${d.date}: ${compact(d.tokens)} tokens`} />)}
                  </div>
                </div>
                </div>
                <div className="heat-foot"><span>{data.activeDays} active days {'\u00b7'} {data.streak} day streak</span><span className="legend" aria-hidden="true">Less <i className="cell l0" /><i className="cell l1" /><i className="cell l2" /><i className="cell l3" /><i className="cell l4" /> More</span></div>
              </section>
            )}

            {used && <section aria-label="By agent">
              <h2 className="op-spec-label" style={{ margin: '0 0 10px' }}>By agent</h2>
              <div className="table-scroll" tabIndex={0}>
              <table className="table">
                <thead><tr><th scope="col">Agent</th><th scope="col">Spend at API prices</th><th scope="col">Your plan</th><th scope="col">Value</th></tr></thead>
                <tbody>
                  {data.agents.map((a) => (
                    <tr key={a.name}><td>{a.name}</td><td className="op-num"><Spend cost={a} /></td><td className="op-num">{a.planUsd ? `$${Math.round(a.planUsd)}/mo` : 'Not set'}</td><td className="op-num">{a.multiplier ? `${a.multiplier < 10 ? a.multiplier.toFixed(1) : Math.round(a.multiplier)}x your plan` : '-'}</td></tr>
                  ))}
                </tbody>
              </table>
              </div>
              <p className="faint small" style={{ marginTop: 8 }}>Plan is the monthly price you set, whatever period is shown. Set your plan prices in Settings, Advanced.</p>
            </section>}

            {data.projects.length > 0 && (
              <section aria-label="Projects">
                <h2 className="op-spec-label" style={{ margin: '0 0 10px' }}>Projects</h2>
                <div className="table-scroll" tabIndex={0}>
                <table className="table">
                  <thead><tr><th scope="col">Project</th><th scope="col">Chats</th><th scope="col">Tokens</th><th scope="col">Spend</th></tr></thead>
                  <tbody>
                    {data.projects.map((p) => <tr key={p.name}><td>{p.name}</td><td className="op-num">{p.chats}</td><td className="op-num">{compact(p.tokens)}</td><td className="op-num"><Spend cost={p} /></td></tr>)}
                  </tbody>
                </table>
                </div>
              </section>
            )}
          </>
        )}
        </div>
        <div className="op-inspector">
          <Limits limits={limits} error={limitsError} onRetry={onRetryLimits} onOpenLimitsSettings={onOpenLimitsSettings}>{source.desktop && <SpendingRules api={source.desktop} />}</Limits>
        </div>
        </div>
      </div>
    </main>
  );
}
