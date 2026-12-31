// Settings for lead chat workers: stop thresholds per provider, stall time, project checks.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { useKept } from '../data/kept';
import { SkRows } from '../ui/Skeleton';
import { limitLabel, parseBounded, type AgentChoice, type WorkerSettings } from '../ui/workers';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

const perAgentText = (s: WorkerSettings) => Object.fromEntries(Object.entries(s.stop_pct).map(([k, v]) => [k, String(v)]));

export function WorkersSettings({ source }: { source: Source }) {
  const [settings, setSettings] = useKept<WorkerSettings | null>(source, 'worker settings', null);
  const [agents, setAgents] = useKept<AgentChoice[]>(source, 'worker agents', []);
  const [stop, setStop] = useState(settings ? String(settings.default_stop_pct) : '');
  const [stall, setStall] = useState(settings ? String(settings.stall_minutes) : '');
  const [checks, setChecks] = useState(settings?.checks_command ?? '');
  const [perAgent, setPerAgent] = useState<Record<string, string>>(settings ? perAgentText(settings) : {});
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const [busy, setBusy] = useState(false);

  // What is being typed is never replaced by an answer that was still on its way.
  const typed = useRef(false);
  const fill = useCallback((s: WorkerSettings) => {
    setSettings(s);
    if (typed.current) return;
    setStop(String(s.default_stop_pct));
    setStall(String(s.stall_minutes));
    setChecks(s.checks_command);
    setPerAgent(perAgentText(s));
  }, [setSettings]);
  const load = useCallback(() => {
    setError('');
    return source.command({ type: 'workers_settings' }, 'workers_settings', 15000)
      .then((r) => { fill(r.settings as WorkerSettings); setAgents(Array.isArray(r.agents) ? (r.agents as AgentChoice[]) : []); })
      .catch((e: Error) => setError(`Could not load worker settings: ${e.message || 'Noyce did not answer'}. Make sure the desktop app is running, then press Retry.`));
  }, [source, fill, setAgents]);
  useEffect(() => { void load(); }, [load]);

  const save = () => {
    if (!settings) return;
    const defaultStop = parseBounded(stop, 1, 100);
    const stallMinutes = parseBounded(stall, 1, 1440);
    if (defaultStop == null) { setError('The default stop threshold must be a number from 1 to 100. Fix it and press Save.'); return; }
    if (stallMinutes == null) { setError('The stall time must be a number of minutes from 1 to 1440. Fix it and press Save.'); return; }
    const stop_pct: Record<string, number> = {};
    for (const [provider, text] of Object.entries(perAgent)) {
      if (!text.trim()) continue;
      const value = parseBounded(text, 1, 100);
      if (value == null) { setError(`The threshold for ${provider} must be a number from 1 to 100, or empty to use the default. Fix it and press Save.`); return; }
      stop_pct[provider] = value;
    }
    setBusy(true); setError(''); say('');
    void source.command({ type: 'workers_settings_save', settings: { ...settings, default_stop_pct: defaultStop, stall_minutes: stallMinutes, checks_command: checks, stop_pct } }, 'workers_settings_save', 15000)
      .then((r) => { typed.current = false; fill(r.settings as WorkerSettings); say('Saved.'); })
      .catch((e: Error) => setError(e.message))
      .finally(() => setBusy(false));
  };

  return (
    <section className="set-group" aria-label="Workers" onInput={() => { typed.current = true; }}>
      <h2>Workers</h2>
      <div className="set-card">
        {!settings && !error ? (
          <SkRows n={4} />
        ) : (
          <>
            <div className="set-row">
              <div className="grow"><div>Stop starting workers at</div><div className="set-desc">A worker is refused when its provider has used this much of its tightest limit. Override per provider below.</div></div>
              <label className="wk-num"><span className="sr-only">Default stop (% used)</span><input type="number" min="1" max="100" step="1" value={stop} onChange={(e) => { setStop(e.target.value); }} /><span className="faint" aria-hidden="true">%</span></label>
            </div>
            {agents.map((a) => (
              <div className="set-row" key={a.provider}>
                <div className="grow"><div>{a.name}</div><div className="set-desc">{limitLabel(a.used_pct)}</div></div>
                <label className="wk-num"><span className="sr-only">{a.name} stop (% used)</span><input type="number" min="1" max="100" step="1" placeholder={stop} value={perAgent[a.provider] ?? ''} onChange={(e) => { setPerAgent({ ...perAgent, [a.provider]: e.target.value }); }} /><span className="faint" aria-hidden="true">%</span></label>
              </div>
            ))}
            <div className="set-row">
              <div className="grow"><div>Call a worker stalled after</div><div className="set-desc">A running agent that prints nothing for this long is marked stalled so you can look at it.</div></div>
              <label className="wk-num"><span className="sr-only">Stall time (minutes)</span><input type="number" min="1" max="1440" step="1" value={stall} onChange={(e) => { setStall(e.target.value); }} /><span className="faint" aria-hidden="true">min</span></label>
            </div>
            <div className="set-row">
              <div className="grow"><div>Project check command</div><div className="set-desc">Run in each finished worker's worktree before a pull request. Leave empty to detect npm test or cargo test.</div></div>
              <label className="wk-cmd"><span className="sr-only">Check command</span><input type="text" maxLength={500} placeholder="npm test" value={checks} onChange={(e) => { setChecks(e.target.value); }} /></label>
            </div>
          </>
        )}
        <Toast of={toast} />
        <div className="set-row">
          <div className="grow">
            {error && <p className="error" role="alert">{error}</p>}
          </div>
          {!settings && error && <button type="button" className="btn outline" onClick={() => void load()}>Retry</button>}
          <button type="button" className="btn primary" disabled={!settings || busy} onClick={save}>{busy ? 'Saving...' : 'Save worker settings'}</button>
        </div>
      </div>
    </section>
  );
}
