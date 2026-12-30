// Project trust: the one place a project's agents are allowed to edit or run commands without
// asking. The first chat in a new folder asks once; after that the project menu and the shield
// in the chat header open the same dialog.
import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Chat, DesktopApi, Source } from '../data/source';
import { Icon } from './Icon';
import { reason } from './format';
import {
  OPEN_TRUST_EVENT, TRUST_AGENTS_NOTE, TRUST_CHANGED_EVENT, TRUST_OPTIONS, folderName, parseTrust, restartRows, trustBadge, trustTitle, trustUnsupported,
  type TrustLevel, type TrustState,
} from './project-trust';

/** Opens the Project trust dialog for `folder` from anywhere (needs `ProjectTrustHost` mounted). */
export function openProjectTrust(folder: string, name?: string): void {
  window.dispatchEvent(new CustomEvent(OPEN_TRUST_EVENT, { detail: { folder, name } }));
}

/** Reads a folder's (or a chat's) trust from the desktop. */
export async function loadTrust(source: Source, where: { folder?: string; sessionId?: string }): Promise<TrustState> {
  const request = where.sessionId ? { type: 'project_trust', session_id: where.sessionId } : { type: 'project_trust', folder: where.folder ?? '' };
  return parseTrust(await source.command(request, 'project_trust', 8000));
}

/**
 * The dialog. `first` asks before the first chat in a folder (its action starts the chat);
 * `change` edits the saved level and then offers to restart agents still on the old one.
 */
