// A conversation: readable centred column, quiet tool activity, approvals and the
// run-out switch inline, and the overview panel on the right.
import { dotState } from '../data/activity';
import { addPaneChoices } from './addPaneChoices';
import { highlightLines, isCode } from '../ui/highlight';
import MarkdownIt from 'markdown-it';
import { type CSSProperties, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { limitsForOrigin, originOfWorkspace } from '../data/limits-origin';
import { CHAT_PAGE, type Approval, type Change, type GitBranch, type Chat as ChatT, type Message, type Model, type ProviderLimits, type Source } from '../data/source';
import { ago, stamp, when, reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { Confirm } from '../ui/Confirm';
import { CopyButton, copyText } from '../ui/Copy';
import { useRefreshOnReturn } from '../ui/live';
import { LoadingState, SkChat, SkInline } from '../ui/Skeleton';
import { Resizer, useStoredWidth } from '../ui/Resizer';
import { WorkspaceToolControls, WorkspaceToolTabs } from '../ui/WorkspaceToolTabs';
import { GRID_LIMIT, type ToolName, type WorkspacePane } from '../ui/workspace-layout';
import { BrowserPane, desktopBrowser, type BrowserReply, type BrowserRequest } from '../ui/BrowserPane';
import { allowedBrowserUrl } from '../ui/browser-tabs.mjs';
import { PreviewPorts } from '../ui/PreviewPorts';
import { DiffView } from '../ui/DiffView';
import { ConflictsSection } from '../shell/ConflictsSection';
import { ProofSection } from '../ui/ProofSection';
import { GitPane } from '../ui/GitPane';
import { DockTargets, MovePaneControl, OverviewDivider, OverviewLayout, paneLabels, PaneDragHandle, SplitDividers, startPaneDrag, usePaneDrop, useSplitPanes, type useWorkspaceLayout } from '../ui/WorkspaceLayout';
import { Composer } from '../shell/Composer';
import { BrowserSection } from '../shell/BrowserSection';
import { DeviceSection } from '../shell/DeviceSection';
import { OrchestrationSection } from '../shell/OrchestrationSection';
import { WorkerOfBanner, WorkersSection } from '../shell/WorkersSection';
import { SessionToolbar } from '../shell/SessionToolbar';
import { TasksSection } from '../shell/TasksSection';
import { PrLoopSection } from '../ui/PrPanel';
import { WorktreeSetupPanel } from '../shell/WorktreeSetupPanel';
import type { WorkspaceBridge } from '../shell/Search';
import { changesFromFiles, changesFromStatus, diffStats } from '../data/local';
import { Attachments, followLink, onlyWebLinks, openWorkspaceFile, splitAttachments, ActionsSection, ArtifactsSection, FilesSection, FileView, mentionFiles, previewLocalFile, QueueSection, SetupNotice, SourcesSection, TerminalPane, toPreview, useSetup, withAttachments, type Preview } from './ChatTools';

// html: false escapes any HTML in agent output, so rendering it is safe.
// Code blocks in replies get the same colors as files.
const md = new MarkdownIt({ html: false, linkify: true, breaks: false, highlight: (code, lang) => (code.length <= 400_000 && isCode(lang, '') ? highlightLines(code, lang).join('\n') : '') });
onlyWebLinks(md);
const renderInlineCode = md.renderer.rules.code_inline;
md.renderer.rules.code_inline = (tokens, index, options, env, renderer) => {
  const code = renderInlineCode(tokens, index, options, env, renderer);
  const path = tokens[index].content;
  const linkBoundary = tokens.slice(0, index).findLast((token) => token.type === 'link_open' || token.type === 'link_close');
  if (linkBoundary?.type === 'link_open' || !/^[\w.@+=-]+(?:[/\\][\w.@+= -]+)*\.[a-z\d]{1,12}(?::\d+(?::\d+)?)?$/i.test(path)) return code;
  return `<a class="inline-file" data-inline-file href="${md.utils.escapeHtml(path.replace(/\\/g, '/'))}">${code}</a>`;
};
for (const rule of ['fence', 'code_block'] as const) {
  const render = md.renderer.rules[rule];
  md.renderer.rules[rule] = (tokens, index, options, env, renderer) =>
    '<div class="reply-snippet"><div class="snippet-bar"><button type="button" class="btn snippet-copy" aria-label="Copy snippet">Copy</button></div>' +
    render(tokens, index, options, env, renderer) + '</div>';
}

function ReplyMarkdown({ text, thought = false }: { text: string; thought?: boolean }) {
  const html = useMemo(() => ({ __html: md.render(text) }), [text]);
  return <div className={thought ? 'thought md' : 'md'} dangerouslySetInnerHTML={html} onClick={(event) => {
    const target = event.target;
    if (!(target instanceof HTMLButtonElement) || !target.classList.contains('snippet-copy')) return;
    const code = target.closest('.reply-snippet')?.querySelector('pre > code');
    if (!code) return;
    void copyText(code.textContent ?? '').then((ok) => {
      const label = ok ? 'Copied' : 'Could not copy';
      target.textContent = label;
      target.setAttribute('aria-label', label);
      window.setTimeout(() => {
        target.textContent = 'Copy';
        target.setAttribute('aria-label', 'Copy snippet');
      }, 1600);
    });
  }} />;
}

type Step = { id?: string; tool: string; text: string };
type Block =
  | { kind: 'message'; m: Message }
  | { kind: 'thought'; m: Message }
  | { kind: 'tools'; steps: Step[]; images: { id: string; count: number }[] };

/**
 * Tool steps between two messages collapse into one quiet group (with any screenshots they
 * returned); what the agent said while thinking shows as its own quieter paragraph.
 */
const KNOWN_MANAGED = new Map<string, boolean>();

function blocks(messages: Message[]): Block[] {
  const out: Block[] = [];
  for (const m of messages) {
    if (m.role === 'system' || (!m.text.trim() && m.role !== 'tool')) continue;
    if (m.role === 'tool') {
      let group = out[out.length - 1];
      if (group?.kind !== 'tools') { group = { kind: 'tools', steps: [], images: [] }; out.push(group); }
      if (m.tool === 'image') group.images.push({ id: m.id, count: Math.max(1, m.text.split('[Image]').length - 1) });
      else group.steps.push({ id: m.id, tool: m.tool || 'Tool', text: m.text.trim() });
    } else if (m.thought) out.push({ kind: 'thought', m });
    else out.push({ kind: 'message', m });
  }
  return out;
}

function toolLine(steps: Step[]): string {
  const names = [...new Set(steps.map((s) => s.tool))];
  const shown = names.slice(0, 3).join(', ');
  return `${steps.length} ${steps.length === 1 ? 'step' : 'steps'}${shown ? ` · ${shown}` : ''}${names.length > 3 ? ' and more' : ''}`;
}

/** What the agent called, one line each when opened, with the screenshots its tools returned. */
function ToolGroup({ source, steps, images, onOpen }: { source: Source; steps: Step[]; images: { id: string; count: number }[]; onOpen: (p: Preview) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="tool-group">
      {steps.length > 0 && (
        <button type="button" className="tool-line" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
          <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />{toolLine(steps)}
        </button>
      )}
      {open && (
        <ul className="tool-steps">
          {steps.map((s, i) => <li key={i}><b>{s.tool}</b>{s.text && <span className="ellipsis" title={s.text}>{s.text}</span>}</li>)}
        </ul>
      )}
      {images.map((img) => <HistoryImages key={img.id} source={source} eventId={img.id} count={img.count} onOpen={onOpen} left />)}
    </div>
  );
}

const STEP: [RegExp, string][] = [
  [/^(bash|shell|exec|run|command|terminal|powershell)/i, 'Running'],
  [/^(read|view|cat|open)/i, 'Reading'],
  [/^(edit|write|apply|patch|create|multiedit|str_replace)/i, 'Editing'],
  [/^(grep|search|find|glob|ls|list)/i, 'Searching'],
  [/^(web|fetch|browse)/i, 'Looking up'],
  [/^(task|agent|spawn)/i, 'Delegating'],
  [/^(todo|plan)/i, 'Planning'],
];

/** The agent's latest tool step, in words: "Running: npm test", "Editing: src/app.ts". */
function describeStep(messages: Message[]): string | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.role === 'user') return null;
    // Plain words only: markdown marks, links and code fences are dropped.
    const first = m.text.replace(/```[\s\S]*?```/g, ' ').replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[*_`#>~]+/g, '').replace(/\s+/g, ' ').trim().slice(0, 140);
    if (m.role === 'tool' && m.tool !== 'image') {
      const verb = STEP.find(([re]) => re.test(m.tool || ''))?.[1];
      return `${verb || (m.tool ? `Using ${m.tool}` : 'Working')}${first ? `: ${first}` : ''}`;
    }
    // The agent's own words already show as its reply; this line only names what it is doing.
    if (m.role === 'assistant') return null;
  }
  return null;
}

/**
 * A thin rail of ticks along the chat's right edge, one per message you sent. Hover shows the
 * message, a click scrolls to it, and the tick for the part you are reading is lit.
 */
function AskRail({ scroller, asks }: { scroller: React.RefObject<HTMLDivElement | null>; asks: Message[] }) {
  const [current, setCurrent] = useState<string | null>(null);
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const update = () => {
      const top = el.getBoundingClientRect().top + 80;
      let seen: string | null = null;
      el.querySelectorAll<HTMLElement>('[data-ask]').forEach((n) => { if (n.getBoundingClientRect().top <= top) seen = n.dataset.ask || null; });
      setCurrent(seen ?? asks[0]?.id ?? null);
    };
    update();
    el.addEventListener('scroll', update, { passive: true });
    return () => el.removeEventListener('scroll', update);
  }, [scroller, asks]);
  if (asks.length < 2) return null;
  return (
    <nav className="ask-rail" aria-label="Your messages">
      {asks.map((m) => (
        <button key={m.id} type="button" className="ask-tick" aria-current={current === m.id ? 'true' : undefined} aria-label={`Go to: ${m.text.slice(0, 80)}`}
          onClick={() => scroller.current?.querySelector(`[data-ask="${CSS.escape(m.id)}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'start' })}>
          <span className="ask-peek">{m.text.replace(/\s+/g, ' ').slice(0, 120)}</span>
        </button>
      ))}
    </nav>
  );
}

