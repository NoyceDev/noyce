// Jake introduces himself. The person sets no form: they watch an example night take shape. Each
// choice is a real setting, saved as it is made; nothing is watched or started before the last button.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react';
import { askJake, type JakeState } from '../../data/jake';
import { announceChange } from '../../data/changes';
import { agentRows, type CatalogAgent, type ProviderLimits, type Source } from '../../data/source';
import { SOURCES, type JakeSettings } from '../../screens/JakeSettings';
import { Confirm } from '../Confirm';
import { agentName } from '../format';
import { Icon } from '../Icon';
import { JakeFace } from './JakeFace';
import { MEET_STEPS, NIGHT, STEP_AT, clockAt, leftWords, listed, momentAt, nightOf, type MeetStep } from './night';

const STEP_KEY = 'noyce-jake-meet';
const CLAUDE = 'claude-code';
const ORDER = ['codex', 'antigravity', 'opencode'];
const everywhere = ['fix', 'implement_only', 'investigate_only', 'review'].map((template) => ({ template, step: null }));

const TITLE: Record<MeetStep, [title: string, text: string]> = {
  meet: ['Hi, I\u2019m Jake.', 'You sleep. I get things done. Drag through a night with me.'],
  watch: ['What should I watch?', 'I look for work that is yours. Nothing is watched until you pick it.'],
  agents: ['Who should do the work?', 'I ask your own agents: the one with the most left, or the one you put first.'],
  ask: ['What may I do without asking?', 'I ask first, unless you trust me with it.'],
  ready: ['This is our night.', 'You can change all of it later, in my settings.'],
};