export function ProjectTrustDialog({ source, folder, name, mode, initial, chats = [], onDone, onCancel }: {
  source: Source;
  folder: string;
  name?: string;
  mode: 'first' | 'change';
  /** What the desktop already said, when the caller asked first. */
  initial?: TrustState | null;
  chats?: Chat[];
  onDone: (level: TrustLevel) => void;
  onCancel: () => void;
}) {
  const [state, setState] = useState<TrustState | null>(initial ?? null);
  const [choice, setChoice] = useState<TrustLevel>(initial?.level ?? 'ask');
  const [confirmSkipAll, setConfirmSkipAll] = useState(initial?.level === 'skip_all');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<TrustState | null>(null);
  const [restarting, setRestarting] = useState<string | null>(null);
  const [restarted, setRestarted] = useState<string[]>([]);
  const group = useRef<HTMLDivElement>(null);
  const title = name || folderName(state?.projectFolder || folder);

  useEffect(() => {
    if (initial) return undefined;
    let live = true;
    loadTrust(source, { folder })
      .then((next) => { if (live) { setState(next); setChoice(next.level ?? 'ask'); setConfirmSkipAll(next.level === 'skip_all'); } })
      .catch((e) => { if (live) setError(`Noyce could not read this project's trust: ${reason(e, 'no answer')}. Check that Noyce is running on your computer, then try again.`); });
    return () => { live = false; };
  }, [source, folder, initial]);

  // Focus moves to the choice once the trust has loaded, not on every parent render or save.
  const cancel = useRef(onCancel);
  cancel.current = onCancel;
  const loaded = state != null;
  useEffect(() => {
    group.current?.querySelector<HTMLInputElement>('input:checked')?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); cancel.current(); } };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [loaded]);

  const save = async () => {
    setBusy(true);
    setError('');
    try {
      const target = state?.projectFolder || folder;
      const next = parseTrust(await source.command({ type: 'set_project_trust', folder: target, level: choice }, 'project_trust', 8000));
      window.dispatchEvent(new CustomEvent(TRUST_CHANGED_EVENT, { detail: { folder: target, level: choice } }));
      if (mode === 'change' && next.running.length > 0) { setSaved(next); return; }
      onDone(choice);
    } catch (e) {
      setError(`Project trust was not saved: ${reason(e, 'no answer')}. Try again.`);
    } finally {
      setBusy(false);
    }
  };

  const restart = async (chat: string) => {
    setRestarting(chat);
    setError('');
    try {
      await source.command({ type: 'restart_agent', session_id: chat }, 'restart_agent_ack', 60000);
      setRestarted((list) => [...list, chat]);
    } catch (e) {
      setError(`${reason(e, 'The agent did not restart. Open its chat and try again')}.`);
    } finally {
      setRestarting(null);
    }
  };

  const selected = TRUST_OPTIONS.find((option) => option.level === choice);
  const needsSkipAllConfirm = choice === 'skip_all' && state?.level !== 'skip_all' && !confirmSkipAll;
  const rows = saved ? restartRows(saved.running, chats) : [];

  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onCancel(); }}>
      <div className="modal confirm trust-dialog" role="dialog" aria-modal="true" aria-labelledby="trust-title" aria-describedby="trust-body">
        {saved ? (
          <>
            <h2 id="trust-title">Saved: {trustTitle(choice)}</h2>
            <p id="trust-body">New chats in {title} start with this. Agents already running keep their old mode until they restart.</p>
            <ul className="trust-restart">
              {rows.map((row) => (
                <li key={row.chat}>
                  <span className="grow trust-restart-name"><span className="ellipsis" title={row.label}>{row.label}</span><span className="faint small">Started with {row.launched}</span></span>
                  {restarted.includes(row.chat)
                    ? <span className="faint small">Restarted</span>
                    : <button type="button" className="btn sm" disabled={restarting !== null} onClick={() => void restart(row.chat)}>{restarting === row.chat ? 'Restarting...' : 'Restart agent'}</button>}
                </li>
              ))}
            </ul>
            {error && <p className="error" role="alert">{error}</p>}
            <div className="confirm-actions">
              <button type="button" className="btn primary lg" onClick={() => onDone(choice)}>Done</button>
            </div>
          </>
        ) : (
          <>
            <h2 id="trust-title">{mode === 'first' ? `How should agents work in ${title}?` : `Project trust for ${title}`}</h2>
            <p id="trust-body">{mode === 'first'
              ? 'Choose what agents may do here without asking you. You can change it any time from the project menu.'
              : 'Choose what agents may do in this project, its subfolders and its worktrees without asking you.'}</p>
            <div className="trust-options" role="radiogroup" aria-label="Project trust" ref={group}>
              {TRUST_OPTIONS.map((option) => (
                <label key={option.level} className="auto-choice">
                  <input type="radio" name="project-trust" value={option.level} checked={choice === option.level} disabled={!state && !error} onChange={() => { setChoice(option.level); if (option.level !== 'skip_all') setConfirmSkipAll(false); }} />
                  <span>
                    <span className="auto-choice-title"><b>{option.title}</b>{option.recommended && <span className="auto-tag">Recommended</span>}</span>
                    <span className="auto-choice-desc">{option.description}</span>
                    {option.recommended && <span className="auto-choice-desc">{option.recommended}</span>}
                  </span>
                </label>
              ))}
            </div>
            {selected?.warning && <p className="notice trust-warning" role="note"><Icon name="info" size={15} /><span className="grow">{selected.warning}</span></p>}
            {choice === 'full' && state?.agySandbox && <p className="notice trust-warning" role="note"><Icon name="info" size={15} /><span className="grow">{state.agySandbox}</span></p>}
            {choice === 'skip_all' && state?.level !== 'skip_all' && (
              <label className="auto-choice">
                <input className="control-check" type="checkbox" checked={confirmSkipAll} onChange={(e) => setConfirmSkipAll(e.target.checked)} />
                <span><b>I understand the risk</b><span className="auto-choice-desc">Skip all permission prompts and sandboxing for this repository.</span></span>
              </label>
            )}
            <p className="faint small">{TRUST_AGENTS_NOTE}</p>
            {error && <p className="error" role="alert">{error}</p>}
            <div className="confirm-actions">
              <button type="button" className="btn outline lg" onClick={onCancel}>Cancel</button>
              <button type="button" className="btn primary lg" disabled={busy || !state || needsSkipAllConfirm} onClick={() => void save()}>
                {busy ? 'Saving...' : mode === 'first' ? 'Start chat' : 'Save'}
              </button>
            </div>
          </>
        )}
      </div>
    </div>, document.body,
  );
}