/** Longer than this many lines, a prompt collapses behind "Show more". */
const PROMPT_LINES = 8;

/** Your words, collapsed to a few lines only when they run past the limit, with a toggle to open them. */
function ClampedBubble({ text }: { text: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // scrollHeight is the full text height whether or not the box is clamped.
    const measure = () => {
      const style = getComputedStyle(el);
      const line = parseFloat(style.lineHeight) || 22;
      const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
      setLong(el.scrollHeight - padding > line * (PROMPT_LINES + 0.5));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [text]);
  return (
    <>
      <div ref={box} className={`bubble${long && !open ? ' clamped' : ''}`}>{text}</div>
      {long && (
        <button type="button" className="see-more" aria-expanded={open} onClick={() => setOpen((v) => !v)}>{open ? 'Show less' : 'Show more'}</button>
      )}
    </>
  );
}

/** Your message, with files attached in Gnomcode shown under it. */
function UserMessage({ source, chat, m, onOpen }: { source: Source; chat: ChatT; m: Message; onOpen: (p: Preview) => void }) {
  const { body, files, images } = useMemo(() => {
    const split = splitAttachments(m.text);
    // "[Image]" lines stand for images pasted into the agent; they load from its own history.
    const lines = split.body.split('\n');
    let images = 0;
    while (lines.length && lines[lines.length - 1].trim() === '[Image]') { lines.pop(); images++; }
    return { ...split, body: lines.join('\n'), images };
  }, [m.text]);
  return (
    <div className="bubble-wrap" data-ask={m.id} data-event-id={m.id}>
      {images > 0 && <HistoryImages source={source} eventId={m.id} count={images} onOpen={onOpen} />}
      {body.trim() && <ClampedBubble text={body} />}
      {files.length > 0 && <Attachments source={source} chat={chat} files={files} onOpen={onOpen} />}
    </div>
  );
}

function HistoryImages({ source, eventId, count, onOpen, left = false }: { source: Source; eventId: string; count: number; onOpen: (p: Preview) => void; left?: boolean }) {
  const [urls, setUrls] = useState<(string | null | undefined)[]>(() => Array(count).fill(undefined));
  useEffect(() => {
    let alive = true;
    Array.from({ length: count }, (_, i) => source.command({ type: 'chat_image', event_id: eventId, index: i }, 'chat_image', 30000)
      .then((r) => alive && setUrls((u) => u.map((v, j) => (j === i ? String(r.data_url) : v))))
      .catch(() => alive && setUrls((u) => u.map((v, j) => (j === i ? null : v)))));
    return () => { alive = false; };
  }, [source, eventId, count]);
  if (urls.every((u) => u === null)) return null;
  return (
    <div className={`attachments${left ? ' left' : ''}`}>
      {urls.map((url, i) => url
        ? <button key={i} type="button" className="attach-thumb" aria-label={`Image ${i + 1}`} onClick={() => onOpen({ path: `Image ${i + 1}`, name: `Image ${i + 1}`, kind: 'image', language: '', dataUrl: url, truncated: false })}><img src={url} alt={`Image ${i + 1}`} /></button>
        : url === null ? null
        : <span key={i} className="attach-thumb sk" aria-label="Loading image" />)}
    </div>
  );
}

type AgentExit = { reason: 'stopped' | 'interrupted' | 'exited' | 'host_lost'; at: string; resumed?: boolean; resume_error?: string; exit_code?: number };

/** Says why the chat's agent ended, in plain words, so a stopped chat never looks broken. */
export function describeExit(exit: AgentExit): string {
  const why = {
    stopped: 'The agent was stopped from Gnomcode.',
    interrupted: 'The agent ended after Ctrl+C or Interrupt.',
    exited: 'The agent ended on its own (it may have been closed with /exit or crashed).',
    host_lost: 'The agent stopped unexpectedly because its Gnomcode host closed (an app or daemon restart, or a crash).',
  }[exit.reason] ?? 'The agent ended.';
  if (exit.resumed) return `${why} Gnomcode restarted it automatically.`;
  if (exit.resume_error) return `${why} ${exit.resume_error}`;
  return `${why} Resume to continue where it stopped.`;
}

/** The reason the agent ended, polled while it is not working; null while it runs. */
function AgentEnded({ source, chat, onResumed, onError }: { source: Source; chat: ChatT; onResumed: () => void; onError: (e: string) => void }) {
  const [exit, setExit] = useState<AgentExit | null>(null);
  const [busy, setBusy] = useState(false);
  const dismissKey = `gnomcode-exit-seen:${chat.id}`;
  const [seen, setSeen] = useState<string | null>(() => { try { return sessionStorage.getItem(dismissKey); } catch { return null; } });
  useEffect(() => {
    let alive = true;
    const poll = () => source.command({ type: 'agent_exit', session_id: chat.id }, 'agent_exit', 5000)
      .then((r) => { if (alive) setExit((r.exit as AgentExit | null) ?? null); })
      .catch(() => undefined);
    poll();
    const t = window.setInterval(poll, 5000);
    return () => { alive = false; window.clearInterval(t); };
  }, [source, chat.id, chat.state]);
  if (!exit || exit.at === seen || (chat.state === 'running' && !exit.resumed)) return null;
  if (chat.agent === 'generic-cli') {
    const code = exit.exit_code;
    return <div className="notice" role="status">{code === undefined
      ? 'CLI session ended. Exit code not reported. Open Agents in Settings to start another session.'
      : code === 0 ? 'CLI session ended with exit code 0.'
        : `CLI session ended with exit code ${code}. The command reported a failure. Run it in your terminal to check its output, then retry in Settings.`}</div>;
  }
  return (
    <div className="notice" role="status">
      <span className="grow">{describeExit(exit)}</span>
      {exit.resumed ? <button type="button" className="btn" onClick={() => { try { sessionStorage.setItem(dismissKey, exit.at); } catch { /* unavailable storage */ } setSeen(exit.at); }}>Dismiss</button> : <button type="button" className="btn" disabled={busy} onClick={() => {
        setBusy(true);
        source.command({ type: 'resume_session', session_id: chat.id }, 'resume_session_ack')
          .then(() => { setExit(null); onResumed(); })
          .catch((e: Error) => onError(`Could not resume: ${e.message}`))
          .finally(() => setBusy(false));
      }}>{busy ? 'Resuming...' : 'Resume'}</button>}
    </div>
  );
}

/** Shown while the agent works, so a quiet chat never looks stuck. */
function Working({ source, chat, messages }: { source: Source; chat: ChatT; messages: Message[] }) {
  // What the agent's terminal shows it doing right now (Rust reads the screen); the newest
  // tool step from its history is the fallback for agents not running in Gnomcode.
  const [live, setLive] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    const poll = () => source.command({ type: 'agent_activity', session_id: chat.hostedId || chat.id }, 'agent_activity', 5000)
      .then((r) => { if (alive) setLive(typeof r.text === 'string' ? r.text : null); })
      .catch(() => undefined);
    poll();
    const t = window.setInterval(poll, 2000);
    return () => { alive = false; window.clearInterval(t); };
  }, [source, chat.id, chat.hostedId]);
  const step = live || describeStep(messages);
  return (
    <div className="working" role="status" aria-live="polite">
      <span className="working-dots" aria-hidden="true"><i /><i /><i /></span>
      <div className="grow" style={{ minWidth: 0 }}>
        <div className="working-label">{chat.state === 'running' ? 'Working' : 'Waiting for a response'}</div>
        {step && <div className="working-step ellipsis">{step}</div>}
      </div>
    </div>
  );
}

