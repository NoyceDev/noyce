// The message box. The agent picker shows every provider's limits where you choose.
// Attach files, "/" for quick actions and the agent's skills and commands, "@" to mention a file, and send later all live here,
// and behave the same on desktop, web and phone because they go through the Source.
import { sentFrom } from '../ui/touch-keyboard';
import { Select, SelectOption } from '../ui/Select';
import { validateAttachmentFiles } from './sources';
import { type ReactNode, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { onMenuKey } from '../ui/roving';
import { limitsForOrigin, noLimitsText, originName, originOfDistro } from '../data/limits-origin';
import { agentRows, pickerRow, type CatalogAgent, type Model, type ModelCatalog, type Project, type ProviderLimits, type ProviderProfile, type Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { leftTone, when, reason, shortModelName, claudeAliasLabel, claudeAliasOf, claudeModelName, rememberClaudeModel } from '../ui/format';
import { Icon } from '../ui/Icon';
import type { Reading } from '../ui/attachment-upload';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { usePopoverFocus } from '../ui/popover-focus';
import { commandFor, commandsRecovery, filterSlash, planCommand, planShell, shellCommand, shellModeSupported, shellQuery, slashOptions, slashQuery, type AgentCommand, type CommandHost, type QuickAction } from './slash-menu';
import { mergeProviderCommands, shouldSendSlashOnEnter } from '../ui/slash-commands';
import { leftWithWindow } from '../ui/status-usage';
import { usePluginContributions } from '../data/plugins';
import { type ShowNotice, useConnectionRevision, useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';
import { REMOTE_AGENTS } from './RemoteSession';
import { loadMachines, type Machine } from '../data/machines';
import { recentFolders, type Target } from '../data/new-chat-place';
import { COMPOSER_HANDOFF, type ComposerHandoff } from '../ui/annotate';
import { insertQuote } from '../ui/side-chat';
import { ariaKeys, inBrackets, keysOf, shortcutFor, useOverrides } from '../ui/shortcuts';
import { Confirm } from '../ui/Confirm';
import { AgentMark } from '../ui/AgentMark';
import { CopyButton } from '../ui/Copy';
import { InstallButton } from '../ui/AgentInstall';
import { loadTrust, openProjectTrust } from '../ui/ProjectTrust';
import { approvalHelp, TRUST_CHANGED_EVENT, trustTitle, type TrustState } from '../ui/project-trust';
import { drafts } from '../ui/drafts';
import type { Message } from '../data/source';
import { isLargePaste, pasteFile, pastedText } from './message-history';
import { recalledAt, useRecall } from './use-recall';

export function effortLabel(value: string): string {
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

function leftText(p: ProviderLimits): string | null {
  const w = p.headline;
  return w?.leftPct == null ? p.note : leftWithWindow(w.label, w.leftPct);
}

/** What each profile's sign-in check found, in plain words, with what to do about it. */
export function profileState(p: ProviderProfile): { label: string; help: string } {
  switch (p.sign_in) {
    case 'signed_in': return { label: 'Signed in', help: '' };
    case 'signed_out': return { label: 'Not signed in', help: `This folder has no sign-in yet. Start the agent's CLI once with ${p.env_var || 'its config variable'} set to this folder and sign in, then start the chat.` };
    case 'unavailable': return { label: 'Folder not found', help: 'Noyce cannot find this config folder, so a chat with this profile will not start. Create the folder, or remove the profile and add it again with the right path.' };
    default: return { label: 'Sign-in status unknown', help: 'Noyce cannot check sign-in for this folder, for example a folder inside WSL. You can still start the chat; if the agent asks you to sign in, sign in there.' };
  }
}

/** Reads a recording as base64, without the "data:...;base64," prefix. */
function audioBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.onerror = () => reject(new Error('Could not read the recording.'));
    reader.readAsDataURL(blob);
  });
}

/** Why the microphone could not start, and what to do about it. */
function micError(cause: unknown): string {
  const name = cause instanceof DOMException ? cause.name : '';
  if (name === 'NotAllowedError' || name === 'SecurityError') return 'Noyce is not allowed to use the microphone. Allow microphone access for Noyce in your system or browser settings, then try again.';
  if (name === 'NotFoundError') return 'No microphone was found. Connect one, then try again.';
  if (name === 'NotReadableError') return 'The microphone is in use by another app. Close that app, then try again.';
  return `Could not start the microphone: ${cause instanceof Error ? cause.message : 'no answer'}. Check that a microphone is connected, then try again.`;
}

/**
 * Gives every attached file its own name. Pasted screenshots all arrive as "image.png", so they
 * become "Image 1.png", "Image 2.png"; another file with a name already in use gets " (2)".
 */
export function uniqueNames(existing: File[], incoming: File[]): File[] {
  const taken = new Set(existing.map((f) => f.name.toLowerCase()));
  const rename = (file: File, name: string) => new File([file], name, { type: file.type, lastModified: file.lastModified });
  return incoming.map((file) => {
    const ext = /\.([^.]+)$/.exec(file.name)?.[1] ?? '';
    const generic = file.type.startsWith('image/') && /^image\.[a-z0-9]+$/i.test(file.name);
    let name = file.name;
    if (generic) {
      for (let n = 1; ; n++) { name = `Image ${n}.${ext}`; if (!taken.has(name.toLowerCase())) break; }
    } else if (taken.has(name.toLowerCase())) {
      const stem = ext ? file.name.slice(0, -(ext.length + 1)) : file.name;
      for (let n = 2; ; n++) { name = `${stem} (${n})${ext ? `.${ext}` : ''}`; if (!taken.has(name.toLowerCase())) break; }
    }
    taken.add(name.toLowerCase());
    return name === file.name ? file : rename(file, name);
  });
}

/** Longest single recording; dictation stops and transcribes on its own after this. */
const MAX_RECORDING_MS = 120_000;

export function AttachmentThumb({ file }: { file: File }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!file.type.startsWith('image/')) return;
    const objectUrl = URL.createObjectURL(file);
    setUrl(objectUrl);
    return () => URL.revokeObjectURL(objectUrl);
  }, [file]);
  if (url) return <img src={url} alt="" className="attach-thumb" onError={() => setUrl(null)} />;
  return <Icon name="file" size={14} />;
}

/** Where a new chat runs: this computer, a WSL distribution on it, or an SSH target that passed Test. */
export type { Target };

export interface SendOptions { files: File[]; sendNow?: boolean; shell?: boolean; dueAt?: number; effort?: string; profileId?: string; signal?: AbortSignal }

/** The chat a new-chat send started and the message it got, so Up arrow can bring its files back. */
export interface Started { chat: string; body: string }

// Boxes that take the focus, with the cursor after their draft, as soon as they appear.
const focusOnOpen = new Set<string>();

/** Starts a chat's box with this text (e.g. a side chat's quote) and focuses it when it appears. */
export function seedComposer(draftKey: string, text: string, files: File[] = []): void {
  drafts.set(draftKey, text);
  if (files.length) drafts.setFiles(draftKey, [...drafts.files(draftKey), ...files]);
  focusOnOpen.add(draftKey);
}

/** A command's menu label: its name and, dimmed in the title, what goes after it. */
function slashLabel(c: AgentCommand): string {
  const head = `${c.insert.startsWith('$') ? '$' : '/'}${c.name}`;
  return c.hint ? `${head} ${c.hint}` : head;
}

/** A plain badge for commands that do not answer in the chat. */
function slashTag(c: AgentCommand): string {
  if (c.run === 'terminal') return 'Terminal';
  if (c.run === 'limits') return 'Limits';
  return '';
}