/** Answers `openProjectTrust` anywhere in the app. Mount once. */
export function ProjectTrustHost({ source, chats }: { source: Source; chats: Chat[] | null }) {
  const [open, setOpen] = useState<{ folder: string; name?: string } | null>(null);
  useEffect(() => {
    const onOpen = (e: Event) => {
      const detail = (e as CustomEvent<{ folder?: string; name?: string }>).detail;
      if (detail?.folder) setOpen({ folder: detail.folder, name: detail.name });
    };
    window.addEventListener(OPEN_TRUST_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_TRUST_EVENT, onOpen);
  }, []);
  const close = useCallback(() => setOpen(null), []);
  if (!open) return null;
  return <ProjectTrustDialog source={source} folder={open.folder} name={open.name} mode="change" chats={chats ?? []} onDone={close} onCancel={close} />;
}

/** The shield in the chat header: this chat's project trust, and the way to change it. */
export function ProjectTrustBadge({ source, chat }: { source: Source; chat: Chat }) {
  const [state, setState] = useState<TrustState | null>(null);
  const refresh = useCallback(() => {
    let live = true;
    loadTrust(source, { sessionId: chat.id })
      .then((next) => { if (live) setState(next); })
      .catch((e) => { if (live && !trustUnsupported(e)) setState(null); });
    return () => { live = false; };
  }, [source, chat.id]);
  useEffect(() => refresh(), [refresh]);
  useEffect(() => {
    const onChanged = () => { refresh(); };
    window.addEventListener(TRUST_CHANGED_EVENT, onChanged);
    return () => window.removeEventListener(TRUST_CHANGED_EVENT, onChanged);
  }, [refresh]);
  if (!state || !state.projectFolder) return null;
  const label = trustBadge(state.level, state.runAccess);
  return (
    <button
      type="button"
      className="btn sm st-trust"
      data-level={state.runAccess ? 'ask' : state.level ?? 'ask'}
      aria-label={`${label}. Change project trust`}
      title={state.runAccess ? 'What this scheduled task or bot run may do without asking. It never gets Skip all permissions.' : 'Project trust: what agents may do here without asking'}
      onClick={() => openProjectTrust(state.projectFolder, chat.project || undefined)}
    >
      <Icon name="shield" size={13} /><span className="st-label">{label}</span>
    </button>
  );
}

/** Settings rows: every project with a saved level, each opening the same dialog to change it. */
export function ProjectTrustList({ api }: { api: DesktopApi }) {
  const [projects, setProjects] = useState<{ folder: string; level: TrustLevel }[] | null>(null);
  const [error, setError] = useState('');
  const load = useCallback(() => {
    api.post<Record<string, unknown>>('command', { type: 'project_trust' })
      .then((reply) => {
        const list = Array.isArray(reply.projects) ? (reply.projects as { folder?: unknown; level?: unknown }[]) : [];
        setProjects(list.filter((p) => typeof p.folder === 'string' && ['ask', 'edits', 'full', 'skip_all'].includes(String(p.level))) as { folder: string; level: TrustLevel }[]);
        setError('');
      })
      .catch((e) => setError(`Noyce could not read project trust: ${reason(e, 'no answer')}. Try again.`));
  }, [api]);
  useEffect(() => {
    load();
    window.addEventListener(TRUST_CHANGED_EVENT, load);
    return () => window.removeEventListener(TRUST_CHANGED_EVENT, load);
  }, [load]);
  return (
    <>
      {projects?.length === 0 && (
        <div className="set-row"><div className="grow"><div>No project chose a level yet</div><div className="set-desc">The first chat in a folder asks. Change it later from the project menu in the sidebar.</div></div></div>
      )}
      {projects?.map((p) => (
        <div className="set-row" key={p.folder}>
          <div className="grow"><div>{folderName(p.folder)} <span className="faint">· {trustTitle(p.level)}</span></div><div className="set-desc">{p.folder}</div></div>
          <button type="button" className="btn outline" onClick={() => openProjectTrust(p.folder)}>Change</button>
        </div>
      ))}
      {error && <p className="error" role="alert">{error}</p>}
    </>
  );
}