export function Chat({ source, chat, limits, onOpenChat, panelOpen, onOpenPanel, onClosePanel, layout, onChanged, workspaceBridgeRef, focusEventId, onFocused }: {
  source: Source;
  chat: ChatT;
  limits: ProviderLimits[] | null;
  onOpenChat: (id: string) => void;
  panelOpen: boolean;
  onOpenPanel?: () => void;
  onClosePanel?: () => void;
  layout: ReturnType<typeof useWorkspaceLayout>;
  /** Tells the shell to reload the chat list after an action (e.g. a switch changes the agent). */
  onChanged?: () => void;
  workspaceBridgeRef?: React.MutableRefObject<WorkspaceBridge | null>;
  /** Optional message event id to scroll into view and briefly highlight (e.g. from search). */
  focusEventId?: string | null;
  onFocused?: () => void;
}) {
  const [latest, setLatest] = useState<Message[] | null>(null);
  const heldLatest = useRef<Message[] | null>(null);
  const [loadError, setLoadError] = useState('');
  // Older pages, loaded as the reader scrolls toward the top.
  const [older, setOlder] = useState<Message[]>([]);
  const [more, setMore] = useState(false);
  const loadingOlder = useRef(false);
  const pagedOlder = useRef(false);
  const keepFrom = useRef<number | null>(null);

  // What you just sent shows at once, until the agent's own history has it.
  const [pending, setPending] = useState<Message[]>([]);
  useEffect(() => {
    try { sessionStorage.removeItem(`gnomcode-pending:${chat.id}`); } catch { /* unavailable storage */ }
  }, [chat.id]);
  // When you last sent: the chat shows the agent working until its first sign of a reply.
  const [sentAt, setSentAt] = useState<number | null>(null);
  const repliesAtSend = useRef<Set<string>>(new Set());
  // One delivery id per message until it is confirmed, so resending after a timeout cannot
  // deliver it twice.
  const sendId = useRef<{ text: string; id: string } | null>(null);
  // Approvals being answered: a second click must not send a second decision.
  const [deciding, setDeciding] = useState<Set<string>>(new Set());
  const sawRunning = useRef(false);
  const loaded = useMemo(() => {
    if (latest === null) return null;
    const seen = new Set(latest.map((m) => m.id));
    return [...older.filter((m) => !seen.has(m.id)), ...latest];
  }, [latest, older]);
  const arrived = useCallback((p: Message) => (loaded || []).some((m) => m.role === 'user' && m.text.trim() === p.text.trim() && Date.parse(m.at) >= Date.parse(p.at) - 120000), [loaded]);
  useEffect(() => { setPending((list) => (list.some(arrived) ? list.filter((p) => !arrived(p)) : list)); }, [arrived]);
  useEffect(() => {
    if (sentAt === null) { sawRunning.current = false; return; }
    // A reply is any agent message not present when you sent: compared by id, so a clock
    // difference between this device and the host cannot keep the chat waiting.
    const replied = (loaded || []).some((m) => m.role !== 'user' && !repliesAtSend.current.has(m.id));
    if (chat.state === 'running') sawRunning.current = true;
    // The turn ran and ended (including a reply typed into the terminal): stop waiting.
    if (replied || (sawRunning.current && chat.state !== 'running')) { setSentAt(null); return; }
    const timer = window.setTimeout(() => setSentAt(null), Math.max(0, sentAt + 120000 - Date.now()));
    return () => window.clearTimeout(timer);
  }, [loaded, sentAt, chat.state]);
  const messages = useMemo(() => (loaded === null ? null : [...loaded, ...pending.filter((p) => !arrived(p))]), [loaded, pending, arrived]);
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [approveScope, setApproveScope] = useState<Approval | null>(null);
  const [endingApprovalSession, setEndingApprovalSession] = useState(false);
  const visibleScope = approveScope && approvals.some((approval) => approval.id === approveScope.id) ? approveScope : null;
  const [error, setError] = useState('');
  const scroller = useRef<HTMLDivElement>(null);
  const [openDiff, setOpenDiffState] = useState<Change | null>(null);
  const [sessionChanges, setSessionChanges] = useState<Change[]>([]);
  const [gitBranchInfo, setGitBranchInfo] = useState<GitBranch | null>(null);
  const [worktreeBranch, setWorktreeBranch] = useState<string | null>(null);
  const [hasOrigin, setHasOrigin] = useState<boolean | undefined>(undefined);
  const [changesTick, setChangesTick] = useState(0);
  const handleBranchInfo = useCallback((b: GitBranch | null, wt: string | null, origin?: boolean) => {
    setGitBranchInfo(b);
    setWorktreeBranch(wt);
    setHasOrigin(origin);
  }, []);
  const [dirtyFiles, setDirtyFiles] = useState<string[]>([]);
  const fileDirty = useCallback((path: string, dirty: boolean) => setDirtyFiles((files) => files.includes(path) === dirty ? files : dirty ? [...files, path] : files.filter((item) => item !== path)), []);
  const [previews, setPreviews] = useState<Preview[]>([]);
  const [activePreviewPath, setActivePreviewPath] = useState<string | null>(null);
  const preview = previews.find((item) => item.path === activePreviewPath) ?? previews.at(-1) ?? null;
  const [terminal, setTerminalKind] = useState<null | 'agent' | 'workspace'>(chat.agent === 'generic-cli' ? 'agent' : null);
  const [browserViews, setBrowserViews] = useState<{ id: string; url: string; request?: number }[]>([]);
  const [browserAgent, setBrowserAgent] = useState<BrowserRequest | null>(null);
  const [terminalViews, setTerminalViews] = useState<{ id: string; chat: ChatT; workspace: boolean }[]>([]);
  const [agentChoices, setAgentChoices] = useState<ChatT[]>([]);
  const paneChoices = addPaneChoices(agentChoices, chat.id);
  const [activeTool, setActiveTool] = useState<ToolName>(chat.agent === 'generic-cli' ? 'terminal' : 'file');
  const [dragToolDock, setDragToolDock] = useState(false);
  const { dock: toolDock, split: splitTools, order: toolOrder } = layout.tools;
  const setOpenDiff = (c: Change | null) => { setOpenDiffState(c); if (c) { setActiveTool('diff'); activatePane('diff'); } };
  const openPreview = (p: Preview) => {
    setPreviews((items) => items.some((item) => item.path === p.path) ? items.map((item) => item.path === p.path ? p : item) : [...items, p]);
    setActivePreviewPath(p.path);
    setActiveTool('file');
    activatePane(`file:${p.path}`);
  };
  const closePreview = (path: string) => {
    const index = previews.findIndex((item) => item.path === path);
    const next = previews.filter((item) => item.path !== path);
    setPreviews(next);
    if (path === activePreviewPath) setActivePreviewPath(next[Math.min(Math.max(index, 0), next.length - 1)]?.path ?? null);
  };
  const openBrowser = (url?: string) => {
    const existing = browserViews[0];
    const id = existing?.id ?? crypto.randomUUID();
    if (!existing) setBrowserViews((views) => [...views, { id, url: url ?? '' }]);
    else if (url !== undefined) setBrowserViews((views) =>
      views.map((view) => view.id === id ? { id, url, request: (view.request ?? 0) + 1 } : view));
    activatePane(`browser:${id}`);
  };
  const attachTerminal = (id: string, agentChat: ChatT, workspace: boolean) => {
    setTerminalViews((views) => views.some((view) => view.id === id) ? views : [...views, { id, chat: agentChat, workspace }]);
    activatePane(`terminal:${id}`);
  };
  const openTerminal = (kind: 'agent' | 'workspace' = 'agent', fresh = false) => {
    if (kind === 'agent') { setTerminalKind('agent'); activatePane('terminal'); return; }
    void source.command({ type: 'workspace_terminal', session_id: chat.hostedId || chat.id, fresh }, 'workspace_terminal', 30000)
      .then((reply) => { if (typeof reply.terminal_id !== 'string') throw new Error('No terminal was returned.'); attachTerminal(reply.terminal_id, chat, true); })
      .catch((e: Error) => setError(e.message));
  };
  const resourceKey = `gnomcode-workspace-resources:${chat.id}`;
  const [restoringResources, setRestoringResources] = useState(true);
  useEffect(() => {
    let alive = true;
    const restore = async () => {
      const stored = JSON.parse(localStorage.getItem(resourceKey) || 'null');
      if (!stored || stored.version !== 1) return;
      if (Array.isArray(stored.browsers)) setBrowserViews(stored.browsers.filter((view: { id?: unknown; url?: unknown }) => typeof view?.id === 'string' && /^[a-zA-Z0-9:_-]{1,80}$/.test(view.id) && typeof view.url === 'string' && (view.url === '' || /^https?:\/\//i.test(view.url))).slice(0, 9));
      if (stored.agentTerminal === true) setTerminalKind('agent');
      const paths: string[] = Array.isArray(stored.files) ? stored.files.filter((path: unknown): path is string => typeof path === 'string').slice(0, 64) : [];
      const files = await Promise.allSettled(paths.map((path) => openWorkspaceFile(source, chat.hostedId || chat.id, path)));
      if (!alive) return;
      setPreviews((opened) => [...opened, ...files.flatMap((result) => result.status === 'fulfilled' && !opened.some((item) => item.path === result.value.path) ? [result.value] : [])]);
      if (files.some((result) => result.status === 'rejected')) setError('Some previously open files could not be restored. Your saved drafts are still available.');
      if (Array.isArray(stored.terminals) && stored.terminals.length) {
        const [available, shells] = await Promise.all([source.chats(), source.command({ type: 'workspace_terminals', session_id: chat.hostedId || chat.id }, 'workspace_terminals')]);
        if (!alive) return;
        const restored: typeof terminalViews = [];
        for (const saved of stored.terminals.slice(0, 64)) {
          if (typeof saved?.id !== 'string') continue;
          if (saved.workspace === true && Array.isArray(shells.terminals) && shells.terminals.includes(saved.id)) restored.push({ id: saved.id, chat, workspace: true });
          else if (saved.workspace === false) {
            const agent = available.flatMap((item) => [item, ...item.subagents]).find((item) => item.id === saved.chatId || item.hostedId === saved.id);
            if (agent) restored.push({ id: saved.id, chat: agent, workspace: false });
          }
        }
        setTerminalViews((opened) => [...opened, ...restored.filter((view) => !opened.some((item) => item.id === view.id))]);
      }
    };
    void restore().catch(() => { if (alive) setError('Could not restore some workspace panes. Existing processes were not restarted.'); }).finally(() => { if (alive) setRestoringResources(false); });
    return () => { alive = false; };
  }, [source, resourceKey]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (restoringResources) return;
    try { localStorage.setItem(resourceKey, JSON.stringify({ version: 1, browsers: browserViews, files: previews.filter((item) => item.inRepo).map((item) => item.path), agentTerminal: terminal === 'agent', terminals: terminalViews.map((view) => ({ id: view.id, chatId: view.chat.id, workspace: view.workspace })) })); }
    catch { /* Resource views remain usable without persistent storage. */ }
  }, [previews, terminalViews, terminal, browserViews, restoringResources, resourceKey]);
  const [hostSetup, reloadSetup] = useSetup(source, chat);
  const setup = hostSetup?.nativeTerminal && !hostSetup.blocker && chat.state === 'waiting' && approvals.length === 0
    ? { ...hostSetup, blocker: 'setup' as const }
    : hostSetup;
  const [toast, setToast] = useState('');
  const [gitPaneOpen, setGitPaneOpen] = useState(false);
  // The Git pane needs branch and origin info even when the Overview is not mounted (phone), so it is
  // read here whenever the pane is open instead of only inside Overview.
  useEffect(() => {
    if (!gitPaneOpen) return;
    let live = true;
    source.command({ type: 'session_changes', session_id: chat.id }, 'session_changes', 30000)
      .then((r) => {
        if (!live) return;
        setSessionChanges(changesFromReply(r));
        handleBranchInfo(
          r.git_branch && typeof r.git_branch === 'object' ? (r.git_branch as GitBranch) : null,
          typeof r.branch === 'string' ? r.branch : null,
          typeof r.has_origin === 'boolean' ? r.has_origin : undefined,
        );
      })
      .catch(() => undefined);
    return () => { live = false; };
  }, [gitPaneOpen, source, chat.id, changesTick, handleBranchInfo]);
  const [gitFocusSeq, setGitFocusSeq] = useState(0);
  const [stashCount, setStashCount] = useState(0);
  const [replacePickerOpen, setReplacePickerOpen] = useState(false);
  const mention = useMemo(() => mentionFiles(source, chat.id), [source, chat.id]);
  const [diffWidth, setDiffWidth] = useStoredWidth('gnomcode-app-diff-width', 560, 320, 1100);
  const [toolHeight, setToolHeight] = useStoredWidth('gnomcode-app-tool-height', 280, 150, 1000);
  const toolIsVertical = toolDock === 'left' || toolDock === 'right';
  const panes: WorkspacePane[] = ['chat'];
  if (panelOpen) panes.push('overview');
  if (gitPaneOpen) panes.push('git');
  for (const item of previews) panes.push(`file:${item.path}`);
  for (const view of terminalViews) panes.push(`terminal:${view.id}`);
  for (const view of browserViews) panes.push(`browser:${view.id}`);
  if (openDiff) panes.push('diff');
  if (terminal) panes.push('terminal');
  const [maxCols, setMaxCols] = useState(() => (typeof matchMedia === 'function' && matchMedia('(max-width: 1099px)').matches ? 2 : 9));
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const mq = matchMedia('(max-width: 1099px)');
    const sync = () => setMaxCols(mq.matches ? 2 : 9);
    sync();
    mq.addEventListener('change', sync);
    return () => mq.removeEventListener('change', sync);
  }, []);
  const splitPanes = useSplitPanes(layout, panes, activeTool, maxCols);
  function activatePane(pane: WorkspacePane) {
    splitPanes.select(pane);
    if (matchMedia('(max-width: 760px)').matches && pane !== 'overview') onClosePanel?.();
  }
  const revealBrowser = useRef(openBrowser);
  revealBrowser.current = openBrowser;
  const browserSession = chat.hostedId || chat.id;
  useEffect(() => {
    if (restoringResources || source.kind !== 'local' || !desktopBrowser()) return;
    let alive = true;
    let timer = 0;
    const poll = async () => {
      if (document.hidden) {
        timer = window.setTimeout(poll, 500);
        return;
      }
      try {
        const reply = await source.command({ type: 'browser_poll', session_id: browserSession }, 'browser_poll', 3000);
        if (!alive) return;
        const pending = reply.request as BrowserRequest | null;
        if (pending) revealBrowser.current();
        setBrowserAgent((current) => pending ?? (current?.id === reply.active_id ? current : null));
      } catch { /* Keep browsing while the daemon reconnects. */ }
      if (alive) timer = window.setTimeout(poll, 500);
    };
    timer = window.setTimeout(poll, 500);
    return () => { alive = false; clearTimeout(timer); };
  }, [source, browserSession, restoringResources]);
  const replyToBrowserAgent = (id: string, reply: BrowserReply) => {
    setBrowserAgent((current) => current?.id === id ? null : current);
    void source.command({ type: 'browser_reply', session_id: browserSession, id, ...reply }, 'browser_reply', 3000)
      .catch(() => setToast('Could not return the agent action because its request expired or the daemon is offline. Request it again in this chat.'));
  };
  const openGitPane = useCallback(() => {
    if (gitPaneOpen) {
      setGitFocusSeq((n) => n + 1);
      activatePane('git');
      return;
    }
    const isPhone = typeof matchMedia === 'function' && matchMedia('(max-width: 760px)').matches;
    if (!isPhone && panes.length >= GRID_LIMIT) {
      setReplacePickerOpen(true);
      return;
    }
    setGitPaneOpen(true);
    setGitFocusSeq((n) => n + 1);
    activatePane('git');
  }, [gitPaneOpen, panes.length]); // eslint-disable-line react-hooks/exhaustive-deps

  const replacePaneWithGit = (pane: WorkspacePane) => {
    if (pane === 'overview') onClosePanel?.();
    else if (pane === 'diff') setOpenDiff(null);
    else if (pane === 'terminal') setTerminalKind(null);
    else if (pane.startsWith('file:')) setPreviews((list) => list.filter((p) => `file:${p.path}` !== pane));
    else if (pane.startsWith('terminal:')) setTerminalViews((list) => list.filter((t) => `terminal:${t.id}` !== pane));
    else if (pane.startsWith('browser:')) setBrowserViews((list) => list.filter((b) => `browser:${b.id}` !== pane));
    setReplacePickerOpen(false);
    setGitPaneOpen(true);
    setGitFocusSeq((n) => n + 1);
    activatePane('git');
  };

  useEffect(() => {
    let alive = true;
    source.command({ type: 'git_stashes', session_id: chat.id }, 'git_stashes')
      .then((r) => { if (alive && Array.isArray(r.stashes)) setStashCount(r.stashes.length); })
      .catch(() => { if (alive) setStashCount(0); });
    return () => { alive = false; };
  }, [source, chat.id, changesTick]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'g') {
        e.preventDefault();
        openGitPane();
      } else if (e.key === 'Escape' && replacePickerOpen) {
        e.preventDefault();
        setReplacePickerOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [openGitPane, replacePickerOpen]);
  const replaceDialog = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!replacePickerOpen) return;
    const opener = document.activeElement as HTMLElement | null;
    const dialog = replaceDialog.current;
    dialog?.querySelector<HTMLElement>('.git-list button')?.focus();
    const trap = (e: KeyboardEvent) => {
      if (e.key !== 'Tab' || !dialog) return;
      const items = Array.from(dialog.querySelectorAll<HTMLElement>('button:not(:disabled)'));
      if (items.length === 0) return;
      const first = items[0], last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
      else if (!dialog.contains(document.activeElement)) { e.preventDefault(); first.focus(); }
    };
    window.addEventListener('keydown', trap);
    return () => { window.removeEventListener('keydown', trap); opener?.focus?.(); };
  }, [replacePickerOpen]);
  useEffect(() => {
    const media = matchMedia('(max-width: 760px)');
    const sync = () => { if (media.matches) { if (panelOpen) splitPanes.select('overview'); else if (splitPanes.activePane === 'overview') splitPanes.select('chat'); } };
    sync();
    media.addEventListener('change', sync);
    return () => media.removeEventListener('change', sync);
  }, [panelOpen]); // eslint-disable-line react-hooks/exhaustive-deps
  const paneDrop = usePaneDrop(panes, (pane, target, placement) => { layout.move(pane, target, placement); activatePane(pane); }, splitPanes.groups);

  useEffect(() => {
    if (!workspaceBridgeRef) return;
    workspaceBridgeRef.current = {
      chatId: chat.id,
      openTabs: previews.map((p) => ({ path: p.path, name: p.name })),
      panes,
      searchDir: (dir) => source.command({ type: 'repo_files', session_id: chat.id, path: dir, recursive: dir === '' }, 'repo_files')
        .then((r) => (r.entries as { name: string; path: string; kind: string }[]) || []),
      activateTab: (path) => {
        setActivePreviewPath(path);
        setActiveTool('file');
        activatePane(`file:${path}`);
      },
      openFile: async (path) => {
        const r = await source.command({ type: 'repo_file', session_id: chat.id, path }, 'repo_file');
        openPreview({ ...toPreview(r), inRepo: r.attachment !== true });
      },
      activatePane: (pane) => {
        if (pane === 'file' || pane === 'diff' || pane === 'terminal') setActiveTool(pane);
        activatePane(pane);
      },
      commands: [
        { id: 'layout-reset', title: 'Reset workspace layout', detail: 'Layout', action: () => { layout.setMaximized(false); layout.reset(); } },
        ...(layout.canUndo ? [{ id: 'layout-undo', title: 'Undo workspace layout', detail: 'Layout', action: () => layout.undo() }] : []),
        { id: 'layout-maximize', title: layout.maximized ? 'Restore overview' : 'Maximize overview', detail: 'Layout', action: () => layout.setMaximized(!layout.maximized) },
        ...(['left', 'right', 'top', 'bottom'] as const).map((edge) => ({
          id: `layout-dock-${edge}`,
          title: `Dock overview ${edge}`,
          detail: 'Layout',
          action: () => layout.setDock(edge),
        })),
      ],
    };
    return () => { workspaceBridgeRef.current = null; };
  });
  const atBottom = useRef(true);

  const loadSeq = useRef(0);
  const noMessages = useRef(false);
  const load = useCallback(() => {
    // Only the newest request may set the messages: an older, slower answer must not replace a newer one.
    const seq = ++loadSeq.current;
    source.messages(chat.id).then((m) => {
      if (seq !== loadSeq.current) return;
      setLoadError('');
      const sel = typeof window !== 'undefined' ? window.getSelection() : null;
      // Replacing the messages would clear the text you are selecting: hold them until it ends.
      if (sel && !sel.isCollapsed && scroller.current?.contains(sel.anchorNode)) { heldLatest.current = m; return; }
      heldLatest.current = null;
      setLatest(m);
      if (!pagedOlder.current) setMore(m.length >= CHAT_PAGE);
    }).catch((e: Error) => {
      if (seq !== loadSeq.current) return;
      setLoadError(`Could not load this chat: ${reason(e, 'no answer')}.`);
      setLatest((m) => m ?? []);
    });
    source.approvals().then((all) => setApprovals(all.filter((a) => a.chatId === chat.id || a.chatId === chat.hostedId))).catch(() => undefined);
  }, [source, chat.id, chat.hostedId]);

  useRefreshOnReturn(load);
  // Messages held back while text was selected arrive as soon as the selection ends.
  useEffect(() => {
    const release = () => {
      const held = heldLatest.current;
      const sel = window.getSelection();
      if (!held || (sel && !sel.isCollapsed)) return;
      heldLatest.current = null;
      setLatest(held);
      if (!pagedOlder.current) setMore(held.length >= CHAT_PAGE);
    };
    document.addEventListener('selectionchange', release);
    return () => document.removeEventListener('selectionchange', release);
  }, []);
  // Only a different chat starts from a blank conversation. Its state changing (a turn ending, or
  // the list read again over a wobbly connection) keeps what is on screen and just polls differently.
  useEffect(() => {
    setPending([]);
    setSentAt(null);
    setLatest(null);
    heldLatest.current = null;
    setLoadError('');
    sendId.current = null;
    setOlder([]);
    setMore(false);
    loadingOlder.current = false;
    pagedOlder.current = false;
  }, [chat.id]);
  useEffect(() => {
    load();
    // A chat with nothing to show yet is checked often, whatever its state says.
    let stopped = false;
    let timer = 0;
    const tick = () => {
      if (stopped) return;
      load();
      timer = window.setTimeout(tick, chat.state === 'idle' && !noMessages.current ? 10000 : 2500);
    };
    timer = window.setTimeout(tick, 2500);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [load, chat.state, chat.id]);

  // Follow new output only when the reader is already at the bottom; after older history is
  // added above, keep what the reader was looking at where it was.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (keepFrom.current !== null) {
      el.scrollTop += el.scrollHeight - keepFrom.current;
      keepFrom.current = null;
    } else if (atBottom.current) el.scrollTop = el.scrollHeight;
  }, [messages]);

  const loadOlder = useCallback(() => {
    const first = messages?.[0];
    if (!first || !more || loadingOlder.current) return;
    loadingOlder.current = true;
    const id = chat.id;
    source.messages(id, first.id).then((page) => {
      if (id !== chat.id) return;
      pagedOlder.current = true;
      keepFrom.current = scroller.current?.scrollHeight ?? null;
      setOlder((o) => [...page, ...o]);
      setMore(page.length >= CHAT_PAGE);
    }).catch((e: Error) => { if (id === chat.id) setError(`Could not load older messages: ${reason(e, 'no answer')}. Scroll up again to retry.`); }).finally(() => { loadingOlder.current = false; });
  }, [messages, more, source, chat.id]);

  // Jump to a message found in search: page older history in until it is loaded, then scroll once.
  useEffect(() => {
    if (!focusEventId || !latest) return;
    const target = scroller.current?.querySelector(`[data-event-id="${CSS.escape(focusEventId)}"]`) as HTMLElement | null;
    if (!target) {
      if (more) loadOlder();
      else {
        setError('Could not find that message in this chat. It may have been removed. Open the chat and scroll up to look for it.');
        onFocused?.();
      }
      return;
    }
    target.scrollIntoView({ behavior: 'smooth', block: 'center' });
    target.classList.add('msg-focus');
    window.setTimeout(() => target.classList.remove('msg-focus'), 2200);
    onFocused?.();
  }, [focusEventId, latest, older, more, loadOlder, onFocused]);

  const view = useMemo(() => blocks(messages || []), [messages]);
  const emptyNow = messages !== null && messages.length === 0;
  noMessages.current = emptyNow;
  // A chat that cannot be sent to stays that way when a network wobble reloads its row without the flag.
  const watchOnly = (chat.managed ?? KNOWN_MANAGED.get(chat.id)) === false;
  useEffect(() => { if (chat.managed !== undefined) KNOWN_MANAGED.set(chat.id, chat.managed); }, [chat.id, chat.managed]);
  const chatOrigin = originOfWorkspace(chat.workspace);
  const agentLimits = limitsForOrigin(limits, chat.agent, chatOrigin);
  const runsOut = agentLimits?.headline?.runsOutAt ? Date.parse(agentLimits.headline.runsOutAt) : NaN;
  const soon = Number.isFinite(runsOut) && runsOut - Date.now() < 30 * 60000 && runsOut > Date.now();
  // Rust picks the suggestion from the user's fallback order.
  const [suggested, setSuggested] = useState<string | null>(null);
  useEffect(() => {
    if (!soon) return;
    source.suggestion(chat.agent).then(setSuggested).catch(() => setSuggested(null));
  }, [soon, source, chat.agent]);
  const next = soon && suggested ? limitsForOrigin(limits, suggested, chatOrigin) ?? undefined : undefined;

  /** Loads the diff of one file whose changes were listed without it, then opens it. */
  const openPendingChange = (c: Change) => {
    source.command({ type: 'session_changes', session_id: chat.id, path: c.file }, 'session_changes', 30000)
      .then((r) => {
        const loaded = diffStats(typeof r.diff === 'string' ? r.diff : '')[0];
        setOpenDiff(loaded ?? { ...c, patch: typeof r.message === 'string' && r.message ? r.message : c.state === 'new' ? 'A new file. Open it from Files to read it.' : 'This change is too large to show here.', pending: false });
      })
      .catch((e: Error) => setToast(e.message));
  };

  const decide = (id: string, allow: boolean, always: boolean) => {
    if (deciding.has(id)) return;
    setDeciding((d) => new Set(d).add(id));
    act(() => source.decide(id, allow, always)).finally(() => setDeciding((d) => { const next = new Set(d); next.delete(id); return next; }));
  };
  const [switching, setSwitching] = useState(false);
  const act = (fn: () => Promise<void>) => {
    setError('');
    return fn().then(() => { load(); onChanged?.(); return true; }).catch((e: Error) => {
      setError(e.message || 'That did not work. Try again.');
      return false;
    });
  };

  const titlebarSlot = typeof document === 'undefined' ? null : document.getElementById('titlebar-workspace-actions');
  const moveControl = <MovePaneControl panes={panes} move={(pane, target, placement) => { layout.move(pane, target, placement); activatePane(pane); }} canUndo={layout.canUndo} onUndo={layout.undo} />;

  return (
    <div className="chat-workspace" {...paneDrop.events} data-drop-pane={paneDrop.hint?.pane} data-drop-placement={paneDrop.hint?.placement} data-drop-label={paneDrop.hint?.label} data-dock={layout.edge} data-overview={panelOpen}
      data-split-tree={String(!layout.maximized)} data-maximized={panelOpen && layout.maximized} style={{ '--overview-size': layout.ratio * 100 + '%' } as CSSProperties}>
      {splitPanes.activePane !== 'chat' && splitPanes.activePane !== 'overview' && !splitPanes.activePane.startsWith('browser:') && <nav className="mobile-tool-nav" aria-label="Tool navigation"><button type="button" className="btn" onClick={() => activatePane('chat')}><Icon name="back" size={16} />Back to chat</button><span className="grow ellipsis">{paneLabels[splitPanes.activePane]}</span></nav>}
      {titlebarSlot ? createPortal(moveControl, titlebarSlot) : moveControl}
      {splitPanes.groups.map(({ tabs, active, position }) => (
        <div key={tabs[0]} className="split-pane-tabs" style={{ left: `calc(${position.left} + 4px)`, top: `calc(${position.top} + 4px)`, width: `calc(${position.width} - 8px)` }} role="group" aria-label="Grouped panes" data-tab-pane={active}>
          {tabs.map((pane) => <button type="button" key={pane} className="btn" aria-pressed={active === pane} data-tab-pane={pane} draggable onDragStart={(event) => startPaneDrag(event, pane)}
            onClick={() => activatePane(pane)}>{paneLabels[pane]}</button>)}
          <button type="button" className="icon-btn" aria-label="Open active tab in separate pane" title="Open active tab in separate pane" onClick={() => { layout.move(active, tabs.find((pane) => pane !== active)!, 'right'); activatePane(active); }}><Icon name="overview-right" size={16} /></button>
        </div>
      ))}
      <div className="chat-workspace-main" data-tool-dock={toolDock}>
      <section className="panel chat" data-pane="chat" style={splitPanes.positions.chat} aria-label="Conversation">
        <div className="pane-actions"><PaneDragHandle pane="chat" />
          <details className="add-pane"><summary className="btn sm" onClick={() => { void source.chats().then(setAgentChoices).catch((e: Error) => setError(e.message)); }}>Add pane</summary>
            <div className="add-pane-menu" onClick={(event) => { if ((event.target as Element).closest('button')) { const menu = event.currentTarget.closest('details'); if (menu) menu.open = false; } }}><button type="button" className="btn" onClick={() => openTerminal('workspace', true)}>New workspace terminal</button>
              <button type="button" className="btn" onClick={() => openTerminal('agent')}>Main agent terminal</button>
              <button type="button" className="btn" onClick={() => openBrowser()}>Browser preview</button>
              <span className="add-pane-heading">Attach another running agent</span>
              {paneChoices.attachable.map((item) => { const label = `${item.title || item.project} · ${item.agent}`; return <button key={item.id} type="button" className="btn add-pane-item" title={label} aria-label={label} onClick={() => attachTerminal(item.hostedId || item.id, item, false)}><span className="add-pane-label">{label}</span>{item.state === 'waiting' && <span className="add-pane-tag">Waiting</span>}</button>; })}
              {paneChoices.attachable.length === 0 && <span className="add-pane-empty">No agents are running right now.</span>}
              {paneChoices.outside.length > 0 && <>
                <span className="add-pane-heading">Running outside Gnomcode</span>
                <p className="add-pane-note">Started in another app, so Gnomcode can watch these but cannot attach a terminal. Open one and choose Continue in Gnomcode to take it over.</p>
                {paneChoices.outside.map((item) => { const label = `${item.title || item.project} · ${item.agent}`; return <span key={item.id} className="add-pane-item add-pane-outside" title={label} aria-label={`${label}, running outside Gnomcode`}><span className="add-pane-label">{label}</span></span>; })}
              </>}
            </div>
          </details>
        </div>
        <SessionToolbar
          source={source}
          chat={chat}
          changes={sessionChanges}
          gitBranch={gitBranchInfo}
          worktreeBranch={worktreeBranch}
          stashCount={stashCount}
          gitPaneOpen={gitPaneOpen}
          onOpenGit={openGitPane}
          previewPorts={<PreviewPorts key={chat.id} source={source} sessionId={chat.hostedId || chat.id} onOpenPane={openBrowser} />}
          onRefresh={() => setChangesTick((t) => t + 1)}
          onToast={setToast}
        />
        {chat.parentSessionId && <section className="chat-lineage" aria-label="Parent chat" role={chat.parent ? undefined : 'status'}>
          {chat.parent ? <>
            <div className="grow"><div className="ov-label">Parent chat</div><strong>{chat.parent.title}</strong>
              {chat.subagentDescription && chat.subagentDescription !== chat.title && <p className="small">{chat.subagentDescription}</p>}
            </div>
            <button type="button" className="btn sm" onClick={() => { if (chat.parent) onOpenChat(chat.parent.id); }}>Open parent chat</button>
          </> : <>
            <div className="grow"><div className="ov-label">Parent chat</div>
              <p className="small">Parent chat unavailable. It may be archived, outside the chats loaded so far, or not synced yet. Refresh the list to look again, or reopen the parent in the original agent.</p>
            </div>
            <button type="button" className="btn sm" onClick={() => load()}>Refresh chats</button>
          </>}
        </section>}
        <WorkerOfBanner source={source} chat={chat} onOpenChat={onOpenChat} />
        {chat.subagents.length > 0 && <details className="chat-lineage chat-subagents">
          <summary className="btn sm"><Icon name="chevronDown" size={14} /> Subagents · {chat.subagents.length}</summary>
          {chat.subagents.map((s) => (
            <button key={s.id} type="button" className="ov-row" onClick={() => onOpenChat(s.id)}>
              <span className={`dot ${dotState(s)}`} aria-hidden="true" />
              <span className="grow ellipsis">{s.title}</span><span className="meta">{s.state === 'running' ? 'running' : ago(s.lastAt)}</span>
            </button>
          ))}
        </details>}
        <WorktreeSetupPanel
          source={source}
          sessionId={chat.id}
          onApplyTabs={(tabs) => {
            for (const raw of tabs) {
              const tab = raw.trim();
              if (tab === 'terminal') openTerminal('workspace');
              else if (tab === 'overview' || tab === 'files' || tab === 'changes') {
                if (!panelOpen) onOpenPanel?.();
              } else if (tab.startsWith('file:')) {
                const filePath = tab.slice(5).trim();
                if (filePath) {
                  void openWorkspaceFile(source, chat.hostedId || chat.id, filePath).then(openPreview).catch(() => undefined);
                }
              }
            }
          }}
          onToast={setToast}
        />
        <AskRail scroller={scroller} asks={(messages || []).filter((m) => m.role === 'user' && m.text.trim())} />
        <div className="chat-scroll" ref={scroller} onScroll={(e) => {
          const el = e.currentTarget;
          atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
          if (el.scrollTop < 400) loadOlder();
        }}>
          <div className="chat-column" onClick={(e) => { if ((e.target as HTMLElement).closest?.('.md a')) followLink(e, { source, chat, onOpen: openPreview, onBrowser: openBrowser, onError: setToast }); }}>
            <LoadingState loading={messages === null} error={messages === null ? loadError : ''} what="the conversation" onRetry={load} skeleton={<SkChat />} />
            {more && messages !== null && <p className="older-note">Earlier messages load as you scroll up. <button type="button" className="btn sm" onClick={loadOlder}>Load earlier messages</button></p>}
            {loadError && messages !== null && <p className="notice" role="alert"><span className="grow">{loadError}</span><button type="button" className="btn sm" onClick={load}>Retry</button></p>}
            {messages !== null && view.length === 0 && !loadError && chat.state !== 'running' && <p className="empty">No messages yet. Say what you want to build.</p>}
            {view.map((b, i) => b.kind === 'tools' ? (
              <div key={`t${i}`} data-event-id={focusEventId && b.steps.some((s) => s.id === focusEventId) ? focusEventId : undefined}>
                <ToolGroup source={source} steps={b.steps} images={b.images} onOpen={openPreview} />
              </div>
            ) : b.kind === 'thought' ? (
              <ReplyMarkdown key={b.m.id} text={b.m.text} thought />
            ) : b.m.role === 'user' ? (
              <UserMessage
                key={b.m.id}
                source={source}
                chat={chat}
                m={b.m}
                onOpen={openPreview}

              />
            ) : (
              <div key={b.m.id} className="reply" data-event-id={b.m.id}>
                <ReplyMarkdown text={b.m.text} />
                <div className="reply-meta">
                  <CopyButton text={b.m.text} label="Copy reply" />
                  <span title={new Date(b.m.at).toLocaleString()}>{stamp(b.m.at)}</span>
                </div>
              </div>
            ))}

            {(chat.state === 'running' || sentAt !== null) && approvals.length === 0 && !setup?.blocker && messages !== null && <Working source={source} chat={chat} messages={messages} />}
            {approvals.map((a) => (
              <div key={a.id} className="inline-ask" role="group" aria-label="The agent is asking">
                <span className="grow">{a.summary}</span>
                <button type="button" className="btn primary" disabled={deciding.has(a.id)} onClick={() => decide(a.id, true, false)}>Allow</button>
                <button type="button" className="btn" disabled={deciding.has(a.id)} onClick={() => decide(a.id, false, false)}>Deny</button>
                {a.nativeSessionScope ? <button type="button" className="btn" onClick={() => setApproveScope(a)}>Allow this command for the session</button>
                  : !source.connection && <button type="button" className="btn" disabled={deciding.has(a.id)} onClick={() => decide(a.id, true, true)}>Always in this chat</button>}
              </div>
            ))}

            {next && (
              <div className="notice" role="status">
                <span className="grow">{agentLimits?.name} runs out around {when(agentLimits?.headline?.runsOutAt ?? null)} (est.). {next.name} has {Math.round(next.headline?.leftPct ?? 0)}% left.</span>
                <SwitchButton source={source} chat={chat} target={next.provider} name={next.name} onDone={() => { load(); onChanged?.(); }} onError={setError} />
              </div>
            )}
            {(!watchOnly || chat.agent === 'generic-cli') && <AgentEnded key={chat.id} source={source} chat={chat} onResumed={() => { load(); onChanged?.(); }} onError={setError} />}
            {agentLimits?.headline?.leftPct === 0 && !watchOnly && (
              <div className="notice" role="status">
                <span className="grow">{agentLimits.name} limit reached.</span>
                <button type="button" className="btn" onClick={() => act(() => source.command({ type: 'resume_on_reset', session_id: chat.id, enabled: true }, 'resume_on_reset_ack').then(() => setToast('Will continue when the limit resets.')))}>Resume when it resets</button>
              </div>
            )}
            {toast && <p className="notice" role="status"><span className="grow">{toast}</span></p>}
          </div>
        </div>

        {visibleScope && <Confirm title="Allow this command for the agent session?"
          body={`${visibleScope.nativeSessionScope}. To revoke it, end the agent session from Approval settings.`}
          action="Allow for session" onCancel={() => setApproveScope(null)}
          onConfirm={() => {
            setApproveScope(null);
            void act(() => source.decide(visibleScope.id, true, 'provider_session'));
          }} />}
        {endingApprovalSession && <Confirm title="End this agent session?"
          body="This stops the current agent and clears its session approvals. The chat history stays available."
          action="End session" onCancel={() => setEndingApprovalSession(false)}
          onConfirm={() => {
            setEndingApprovalSession(false);
            void act(async () => {
              await source.command({ type: 'end_approval_session', session_id: chat.id }, 'end_approval_session_ack');
              setToast('Agent session ended. Session approvals cleared.');
              reloadSetup();
            });
          }} />}
        <div className="chat-composer">
          {!watchOnly && chat.agent !== 'generic-cli' && <details className="chat-approval-settings">
            <summary className="btn"><Icon name="settings" size={14} />Approval settings</summary>
            <div className="chat-approval-menu">
              <strong>Ask for approval</strong>
              <p>Allow once applies to the current request. When the provider offers an exact command scope, you can also approve it until the agent session ends.</p>
              <button type="button" className="btn" onClick={() => openTerminal()}>Review in agent terminal</button>
              {chat.managed && <button type="button" className="btn" onClick={() => setEndingApprovalSession(true)}>End agent session to clear approvals</button>}
            </div>
          </details>}
          {setup && <div className="composer-notice"><SetupNotice source={source} chat={chat} setup={setup} onDone={() => { reloadSetup(); load(); }} onTerminal={() => openTerminal()} /></div>}
          {chat.hibernated && (
            <div className="hibernated-banner" role="status">
              <span className="hibernated-badge">Hibernated</span>
              <span className="grow">
                Session paused to save memory
                {chat.freedMemoryBytes ? ` (${Math.max(1, Math.round(chat.freedMemoryBytes / (1024 * 1024)))} MB freed)` : ''}.
                {' '}{source.desktop ? 'Send a message or press Wake to resume.' : 'Send a message to wake it.'}
              </span>
              {source.desktop && <button
                type="button"
                className="btn primary"
                onClick={() => act(() => source.desktop!.post<{ notice?: string | null }>(`sessions/${encodeURIComponent(chat.id)}/wake`, {}).then((res) => {
                  if (res?.notice) setToast(res.notice);
                  load();
                }))}
              >
                Wake session
              </button>}
            </div>
          )}
          {error && <div className="composer-notice"><p className="error" role="alert">{error}</p></div>}
          {chat.agent === 'generic-cli' ? (
            <div className="watch-bar">
              <span className="grow">Tokens, cost and limits are not reported.</span>
              <button type="button" className="btn" onClick={() => openTerminal()}>Open agent terminal</button>
              {chat.hostedId && source.desktop && <button type="button" className="btn" onClick={() => void act(() => source.desktop!.post(`/api/v1/sessions/${encodeURIComponent(chat.id)}/stop`).then(() => undefined).catch(() => { throw new Error('The terminal host did not accept the stop request. Check whether the session is still running and try again.'); }))}>Stop session</button>}
            </div>
          ) : watchOnly ? (
            <div className="watch-bar" role="status">
              <Icon name="external" size={16} />
              <span className="grow">This chat runs in {chat.surface || 'another app'}. You can watch it here; to reply from Gnomcode, continue it here.</span>
              <button type="button" className="btn primary" onClick={() => act(() => source.command({ type: 'continue_here', session_id: chat.id }, 'continue_here_ack', 90000).then(() => undefined))}>Continue in Gnomcode</button>
            </div>
          ) : (
          <Composer
            source={source}
            mention={mention}
            draftKey={chat.hostedId || chat.id}
            canSchedule
            limits={limits}
            origin={chatOrigin}
            agent={chat.agent}
            model={chat.model ?? null}
            effortChat={chat.managed ? chat.id : undefined}
            onAgent={(provider, model) => !switching && (provider !== chat.agent || (model && model !== chat.model)) && (setSwitching(true), act(() => (model ? Promise.resolve({ id: model }) : firstModel(source, provider)).then((m) => m ? source.switchModel(chat.id, provider, m.id) : Promise.reject(new Error('No model is available for that agent.')))).finally(() => setSwitching(false)))}
            project={chat.project}
            chips={false}
            placeholder="Reply, @ to mention files, / for quick actions"
            running={chat.state === 'running' && !setup?.blocker}
            sendBlocked={Boolean(setup?.blocker)}
            onStop={() => act(() => source.interrupt(chat.id))}
            onPreviewFile={(file) => { void previewLocalFile(file).then(openPreview).catch((e: Error) => setError(e.message)); }}
            onSend={(text, { files, dueAt, signal }) => act(async () => {
              const message = await withAttachments(source, chat.id, text, files, signal);
              if (dueAt) {
                await source.command({ type: 'schedule', session_id: chat.id, id: `s-${Date.now().toString(36)}`, text: message, due_at: dueAt }, 'schedule_ack');
                setToast(`Scheduled for ${new Date(dueAt * 1000).toLocaleString()}.`);
              } else {
                const local: Message = { id: `local-${Date.now().toString(36)}`, role: 'user', text: message, tool: null, at: new Date().toISOString() };
                setPending((list) => [...list, local]);
                repliesAtSend.current = new Set((loaded || []).filter((m) => m.role !== 'user').map((m) => m.id));
                setSentAt(Date.now());
                atBottom.current = true;
                try {
                  if (sendId.current?.text !== message) sendId.current = { text: message, id: `ui-${crypto.randomUUID()}` };
                  const receipt = source.sendWithReceipt ? await source.sendWithReceipt(chat.id, message, sendId.current.id) : (await source.send(chat.id, message), null);
                  sendId.current = null;
                  if (receipt?.status === 'queued') {
                    setPending((list) => list.filter((p) => p.id !== local.id));
                    setSentAt(null);
                    setToast('Queued for the next turn.');
                    window.dispatchEvent(new Event('gnomcode:queue-changed'));
                  }
                } catch (e) {
                  setPending((list) => list.filter((p) => p.id !== local.id));
                  setSentAt(null);
                  reloadSetup();
                  throw e;
                }
                load();
              }
            })}
          />
          )}
        </div>
      </section>

      {gitPaneOpen && (
        <GitPane
          source={source}
          chat={chat}
          changes={sessionChanges}
          gitBranch={gitBranchInfo}
          worktreeBranch={worktreeBranch}
          hasOrigin={hasOrigin}
          hasUnsavedFiles={dirtyFiles.length > 0}
          focusSearchSeq={gitFocusSeq}
          position={splitPanes.positions.git}
          onOpenDiff={(c) => (c.pending ? openPendingChange(c) : setOpenDiff(c))}
          onRefresh={() => setChangesTick((t) => t + 1)}
          onSendFeedback={watchOnly ? undefined : (feedback) => act(() => source.send(chat.id, feedback).then(() => load()))}
          onStashesCount={setStashCount}
          onToast={setToast}
          onClose={() => setGitPaneOpen(false)}
        />
      )}

      {replacePickerOpen && (
        <div className="modal-backdrop" role="presentation" onClick={() => setReplacePickerOpen(false)}>
          <div ref={replaceDialog} className="modal replace-pane-modal" role="dialog" aria-modal="true" aria-labelledby="replace-pane-title" onClick={(e) => e.stopPropagation()}>
            <header className="diff-head">
              <h2 id="replace-pane-title" className="grow">Replace which pane?</h2>
              <button type="button" className="icon-btn" aria-label="Cancel" onClick={() => setReplacePickerOpen(false)}><Icon name="close" size={16} /></button>
            </header>
            <div className="replace-pane-body">
              <p className="small faint">The workspace grid is full ({GRID_LIMIT} panes). Choose an open pane to replace with Git, or press Escape to cancel.</p>
              <div className="git-list" role="list">
                {panes.filter((p) => p !== 'chat' && p !== 'git').map((p) => (
                  <button key={p} type="button" className="menu-item" onClick={() => replacePaneWithGit(p)}>
                    <span className="grow ellipsis">{paneLabels[p]}</span>
                    <span className="sub">Replace</span>
                  </button>
                ))}
              </div>
              <div className="row-actions">
                <button type="button" className="btn sm" onClick={() => setReplacePickerOpen(false)}>Cancel</button>
              </div>
            </div>
          </div>
        </div>
      )}

      {(terminal || preview || openDiff) && (() => {
        const opened = { terminal, file: preview, diff: openDiff };
        const visible = opened[activeTool] ? activeTool : toolOrder.find((name) => opened[name]) ?? activeTool;
        const control = <WorkspaceToolControls dock={toolDock} split={splitTools}
          multiple={Object.values(opened).filter(Boolean).length > 1}
          onDock={(dock) => layout.setTools({ dock })} onSplit={() => layout.setTools({ split: !splitTools })}
          onDragDock={setDragToolDock} />;
        const tools = {
          terminal: terminal && <TerminalPane key={terminal} source={source} chat={chat} workspace={terminal === 'workspace'} onClose={() => setTerminalKind(null)} layoutControl={<><PaneDragHandle pane="terminal" />{visible === 'terminal' ? control : null}</>} />,
          diff: openDiff && <DiffView key={chat.id} source={source} sessionId={chat.id} change={openDiff} changes={sessionChanges} onSelectChange={(c) => (c.pending ? openPendingChange(c) : setOpenDiff(c))} width={diffWidth} onClose={() => setOpenDiff(null)} onSendFeedback={watchOnly ? undefined : (feedback, id) => act(async () => {
            if (source.sendWithReceipt) {
              const receipt = await source.sendWithReceipt(chat.id, feedback, id);
              if (receipt.status === 'queued') {
                setToast('Review comments queued for the next turn.');
                window.dispatchEvent(new Event('gnomcode:queue-changed'));
              }
            } else {
              await source.send(chat.id, feedback);
            }
          })} layoutControl={<><PaneDragHandle pane="diff" />{visible === 'diff' ? control : null}</>} />,
        };
        return <>
          <Resizer width={toolIsVertical ? diffWidth : toolHeight} onChange={toolIsVertical ? setDiffWidth : setToolHeight}
            className="tool-divider" side={toolDock} label={visible === 'file' ? 'Resize file view' : visible === 'diff' ? 'Resize diff view' : 'Resize terminal'} />
          <div className="workspace-tool-width" style={{ width: diffWidth, '--tool-height': toolHeight + 'px' } as CSSProperties}>
            <WorkspaceToolTabs tools={tools} order={toolOrder} active={visible} activate={setActiveTool}
              reorder={(order) => layout.setTools({ order })} split={splitTools} positions={splitPanes.positions} />
          </div>
        </>;
      })()}
      {previews.map((item) => <div key={item.path} className="workspace-tool-panel instance-pane" data-pane={`file:${item.path}`} style={splitPanes.positions[`file:${item.path}`]}>
        <FileView source={source} chat={chat} preview={item} width={diffWidth} onClose={() => closePreview(item.path)} onOpenFile={openPreview} onOpenUrl={openBrowser} onDirtyChange={(dirty) => fileDirty(item.path, dirty)}
          layoutControl={<PaneDragHandle pane={`file:${item.path}`} />} />
      </div>)}
      {terminalViews.map((view) => <div key={view.id} className="workspace-tool-panel instance-pane" data-pane={`terminal:${view.id}`} style={splitPanes.positions[`terminal:${view.id}`]}>
        <TerminalPane source={source} chat={view.chat} workspace={view.workspace} terminalId={view.id} label={view.workspace ? `Workspace terminal ${terminalViews.filter((item) => item.workspace).findIndex((item) => item.id === view.id) + 1}` : `Agent terminal · ${view.chat.title || view.chat.project}`} onNew={() => openTerminal('workspace', true)}
          onClose={() => setTerminalViews((views) => views.filter((item) => item.id !== view.id))}
          layoutControl={<PaneDragHandle pane={`terminal:${view.id}`} />} />
      </div>)}
      {browserViews.map((view) => <div key={view.id} className="workspace-tool-panel instance-pane" data-pane={`browser:${view.id}`} style={splitPanes.positions[`browser:${view.id}`]}>
        <BrowserPane paneId={view.id} initialUrl={view.url} request={view.request} source={source} chat={chat}
          agent={view === browserViews[0] ? browserAgent : null} onAgentReply={replyToBrowserAgent}
          onClose={() => {
            if (view === browserViews[0] && browserAgent) replyToBrowserAgent(browserAgent.id, { stopped: true });
            if (matchMedia('(max-width: 760px)').matches) activatePane('chat');
            else setBrowserViews((views) => views.filter((item) => item.id !== view.id));
          }} layoutControl={<PaneDragHandle pane={`browser:${view.id}`} />} />
      </div>)}
      {dragToolDock && <div className="dock-targets tool-dock-targets" aria-hidden="true">
        {(['left', 'right', 'top', 'bottom'] as const).map((edge) => <div key={edge} data-edge={edge}
          onDragOver={(event) => { event.preventDefault(); event.dataTransfer.dropEffect = 'move'; }}
          onDrop={(event) => {
            event.preventDefault();
            if (event.dataTransfer.getData('application/x-gnomcode-tool-dock') === 'tools') layout.setTools({ dock: edge });
            setDragToolDock(false);
          }}>{edge}</div>)}
      </div>}
      </div>
      {panelOpen && (
        <>
          <OverviewDivider layout={layout} />
          <Overview source={source} chat={chat} messages={messages} refreshKey={changesTick} position={layout.maximized ? undefined : splitPanes.positions.overview} layout={layout} onOpenChat={onOpenChat} openFile={openDiff?.file ?? null} onOpenFile={(c) => (c.pending ? openPendingChange(c) : setOpenDiff(c))} onChanges={setSessionChanges} onBranchInfo={handleBranchInfo} onPreview={openPreview} onBrowser={openBrowser} onTerminal={openTerminal} terminal={terminal} onSendToAgent={(prompt) => { void source.send(chat.id, prompt).catch((e) => setToast(`Could not send fix prompt: ${e instanceof Error ? e.message : String(e)}. Recovery: retry from composer.`)); }} onToast={setToast} />
        </>
      )}
      <SplitDividers highlightEdge={splitPanes.highlightEdge} layout={layout} colDividers={splitPanes.colDividers} rowDividers={splitPanes.rowDividers} onClosePane={(pane) => {
        if (pane.startsWith('terminal:')) setTerminalViews((views) => views.filter((item) => `terminal:${item.id}` !== pane));
        else if (pane.startsWith('browser:')) setBrowserViews((views) => views.filter((item) => `browser:${item.id}` !== pane));
        else if (pane.startsWith('file:')) closePreview(pane.slice(5));
        else if (pane === 'file' && preview) closePreview(preview.path);
        else if (pane === 'diff') setOpenDiff(null);
        else if (pane === 'terminal') setTerminalKind(null);
        else if (pane === 'overview') onClosePanel?.();
      }} />
      <DockTargets layout={layout} />
    </div>
  );
}

