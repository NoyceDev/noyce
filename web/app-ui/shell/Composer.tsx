// The message box. The agent picker shows every provider's limits where you choose.
// Attach files, "/" for quick actions, "@" to mention a file, and send later all live here,
// and behave the same on desktop, web and phone because they go through the Source.
import { Select, SelectOption } from '../ui/Select';
import { validateAttachmentFiles } from './sources';
import { useEffect, useRef, useState } from 'react';
import { limitsForOrigin, noLimitsText, originName, originOfDistro } from '../data/limits-origin';
import type { Model, Project, ProviderLimits, ProviderProfile, Source } from '../data/source';
import { leftTone, when, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { SkRows } from '../ui/Skeleton';
import { useConnectionRevision } from '../ui/live';

function effortLabel(value: string): string {
  return ({ low: 'Light', xhigh: 'Extra high' } as Record<string, string>)[value]
    ?? value[0].toUpperCase() + value.slice(1);
}

function matchModelWindow(p: ProviderLimits, model?: string | null) {
  if (!model || !p.windows.length) return p.headline;
  const tokens = model.toLowerCase().split(/[^a-z0-9]+/).filter((t) => t.length >= 3);
  return p.windows.find((w) => {
    const label = w.label.toLowerCase();
    return tokens.some((t) => label.includes(t));
  }) ?? p.headline;
}

function leftText(p: ProviderLimits, model?: string | null): string | null {
  const pct = matchModelWindow(p, model)?.leftPct;
  return pct == null ? p.note : `${Math.round(pct)}% left`;
}

function AttachmentThumb({ file }: { file: File }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!file.type.startsWith('image/')) return;
    const objectUrl = URL.createObjectURL(file);
    setUrl(objectUrl);
    return () => URL.revokeObjectURL(objectUrl);
  }, [file]);
  if (url) return <img src={url} alt="" className="attach-thumb" />;
  return <Icon name="file" size={14} />;
}

/** Where a new chat runs: this computer, or a WSL distribution on it. */
export interface Target { distro: string | null; label: string }

export interface SendOptions { files: File[]; dueAt?: number; effort?: string; profileId?: string; signal?: AbortSignal }

type QuickAction = { id: string; label: string; prompt: string };

// Unsent text per chat. It outlives the box, so a list refresh that rebuilds the chat never loses a draft.
const drafts = new Map<string, string>();