export function Composer({ source, limits, agent, model = null, onAgent, project, placeholder, onSend, onPreviewFile, running = false, hasQueued = false, suggestion = '', onStop, stopping = false, chips = true, compact = false, approvals, planModeControl, projects = [], projectsFailed = false, onProject, onBrowse, busy = false, sendBlocked = false, sendBlockedBy, disabled = false, mention, target, onTarget, canSchedule = false, effortOnLaunch = false, effortChat, draftKey = 'new', draftIds = [], origin, sessionId, onOpenTerminal, onToast, repo = null, onRepository, options, optionsLabel = '', switchOff, history }: {
  source: Source;
  /** Opens this chat's agent terminal, where terminal-only slash commands show their output. */
  onOpenTerminal?: () => void;
  /** Shows a confirmation where the page shows its own; the composer has one for a page without. */
  onToast?: ShowNotice;
  limits: ProviderLimits[] | null;
  agent: string;
  /** The chosen model id; null means the agent's default. */
  model?: string | null;
  onAgent: (provider: string, model: string | null) => void;
  project: string | null;
  placeholder: string;
  onSend: (text: string, options: SendOptions) => void | Promise<boolean | Started>;
  /** The open chat's messages, oldest first: Up arrow brings back the person's own. */
  history?: Message[] | null;
  /** The hosted repository a new chat starts from, by name; the folder chip shows it instead of a folder. */
  repo?: string | null;
  /** Opens the repository picker from the folder menu. */
  onRepository?: () => void;
  /** A new chat's other choices (Compare with, Isolate in worktree), in the Options menu by Send;
   * given the agents that can start where the chat runs, as the agent menu lists them. */
  options?: ReactNode | ((startable: { agent: string; name: string }[]) => ReactNode);
  /** What those choices are set to, in words, shown on the Options button; empty when all are off. */
  optionsLabel?: string;
  onPreviewFile?: (file: File) => void;
  running?: boolean;
  /** Pending queued messages exist, so Send now can jump ahead even between turns. */
  hasQueued?: boolean;
  /** The next message the agent itself suggests: grey in the empty box until the person takes it. */
  suggestion?: string;
  onStop?: () => void;
  /** The stop request is on its way: the button waits for it instead of sending another. */
  stopping?: boolean;
  /** Where a new chat runs; hidden inside an existing chat. */
  chips?: boolean;
  /** Collapses to one row when idle on phone and shows logo + short model name. */
  compact?: boolean;
  /** Approval settings menu actions for an open chat. */
  approvals?: { managed?: boolean; onOpenTerminal: () => void; onEndSession: () => void };
  /** Plan mode toggle control rendered inside the composer toolbar when supported. */
  planModeControl?: ReactNode;
  /** Recent folders; null while they load, so the sheet keeps their space instead of saying there are none. */
  projects?: Project[] | null;
  projectsFailed?: boolean;
  onProject?: (p: Project) => void;
  /** Opens the folder browser. */
  onBrowse?: () => void;
  busy?: boolean;
  sendBlocked?: boolean;
  /** The id of the words that say why sending is blocked; Send is described by them. */
  sendBlockedBy?: string;
  disabled?: boolean;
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
  /** Other ids of that chat, under which its text may have been kept. */
  draftIds?: readonly (string | undefined)[];
  /** Why this chat cannot change agent or model; the menu says it instead of offering choices. */
  switchOff?: string;
  /** The open chat, so the "/" menu can list its project's skills and commands. */
  sessionId?: string;
}) {
  const [text, setTextState] = useState(() => {
    drafts.claim(draftKey, draftIds);
    return recalledAt(draftKey)?.text ?? drafts.get(draftKey);
  });
  const [sending, setSending] = useState(false);
  const launching = !sessionId && (busy || sending);
  const setText = (value: string) => {
    if (recall.keepsDraft()) drafts.set(draftKey, value);
    setTextState(value);
  };
  // The chat now goes by another key while the box is open: its text (and attachments, which stay
  // in the box) move with it, and the old key no longer holds a copy that could come back.
  const shownKey = useRef(draftKey);
  useEffect(() => {
    if (shownKey.current === draftKey) return;
    const here = recall.keepsDraft(shownKey.current) ? area.current?.value ?? text : drafts.get(shownKey.current);
    const waiting = drafts.get(draftKey);
    if (here || !waiting || drafts.files(shownKey.current).length) {
      drafts.move(shownKey.current, draftKey, here);
    } else {
      // Nothing is written here, and something waits under the other key: that is what is shown.
      if (area.current) area.current.value = waiting;
      setTextState(waiting);
      setFilesState(drafts.files(draftKey));
    }
    shownKey.current = draftKey;
  }, [draftKey, text]);
  // A restored draft goes in once, by hand. React 19 re-sets a textarea's default value on every render
  // when it is given one (value or defaultValue), replacing the text inside the box on every key.
  useEffect(() => {
    const el = area.current;
    if (el && text && !el.value) el.value = text;
    if (el && focusOnOpen.delete(draftKey)) {
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    }
  }, []);
  // Where the cursor was when the box last had it, so a quote goes there; null means the end.
  const caret = useRef<{ start: number; end: number } | null>(null);
  const keepCaret = () => { const el = area.current; if (el) caret.current = { start: el.selectionStart, end: el.selectionEnd }; };
  const [files, setFilesState] = useState<File[]>(() => recalledAt(draftKey)?.files ?? drafts.files(draftKey));
  // Kept for the chat as they change, so they are here again when the box is closed and opened, and a
  // send that fails after the box closed gives them back.
  const setFiles = (next: File[] | ((current: File[]) => File[])) => {
    const now = typeof next === 'function' ? next(drafts.files(shownKey.current)) : next;
    drafts.setFiles(shownKey.current, now);
    setFilesState(now);
  };
  const [fileError, setFileError] = useState('');
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const [menu, setMenu] = useState<'agent' | 'limits' | 'folder' | 'options' | 'later' | 'effort' | 'profile' | 'dictate' | 'approvals' | 'more' | null>(null);
  const moreTrigger = useRef<HTMLButtonElement>(null);
  const [focused, setFocused] = useState(false);
  const [trust, setTrust] = useState<TrustState | null>(null);
  const [dictModel, setDictModel] = useState('whisper-tiny-en');
  const [dictRecording, setDictRecording] = useState(false);
  const [dictBusy, setDictBusy] = useState(false);
  const [dictDraft, setDictDraft] = useState('');
  const [dictError, setDictError] = useState('');
  // Dictation shows only when the daemon has a local speech engine to turn audio into text.
  const [dictAvailable, setDictAvailable] = useState(false);
  const recorder = useRef<{ media: MediaRecorder; chunks: Blob[]; discard: boolean; timer: number } | null>(null);

  const [actions, setActions] = useState<QuickAction[] | null>(null);
  const [agentCommands, setAgentCommands] = useState<{ key: string; items: AgentCommand[] | null; error: string; host?: CommandHost }>({ key: '', items: null, error: '' });
  // What happened to the last slash command that does not answer in the chat.
  const [commandNotice, setCommandNotice] = useState<{ text: string; terminal: boolean; limits: boolean; reopen?: string } | null>(null);
  const [reopening, setReopening] = useState(false);
  const ownToast = useTransientNotice();
  const confirm = onToast ?? ownToast[1];
  const inTerminal = onOpenTerminal && { label: 'Open agent terminal', run: onOpenTerminal };
  // Moves a protocol chat to the agent's terminal app and runs the command there.
  const reopen = (command: string) => {
    if (!sessionId || reopening) return;
    setReopening(true);
    source.command({ type: 'reopen_in_terminal', session_id: sessionId, text: command }, 'reopen_ack', 60000)
      .then(() => { put(''); setCommandNotice(null); confirm(`Reopened in the agent's terminal and ran ${command.split(/\s/)[0]} there.`, inTerminal); onOpenTerminal?.(); })
      .catch((e: Error) => setCommandNotice((n) => n && { ...n, text: `${reason(e, 'the desktop did not answer')}`, terminal: Boolean(onOpenTerminal) }))
      .finally(() => setReopening(false));
  };
  const [slashActive, setSlashActive] = useState(-1);
  const [slashDismissed, setSlashDismissed] = useState<string | null>(null);
  const slashId = useId();
  const machineIds = useId();
  const [mentions, setMentions] = useState<string[]>([]);
  const [distros, setDistros] = useState<{ name: string; label: string }[] | null>(null);
  const [sshMachines, setSshMachines] = useState<Machine[] | null>(null);
  const [later, setLater] = useState('');
  const [models, setModels] = useState<Model[]>([]);
  const [modelNotes, setModelNotes] = useState<Record<string, string>>({});
  const [catalogAgents, setCatalogAgents] = useState<Record<string, CatalogAgent> | null>(null);
  // The desktop's answer to "can any agent start here"; null until it answers, or when it cannot say.
  const [agentFound, setAgentFound] = useState<boolean | null>(null);
  const [moreAgents, setMoreAgents] = useState(false);
  const [agentsRevision, setAgentsRevision] = useState(0);
  const [modelsError, setModelsError] = useState('');
  // null until the daemon answers where the chat runs.
  const [genericClis, setGenericClis] = useState<{ id: string; label: string; binary: string; installed: boolean }[] | null>(null);
  const [profiles, setProfiles] = useState<ProviderProfile[]>([]);
  const [profileId, setProfileId] = useState<string | undefined>(undefined);
  const [profileLabel, setProfileLabel] = useState('');
  const [profileRoot, setProfileRoot] = useState('');
  const [profileError, setProfileError] = useState('');
  const [profileSaving, setProfileSaving] = useState(false);
  // Remove runs once: the ref stops a second press that lands before the button is disabled.
  const profileRemoving = useRef('');
  const [removingProfile, setRemovingProfile] = useState('');
  const [askRemove, setAskRemove] = useState<{ id: string; label: string } | null>(null);
  // The Options button: it opens the account profile popover too, so focus returns to it.
  const profileTrigger = useRef<HTMLButtonElement>(null);
  const folderTrigger = useRef<HTMLButtonElement>(null);
  const [effortChoice, setEffortChoice] = useState<{ agent: string; model: string; value: string }>();
  const [effortError, setEffortError] = useState('');
  const [effortSaving, setEffortSaving] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const restoreLaunchFocus = useRef(false);
  useLayoutEffect(() => {
    if (launching || !restoreLaunchFocus.current) return;
    restoreLaunchFocus.current = false;
    if (document.activeElement === document.body) area.current?.focus();
  }, [launching]);
  const picker = useRef<HTMLInputElement>(null);
  const recall = useRecall({ source, sessionId, place: repo ?? project ?? '', history, draftKey, area, text, files, setFiles, setTextState, onError: setFileError });
  // What a screen reader hears when a paste turned into a file.
  const [pasteSaid, setPasteSaid] = useState('');
  const runOrigin = origin ?? (target?.ssh ? `ssh:${target.ssh.address || target.ssh.id}` : originOfDistro(target?.distro));
  const runWhere = target?.label || originName(runOrigin);
  const agentCard = limits?.find((p) => p.provider === agent) || null;
  const current = limitsForOrigin(limits, agent, runOrigin);
  const currentWindow = current ? matchModelWindow(current, model) : null;
  const currentLeftPct = currentWindow?.leftPct ?? null;
  const limitTone = leftTone(currentLeftPct);
  const limitLow = currentLeftPct != null && currentLeftPct < 30;
  // One agent row per provider; extra accounts show only in the limits popover.
  const agentCards = agentRows(limits, target?.ssh ? null : catalogAgents);
  // Only agents whose CLI is where the chat runs; an existing chat keeps its own, disabled with the reason.
  const rowOf = (key: string) => pickerRow(target?.ssh ? target.ssh.agents?.includes(key) : catalogAgents?.[key]?.installed, key === agent, Boolean(sessionId));
  const shownCards = agentCards.filter((card) => rowOf(card.provider) !== 'hidden');
  // Terminal agents installed where the chat runs (this computer or its WSL distro).
  const terminalRows = target?.ssh ? [] : genericClis ?? [];
  // Agent presets from plugins that are on (Settings > Plugins); each starts its approved command.
  const pluginAgents = usePluginContributions(source).agents;
  // Agents a machine's last Test found that have no limits row of their own.
  const moreRemote = target?.ssh ? REMOTE_AGENTS.filter((a) => !agentCards.some((c) => c.provider === a.agent) && target.ssh?.agents?.includes(a.agent)) : [];
  const terminalId = (g: { id: string; binary: string }) => (g.id === 'opencode' ? 'opencode' : `generic-cli:${g.binary}`);
  // Every agent the menu offers to start here, once each (Compare with lists the same ones).
  const startable = [
    ...shownCards.filter((c) => rowOf(c.provider) === 'show').map((c) => ({ agent: c.provider, name: c.name })),
    ...moreRemote.map((a) => ({ agent: a.agent, name: a.name })),
    ...(target?.ssh ? [] : pluginAgents.filter((a) => a.installed).map((a) => ({ agent: a.agent, name: a.label }))),
    ...terminalRows.map((g) => ({ agent: terminalId(g), name: g.label })),
  ].filter((a, i, all) => all.findIndex((b) => b.agent === a.agent) === i);
  // Only once the desktop says so: the machine's last Test, or its answer for this computer or distro.
  const noAgentFound = target?.ssh ? target.ssh.agents?.length === 0 : agentFound === false;
  // Agents the menu leaves out because they are not installed where the chat runs, with how to install each.
  const missingAgents = target?.ssh
    ? (sshMachines?.find((m) => m.id === target.ssh?.id)?.check?.setup ?? []).filter((r) => r.state === 'not_installed').map((r) => ({ key: r.cli, name: r.name, install: r.install }))
    : Object.entries(catalogAgents ?? {}).filter(([, a]) => a.installed === false).map(([key, a]) => ({ key, ...a }));
  // Where the chat runs, in words: the distro, or the computer the desktop app runs on.
  const placeWords = target?.distro ? `in ${target.label}` : source.kind === 'account' ? 'on your desktop' : 'on this computer';
  // A new chat never starts with an agent surely missing where it runs (a remembered pick, say).
  useEffect(() => {
    if (!chips || target?.ssh || !catalogAgents || catalogAgents[agent]?.installed !== false) return;
    const found = Object.keys(catalogAgents).find((key) => catalogAgents[key].installed === true);
    if (found) onAgent(found, null);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when what is installed or the pick changes
  }, [catalogAgents, agent]);
  // The step after an install, in the same words in the setup card and under More agents.
  const installHow = target?.ssh
    ? `Settings, Machines lists the install command for each agent on ${target.label}. Install one there, then press Test for that machine.`
    : source.kind === 'local'
      ? `Select Install to run a command from here, or run it in ${target?.distro ? `a ${target.label} terminal` : 'a terminal'}, then refresh.`
      : `Run an install command in ${target?.distro ? `a ${target.label} terminal` : 'a terminal'}, then refresh.`;
  const installButton = (key: string, a: { name: string; install: string }, role?: 'menuitem') => source.kind === 'local' && !target?.ssh
    && <InstallButton role={role} agent={key} name={a.name} command={a.install} distro={target?.distro} onAsk={() => setMenu(null)} onChanged={() => setAgentsRevision((n) => n + 1)} />;
  const installNote = (role?: 'menuitem') => noAgentFound && (
    <>
      <p className="faint">{target?.ssh
        ? `No agent CLI found on ${target.label}. Install Claude Code, Codex, Antigravity or OpenCode there.`
        : `No agent CLI found ${placeWords}. Install Claude Code, Codex, Antigravity or OpenCode${target?.distro ? ' there' : ''}.`}</p>
      {!target?.ssh && Object.entries(catalogAgents || {}).filter(([, a]) => a.install).map(([key, a]) => (
        <p key={a.name} className="faint install-line"><span className="install-name">{a.name}</span><code>{a.install}</code><span className="install-acts"><CopyButton role={role} text={a.install} label={`Copy the ${a.name} install command`} />{installButton(key, a, role)}</span></p>
      ))}
      <p className="faint">{installHow}</p>
    </>
  );
  // A chat records the full ID (`claude-opus-5-5`); the catalog may list it under an alias (`opus`).
  // Claude's CLI may list the alias without a version: match the family (`claude-opus-5` -> `opus`).
  useEffect(() => { if (agent === 'claude-code') rememberClaudeModel(model); }, [agent, model]);
  const currentModel = models.find((m) => m.agent === agent && (m.id === model || (model != null && m.aliases?.includes(model))))
    || (agent === 'claude-code' && claudeAliasOf(model) ? models.find((m) => m.agent === agent && m.id === claudeAliasOf(model) && !/\d/.test(m.name.replace(/\(1M context\)/i, ''))) : null)
    || null;
  const modelLabel = (m: Model) => (m.agent === 'claude-code' ? claudeAliasLabel(m.id, m.name) : m.name);
  const agentDisplayName = agentCard?.name || agentCards.find((c) => c.provider === agent)?.name || pluginAgents.find((a) => a.agent === agent)?.label || genericClis?.find((g) => terminalId(g) === agent)?.label || 'Choose an agent';
  const modelDisplayName = (currentModel ? modelLabel(currentModel) : '') || claudeModelName(model) || model || '';
  const modelUnpicked = !compact && !modelDisplayName && models.some((m) => m.agent === agent);
  const connectionRevision = useConnectionRevision(source.connection);
  // A profile added or removed anywhere shows in the picker at once.
  const [profilesHeard, setProfilesHeard] = useState(0);
  useDataChanged(source, ['profiles'], () => setProfilesHeard((n) => n + 1));
  const connected = !source.connection || source.connection.state === 'ready';
  const [compactAvailable, setCompactAvailable] = useState(false);
  // Why the agent cannot compact right now, as the desktop reported it. Shown on the control
  // rather than guessed in the UI, so the reason matches what pressing it would actually say.
  const [compactReason, setCompactReason] = useState('');
  const [compactConfirm, setCompactConfirm] = useState(false);
  const [compactSending, setCompactSending] = useState(false);
  const [compactError, setCompactError] = useState('');
  const compactTrigger = useRef<HTMLButtonElement>(null);
  const [controlsRevision, setControlsRevision] = useState(0);
  const compactGeneration = useRef(0);
  useDataChanged(source, ['chats'], () => setControlsRevision((value) => value + 1));
  useEffect(() => {
    compactGeneration.current++;
    setCompactConfirm(false);
    setCompactError('');
  }, [source, sessionId, agent, connectionRevision]);
  useEffect(() => {
    setCompactAvailable(false);
    if (!sessionId || !connected) return;
    let current = true;
    source.command({ type: 'chat_controls', session_id: sessionId }, 'chat_controls')
      .then((reply) => {
        if (!current) return;
        setCompactAvailable(reply.compact === true);
        // An older desktop reports no readiness; treat it as ready so the control still works.
        setCompactReason(reply.ready === false && typeof reply.reason === 'string' ? reply.reason : '');
      })
      .catch(() => undefined);
    return () => { current = false; };
  }, [source, sessionId, agent, running, controlsRevision, connectionRevision]);
  const compactBlocked = !connected || running || stopping || busy || sendBlocked || sending || compactSending || compactReason !== '';
  const compactContext = async () => {
    setCompactConfirm(false);
    if (!sessionId || compactBlocked) return;
    setCompactSending(true);
    setCompactError('');
    const generation = compactGeneration.current;
    try {
      await source.command({ type: 'chat_compact', session_id: sessionId }, 'chat_compact_ack', 15000);
      if (compactGeneration.current === generation) confirm('Compact command sent. Progress and result appear in the agent terminal.', inTerminal);
    } catch (cause) {
      if (compactGeneration.current === generation) setCompactError(reason(cause, 'Could not compact context. Try again.'));
    } finally {
      setCompactSending(false);
      compactTrigger.current?.focus();
    }
  };

  useEffect(() => {
    if (!connected || !approvals || !sessionId) { setTrust(null); return; }
    let active = true;
    const refresh = () => {
      loadTrust(source, { sessionId }).then((next) => { if (active) setTrust(next); }).catch(() => undefined);
    };
    refresh();
    window.addEventListener(TRUST_CHANGED_EVENT, refresh);
    return () => { active = false; window.removeEventListener(TRUST_CHANGED_EVENT, refresh); };
  }, [source, connected, Boolean(approvals), sessionId, connectionRevision]);

  const levels = effortOnLaunch || effortChat ? currentModel?.reasoningEffort?.levels ?? [] : [];
  const effort = effortChoice && effortChoice.agent === agent && effortChoice.model === model &&
    levels.includes(effortChoice.value) ? effortChoice.value : undefined;
  // No level picked: the agent runs its model's own default, so show that level by name.
  const effortDefault = currentModel?.reasoningEffort?.default;
  const effortShown = effort ? effortLabel(effort) : effortDefault ? effortLabel(effortDefault) : 'Default';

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
    // A level that was taken closes the menu; one that was not says why in it.
    if (!effortChat) { setEffortChoice(value ? { agent, model, value } : undefined); setMenu(null); return; }
    setEffortSaving(true);
    try {
      const reply = await source.command(
        { type: 'chat_effort', session_id: effortChat, agent, model, effort: value || null },
        'chat_effort_ack',
      );
      setEffortChoice(typeof reply.effort === 'string' ? { agent, model, value: reply.effort } : undefined);
      setMenu(null);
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
    // The CLIs and sign-ins of a WSL distro are its own, so its chats list that distro's models.
    const where = runOrigin.startsWith('wsl:') ? runOrigin : undefined;
    setCatalogAgents(null);
    setAgentFound(null);
    const load = source.modelCatalog ? source.modelCatalog(where, agentsRevision > 0) : source.models(where).then((list): ModelCatalog => ({ models: list, notes: {} }));
    load.then((catalog) => { if (active) { setModels(catalog.models); setModelNotes(catalog.notes); setCatalogAgents(catalog.agents ?? null); setAgentFound(catalog.agentFound ?? null); } })
      .catch((error: Error) => { if (active) setModelsError(`Could not load the model list: ${reason(error, 'no answer')}. The agent's default model is used.`); });
    return () => { active = false; };
  }, [source, connectionRevision, runOrigin, agentsRevision]);
  useEffect(() => {
    if (!connected) return;
    let active = true;
    setGenericClis(null);
    source.command({ type: 'generic_clis', ...(runOrigin.startsWith('wsl:') ? { origin: runOrigin } : {}) }, 'generic_clis', 5000)
      .then((reply) => {
        // The daemon answers with `clis` of { id, name, binary, installed } (older builds: `specs` with `label`).
        const raw = Array.isArray(reply.clis) ? reply.clis : Array.isArray(reply.specs) ? reply.specs : [];
        if (active) {
          setGenericClis((raw as { id: string; name?: string; label?: string; binary: string; installed: boolean }[])
            .filter((s) => s.installed)
            .map((s) => ({ id: s.id, label: s.name || s.label || s.binary, binary: s.binary, installed: s.installed })));
        }
      })
      .catch(() => { if (active) setGenericClis([]); });
    return () => { active = false; };
  }, [source, connectionRevision, runOrigin, agentsRevision]);
  useEffect(() => {
    if (!connected || !chips) return;
    let active = true;
    source.command({ type: 'profiles' }, 'profiles', 5000)
      .then((reply) => {
        if (active && Array.isArray(reply.profiles)) setProfiles(reply.profiles as ProviderProfile[]);
      })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, chips, connectionRevision, profilesHeard]);

  useEffect(() => {
    setDictAvailable(false);
    if (!connected) return;
    let active = true;
    source.command({ type: 'dictation_status' }, 'dictation_status', 5000)
      .then((reply) => {
        if (!active) return;
        setDictAvailable(reply.engine_available === true);
        const model = (reply.config as { model?: unknown } | undefined)?.model;
        if (typeof model === 'string' && model) setDictModel(model);
      })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, connectionRevision]);

  // A recording never outlives the message box: leaving stops the microphone.
  useEffect(() => () => {
    const live = recorder.current;
    if (!live) return;
    live.discard = true;
    window.clearTimeout(live.timer);
    if (live.media.state !== 'inactive') live.media.stop();
  }, []);

  const startDictation = async () => {
    setDictError('');
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') {
      setDictError('This window cannot record audio. Update Noyce, or type your message instead.');
      return;
    }
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    } catch (cause) {
      setDictError(micError(cause));
      return;
    }
    const media = new MediaRecorder(stream);
    const live = { media, chunks: [] as Blob[], discard: false, timer: 0 };
    media.ondataavailable = (e) => { if (e.data.size > 0) live.chunks.push(e.data); };
    media.onstop = () => {
      stream.getTracks().forEach((track) => track.stop());
      window.clearTimeout(live.timer);
      if (recorder.current === live) recorder.current = null;
      setDictRecording(false);
      if (live.discard) return;
      const blob = new Blob(live.chunks, { type: media.mimeType || 'audio/webm' });
      if (blob.size === 0) { setDictError('Nothing was recorded. Check that your microphone is not muted, then try again.'); return; }
      setDictBusy(true);
      void audioBase64(blob)
        .then((audio) => source.command({ type: 'dictation_transcribe', target: 'composer', audio, mime: blob.type }, 'dictation_transcript', 120000))
        .then((r) => {
          const said = typeof r.transcript === 'string' ? r.transcript.trim() : '';
          if (said) setDictDraft(said);
          else setDictError('No speech was heard in the recording. Speak closer to the microphone and try again.');
        })
        .catch((cause: Error) => setDictError(`Could not transcribe the recording: ${reason(cause, 'Noyce did not answer')}. Try again, or type your message.`))
        .finally(() => setDictBusy(false));
    };
    live.timer = window.setTimeout(() => { if (media.state !== 'inactive') media.stop(); }, MAX_RECORDING_MS);
    recorder.current = live;
    media.start();
    setDictRecording(true);
  };

  const stopDictation = (discard: boolean) => {
    const live = recorder.current;
    if (!live) { setDictRecording(false); return; }
    live.discard = discard;
    if (live.media.state !== 'inactive') live.media.stop();
  };

  const agentProfiles = profiles.filter((p) => p.agent === agent);
  const selectedProfile = agentProfiles.find((p) => p.id === profileId);
  // A new chat's account profile lives in the Options menu; SSH machines and terminal agents have none.
  const accountChoice = chips && !agent.startsWith('generic-cli:') && !target?.ssh;
  const optionsSummary = [optionsLabel, accountChoice && selectedProfile ? `Account: ${selectedProfile.label}` : ''].filter(Boolean).join(', ');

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
    if (profileRemoving.current) return false;
    profileRemoving.current = id;
    setRemovingProfile(id);
    setProfileError('');
    try {
      await source.command({ type: 'delete_profile', id }, 'delete_profile_ack', 5000);
      setProfiles((prev) => prev.filter((p) => p.id !== id));
      if (profileId === id) setProfileId(undefined);
      return true;
    } catch (cause) {
      setProfileError(`Could not remove this profile${cause instanceof Error && cause.message ? `: ${cause.message.replace(/\.$/, '')}` : ''}. Nothing changed; try again.`);
      return false;
    } finally {
      profileRemoving.current = '';
      setRemovingProfile('');
    }
  };

  useEffect(() => {
    if (!menu) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) {
        setMenu(null);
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
    caret.current = null;
    setText(value);
  };

  // Offered only in an empty box with nothing under way. Escape hides it until the agent's next turn.
  const [hiddenSuggestion, setHiddenSuggestion] = useState('');
  useEffect(() => { if (running) setHiddenSuggestion(''); }, [running]);
  const offered = suggestion !== hiddenSuggestion && !text && files.length === 0 && !running && !hasQueued
    && !busy && !sending && !sendBlocked && !disabled && !dictRecording && !dictBusy ? suggestion : '';
  const takeSuggestion = () => { put(offered); area.current?.focus(); };

  // The browser pane's Annotate hands its notes to this box: sent through onSend like a typed
  // message, or placed in the box with their pictures attached so they can be checked first.
  useEffect(() => {
    const onHandoff = (event: Event) => {
      const detail = (event as CustomEvent<ComposerHandoff>).detail;
      if (!detail || detail.key !== draftKey || detail.result) return;
      if (detail.mode === 'quote') {
        // Quote from the selection toolbar: at the cursor, keeping what is typed, cursor after it.
        const placed = insertQuote(area.current?.value ?? text, detail.text, caret.current);
        put(placed.text);
        addFiles(detail.files);
        const el = area.current;
        if (el) { el.focus(); el.setSelectionRange(placed.caret, placed.caret); }
        caret.current = { start: placed.caret, end: placed.caret };
        detail.result = Promise.resolve(true);
        return;
      }
      if (detail.mode === 'replace') {
        // An earlier message brought back unchanged is not what was typed: that is set aside.
        const aside = recall.recalled ? recall.end() : null;
        detail.was = aside?.text ?? text;
        if (aside) setFiles(aside.files);
        put(detail.text);
        area.current?.focus();
        detail.result = Promise.resolve(true);
        return;
      }
      if (detail.mode === 'fill') {
        put(text.trim() ? `${text.trimEnd()}\n\n${detail.text}` : detail.text);
        addFiles(detail.files);
        area.current?.focus();
        detail.result = Promise.resolve(true);
        return;
      }
      if (sendBlocked) { detail.result = Promise.reject(new Error('The chat cannot take messages until its setup step is done. Finish the step shown in the chat, then send the notes again.')); return; }
      if (busy || sending) { detail.result = Promise.reject(new Error('The message box is still sending something else. Wait for it to finish, then send the notes again.')); return; }
      detail.result = Promise.resolve(onSend(detail.text, { files: detail.files })).then((ok) => ok !== false);
    };
    window.addEventListener(COMPOSER_HANDOFF, onHandoff);
    return () => window.removeEventListener(COMPOSER_HANDOFF, onHandoff);
  });

  // Grow with the text up to the CSS max height. The browser does it itself (field-sizing); setting
  // the height here on every key moves the whole page and back under a resting pointer.
  useEffect(() => {
    const el = area.current;
    if (!el || CSS.supports('field-sizing', 'content')) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);

  // "/" at the start lists quick actions and the agent's skills and commands; "@word" at the end lists files.
  const slashText = slashQuery(text);
  const slash = slashText !== null && slashDismissed !== text && !recall.recalled;
  const at = recall.recalled ? null : /(?:^|\s)@([^\s@]*)$/.exec(text);
  useEffect(() => {
    if (slash && actions === null) {
      source.command({ type: 'quick_actions', action: 'get' }, 'quick_actions').then((r) => setActions((r.actions as QuickAction[]) || [])).catch(() => setActions([]));
    }
  }, [slash, actions, source]);
  // The agent's own skills and commands depend on the agent, the chat's folder and where it runs.
  const commandsKey = [agent, sessionId ?? '', sessionId ? '' : project ?? '', target?.distro ?? ''].join('\n');
  useEffect(() => {
    if (!slash || !connected || agentCommands.key === commandsKey) return;
    setAgentCommands({ key: commandsKey, items: null, error: '' });
    const where = sessionId ? { session_id: sessionId } : { folder: project };
    source.command({ type: 'agent_commands', agent, ...where, distro: target?.distro || undefined }, 'agent_commands', 15000)
      .then((r) => setAgentCommands((c) => c.key === commandsKey ? { key: commandsKey, items: Array.isArray(r.items) ? r.items as AgentCommand[] : [], error: '', host: r.host === 'protocol' || r.host === 'terminal' ? r.host : null } : c))
      .catch((e: Error) => setAgentCommands((c) => c.key === commandsKey ? { key: commandsKey, items: null, error: reason(e, 'the desktop did not answer') } : c));
  }, [slash, connected, commandsKey, agentCommands.key, source]);
  const commandsReady = agentCommands.key === commandsKey;
  const slashGroups = filterSlash(slashText ?? '', actions, mergeProviderCommands(agent, commandsReady ? agentCommands.items : null));
  const slashChoices = slash ? slashOptions(slashGroups) : [];
  const commandsLoading = slash && connected && !(commandsReady && (agentCommands.items || agentCommands.error));
  const commandsError = slash && commandsReady ? agentCommands.error : '';
  const showSlash = slash && (slashChoices.length > 0 || actions?.length === 0 || commandsLoading || Boolean(commandsError));
  useEffect(() => { setSlashActive(-1); }, [slashText, agentCommands.items]);
  const pickSlash = (value: string) => { put(value); setSlashActive(-1); area.current?.focus(); };
  const query = at?.[1] ?? null;
  useEffect(() => {
    if (query === null || !mention) { setMentions([]); return; }
    let live = true;
    mention(query).then((list) => live && setMentions(list.slice(0, 30))).catch(() => live && setMentions([]));
    return () => { live = false; };
  }, [query, mention]);

  useEffect(() => {
    if (menu === 'folder' && distros === null) {
      source.command({ type: 'wsl_distros' }, 'wsl_distros').then((r) => setDistros((r.distros as { name: string; label: string }[]) || [])).catch(() => setDistros([]));
    }
    // Machines are read each time the menu opens: a Test in Settings may have just passed.
    // The agent menu on a machine names what its last Test found missing there.
    if (menu === 'folder' || (menu === 'agent' && target?.ssh?.id)) {
      loadMachines(source).then(({ machines }) => setSshMachines(machines.filter((m) => m.kind === 'ssh'))).catch(() => setSshMachines([]));
    }
  }, [menu, distros, source, target?.ssh?.id]);

  const addFiles = (incoming: File[]) => {
    if (launching || incoming.length === 0) return;
    const { accepted, errors } = validateAttachmentFiles(files, incoming);
    setFileError(errors.join(' '));
    if (accepted.length > 0) setFiles((prev) => [...prev, ...uniqueNames(prev, accepted)]);
  };

  // A large paste goes back into the words where the cursor is, as if it had been pasted there.
  const putInMessage = (file: File) => {
    const words = pastedText.get(file) ?? '';
    const value = area.current?.value ?? text;
    const start = Math.min(caret.current?.start ?? value.length, value.length);
    const end = Math.min(caret.current?.end ?? value.length, value.length);
    put(value.slice(0, start) + words + value.slice(end));
    setFiles((current) => current.filter((it) => it !== file));
    setFileError('');
    setPasteSaid('');
    area.current?.focus();
    area.current?.setSelectionRange(start + words.length, start + words.length);
    keepCaret();
  };

  // Files of the send in flight: they leave the box at once, but Cancel stays until they are up.
  const [uploading, setUploading] = useState(false);
  const [reading, setReading] = useState<Reading | null>(null);
  const showSchedule = Boolean(canSchedule && (compact || text.trim()));
  // In a narrow composer the less used controls fold into one More menu, so Send always fits.
  const foldExtras = ' bar-extra';
  // A new chat has an Options button already: on a narrow box what folds away goes in there, so
  // there is one three-dot button, not two.
  const optionsHere = !!chips && !!(options || accountChoice);
  const foldedItems = <>
      {compactAvailable && <button type="button" role={optionsHere ? undefined : 'menuitem'} className="menu-item" disabled={compactBlocked} title={compactReason || undefined}
        onClick={() => { setMenu(null); setCompactConfirm(true); }}><Icon name="compact" size={16} /><span className="grow">Compact context</span></button>}
      {dictAvailable && <button type="button" role={optionsHere ? undefined : 'menuitem'} className="menu-item" onClick={() => setMenu('dictate')}><Icon name="mic" size={16} /><span className="grow">Dictate</span></button>}
      {showSchedule && <button type="button" role={optionsHere ? undefined : 'menuitem'} className="menu-item" onClick={() => setMenu('later')}><Icon name="clock" size={16} /><span className="grow">Send later</span></button>}
      {levels.length > 0 && <button type="button" role={optionsHere ? undefined : 'menuitem'} className="menu-item" onClick={() => setMenu('effort')}><Icon name="effort" size={16} /><span className="grow">Thinking effort</span></button>}
  </>;
  const sendNowKeys = keysOf('send-now', useOverrides());
  const sendNowOffered = Boolean(sessionId && source.sendWithReceipt && (running || hasQueued));
  const canSendNow = sendNowOffered && !recall.restoring && Boolean(text.trim() || files.length) && !/^[!/$]/.test(text.trimStart());
  const send = async (dueAt?: number, sendNow = false) => {
    if (busy || sending || recall.restoring || abortRef.current || disabled || (sendBlocked && !dueAt)) return;
    const value = text.trim();
    if (!value && files.length === 0) return;
    setMenu(null);
    setFileError('');
    setCommandNotice(null);
    const listedCommand = commandFor(value, agentCommands.key === commandsKey ? agentCommands.items : null);
    const shellTyped = !listedCommand && shellCommand(value) !== null;
    // A ! command runs now, in an open chat, with nothing attached: scheduled, new-chat and attached sends would reach the agent as raw "!" text.
    const shellMisplaced = shellTyped && (Boolean(dueAt) || files.length > 0 || !sessionId);
    const plan = shellMisplaced
      ? { action: 'explain' as const, notice: `A ! shell command runs now, in an open chat, with nothing attached. It was not sent.` }
      : shellTyped
        ? planShell(value, agentCommands.host ?? null, shellModeSupported(source.connection))
        : dueAt
          ? { action: 'send' as const }
          : listedCommand
            ? planCommand(listedCommand, agentCommands.host ?? null)
            : { action: 'send' as const };
    if (plan.action === 'explain' || plan.action === 'show-limits') {
      // Kept in the box: nothing was sent, and the notice says why and what to do.
      setCommandNotice({ text: plan.notice, terminal: false, limits: plan.action === 'show-limits', reopen: plan.action === 'explain' && sessionId && !shellTyped ? value : undefined });
      return;
    }
    if (plan.action === 'send-and-open-terminal') {
      setCommandNotice(null);
      confirm(plan.notice, inTerminal);
      onOpenTerminal?.();
    }
    const controller = new AbortController();
    abortRef.current = controller;
    restoreLaunchFocus.current = !sessionId && document.activeElement === area.current;
    controller.signal.addEventListener('reading', (event) => {
      const { detail } = event as CustomEvent<Reading>;
      if (detail.missing) setCommandNotice({ text: detail.text, terminal: false, limits: false });
      else setReading(detail);
    });
    const sentText = text;
    const sentFiles = files;
    const result = onSend(plan.action === 'send-shell' ? plan.command : value, { files, shell: plan.action === 'send-shell' ? true : undefined, dueAt, effort: effortOnLaunch ? effort : undefined, profileId: selectedProfile?.id, signal: controller.signal, sendNow });
    // The bubble shows at once, so the box empties at once too; waiting for the host's answer
    // (a relay round trip on the phone) left the sent text sitting there.
    // What was set aside while an earlier message was sent comes back into the box.
    const aside = recall.end();
    put(aside?.text ?? '');
    setFiles((current) => aside ? aside.files : current.filter((file) => !sentFiles.includes(file)));
    setPasteSaid('');
    if (!result) { abortRef.current = null; return; }
    setSending(true);
    setUploading(sentFiles.length > 0);
    let delivered = false;
    let started: Started | undefined;
    try {
      const done = await result;
      delivered = Boolean(done);
      if (typeof done === 'object') started = done;
    } catch {
      delivered = false;
    } finally {
      abortRef.current = null;
      setSending(false);
      setUploading(false);
      setReading(null);
    }
    if (delivered) {
      recall.sent({ text: sentText, files: sentFiles }, started);
      // A new chat's page may empty its box once it starts; what was set aside stays.
      if (!sessionId && aside?.text) drafts.set(draftKey, aside.text);
      return;
    }
    // Not sent (failed or cancelled): give the words back unless something new was typed.
    if ((area.current?.value ?? '') === (aside?.text ?? '')) {
      if (aside) { recall.again(aside, { text: sentText, files: sentFiles }); return; }
      put(sentText);
    } else recall.giveBack({ text: sentText, files: sentFiles });
    setFiles((current) => [...sentFiles.filter((file) => !current.includes(file)), ...current]);
  };

  const menuStyle = { left: 0, bottom: 'calc(100% + 8px)' } as const;
  // Menus open upward from the box: each fits the room above it and scrolls inside (app.css).
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || (menu === null && !slash && !at)) return;
    // Each menu is pinned by its bottom edge: the room is from there up to 8 px below the title bar
    // (a window drag area, with the window's own buttons), or below the top of a panel around the
    // box that clips what overflows it.
    const fit = () => {
      let top = document.querySelector('.titlebar')?.getBoundingClientRect().bottom ?? 0;
      for (let up = el.parentElement; up; up = up.parentElement) {
        if (getComputedStyle(up).overflowY !== 'visible') top = Math.max(top, up.getBoundingClientRect().top);
      }
      el.querySelectorAll<HTMLElement>('.menu').forEach((m) => {
        // Measure the untransformed anchor rather than the menu's own rect, which is shifted while gc-pop animates.
        const anchor = m.offsetParent instanceof HTMLElement ? m.offsetParent : el;
        const bottom = anchor.getBoundingClientRect().top - 8;
        m.style.setProperty('--menu-room', `${Math.max(120, Math.floor(bottom - top - 8))}px`);
      });
    };
    fit();
    window.addEventListener('resize', fit);
    window.addEventListener('scroll', fit, true);
    return () => { window.removeEventListener('resize', fit); window.removeEventListener('scroll', fit, true); };
  }, [menu, slash, Boolean(at), text]);
  // Each menu and popover takes focus on its chosen (or first) control; closing gives it back.
  const menuOpener = usePopoverFocus(menu, () => box.current?.querySelector<HTMLElement>('[data-popover]'), () => (menu === 'folder' ? folderTrigger.current : null));
  // Tab leaves a menu as if from its button, and closes it.
  const menuKeys = (e: React.KeyboardEvent<HTMLElement>) => {
    if (e.key === 'Tab') { menuOpener.current?.focus(); setMenu(null); return; }
    onMenuKey(e);
  };
  const expanded = !compact || focused || menu !== null || text.trim().length > 0 || files.length > 0 || dictRecording || dictBusy || uploading;

  return (
    <div ref={box} style={{ position: 'relative' }}>
      <div className={launching ? 'composer-launch-status' : 'sr-only'} role="status">
        {launching && <>
          <span className="working-dots" aria-hidden="true"><i /><i /><i /></span>
          {repo ? 'Preparing the repository...' : 'Starting the agent...'}
        </>}
      </div>
      {menu !== null && <div className="menu-backdrop" aria-hidden="true" onPointerDown={() => { setMenu(null); }} />}
      {menu === 'agent' && (
        // The menu grows and shrinks upward when More agents opens or closes, so another row
        // slides under the pointer: the second click of a double-click there is not a new choice.
        <div data-popover className="menu agent-menu" style={{ ...menuStyle, width: 360 }} onKeyDown={menuKeys} onClickCapture={(e) => { if (e.detail > 1) e.stopPropagation(); }}>
          <div className="label menu-head"><span className="grow">Agent</span><button type="button" className="menu-close" aria-label="Close menu" onClick={() => { setMenu(null); }}><Icon name="close" size={16} /></button></div>
          {/* Only items, groups and separators belong in a menu: the sheet's title and Close sit above it, and its notes describe the item they are about. */}
          <div role="menu" aria-label="Agent" aria-describedby={switchOff ? `${slashId}-agent-note` : undefined}>
          {switchOff ? <p id={`${slashId}-agent-note`} className="faint menu-text">{switchOff}</p> : <>
          {shownCards.map((card) => {
            const p = limitsForOrigin(limits, card.provider, runOrigin);
            const missing = rowOf(card.provider) === 'disabled';
            const signedOut = target?.ssh?.signedOut?.includes(card.provider) ? `Not signed in on ${target?.label}` : '';
            const sub = missing ? (target?.ssh ? `Not found on ${target?.label}` : 'Not installed') : signedOut || (p ? leftText(p) : noLimitsText(card.name, runWhere));
            return (
            <button key={card.provider} type="button" role="menuitemradio" aria-checked={card.provider === agent} className="menu-item" data-active={card.provider === agent} disabled={missing}
              aria-describedby={card.provider === agent && modelNotes[agent] && !models.some((m) => m.agent === agent) ? `${slashId}-agent-note` : undefined}
              title={missing ? (target?.ssh ? `Install it on ${target?.label}, then press Test for that machine in Settings, Machines.` : catalogAgents?.[card.provider]?.message) : undefined} onClick={() => { onAgent(card.provider, null); if (card.provider === agent) setMenu(null); }}>
              <span className="grow">{card.name}{p?.plan && <span className="sub"> {p.plan}</span>}</span>
              {sub && <span className={`sub left ${leftTone(p?.headline?.leftPct ?? null)}`} title={sub}>{missing || signedOut || /% left$/.test(sub) ? sub : 'No reading yet'}</span>}
              <span style={{ width: 16, color: 'var(--accent)' }}>{card.provider === agent && !model && <Icon name="check" />}</span>
            </button>
            );
          }).flatMap((row, i) => {
            const p = shownCards[i];
            if (p.provider !== agent) return [row];
            const list = models.filter((m) => m.agent === agent);
            // An agent with no models says why (signed out here, not installed in this distro).
            if (list.length === 0 && modelNotes[agent]) {
              return [row, <p key={`${p.provider}:models-note`} id={`${slashId}-agent-note`} className="faint menu-text">{modelNotes[agent]}</p>];
            }
            return [row, list.length > 0 && <div key={`${p.provider}:models`} className="model-list" role="group" aria-label={`${p.name} models`}>{list.map((m) => {
              const picked = m === currentModel;
              return (
              <button key={`${p.provider}:${m.id}`} type="button" role="menuitemradio" aria-checked={picked} className="menu-item model-item" data-active={picked} onClick={() => { onAgent(p.provider, m.id); setMenu(null); }}>
                <span className="grow ellipsis">{modelLabel(m)}</span>
                <span style={{ width: 16, color: 'var(--accent)' }}>{picked && <Icon name="check" />}</span>
              </button>
              );
            })}</div>];
          })}
          {chips && !target?.ssh && pluginAgents.length > 0 && (
            <>
              <hr />
              <div className="label">From plugins</div>
              {pluginAgents.map((a) => {
                const picked = agent === a.agent;
                return (
                  <button key={a.agent} type="button" role="menuitemradio" aria-checked={picked} className="menu-item" data-active={picked} disabled={!a.installed}
                    title={a.installed ? `Runs ${a.command_line}` : `${a.label} is not installed. Install it so ${a.command_line.split(' ')[0]} runs in a terminal, then reopen this menu.`}
                    onClick={() => { onAgent(a.agent, null); setMenu(null); }}>
                    <span className="grow ellipsis">{a.label}{!a.installed && <span className="sub"> Not installed</span>}</span>
                    <span style={{ width: 16, color: 'var(--accent)' }}>{picked && <Icon name="check" />}</span>
                  </button>
                );
              })}
            </>
          )}
          {target?.ssh && (() => {
            const more = moreRemote;
            return more.length > 0 && (
              <>
                <hr />
                <div className="label">Also found on {target.label}</div>
                {more.map((a) => (
                  <button key={a.agent} type="button" role="menuitemradio" aria-checked={agent === a.agent} className="menu-item" data-active={agent === a.agent}
                    title={`Runs ${a.cli} on ${target.label}. Your first message is typed into it once it starts.`}
                    onClick={() => { onAgent(a.agent, null); setMenu(null); }}>
                    <span className="grow ellipsis">{a.name}</span>
                    {target.ssh?.signedOut?.includes(a.agent) && <span className="sub left">Not signed in on {target.label}</span>}
                    <span style={{ width: 16, color: 'var(--accent)' }}>{agent === a.agent && <Icon name="check" />}</span>
                  </button>
                ))}
              </>
            );
          })()}
          {chips && terminalRows.length > 0 && (
            <>
              <hr />
              <div className="label">Other agents (run in a terminal)</div>
              {terminalRows.map((g) => {
                const agentId = terminalId(g);
                const picked = agent === agentId;
                return (
                  <button key={g.id} type="button" role="menuitemradio" aria-checked={picked} className="menu-item" data-active={picked}
                    onClick={() => { onAgent(agentId, null); setMenu(null); }}>
                    <span className="grow ellipsis">{g.label}</span>
                    <span style={{ width: 16, color: 'var(--accent)' }}>{picked && <Icon name="check" />}</span>
                  </button>
                );
              })}
            </>
          )}
          {/* Not before the terminal agents above are known: they would push this away under the pointer. */}
          {chips && (genericClis || moreAgents) && !noAgentFound && missingAgents.length > 0 && (
            <>
              <hr />
              <button type="button" role="menuitem" className="menu-item" aria-expanded={moreAgents} onClick={() => setMoreAgents((open) => !open)}>
                <span className="grow ellipsis">More agents: install {missingAgents.map((a) => a.name).join(', ')}</span>
                <Icon name={moreAgents ? 'chevronDown' : 'chevronRight'} size={14} />
              </button>
              {moreAgents && (
                <div role="group" aria-label="Install commands">
                  {missingAgents.filter((a) => a.install).map((a) => (
                    <p key={a.name} className="faint menu-text install-line"><span className="install-name">{a.name}</span><code>{a.install}</code><span className="install-acts"><CopyButton role="menuitem" text={a.install} label={`Copy the ${a.name} install command`} />{installButton(a.key, a, 'menuitem')}</span></p>
                  ))}
                  <p id={`${slashId}-install-how`} className="faint menu-text">{installHow}</p>
                  {!target?.ssh && <button type="button" role="menuitem" className="menu-item" aria-describedby={`${slashId}-install-how`} onClick={() => setAgentsRevision((n) => n + 1)}><span className="grow">Refresh</span></button>}
                </div>
              )}
            </>
          )}
          {noAgentFound && (
            <div role="group" aria-label="Install commands">
              {installNote('menuitem')}
              {!target?.ssh && <button type="button" role="menuitem" className="menu-item" onClick={() => setAgentsRevision((n) => n + 1)}><span className="grow">Refresh</span></button>}
            </div>
          )}
          </>}
          <hr />
          <button type="button" role="menuitem" className="menu-item" aria-haspopup="dialog" onClick={() => setMenu('limits')}>
            <span className="grow">Limits for every agent</span>
            <Icon name="chevronRight" size={14} />
          </button>
          </div>
        </div>
      )}

      {menu === 'limits' && (
        <div data-popover className="menu limits-pop" role="dialog" aria-label="Limits" tabIndex={-1} style={{ ...menuStyle, width: 340, maxWidth: 'calc(100vw - 32px)' }}>
          <div className="label menu-head"><span className="grow">Limits</span><button type="button" className="menu-close" aria-label="Close limits" onClick={() => setMenu(null)}><Icon name="close" size={16} /></button></div>
          {(limits || []).map((p) => (
            <div key={`${p.provider}:${p.account ?? ''}`} className="lp-agent">
              <div className="lp-name">{p.name}{p.account && <span className="faint"> {p.account}</span>}{p.plan && <span className="faint"> {p.plan}</span>}</div>
              {p.windows.length === 0 && <div className="lp-none">{p.note || 'No limits reported yet.'}</div>}
              {p.windows.map((w, i) => (
                <div key={i} className="lp-row">
                  <span className="lp-label ellipsis" title={w.label}>{w.label}</span>
                  <span className="meter lp-meter" aria-hidden="true">{w.leftPct != null && <span className={leftTone(w.leftPct)} style={{ width: `${Math.round(Math.max(0, Math.min(100, 100 - w.leftPct)))}%` }} />}</span>
                  <span className={`lp-pct ${leftTone(w.leftPct)}`}>{w.leftPct == null ? 'Not reported' : `${Math.round(Math.max(0, Math.min(100, 100 - w.leftPct)))}% used`}</span>
                  {(w.runsOutAt || w.resetsAt) && <span className="lp-when">{[w.resetsAt && `Resets ${when(w.resetsAt)}`, w.runsOutAt && `Runs out ~${when(w.runsOutAt)} (estimate)`].filter(Boolean).join(' · ')}</span>}
                </div>
              ))}
            </div>
          ))}
          <div className="foot">Run-out times are estimates at your current pace.</div>
        </div>
      )}
      {menu === 'folder' && (() => {
        const recentProjects = recentFolders(projects ?? []);
        return (
          <div data-popover className="menu folder-menu-pop" style={{ ...menuStyle, width: 320, maxWidth: 'calc(100vw - 32px)' }} onKeyDown={menuKeys}>
            <div className="label menu-head"><span className="grow">Folder</span><button type="button" className="menu-close" aria-label="Close menu" onClick={() => setMenu(null)}><Icon name="close" size={16} /></button></div>
            <div role="menu" aria-label="Folder">
            <div role="group" aria-label="Folders">
              {target?.ssh && <div className="foot">{recentProjects.length > 0
                ? `Folders on ${target.label} that chats used before. For another folder there, change the machine's folder in Settings, Machines.`
                : `On ${target.label} the agent runs in ${target.ssh.folder}, the folder saved for that machine. To use another folder, change it in Settings, Machines.`}</div>}
              {projects === null
                ? <div className="folder-loading" role="status"><span className="sr-only">Loading recent folders</span>{[0, 1, 2].map((i) => <span key={i} className="sk" aria-hidden="true" />)}</div>
                : !target?.ssh && recentProjects.length === 0 && <div className="foot">{projectsFailed ? 'Noyce could not read your recent folders.' : 'No recent project folders.'}</div>}
              {recentProjects.map(({ project: p, hint }) => (
                <button key={p.folder} type="button" role="menuitemradio" aria-checked={!repo && p.folder === project} className="menu-item" data-active={!repo && p.folder === project} title={p.folder} onClick={() => { onProject?.(p); setMenu(null); }}>
                  <Icon name="folder" /><span className="grow ellipsis">{p.name}{hint && <span className="faint"> {hint}</span>}</span>
                </button>
              ))}
            </div>
            {onBrowse && <button type="button" role="menuitem" className="menu-item" aria-haspopup="dialog" onClick={() => { setMenu(null); folderTrigger.current?.focus(); onBrowse(); }}><span className="grow">Browse folders...</span></button>}
            {onRepository && <button type="button" role="menuitem" className="menu-item" aria-haspopup="dialog" onClick={() => { setMenu(null); folderTrigger.current?.focus(); onRepository(); }}><Icon name="branch" /><span className="grow">Start from a repository...</span></button>}
            <hr />
            <div role="group" aria-labelledby={`${machineIds}-runs-on`}>
            <div className="label" id={`${machineIds}-runs-on`}>Runs on</div>
            <button type="button" role="menuitemradio" aria-checked={!target?.distro && !target?.ssh} className="menu-item" data-active={!target?.distro && !target?.ssh} onClick={() => { onTarget?.({ distro: null, label: 'This computer' }); setMenu(null); }}>
              <Icon name="computer" /><span className="grow">This computer</span>
            </button>
            {distros?.map((d) => (
              <button key={d.name} type="button" role="menuitemradio" aria-checked={target?.distro === d.name} className="menu-item" data-active={target?.distro === d.name} onClick={() => { onTarget?.({ distro: d.name, label: d.label }); setMenu(null); }}>
                <Icon name="terminal" /><span className="grow">{d.label}</span>
              </button>
            ))}
            {/* A disabled item, not a loading skeleton: a menu holds only items (WSL can take seconds on Windows). */}
            {(distros === null || sshMachines === null) && <button type="button" role="menuitem" aria-disabled="true" aria-busy="true" className="menu-item"><span className="grow faint">Looking for more places to run...</span></button>}
            {sshMachines?.map((m) => (
              // A saved machine that cannot take a chat now stays listed with its status and the reason.
              <button key={m.id} type="button" role="menuitemradio" aria-checked={target?.ssh?.id === m.id} aria-disabled={m.blocked ? true : undefined} className="menu-item machine-item" data-active={target?.ssh?.id === m.id} title={`${m.address}:${m.folder}`}
                aria-describedby={m.blocked ? `${machineIds}-why-${m.id}` : undefined}
                onClick={() => { if (m.blocked) return; onTarget?.({ distro: null, label: m.name, ssh: { id: m.id, address: m.address, folder: m.folder || '', agents: m.agents, signedOut: m.signedOut } }); setMenu(null); }}>
                <Icon name={m.status === 'offline' ? 'wifi-off' : 'server'} />
                <span className="grow">
                  <span className="ellipsis">{m.name}</span>
                  {m.blocked && <span className="menu-reason" id={`${machineIds}-why-${m.id}`}>{m.blocked}</span>}
                </span>
                <span className="sub">{m.statusText}</span>
              </button>
            ))}
            {sshMachines?.length === 0 && <div className="foot">To run agents on another machine over SSH, add it in Settings, Machines.</div>}
            </div>
            </div>
          </div>
        );
      })()}

      {menu === 'later' && (
        <div data-popover className="menu" role="dialog" aria-label="Send later" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)', width: 280, maxWidth: 'calc(100vw - 32px)', padding: 12 }}>
          <form onSubmit={(e) => { e.preventDefault(); const t = Date.parse(later); if (t > Date.now()) send(Math.floor(t / 1000)); }}>
            <div className="label menu-head" style={{ padding: 0 }}><span className="grow">Send later</span><button type="button" className="menu-close" aria-label="Close" onClick={() => setMenu(null)}><Icon name="close" size={16} /></button></div>
            <label htmlFor="send-later" className="label" style={{ padding: 0 }}>Send at</label>
            <input id="send-later" type="datetime-local" value={later} onChange={(e) => setLater(e.target.value)} style={{ width: '100%', margin: '8px 0' }} />
            <button type="submit" className="btn primary" style={{ width: '100%' }} disabled={!text.trim() || !(Date.parse(later) > Date.now())}>Schedule message</button>
          </form>
        </div>
      )}

      {menu === 'approvals' && approvals && (
        <div data-popover className="menu chat-approval-menu" role="dialog" aria-label="Approval settings" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)', width: 320, maxWidth: 'calc(100vw - 32px)' }}>
          <div className="label menu-head" style={{ padding: 0 }}>
            <span className="grow">Approval settings</span>
            <button type="button" className="menu-close" aria-label="Close" onClick={() => setMenu(null)}><Icon name="close" size={16} /></button>
          </div>
          {trust?.projectFolder && (
            <div className="approval-trust-row">
              <span className="sub">Mode: <strong>{trustTitle(trust.level ?? 'ask')}</strong></span>
              <button type="button" className="btn sm" onClick={() => { setMenu(null); openProjectTrust(trust.projectFolder, project || undefined); }}>Change</button>
            </div>
          )}
          <strong>{approvalHelp(trust?.level ?? null).title}</strong>
          <p>{approvalHelp(trust?.level ?? null).text}</p>
          <button type="button" className="btn" onClick={() => { setMenu(null); approvals.onOpenTerminal(); }}>Review in agent terminal</button>
          {approvals.managed && <button type="button" className="btn" onClick={() => { setMenu(null); approvals.onEndSession(); }}>End agent session to clear approvals</button>}
        </div>
      )}

      {showSlash && (() => {
        let index = 0;
        const option = (key: string, label: string, detail: string, value: string, tag = '') => {
          const i = index++;
          return (
            <button key={key} id={`${slashId}-${i}`} type="button" role="option" aria-selected={slashActive === i} data-active={slashActive === i} data-slash-index={i}
              className="menu-item slash-item" title={detail || undefined} onClick={() => pickSlash(value)}>
              <span className="grow"><span className="ellipsis">{label}</span>{detail && <span className="sub ellipsis">{detail}</span>}</span>
              {tag && <span className="badge-pill slash-tag">{tag}</span>}
            </button>
          );
        };
        return (
          <div className="menu slash-menu" style={{ ...menuStyle, width: 400, maxWidth: 'calc(100vw - 16px)' }}>
            {/* Only options and their headings sit in the listbox; loading and Retry come after it. */}
            <div id={slashId} role="listbox" aria-label="Quick actions, skills and commands">
            {(slashGroups.actions.length > 0 || actions?.length === 0) && <div className="label">Quick actions</div>}
            {slashGroups.actions.map((a) => option(`a:${a.id}`, a.label, '', a.prompt))}
            {actions?.length === 0 && <div className="foot">No quick actions yet. Add them in Settings.</div>}
            {slashGroups.skills.length > 0 && <div className="label">Skills</div>}
            {slashGroups.skills.map((c) => option(`s:${c.name}`, slashLabel(c), c.description, c.insert, slashTag(c)))}
            {slashGroups.commands.length > 0 && <div className="label">Commands</div>}
            {slashGroups.commands.map((c) => option(`c:${c.name}`, slashLabel(c), c.description, c.insert, slashTag(c)))}
            </div>
            <LoadingState loading={commandsLoading} error={commandsError || undefined} what="this agent's skills and commands" compact
              recovery={commandsRecovery(commandsError)} onRetry={() => setAgentCommands({ key: '', items: null, error: '' })}
              skeleton={<SkRows n={2} icon={false} />} />
          </div>
        );
      })()}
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
        className={`composer${disabled ? ' is-disabled' : ''}`}
        data-launching={launching || undefined}
        data-compact={compact ? 'true' : undefined}
        data-expanded={expanded ? 'true' : undefined}
        data-dragging={dragging ? 'true' : undefined}
        onFocus={(e) => { if (!(e.target instanceof Element && e.target.closest('.composer-limit-row'))) setFocused(true); }}
        onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocused(false); }}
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
        {chips && (() => {
          // One chip for where the chat starts: the folder (or repository) and, away from this computer, where it lives.
          const place = target?.label || 'This computer';
          const away = Boolean(target?.distro || target?.ssh);
          const shown = repo || projects?.find((p) => p.folder === project)?.name || (project ? project.split(/[\\/]/).filter(Boolean).pop() : 'Choose a folder');
          return (
            <div className="chips" inert={launching}>
              <button type="button" ref={folderTrigger} className="chip" aria-haspopup="menu" aria-expanded={menu === 'folder'} aria-label={`${repo ? 'Repository' : 'Folder'}: ${shown} on ${place}`}
                onClick={() => setMenu(menu === 'folder' ? null : 'folder')}>
                <Icon name={repo ? 'branch' : 'folder'} size={15} /><span className="ellipsis">{shown}</span>
                {away && <span className="chip-place ellipsis">{place}</span>}
                <Icon name="chevronDown" size={13} />
              </button>
            </div>
          );
        })()}
        {files.length > 0 && (
          <ul className="attachments" aria-label="Attached files" inert={launching}>
            {files.map((f, i) => (
              <li key={`${f.name}-${f.size}-${i}`} className="attachment" data-paste={pastedText.has(f) || undefined}>
                {onPreviewFile ? (
                  <button type="button" className="attach-preview" aria-label={`Preview ${f.name}`} onClick={() => onPreviewFile(f)}>
                    <AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span>
                  </button>
                ) : (
                  <><AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span></>
                )}
                {pastedText.has(f) && <button type="button" className="attach-inline" aria-label={`Put it in the message: ${f.name}`} onClick={() => putInMessage(f)}>Put it in the message</button>}
                <button type="button" className="icon-btn" aria-label={`Remove ${f.name}`} onClick={() => { setFiles(files.filter((_, j) => j !== i)); setFileError(''); }}><Icon name="close" size={13} /></button>
              </li>
            ))}
          </ul>
        )}
        {fileError && <p className="composer-file-error error" role="alert">{fileError}</p>}
        <span className="sr-only" role="status">{pasteSaid}</span>
        <span className="sr-only" role="status">{recall.said}</span>
        {recall.restoring && <p className="small faint" role="status">Bringing back the attached files...</p>}
        {shellQuery(text) !== null && (
          <div className="composer-command-notice" role="status">
            <p>
              <strong>! Shell mode</strong>{' '}
              Asks the agent to run it in this chat's working directory through its own sandbox and approvals.
            </p>
          </div>
        )}
        {commandNotice && (
          <div className="composer-command-notice" role="status">
            <p>{commandNotice.text}</p>
            {commandNotice.limits && (current ? (
              <ul className="command-limits">
                {current.windows.length === 0 && <li>{current.note || 'No limits reported yet.'}</li>}
                {current.windows.map((w, i) => <li key={i}><span className="grow">{w.label}</span><span>{w.leftPct == null ? 'No reading' : `${Math.round(w.leftPct)}% left`}</span>{(w.runsOutAt || w.resetsAt) && <span className="faint">{w.runsOutAt ? ` runs out ~${when(w.runsOutAt)}` : ` resets ${when(w.resetsAt)}`}</span>}</li>)}
              </ul>
            ) : <p className="faint">{noLimitsText(agentCard?.name || agent, runWhere)}</p>)}
            {(commandNotice.reopen || commandNotice.terminal) && <span className="row">
              {commandNotice.reopen && <button type="button" className="btn primary sm" disabled={reopening} onClick={() => reopen(commandNotice.reopen!)}>{reopening ? 'Reopening...' : 'Reopen in terminal'}</button>}
              {commandNotice.terminal && <button type="button" className="btn sm" onClick={() => onOpenTerminal?.()}>Open in terminal</button>}
            </span>}
            <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" onClick={() => setCommandNotice(null)}><Icon name="close" size={15} /></button>
          </div>
        )}
        {sending && uploading && <div className="composer-upload-status"><span role="status">{!connected ? 'Reconnecting before upload...' : reading?.text ?? 'Uploading files...'}</span>{reading?.skip && <button type="button" className="btn sm" title="The agent can start now. It is told that Noyce is still reading this file." onClick={reading.skip}>Send now</button>}<button type="button" className="btn sm" aria-label="Cancel upload" onClick={() => abortRef.current?.abort()}>Cancel</button></div>}
        {modelsError && <p className="composer-file-error error" role="alert">{modelsError}</p>}
        {compact && limitLow && currentLeftPct != null && (
          <div className="composer-limit-row">
            <button
              type="button"
              className={`composer-limit-warn ${limitTone}`}
              data-testid="composer-limit-warning"
              aria-label={`${agentDisplayName} limit warning: ${Math.round(currentLeftPct)}% left. Open agent and limits menu`}
              onClick={() => setMenu(menu === 'agent' ? null : 'agent')}
            >
              <span className="limit-dot" aria-hidden="true" />
              <span>{Math.round(currentLeftPct)}% left</span>
            </button>
          </div>
        )}
        {chips && noAgentFound ? (
          // Nothing can start a chat here: one card with the install commands instead of the box.
          <section className="agent-setup" aria-labelledby={`${slashId}-setup`}>
            <h2 id={`${slashId}-setup`}>Set up an agent</h2>
            {installNote()}
            {!target?.ssh && <button type="button" className="btn outline" onClick={() => setAgentsRevision((n) => n + 1)}>Refresh</button>}
          </section>
        ) : <>
        {offered && <div className="suggestion-use">
          <button type="button" tabIndex={-1} aria-label="Tab: use the suggested message" onMouseDown={(e) => e.preventDefault()} onClick={takeSuggestion}>
            {matchMedia('(pointer: coarse)').matches ? 'Use' : <kbd>Tab</kbd>}
          </button>
        </div>}
        <textarea
          id="composer-input"
          ref={area}
          rows={1}
          disabled={disabled || launching}
          aria-label="Message"
          placeholder={offered || placeholder}
          data-suggested={offered ? '' : undefined}
          aria-describedby={offered ? `${slashId}-suggested` : undefined}
          onChange={(e) => { setText(e.target.value); keepCaret(); }}
          onSelect={keepCaret}
          onBlur={keepCaret}
          onPaste={(e) => {
            const pasted = Array.from(e.clipboardData.files);
            if (pasted.length) { e.preventDefault(); addFiles(pasted); return; }
            const words = e.clipboardData.getData('text/plain');
            if (!isLargePaste(words)) return;
            e.preventDefault();
            const file = pasteFile(words, files);
            addFiles([file]);
            setPasteSaid(`The paste is attached as ${file.name}. Put it in the message puts the words in the box instead.`);
          }}
          aria-controls={showSlash ? slashId : undefined}
          aria-activedescendant={showSlash && slashActive >= 0 ? `${slashId}-${slashActive}` : undefined}
          onKeyDown={(e) => {
            if (!e.nativeEvent.isComposing && canSendNow && shortcutFor(e, ['send-now'])) {
              e.preventDefault();
              void send(undefined, true);
              return;
            }
            if (offered && !e.nativeEvent.isComposing) {
              if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) { e.preventDefault(); takeSuggestion(); return; }
              if (e.key === 'Escape') { e.preventDefault(); setHiddenSuggestion(offered); return; }
            }
            if (showSlash && !e.nativeEvent.isComposing) {
              const count = slashChoices.length;
              if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && count > 0) {
                e.preventDefault();
                const next = slashActive < 0 ? (e.key === 'ArrowDown' ? 0 : count - 1) : (slashActive + (e.key === 'ArrowDown' ? 1 : -1) + count) % count;
                setSlashActive(next);
                box.current?.querySelector(`[data-slash-index="${next}"]`)?.scrollIntoView({ block: 'nearest' });
                return;
              }
              if (e.key === 'Tab' && !e.shiftKey && count > 0) { e.preventDefault(); pickSlash(slashChoices[Math.max(slashActive, 0)]); return; }
              if (e.key === 'Escape') { e.preventDefault(); setSlashDismissed(text); return; }
            }
            if (recall.keyDown(e, menu !== null || showSlash || (mentions.length > 0 && Boolean(at)))) return;
            if (e.key === 'Enter' && !e.shiftKey) {
              if (e.nativeEvent.isComposing) return;
              e.preventDefault();
              if (e.repeat) return;
              if (showSlash && !shouldSendSlashOnEnter(text, slashChoices, slashActive)) {
                const choice = slashActive >= 0 ? slashChoices[slashActive] : slashChoices[0];
                if (choice) { pickSlash(choice); return; }
              }
              send();
              sentFrom(area.current);
            }
          }}
        />
        <span id={`${slashId}-suggested`} className="sr-only" role="status">{offered && `Suggested message: ${offered}. Press Tab to edit it.`}</span>
        <input className="control-file" ref={picker} type="file" multiple hidden onChange={(e) => { addFiles(Array.from(e.target.files || [])); e.target.value = ''; }} />
        <fieldset className="bar" disabled={launching} aria-label="Composer controls">
          <button type="button" className="icon-btn attach-btn" aria-label="Attach files" onClick={() => picker.current?.click()}><Icon name="attach" size={17} /></button>
          {/* Logo and model only; limits are in the menu it opens. No agent says which model its default is. */}
          <button type="button" className="model-btn" aria-haspopup="menu" aria-expanded={menu === 'agent'}
            aria-label={modelDisplayName ? `${agentDisplayName}: ${modelDisplayName}` : `${agentDisplayName}${modelUnpicked ? ', default model' : ''}`}
            onClick={() => setMenu(menu === 'agent' ? null : 'agent')}>
            <AgentMark agent={agent} name={agentDisplayName} size={16} />
            <span className="ellipsis">{shortModelName(modelDisplayName) || agentDisplayName}{modelUnpicked && <span className="sub"> Default model</span>}</span>
            <Icon name="chevronDown" size={14} />
          </button>
          {compactAvailable && <button type="button" className={`icon-btn${foldExtras}`} ref={compactTrigger}
            aria-label="Compact context" title={compactReason || 'Compact context'} disabled={compactBlocked}
            onClick={() => setCompactConfirm(true)}><Icon name="compact" size={17} /></button>}
          {levels.length > 0 && <button type="button" className="model-btn effort-btn bar-extra"
            aria-label={`Thinking effort: ${effortShown}`}
            title={effort || !effortDefault ? `Thinking effort: ${effort ? effortShown : "the model's default"}` : `Thinking effort: ${effortShown}, the model's default, unless the agent's own settings choose another`}
            aria-haspopup="dialog" aria-expanded={menu === 'effort'} onClick={() => setMenu(menu === 'effort' ? null : 'effort')}>
            <Icon name="effort" size={17} /><span className="ellipsis effort-label">{effortShown}</span>
          </button>}
          {menu === 'effort' && levels.length > 0 && <div data-popover role="dialog" aria-label="Thinking effort"
            className="menu effort-menu" style={{ ...menuStyle, maxWidth: 'calc(100vw - 32px)' }}>
            <label className="label">{currentModel?.name}
              <Select aria-label="Thinking effort" value={effort ?? ''} disabled={effortSaving}
                onValueChange={(nextValue) => { void chooseEffort(nextValue); }}>
                <SelectOption value="">Provider default{currentModel?.reasoningEffort?.default ? ' · ' + effortLabel(currentModel.reasoningEffort.default) : ''}</SelectOption>
                {levels.map((level) => <SelectOption key={level} value={level}>{effortLabel(level)}</SelectOption>)}
              </Select>
            </label>
            {effortChat && <p className="faint small">Applies the next time this chat resumes.</p>}
            {effortError && <p className="error" role="alert">{effortError}</p>}
          </div>}
          {menu === 'profile' && chips && <div data-popover role="dialog" aria-label="Account profile"
            className="menu effort-menu profile-pop" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)' }}>
            <p className="profile-intro">Run this agent with another sign-in, such as a work account. Each profile is its own config folder where the agent's CLI keeps its login. <a href="https://noyce.dev/docs/account-profiles" target="_blank" rel="noopener noreferrer">Learn more</a></p>
            <label className="profile-field"><span>Profile for this chat</span>
              <Select aria-label="Account profile" value={selectedProfile?.id ?? ''} disabled={profileSaving}
                onValueChange={(nextValue) => setProfileId(nextValue || undefined)}>
                <SelectOption value="">Default sign-in</SelectOption>
                {agentProfiles.map((p) => (
                  <SelectOption key={p.id} value={p.id}>
                    {p.label} ({profileState(p).label})
                  </SelectOption>
                ))}
              </Select>
            </label>
            {selectedProfile && profileState(selectedProfile).help && <p className="faint small" role="status">{profileState(selectedProfile).help}</p>}
            <p className="faint small">A chat keeps the profile it starts with, also when it resumes. To use another account, start a new chat.</p>
            {selectedProfile && <div className="profile-current">
              <span className="faint small ellipsis" title={selectedProfile.config_root}>{selectedProfile.config_root}</span>
              <button type="button" className="icon-btn danger" aria-label={`Remove the profile ${selectedProfile.label}`} title="Remove" disabled={removingProfile !== ''} onClick={() => setAskRemove(selectedProfile)}><Icon name="trash" size={15} /></button>
            </div>}
            <div className="profile-new" role="group" aria-label="Add a profile">
              <div className="profile-new-head">Add a profile</div>
              <label className="profile-field"><span>Name</span>
                <input type="text" placeholder="Work" value={profileLabel} onChange={(e) => setProfileLabel(e.target.value)} disabled={profileSaving} />
              </label>
              <label className="profile-field"><span>Config folder</span>
                <input type="text" placeholder="C:\Users\you\.claude-work" value={profileRoot} onChange={(e) => setProfileRoot(e.target.value)} disabled={profileSaving} />
              </label>
              <div className="profile-actions">
                <button type="button" className="btn outline" disabled={profileSaving}
                  onClick={() => { setMenu(null); profileTrigger.current?.focus(); }}>Done</button>
                <button type="button" className="btn primary" disabled={profileSaving || !profileLabel.trim() || !profileRoot.trim()}
                  title={!profileLabel.trim() || !profileRoot.trim() ? 'Enter a name and a config folder first' : undefined}
                  onClick={() => { void saveProfile(); }}>{profileSaving ? 'Adding...' : 'Add profile'}</button>
              </div>
            </div>
            {profileError && <p className="error" role="alert">{profileError}</p>}
          </div>}
          {planModeControl}
          <span className="grow" />
          {dictAvailable && <button type="button" className={`btn sm dictate-btn${foldExtras}`} aria-haspopup="dialog" aria-expanded={menu === 'dictate'}
            aria-label={dictRecording ? 'Recording...' : 'Dictate'} onClick={() => setMenu(menu === 'dictate' ? null : 'dictate')}>
            <Icon name="mic" size={16} /><span className="dictate-label">{dictRecording ? 'Recording...' : 'Dictate'}</span>
          </button>}
          {menu === 'dictate' && dictAvailable && (
            <div data-popover role="dialog" aria-label="Local dictation" className="menu effort-menu" style={{ ...menuStyle, maxWidth: 'calc(100vw - 32px)' }}>
              <label className="label">Local speech model
                <Select aria-label="Local speech model" value={dictModel} disabled={dictRecording || dictBusy} onValueChange={(nextValue) => {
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
                  <button type="button" className="btn sm primary" disabled={dictBusy} onClick={() => { void startDictation(); }}>{dictBusy ? 'Transcribing...' : 'Press to talk'}</button>
                ) : (
                  <>
                    <button type="button" className="btn sm primary" onClick={() => stopDictation(false)}>Stop &amp; transcribe</button>
                    <button type="button" className="btn sm" onClick={() => stopDictation(true)}>Cancel</button>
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
              <button type="button" className="btn sm" onClick={() => { stopDictation(true); setMenu(null); }}>Done</button>
            </div>
          )}
          {approvals && (
            <button
              type="button"
              className="icon-btn approvals-btn"
              data-trust={trust?.level ?? 'ask'}
              aria-label="Approval settings"
              aria-haspopup="dialog"
              aria-expanded={menu === 'approvals'}
              title={`Approval settings · ${trustTitle(trust?.level ?? 'ask')}`}
              onClick={() => setMenu(menu === 'approvals' ? null : 'approvals')}
            >
              <Icon name="shield" size={17} />
              {trust?.level && trust.level !== 'ask' && <span className="trust-dot" aria-hidden="true" />}
            </button>
          )}
          {!optionsHere && <button type="button" className="icon-btn bar-more" ref={moreTrigger} aria-label="More actions"
            aria-haspopup="menu" aria-expanded={menu === 'more'} onClick={() => setMenu(menu === 'more' ? null : 'more')}><Icon name="more" size={17} /></button>}
          {menu === 'more' && <div data-popover role="menu" aria-label="More actions" className="menu" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)', width: 220, maxWidth: 'calc(100vw - 32px)' }}>
            {foldedItems}
          </div>}
          {showSchedule && (
            <button type="button" className={`icon-btn schedule-btn${foldExtras}`} aria-label="Send later" aria-haspopup="dialog" aria-expanded={menu === 'later'} onClick={() => setMenu(menu === 'later' ? null : 'later')}><Icon name="clock" size={17} /></button>
          )}
          {optionsHere && <button type="button" className="btn sm profile-btn options-btn" ref={profileTrigger}
            aria-label={optionsSummary ? `Options: ${optionsSummary}` : 'Options'} data-active={optionsSummary ? 'true' : undefined}
            aria-haspopup="dialog" aria-expanded={menu === 'options' || menu === 'profile'} onClick={() => setMenu(menu === 'options' ? null : 'options')}>
            <Icon name="more" size={16} /><span className="profile-label ellipsis">{optionsSummary || 'Options'}</span>
          </button>}
          {menu === 'options' && chips && <div data-popover role="dialog" aria-label="Options" className="menu effort-menu options-pop" style={{ right: 0, left: 'auto', bottom: 'calc(100% + 8px)' }}>
            <div className="label menu-head"><span className="grow">Options</span><button type="button" className="menu-close" aria-label="Close" onClick={() => { setMenu(null); profileTrigger.current?.focus(); }}><Icon name="close" size={16} /></button></div>
            {typeof options === 'function' ? options(startable) : options}
            {accountChoice && <button type="button" className="menu-item" aria-haspopup="dialog" onClick={() => setMenu('profile')}>
              <Icon name="user" size={16} /><span className="grow">Account</span><span className="sub ellipsis">{selectedProfile ? selectedProfile.label : 'Default sign-in'}</span><Icon name="chevronRight" size={14} />
            </button>}
            <div className="options-folded">{foldedItems}</div>
          </div>}
          {sendNowOffered && (
            <button type="button" className="icon-btn send-now-btn" data-idle={!canSendNow || undefined} aria-keyshortcuts={sendNowKeys ? ariaKeys(sendNowKeys) : undefined} aria-label="Send now" title={`Send now${inBrackets(sendNowKeys)}: jumps the queue and may interrupt the current turn.`}
              aria-describedby={sendBlocked ? sendBlockedBy : undefined} disabled={busy || sending || recall.restoring || sendBlocked || disabled} onClick={() => void send(undefined, true)}><Icon name="send-now" size={17} /></button>
          )}
          {running && !text.trim() && files.length === 0 && onStop ? (
            <button type="button" className="send stop" aria-label={stopping ? 'Stopping...' : 'Stop the agent'} title={stopping ? 'Stopping...' : undefined} disabled={stopping} onClick={onStop}><span className="stop-square" /></button>
          ) : (
            <button type="button" className="send" aria-label={running ? 'Queue message' : 'Send'} aria-describedby={sendBlocked ? sendBlockedBy : undefined} disabled={(!text.trim() && files.length === 0) || busy || sending || recall.restoring || sendBlocked || disabled} onClick={() => send()}><Icon name="send" size={17} /></button>
          )}
        </fieldset>
        </>}
      </div>
      <Toast of={ownToast} />
      {compactSending && <div className="small faint" role="status">Sending compact command...</div>}
      {compactError && <p className="error small" role="alert">{compactError}</p>}
      {askRemove && <Confirm title={`Remove the profile ${askRemove.label}?`}
        body="Noyce forgets this account's name and folder. The folder itself, its sign-in and its chats stay, so you can add it again."
        action="Remove" onConfirm={() => { setAskRemove(null); void removeProfile(askRemove.id); }} onCancel={() => setAskRemove(null)} />}
      {compactConfirm && <Confirm title="Compact context?" tone="primary"
        body="Ask the agent to summarize its context. This can use your agent quota. Noyce keeps your conversation history."
        action="Compact now" disabled={compactBlocked}
        onConfirm={compactContext}
        onCancel={() => { setCompactConfirm(false); (compactTrigger.current?.checkVisibility() ? compactTrigger : optionsHere ? profileTrigger : moreTrigger).current?.focus(); }} />}
    </div>
  );
}