/** The model to switch a chat to on `agent`: the one picked in Settings, else the agent's first. */
async function firstModel(source: Source, agent: string): Promise<Model | undefined> {
  const picked = await source.command({ type: 'switch_target', current: agent }, 'switch_target')
    .then((r) => (r.models as Record<string, string> | undefined)?.[agent])
    .catch(() => undefined);
  if (picked) return { agent: agent as Model['agent'], id: picked, name: picked };
  const models = await source.models();
  return models.find((m) => m.agent === agent && m.id !== '@default') || models.find((m) => m.agent === agent);
}

function SwitchButton({ source, chat, target, name, onDone, onError }: { source: Source; chat: ChatT; target: string; name: string; onDone: () => void; onError: (e: string) => void }) {
  const [busy, setBusy] = useState(false);
  return (
    <button type="button" className="btn primary" disabled={busy} onClick={() => {
      setBusy(true);
      firstModel(source, target)
        .then((m) => m ? source.switchModel(chat.id, target, m.id) : Promise.reject(new Error(`${name} has no model available.`)))
        .then(onDone)
        .catch((e: Error) => onError(e.message))
        .finally(() => setBusy(false));
    }}>{busy ? 'Switching...' : `Switch to ${name}`}</button>
  );
}

const GIT_LETTER: Record<string, string> = { modified: 'M', added: 'A', untracked: 'U', deleted: 'D', renamed: 'R', copied: 'C', conflicted: '!' };

