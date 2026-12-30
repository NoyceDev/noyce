// First-run setup and the Home checklist that keeps whatever was skipped or unfinished. Three
// short steps, each skippable; progress is kept by the desktop so it resumes. Every Done shown
// here comes from a live check; where Noyce cannot check something it says so.
import { type CSSProperties, useCallback, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from 'react';
import type { Project, Source } from '../data/source';
import { isHiddenProject } from '../data/source';
import { DEMO_SETUP_NOTE, type OnboardingBackend } from '../data/onboarding';
import { Icon } from './Icon';
import { JakeFace } from './jake/JakeFace';
import { CopyButton } from './Copy';
import { reason } from './format';
import { InstallButton } from './AgentInstall';
import { stepAction, stepState } from './setup-steps';
import { useRefreshOnReturn } from './live';
import { ProjectTrustDialog, loadTrust } from './ProjectTrust';
import { TRUST_AGENTS_NOTE, TRUST_CHANGED_EVENT, TRUST_OPTIONS, parseTrust, trustTitle, type TrustLevel } from './project-trust';
import { FolderBrowser } from '../screens/ChatTools';
import { isRemoteProject } from '../data/new-chat-place';
import {
  STEPS, afterInstallNote, checklistItems, composerAgent, decideGate, detectedSelection, firstChatAgent, folderLabel, freshState,
  listedTerminalAgents, locationLabel, nextStep, noAgentsNudge, phoneDone, previousStep, setupSteps, terminalVerdict, verdict, agentKeyOf,
  type ChecklistItem, type GateMode, type OnboardingState, type PhoneStatus, type ProviderStatus, type StepId, type TerminalAgent, type Verdict,
} from './setup-flow';
import { PHONE_CHATS, phoneChatsText } from './remote-toggle';

/** Event that opens setup from anywhere (Settings, Run setup again). */
export const OPEN_SETUP_EVENT = 'noyce:open-setup';

export function openSetup(step?: StepId): void {
  window.dispatchEvent(new CustomEvent(OPEN_SETUP_EVENT, { detail: { step } }));
}

/** Focuses the element with `id` once it is on screen (the message box after setup, say). */
export function focusWhenShown(id: string, tries = 40): void {
  // Wait a frame first: the screen being replaced may still hold an element with this id.
  window.requestAnimationFrame(() => {
    const el = document.getElementById(id);
    if (el && el.isConnected) { el.focus(); return; }
    if (tries > 0) focusWhenShown(id, tries - 1);
  });
}

/**
 * Loads saved progress once and decides whether setup opens by itself: on a fresh install, while
 * it was never finished and no agent can start a chat, or on the agents step when no agent can
 * start a chat anywhere chats would run (at most once a day after setup was finished).
 * Otherwise it never opens by itself; Home's checklist and Settings cover the rest.
 */
export function useSetup(backend: OnboardingBackend | null) {
  const [state, setState] = useState<OnboardingState | null>(null);
  const [mode, setMode] = useState<GateMode>('unknown');
  const [open, setOpen] = useState(false);
  const [saveError, setSaveError] = useState('');
  useEffect(() => {
    if (!backend) return;
    let live = true;
    (async () => {
      const loaded = await backend.load();
      if (!live) return;
      const gate = decideGate({ saved: loaded.state, noyceUsed: loaded.noyceUsed, legacy: loaded.legacy, usable: loaded.usable });
      setState(loaded.state);
      setMode(gate.mode);
      if (gate.open) { setOpen(true); return; }
      const now = Date.now();
      if (gate.mode === 'unknown' || !noAgentsNudge({ usable: loaded.usable, nudgedAt: loaded.state?.nudgedAt ?? null, now })) return;
      const next: OnboardingState = { ...(loaded.state ?? freshState()), step: 'agents', closed: false, nudgedAt: now };
      setState(next);
      backend.save(next).catch(() => undefined);
      setMode((m) => (m === 'new' ? m : 'returning'));
      setOpen(true);
    })().catch(() => undefined);
    return () => { live = false; };
  }, [backend]);
  const update = useCallback((next: OnboardingState) => {
    setState(next);
    if (!backend) return;
    backend.save(next).then(() => setSaveError('')).catch((e) => setSaveError(`Noyce could not save your setup progress: ${reason(e, 'the desktop did not answer')}. Your choices still apply; setup may start from the beginning next time.`));
  }, [backend]);
  /** Opens setup again (Settings, or an item in the Home checklist), keeping earlier choices. */
  const start = useCallback((step: StepId = 'agents') => {
    setState((current) => {
      const next = { ...(current ?? freshState()), step, closed: false, finished: false };
      backend?.save(next).catch(() => undefined);
      return next;
    });
    setMode((m) => (m === 'new' ? m : 'returning'));
    setOpen(true);
  }, [backend]);
  return { state, mode, open, setOpen, update, start, saveError };
}

type Loaded<T> = { value: T | null; error: string; at: number };

const empty = <T,>(): Loaded<T> => ({ value: null, error: '', at: 0 });

/** The focusable elements inside `root`, for keeping Tab inside the dialog. */
function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])')]
    .filter((el) => el.offsetParent !== null || el === document.activeElement);
}