export function JakeOnboarding({ source, state, onState }: { source: Source; state: JakeState; onState: (state: JakeState) => void }) {
  const value = state.settings as unknown as JakeSettings;
  const [step, setStep] = useState<MeetStep>(() => { try { return MEET_STEPS.find((it) => it === localStorage.getItem(STEP_KEY)) ?? 'meet'; } catch { return 'meet'; } });
  const [back, setBack] = useState(false);
  const [at, setAt] = useState(STEP_AT[step]);
  const [agents, setAgents] = useState<{ id: string; name: string; left: string }[] | null>(null);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const title = useRef<HTMLHeadingElement>(null);
  const phone = source.kind === 'account';

  useEffect(() => {
    let live = true;
    const none: Record<string, CatalogAgent> = {};
    void Promise.all([source.modelCatalog?.().then((it) => it.agents ?? none, () => none) ?? none, source.limits().catch((): ProviderLimits[] => [])]).then(([known, limits]) => {
      if (!live) return;
      const rows = agentRows(limits, known).map((it) => ({ ...it, provider: it.provider === 'claude' ? CLAUDE : it.provider }));
      setAgents([...ORDER, CLAUDE].flatMap((id) => {
        const row = rows.find((it) => it.provider === id);
        if (!row || known[id]?.installed === false) return [];
        return [{ id, name: agentName(id), left: leftWords(limits.find((it) => (it.provider as string) === id || (id === CLAUDE && (it.provider as string) === 'claude'))) }];
      }));
    });
    return () => { live = false; };
  }, [source]);

  // One change at a time, each made to what the one before it saved: two quick taps both count.
  const latest = useRef(value);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const run = useCallback((op: string, more: (now: JakeSettings) => Record<string, unknown>): Promise<boolean> => {
    setBusy(true); setError('');
    const done = queue.current.then(async () => {
      try {
        const next = await askJake(source, op, more(latest.current));
        latest.current = next.settings as unknown as JakeSettings;
        onState(next);
        return true;
      } catch (e) { setError((e as Error).message); return false; }
    });
    queue.current = done;
    void done.then(() => { if (queue.current === done) setBusy(false); });
    return done;
  }, [source, onState]);
  const set = (change: (now: JakeSettings) => Partial<JakeSettings>) => run('settings', (now) => ({ settings: change(now) }));
  const go = (next: MeetStep) => {
    setBack(MEET_STEPS.indexOf(next) < MEET_STEPS.indexOf(step));
    setStep(next); setAt(STEP_AT[next]); setError('');
    try { localStorage.setItem(STEP_KEY, next); } catch { /* private window */ }
    requestAnimationFrame(() => title.current?.focus({ preventScroll: true }));
  };
  const finish = async (on: boolean) => {
    if (!await run('meet', () => ({ on }))) return;
    try { localStorage.removeItem(STEP_KEY); } catch { /* private window */ }
    announceChange(source, ['jake']);
  };

  const claude = value.claude_for.length > 0;
  const rank = (id: string) => { const i = value.agent_order.indexOf(id); return i < 0 ? value.agent_order.length + ORDER.indexOf(id) : i; };
  const others = (agents ?? []).filter((it) => it.id !== CLAUDE).sort((a, b) => rank(a.id) - rank(b.id));
  const theirClaude = agents?.find((it) => it.id === CLAUDE);
  const workers = [...others, ...(claude && theirClaude ? [theirClaude] : [])];
  const watches = SOURCES.filter(([id]) => value.sources.includes(id)).map(([, name]) => name);
  const sends = Boolean(value.trusted.pr_ready);
  const night = nightOf({ watches, agents: workers.map((it) => it.name), sends });
  const now = momentAt(night, at);
  const place = MEET_STEPS.indexOf(step);
  const ordered = value.agent_order.length > 0;
  const first = (id: string) => void set(() => ({ agent_order: [id, ...others.map((it) => it.id).filter((it) => it !== id)] }));

  return (
    <main className="panel jake-meet">
      <div className="meet" data-step={step} onKeyDown={(e: KeyboardEvent) => { if (e.key === 'Escape' && place > 0 && !asking) go(MEET_STEPS[place - 1]); }}>
        <section className="meet-night" aria-label="An example night with Jake" style={{ '--night': at / NIGHT } as CSSProperties}>
          <i className="meet-dawn" aria-hidden="true" /><i className="meet-stars" aria-hidden="true" /><i className="meet-moon" aria-hidden="true" />
          <span className="meet-tag">Example</span>
          <div className="meet-jake"><JakeFace mood={now.mood} size={168} follow /></div>
          <p className="meet-now" role="status"><strong>{now.short}</strong><span>{now.text}</span></p>
          <div className="meet-line">
            <ol aria-hidden="true">{night.map((it) => <li key={it.at} data-past={it.at <= at || undefined} data-now={it === now || undefined} style={{ '--at': it.at / NIGHT } as CSSProperties} />)}</ol>
            <input type="range" min={0} max={NIGHT} step={5} value={at} aria-label="Time of the night" aria-valuetext={`${clockAt(at)}. ${now.short}`} onChange={(e) => setAt(Number(e.target.value))} />
            <div className="meet-hours" aria-hidden="true"><span>10 PM</span><time>{clockAt(at)}</time><span>8 AM</span></div>
          </div>
        </section>

        <section className="meet-talk" aria-labelledby="meet-title">
          <div className="meet-step" key={step} data-back={back || undefined}>
            <h1 id="meet-title" ref={title} tabIndex={-1}>{TITLE[step][0]}</h1>
            <p>{TITLE[step][1]}</p>
            {step === 'watch' && (
              <>
              <div className="meet-picks">
                {SOURCES.map(([id, name, desc]) => {
                  const on = value.sources.includes(id);
                  return <Pick key={id} on={on} name={name} desc={desc} onClick={() => { setAt(0); void set((now) => ({ sources: now.sources.includes(id) ? now.sources.filter((it) => it !== id) : [...now.sources, id] })); }} />;
                })}
              </div>
              {value.sources.some((id) => id !== 'github' && id !== 'ci') && <p className="set-desc">What is not connected yet starts once you connect it in Settings &gt; Jake.</p>}
              </>
            )}
            {step === 'agents' && (
              <>
                {agents === null && <p role="status">Looking for your agents</p>}
                {agents?.length === 0 && <p>I found no agent here yet. I need one to think and work with; set one up in Settings &gt; Agents.</p>}
                <ol className="meet-agents">
                  {others.map((it, i) => (
                    <li key={it.id}>{ordered && <span className="meet-rank" aria-hidden="true">{i + 1}</span>}<span className="grow"><strong>{it.name}</strong><span>{it.left}</span></span>
                      {(i > 0 || !ordered) && others.length > 1 && <button type="button" className="icon-btn" aria-label={`Ask ${it.name} first`} title="Ask first" onClick={() => first(it.id)}><Icon name="send" size={16} /></button>}</li>
                  ))}
                </ol>
                {theirClaude && <div className="meet-picks"><Pick on={claude} name="Claude Code too" desc={claude ? theirClaude.left : 'Only when you say so. It keeps its limit for you.'} onClick={() => void set((now) => ({ claude_for: now.claude_for.length ? [] : everywhere }))} /></div>}
              </>
            )}
            {step === 'ask' && (
              <div className="meet-picks">
                <Pick on={sends} disabled={phone && !sends} name="Open pull requests" desc={phone && !sends ? 'Allowed at your computer.' : 'Finished and checked work goes up for review.'} onClick={() => { setAt(STEP_AT.ask); if (sends) void run('trust', () => ({ action: 'pr_ready', on: false })); else setAsking(true); }} />
                <Pick on={value.on_phone} disabled={phone} name="Reach you on your phone" desc="Text me, and say yes or no, from a paired phone. Turn on notifications on the phone too, or I cannot ring." onClick={() => void set((now) => ({ on_phone: !now.on_phone }))} />
              </div>
            )}
            {step === 'ready' && (
              <ul className="meet-sum">
                <li><Icon name="search" size={17} />{watches.length ? `I watch ${listed(watches)}.` : 'I watch nothing. You text me what to do.'}</li>
                <li><Icon name="user" size={17} />{workers.length ? `${listed(workers.map((it) => it.name))} ${workers.length > 1 ? 'do' : 'does'} the work.` : 'I still need an agent to work with.'}</li>
                <li><Icon name="shield" size={17} />{sends ? 'I open pull requests on my own. For the rest I ask.' : 'I ask before anything leaves this computer.'}</li>
              </ul>
            )}
            {error && <p className="error" role="alert">{error}</p>}
          </div>
          <footer className="meet-foot">
            {place > 0 && <button type="button" data-back className="icon-btn" aria-label="Back" title="Back" onClick={() => go(MEET_STEPS[place - 1])}><Icon name="back" size={18} /></button>}
            <span className="meet-dots" role="img" aria-label={`Step ${place + 1} of ${MEET_STEPS.length}`}>{MEET_STEPS.map((it) => <i key={it} data-on={it === step || undefined} />)}</span>
            {step !== 'ready' && <button type="button" className="btn ghost" disabled={busy} onClick={() => void finish(false)}>Not now</button>}
            {step === 'ready'
              ? <button type="button" className="btn primary" disabled={busy} onClick={() => void finish(true)}>Turn Jake on</button>
              : <button type="button" className="btn primary" onClick={() => go(MEET_STEPS[place + 1])}>{step === 'meet' ? 'Let\u2019s go' : 'Next'}</button>}
          </footer>
        </section>
      </div>
      {asking && <Confirm tone="primary" title="Open pull requests: without asking?" body="Jake will do this on his own and tell you afterwards." action="Trust Jake" onCancel={() => setAsking(false)}
        onConfirm={async () => { await run('trust', () => ({ action: 'pr_ready', on: true, confirmed: true })); setAsking(false); }} />}
    </main>
  );
}

function Pick({ on, name, desc, disabled, onClick }: { on: boolean; name: string; desc: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" className="meet-pick" role="switch" aria-checked={on} disabled={disabled} onClick={onClick}>
      <span className="grow"><strong>{name}</strong><span>{desc}</span></span>
      <span className="meet-tick" aria-hidden="true"><Icon name="check" size={15} /></span>
    </button>
  );
}