function changesFromReply(r: Record<string, unknown>): Change[] {
  const diff = typeof r.diff === 'string' ? r.diff : '';
  if (Array.isArray(r.files)) return changesFromFiles(r.files as Parameters<typeof changesFromFiles>[0], diff, r.truncated === true);
  // Desktops before 1.3.6 send the diff and status lines only.
  const parsed = diffStats(diff);
  return parsed.length === 0 && typeof r.status === 'string' ? changesFromStatus(r.status) : parsed;
}

function Overview({ source, chat, messages, refreshKey = 0, position, layout, onOpenChat, openFile, onOpenFile, onChanges, onBranchInfo, onPreview, onBrowser, onTerminal, terminal, onSendToAgent, onToast }: { source: Source; chat: ChatT; messages: Message[] | null; refreshKey?: number; position?: CSSProperties; layout: ReturnType<typeof useWorkspaceLayout>; onOpenChat: (id: string) => void; openFile: string | null; onOpenFile: (c: Change) => void; onChanges?: (c: Change[]) => void; onBranchInfo?: (b: GitBranch | null, wt: string | null, origin?: boolean) => void; onPreview: (p: Preview) => void; onBrowser: (url?: string) => void; onTerminal: (kind: 'agent' | 'workspace') => void; terminal: null | 'agent' | 'workspace'; onSendToAgent: (prompt: string) => void; onToast: (m: string) => void }) {
  const [changes, setChanges] = useState<Change[] | null>(null);
  const [changesError, setChangesError] = useState('');
  useEffect(() => { onChanges?.(changes ?? []); }, [changes, onChanges]);
  const [branch, setBranch] = useState<string | null>(null);
  const [showFiles, setShowFiles] = useState(true);
  const [gitBranch, setGitBranch] = useState<GitBranch | null>(null);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);

  // The list is read again while the agent works and when you come back to the window, and the old list
  // stays on screen while the new one loads, so it never flashes to a placeholder.
  const loadChanges = useCallback(() => {
    source.command({ type: 'session_changes', session_id: chat.id }, 'session_changes', 30000)
      .then((r) => {
        setChangesError('');
        setPreviewUrl(allowedBrowserUrl(r.preview_url) ? r.preview_url : null);
        // A very large diff comes back empty with only the file list (truncated); list those files
        // and load each one's diff when it is opened.
        setChanges(changesFromReply(r));
        const nextWt = typeof r.branch === 'string' ? r.branch : null;
        const nextGit = r.git_branch && typeof r.git_branch === 'object' ? (r.git_branch as GitBranch) : null;
        const nextHasOrigin = typeof r.has_origin === 'boolean' ? r.has_origin : undefined;
        setBranch(nextWt);
        setGitBranch(nextGit);
        onBranchInfo?.(nextGit, nextWt, nextHasOrigin);
      })
      .catch((e: Error) => {
        setPreviewUrl(null);
        setChangesError(e.message || 'Gnomcode did not answer.');
        void source.changes(chat.id).then((c) => { setChanges(c); if (c.length) setChangesError(''); }).catch(() => setChanges((c) => c ?? []));
        void source.command({ type: 'worktree_status', session_id: chat.id }, 'worktree_status', 10000)
          .then((ws) => {
            const nextWt = typeof ws.branch === 'string' ? ws.branch : null;
            if (nextWt) {
              setBranch(nextWt);
              onBranchInfo?.(null, nextWt, false);
            }
          })
          .catch(() => undefined);
      });
  }, [source, chat.id, onBranchInfo]);
  useEffect(() => { setChanges(null); setPreviewUrl(null); }, [chat.id]);
  useEffect(() => { loadChanges(); }, [loadChanges, chat.lastAt, refreshKey]);
  useEffect(() => {
    const timer = window.setInterval(loadChanges, chat.state === 'running' ? 5000 : 20000);
    return () => window.clearInterval(timer);
  }, [loadChanges, chat.state]);
  useRefreshOnReturn(loadChanges);

  const added = (changes || []).reduce((n, c) => n + c.added, 0);
  const removed = (changes || []).reduce((n, c) => n + c.removed, 0);

  return (
    <aside className="panel overview" data-pane="overview" style={position} aria-label="Overview">
      <OverviewLayout layout={layout} />
      <button type="button" className="ov-row" aria-pressed={terminal === 'agent'} onClick={() => onTerminal('agent')}><Icon name="terminal" /><span className="grow">Agent terminal</span></button>
      <button type="button" className="ov-row" aria-pressed={terminal === 'workspace'} onClick={() => onTerminal('workspace')}><Icon name="terminal" /><span className="grow">Workspace terminal</span></button>
      <button type="button" className="ov-row" aria-expanded={showFiles} onClick={() => setShowFiles((v) => !v)}>
        <Icon name="diff" /><span className="grow">Changes</span>
        {changes === null ? <span className="meta"><SkInline /></span> : changes.length === 0 ? <span className="meta">{changesError ? 'Unavailable' : 'None'}</span> : changes.some((c) => c.pending) ? <span className="meta">{changes.length} {changes.length === 1 ? 'file' : 'files'}</span> : <><span className="add">+{added}</span><span className="del">-{removed}</span></>}
      </button>
      {(gitBranch?.name || branch) && (
        <div className="ov-branch" title={gitBranch?.upstream ? `Tracks ${gitBranch.upstream}` : undefined}>
          <Icon name="branch" size={13} /><span className="ellipsis">{branch || gitBranch?.name}</span>
          {gitBranch && gitBranch.ahead > 0 && <span className="meta">{gitBranch.ahead} to push</span>}
          {gitBranch && gitBranch.behind > 0 && <span className="meta">{gitBranch.behind} to pull</span>}
        </div>
      )}
      {showFiles && changesError && !changes?.length && <p className="ov-empty" role="status">Could not read changes: {changesError}</p>}
      {showFiles && (changes || []).map((c) => {
        const slash = c.file.lastIndexOf('/');
        const state = c.git?.state || (c.state === 'new' ? 'added' : c.state === 'changed' ? 'modified' : c.state || 'modified');
        return (
          <button key={c.file} type="button" className="ov-file" title={c.git?.oldPath ? `${c.git.oldPath} -> ${c.file}` : c.file} aria-current={openFile === c.file ? 'true' : undefined} onClick={() => onOpenFile(c)}>
            <span className={`git-badge g-${state}`} title={`${state}${c.git?.staged ? (c.git.unstaged ? ', partly staged' : ', staged') : ''}`} aria-label={state}>{GIT_LETTER[state] || 'M'}</span>
            <span className="grow ellipsis">{slash > 0 && <span className="ov-dir">{c.file.slice(0, slash + 1)}</span>}{c.file.slice(slash + 1)}</span>
            {c.git?.staged && <span className="git-staged" title={c.git.unstaged ? 'Partly staged' : 'Staged'} aria-label={c.git.unstaged ? 'partly staged' : 'staged'} />}
            {c.git?.binary ? <span className="meta">binary</span> : c.pending ? <span className="meta">{c.state}</span> : <><span className="add">+{c.added}</span><span className="del">-{c.removed}</span></>}
          </button>
        );
      })}
      <ConflictsSection source={source} chat={chat} changes={changes} onOpenFile={onOpenFile} onOpenChat={onOpenChat} onToast={onToast} />
      <FilesSection source={source} chat={chat} onOpen={onPreview} />
      <SourcesSection source={source} chat={chat} messages={messages} onOpen={onPreview} />
      <ArtifactsSection source={source} chat={chat} onOpen={onPreview} />
      <ProofSection source={source} sessionId={chat.id} compact />
      <TasksSection source={source} chat={chat} onToast={onToast} />
      <PrLoopSection source={source} chat={chat} onSendToAgent={onSendToAgent} onToast={onToast} />
      <WorkersSection source={source} chat={chat} onOpenChat={onOpenChat} onToast={onToast} />
      <OrchestrationSection source={source} chat={chat} onOpenChat={onOpenChat} onToast={onToast} />
      <button type="button" className="ov-row" onClick={() => onBrowser()}><Icon name="open" /><span className="grow">Browser preview</span></button>
      {previewUrl && <button type="button" className="ov-row" title={previewUrl} onClick={() => onBrowser(previewUrl)}>
        <Icon name="open" /><span className="grow">Open worktree preview</span><span className="meta">{new URL(previewUrl).host}</span>
      </button>}
      <BrowserSection source={source} chat={chat} onToast={onToast} onOpenPane={onBrowser} />
      <DeviceSection source={source} />

      <div className="ov-sep" />
      <QueueSection source={source} chat={chat} />

      <div className="ov-sep" />
      <ActionsSection source={source} chat={chat} branch={branch} onDone={onToast} />
    </aside>
  );
}