function StepMark({ state }: { state: string }) {
  if (state === 'done') return <span className="setup-mark ok" aria-hidden="true"><Icon name="check" size={14} /></span>;
  if (state === 'unknown') return <span className="setup-mark unknown" aria-hidden="true"><Icon name="info" size={14} /></span>;
  return <span className="setup-mark todo" aria-hidden="true" />;
}

/** One agent's live checks: state, the command that fixes a step, and what that command does. */
function AgentSteps({ provider, onChanged }: { provider: ProviderStatus; onChanged: () => void }) {
  return (
    <ul className="setup-steps">
      {setupSteps(provider).map((s) => {
        const waitsForInstall = afterInstallNote(provider, s);
        const action = waitsForInstall ? { kind: 'none' as const } : stepAction(s, provider.name);
        // A fix for a WSL distro is run in that distro's terminal.
        if (provider.distro && action.kind === 'command') action.what = action.what.replace(/in a terminal/g, `in a ${provider.distro} terminal`);
        const st = waitsForInstall ? { label: 'After install', tone: '' } : stepState(s);
        return (
          <li key={s.id} className="setup-step" data-step={s.id} data-state={waitsForInstall ? 'todo' : s.state}>
            <StepMark state={waitsForInstall ? 'todo' : s.state} />
            <div className="grow">
              <div className="setup-step-head"><span>{s.label}</span><span className={`status ${st.tone}`}>{st.label}</span></div>
              {(waitsForInstall || s.note) && <div className="set-desc">{waitsForInstall || s.note}</div>}
              {action.kind === 'command' && (
                <div className="setup-cmd">
                  <span className="setup-cmd-line"><code>{action.command}</code><CopyButton text={action.command} label={`Copy ${action.command}`} />
                    {s.id === 'installed' && <InstallButton agent={provider.provider} name={provider.name} command={action.command} kind={s.missing ? 'reinstall' : 'install'} distro={provider.distro} onChanged={onChanged} />}</span>
                  <span className="set-desc">{action.what}</span>
                </div>
              )}
              {action.kind === 'link' && (
                <div className="setup-cmd">
                  {/* External: a download page, which must open in the system browser. */}<a className="btn outline sm" data-external href={action.href} target="_blank" rel="noopener noreferrer" aria-label={`Download ${provider.name}, opens in your browser`}>Open download page <Icon name="external" size={13} /></a>
                  <span className="set-desc">{action.what}</span>
                </div>
              )}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

export function SetupWizard({ backend, source, state, onChange, onClose, onFinish, onOpenSettings, onMeetJake, saveError = '' }: {
  backend: OnboardingBackend;
  /** Why progress could not be saved, if it could not. */
  saveError?: string;
  source: Source;
  state: OnboardingState;
  onChange: (next: OnboardingState) => void;
  /** Closed before the end; progress is kept. */
  onClose: () => void;
  /** The end: open the message box with this agent (composer id) in this project, or Home when none is ready. */
  onFinish: (result: { agent: string | null; project: { folder: string; name: string } | null }) => void;
  /** Leaves setup for a Settings section; setup comes back when Settings closes. */
  onOpenSettings: (section: 'Account' | 'Agents') => void;
  /** The end, with Jake's introduction next. */
  onMeetJake: () => void;
}) {
  const dialog = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  // Agents are checked where chats will run: the chosen project's place, else where the most
  // recent projects live (a WSL distro), else this computer. Each place has its own results.
  // Where projects live, most recent first (null is this computer).
  const [projectAt, setProjectAt] = useState<(string | null)[] | null>(null);
  const [results, setResults] = useState<Record<string, Loaded<ProviderStatus[]>>>({});
  const [viewing, setViewing] = useState<string | null | undefined>(undefined);
  // Terminal agents found in each place (`''` for this computer, else the distro).
  const [terminal, setTerminal] = useState<Record<string, TerminalAgent[]>>({});
  const [checking, setChecking] = useState(false);
  const step = state.step;
  const stateRef = useRef(state);
  stateRef.current = state;
  const changeRef = useRef(onChange);
  changeRef.current = onChange;

  // Read again when history arrives: a fresh install reads WSL history after setup opens, and the
  // agents step then follows the projects there (unless the person picked a place themselves).
  const loadPlaces = useCallback(() => {
    backend.projectPlaces()
      .then((d) => setProjectAt((prev) => (prev && JSON.stringify(prev) === JSON.stringify(d) ? prev : d)))
      .catch(() => setProjectAt((prev) => prev ?? []));
  }, [backend]);
  useEffect(() => {
    loadPlaces();
    let last = 0;
    let timer = 0;
    const stop = backend.onProjectsMayChange(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => { last = Date.now(); loadPlaces(); }, Math.max(0, 3000 - (Date.now() - last)));
    });
    return () => { stop(); window.clearTimeout(timer); };
  }, [backend, loadPlaces]);
  // The chosen project's distro, as the desktop names it. Until it answers, nothing is checked
  // for that project, so agents found somewhere else are never selected for it.
  const projectFolder = state.project?.folder;
  const [placed, setPlaced] = useState<{ folder: string; distro: string | null } | null>(null);
  useEffect(() => {
    if (!projectFolder) return;
    let live = true;
    void backend.distroOf(projectFolder).catch(() => null).then((distro) => { if (live) setPlaced({ folder: projectFolder, distro }); });
    return () => { live = false; };
  }, [backend, projectFolder]);
  const resolving = Boolean(projectFolder) && placed?.folder !== projectFolder;
  const projectDistro = projectFolder && placed?.folder === projectFolder ? placed.distro : undefined;
  const runAt = projectDistro !== undefined ? projectDistro : projectAt?.[0] ?? null;
  const runAtRef = useRef(runAt);
  runAtRef.current = runAt;
  const places = [...new Set([null, ...(projectAt || []), runAt])];
  const shownAt = viewing !== undefined && places.includes(viewing) ? viewing : runAt;
  const placesKey = places.map((d) => d ?? '').join('|');

  const check = useCallback(async () => {
    if (projectAt === null || resolving) return;
    setChecking(true);
    const wanted = placesKey.split('|').map((d) => d || null);
    const found = await Promise.all(wanted.map((where) => backend.terminalAgents(where).catch(() => [] as TerminalAgent[])));
    const clis: Record<string, TerminalAgent[]> = Object.fromEntries(wanted.map((where, i) => [where ?? '', found[i]]));
    setTerminal(clis);
    await Promise.all(wanted.map(async (where) => {
      const key = where ?? '';
      try {
        const list = await backend.status(where);
        setResults((r) => ({ ...r, [key]: { value: list, error: '', at: Date.now() } }));
        const current = stateRef.current;
        // Installed agents start selected, until the person picks for themselves.
        const runKey = runAtRef.current ?? '';
        if (key === runKey && !current.picked) {
          const detected = detectedSelection(list, listedTerminalAgents(clis[key] ?? []));
          if (detected.join() !== current.selected.join()) changeRef.current({ ...current, selected: detected });
        }
      } catch (e) {
        const place = where ? ` in WSL: ${where}` : '';
        setResults((r) => ({ ...r, [key]: { value: r[key]?.value ?? null, error: `Noyce could not check your agents${place}: ${reason(e, 'the desktop did not answer')}. Check that Noyce is running, then select Check again.`, at: Date.now() } }));
      }
    }));
    setChecking(false);
  }, [backend, projectAt, placesKey, resolving]);

  useEffect(() => { void check(); }, [check]);
  const providers = results[shownAt ?? ''] ?? empty<ProviderStatus[]>();
  const runResults = results[runAt ?? ''] ?? empty<ProviderStatus[]>();
  // Commands run in the person's own terminal: look again every few seconds while they are on this step.
  useEffect(() => {
    if (step !== 'agents' || backend.demo) return;
    const timer = window.setInterval(() => { if (document.visibilityState === 'visible') { loadPlaces(); void check(); } }, 5000);
    return () => window.clearInterval(timer);
  }, [step, check, backend.demo, loadPlaces]);

  useEffect(() => { heading.current?.focus(); }, [step]);

  // Closing counts as today's reminder: the once-a-day nudge waits a day from now.
  const close = useCallback(() => { changeRef.current({ ...stateRef.current, closed: true, nudgedAt: Date.now() }); onClose(); }, [onClose]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || !dialog.current?.contains(document.activeElement)) return;
      // A folder browser opened from setup answers its own Escape.
      if (document.activeElement instanceof HTMLElement && document.activeElement.closest('.modal') !== dialog.current) return;
      e.preventDefault();
      close();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [close]);
  const trapTab = (e: ReactKeyboardEvent) => {
    if (e.key !== 'Tab' || !dialog.current) return;
    const list = focusables(dialog.current);
    if (!list.length) return;
    const first = list[0];
    const last = list[list.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  };

  const verdicts: Record<string, Verdict> = {};
  for (const p of providers.value || []) verdicts[p.provider] = verdict(p);
  // Terminal agents where the shown checks ran: this computer, or that WSL distro.
  const listed = listedTerminalAgents(terminal[shownAt ?? ''] ?? []);
  for (const t of listed) verdicts[`cli:${t.binary}`] = terminalVerdict(t);
  // The first chat runs where the project is, so readiness comes from that place's checks.
  const runVerdicts: Record<string, Verdict> = {};
  for (const p of runResults.value || []) runVerdicts[p.provider] = verdict(p);
  if (runAt === null) for (const t of listed) runVerdicts[`cli:${t.binary}`] = terminalVerdict(t);
  const firstAgent = firstChatAgent(state.selected, runVerdicts);
  const firstAgentName = firstAgent ? (runResults.value?.find((p) => p.provider === firstAgent)?.name ?? listed.find((t) => `cli:${t.binary}` === firstAgent)?.name ?? firstAgent) : null;

  const go = (next: StepId | null, skipped?: StepId) => {
    const marked = skipped ? [...new Set([...state.skipped, skipped])] : state.skipped.filter((s) => s !== step);
    if (next) { onChange({ ...state, step: next, skipped: marked }); return; }
    onChange({ ...state, skipped: marked, finished: true, closed: false });
    onFinish({ agent: firstAgent ? composerAgent(firstAgent) : null, project: state.project });
  };
  const toggle = (key: string, on: boolean) => {
    const selected = on ? [...state.selected, key] : state.selected.filter((k) => k !== key);
    onChange({ ...state, selected, picked: true });
  };
  const at = STEPS.findIndex((s) => s.id === step);
  const last = nextStep(step) === null;

  return (
    <div className="modal-backdrop setup-backdrop">
      <div className="modal setup" role="dialog" aria-modal="true" aria-labelledby="setup-title" aria-describedby="setup-step-title" ref={dialog} onKeyDown={trapTab}>
        <div className="setup-top" style={{ '--night': at / STEPS.length + .1 } as CSSProperties}>
          <i className="meet-dawn" aria-hidden="true" /><i className="meet-stars" aria-hidden="true" /><i className="meet-moon" aria-hidden="true" />
          <JakeFace mood={checking ? 'working' : last ? 'done' : 'watching'} size={52} follow />
          <h1 id="setup-title" className="setup-title">Set up Noyce</h1>
          <button type="button" className="icon-btn" onClick={close} aria-label="Close setup. Your progress is saved." title="Close. Your progress is saved."><Icon name="close" size={16} /></button>
        </div>
        <ol className="setup-progress" aria-label="Setup progress">
          {STEPS.map((s, i) => (
            <li key={s.id} aria-current={s.id === step ? 'step' : undefined} data-state={i < at ? (state.skipped.includes(s.id) ? 'skipped' : 'done') : s.id === step ? 'current' : 'todo'}>
              <span className="setup-progress-dot" aria-hidden="true">{i < at && !state.skipped.includes(s.id) ? <Icon name="check" size={12} /> : i + 1}</span>
              <span className="setup-progress-label">{s.label}</span>
              {i < at && <span className="sr-only">{state.skipped.includes(s.id) ? ', skipped' : ', visited'}</span>}
            </li>
          ))}
        </ol>
        <div className="setup-body" key={step}>
          {backend.demo && <p className="setup-demo" role="note"><Icon name="info" size={14} /><span>{DEMO_SETUP_NOTE}</span></p>}
          {step === 'agents' && (
            <section data-setup-step="agents" aria-labelledby="setup-step-title">
              <h2 id="setup-step-title" ref={heading} tabIndex={-1}>Which agents do you use?</h2>
              <p className="setup-lede" aria-live="polite">
                {shownAt ? `Noyce checked each agent in WSL: ${shownAt}${shownAt === runAt ? ', where your projects are' : ''}.` : 'Noyce checked each agent on this computer.'} Installed ones are already picked.
              </p>
              {places.length > 1 && (
                <div className="setup-where" role="radiogroup" aria-label="Where to check agents">
                  {places.map((where) => (
                    <label key={where ?? ''} className="setup-where-option">
                      <input type="radio" name="setup-where" checked={shownAt === where} onChange={() => setViewing(where)} />
                      <span>{locationLabel(where)}</span>
                    </label>
                  ))}
                </div>
              )}
              {providers.value === null && !providers.error && <p className="set-desc" role="status">Checking your agents...</p>}
              {providers.value && (
                <ul className="setup-agents" aria-label="Agents">
                  {providers.value.map((p) => {
                    const v = verdicts[p.provider];
                    const on = state.selected.includes(p.provider);
                    return (
                      <li key={p.provider} className="setup-agent" data-agent={p.provider} data-selected={on}>
                        <label className="setup-agent-head">
                          <input className="control-check" type="checkbox" checked={on} onChange={(e) => toggle(p.provider, e.target.checked)} />
                          <span className="grow setup-agent-name">{p.name}</span>
                          <span className={`status ${v.tone === 'ok' ? 'ok' : v.tone === 'warn' ? 'warn' : ''}`}>{v.label}</span>
                        </label>
                        {on && v.label === 'Ready'
                          ? <p className="set-desc setup-agent-sub">{p.account ? `Signed in as ${p.account}.` : 'Installed and signed in.'} Every step checked.</p>
                          : on && <AgentSteps provider={p} onChanged={() => void check()} />}
                      </li>
                    );
                  })}
                  {shownAt === null && listed.map((t) => {
                    const key = `cli:${t.binary}`;
                    const on = state.selected.includes(key);
                    return (
                      <li key={key} className="setup-agent" data-agent={key} data-selected={on}>
                        <label className="setup-agent-head">
                          <input className="control-check" type="checkbox" checked={on} onChange={(e) => toggle(key, e.target.checked)} />
                          <span className="grow setup-agent-name">{t.name} <span className="faint small-inline">terminal agent</span></span>
                          <span className="status">{verdicts[key].label}</span>
                        </label>
                        {on && <p className="set-desc setup-agent-note">Noyce checked that {t.binary} is installed. It cannot check sign-in for terminal agents, so finish that inside {t.name} if it asks.</p>}
                      </li>
                    );
                  })}
                </ul>
              )}
              <p className="set-desc setup-more">
                {listed.length === 0 && providers.value ? `No other terminal agents were found ${shownAt !== null ? `in WSL: ${shownAt}` : 'on this computer'}. ` : ''}
                Use another command-line agent? <button type="button" className="link-btn" onClick={() => onOpenSettings('Agents')}>Add it in Settings, Agents</button>.
              </p>
              <div className="setup-recheck">
                <button type="button" className="btn outline" onClick={() => void check()} disabled={checking}><Icon name="refresh" size={14} />{checking ? 'Checking...' : 'Check again'}</button>
                <span className="set-desc" role="status" aria-live="polite">
                  {backend.demo ? 'Sample results.' : providers.at && !providers.error ? 'Checked just now. Ran a command? Noyce looks again every few seconds.' : ''}
                </span>
              </div>
              {providers.error && <p className="error" role="alert">{providers.error}</p>}
            </section>
          )}
          {step === 'project' && <ProjectStep source={source} state={state} onChange={onChange} heading={heading} />}
          {step === 'phone' && <PhoneStep backend={backend} heading={heading} onSignIn={() => onOpenSettings('Account')} />}
          {last && (
            <div className="setup-jake">
              <span className="grow"><strong>One more: Jake</strong><span className="set-desc">Text him what is left to do. He has your agents do it, and tells you in the morning.</span></span>
              <button type="button" className="btn outline" onClick={() => { onChange({ ...state, finished: true, closed: false }); onMeetJake(); }}>Meet Jake</button>
            </div>
          )}
        </div>
        <div className="setup-foot">
          {saveError && <p className="error small" role="alert">{saveError}</p>}
          {last && (
            <p className="set-desc setup-finish-note" role="status">
              {firstAgent
                ? `Finishing opens the message box with ${firstAgentName}${state.project ? ` in ${state.project.name}` : ''}. Nothing is sent until you send it.`
                : runResults.value ? `No picked agent is ready to chat${runAt ? ` in WSL: ${runAt}` : ''} yet, so Home will list what is left.` : ''}
            </p>
          )}
          <div className="setup-actions">
            {previousStep(step) && <button type="button" className="btn" onClick={() => onChange({ ...state, step: previousStep(step)! })}>Back</button>}
            <span className="grow" />
            <button type="button" className="btn" onClick={() => go(nextStep(step), step)}>Skip</button>
            <button type="button" className="btn primary lg" data-setup-primary onClick={() => go(nextStep(step))}>
              {!last ? 'Continue' : firstAgent ? 'Start your first chat' : 'Finish'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function ProjectStep({ source, state, onChange, heading }: {
  source: Source;
  state: OnboardingState;
  onChange: (next: OnboardingState) => void;
  heading: RefObject<HTMLHeadingElement | null>;
}) {
  const [recent, setRecent] = useState<Project[] | null>(null);
  const [browsing, setBrowsing] = useState(false);
  const [error, setError] = useState('');
  const [trust, setTrust] = useState<{ level: TrustLevel | null; folder: string } | null>(null);
  const [trustError, setTrustError] = useState('');
  /** Skip all permissions is picked and not confirmed yet: nothing is saved until it is. */
  const [asksSkipAll, setAsksSkipAll] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(0);
  const chooseRef = useRef<HTMLButtonElement>(null);
  const nativePicker = source.kind === 'local' && typeof window !== 'undefined' && Boolean((window as unknown as { noyceDesktop?: { chooseWorkspace?: unknown } }).noyceDesktop?.chooseWorkspace);
  const project = state.project;

  useEffect(() => {
    // Folders on this computer and in WSL: setup's first chat and its trust question are local.
    source.projects().then((list) => setRecent(list.filter((p) => !p.archived && !isHiddenProject(p.name) && !isRemoteProject(p)).slice(0, 4))).catch(() => setRecent([]));
  }, [source]);

  const readTrust = useCallback(() => {
    setAsksSkipAll(false);
    if (!project) { setTrust(null); return; }
    setTrustError('');
    loadTrust(source, { folder: project.folder })
      .then((t) => setTrust({ level: t.level, folder: t.projectFolder || project.folder }))
      .catch((e) => { setTrust(null); setTrustError(`Noyce could not read this folder's trust level: ${reason(e, 'no answer')}. Check that Noyce is running, then try again.`); });
  }, [source, project]);
  useEffect(readTrust, [readTrust]);
  useEffect(() => {
    window.addEventListener(TRUST_CHANGED_EVENT, readTrust);
    return () => window.removeEventListener(TRUST_CHANGED_EVENT, readTrust);
  }, [readTrust]);

  /**
   * Saves a level the moment it is picked, with the same command the Project trust dialog uses.
   * Skip all permissions waits for "I understand the risk", as it does in that dialog.
   */
  const pickTrust = async (level: TrustLevel, understood = false) => {
    if (!project) return;
    const asks = level === 'skip_all' && !understood;
    setAsksSkipAll(asks);
    if (asks) return;
    setSaving(true);
    setTrustError('');
    try {
      const target = trust?.folder || project.folder;
      const saved = parseTrust(await source.command({ type: 'set_project_trust', folder: target, level }, 'project_trust', 8000));
      // Show what the desktop kept, not what was asked for.
      setTrust({ level: saved.level, folder: saved.projectFolder || target });
      setRunning(saved.running.length);
      if (saved.level !== level) setTrustError('The desktop did not keep that trust level. Try again.');
      window.dispatchEvent(new CustomEvent(TRUST_CHANGED_EVENT, { detail: { folder: target, level } }));
    } catch (e) {
      setTrustError(`Project trust was not saved: ${reason(e, 'no answer')}. Try again.`);
    } finally {
      setSaving(false);
    }
  };
  const picked = asksSkipAll ? 'skip_all' : trust?.level;
  const warning = TRUST_OPTIONS.find((option) => option.level === picked)?.warning;

  const use = (folder: string, name?: string) => { setError(''); onChange({ ...state, project: { folder, name: name || folderLabel(folder) } }); };
  const browse = () => {
    setError('');
    if (nativePicker) source.chooseFolder().then((path) => path && use(path)).catch((e: Error) => setError(`Could not open the folder picker: ${reason(e, 'no answer')}. Try again, or pick a recent folder.`));
    else setBrowsing(true);
  };

  return (
    <section data-setup-step="project" aria-labelledby="setup-step-title">
      <h2 id="setup-step-title" ref={heading} tabIndex={-1}>Pick your first project</h2>
      <p className="setup-lede">Choose the folder your first chat works in. Then choose how much agents may do there without asking.</p>
      {recent && recent.length > 0 && (
        <fieldset className="setup-folders">
          <legend className="set-desc">Recent folders</legend>
          {recent.map((p) => (
            <label key={p.folder} className="auto-choice setup-folder">
              <input type="radio" name="setup-folder" checked={project?.folder === p.folder} onChange={() => use(p.folder, p.name)} />
              <span><span className="auto-choice-title"><b>{p.name}</b></span><span className="auto-choice-desc ellipsis" title={p.folder}>{p.folder}</span></span>
            </label>
          ))}
        </fieldset>
      )}
      <div className="setup-row">
        <button type="button" className="btn outline" onClick={browse}><Icon name="folder" size={14} />{project ? 'Choose another folder' : 'Choose a folder'}</button>
        {project && !recent?.some((p) => p.folder === project.folder) && <span className="set-desc ellipsis" title={project.folder}>Picked: {project.folder}</span>}
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      {project && (
        <div className="setup-trust" aria-labelledby="setup-trust-title">
          <h3 id="setup-trust-title">How much may agents do in {project.name}?</h3>
          <div className="trust-options" role="radiogroup" aria-labelledby="setup-trust-title">
            {TRUST_OPTIONS.map((option) => (
              <label key={option.level} className="auto-choice">
                <input type="radio" name="setup-trust" value={option.level} checked={picked === option.level} disabled={saving || (trust === null && !trustError)} onChange={() => void pickTrust(option.level)} />
                <span>
                  <span className="auto-choice-title"><b>{option.title}</b>{option.recommended && <span className="auto-tag">Recommended</span>}</span>
                  <span className="auto-choice-desc">{option.description}</span>
                  {option.recommended && <span className="auto-choice-desc">{option.recommended}</span>}
                </span>
              </label>
            ))}
          </div>
          {warning && <p className="notice trust-warning" role="note"><Icon name="info" size={15} /><span className="grow">{warning}</span></p>}
          {asksSkipAll && (
            <label className="auto-choice">
              <input className="control-check" type="checkbox" checked={false} onChange={() => void pickTrust('skip_all', true)} />
              <span><b>I understand the risk</b><span className="auto-choice-desc">Skip all permission prompts and sandboxing for this repository.</span></span>
            </label>
          )}
          <p className="faint small setup-trust-note">{TRUST_AGENTS_NOTE}</p>
          <p className="set-desc" role="status">{saving ? 'Saving...' : trust === null ? '' : trust.level ? `Saved: ${trustTitle(trust.level)}.` : 'Not chosen yet. Agents ask until you choose.'}</p>
          {running > 0 && (
            <p className="set-desc">
              {running === 1 ? 'An agent already running here keeps its old mode until it restarts.' : `${running} agents already running here keep their old mode until they restart.`}{' '}
              <button type="button" ref={chooseRef} className="link-btn" onClick={() => setChoosing(true)}>More options</button>
            </p>
          )}
          {trustError && <p className="error" role="alert">{trustError} <button type="button" className="btn sm outline" onClick={readTrust}>Try again</button></p>}
        </div>
      )}
      {browsing && <FolderBrowser source={source} onClose={() => setBrowsing(false)} onPick={(path) => { use(path); setBrowsing(false); }} />}
      {choosing && project && (
        <ProjectTrustDialog source={source} folder={trust?.folder || project.folder} name={project.name} mode="change"
          onCancel={() => { setChoosing(false); chooseRef.current?.focus(); }}
          onDone={() => { setChoosing(false); readTrust(); chooseRef.current?.focus(); }} />
      )}
    </section>
  );
}

function PhoneStep({ backend, heading, onSignIn }: { backend: OnboardingBackend; heading: RefObject<HTMLHeadingElement | null>; onSignIn: () => void }) {
  const [notify, setNotify] = useState<Loaded<boolean>>(empty);
  const [phone, setPhone] = useState<Loaded<PhoneStatus>>(empty);
  const [busy, setBusy] = useState('');
  const [note, setNote] = useState('');
  const load = useCallback(() => {
    backend.notifications().then((on) => setNotify({ value: on, error: '', at: Date.now() }))
      .catch((e) => setNotify({ value: null, error: `Noyce could not read your notification settings: ${reason(e, 'no answer')}.`, at: Date.now() }));
    backend.phone().then((p) => setPhone({ value: p, error: '', at: Date.now() }))
      .catch((e) => setPhone({ value: null, error: `Noyce could not check your account and phone: ${reason(e, 'no answer')}.`, at: Date.now() }));
  }, [backend]);
  useEffect(load, [load]);
  useRefreshOnReturn(load);

  const act = async (what: string, fn: () => Promise<unknown>) => {
    setBusy(what);
    setNote('');
    try { await fn(); } catch (e) { setNote(reason(e, 'The desktop did not answer') + '.'); } finally { setBusy(''); load(); }
  };
  const p = phone.value;
  const rows: { id: string; done: boolean; title: string; desc: string; action?: ReactNode }[] = p ? [
    {
      id: 'account', done: p.signedIn, title: p.signedIn ? `Signed in${p.email ? ` as ${p.email}` : ''}` : 'Sign in to a Noyce account',
      desc: p.signedIn ? 'Your phone reaches this computer through this account.' : 'Your phone reaches this computer through your account. Signing in shares nothing by itself.',
      action: p.signedIn ? undefined : <button type="button" className="btn outline" onClick={onSignIn}>Sign in</button>,
    },
    {
      id: 'access', done: p.access, title: 'Let your phone use this computer',
      desc: p.access ? 'On for devices signed in to your account.' : 'When on, devices signed in to your account can open chats on this computer.',
      action: p.access ? undefined : <button type="button" className="btn outline" disabled={!p.signedIn || busy !== ''} onClick={() => void act('access', () => backend.enablePhoneAccess())}>{busy === 'access' ? 'Turning on...' : 'Turn on'}</button>,
    },
    {
      id: 'chats', done: p.shareAll !== null, title: PHONE_CHATS,
      desc: p.shareAll === null ? 'Which chats may your phone show? You can change this later in Settings.' : phoneChatsText(p.shareAll),
      action: p.shareAll === null && p.access ? (
        <>
          <button type="button" className="btn outline" disabled={busy !== ''} onClick={() => void act('chats', () => backend.showChats(true))}>All my chats</button>
          <button type="button" className="btn outline" disabled={busy !== ''} onClick={() => void act('chats', () => backend.showChats(false))}>Only ones I pick</button>
        </>
      ) : undefined,
    },
    {
      id: 'device', done: p.devices > 0, title: 'Sign in on your phone',
      desc: p.devices > 0 ? `${p.devices} ${p.devices === 1 ? 'device is' : 'devices are'} signed in to your account.` : 'On your phone, open noyce.dev or the Noyce app and sign in with the same account.',
    },
  ] : [];

  return (
    <section data-setup-step="phone" aria-labelledby="setup-step-title">
      <h2 id="setup-step-title" ref={heading} tabIndex={-1}>Phone and notifications</h2>
      <p className="setup-lede">Optional. Get an alert when an agent needs you, and answer it from your phone.</p>
      <h3 className="setup-sub">Notifications on this computer</h3>
      <ul className="setup-steps">
        <li className="setup-step" data-step="notifications" data-state={notify.value ? 'done' : 'todo'}>
          <StepMark state={notify.value ? 'done' : 'todo'} />
          <div className="grow">
            <div className="setup-step-head"><span>Alert me when an agent needs me</span><span className={`status ${notify.value ? 'ok' : ''}`}>{notify.value === null ? (notify.error ? 'Not checked' : 'Checking...') : notify.value ? 'On' : 'Off'}</span></div>
            <div className="set-desc">{notify.value ? 'Your system can still silence alerts in its own settings; Noyce cannot check that.' : 'Approvals and questions from agents show as alerts on this computer.'}</div>
            {notify.error && <p className="error small" role="alert">{notify.error} <button type="button" className="btn sm outline" onClick={load}>Try again</button></p>}
          </div>
          {notify.value === false && <button type="button" className="btn outline" disabled={busy !== ''} onClick={() => void act('notify', async () => { if (!(await backend.enableNotifications())) throw new Error('The desktop did not keep the change. Try again from Settings, Notifications'); })}>{busy === 'notify' ? 'Turning on...' : 'Turn on'}</button>}
        </li>
      </ul>
      <h3 className="setup-sub">Your phone</h3>
      {phone.value === null && !phone.error && <p className="set-desc" role="status">Checking your account...</p>}
      {phone.error && <p className="error" role="alert">{phone.error} <button type="button" className="btn sm outline" onClick={load}>Try again</button></p>}
      {p && (
        <ol className="setup-steps">
          {rows.map((row) => (
            <li key={row.id} className="setup-step" data-step={row.id} data-state={row.done ? 'done' : 'todo'}>
              <StepMark state={row.done ? 'done' : 'todo'} />
              <div className="grow">
                <div className="setup-step-head"><span>{row.title}</span>{(row.done || !row.action) && <span className={`status ${row.done ? 'ok' : ''}`}>{row.done ? 'Done' : 'Not yet'}</span>}</div>
                <div className="set-desc">{row.desc}</div>
              </div>
              {row.action}
            </li>
          ))}
        </ol>
      )}
      <div className="setup-recheck">
        <button type="button" className="btn outline" onClick={load}><Icon name="refresh" size={14} />Check again</button>
        <span className="set-desc" role="status" aria-live="polite">{phoneDone(p) ? 'Your phone is set up.' : backend.demo ? 'Sample results.' : ''}</span>
      </div>
      {note && <p className="error" role="alert">{note}</p>}
    </section>
  );
}

/** Home's small list of what setup still lacks. Built from live checks, so items clear themselves. */
export function SetupChecklist({ backend, mode, state, chats, onUpdate, onOpen }: {
  backend: OnboardingBackend;
  mode: GateMode;
  state: OnboardingState | null;
  chats: { agent: string }[] | null;
  onUpdate: (next: OnboardingState) => void;
  onOpen: (step: StepId) => void;
}) {
  const [items, setItems] = useState<ChecklistItem[] | null>(null);
  // After Hide or the folded line is used, focus follows to what replaced it.
  const moveFocus = useRef<'line' | 'hide' | null>(null);
  const lineRef = useRef<HTMLButtonElement>(null);
  const hideRef = useRef<HTMLButtonElement>(null);
  const collapsed = Boolean(state?.checklistCollapsed);
  useEffect(() => {
    const target = moveFocus.current === 'line' ? lineRef.current : moveFocus.current === 'hide' ? hideRef.current : null;
    moveFocus.current = null;
    target?.focus();
  }, [collapsed]);
  const refresh = useCallback(() => {
    if (mode === 'unknown' || !chats) return;
    const usedAgents = [...new Set(chats.map((c) => agentKeyOf(c.agent)).filter((k): k is string => Boolean(k)))];
    const existing = mode === 'existing';
    // Agents are checked where chats run: the chosen project's place, else where projects live.
    const providers = (state?.project ? backend.distroOf(state.project.folder) : backend.projectPlaces().then((places) => places[0] ?? null, () => null))
      .then((distro) => backend.status(distro))
      .catch(() => null);
    Promise.all([
      providers,
      backend.load().then((loaded) => loaded.usable).catch(() => null),
      existing ? Promise.resolve(null) : backend.trustChosen().catch(() => null),
      existing ? Promise.resolve(null) : backend.notifications().catch(() => null),
      existing ? Promise.resolve(null) : backend.phone().catch(() => null),
    ]).then(([list, usable, trustChosen, notificationsOn, phone]) => {
      setItems(checklistItems({ mode, state, providers: list, trustChosen, usedAgents, notificationsOn, phone, usable }));
    });
  }, [backend, mode, state, chats]);
  useEffect(refresh, [refresh]);
  useRefreshOnReturn(refresh);
  // Shown until every item is done or set aside with Not now; Hide only folds it into one line.
  if (!items || items.length === 0) return null;
  const base = state ?? { ...freshState(), finished: true, closed: true };
  const setCollapsed = (next: boolean) => { moveFocus.current = next ? 'line' : 'hide'; onUpdate({ ...base, checklistCollapsed: next }); };
  if (collapsed) {
    return (
      <section className="setup-checklist-line-wrap" aria-label="Finish setting up">
        <button type="button" ref={lineRef} className="setup-checklist-line" aria-expanded="false" onClick={() => setCollapsed(false)}>
          Finish setting up · {items.length} left
        </button>
      </section>
    );
  }
  return (
    <section className="setup-checklist" aria-labelledby="setup-checklist-title">
      <div className="setup-checklist-head">
        <h2 id="setup-checklist-title">Finish setting up</h2>
        <span className="faint small-inline">{items.length} left</span>
        <span className="grow" />
        <button type="button" ref={hideRef} className="btn sm" aria-expanded="true" onClick={() => setCollapsed(true)}>Hide</button>
      </div>
      <ul>
        {items.map((item) => (
          <li key={item.id} data-item={item.id}>
            <span className="setup-mark todo" aria-hidden="true" />
            <span className="grow"><b>{item.title}</b><span className="set-desc">{item.detail}</span></span>
            <button type="button" className="btn sm outline" onClick={() => onOpen(item.step)}>Set up<span className="sr-only">: {item.title}</span></button>
            <button type="button" className="icon-btn" aria-label={`Not now: ${item.title}`} title="Not now" onClick={() => onUpdate({ ...base, dismissed: [...base.dismissed, item.id] })}><Icon name="close" size={14} /></button>
          </li>
        ))}
      </ul>
    </section>
  );
}