export function Composer({ source, limits, agent, model = null, onAgent, project, placeholder, onSend, onPreviewFile, running = false, onStop, chips = true, projects = [], onProject, onBrowse, busy = false, sendBlocked = false, mention, target, onTarget, canSchedule = false, effortOnLaunch = false, effortChat, draftKey = 'new', origin }: {
  source: Source;
  limits: ProviderLimits[] | null;
  agent: string;
  /** The chosen model id; null means the agent's default. */
  model?: string | null;
  onAgent: (provider: string, model: string | null) => void;
  project: string | null;
  placeholder: string;
  onSend: (text: string, options: SendOptions) => void | Promise<boolean>;
  onPreviewFile?: (file: File) => void;
  running?: boolean;
  onStop?: () => void;
  /** Where a new chat runs; hidden inside an existing chat. */
  chips?: boolean;
  projects?: Project[];
  onProject?: (p: Project) => void;
  /** Opens the folder browser. */
  onBrowse?: () => void;
  busy?: boolean;
  sendBlocked?: boolean;
  /** Lists files to mention for a query; absent where there is no folder yet. */
  mention?: (query: string) => Promise<string[]>;
  target?: Target;
  /** Quota origin the chat runs in; defaults to the picked target. */
  origin?: string;
  onTarget?: (t: Target) => void;
  canSchedule?: boolean;
  effortOnLaunch?: boolean;
  effortChat?: string;
  /** Which chat the unsent text belongs to. */
  draftKey?: string;
}) {
  const [text, setTextState] = useState(() => drafts.get(draftKey) ?? '');
  const [sending, setSending] = useState(false);
  const setText = (value: string) => {
    if (value) drafts.set(draftKey, value); else drafts.delete(draftKey);
    setTextState(value);
  };
  // A restored draft goes in once, by hand. React 19 re-sets a textarea's default value on every render
  // when it is given one (value or defaultValue), replacing the text inside the box on every key.
  useEffect(() => {
    const el = area.current;
    if (el && text && !el.value) el.value = text;
  }, []);
  const [files, setFiles] = useState<File[]>([]);
  const [fileError, setFileError] = useState('');
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const [menu, setMenu] = useState<'agent' | 'folder' | 'target' | 'later' | 'effort' | 'profile' | 'dictate' | null>(null);
  const [dictModel, setDictModel] = useState('whisper-tiny-en');
  const [dictRecording, setDictRecording] = useState(false);
  const [dictDraft, setDictDraft] = useState('');
  const [dictError, setDictError] = useState('');
  const [usage, setUsage] = useState(false);
  const [actions, setActions] = useState<QuickAction[] | null>(null);
  const [mentions, setMentions] = useState<string[]>([]);
  const [distros, setDistros] = useState<{ name: string; label: string }[] | null>(null);
  const [later, setLater] = useState('');
  const [models, setModels] = useState<Model[]>([]);
  const [modelsError, setModelsError] = useState('');
  const [genericClis, setGenericClis] = useState<{ id: string; label: string; binary: string; installed: boolean }[]>([]);
  const [profiles, setProfiles] = useState<ProviderProfile[]>([]);
  const [profileId, setProfileId] = useState<string | undefined>(undefined);
  const [profileLabel, setProfileLabel] = useState('');
  const [profileRoot, setProfileRoot] = useState('');
  const [profileError, setProfileError] = useState('');
  const [profileSaving, setProfileSaving] = useState(false);
  const profileTrigger = useRef<HTMLButtonElement>(null);
  const [effortChoice, setEffortChoice] = useState<{ agent: string; model: string; value: string }>();
  const [effortError, setEffortError] = useState('');
  const [effortSaving, setEffortSaving] = useState(false);
  const effortTrigger = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const runOrigin = origin ?? originOfDistro(target?.distro);
  const runWhere = target?.label || originName(runOrigin);
  const agentCard = limits?.find((p) => p.provider === agent) || null;
  const current = limitsForOrigin(limits, agent, runOrigin);
  const currentLeft = current ? leftText(current, model) : agentCard ? noLimitsText(agentCard.name, runWhere) : null;
  // One agent row per provider; extra accounts show only in the limits popover.
  const agentCards = (limits || []).filter((p, i, all) => all.findIndex((q) => q.provider === p.provider) === i);
  const currentModel = models.find((m) => m.agent === agent && m.id === model) || null;
  const connectionRevision = useConnectionRevision(source.connection);
  const connected = !source.connection || source.connection.state === 'ready';

  const levels = effortOnLaunch || effortChat ? currentModel?.reasoningEffort?.levels ?? [] : [];
  const effort = effortChoice && effortChoice.agent === agent && effortChoice.model === model &&
    levels.includes(effortChoice.value) ? effortChoice.value : undefined;

  useEffect(() => {
    setEffortChoice(undefined);
    setEffortError('');
  }, [source, agent, model, effortOnLaunch, effortChat]);

  useEffect(() => {
    if (!connected || !effortChat || !model) return;
    let current = true;
    source.command({ type: 'chat_effort', session_id: effortChat, agent, model }, 'chat_effort_ack')
      .then((reply) => {
        if (current && typeof reply.effort === 'string') setEffortChoice({ agent, model, value: reply.effort });
      })
      .catch(() => undefined);
    return () => { current = false; };
  }, [source, agent, model, effortOnLaunch, effortChat, connectionRevision]);

  const chooseEffort = async (value: string) => {
    if (!model) return;
    setEffortError('');
    if (!effortChat) { setEffortChoice(value ? { agent, model, value } : undefined); return; }
    setEffortSaving(true);
    try {
      const reply = await source.command(
        { type: 'chat_effort', session_id: effortChat, agent, model, effort: value || null },
        'chat_effort_ack',
      );
      setEffortChoice(typeof reply.effort === 'string' ? { agent, model, value: reply.effort } : undefined);
    } catch (cause) {
      setEffortError(cause instanceof Error ? cause.message : 'Could not save thinking effort.');
    } finally {
      setEffortSaving(false);
    }
  };

  useEffect(() => {
    setModelsError('');
    if (!connected) return;
    let active = true;
    source.models().then((models) => { if (active) setModels(models); })
      .catch((error: Error) => { if (active) setModelsError(`Could not load the model list: ${reason(error, 'no answer')}. The agent's default model is used.`); });
    return () => { active = false; };
  }, [source, connectionRevision]);
  useEffect(() => {
    if (!connected) return;
    let active = true;
    source.command({ type: 'generic_clis' }, 'generic_clis', 5000)
      .then((reply) => {
        if (active && Array.isArray(reply.specs)) {
          setGenericClis((reply.specs as { id: string; label: string; binary: string; installed: boolean }[]).filter((s) => s.installed));
        }
      })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, connectionRevision]);
  useEffect(() => {
    if (!connected || !chips) return;
    let active = true;
    source.command({ type: 'profiles' }, 'profiles', 5000)
      .then((reply) => {
        if (active && Array.isArray(reply.profiles)) setProfiles(reply.profiles as ProviderProfile[]);
      })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, chips, connectionRevision]);

  const agentProfiles = profiles.filter((p) => p.agent === agent);
  const selectedProfile = agentProfiles.find((p) => p.id === profileId);

  const saveProfile = async (): Promise<boolean> => {
    setProfileError('');
    setProfileSaving(true);
    try {
      const reply = await source.command({
        type: 'save_profile',
        label: profileLabel.trim(),
        agent,
        config_root: profileRoot.trim(),
      }, 'save_profile_ack', 5000);
      const saved = reply.profile as ProviderProfile | undefined;
      if (saved) {
        setProfiles((prev) => [...prev.filter((p) => p.id !== saved.id), saved]);
        setProfileId(saved.id);
        setProfileLabel('');
        setProfileRoot('');
      }
      return true;
    } catch (cause) {
      setProfileError(cause instanceof Error ? cause.message : 'Could not save profile.');
      return false;
    } finally {
      setProfileSaving(false);
    }
  };

  const removeProfile = async (id: string): Promise<boolean> => {
    setProfileError('');
    try {
      await source.command({ type: 'delete_profile', id }, 'delete_profile_ack', 5000);
      setProfiles((prev) => prev.filter((p) => p.id !== id));
      if (profileId === id) setProfileId(undefined);
      return true;
    } catch (cause) {
      setProfileError(cause instanceof Error ? cause.message : 'Could not delete profile.');
      return false;
    }
  };

  useEffect(() => {
    if (!menu) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) {
        if (menu === 'effort' && e instanceof KeyboardEvent) effortTrigger.current?.focus();
        if (menu === 'profile' && e instanceof KeyboardEvent) profileTrigger.current?.focus();
        setMenu(null);
        setUsage(false);
      }
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', close);
    };
  }, [menu]);

  // The box is uncontrolled: the page never writes into it while you type. Android keyboards lose
  // their caret when a focused box is rewritten, and each new letter then lands in front of the
  // last ("hey" arrives as "yeh"). Only a deliberate
  // change, such as sending or picking a quick action, writes the box, and leaves the caret at the end.
  const put = (value: string) => {
    const el = area.current;
    if (el) { el.value = value; el.setSelectionRange(value.length, value.length); }
    setText(value);
  };

  // Grow with the text up to the CSS max height.
  useEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);

  // "/" at the start lists quick actions; "@word" at the end lists files.
  const slash = /^\/(\S*)$/.exec(text);
  const at = /(?:^|\s)@([^\s@]*)$/.exec(text);
  useEffect(() => {
    if (slash && actions === null) {
      source.command({ type: 'quick_actions', action: 'get' }, 'quick_actions').then((r) => setActions((r.actions as QuickAction[]) || [])).catch(() => setActions([]));
    }
  }, [slash, actions, source]);
  const query = at?.[1] ?? null;
  useEffect(() => {
    if (query === null || !mention) { setMentions([]); return; }
    let live = true;
    mention(query).then((list) => live && setMentions(list.slice(0, 30))).catch(() => live && setMentions([]));
    return () => { live = false; };
  }, [query, mention]);
  const shownActions = slash ? (actions || []).filter((a) => a.label.toLowerCase().includes(slash[1].toLowerCase())) : [];

  useEffect(() => {
    if (menu === 'target' && distros === null) {
      source.command({ type: 'wsl_distros' }, 'wsl_distros').then((r) => setDistros((r.distros as { name: string; label: string }[]) || [])).catch(() => setDistros([]));
    }
  }, [menu, distros, source]);

  const addFiles = (incoming: File[]) => {
    if (incoming.length === 0) return;
    const { accepted, errors } = validateAttachmentFiles(files, incoming);
    setFileError(errors.join(' '));
    if (accepted.length > 0) setFiles((prev) => [...prev, ...accepted]);
  };

  const send = async (dueAt?: number) => {
    if (busy || sending || (sendBlocked && !dueAt)) return;
    const value = text.trim();
    if (!value && files.length === 0) return;
    setMenu(null);
    setFileError('');
    const controller = new AbortController();
    abortRef.current = controller;
    const result = onSend(value, { files, dueAt, effort: effortOnLaunch ? effort : undefined, profileId: selectedProfile?.id, signal: controller.signal });
    if (result) {
      setSending(true);
      try {
        if (!(await result)) return;
      } finally {
        abortRef.current = null;
        setSending(false);
      }
    } else {
      abortRef.current = null;
    }
    if ((drafts.get(draftKey) ?? '') === text) put('');
    setFiles((current) => current.filter((file) => !files.includes(file)));
  };

  const menuStyle = { left: 0, bottom: 'calc(100% + 8px)' } as const;

  return (
    <div ref={box} style={{ position: 'relative' }}>
      {menu !== null && <div className="menu-backdrop" aria-hidden="true" onPointerDown={() => { setMenu(null); setUsage(false); }} />}
      {menu === 'agent' && (
        <div className="menu agent-menu" role="menu" aria-label="Agent" style={{ ...menuStyle, width: 360 }}>
          <div className="label menu-head"><span className="grow">Agent</span><button type="button" className="menu-close" aria-label="Close menu" onClick={() => { setMenu(null); setUsage(false); }}><Icon name="close" size={16} /></button></div>
          {agentCards.map((card) => {
            const p = limitsForOrigin(limits, card.provider, runOrigin);
            const sub = p ? leftText(p) : noLimitsText(card.name, runWhere);
            return (
            <button key={card.provider} type="button" role="menuitemradio" aria-checked={card.provider === agent} className="menu-item" data-active={card.provider === agent} onClick={() => { onAgent(card.provider, null); if (card.provider === agent) setMenu(null); setUsage(false); }}>
              <span className="grow">{card.name}{p?.plan && <span className="sub"> {p.plan}</span>}</span>
              {sub && <span className={`sub left ${leftTone(p?.headline?.leftPct ?? null)}`}>{sub}</span>}
              <span style={{ width: 16, color: 'var(--accent)' }}>{card.provider === agent && !model && <Icon name="check" />}</span>
            </button>
            );
          }).flatMap((row, i) => {
            const p = agentCards[i];
            if (p.provider !== agent) return [row];
            const list = models.filter((m) => m.agent === agent);
            return [row, list.length > 0 && <div key={`${p.provider}:models`} className="model-list" role="group" aria-label={`${p.name} models`}>{list.map((m) => (
              <button key={`${p.provider}:${m.id}`} type="button" role="menuitemradio" aria-checked={m.id === model} className="menu-item model-item" data-active={m.id === model} onClick={() => { onAgent(p.provider, m.id); setMenu(null); setUsage(false); }}>
                <span className="grow ellipsis">{m.name}</span>
                <span style={{ width: 16, color: 'var(--accent)' }}>{m.id === model && <Icon name="check" />}</span>
              </button>
            ))}</div>];
          })}
          {genericClis.length > 0 && (
            <>
              <hr />
              <div className="label">Generic CLIs (raw terminal)</div>
              {genericClis.map((g) => {
                const agentId = g.id === 'opencode' ? 'opencode' : `generic-cli:${g.binary}`;
                const picked = agent === agentId;
                return (
                  <button key={g.id} type="button" role="menuitemradio" aria-checked={picked} className="menu-item" data-active={picked}
                    onClick={() => { onAgent(agentId, null); setMenu(null); setUsage(false); }}>
                    <span className="grow ellipsis">{g.label}</span>
                    <span style={{ width: 16, color: 'var(--accent)' }}>{picked && <Icon name="check" />}</span>
                  </button>
                );
              })}
            </>
          )}
          <hr />
          <button type="button" className="menu-item" data-active={usage} aria-expanded={usage} onClick={() => setUsage(true)} onPointerEnter={(e) => { if (e.pointerType === 'mouse') setUsage(true); }}>
            <span className="grow">Limits for every agent</span>
            <Icon name="chevronRight" size={14} />
          </button>
          {usage && (
            <div className="menu submenu limits-pop" aria-label="Limits" style={{ left: 'calc(100% + 8px)', bottom: 0, width: 340 }}>
              {(limits || []).map((p) => (
                <div key={`${p.provider}:${p.account ?? ''}`} className="lp-agent">
                  <div className="lp-name">{p.name}{p.account && <span className="faint"> {p.account}</span>}{p.plan && <span className="faint"> {p.plan}</span>}</div>
                  {p.windows.length === 0 && <div className="lp-none">{p.note || 'No limits reported yet.'}</div>}
                  {p.windows.map((w, i) => (
                    <div key={i} className="lp-row">
                      <span className="lp-label ellipsis" title={w.label}>{w.label}</span>
                      <span className="meter lp-meter" aria-hidden="true">{w.leftPct != null && <span className={leftTone(w.leftPct)} style={{ width: `${Math.max(0, Math.min(100, w.leftPct))}%` }} />}</span>
                      <span className={`lp-pct ${leftTone(w.leftPct)}`}>{w.leftPct == null ? '-' : `${Math.round(w.leftPct)}%`}</span>
                      {(w.runsOutAt || w.resetsAt) && <span className="lp-when">{w.runsOutAt ? `Runs out ~${when(w.runsOutAt)}` : `Resets ${when(w.resetsAt)}`}</span>}
                    </div>
                  ))}
                </div>
              ))}
              <div className="foot">Run-out times are estimates at your current pace.</div>
            </div>
          )}
        </div>
      )}

      {menu === 'folder' && (
        <div className="menu" role="menu" aria-label="Folder" style={{ ...menuStyle, width: 320, maxHeight: 360, overflowY: 'auto' }}>
          <div className="label">Run in</div>
          {projects.length === 0 && <div className="foot">No recent project folders.</div>}
          {projects.map((p) => (
            <button key={p.folder} type="button" role="menuitemradio" aria-checked={p.folder === project} className="menu-item" data-active={p.folder === project} title={p.folder} onClick={() => { onProject?.(p); setMenu(null); }}>
              <Icon name="folder" /><span className="grow ellipsis">{p.name}</span>
            </button>
          ))}
          {onBrowse && (
            <>
              <hr />
              <button type="button" className="menu-item" onClick={() => { setMenu(null); onBrowse(); }}><span className="grow">Browse folders...</span></button>
            </>
          )}
        </div>
      )}

      {menu === 'target' && (
        <div className="menu" role="menu" aria-label="Runs on" style={{ ...menuStyle, width: 280 }}>
          <div className="label">Runs on</div>
          <button type="button" role="menuitemradio" aria-checked={!target?.distro} className="menu-item" data-active={!target?.distro} onClick={() => { onTarget?.({ distro: null, label: 'This computer' }); setMenu(null); }}>
            <Icon name="computer" /><span className="grow">This computer</span>
          </button>
          {distros === null && <SkRows n={2} icon={false} />}
          {distros?.map((d) => (
            <button key={d.name} type="button" role="menuitemradio" aria-checked={target?.distro === d.name} className="menu-item" data-active={target?.distro === d.name} onClick={() => { onTarget?.({ distro: d.name, label: d.label }); setMenu(null); }}>
              <Icon name="terminal" /><span className="grow">{d.label}</span>
            </button>
          ))}
          {distros?.length === 0 && <div className="foot">No WSL distributions on this computer.</div>}
        </div>
      )}

      {menu === 'later' && (
        <form className="menu" aria-label="Send later" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)', width: 280, padding: 12 }} onSubmit={(e) => { e.preventDefault(); const t = Date.parse(later); if (t > Date.now()) send(Math.floor(t / 1000)); }}>
          <div className="label menu-head" style={{ padding: 0 }}><span className="grow">Send later</span><button type="button" className="menu-close" aria-label="Close menu" onClick={() => setMenu(null)}><Icon name="close" size={16} /></button></div>
          <label htmlFor="send-later" className="label" style={{ padding: 0 }}>Send at</label>
          <input id="send-later" type="datetime-local" value={later} onChange={(e) => setLater(e.target.value)} style={{ width: '100%', margin: '8px 0' }} />
          <button type="submit" className="btn primary" style={{ width: '100%' }} disabled={!text.trim() || !(Date.parse(later) > Date.now())}>Schedule message</button>
        </form>
      )}

      {(shownActions.length > 0 || (slash && actions?.length === 0)) && (
        <div className="menu" role="listbox" aria-label="Quick actions" style={{ ...menuStyle, width: 340 }}>
          <div className="label">Quick actions</div>
          {shownActions.map((a) => (
            <button key={a.id} type="button" role="option" aria-selected="false" className="menu-item" onClick={() => { put(a.prompt); area.current?.focus(); }}>
              <span className="grow ellipsis">{a.label}</span>
            </button>
          ))}
          {actions?.length === 0 && <div className="foot">No quick actions yet. Add them in Settings.</div>}
        </div>
      )}
      {mentions.length > 0 && at && (
        <div className="menu mention-menu" role="listbox" aria-label="Files" style={{ ...menuStyle, width: 360 }}>
          <div className="label">Files</div>
          {mentions.map((path) => (
            <button key={path} type="button" role="option" aria-selected="false" className="menu-item" onClick={() => { put(text.slice(0, text.length - (at[1].length + 1)) + (path.endsWith('/') ? `@${path}` : `@${path} `)); area.current?.focus(); }}>
              <Icon name={path.endsWith('/') ? 'folder' : 'file'} size={14} /><span className="grow ellipsis">{path}</span>{path.endsWith('/') && <Icon name="chevronRight" size={13} />}
            </button>
          ))}
        </div>
      )}

      <div
        className="composer"
        data-dragging={dragging ? 'true' : undefined}
        onDragEnter={(e) => {
          if (!e.dataTransfer.types.includes('Files')) return;
          e.preventDefault();
          dragDepth.current += 1;
          setDragging(true);
        }}
        onDragOver={(e) => {
          if (!e.dataTransfer.types.includes('Files')) return;
          e.preventDefault();
          e.dataTransfer.dropEffect = 'copy';
        }}
        onDragLeave={() => {
          if (dragDepth.current <= 0) return;
          dragDepth.current -= 1;
          if (dragDepth.current === 0) setDragging(false);
        }}
        onDrop={(e) => {
          e.preventDefault();
          dragDepth.current = 0;
          setDragging(false);
          addFiles(Array.from(e.dataTransfer.files || []));
        }}
      >
        {dragging && <div className="composer-drop" aria-hidden="true">Drop files to attach</div>}
        {chips && (
          <div className="chips">
            <button type="button" className="chip" aria-haspopup="menu" aria-expanded={menu === 'target'} onClick={() => setMenu(menu === 'target' ? null : 'target')}><Icon name={target?.distro ? 'terminal' : 'computer'} size={15} /><span className="ellipsis">{target?.label || 'This computer'}</span><Icon name="chevronDown" size={13} /></button>
            <button type="button" className="chip" aria-haspopup="menu" aria-expanded={menu === 'folder'} onClick={() => setMenu(menu === 'folder' ? null : 'folder')}><Icon name="folder" size={15} /><span className="ellipsis">{projects.find((p) => p.folder === project)?.name || (project ? project.split(/[\\/]/).filter(Boolean).pop() : 'Choose a folder')}</span><Icon name="chevronDown" size={13} /></button>
          </div>
        )}
        {files.length > 0 && (
          <ul className="attachments" aria-label="Attached files">
            {files.map((f, i) => (
              <li key={`${f.name}-${f.size}-${i}`} className="attachment">
                {onPreviewFile ? (
                  <button type="button" className="attach-preview" aria-label={`Preview ${f.name}`} onClick={() => onPreviewFile(f)}>
                    <AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span>
                  </button>
                ) : (
                  <><AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span></>
                )}
                <button type="button" className="icon-btn" aria-label={`Remove ${f.name}`} onClick={() => { setFiles(files.filter((_, j) => j !== i)); setFileError(''); }}><Icon name="close" size={13} /></button>
              </li>
            ))}
          </ul>
        )}
        {fileError && <p className="composer-file-error error" role="alert">{fileError}</p>}
        {modelsError && <p className="composer-file-error error" role="alert">{modelsError}</p>}
        <label htmlFor="composer-input" className="sr">Message</label>
        <textarea
          id="composer-input"
          ref={area}
          rows={1}
          placeholder={placeholder}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => { const pasted = Array.from(e.clipboardData.files); if (pasted.length) { e.preventDefault(); addFiles(pasted); } }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              if (shownActions.length === 1) { put(shownActions[0].prompt); return; }
              send();
            }
          }}
        />
        <input className="control-file" ref={picker} type="file" multiple hidden accept=".png,.jpg,.jpeg,.webp,.gif,.txt,.md,.log,.json,.csv,.pdf" onChange={(e) => { addFiles(Array.from(e.target.files || [])); e.target.value = ''; }} />
        <div className="bar">
          <button type="button" className="icon-btn" aria-label="Attach files" onClick={() => picker.current?.click()}><Icon name="attach" size={17} /></button>
          <button type="button" className="model-btn" aria-haspopup="menu" aria-expanded={menu === 'agent'} onClick={() => setMenu(menu === 'agent' ? null : 'agent')}>
            <span className="ellipsis">{agentCard?.name || 'Choose an agent'}{(currentModel || model) && <span className="sub"> {currentModel?.name || model}</span>}</span>
            {currentLeft && <span className="sub ellipsis" data-testid="agent-limit">· {currentLeft}</span>}
            <Icon name="chevronDown" size={14} />
          </button>
          {levels.length > 0 && <button type="button" className="model-btn" ref={effortTrigger}
            aria-haspopup="dialog" aria-expanded={menu === 'effort'} onClick={() => setMenu(menu === 'effort' ? null : 'effort')}>
            <span className="ellipsis">{effort ? effortLabel(effort) : 'Select effort'}</span>
          </button>}
          {menu === 'effort' && levels.length > 0 && <div role="dialog" aria-label="Thinking effort"
            className="menu effort-menu" style={menuStyle}>
            <label className="label">{currentModel?.name}
              <Select aria-label="Thinking effort" autoFocus value={effort ?? ''} disabled={effortSaving}
                onValueChange={(nextValue) => { void chooseEffort(nextValue); }}>
                <SelectOption value="">Provider default{currentModel?.reasoningEffort?.default ? ' · ' + effortLabel(currentModel.reasoningEffort.default) : ''}</SelectOption>
                {levels.map((level) => <SelectOption key={level} value={level}>{effortLabel(level)}</SelectOption>)}
              </Select>
            </label>
            {effortChat && <p className="faint small">Applies the next time this chat resumes.</p>}
            {effortError && <p className="error" role="alert">{effortError}</p>}
            <button type="button" className="btn" disabled={effortSaving} onClick={() => { setMenu(null); effortTrigger.current?.focus(); }}>Done</button>
          </div>}
          {chips && !agent.startsWith('generic-cli:') && <button type="button" className="btn sm profile-btn" ref={profileTrigger}
            aria-label={selectedProfile ? `Profile: ${selectedProfile.label}` : 'Profile'}
            aria-haspopup="dialog" aria-expanded={menu === 'profile'} onClick={() => setMenu(menu === 'profile' ? null : 'profile')}>
            <Icon name="user" size={16} /><span className="profile-label">{selectedProfile ? `Profile: ${selectedProfile.label}` : 'Profile'}</span>
          </button>}
          {menu === 'profile' && chips && <div role="dialog" aria-label="Provider profile"
            className="menu effort-menu" style={menuStyle}>
            <label className="label">Account profile
              <Select aria-label="Account profile" value={selectedProfile?.id ?? ''} disabled={profileSaving}
                onValueChange={(nextValue) => setProfileId(nextValue || undefined)}>
                <SelectOption value="">Default CLI home</SelectOption>
                {agentProfiles.map((p) => (
                  <SelectOption key={p.id} value={p.id}>
                    {p.label} ({p.sign_in === 'signed_in' ? 'Signed in' : p.sign_in === 'signed_out' ? 'Sign in via CLI' : p.sign_in})
                  </SelectOption>
                ))}
              </Select>
            </label>
            {selectedProfile && <div className="row" style={{ gap: 8, alignItems: 'center' }}>
              <span className="faint small ellipsis">{selectedProfile.config_root}</span>
              <button type="button" className="btn sm" onClick={() => { void removeProfile(selectedProfile.id); }}>Remove</button>
            </div>}
            <div style={{ borderTop: '1px solid var(--border)', paddingTop: 8, marginTop: 4, display: 'grid', gap: 'var(--s2)' }}>
              <label className="label">New profile label
                <input type="text" placeholder="e.g. Work" value={profileLabel} onChange={(e) => setProfileLabel(e.target.value)} disabled={profileSaving} />
              </label>
              <label className="label">Config root path
                <input type="text" placeholder="e.g. C:\Users\you\.claude-work" value={profileRoot} onChange={(e) => setProfileRoot(e.target.value)} disabled={profileSaving} />
              </label>
              <div className="row" style={{ gap: 8 }}>
                <button type="button" className="btn sm" disabled={profileSaving || !profileLabel.trim() || !profileRoot.trim()}
                  onClick={() => { void saveProfile(); }}>Add profile</button>
                <button type="button" className="btn sm" disabled={profileSaving}
                  onClick={() => { setMenu(null); profileTrigger.current?.focus(); }}>Done</button>
              </div>
            </div>
            {profileError && <p className="error" role="alert">{profileError}</p>}
          </div>}
          <span className="grow" />
          <button type="button" className="btn sm dictate-btn" aria-haspopup="dialog" aria-expanded={menu === 'dictate'}
            aria-label={dictRecording ? 'Recording...' : 'Dictate'} onClick={() => setMenu(menu === 'dictate' ? null : 'dictate')}>
            <Icon name="mic" size={16} /><span className="dictate-label">{dictRecording ? 'Recording...' : 'Dictate'}</span>
          </button>
          {menu === 'dictate' && (
            <div role="dialog" aria-label="Local dictation" className="menu effort-menu" style={menuStyle}>
              <label className="label">Local speech model
                <Select aria-label="Local speech model" value={dictModel} onValueChange={(nextValue) => {
                  const next = nextValue;
                  setDictModel(next);
                  setDictError('');
                  void source.command({ type: 'dictation_configure', enabled: next !== 'none', model: next }, 'dictation_configured').catch((err: Error) => setDictError(err.message));
                }}>
                  <SelectOption value="whisper-tiny-en">whisper-tiny-en (local)</SelectOption>
                  <SelectOption value="whisper-base">whisper-base (local)</SelectOption>
                  <SelectOption value="none">None (disabled)</SelectOption>
                </Select>
              </label>
              <div className="row" style={{ gap: 'var(--s2)' }}>
                {!dictRecording ? (
                  <button type="button" className="btn sm primary" onClick={() => { setDictError(''); setDictRecording(true); }}>Press to talk</button>
                ) : (
                  <>
                    <button type="button" className="btn sm primary" onClick={() => {
                      setDictRecording(false);
                      void source.command({ type: 'dictation_transcribe', target: 'composer', sample_text: 'Run cargo test on the workspace' }, 'dictation_transcript')
                        .then((r) => setDictDraft(typeof r.transcript === 'string' ? r.transcript : ''))
                        .catch((err: Error) => setDictError(err.message));
                    }}>Stop &amp; transcribe</button>
                    <button type="button" className="btn sm" onClick={() => {
                      setDictRecording(false);
                      void source.command({ type: 'dictation_transcribe', target: 'composer', cancelled: true }, 'dictation_cancelled').catch(() => undefined);
                    }}>Cancel</button>
                  </>
                )}
              </div>
              {dictDraft && (
                <>
                  <textarea aria-label="Dictation transcript" rows={2} value={dictDraft} onChange={(e) => setDictDraft(e.target.value)} />
                  <button type="button" className="btn sm primary" onClick={() => { put(text ? `${text} ${dictDraft}` : dictDraft); setDictDraft(''); setMenu(null); }}>Insert into composer</button>
                </>
              )}
              {dictError && <p className="error" role="alert">{dictError}</p>}
              <button type="button" className="btn sm" onClick={() => setMenu(null)}>Done</button>
            </div>
          )}
          {canSchedule && text.trim() && (
            <button type="button" className="icon-btn" aria-label="Send later" aria-expanded={menu === 'later'} onClick={() => setMenu(menu === 'later' ? null : 'later')}><Icon name="clock" size={17} /></button>
          )}
          {sending && files.length > 0 && (
            <button type="button" className="btn sm" aria-label="Cancel upload" onClick={() => abortRef.current?.abort()}>Cancel</button>
          )}
          {running && !text.trim() && files.length === 0 && onStop ? (
            <button type="button" className="send stop" aria-label="Stop the agent" onClick={onStop}><span className="stop-square" /></button>
          ) : (
            <button type="button" className="send" aria-label={running ? 'Queue message' : 'Send'} disabled={(!text.trim() && files.length === 0) || busy || sending || sendBlocked} onClick={() => send()}><Icon name="send" size={17} /></button>
          )}
        </div>
      </div>
    </div>
  );
}
