import { QuotaBanner } from './QuotaBanner';
import { ResumeOnReset } from '../ui/ResumeOnReset';
import { type Block, blocks, type Step } from './chat-blocks';
import { planWorkspaceShells, workspaceShellFailure } from './workspace-shell';
import { MetaState } from '../ui/MetaState';
import { Lightbox } from '../ui/Lightbox';
import { LiveActivityPill } from '../ui/LiveActivityPill';
// A conversation: readable centred column, quiet tool activity, approvals and the
// run-out switch inline, and the overview panel on the right.
import { dotState } from '../data/activity';
import { addPaneChoices, chatPaneChoices } from './addPaneChoices';
import { keepSame } from '../data/keep-same';
import { keepRecent, recentMessages } from '../data/recent-chats';
import { useSteady, useTicking } from '../ui/steady';
import { beginPaneSwap, registerChatScroll, takePaneSwap, takeSwapScroll } from './paneSwap';
import { applySwitchedChatPane, switchedSessionId } from './switchSession';
import { chatMatches, conversationKey } from '../data/snapshot-chats';
import { GrowingReply } from '../ui/GrowingReply';
import { ReplyMarkdown } from '../ui/ReplyMarkdown';
import { type CSSProperties, Fragment, memo, type ReactNode, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Shown, useChatWindow } from '../ui/chat-window';
import { FindInChat, onOpenFind, openFind, ringMessage } from '../ui/FindInChat';
import { inBrackets, keysOf, shortcutFor } from '../ui/shortcuts';
import { createPortal } from 'react-dom';
import { useViewportMenu } from '../ui/use-viewport-menu';
import { limitsForOrigin, limitsOriginOfWorkspace, originOfWorkspace } from '../data/limits-origin';
import { CHAT_PAGE, errorCode, isBusyRefusal, type QuestionAnswer, type Approval, type Change, type GitBranch, type Chat as ChatT, type Message, type Model, type ProviderLimits, type Source, type HandoffPrepare } from '../data/source';
import { HandoffSummaryDialog } from '../ui/HandoffSummaryDialog';
import { HandoffNotice, MessageMarks, StateSection, useHandoff } from '../ui/ChatState';
import { handoffMessageId } from '../ui/chat-state';
import { ago, agentName, stamp, reason } from '../ui/format';
import { QuestionCard } from '../ui/QuestionCard';
import { ToLatest } from '../ui/ToLatest';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { JakeMark } from '../ui/jake/JakeFace';
import { linkTone } from '../ui/link-status';
import { Confirm } from '../ui/Confirm';
import { MessageBoundary } from '../ui/ErrorBoundary';
import { CopyButton, copyText } from '../ui/Copy';
import { ExportChatMenu } from '../ui/ExportChat';
import { GuestBar, ShareChat } from '../ui/ShareChat';
import { revealActiveTab } from '../ui/tabStrip';
import { useRefreshOnReturn, useTransientNotice } from '../ui/live';
import { Toast, toastIsProblem } from '../ui/Toast';
import { useDataChanged, wasDeleted } from '../data/changes';
import { useKeepReading, usePushed } from '../ui/use-pushed';
import { CHAT_TAIL, mergeTail, pendingArrived, takenFromQueue, unseenStatus, type PendingMark } from '../data/chat-tail';
import { hasMessagesFor } from '../data/message-news';
import { useBusy } from '../ui/busy';
import { LoadingState, SkChat, SkInline, useSlowLoading } from '../ui/Skeleton';
import { Resizer, useStoredWidth } from '../ui/Resizer';
import { WorkspaceToolControls, WorkspaceToolTabs } from '../ui/WorkspaceToolTabs';
import {
  GRID_LIMIT,
  PINNED_PANES_KEY,
  isToolPane,
  readPinnedPanes,
  renamePane,
  resizeGridColumn,
  resizeGridRow,
  resolvePaneTarget,
  togglePanePin,
  type PinnedPaneTarget,
  type ToolName,
  type WorkspacePane,
} from '../ui/workspace-layout';
import { registerLinkHost } from '../ui/links';
import { isPaneAgentRequest, observePanes, planSplit, resolveAgentPane, type PaneAgentRequest } from '../ui/pane-agent';
import { BrowserPane, browserHere, desktopBrowser, useBrowserStatus, type BrowserReply } from '../ui/BrowserPane';
import { agentUsedBrowser, useAgentRequests, workspaceResourcesKey } from '../ui/agent-browser';
import { DevicePane } from '../ui/DevicePane';
import { ANNOTATE_TOGGLE, notesLabel } from '../ui/annotate';
import { allowedBrowserUrl, hideBrowserView, showBrowserView, type BrowserView } from '../ui/browser-tabs.mjs';
import { PreviewPorts } from '../ui/PreviewPorts';
import { DiffView, type NewChatOffer } from '../ui/DiffView';
import { isInitialLaunchSeeded, markInitialLaunchSeeded, seedInitialLaunch, type InitialLaunch } from './new-chat-seed';
import { PluginPane, PluginPrompts } from '../ui/PluginPane';
import { usePluginContributions } from '../data/plugins';
import { reviewTargets } from '../ui/diff-review';
import { ConflictsSection } from '../shell/ConflictsSection';
import { SpendLimitNotice } from '../ui/SpendLimitNotice';
import { HabitNotice } from '../ui/HabitNotice';
import { GitPane } from '../ui/GitPane';
import { DockTargets, layoutText, MovePaneControl, OverviewDivider, OverviewLayout, paneLabels, paneTitles, PaneDragHandle, SplitDividers, startPaneDrag, usePaneDrop, useSplitPanes, type useWorkspaceLayout } from '../ui/WorkspaceLayout';
import { Composer, seedComposer } from '../shell/Composer';
import { drafts } from '../ui/drafts';
import { SelectionToolbar } from '../ui/SelectionToolbar';
import { insertQuote, ownWords, quoteBlocked, sideChatTitle, splitSideContext, watchOnly as isWatchOnly } from '../ui/side-chat';
import { type AgentTarget, putInChat, SendToAgent } from '../ui/SendToAgent';
import { quoteIntoBox, SideChatBanner, SideChatStatus, SideContextChip, useSideChats } from '../ui/SideChat';
import { McpSection } from '../shell/McpSection';
import { DeviceSection } from '../shell/DeviceSection';
import { MachineRow } from '../shell/MachineRow';
import { RemoteRow } from '../shell/RemoteRow';
import { useMachines } from '../data/use-machines';
import { chatMachine } from '../data/machines';
import { WorkerOfBanner } from '../shell/WorkersSection';
import { WorkersPane, WorkersRow } from '../shell/WorkersPane';
import { SpotifyPane } from './SpotifyPane';
import { OPEN_SPOTIFY_PANE } from '../ui/useSpotify';
import { SessionToolbar } from '../shell/SessionToolbar';
import { isRemoteChat, RemoteChatBar } from '../shell/RemoteSession';
import { PrLoopSection } from '../ui/PrPanel';
import { PrTab } from '../ui/PrTab';
import { AgentGraphPane, AgentGraphRow } from '../ui/AgentGraphPane';
import { TaskOutputPane } from '../ui/TaskOutput';
import { WorktreeSetupPanel } from '../shell/WorktreeSetupPanel';
import type { WorkspaceBridge } from '../shell/Search';
import { changesFromFiles, changesFromStatus, diffStats } from '../data/local';
import { sendNowReceipt } from '../ui/queue';
import { EditFrom, EditFromHere, useGoBack } from '../ui/GoBack';
import { QueuedMessages } from './QueuedMessages';
import { WaitingMessages } from './WaitingMessages';
import { buildChatGallery, cacheBounded, collectChatImageSlots, type ImageGallery } from '../data/image-gallery';
import { Attachments, followLink, loadPicture, hasNoFolder, openWorkspaceFile, splitAttachments, ActionsSection, ArtifactsSection, FilesSection, FileView, mentionFiles, previewLocalFile, PlanModeToggle, SetupNotice, SourcesSection, TerminalPane, toPreview, useSetup, withAttachments, type Preview } from './ChatTools';

const KNOWN_MANAGED = new Map<string, boolean>();

function toolLine(steps: Step[]): string {
  const names = [...new Set(steps.map((s) => s.tool))];
  const shown = names.slice(0, 3).join(', ');
  return `${steps.length} ${steps.length === 1 ? 'step' : 'steps'}${shown ? ` · ${shown}` : ''}${names.length > 3 ? ' and more' : ''}`;
}

/** What the agent called, one line each when opened, with the screenshots its tools returned. */
function ToolGroup({ source, chatId, steps, images, onOpen, onImageLoaded, buildGallery }: { source: Source; chatId: string; steps: Step[]; images: { id: string; count: number }[]; onOpen: (p: Preview) => void; onImageLoaded?: (key: string, entry: { name: string; dataUrl: string }) => void; buildGallery?: (clickedKey: string, scope: 'reply' | 'chat') => ImageGallery | undefined }) {
  const [open, setOpen] = useState(false);
  const shown = useContext(Shown);
  useEffect(() => { if (shown && steps.some((s) => s.id === shown.id)) setOpen(true); }, [shown]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="tool-group">
      {steps.length > 0 && (
        <button type="button" className="tool-line" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
          <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />{toolLine(steps)}
        </button>
      )}
      {open && (
        <ul className="tool-steps">
          {steps.map((s, i) => <li key={i} data-event-id={s.id} data-shown={shown?.id === s.id || undefined}><b>{s.tool}</b>{s.text && <span className="ellipsis" title={s.text}>{s.text}</span>}</li>)}
        </ul>
      )}
      {images.length > 0 && <HistoryImages source={source} chatId={chatId} entries={images.map((img) => ({ eventId: img.id, count: img.count }))} onOpen={onOpen} onImageLoaded={onImageLoaded} buildGallery={buildGallery} label={`Screenshot from ${steps[0]?.tool ? steps[0].tool : 'the agent'}`} left compact />}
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
    // Plain words only: markdown marks, links and code fences are dropped. An underscore inside a
    // word stays (tap_element, my_file.ts); only one used as emphasis goes.
    const first = m.text.replace(/```[\s\S]*?```/g, ' ').replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[*`#>~]+/g, '').replace(/(?<![A-Za-z0-9])_+|_+(?![A-Za-z0-9])/g, '').replace(/\s+/g, ' ').trim().slice(0, 140);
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
function AskRail({ scroller, messages }: { scroller: React.RefObject<HTMLDivElement | null>; messages: Message[] | null }) {
  const asks = useMemo(() => (messages || []).filter((m) => m.role === 'user' && ownWords(m.text).trim()).map((m) => (splitSideContext(m.text) ? { ...m, text: ownWords(m.text) } : m)), [messages]);
  const [current, setCurrent] = useState<string | null>(null);
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      const top = el.getBoundingClientRect().top + 80;
      let seen: string | null = null;
      for (const n of el.querySelectorAll<HTMLElement>('[data-ask]')) {
        if (n.getBoundingClientRect().top > top) break;
        seen = n.dataset.ask || null;
      }
      setCurrent(seen ?? asks[0]?.id ?? null);
    };
    update();
    // A scroll can report many times before the next frame; one look per frame is enough.
    const onScroll = () => { frame ||= requestAnimationFrame(update); };
    el.addEventListener('scroll', onScroll, { passive: true });
    return () => { el.removeEventListener('scroll', onScroll); cancelAnimationFrame(frame); };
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
  const shown = useContext(Shown);
  useEffect(() => { if (shown && box.current?.closest<HTMLElement>('[data-event-id]')?.dataset.eventId === shown.id) setOpen(true); }, [shown]);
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

/** Shows a message that was just queued at the end of its chat. */
function queuedNow(chat: string, id: string, text: string, due_at?: number) {
  window.dispatchEvent(new CustomEvent('noyce:queue-changed', { detail: { chat, id, text, due_at } }));
}

/** Your message, with files attached in Noyce shown under it. */
function UserMessage({ source, chatId, m, his, tapped, onOpen, onImageLoaded, buildGallery, onToast }: { /** Shows its mark button. */ tapped: boolean; onToast: (text: string) => void; source: Source; chatId: string; m: Message; /** Jake wrote it. */ his?: boolean; onOpen: (p: Preview) => void; onImageLoaded?: (key: string, entry: { name: string; dataUrl: string }) => void; buildGallery?: (clickedKey: string, scope: 'reply' | 'chat') => ImageGallery | undefined }) {
  const bubble = useRef<HTMLDivElement>(null);
  const sending = m.id.startsWith('local-');
  useLayoutEffect(() => {
    const element = bubble.current;
    if (!sending || !element || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const composer = element.closest('.chat-scroll')?.parentElement?.querySelector('.chat-composer');
    if (!composer) return;
    const bounds = element.getBoundingClientRect();
    const origin = composer.getBoundingClientRect();
    const distance = Math.max(24, Math.min(100, origin.top - bounds.bottom));
    const scale = Math.max(.72, Math.min(.9, 120 / Math.max(bounds.width, bounds.height)));
    element.style.setProperty('--sent-distance', `${distance}px`);
    element.style.setProperty('--sent-scale', String(scale));
    element.dataset.flight = '';
  }, [sending, m.id]);
  const { body, files, images, names, side } = useMemo(() => {
    // A side chat's first message: the brief the desktop sent with it folds into a chip.
    const side = splitSideContext(m.text);
    const split = splitAttachments(side ? side.text : m.text);
    // "[Image]" lines stand for images pasted into the agent; they load from its own history.
    const lines = split.body.split('\n');
    const names: (string | null)[] = [];
    // "[Image]" or "[Image: source: /path/name.png]": the agent keeps no name for a pasted image,
    // only sometimes the file it came from.
    for (;;) {
      const last = lines.length ? lines[lines.length - 1].trim() : '';
      const hit = /^\[Image(?::\s*source:\s*(.+))?\]$/.exec(last);
      if (!hit) break;
      lines.pop();
      names.unshift(hit[1] ? hit[1].split(/[\\/]/).pop() || null : null);
    }
    return { ...split, body: lines.join('\n'), images: names.length, names, side: side?.context ?? null };
  }, [m.text]);
  return (
    <div ref={bubble} className="bubble-wrap" data-ask={m.id} data-event-id={m.id} data-tapped={tapped || undefined}
      data-sending={sending || undefined}>
      {(his || m.fromJake) && <span className="said-by-jake"><JakeMark size={16} />Jake</span>}
      {m.fromLead && <span className="from-main-chat">From the main chat</span>}
      {side && <SideContextChip context={side}><ReplyMarkdown text={side.brief} /></SideContextChip>}
      {images > 0 && <HistoryImages source={source} chatId={chatId} eventId={m.id} count={images} onOpen={onOpen} onImageLoaded={onImageLoaded} buildGallery={buildGallery} names={names} label={`Pasted image, ${clock(m.at)}`} />}
      {body.trim() && <ClampedBubble text={body} />}
      {files.length > 0 && <Attachments source={source} chat={{ id: chatId }} files={files} onOpen={onOpen} />}
      <MessageMarks source={source} chatId={chatId} eventId={m.id} onToast={onToast} />
      {!his && <EditFromHere message={m} />}
    </div>
  );
}

// Images in the history are named after their file when the agent kept it, otherwise after
// where and when they came from ("Pasted image, 10:41 PM"). Each image keeps its name, and two
// images never share one (so they never replace each other's file pane).
const imageNames = new Map<string, string>();
const namesInUse = new Set<string>();
function clock(iso: string): string {
  const t = new Date(iso);
  return Number.isNaN(t.getTime()) ? 'earlier' : t.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}
function imageName(eventId: string, index: number, base: string): string {
  const key = `${eventId}:${index}`;
  const known = imageNames.get(key);
  if (known) return known;
  let name = base;
  for (let n = 2; namesInUse.has(name.toLowerCase()); n++) name = `${base} (${n})`;
  imageNames.set(key, name); namesInUse.add(name.toLowerCase());
  return name;
}

function HistoryImages({ source, chatId, eventId, count = 0, entries, onOpen, onImageLoaded, buildGallery, names, label = 'Image', left = false, compact = false }: { source: Source; chatId: string; eventId?: string; count?: number; entries?: { eventId: string; count: number }[]; onOpen: (p: Preview) => void; onImageLoaded?: (key: string, entry: { name: string; dataUrl: string }) => void; buildGallery?: (clickedKey: string, scope: 'reply' | 'chat') => ImageGallery | undefined; names?: (string | null)[]; label?: string; left?: boolean; compact?: boolean }) {
  const slotsKey = (entries ?? (eventId ? [{ eventId, count }] : [])).map((e) => `${e.eventId}:${e.count}`).join(',');
  const slots = slotsKey ? slotsKey.split(',').flatMap((part) => {
    const sep = part.lastIndexOf(':');
    const id = part.slice(0, sep);
    const n = Number(part.slice(sep + 1));
    return Array.from({ length: n }, (_, index) => ({ eventId: id, index }));
  }) : [];
  const total = slots.length;
  const nameOf = (slot: { eventId: string; index: number }, flatIndex: number) =>
    imageName(slot.eventId, slot.index, names?.[flatIndex] || (total > 1 ? `${label}, ${flatIndex + 1} of ${total}` : label));
  const [urls, setUrls] = useState<(string | null | undefined)[]>(() => Array(total).fill(undefined));
  useEffect(() => {
    let alive = true;
    setUrls(Array(total).fill(undefined));
    slots.forEach((slot, flatIndex) => {
      source.command({ type: 'chat_image', session_id: chatId, event_id: slot.eventId, index: slot.index }, 'chat_image', 30000)
        .then((r) => {
          if (!alive) return;
          const dataUrl = String(r.data_url);
          onImageLoaded?.(`${slot.eventId}:${slot.index}`, { name: nameOf(slot, flatIndex), dataUrl });
          setUrls((u) => u.map((v, j) => (j === flatIndex ? dataUrl : v)));
        })
        .catch(() => alive && setUrls((u) => u.map((v, j) => (j === flatIndex ? null : v))));
    });
    return () => { alive = false; };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, chatId, slotsKey]);
  if (total === 0 || urls.every((u) => u === null)) return null;
  const ready = urls.flatMap((url, flatIndex) => {
    if (!url || !slots[flatIndex]) return [];
    const slot = slots[flatIndex];
    return [{ name: nameOf(slot, flatIndex), dataUrl: url, focusKey: `${slot.eventId}:${slot.index}`, i: flatIndex }];
  });
  const open = (flatIndex: number, url: string) => {
    const slot = slots[flatIndex];
    if (!slot) return;
    const focusKey = `${slot.eventId}:${slot.index}`;
    const at = ready.findIndex((r) => r.i === flatIndex);
    const gallery = buildGallery?.(focusKey, 'reply') ?? { items: ready.map(({ name, dataUrl, focusKey: k }) => ({ name, dataUrl, focusKey: k })), index: Math.max(0, at) };
    onOpen({ path: nameOf(slot, flatIndex), name: nameOf(slot, flatIndex), kind: 'image', language: '', dataUrl: url, truncated: false, gallery, chatGallery: buildGallery?.(focusKey, 'chat') });
  };
  // Arrow keys move between the pictures of the group (Home and End jump to the ends); Enter or Space opens one.
  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const thumbs = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('button.attach-thumb')];
    const at = thumbs.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    const next = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? Math.min(thumbs.length - 1, at + 1)
      : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? Math.max(0, at - 1)
      : e.key === 'Home' ? 0 : e.key === 'End' ? thumbs.length - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    thumbs[next].focus();
  };
  return (
    <div className={`attachments${left ? ' left' : ''}${compact ? ' compact' : ''}`} role={total > 1 ? 'group' : undefined} aria-label={total > 1 ? `${total} images. Use the arrow keys to move between them.` : undefined} onKeyDown={onKeyDown}>
      {urls.map((url, flatIndex) => {
        const slot = slots[flatIndex];
        if (!slot) return null;
        return url
          ? <button key={`${slot.eventId}:${slot.index}`} type="button" className="attach-thumb" data-thumb-key={`${slot.eventId}:${slot.index}`} aria-label={nameOf(slot, flatIndex)} title={nameOf(slot, flatIndex)} onClick={() => open(flatIndex, url)}><img src={url} alt={nameOf(slot, flatIndex)} /></button>
          : url === null ? null
          : <span key={`${slot.eventId}:${slot.index}`} className="attach-thumb sk" aria-label="Loading image" />;
      })}
    </div>
  );
}

type OpenImages = {
  onOpen: (p: Preview) => void;
  onImageLoaded?: (key: string, entry: { name: string; dataUrl: string }) => void;
  buildGallery?: (clickedKey: string, scope: 'reply' | 'chat') => ImageGallery | undefined;
};

/**
 * One entry of the transcript: your message, a reply, a thought or a group of tool steps. Drawn
 * again only when something about it changed, so everything passed to it has to stay the same.
 */
const MessageRow = memo(function MessageRow({ b, ...props }: { b: Block } & Omit<Parameters<typeof MessageBody>[0], 'b'>) {
  return <MessageBoundary source={props.source} text={b.kind === 'tools' ? '' : b.m.text}><MessageBody b={b} {...props} /></MessageBoundary>;
});

/** When a message was sent; it moves on by itself. */
function Sent({ at }: { at: string }) {
  return <span title={new Date(at).toLocaleString()}>{useTicking(() => stamp(at))}</span>;
}

function MessageBody({ source, chatId, b, handoff, tapped, his, picture, onOpen, onImageLoaded, buildGallery, onToast }: OpenImages & {
  source: Source;
  chatId: string;
  b: Block;
  /** The switch this message went out with. */
  handoff: ReturnType<typeof useHandoff>;
  /** Shows its mark button. */
  tapped: boolean;
  /** Jake wrote it. */
  his: boolean;
  picture: ReturnType<typeof loadPicture>;
  onToast: (text: string) => void;
}) {
  if (b.kind === 'tools') {
    return (
      <div>
        <ToolGroup source={source} chatId={chatId} steps={b.steps} images={b.images} onOpen={onOpen} onImageLoaded={onImageLoaded} buildGallery={buildGallery} />
      </div>
    );
  }
  if (b.kind === 'thought') return <div data-event-id={b.m.id}><ReplyMarkdown text={b.m.text} thought picture={picture} /></div>;
  if (b.m.role === 'user') {
    return (
      <>
        {handoff && <HandoffNotice handoff={handoff} />}
        <UserMessage source={source} chatId={chatId} m={b.m} tapped={tapped} his={his} onOpen={onOpen} onImageLoaded={onImageLoaded} buildGallery={buildGallery} onToast={onToast} />
      </>
    );
  }
  return (
    <div className="reply" data-event-id={b.m.id} data-tapped={tapped || undefined}>
      <ReplyMarkdown text={b.m.text} picture={picture} />
      <div className="reply-meta">
        <CopyButton text={b.m.text} label="Copy reply" />
        <Sent at={b.m.at} />
        <MessageMarks source={source} chatId={chatId} eventId={b.m.id} onToast={onToast} />
      </div>
    </div>
  );
}

type AgentExit = { reason: 'stopped' | 'interrupted' | 'exited' | 'host_lost'; at: string; resumed?: boolean; resume_error?: string; exit_code?: number };

/** Says why the chat's agent ended, in plain words, so a stopped chat never looks broken. */
export function describeExit(exit: AgentExit): string {
  const why = {
    stopped: 'The agent was stopped from Noyce.',
    interrupted: 'The agent ended after Ctrl+C or Interrupt.',
    exited: 'The agent ended on its own (it may have been closed with /exit or crashed).',
    host_lost: 'The agent stopped unexpectedly because its Noyce host closed (an app or daemon restart, or a crash).',
  }[exit.reason] ?? 'The agent ended.';
  if (exit.resumed) return `${why} Noyce restarted it automatically.`;
  if (exit.resume_error) return `${why} ${exit.resume_error}`;
  return `${why} Resume to continue where it stopped.`;
}

/** The reason the agent ended, polled while it is not working; null while it runs. */
function AgentEnded({ source, chat, onResumed, onError }: { source: Source; chat: ChatT; onResumed: () => void; onError: (e: string) => void }) {
  const [exit, setExit] = useState<AgentExit | null>(null);
  const resuming = useBusy();
  const busy = resuming.busy('resume');
  const dismissKey = `noyce-exit-seen:${chat.id}`;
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
      {exit.resumed ? <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" onClick={() => { try { sessionStorage.setItem(dismissKey, exit.at); } catch { /* unavailable storage */ } setSeen(exit.at); }}><Icon name="close" size={15} /></button> : <button type="button" className="btn" disabled={busy} onClick={() => {
        void resuming.run('resume', () => source.command({ type: 'resume_session', session_id: chat.id }, 'resume_session_ack')
          .then(() => { setExit(null); onResumed(); })
          .catch((e: Error) => onError(`Could not resume: ${e.message}`)));
      }}>{busy ? 'Resuming...' : 'Resume'}</button>}
    </div>
  );
}

/** Shown while the agent works, so a quiet chat never looks stuck. */
function Working({ source, chat, messages }: { source: Source; chat: ChatT; messages: Message[] }) {
  // What the agent's terminal shows it doing right now (Rust reads the screen); the newest
  // tool step from its history is the fallback for agents not running in Noyce.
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

type ConversationOptions = {
  source: Source;
  chat: ChatT;
  limits: ProviderLimits[] | null;
  onChanged?: () => void;
  onSwitchedSession?: (nextId: string) => void;
  focusEventId?: string | null;
  onFocused?: () => void;
  initialLaunch?: InitialLaunch | null;
  onInitialLaunchConsumed?: (launch: InitialLaunch) => void;
};

/**
 * One chat's conversation: its messages (paged and polled), what you just sent, approvals, setup
 * blockers and limit notices. The main chat and every chat pane each hold their own.
 */
function useConversation({ source, chat, limits, onChanged, onSwitchedSession, focusEventId = null, onFocused, initialLaunch = null, onInitialLaunchConsumed }: ConversationOptions) {
  const [latest, setLatest] = useState<Message[] | null>(() => recentMessages(source, chat));
  // The computer has answered since this chat was opened. Until then what is shown is a copy kept
  // from last time: good to read, but not the end of the chat.
  const [fresh, setFresh] = useState(false);
  const freshNow = useRef(false);
  const heldLatest = useRef<Message[] | null>(null);
  const [loadError, setLoadError] = useState('');
  // Older pages, loaded as the reader scrolls toward the top.
  const [older, setOlder] = useState<Message[]>([]);
  const [more, setMore] = useState(false);
  const loadingOlder = useRef(false);
  const pagedOlder = useRef(false);
  const keepFrom = useRef<number | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  const [error, setError] = useState('');

  const initialSeed = useRef<ReturnType<typeof seedInitialLaunch> | null>(null);
  if (!initialSeed.current) {
    initialSeed.current = seedInitialLaunch(chat, initialLaunch, {
      alreadySeeded: isInitialLaunchSeeded(initialLaunch),
    });
  }
  // What you just sent shows at once, until the agent's own history has it.
  const [pending, setPending] = useState<Message[]>(() => initialSeed.current!.pending);
  const pendingNow = useRef<Message[]>([]);
  pendingNow.current = pending;
  // What each pending message knew when sent, to match it however the agent stores your words.
  const pendingMarks = useRef(new Map<string, PendingMark>());
  useEffect(() => {
    try { sessionStorage.removeItem(`noyce-pending:${chat.id}`); } catch { /* unavailable storage */ }
  }, [chat.id]);
  // When you last sent: the chat shows the agent working until its first sign of a reply.
  const [sentAt, setSentAt] = useState<number | null>(() => initialSeed.current!.sentAt);
  useEffect(() => {
    if (initialLaunch && initialSeed.current?.pending.length) markInitialLaunchSeeded(initialLaunch);
  }, [initialLaunch]);
  // A send waits for its reply (sentAt clears on the reply, or after two minutes); the poll timer
  // reads this without restarting.
  const awaitingReply = useRef(false);
  awaitingReply.current = sentAt !== null;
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
  const arrived = useCallback((p: Message) => pendingArrived(loaded || [], p, pendingMarks.current.get(p.id)), [loaded]);
  useEffect(() => { setPending((list) => (list.some(arrived) ? list.filter((p) => !arrived(p)) : list)); }, [arrived]);
  useEffect(() => {
    if (!initialLaunch || !loaded?.length) return;
    markInitialLaunchSeeded(initialLaunch);
    onInitialLaunchConsumed?.(initialLaunch);
  }, [initialLaunch, loaded, onInitialLaunchConsumed]);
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
  const conversation = conversationKey(chat);
  const win = useChatWindow({
    source, chatId: chat.id, conversation, loaded, scroller, atBottom, keepFrom, onError: setError,
    join: useCallback((all: Message[], more: boolean) => { pagedOlder.current = true; setOlder(all); setMore(more); }, []),
  });
  const { apart } = win;
  const messages = useMemo(() => (apart ? apart.messages : loaded === null ? null : [...loaded, ...pending.filter((p) => !arrived(p))]), [apart, loaded, pending, arrived]);
  // A sent message the agent's history still does not show after a while, once the agent is idle:
  // the chat says so instead of showing it as sent forever.
  const [unseen, setUnseen] = useState<Message | null>(null);
  useEffect(() => {
    const { unseen: ready, candidate, dueMs } = unseenStatus(loaded, pending, arrived, chat.state);
    if (ready) { setUnseen(ready); return; }
    setUnseen(null);
    if (!candidate || dueMs === null) return;
    const timer = window.setTimeout(() => setUnseen(candidate), dueMs);
    return () => window.clearTimeout(timer);
  }, [loaded, pending, arrived, chat.state]);
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [approveScope, setApproveScope] = useState<Approval | null>(null);
  const [endingApprovalSession, setEndingApprovalSession] = useState(false);
  const visibleScope = approveScope && approvals.some((approval) => approval.id === approveScope.id) ? approveScope : null;
  // A refusal because the agent was working ("wait for the current response") is stale once the
  // turn ends; every other problem stays until dismissed.
  const busyError = useRef('');
  const wasRunning = useRef(chat.state === 'running');
  useEffect(() => {
    if (wasRunning.current && chat.state !== 'running' && busyError.current) setError((shown) => (shown === busyError.current ? '' : shown));
    wasRunning.current = chat.state === 'running';
  }, [chat.state]);

  const [hostSetup, reloadSetup] = useSetup(source, chat);
  const setup = hostSetup?.nativeTerminal && !hostSetup.blocker && chat.state === 'waiting' && approvals.length === 0
    ? { ...hostSetup, blocker: 'setup' as const }
    : hostSetup;
  // The protocol host says the turn is over. Only trust that against a message just sent when
  // the reading was taken after it: an older `busy: false` describes the turn before this one,
  // and acting on it hid the Working line and the Stop button for a whole poll interval.
  const settled = Boolean(setup?.limitMessage) || (setup?.busy === false && setup.at > (sentAt ?? 0));
  const notice = useTransientNotice(toastIsProblem);
  const [toast, setToast] = notice;
  // The agent's suggested next message, once nothing else waits. A reading from before the last
  // message was sent still shows the suggestion that message answered.
  const lastSentAt = useRef(0);
  if (sentAt !== null) lastSentAt.current = sentAt;
  const suggestion = setup && sentAt === null && setup.at > lastSentAt.current && chat.state === 'idle' && approvals.length === 0 ? setup.suggestion : '';
  const mention = useMemo(() => mentionFiles(source, chat.id), [source, chat.id]);

  const [linkState, setLinkState] = useState(source.connection?.state ?? 'ready');
  useEffect(() => {
    const conn = source.connection;
    if (!conn) return;
    setLinkState(conn.state);
    return conn.onChange(() => setLinkState(conn.state));
  }, [source]);
  const isOffline = Boolean(source.connection && linkState !== 'ready');

  const loadSeq = useRef(0);
  const noMessages = useRef(false);
  const shownNow = useRef<Message[] | null>(null);
  shownNow.current = latest;
  // `tail` fetches only the end of a chat already on screen: on a slow phone link a full page is
  // many times larger than what changed. One load runs at a time: a slow link must not have each
  // new request start before the last one finished (each then waits on the others and none
  // arrives); news meanwhile is folded into one more load when it ends.
  const loading = useRef(false);
  const loadAgain = useRef<boolean | null>(null);
  const loadMessages = useCallback((tail = false) => {
    if (loading.current) { loadAgain.current = (loadAgain.current ?? true) && tail; return; }
    loading.current = true;
    // A different chat starts a new count: an answer for the chat left behind is dropped.
    const seq = ++loadSeq.current;
    const shown = shownNow.current;
    const partial = tail && freshNow.current && shown !== null && shown.length > 0 && !heldLatest.current && !pagedOlder.current;
    const finish = (next: boolean | null) => {
      if (seq !== loadSeq.current) return;
      loading.current = false;
      const again = next ?? loadAgain.current;
      loadAgain.current = null;
      if (again !== null) loadMessages(again);
    };
    if (shown === null) {
      source.savedMessages?.(chat.id).then((saved) => {
        if (seq === loadSeq.current && saved?.length) setLatest((m) => m ?? saved);
      }).catch(() => undefined);
    }
    source.messages(chat.id, undefined, partial ? CHAT_TAIL : undefined).then((page) => {
      if (seq !== loadSeq.current) return;
      freshNow.current = true;
      setFresh(true);
      const m = partial ? mergeTail((shownNow.current || []).filter((it) => !it.pushed), page) : page;
      // More is new than the end holds: read the full page.
      if (m === null) { finish(false); return; }
      setLoadError('');
      const sel = typeof window !== 'undefined' ? window.getSelection() : null;
      // Replacing the messages would clear the text you are selecting: hold them until it ends.
      if (sel && !sel.isCollapsed && scroller.current?.contains(sel.anchorNode)) { heldLatest.current = m; finish(null); return; }
      heldLatest.current = null;
      shownNow.current = m;
      setLatest((now) => keepSame(now, m));
      if (!pagedOlder.current && !partial) setMore(m.length >= CHAT_PAGE || Boolean(source.hasMoreOfflineMessages?.(chat.id)));
      finish(null);
    }).catch((e: Error) => {
      if (seq !== loadSeq.current) return;
      setLoadError(`Could not load this chat: ${reason(e, 'no answer')}.`);
      setLatest((m) => m ?? []);
      finish(null);
    });
  }, [source, chat.id, chat.hostedId, isOffline]);
  // Read when the computer says a request came or went, when the chat opens or comes back, and by
  // the timer below. Not for every message: an agent writing a long reply would ask each time. One
  // read at a time; news meanwhile is one more read after it.
  const approvalRead = useRef<{ chat: string; again: boolean } | null>(null);
  const loadApprovals = useCallback(() => {
    if (isOffline) { approvalRead.current = null; return; }
    if (approvalRead.current?.chat === chat.id) { approvalRead.current.again = true; return; }
    const read = { chat: chat.id, again: false };
    approvalRead.current = read;
    source.approvals()
      .then((all) => { if (approvalRead.current === read) setApprovals((shown) => keepSame(shown, all.filter((a) => chatMatches(chat, a.chatId)))); })
      .catch(() => undefined)
      .finally(() => {
        if (approvalRead.current !== read) return;
        approvalRead.current = null;
        if (read.again) loadApprovals();
      });
  }, [source, chat.id, chat.hostedId, isOffline]);
  const load = useCallback((tail = false) => { loadMessages(tail); loadApprovals(); }, [loadMessages, loadApprovals]);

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
  // Only a different conversation starts blank. Its state changing (a turn ending, or the list
  // read again over a wobbly connection) or its listed id moving from the host to the agent's own
  // session keeps what is on screen, the message just sent included, and only polls differently.
  const mountedConversation = useRef(conversation);
  useEffect(() => {
    if (mountedConversation.current === conversation) return;
    mountedConversation.current = conversation;
    // A load still running for the chat left behind must not hold up this one.
    loadSeq.current += 1;
    loading.current = false;
    loadAgain.current = null;
    shownNow.current = null;
    freshNow.current = false;
    setFresh(false);
    setPending([]);
    setSentAt(null);
    setLatest(recentMessages(source, chat));
    heldLatest.current = null;
    setLoadError('');
    sendId.current = null;
    setOlder([]);
    setMore(false);
    loadingOlder.current = false;
    pagedOlder.current = false;
  }, [conversation]);
  // Kept once drawn, so a page that cannot be drawn is read again when the chat is opened again.
  useEffect(() => { if (fresh && latest) keepRecent(source, chat, latest); }, [source, conversation, fresh, latest]);
  useEffect(() => {
    // A new chat reads its full page; a state change on the same chat reads only its end.
    load(true);
    if (isOffline) return;
    // A chat with nothing to show yet is checked often, whatever its state says.
    let stopped = false;
    let timer = 0;
    const tick = () => {
      if (stopped) return;
      // Once the chat is on screen the fallback poll reads only its end; coming back to the app
      // reads the full page again.
      load(true);
      // Waiting for a reply is fast whatever the state says: right after a send the list may
      // still call the chat idle. This is the fallback when the desktop's notices do not arrive.
      timer = window.setTimeout(tick, chat.state === 'idle' && !noMessages.current && !awaitingReply.current ? 10000 : 2500);
    };
    timer = window.setTimeout(tick, 2500);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [load, chat.state, chat.id, isOffline]);
  // Right after a send, look again soon rather than at the idle timer's next turn.
  useEffect(() => {
    if (sentAt === null) return;
    const t = window.setTimeout(() => load(true), 1500);
    return () => window.clearTimeout(t);
  }, [sentAt, load]);
  // New messages show the moment the desktop stores them; the timer above stays as the fallback
  // for desktops that do not announce them. A chat with nothing yet reloads on any chat's news,
  // since its agent's own conversation id is not known until the agent first writes.
  useDataChanged(source, ['messages'], (change) => {
    if (hasMessagesFor(change, chat.id, chat.hostedId) || (noMessages.current && change.topics.includes('messages'))) loadMessages(true);
  }, 30);
  useDataChanged(source, ['approvals'], loadApprovals, 30);
  usePushed(source, chat.id, setLatest);

  useEffect(() => {
    const ids = chat.hostedId && chat.hostedId !== chat.id ? [chat.id, chat.hostedId] : [chat.id];
    return registerChatScroll(ids, () => {
      const el = scroller.current;
      if (!el) return null;
      const edge = el.getBoundingClientRect().top;
      const seen = [...el.querySelectorAll<HTMLElement>('[data-event-id]')].find((it) => it.getBoundingClientRect().bottom > edge);
      return { top: el.scrollTop, atBottom: atBottom.current, from: seen && { id: seen.dataset.eventId!, y: seen.getBoundingClientRect().top - edge } };
    });
  }, [chat.id, chat.hostedId]);

  useKeepReading(scroller, atBottom, messages, win.follows);
  // Follow new output only when the reader is already at the bottom; after older history is
  // added above, keep what the reader was looking at where it was.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (messages !== null) {
      const swapped = takeSwapScroll(chat.id, chat.hostedId);
      if (swapped) {
        atBottom.current = swapped.atBottom;
        el.scrollTop = swapped.atBottom ? el.scrollHeight : swapped.top;
        const seen = !swapped.atBottom && swapped.from && el.querySelector(`[data-event-id="${CSS.escape(swapped.from.id)}"]`);
        if (seen) el.scrollTop += seen.getBoundingClientRect().top - el.getBoundingClientRect().top - swapped.from!.y;
        return;
      }
    }
    if (keepFrom.current !== null) {
      el.scrollTop += el.scrollHeight - keepFrom.current;
      keepFrom.current = null;
    } else if (atBottom.current) el.scrollTop = el.scrollHeight;
  }, [messages, chat.id, chat.hostedId]);
  // The end stays in view when the message box takes a line, not at the next update from the agent.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver !== 'function') return undefined;
    const watch = new ResizeObserver(() => { if (atBottom.current) el.scrollTop = el.scrollHeight; });
    watch.observe(el);
    return () => watch.disconnect();
  }, [chat.id]);

  const loadOlder = useCallback(() => {
    if (apart) { win.read(true); return; }
    const first = messages?.[0];
    if (!first || !more || loadingOlder.current || isOffline) return;
    loadingOlder.current = true;
    const id = chat.id;
    source.messages(id, first.id).then((page) => {
      if (id !== chat.id) return;
      pagedOlder.current = true;
      keepFrom.current = scroller.current?.scrollHeight ?? null;
      setOlder((o) => [...page, ...o]);
      setMore(page.length >= CHAT_PAGE);
    }).catch((e: Error) => { if (id === chat.id) setError(`Could not load older messages: ${reason(e, 'no answer')}. Scroll up again to retry.`); }).finally(() => { loadingOlder.current = false; });
  }, [messages, more, source, chat.id, apart, win]);

  /** The person went back in this chat, here or on another device: what came after `id` is not in it now. */
  const cutAfter = useSteady((id: string | null) => {
    const kept = (loaded ?? []).slice(0, (loaded ?? []).findIndex((m) => m.id === id) + 1);
    heldLatest.current = null;
    pagedOlder.current = false;
    shownNow.current = kept;
    setOlder([]);
    setLatest(kept);
    win.leave();
    load();
  });
  /** Opens the earlier version of the chat that has a message; set by the view. */
  const earlier = useRef<((event: string) => Promise<boolean>) | null>(null);

  const ready = latest !== null;
  // Jump to a message found in search, reading only the messages around it when it is not loaded.
  useEffect(() => {
    if (!focusEventId || !ready) return;
    void win.show(focusEventId).then(async (el) => {
      if (el) ringMessage(el);
      else if (el === null && !await earlier.current?.(focusEventId)) setError('Could not find that message in this chat. It may have been removed. Open the chat and scroll up to look for it.');
    }, (e: Error) => setError(`Could not open that message: ${reason(e, 'no answer')}.`)).finally(() => onFocused?.());
  }, [focusEventId, ready]); // eslint-disable-line react-hooks/exhaustive-deps

  const groupKeys = useRef(new Map<string, string>());
  const drawn = useRef<Block[]>([]);
  // Memoised rows compare what they get by identity: an entry nothing happened to stays the same one.
  const view = useMemo(() => (drawn.current = keepSame(drawn.current, blocks(messages || [], groupKeys.current))), [messages]);
  const chatImageSlots = useMemo(() => collectChatImageSlots(messages || []), [messages]);
  const loadedImages = useRef(new Map<string, { name: string; dataUrl: string }>());
  useEffect(() => { loadedImages.current.clear(); }, [chat.id]);
  const onImageLoaded = useCallback((key: string, entry: { name: string; dataUrl: string }) => { cacheBounded(loadedImages.current, key, entry, 32); }, []);
  const buildGallery = useSteady((clickedKey: string, scope: 'reply' | 'chat') => buildChatGallery(chatImageSlots, loadedImages.current, clickedKey, scope));
  const emptyNow = messages !== null && messages.length === 0;
  noMessages.current = emptyNow;
  // A chat that cannot be sent to stays that way when a network wobble reloads its row without the flag.
  const watchOnly = isWatchOnly(chat, KNOWN_MANAGED.get(chat.id));
  useEffect(() => { if (chat.managed !== undefined) KNOWN_MANAGED.set(chat.id, chat.managed); }, [chat.id, chat.managed]);
  const chatOrigin = limitsOriginOfWorkspace(chat.workspace);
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


  const decide = (id: string, allow: boolean, always: boolean | 'provider_session') => {
    if (deciding.has(id)) return;
    setDeciding((d) => new Set(d).add(id));
    act(() => source.decide(id, allow, always)).finally(() => setDeciding((d) => { const next = new Set(d); next.delete(id); return next; }));
  };
  const answer = (id: string, answers: QuestionAnswer[]) => {
    if (deciding.has(id) || !source.answer) return;
    setDeciding((d) => new Set(d).add(id));
    act(() => source.answer!(id, answers)).finally(() => setDeciding((d) => { const next = new Set(d); next.delete(id); return next; }));
  };
  const [switching, setSwitching] = useState(false);
  const switchInFlight = useRef(false);
  const [switchStatus, setSwitchStatus] = useState('');
  const [pendingHandoff, setPendingHandoff] = useState<{
    targetAgent: string;
    targetAgentName: string;
    targetModel: string;
    prep: HandoffPrepare;
  } | null>(null);
  // Actions with a key run once at a time: a second press while one runs does nothing.
  const busy = useBusy();
  const act = (fn: () => Promise<void>, key?: string): Promise<boolean> => {
    const run = () => {
      setError('');
      return fn().then(() => { load(true); onChanged?.(); return true; }).catch((e: Error) => {
        const text = e.message || 'That did not work. Try again.';
        busyError.current = isBusyRefusal(e) ? text : '';
        setError(text);
        return false;
      });
    };
    return key ? busy.run(key, run).then((done) => done ?? false) : run();
  };
  const beginSwitch = async (provider: string, model?: string, quotaWarning = false) => {
    if (switchInFlight.current) return;
    const sameAgent = provider === chat.agent;
    if (sameAgent && (!model || model === chat.model)) return;
    switchInFlight.current = true;
    setSwitching(true);
    setSwitchStatus(sameAgent ? 'Switching models...' : 'Preparing handoff...');
    try {
      await act(async () => {
        const targetModel = model ?? await firstModelId(source, provider);
        if (!sameAgent && source.prepareHandoffSummary) {
          const prep = await source.prepareHandoffSummary(chat.id, provider, targetModel);
          if (prep.needs_question) {
            setPendingHandoff({
              targetAgent: provider,
              targetAgentName: agentName(provider),
              targetModel,
              prep: quotaWarning && prep.mode === 'ai' ? { ...prep, mode: 'ask' } : prep,
            });
            return;
          }
        }
        if (!sameAgent) setSwitchStatus('Switching agents...');
        const result = await source.switchModel(chat.id, provider, targetModel);
        // The agent is mid-turn: like its own CLI, it changes model when this turn ends.
        if (result?.afterTurn) setToast('The new model applies once the current turn ends.');
        const nextId = switchedSessionId(result);
        if (nextId) onSwitchedSession?.(nextId);
      });
    } finally {
      switchInFlight.current = false;
      setSwitching(false);
      setSwitchStatus('');
    }
  };

  return {
    messages, view, loaded, load, loadOlder, more: apart ? apart.more : more, win, loadError, scroller, atBottom, approvals, deciding, decide, answer,
    setApproveScope, visibleScope, endingApprovalSession, setEndingApprovalSession, error, setError, toast, setToast,
    notice, setup, suggestion, settled, reloadSetup, mention, watchOnly, chatOrigin, agentLimits, next, switching, setSwitching,
    pendingHandoff, setPendingHandoff, beginSwitch, onSwitchedSession, act, switchStatus,
    sentAt, setSentAt, setPending, pendingNow, pendingMarks, repliesAtSend, sendId, busy, isOffline, linkState,
    onImageLoaded, buildGallery, unseen, fresh, cutAfter, earlier,
  };
}

type ConversationState = ReturnType<typeof useConversation>;

/**
 * The transcript and composer of one chat, used by the main chat and by chat panes. Files,
 * links and terminals it opens go to the workspace through the callbacks.
 */
function Conversation({ conv, source, chat, limits, onChanged, onOpenPreview, onOpenChange, onOpenBrowser, onOpenTerminal, onAskSideChat, onOpenChat, onOpenTask }: {
  conv: ConversationState;
  source: Source;
  chat: ChatT;
  limits: ProviderLimits[] | null;
  onChanged?: () => void;
  onOpenPreview: (p: Preview) => void;
  /** Opens one file of what a turn changed. */
  onOpenChange?: (change: Change) => void;
  onOpenBrowser: (url?: string) => void;
  onOpenTerminal: () => void;
  onOpenTask: (task: { id: string; label: string }) => void;
  /** Ask in side chat from the selection toolbar, with the selected text. */
  onAskSideChat?: (text: string, question?: string) => Promise<boolean>;
  /** Opens another chat, e.g. a side chat's main chat. */
  onOpenChat?: (id: string) => void;
}) {
  const [fileChoice, setFileChoice] = useState<{ name: string; paths: string[]; open: (path: string) => void } | null>(null);
  const {
    messages, view, loaded, load, loadOlder, more, win, loadError, scroller, atBottom, approvals, deciding, decide, answer,
    setApproveScope, visibleScope, endingApprovalSession, setEndingApprovalSession, error, setError, toast, setToast,
    notice, setup, suggestion, reloadSetup, mention, watchOnly, chatOrigin, agentLimits, next, switching,
    onImageLoaded, buildGallery,
    pendingHandoff, setPendingHandoff, beginSwitch, onSwitchedSession, act, switchStatus,
    sentAt, setSentAt, setPending, pendingNow, pendingMarks, repliesAtSend, sendId, busy, isOffline, linkState, settled,
    unseen, fresh, cutAfter, earlier,
  } = conv;
  // Said only when the computer takes its time: a copy from last time is on screen meanwhile.
  const catchingUp = useSlowLoading(messages !== null && !fresh && !loadError, 1000);
  const quotaPreference = `quota-banner:${source.connection?.desktopId ?? 'local'}:${agentLimits?.provider ?? chat.agent}:${agentLimits?.account ?? ''}`;
  // Not the chat itself: it is a new object on every refresh, and the pictures would load again.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const picture = useMemo(() => loadPicture(source, chat), [source, chat.id, chat.hostedId, chat.workspace]);
  // A tap on a message shows its mark button, and a second tap hides it. Controls, links and
  // selecting text keep their own meaning.
  const [tapped, setTapped] = useState<string | null>(null);
  const tapMessage = (target: HTMLElement) => {
    if (target.closest('a, button, summary, details, input, textarea, select') || !window.getSelection()?.isCollapsed) return;
    const id = target.closest<HTMLElement>('.bubble-wrap, .reply')?.dataset.eventId ?? null;
    setTapped((was) => (was === id ? null : id));
  };
  // A problem and a routine note share the place over the box: the newer one shows, and a problem
  // comes back when a later note fades.
  const [noteNewer, setNoteNewer] = useState(false);
  const handoff = useHandoff(source, chat);
  const continuedAt = useMemo(() => handoffMessageId(handoff, messages), [handoff, messages]);
  const firstAsk = messages?.find((m) => m.role === 'user');
  useLayoutEffect(() => { if (toast) setNoteNewer(true); }, [toast]);
  useLayoutEffect(() => { if (error) setNoteNewer(false); }, [error]);
  // While the link comes back the box works as ever: what is sent then goes out once it is there.
  const linkDown = isOffline && linkTone(linkState) !== 'pending';
  // With the computer away a message waits on this device, where the source can keep it.
  const keeps = linkDown && Boolean(source.outbox);
  const waitingBubble = (text: string) => {
    const split = splitAttachments(text);
    return <>{split.body.trim() && <ClampedBubble text={split.body} />}{split.files.length > 0 && <Attachments source={source} chat={chat} files={split.files} onOpen={openPreview} />}</>;
  };
  /** A message that waited is with the agent now. `seen`: what the chat ended with before that. */
  const wentOut = (text: string, seen: { last: string | null; at: number }) => {
    // Its bubble stays until the agent's own copy is there, which may be already.
    const mark = takenFromQueue(loaded || [], text, seen, pendingNow.current.length);
    if (!mark) return;
    const local: Message = { id: `local-${crypto.randomUUID()}`, role: 'user', text, tool: null, at: new Date().toISOString() };
    pendingMarks.current.set(local.id, mark);
    setPending((list) => [...list, local]);
    load(true);
  };
  /** One that waited on this device went out a moment ago: the agent's copy is known by its words and time. */
  const sentNow = (text: string) => {
    const byWords = { last: '', at: Date.now() };
    if (takenFromQueue(loaded || [], text, byWords, 0)) wentOut(text, loaded ? { last: loaded.at(-1)?.id ?? null, at: byWords.at } : byWords);
  };
  const offlineSaveProblem = source.offlineSaveProblem?.(chat.id);
  // A card above answers the agent here, so a banner sending you to its terminal would ask twice.
  const setupShown = Boolean(setup) && !(approvals.length > 0 && (setup?.blocker === 'permission' || setup?.blocker === 'setup'));
  // What says why Send is off: the offline banner, or the setup step.
  const blockedId = useId();
  const openPreview = useSteady(onOpenPreview);
  const pluginPrompts = usePluginContributions(source).commands;
  const openBrowser = onOpenBrowser;
  const openTerminal = () => onOpenTerminal();
  const back = useGoBack({
    source, chat, messages, view, whole: { start: !more, end: !win.apart },
    offered: !watchOnly && !isRemoteChat(chat) && chat.agent !== 'generic-cli' && !linkDown,
    cutAfter, onChange: onOpenChange, onError: setError, onToast: setToast,
  });
  earlier.current = back.show;
  const drawEarlier = (list: Message[]) => blocks(list).map((b) => (
    <MessageRow key={b.key} source={source} chatId={chat.id} b={b} handoff={null} tapped={b.kind === 'message' && tapped === b.m.id}
      his={false} picture={picture} onOpen={openPreview} onImageLoaded={onImageLoaded} buildGallery={buildGallery} onToast={setToast} />
  ));
  // A picture or diagram opened from a reply is selected from into this chat.
  const selections: AgentTarget = {
    blocked: quoteBlocked(watchOnly ? { ...chat, managed: false } : chat, isRemoteChat(chat)),
    notice: setToast,
    add: (text, files) => { if (!putInChat(chat, text, files)) setToast('The message box is not open, so the selection has nowhere to go. Reopen the chat and try again.'); },
  };

  return (
    <>
      <SelectionToolbar scroller={scroller} quoteBlocked={quoteBlocked(watchOnly ? { ...chat, managed: false } : chat, isRemoteChat(chat))}
        onQuote={(text) => { if (!quoteIntoBox(chat, text)) setToast('The message box is not open, so the quote has nowhere to go. Reopen the chat and try again.'); }}
        onSide={(text) => (onAskSideChat ? onAskSideChat(text) : setToast('Side chats open beside a chat. Open this chat in the workspace, then try again.'))}
        onNotice={setToast} />
      <SideChatBanner source={source} chat={chat} messages={messages} onOpenChat={onOpenChat} />
      <AskRail scroller={scroller} messages={messages} />
      {fileChoice && (
        <div className="file-choice" role="group" aria-label={`Files named ${fileChoice.name}`}>
          <p className="meta">More than one file is named {fileChoice.name}. Open:</p>
          <div className="file-choice-list">
            {fileChoice.paths.map((path) => (
              <button key={path} type="button" className="btn ghost sm ellipsis" title={path} onClick={() => { fileChoice.open(path); setFileChoice(null); }}>{path}</button>
            ))}
          </div>
          <button type="button" className="btn ghost sm" aria-label="Close" onClick={() => setFileChoice(null)}><Icon name="close" size={14} /></button>
        </div>
      )}
      <FindInChat key={`find-${conversationKey(chat)}`} source={source} chat={chat} win={win} loaded={loaded} scroller={scroller} offline={isOffline} />
      <SendToAgent.Provider value={selections}>
      <div className="chat-scroll" ref={scroller} onScroll={(e) => {
        const el = e.currentTarget;
        atBottom.current = win.follows(el);
        if (el.scrollTop < 400) loadOlder();
        if (win.apart && el.scrollHeight - el.scrollTop - el.clientHeight < 400) win.read(false);
      }}>
        <div className="chat-column" onClick={(e) => { tapMessage(e.target as HTMLElement); if ((e.target as HTMLElement).closest?.('.md a')) followLink(e, { source, chat, onOpen: openPreview, onBrowser: openBrowser, onError: setToast, onChoose: (name, paths, open) => setFileChoice({ name, paths, open }) }); }}>
          <LoadingState loading={messages === null} error={messages === null ? loadError : ''} what="the conversation" onRetry={() => load()} skeleton={<SkChat />} />
          {more && messages !== null && !isOffline && <p className="older-note">Earlier messages load as you scroll up. <button type="button" className="btn sm" onClick={loadOlder}>Load earlier messages</button></p>}
          {more && messages !== null && linkDown && <p className="older-note" role="status">Earlier messages are on your desktop.</p>}
          {loadError && messages !== null && <p className="notice" role="alert"><span className="grow">{loadError}</span><button type="button" className="btn sm" onClick={() => load()}>Retry</button></p>}
          {messages !== null && view.length === 0 && !loadError && chat.state !== 'running' && <EmptyState size="fill" title="No messages yet" reason={isRemoteChat(chat) ? 'This agent runs in its terminal on another machine: its replies show in the agent terminal, and you can type there.' : watchOnly ? 'Its messages show here as the agent works.' : 'Say what you want to build.'} />}
          <EditFrom.Provider value={back.start}>
          <Shown.Provider value={win.shown}>
          {back.under('', drawEarlier)}
          {view.map((b) => (<Fragment key={b.key}>
            <MessageRow source={source} chatId={chat.id} b={b}
              handoff={b.kind === 'message' && b.m.id === continuedAt ? handoff : null}
              tapped={b.kind === 'message' && tapped === b.m.id}
              his={b.kind === 'message' && Boolean(chat.byJake) && !more && b.m === firstAsk}
              picture={picture} onOpen={openPreview} onImageLoaded={onImageLoaded} buildGallery={buildGallery} onToast={setToast} />
            {back.under(b.key, drawEarlier)}
          </Fragment>))}
          {back.other(drawEarlier)}
          </Shown.Provider>
          </EditFrom.Provider>
          {win.apart && <p className="older-note">Newer messages load as you scroll down.</p>}

          {messages !== null && fresh && !win.apart && !watchOnly && !isRemoteChat(chat) && <GrowingReply key={`growing-${conversationKey(chat)}`} source={source} chat={chat} messages={messages} active={(chat.state === 'running' || sentAt !== null) && !settled && !isOffline} scroller={scroller} following={atBottom} />}
          {(chat.state === 'running' || sentAt !== null) && !settled && approvals.length === 0 && !setup?.blocker && messages !== null && fresh && <Working source={source} chat={chat} messages={messages} />}
          {messages?.at(-1)?.cut ? <p className="older-note" role="status">{linkState === 'offline' ? 'The rest is on your computer, which is not answering.' : 'The rest is loading.'}</p>
            : catchingUp && <p className="older-note" role="status">Getting the latest messages.</p>}
          {unseen && sentAt === null && (
            <div className="inline-ask" role="status">
              <span className="grow">The agent has not shown your last message yet. It may not have reached the agent. Resend it, or dismiss this if the agent already has it.</span>
              <button className="btn sm" type="button" onClick={() => {
                const text = unseen.text;
                setPending((list) => list.filter((p) => p.id !== unseen.id));
                void act(async () => {
                  const local: Message = { id: `local-${Date.now().toString(36)}`, role: 'user', text, tool: null, at: new Date().toISOString() };
                  if (loaded !== null) pendingMarks.current.set(local.id, { last: loaded.length ? loaded[loaded.length - 1].id : null, ahead: 0 });
                  setPending((list) => [...list, local]);
                  try {
                    const receipt = source.sendWithReceipt ? await source.sendWithReceipt(chat.id, text, `ui-${crypto.randomUUID()}`) : (await source.send(chat.id, text), null);
                    if (receipt?.status === 'queued' || receipt?.status === 'waiting') setPending((list) => list.filter((p) => p.id !== local.id));
                    if (receipt?.status === 'queued') queuedNow(chat.id, String(receipt.id ?? local.id), text);
                  } catch (e) {
                    setPending((list) => list.filter((p) => p.id !== local.id));
                    throw e;
                  }
                  load(true);
                });
              }}>Resend</button>
              <button className="icon-btn" type="button" aria-label="Dismiss" title="Dismiss" onClick={() => setPending((list) => list.filter((p) => p.id !== unseen.id))}><Icon name="close" size={15} /></button>
            </div>
          )}
          {approvals.map((a) => a.questions?.length ? (
            <QuestionCard key={a.id} approval={a} busy={deciding.has(a.id)} onAnswer={(answers) => answer(a.id, answers)}
              onSkip={() => decide(a.id, false, false)} />
          ) : (
            <div key={a.id} className="inline-ask" role="group" aria-label="The agent is asking">
              <span className="grow">{a.summary}</span>
              {a.detail && <pre className="ask-detail" tabIndex={0} aria-label="Exactly what will be sent">{a.detail}</pre>}
              <button type="button" className="btn primary" disabled={deciding.has(a.id)} onClick={() => decide(a.id, true, false)}>Allow</button>
              <button type="button" className="btn" disabled={deciding.has(a.id)} onClick={() => decide(a.id, false, false)}>Deny</button>
              {a.nativeSessionScope ? <button type="button" className="btn" onClick={() => setApproveScope(a)}>Allow this command for the session</button>
                : !source.connection && !a.detail && <button type="button" className="btn" disabled={deciding.has(a.id)} onClick={() => decide(a.id, true, true)}>Always in this chat</button>}
            </div>
          ))}

          {switchStatus && !pendingHandoff && <div className="notice" role="status"><progress className="handoff-progress" aria-label={switchStatus} /><span>{switchStatus}</span></div>}
          {agentLimits && (
            <QuotaBanner key={quotaPreference} preference={quotaPreference} current={agentLimits} next={next}
              switching={switching} onSwitch={(provider) => void beginSwitch(provider, undefined, true)} />
          )}
          {(!watchOnly || chat.agent === 'generic-cli') && !isRemoteChat(chat) && <AgentEnded key={`exit-${conversationKey(chat)}`} source={source} chat={chat} onResumed={() => { load(); onChanged?.(); }} onError={setError} />}
          <SpendLimitNotice source={source} chatId={chat.id} />
          <HabitNotice source={source} chatId={chat.id} />
          {!watchOnly && <ResumeOnReset key={`resume-${conversationKey(chat)}`} source={source} sessionId={chat.id} offer={agentLimits?.headline?.leftPct === 0} />}
          {/* Last, whatever the agent says meanwhile: they are said after it. */}
          {messages !== null && <QueuedMessages key={`queued-${conversationKey(chat)}`} source={source} chat={chat} saved={loaded ?? []} lastYours={loaded?.findLast((m) => m.role === 'user')?.id} newest={loaded?.at(-1)?.id ?? null} onTaken={() => load(true)} onToast={setToast} bubble={waitingBubble} onSent={wentOut} />}
          <WaitingMessages source={source} chats={[chat.id, chat.hostedId, ...(chat.aliasIds ?? [])]} bubble={waitingBubble} onToast={setToast}
            onSent={(id, text, queued) => (queued ? queuedNow(chat.id, id, text) : sentNow(text))} />
        </div>
      </div></SendToAgent.Provider>
      <ToLatest scroller={scroller} following={atBottom} onLeave={win.apart ? win.leave : undefined} />

      {visibleScope && <Confirm title="Allow this command for the agent session?"
        body={`${visibleScope.nativeSessionScope}. To revoke it, end the agent session from Approval settings.`}
        action="Allow for session" onCancel={() => setApproveScope(null)}
        onConfirm={() => {
          setApproveScope(null);
          // Through `decide`, so Allow and Deny stay disabled while this answer is on its way.
          decide(visibleScope.id, true, 'provider_session');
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
      {/* Typing in the box means the person has moved on from a problem shown above it. */}
      <div className="chat-composer" onInput={error || notice[4] ? () => { setError(''); if (notice[4]) setToast(''); } : undefined}>
        {/* Both float above the box, so neither moves the transcript; the newer takes the place of the other.
            A problem stays until dismissed, so it can be read in full. */}
        {error && !(toast && noteNewer) ? <p className="chat-toast notice" role="alert"><span className="grow">{error}</span><button type="button" className="icon-btn chat-toast-close" aria-label="Dismiss" onClick={() => setError('')}><Icon name="close" size={14} /></button></p>
          : <Toast of={notice} />}
        <LiveActivityPill source={source} chat={chat} onOpenChat={onOpenChat} onOpenTask={onOpenTask} onError={setError} />
        {source.desktop && <GuestBar source={source} chat={chat} />}
        {setup && setupShown && <div id={isOffline ? undefined : blockedId} className="composer-notice"><SetupNotice source={source} chat={chat} setup={setup} onDone={() => { reloadSetup(); load(); }} onTerminal={() => openTerminal()} /></div>}
        {chat.hibernated && (
          <div className="hibernated-banner" role="status">
            <span className="hibernated-badge" title="Hibernated"><Icon name="moon" size={12} /><span className="sr-only">Hibernated</span></span>
            <span className="grow">
              Session paused to save memory
              {chat.freedMemoryBytes ? ` (${Math.max(1, Math.round(chat.freedMemoryBytes / (1024 * 1024)))} MB freed)` : ''}.
              {' '}{source.desktop ? 'Send a message or press Wake to resume.' : 'Send a message to wake it.'}
            </span>
            {source.desktop && <button
              type="button"
              className="btn primary"
              disabled={busy.busy('wake')}
              onClick={() => void act(() => source.desktop!.post<{ notice?: string | null }>(`sessions/${encodeURIComponent(chat.id)}/wake`, {}).then((res) => {
                if (res?.notice) setToast(res.notice);
                load();
              }), 'wake')}
            >
              {busy.busy('wake') ? 'Waking...' : 'Wake session'}
            </button>}
          </div>
        )}
        {!isOffline && offlineSaveProblem && (
          <div className="offline-chat-banner" role="status">
            <span className="grow">{offlineSaveProblem}</span>
          </div>
        )}
        {isRemoteChat(chat) ? (
          <RemoteChatBar source={source} sessionId={chat.hostedId || chat.id} onOpenTerminal={() => openTerminal()} onChanged={() => { load(); onChanged?.(); }} />
        ) : chat.agent === 'generic-cli' ? (
          <div className="watch-bar">
            <span className="grow">Tokens, cost and limits are not reported.</span>
            <PluginPrompts prompts={pluginPrompts} sending={busy.busy('prompt')} onSend={(prompt) => void act(() => source.send(chat.id, prompt).then(() => setToast('Prompt sent to the agent.')), 'prompt')} />
            <button type="button" className="btn" disabled={isOffline} onClick={() => openTerminal()}>Open agent terminal</button>
            {chat.hostedId && source.desktop && <button type="button" className="btn" disabled={busy.busy('stop')} onClick={() => void act(() => source.desktop!.post(`/api/v1/sessions/${encodeURIComponent(chat.id)}/stop`).then(() => undefined).catch(() => { throw new Error('The terminal host did not accept the stop request. Check whether the session is still running and try again.'); }), 'stop')}>{busy.busy('stop') ? 'Stopping...' : 'Stop session'}</button>}
          </div>
        ) : watchOnly ? (
          <div className="watch-bar" role="status">
            <Icon name="external" size={16} />
            {chat.parentSessionId ? (
              // A subagent takes its instructions from the agent that started it, for every agent.
              <span className="grow">This subagent is run by its parent chat, so it takes no messages of its own. You can follow it here; to change what it does, reply in the parent chat.</span>
            ) : chat.canContinueHere === false ? (
              // Only chats started in a terminal can move; the daemon refuses the rest, so offer no button.
              <span className="grow">This chat runs in {chat.surface || 'another app'}, so only that app can send it messages. You can follow it here. To keep working from Noyce, start a new chat in this project.</span>
            ) : <>
              <span className="grow">{chat.state === 'running'
                ? `This chat is working in ${chat.surface || 'another app'}. When it finishes and you close it there, you can continue it here.`
                : `This chat runs in ${chat.surface || 'another app'}. You can watch it here; to reply from Noyce, continue it here.`}</span>
              <button type="button" className="btn primary" disabled={busy.busy('continue') || chat.state === 'running'} onClick={() => void act(() => source.command({ type: 'continue_here', session_id: chat.id }, 'continue_here_ack', 90000).then(() => undefined), 'continue')}>{busy.busy('continue') ? 'Moving...' : 'Continue in Noyce'}</button>
            </>}
          </div>
        ) : (
        <>
        {back.bar}
        {back.dialog}
        <Composer
          source={source}
          mention={mention}
          draftKey={conversationKey(chat)}
          draftIds={[chat.id, chat.hostedId, ...(chat.aliasIds ?? [])]}
          // Up arrow: the person's own messages. A chat Jake started opens with Jake's words, not theirs.
          history={(win.apart ? loaded : messages)?.filter((m) => !(chat.byJake && !more && m === firstAsk))}
          switchOff={chat.canSwitchModel === false ? `${agentName(chat.agent)} chats keep the agent and model they started with. To use another, start a new chat.` : undefined}
          sessionId={chat.id}
          canSchedule
          limits={limits}
          origin={chatOrigin}
          agent={chat.agent}
          model={chat.model ?? null}
          effortChat={chat.managed ? chat.id : undefined}
          onAgent={(provider, model) => void beginSwitch(provider, model || undefined)}
          project={chat.project}
          chips={false}
          onToast={setToast}
          onOpenTerminal={(chat.hostedId || chat.managed) && !isOffline ? () => openTerminal() : undefined}
          disabled={linkDown && !keeps}
          compact
          approvals={!watchOnly && chat.agent !== 'generic-cli' ? {
            managed: chat.managed,
            onOpenTerminal: () => openTerminal(),
            onEndSession: () => setEndingApprovalSession(true),
          } : undefined}
          planModeControl={!watchOnly && setup?.planMode != null ? (
            <PlanModeToggle source={source} chat={chat} on={setup.planMode} onChanged={reloadSetup} onError={setError} />
          ) : undefined}
          placeholder={keeps ? 'Offline. Messages wait here for your computer' : linkDown ? 'Offline. You can read, not send.' : 'Reply, @ to mention files, / for commands'}
          running={((chat.state === 'running' && !settled) || Boolean(setup?.busy)) && !setup?.blocker && !setup?.limitMessage}
          suggestion={suggestion}
          hasQueued={Boolean(chat.queuedCount) && !setup?.blocker && !setup?.limitMessage}
          sendBlocked={!keeps && (Boolean(setup?.blocker) || linkDown)}
          sendBlockedBy={linkDown ? 'link-pill' : setup?.blocker && setupShown ? blockedId : undefined}
          onStop={() => void act(() => source.interrupt(chat.id), 'interrupt').finally(reloadSetup)}
          stopping={busy.busy('interrupt')}
          onPreviewFile={(file) => { void previewLocalFile(file).then(openPreview).catch((e: Error) => setError(e.message)); }}
          onSend={back.send((text, { files, dueAt, signal, shell, sendNow }) => {
            if (!shell && /^\/btw(?:\s|$)/i.test(text)) {
              const question = text.slice(4).trim();
              if (!question || files.length || dueAt || !onAskSideChat) {
                setError('Type /btw followed by your question in an open chat, with no attachments or schedule.');
                return Promise.resolve(false);
              }
              return onAskSideChat('', question);
            }
            return act(async () => {
              if (keeps && (files.length || dueAt || shell)) throw new Error(`Your computer cannot be reached, and only plain messages can wait for it. ${files.length ? 'Remove the files to send the words later, or try again' : 'Try again'} when it is back.`);
              const message = shell ? text : await withAttachments(source, chat.id, text, files, signal);
              if (dueAt) {
                const id = `s-${Date.now().toString(36)}`;
                await source.command({ type: 'schedule', session_id: chat.id, id, text: message, due_at: dueAt }, 'schedule_ack');
                queuedNow(chat.id, id, message, dueAt);
              } else {
                const local: Message = { id: `local-${Date.now().toString(36)}`, role: 'user', text: shell ? `!${message}` : message, tool: null, at: new Date().toISOString() };
                // Sent before the chat loaded: only matching words can tell its saved copy apart.
                if (loaded !== null) pendingMarks.current.set(local.id, { last: loaded.length ? loaded[loaded.length - 1].id : null, ahead: pendingNow.current.length });
                setPending((list) => [...list, local]);
                repliesAtSend.current = new Set((loaded || []).filter((m) => m.role !== 'user').map((m) => m.id));
                setSentAt(Date.now());
                try {
                  if (sendId.current?.text !== message) sendId.current = { text: message, id: `ui-${crypto.randomUUID()}` };
                  if (shell && !source.sendWithReceipt) throw new Error('This source cannot run shell commands.');
                  const messageId = sendId.current.id;
                  const receipt = source.sendWithReceipt ? await source.sendWithReceipt(chat.id, message, messageId, shell) : (await source.send(chat.id, message), null);
                  sendId.current = null;
                  if (receipt?.status === 'waiting') {
                    setPending((list) => list.filter((p) => p.id !== local.id));
                    setSentAt(null);
                    return;
                  }
                  if (receipt?.status === 'queued') {
                    setPending((list) => list.filter((p) => p.id !== local.id));
                    setSentAt(null);
                    let waits = true;
                    const ended = { last: loaded?.at(-1)?.id ?? null, at: Date.now() };
                    if (sendNow) {
                      try {
                        const action = await source.command({ type: 'send_now', session_id: chat.id, id: receipt.id ?? messageId, now: true }, 'send_now_ack');
                        // Words follow what actually happened to the message, from the desktop's receipt.
                        const sent = sendNowReceipt(action);
                        setToast(sent.text);
                        waits = !sent.delivered && !sent.uncertain;
                        // In the agent's own queue it is listed as waiting there.
                        if (sent.delivered && action.send_now_mode !== 'native_queue' && action.send_now_mode !== 'background') wentOut(message, ended);
                        if (sent.needsInterrupt) window.dispatchEvent(new CustomEvent('noyce:queue-interrupt-offer', { detail: receipt.id ?? messageId }));
                      } catch (cause) {
                        setToast(`Message queued. Send now could not be confirmed: ${cause instanceof Error ? cause.message : 'the agent did not respond'}`);
                      }
                    }
                    // One that went out is in the chat or in the agent's own queue: listing it here too showed it twice.
                    if (waits) queuedNow(chat.id, String(receipt.id ?? messageId), message);
                    else window.dispatchEvent(new CustomEvent('noyce:queue-changed', { detail: null }));
                  }
                } catch (e) {
                  // Sent again after "it may have arrived", it is a new message: the person looked.
                  if (['uncertain', 'other_words'].includes(errorCode(e))) sendId.current = null;
                  setPending((list) => list.filter((p) => p.id !== local.id));
                  setSentAt(null);
                  reloadSetup();
                  throw e;
                }
                load(true);
              }
            });
          })}
        />
        </>
        )}
      </div>
      {pendingHandoff && (
        <HandoffSummaryDialog
          source={source}
          chatId={chat.id}
          targetAgent={pendingHandoff.targetAgent}
          targetAgentName={pendingHandoff.targetAgentName}
          targetModel={pendingHandoff.targetModel}
          prep={pendingHandoff.prep}
          onCancel={() => setPendingHandoff(null)}
          onSwitched={(result) => {
            setPendingHandoff(null);
            const nextId = switchedSessionId(result);
            if (nextId) onSwitchedSession?.(nextId);
            load();
            onChanged?.();
          }}
        />
      )}
    </>
  );
}

/** A chat's state in plain words; `short` is for the Add pane menu. */
function chatStateLabel(item: ChatT, short = false): string {
  if (item.state === 'running') return 'Working';
  if (item.state === 'waiting') return short ? 'Waiting' : 'Waiting for you';
  const at = ago(item.lastAt);
  if (!at) return 'Idle';
  if (at === 'now') return short ? 'Just now' : 'Idle, active just now';
  return short ? `${at} ago` : `Idle, last active ${at} ago`;
}

/**
 * Another chat open as a workspace pane: the same transcript and composer as the main chat, so
 * two agents can be watched and answered side by side. Closing the pane only hides it; the
 * agent keeps running.
 */
export function ChatPane({ paneId, source, chat, limits, position, onChanged, onSwitchedSession, onOpenMain, onClose, onOpenPreview, onOpenChange, onOpenBrowser, onOpenTerminal, onAskSideChat, onOpenChat, onOpenTask }: {
  paneId: WorkspacePane;
  source: Source;
  chat: ChatT;
  limits: ProviderLimits[] | null;
  position?: CSSProperties;
  onChanged?: () => void;
  onSwitchedSession?: (nextId: string) => void;
  onOpenMain: () => void;
  onClose: () => void;
  onOpenPreview: (p: Preview) => void;
  onOpenChange?: (change: Change) => void;
  onOpenBrowser: (url?: string) => void;
  onOpenTerminal: () => void;
  onOpenTask: (task: { id: string; label: string }) => void;
  onAskSideChat?: (text: string, question?: string) => Promise<boolean>;
  onOpenChat?: (id: string) => void;
}) {
  const conv = useConversation({ source, chat, limits, onChanged, onSwitchedSession });
  const title = chat.title || chat.project;
  const agent = agentName(chat.agent);
  return (
    <section className="panel chat chat-pane" data-pane={paneId} style={position} aria-label={`Chat pane: ${title}`}>
      <header className="diff-head chat-pane-head">
        <PaneDragHandle pane={paneId} />
        <span className={`dot ${dotState(chat)}`} aria-hidden="true" />
        <span className="grow chat-pane-title" title={`${title} · ${agent} · ${chatStateLabel(chat)} · ${chat.project}`}>
          <b className="ellipsis">{title}</b>
          <span className="faint ellipsis">{agent} · {chatStateLabel(chat)}{chat.managed === false ? ` · runs in ${chat.surface || 'another app'}` : ''}</span>
        </span>
        <button type="button" className="icon-btn" aria-label={`Find in chat: ${title}`} title={`Find in chat${inBrackets(keysOf('find'))}`} onClick={() => openFind(chat.id)}><Icon name="search" size={15} /></button>
        <ShareChat source={source} chat={chat} />
        <ExportChatMenu source={source} chat={chat} onToast={conv.setToast} />
        <button type="button" className="btn sm chat-pane-open" aria-label="Open as main chat" title="Open as main chat" onClick={onOpenMain}><Icon name="open" size={15} /><span className="chat-pane-open-label">Open as main chat</span></button>
        <button type="button" className="icon-btn" aria-label={`Close chat pane: ${title}`} title="Close pane. The agent keeps running." onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <Conversation conv={conv} source={source} chat={chat} limits={limits} onChanged={onChanged}
        onOpenPreview={onOpenPreview} onOpenChange={onOpenChange} onOpenBrowser={onOpenBrowser} onOpenTerminal={onOpenTerminal} onAskSideChat={onAskSideChat} onOpenChat={onOpenChat} onOpenTask={onOpenTask} />
    </section>
  );
}

/**
 * The "+" in the chat header: opens the Add pane menu under it. Clicking outside, choosing an item
 * or pressing Escape closes it, and focus goes back to the button.
 */
function AddPaneMenu({ onOpen, children }: { onOpen: () => void; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const menu = useViewportMenu<HTMLDivElement>(open);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menuId = useId();
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => { if (!wrap.current?.contains(event.target as Node)) setOpen(false); };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener('pointerdown', outside);
    window.addEventListener('keydown', escape, true);
    return () => { document.removeEventListener('pointerdown', outside); window.removeEventListener('keydown', escape, true); };
  }, [open]);
  return (
    <div className="add-pane" ref={wrap}>
      <button ref={trigger} type="button" className="icon-btn add-pane-trigger" aria-label="Add pane" title="Add pane" aria-expanded={open} aria-controls={open ? menuId : undefined}
        onClick={() => { if (!open) onOpen(); setOpen(!open); }}><Icon name="plus" size={16} /></button>
      {open && <div ref={menu} id={menuId} className="add-pane-menu" role="group" aria-label="Add pane" onClick={(event) => { if ((event.target as Element).closest('button')) setOpen(false); }}>{children}</div>}
    </div>
  );
}

export function Chat({ source, chat, chats = null, limits, onOpenChat, onOpenJiraSettings, onOpenMachineSettings, onOpenAccountSettings, onOpenSpotifySettings, spotifyConnected, panelOpen, onOpenPanel, onClosePanel, layout, onChanged, onSwitchedSession, workspaceBridgeRef, focusEventId, onFocused, openPrRequest, onPrOpened, openDiffRequest = null, onDiffOpened, initialLaunch = null, onInitialLaunchConsumed }: {
  source: Source;
  chat: ChatT;
  /** Every chat the shell has listed, so chat panes follow their chat's state. */
  chats?: ChatT[] | null;
  limits: ProviderLimits[] | null;
  onOpenChat: (id: string) => void;
  onOpenJiraSettings?: () => void;
  /** Opens Settings > Machines; absent where that page is not offered. */
  onOpenMachineSettings?: () => void;
  onOpenAccountSettings?: () => void;
  onOpenSpotifySettings?: () => void;
  spotifyConnected: boolean;
  panelOpen: boolean;
  onOpenPanel?: () => void;
  onClosePanel?: () => void;
  layout: ReturnType<typeof useWorkspaceLayout>;
  /** Tells the shell to reload the chat list after an action (e.g. a switch changes the agent). */
  onChanged?: () => void;
  /** Transitions the active route/session when a switch creates or moves to a new session id. */
  onSwitchedSession?: (nextId: string) => void;
  workspaceBridgeRef?: React.MutableRefObject<WorkspaceBridge | null>;
  /** Optional message event id to scroll into view and briefly highlight (e.g. from search). */
  focusEventId?: string | null;
  onFocused?: () => void;
  /** Set (to any new number) to open this chat's diff, as Activity's Open diff does. */
  openDiffRequest?: number | null;
  /** A pull request to open in its tab, as the Pull requests page asks. */
  openPrRequest?: number | null;
  onPrOpened?: () => void;
  onDiffOpened?: () => void;
  initialLaunch?: InitialLaunch | null;
  onInitialLaunchConsumed?: (launch: InitialLaunch) => void;
}) {
  const chatViewsRef = useRef<string[]>([]);
  const conv = useConversation({
    source,
    chat,
    limits,
    onChanged,
    onSwitchedSession: (nextId) => {
      if (nextId !== chat.id && chatViewsRef.current.length) beginPaneSwap(nextId, chatViewsRef.current);
      if (onSwitchedSession) onSwitchedSession(nextId);
      else if (nextId !== chat.id) onOpenChat(nextId);
    },
    focusEventId,
    onFocused,
    initialLaunch,
    onInitialLaunchConsumed,
  });
  const { messages, load, act, setError, setToast, watchOnly } = conv;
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
  // The main agent terminal; workspace shells are their own panes in terminalViews.
  const [terminal, setTerminalKind] = useState<null | 'agent'>(chat.agent === 'generic-cli' ? 'agent' : null);
  // A closed browser pane stays in this list, hidden, so reopening it brings its tabs back.
  const [browserViews, setBrowserViews] = useState<BrowserView[]>([]);
  const [terminalViews, setTerminalViews] = useState<{ id: string; chat: ChatT; workspace: boolean }[]>([]);
  const [agentChoices, setAgentChoices] = useState<ChatT[]>([]);
  const [models, setModels] = useState<Model[]>([]);
  useEffect(() => {
    let alive = true;
    source.models(originOfWorkspace(chat.workspace)).then((list) => { if (alive) setModels(list); }).catch(() => { if (alive) setModels([]); });
    return () => { alive = false; };
  }, [source, chat.workspace]);
  /** The chat started for a review whose comments did not reach it yet; sending again reuses it. */
  const reviewLaunch = useRef<{ key: string; id: string } | null>(null);
  const paneChoices = addPaneChoices(agentChoices, chat.id);
  const chatChoices = chatPaneChoices(agentChoices, chat);
  // Other chats open as panes beside this one, by id. Their state comes from the shell's list.
  const [chatViews, setChatViews] = useState<string[]>(() => takePaneSwap(chat.id, chat.hostedId));
  chatViewsRef.current = chatViews;
  // Pull requests open as tabs, by number; `new` is the create form for this branch.
  const [prViews, setPrViews] = useState<(number | 'new')[]>([]);
  // Agent graphs open as tabs: a chat id, or `all` for every active chat (AgentGraphPane.tsx).
  const [graphViews, setGraphViews] = useState<string[]>([]);
  // What background tasks print (TaskOutput.tsx), each of this chat or of one beside it.
  const [taskViews, setTaskViews] = useState<{ chat: string; id: string; label: string }[]>([]);
  // The Workers pane: this chat's workers and its folder's plans (WorkersPane.tsx).
  const [workersPaneOpen, setWorkersPaneOpen] = useState(false);
  const [spotifyPaneOpen, setSpotifyPaneOpen] = useState(false);
  const [devicePaneOpen, setDevicePaneOpen] = useState(false);
  // Plugin panels open as panes beside the chat, by "<plugin>:<panel>" (Settings > Plugins).
  const [pluginViews, setPluginViews] = useState<string[]>([]);
  const pluginPanels = usePluginContributions(source).panels.filter((p) => p.url);
  const findChat = (id: string) => [...(chats ?? []), ...agentChoices].flatMap((item) => [item, ...item.subagents]).find((item) => item.id === id || item.hostedId === id);
  // What is open right now, for the add-pane paths below (panes is worked out further down).
  const panesRef = useRef<WorkspacePane[]>([]);
  // A pane waiting for room: the grid holds GRID_LIMIT panes, so one must close first.
  const [roomFor, setRoomFor] = useState<{ label: string; open: () => void; cancel?: () => void } | null>(null);
  /**
   * Every way of adding a pane goes through here. A pane already open just opens; a new one opens
   * when the grid has room, or asks which pane to replace. Phones show one pane at a time.
   */
  const withRoom = (pane: WorkspacePane | null, label: string, open: () => void, cancel?: () => void) => {
    const phoneWidth = typeof matchMedia === 'function' && matchMedia('(max-width: 760px)').matches;
    if ((pane && panesRef.current.includes(pane)) || phoneWidth || panesRef.current.length < GRID_LIMIT) { open(); return; }
    roomFor?.cancel?.();
    setRoomFor({ label, open, cancel });
  };
  const openChatPane = (id: string) => {
    if (id === chat.id) return;
    const other = findChat(id);
    withRoom(`chat:${id}`, other ? `the chat ${other.title || other.project}` : 'the chat', () => {
      setChatViews((ids) => ids.includes(id) ? ids : [...ids, id]);
      activatePane(`chat:${id}`);
    });
  };
  /** Swaps a chat pane with the main chat: the old main chat takes the pane's place and size. */
  const openAsMain = (id: string, other: ChatT) => {
    const views: string[] = [];
    for (const item of chatViews) {
      const next = item === id ? chat.id : item;
      if (next !== other.id && next !== other.hostedId && !views.includes(next)) views.push(next);
    }
    layout.apply(renamePane(layout.saved, `chat:${id}`, `chat:${chat.id}`), false);
    beginPaneSwap(other.id, views);
    onOpenChat(other.id);
  };
  // Closing a chat pane only hides it: nothing is sent to its agent.
  const closeChatPane = (id: string) => setChatViews((ids) => ids.filter((item) => item !== id));
  // Side chats started from the selection toolbar (Ask in side chat), and their stand-in rows.
  const sideChats = useSideChats({ source, setChatViews, activatePane: (pane) => activatePane(pane), withRoom, onChanged });
  const findPaneChat = (id: string) => findChat(id) ?? sideChats.sides[id]?.chat;
  const openPrPane =(n: number | 'new') => withRoom(`pr:${n}`, n === 'new' ? 'a new pull request' : `pull request ${n}`, () => {
    setPrViews((ids) => ids.includes(n) ? ids : [...ids, n]);
    activatePane(`pr:${n}`);
  });
  const openTaskPane = (of: string, { id, label }: { id: string; label: string }) => withRoom(`task:${of}/${id}`, label, () => {
    setTaskViews((views) => views.some((view) => view.chat === of && view.id === id) ? views : [...views, { chat: of, id, label }]);
    activatePane(`task:${of}/${id}`);
  });
  const openGraphPane = (target: string) => withRoom(`graph:${target}`, target === 'all' ? 'the agent graph of every active chat' : 'the agent graph', () => {
    setGraphViews((ids) => ids.includes(target) ? ids : [...ids, target]);
    activatePane(`graph:${target}`);
  });
  /** Open diff from the agent graph: this chat's first changed file, or the other chat itself. */
  const openGraphDiff = (id: string) => {
    if (id !== chat.id && id !== chat.hostedId) { onOpenChat(id); return; }
    source.command({ type: 'session_changes', session_id: chat.id }, 'session_changes', 30000)
      .then((r) => {
        const first = changesFromReply(r)[0];
        if (!first) setToast('This chat has no changes to show right now. Its edits may have been committed or undone.');
        else openChange(first);
      })
      .catch((e: Error) => setToast(`Could not open the diff: ${reason(e, 'no answer')}. Open Changes in Overview to try again.`));
  };
  const openWorkersPane = () => withRoom('workers', 'Workers', () => { setWorkersPaneOpen(true); activatePane('workers'); });
  const openSpotifyPane = () => withRoom('spotify', 'Spotify', () => { setSpotifyPaneOpen(true); activatePane('spotify'); });
  const openDevicePane = () => withRoom('device', 'Device', () => { setDevicePaneOpen(true); activatePane('device'); });
  const openSpotifyRef = useRef(openSpotifyPane);
  openSpotifyRef.current = openSpotifyPane;
  useEffect(() => {
    if (source.kind === 'account') return;
    const open = () => openSpotifyRef.current();
    window.addEventListener(OPEN_SPOTIFY_PANE, open);
    return () => window.removeEventListener(OPEN_SPOTIFY_PANE, open);
  }, [source.kind]);
  /** A worker's chat opens beside this one when Noyce lists it; otherwise the app switches to it. */
  const openWorkerChat = (id: string) => (findChat(id) ? openChatPane(id) : onOpenChat(id));
  /** The create form became a pull request: its tab now shows that pull request. */
  const prCreated = (n: number) => {
    setPrViews((ids) => ids.includes(n) ? ids.filter((id) => id !== 'new') : ids.map((id) => id === 'new' ? n : id));
    activatePane(`pr:${n}`);
  };
  const sendPrPrompt = watchOnly ? undefined : (prompt: string) => source.send(chat.id, prompt).then(() => true, (e: unknown) => {
    setToast(`Could not send to the agent: ${e instanceof Error ? e.message : String(e)}. Nothing was lost; try again from the pull request tab.`);
    return false;
  });
  const chatChoice = (item: ChatT, elsewhere: boolean) => {
    const name = `${item.title || item.project} · ${agentName(item.agent)}`;
    const outside = item.managed === false;
    const opened = chatViews.includes(item.id);
    const detail = [chatStateLabel(item), elsewhere ? `in ${item.project}` : '', outside ? `runs in ${item.surface || 'another app'}, read-only here` : '', opened ? 'already open' : ''].filter(Boolean).join(', ');
    return <button key={item.id} type="button" className="btn add-pane-item add-pane-chat" title={`${name}${elsewhere ? ` · ${item.project}` : ''}`} aria-label={`Open chat: ${name}, ${detail}`} onClick={() => openChatPane(item.id)}>
      <span className={`dot ${dotState(item)}`} aria-hidden="true" />
      <span className="add-pane-label">{name}</span>
      {outside && <span className="add-pane-tag">Other app</span>}
      <span className="add-pane-tag">{opened ? 'Open' : chatStateLabel(item, true)}</span>
    </button>;
  };
  const [activeTool, setActiveTool] = useState<ToolName>(chat.agent === 'generic-cli' ? 'terminal' : 'file');
  const [dragToolDock, setDragToolDock] = useState(false);
  const { dock: toolDock, split: splitTools, order: toolOrder } = layout.tools;
  const setOpenDiff = (c: Change | null) => {
    if (!c) { setOpenDiffState(null); return; }
    withRoom('diff', 'the diff', () => { setOpenDiffState(c); setActiveTool('diff'); activatePane('diff'); });
  };
  const openFilePane = (p: Preview) => withRoom(`file:${p.path}`, p.name || 'the file', () => {
    setPreviews((items) => items.some((item) => item.path === p.path) ? items.map((item) => item.path === p.path ? p : item) : [...items, p]);
    setActivePreviewPath(p.path);
    setActiveTool('file');
    activatePane(`file:${p.path}`);
  });
  // Every picture a person opens here (chat, Sources, Files, Artifacts, Quick open) shows in a lightbox
  // over the workspace; Open in pane hands the same picture to a pane.
  const [lightbox, setLightbox] = useState<Preview | null>(null);
  const openPreview = (p: Preview) => {
    if (p.kind === 'image' && p.dataUrl) setLightbox(p);
    else openFilePane(p);
  };
  // The picture shown can be another than the one opened: it goes in as itself, under its own path.
  const paneFromLightbox = (opened: Preview, shown: { name: string; dataUrl: string; gallery?: ImageGallery }) => {
    const [, from, path] = /^(source|artifact):(.+)$/.exec(shown.gallery?.items[shown.gallery.index]?.focusKey ?? '') ?? [];
    const picture: Preview = { path: path ?? shown.name, name: shown.name, kind: 'image', language: '', truncated: false, chatGallery: opened.chatGallery, dataUrl: shown.dataUrl, gallery: shown.gallery };
    if (opened.inRepo != null && (path ? path === opened.path : shown.dataUrl === opened.dataUrl)) openFilePane({ ...opened, gallery: shown.gallery });
    else if (from === 'source') void openWorkspaceFile(source, chat.hostedId || chat.id, picture.path).then((file) => openFilePane({ ...file, gallery: shown.gallery }), () => openFilePane(picture));
    else openFilePane(picture);
  };
  // What is selected in an open file goes to the chat that pane belongs to. A box that is not open
  // keeps it as an unsent message, so nothing selected is lost.
  const agentTarget = (target: ChatT): AgentTarget => ({
    blocked: quoteBlocked(isWatchOnly(target, KNOWN_MANAGED.get(target.id)) ? { ...target, managed: false } : target, isRemoteChat(target)),
    notice: setToast,
    add: (text, files) => {
      const pane = target.id === chat.id ? 'chat' as const : `chat:${target.id}` as const;
      if (putInChat(target, text, files)) { if (matchMedia('(max-width: 760px)').matches) activatePane(pane); return; }
      const key = conversationKey(target);
      seedComposer(key, insertQuote(drafts.get(key), text).text, files);
      setToast(`Added to your unsent message in ${target.title || target.project}. Open that chat to send it.`);
    },
    side: (text, files) => { void sideChats.ask(target, '', undefined, { quote: text, files }); },
  });
  const updatePreview = (p: Preview) => {
    setLightbox((shown) => (shown?.path === p.path ? p : shown));
    setPreviews((items) => items.some((item) => item.path === p.path) ? items.map((item) => item.path === p.path ? p : item) : items);
  };
  const closePreview = (path: string) => {
    const index = previews.findIndex((item) => item.path === path);
    const next = previews.filter((item) => item.path !== path);
    setPreviews(next);
    if (path === activePreviewPath) setActivePreviewPath(next[Math.min(Math.max(index, 0), next.length - 1)]?.path ?? null);
  };
  // Browser panes in the order they were last used, newest first, so Browser preview reuses the one in use.
  const recentBrowsers = useRef<string[]>([]);
  /** Shows the browser pane in use (the most recent visible one), or a new pane when `fresh`. */
  const openBrowser = (url?: string, fresh = false) => {
    const visible = browserViews.filter((view) => !view.hidden).map((view) => view.id);
    const known = (id: string) => browserViews.some((view) => view.id === id);
    const id = fresh ? crypto.randomUUID()
      : recentBrowsers.current.find((item) => visible.includes(item)) ?? visible.at(-1)
        ?? recentBrowsers.current.find(known) ?? browserViews.at(-1)?.id ?? crypto.randomUUID();
    withRoom(`browser:${id}`, 'the browser', () => {
      setBrowserViews((views) => showBrowserView(views, url, id, fresh));
      activatePane(`browser:${id}`);
    });
  };
  const closeBrowser = (pane: WorkspacePane) => setBrowserViews((views) => hideBrowserView(views, pane.replace(/^browser:/, '')));
  const showTerminal = (id: string, agentChat: ChatT, workspace: boolean) => {
    setTerminalViews((views) => views.some((view) => view.id === id) ? views : [...views, { id, chat: agentChat, workspace }]);
    activatePane(`terminal:${id}`);
  };
  const attachTerminal = (id: string, agentChat: ChatT, workspace: boolean) =>
    withRoom(`terminal:${id}`, `the terminal of ${agentChat.title || agentChat.project}`, () => showTerminal(id, agentChat, workspace));
  const shellSession = chat.hostedId || chat.id;
  const shellOpening = useRef(false);
  const startShell = (fresh: boolean, shell?: string) => source.command({ type: 'workspace_terminal', session_id: shellSession, fresh, ...(shell ? { shell } : {}) }, 'workspace_terminal', 30000)
    .then((reply) => { if (typeof reply.terminal_id !== 'string') throw new Error('Noyce returned no terminal.'); showTerminal(reply.terminal_id, chat, true); })
    .catch((e: Error) => { const text = workspaceShellFailure(e); setError(text); setToast(text); });
  /**
   * The agent terminal, or workspace shells. `fresh` starts a new shell; otherwise the newest open
   * shell is shown, else every shell still running (hidden ones included) comes back, else one starts.
   */
  const openTerminal = (kind: 'agent' | 'workspace' = 'agent', fresh = false, shell?: string) => {
    if (conv.isOffline) return;
    if (kind === 'agent') { withRoom('terminal', 'the agent terminal', () => { setTerminalKind('agent'); activatePane('terminal'); }); return; }
    if (fresh) { withRoom(null, 'a new workspace terminal', () => void startShell(true, shell)); return; }
    const open = terminalViews.filter((view) => view.workspace).at(-1);
    if (open) { activatePane(`terminal:${open.id}`); return; }
    // A second tap while the first is still asking the computer must not start a second shell.
    if (shellOpening.current) return;
    shellOpening.current = true;
    setToast('Opening a workspace terminal...');
    void source.command({ type: 'workspace_terminals', session_id: shellSession }, 'workspace_terminals')
      .then((reply) => (Array.isArray(reply.terminals) ? reply.terminals.filter((id): id is string => typeof id === 'string') : []))
      .catch(() => [] as string[])
      .then((running) => {
        const plan = planWorkspaceShells(running, GRID_LIMIT - panesRef.current.length);
        if (plan.kind === 'start') { withRoom(null, 'a workspace terminal', () => void startShell(false)); return; }
        withRoom(null, 'the workspace terminal', () => plan.ids.forEach((id) => showTerminal(id, chat, true)));
        if (plan.hidden) setToast(`${plan.hidden} more workspace ${plan.hidden === 1 ? 'shell is' : 'shells are'} still running. Close a pane to make room, then choose Workspace terminal again.`);
      })
      .finally(() => { shellOpening.current = false; });
  };
  const resourceKey = workspaceResourcesKey(chat.id);
  const [restoringResources, setRestoringResources] = useState(true);
  useEffect(() => {
    let alive = true;
    const restore = async () => {
      const stored = JSON.parse(localStorage.getItem(resourceKey) || 'null');
      if (!stored || stored.version !== 1) return;
      if (Array.isArray(stored.browsers) && browserHere(source)) setBrowserViews(stored.browsers.filter((view: { id?: unknown; url?: unknown }) => typeof view?.id === 'string' && /^[a-zA-Z0-9:_-]{1,80}$/.test(view.id) && typeof view.url === 'string' && (view.url === '' || /^https?:\/\//i.test(view.url))).slice(0, 9));
      if (stored.agentTerminal === true) setTerminalKind('agent');
      if (stored.workers === true) setWorkersPaneOpen(true);
      if (stored.spotify === true) setSpotifyPaneOpen(true);
      if (stored.device === true) setDevicePaneOpen(true);
      if (Array.isArray(stored.graphs)) setGraphViews(stored.graphs.filter((id: unknown): id is string => typeof id === 'string' && /^[^\x00-\x1f]{1,512}$/.test(id)).slice(0, 4));
      if (Array.isArray(stored.tasks)) setTaskViews(stored.tasks.filter((view: { chat?: unknown; id?: unknown; label?: unknown }) => [view?.chat, view?.id, view?.label].every((word) => typeof word === 'string' && /^[^\x00-\x1f]{1,512}$/.test(word))).slice(0, 8));
      if (Array.isArray(stored.prs)) setPrViews(stored.prs.filter((n: unknown): n is number | 'new' => n === 'new' || (Number.isInteger(n) && (n as number) > 0)).slice(0, 8));
      if (Array.isArray(stored.chats)) setChatViews(stored.chats.filter((id: unknown): id is string => typeof id === 'string' && id !== chat.id && /^[^\x00-\x1f]{1,512}$/.test(id)).slice(0, 8));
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
    try { localStorage.setItem(resourceKey, JSON.stringify({ version: 1, browsers: browserViews, files: previews.filter((item) => item.inRepo).map((item) => item.path), agentTerminal: terminal === 'agent', terminals: terminalViews.map((view) => ({ id: view.id, chatId: view.chat.id, workspace: view.workspace })), chats: chatViews, prs: prViews, graphs: graphViews, tasks: taskViews, workers: workersPaneOpen, spotify: spotifyPaneOpen, device: devicePaneOpen })); }
    catch { /* Resource views remain usable without persistent storage. */ }
  }, [previews, terminalViews, terminal, browserViews, chatViews, prViews, graphViews, taskViews, workersPaneOpen, spotifyPaneOpen, devicePaneOpen, restoringResources, resourceKey]);
  const [gitPaneOpen, setGitPaneOpen] = useState(false);
  // The toolbar and Git pane need branch, dirty status, and upstream sync info even when Overview is
  // unmounted (phone or collapsed desktop sidebar), so read whenever Overview is absent or Git opens.
  useEffect(() => {
    if (panelOpen && !gitPaneOpen) return;
    if (isRemoteChat(chat)) return;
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
  }, [panelOpen, gitPaneOpen, chat, source, changesTick, handleBranchInfo]);
  const [gitFocusSeq, setGitFocusSeq] = useState(0);
  const [stashCount, setStashCount] = useState(0);
  const [diffWidth, setDiffWidth] = useStoredWidth('noyce-app-diff-width', 560, 320, 1100);
  const [toolHeight, setToolHeight] = useStoredWidth('noyce-app-tool-height', 280, 150, 1000);
  const toolIsVertical = toolDock === 'left' || toolDock === 'right';
  const panes: WorkspacePane[] = ['chat'];
  if (panelOpen) panes.push('overview');
  if (gitPaneOpen) panes.push('git');
  if (workersPaneOpen) { paneTitles.set('workers', 'Workers'); panes.push('workers'); }
  if (spotifyPaneOpen) { paneTitles.set('spotify', 'Spotify'); panes.push('spotify'); }
  if (devicePaneOpen) { paneTitles.set('device', 'Device'); panes.push('device'); }
  for (const item of previews) panes.push(`file:${item.path}`);
  const workspaceShells = terminalViews.filter((view) => view.workspace);
  for (const view of terminalViews) {
    if (view.workspace) paneTitles.set(`terminal:${view.id}`, `Workspace terminal ${workspaceShells.indexOf(view) + 1}`);
    else paneTitles.set(`terminal:${view.id}`, `Agent terminal · ${view.chat.title || view.chat.project}`);
    panes.push(`terminal:${view.id}`);
  }
  for (const id of chatViews) {
    const other = findPaneChat(id);
    const side = sideChats.sides[id];
    paneTitles.set(`chat:${id}`, other ? `Chat · ${other.title || other.project}` : side ? `Chat · ${sideChatTitle(side.main.title || side.main.project)}` : 'Chat');
    panes.push(`chat:${id}`);
  }
  for (const key of pluginViews) {
    paneTitles.set(`plugin:${key}`, pluginPanels.find((p) => p.key === key)?.title ?? 'Plugin panel');
    panes.push(`plugin:${key}`);
  }
  for (const target of graphViews) {
    paneTitles.set(`graph:${target}`, target === 'all' ? 'Agent graph · All active' : 'Agent graph');
    panes.push(`graph:${target}`);
  }
  for (const { chat: of, id, label } of taskViews) {
    paneTitles.set(`task:${of}/${id}`, label);
    panes.push(`task:${of}/${id}`);
  }
  for (const n of prViews) {
    paneTitles.set(`pr:${n}`, n === 'new' ? 'New pull request' : `PR #${n}`);
    panes.push(`pr:${n}`);
  }
  for (const view of browserViews) if (!view.hidden) panes.push(`browser:${view.id}`);
  if (openDiff) panes.push('diff');
  if (terminal) panes.push('terminal');
  panesRef.current = panes;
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
    if (pane.startsWith('browser:')) recentBrowsers.current = [pane.slice(8), ...recentBrowsers.current.filter((id) => id !== pane.slice(8))];
    splitPanes.select(pane);
    // On a phone, and on a tablet where Overview floats over the panes, the pane just opened would
    // sit under Overview: it steps aside, as a sheet does.
    const floating = matchMedia('(max-width: 1100px)').matches && !['left', 'top', 'bottom'].includes(layout.edge) && !layout.maximized;
    if (pane !== 'overview' && (matchMedia('(max-width: 760px)').matches || floating)) onClosePanel?.();
  }
  const revealBrowser = useRef(openBrowser);
  revealBrowser.current = openBrowser;
  // Web links anywhere in the console open in this chat's Browser pane (desktop app only).
  useEffect(() => registerLinkHost((url) => revealBrowser.current(url)), []);
  const browserSession = chat.hostedId || chat.id;
  const { agent: browserAgent, reply: replyToBrowserAgent } = useAgentRequests(source, browserSession, !restoringResources && source.kind === 'local' && Boolean(desktopBrowser()), (request) => {
    // Pane actions are answered here and never take over the browser pane.
    if (isPaneAgentRequest(request)) { void paneAgent.current(request); return true; }
    agentUsedBrowser(chat.id);
    revealBrowser.current();
    return false;
  }, () => setToast('Could not return the agent action because its request expired or the daemon is offline. Request it again in this chat.'));
  // noyce_workspace: report, open and resize panes for an agent. It never closes a pane or
  // resets the layout, and it answers with the layout read back from the window.
  const workspaceRoot = useRef<HTMLDivElement | null>(null);
  const paneState = useRef({ splitPanes, layout, panes, activePreviewPath, panelOpen });
  paneState.current = { splitPanes, layout, panes, activePreviewPath, panelOpen };
  const settle = () => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done, 220))));
  const observed = () => {
    const root = workspaceRoot.current;
    if (!root) throw new Error('The workspace is not on screen. Ask the user to bring this chat to the front.');
    const { splitPanes: split } = paneState.current;
    return observePanes(root, (pane) => paneTitles.get(pane) ?? paneLabels[pane as keyof typeof paneLabels] ?? pane, (pane) => pane === split.activePane);
  };
  const openForAgent = async (request: PaneAgentRequest) => {
    const name = request.pane;
    if (name === 'browser') {
      if (!browserHere(source)) throw new Error('This device cannot show the browser pane. It opens in Noyce on the computer.');
      openBrowser(request.url);
    }
    else if (name === 'terminal') {
      if (conv.isOffline) throw new Error('This chat is not running, so it has no agent terminal. Ask the user to resume it first.');
      openTerminal('agent');
    } else if (name === 'git') openGitPane();
    else if (name === 'overview') { if (!paneState.current.panelOpen) onOpenPanel?.(); activatePane('overview'); }
    else if (name === 'files') openFilePane(await openWorkspaceFile(source, chat.hostedId || chat.id, request.path ?? ''));
    else if (name === 'diff') {
      const reply = await source.command({ type: 'session_changes', session_id: chat.id }, 'session_changes', 30000);
      const first = changesFromReply(reply)[0];
      if (!first) throw new Error('This chat has no changes to show, so there is no diff to open.');
      openChange(first);
    }
  };
  const runPaneAgent = async (request: PaneAgentRequest): Promise<BrowserReply> => {
    try {
      if (request.action === 'pane_open' && request.pane) {
        await openForAgent(request);
        await settle();
        if (!resolveAgentPane(request.pane, paneState.current.panes, { browser: recentBrowsers.current[0], file: paneState.current.activePreviewPath })) {
          return { error: roomFor ? 'The workspace is full, so Noyce asked the user which pane to close to make room. Ask the user, then request it again.' : `Noyce could not open the ${request.pane} pane.` };
        }
      }
      if (request.action === 'pane_split' && request.pane && typeof request.ratio === 'number') {
        const target = resolveAgentPane(request.pane, paneState.current.panes, { browser: recentBrowsers.current[0], file: paneState.current.activePreviewPath });
        if (!target) return { error: `The ${request.pane} pane is not open. Open it with pane_open first.` };
        if (target === 'overview' && !paneState.current.layout.maximized) {
          paneState.current.layout.setDock(paneState.current.layout.edge, Math.min(0.75, request.ratio));
        } else {
          activatePane(target);
          await settle();
          const { splitPanes: split, layout: current } = paneState.current;
          const plan = planSplit(target, request.ratio, split.colDividers, split.rowDividers);
          if (!plan) return { error: `The ${request.pane} pane has no neighbour to share a split with (it may be the only pane, a tab, or the window is too narrow). Nothing changed.` };
          const grid = plan.kind === 'column'
            ? resizeGridColumn(current.saved.grid, plan.divider.row, { left: plan.divider.leftPane, right: plan.divider.rightPane, open: plan.divider.open }, plan.next)
            : resizeGridRow(current.saved.grid, plan.divider.row, plan.next);
          current.apply({ ...current.saved, grid });
        }
        await settle();
      }
      return { result: observed() };
    } catch (e) {
      return { error: e instanceof Error ? e.message.slice(0, 1000) : 'The pane action failed.' };
    }
  };
  const paneAgent = useRef(async (_request: PaneAgentRequest) => {});
  paneAgent.current = async (request: PaneAgentRequest) => {
    const reply = await runPaneAgent(request);
    void source.command({ type: 'browser_reply', session_id: browserSession, id: request.id, ...reply }, 'browser_reply', 3000).catch(() => undefined);
  };
  const remoteChat = isRemoteChat(chat);
  // The machine's own name (Settings > Machines), not its ssh host alias.
  const { inventory: machineList } = useMachines(source, { enabled: remoteChat });
  const machineName = remoteChat ? chatMachine(chat, machineList)?.name : undefined;
  // Review comments go to this chat, or to another Noyce chat in the project. A chat Noyce only
  // watches cannot take messages, so its review goes to one of the others or starts a new chat in
  // the same folder (through the usual launch, with any agent Noyce can start).
  const reviewTargetList = reviewTargets([...(chats ?? []), ...agentChoices], { ...chat, managed: !watchOnly });
  const deliverReview = async (chatId: string, feedback: string, id: string) => {
    if (source.sendWithReceipt) {
      const receipt = await source.sendWithReceipt(chatId, feedback, id);
      if (receipt.status === 'queued') {
        setToast(chatId === chat.id ? 'Review comments queued for the next turn.' : 'Review comments queued for that chat\'s next turn.');
        window.dispatchEvent(new Event('noyce:queue-changed'));
      } else if (receipt.status === 'waiting') setToast('Review comments wait on this device until your computer is back.');
    } else {
      await source.send(chatId, feedback);
    }
  };
  const reviewFolder = chat.workspace && !remoteChat ? chat.workspace : '';
  // The agents the new-chat composer offers (one per provider), this chat's own agent first.
  const launchable = (limits ?? []).map((p) => ({ id: p.provider === 'claude' ? 'claude-code' : p.provider === 'agy' ? 'antigravity' : p.provider, name: p.name || agentName(p.provider) }))
    .filter((a, i, all) => a.id && a.id !== 'generic-cli' && all.findIndex((b) => b.id === a.id) === i);
  const reviewAgents = launchable.length ? [...launchable].sort((a, b) => Number(b.id === chat.agent) - Number(a.id === chat.agent))
    : chat.agent && chat.agent !== 'generic-cli' ? [{ id: chat.agent, name: agentName(chat.agent) }] : [];
  const reviewNewChat: NewChatOffer | undefined = watchOnly && reviewFolder && reviewAgents.length > 0 && reviewTargetList.length === 0 ? {
    agents: reviewAgents,
    models,
    folder: reviewFolder,
    start: async (agent, feedback, id, model) => {
      const key = `${agent}\n${model ?? ''}\n${reviewFolder}`;
      const started = (reviewLaunch.current?.key === key ? reviewLaunch.current.id : '') || await source.launch(agent, reviewFolder, model);
      if (!started) throw new Error(`${agentName(agent)} did not start. Check that it is installed and signed in`);
      reviewLaunch.current = { key, id: started };
      try {
        await deliverReview(started, feedback, id);
      } catch (e) {
        throw new Error(`The new chat started, but the comments did not reach it: ${reason(e, 'no answer')}. Send again to retry in the same chat`);
      }
      reviewLaunch.current = null;
      return started;
    },
    open: (id) => { onChanged?.(); onOpenChat(id); },
  } : undefined;
  const surfaceName = chat.surface || 'another app';
  const reviewNote = !watchOnly ? undefined
    : reviewTargetList.length > 0 ? `This chat runs in ${surfaceName}, so Noyce sends your comments to another chat in this project.`
      : reviewNewChat ? `This chat runs in ${surfaceName}, so your comments start a new Noyce chat in this project.`
        : `This chat runs in ${surfaceName}. Start a Noyce chat in this project to send your comments to it.`;
  const openGitPane = () => withRoom('git', 'Git', () => {
    setGitPaneOpen(true);
    setGitFocusSeq((n) => n + 1);
    activatePane('git');
  });
  const openGitRef = useRef(openGitPane);
  openGitRef.current = openGitPane;

  /** Closes one pane. Terminals and chats only hide: their processes keep running. */
  const closePane = (pane: WorkspacePane) => {
    if (pane.startsWith('terminal:')) setTerminalViews((views) => views.filter((item) => `terminal:${item.id}` !== pane));
    else if (pane.startsWith('browser:')) closeBrowser(pane);
    else if (pane.startsWith('chat:')) closeChatPane(pane.slice(5));
    else if (pane.startsWith('graph:')) setGraphViews((ids) => ids.filter((id) => `graph:${id}` !== pane));
    else if (pane.startsWith('task:')) setTaskViews((views) => views.filter(({ chat: of, id }) => `task:${of}/${id}` !== pane));
    else if (pane.startsWith('pr:')) setPrViews((ids) => ids.filter((n) => `pr:${n}` !== pane));
    else if (pane.startsWith('plugin:')) setPluginViews((keys) => keys.filter((key) => `plugin:${key}` !== pane));
    else if (pane.startsWith('file:')) closePreview(pane.slice(5));
    else if (pane === 'file' && preview) closePreview(preview.path);
    else if (pane === 'diff') setOpenDiff(null);
    else if (pane === 'terminal') setTerminalKind(null);
    else if (pane === 'overview') onClosePanel?.();
    else if (pane === 'git') setGitPaneOpen(false);
    else if (pane === 'workers') setWorkersPaneOpen(false);
    else if (pane === 'spotify') setSpotifyPaneOpen(false);
    else if (pane === 'device') setDevicePaneOpen(false);
  };
  /** Closes the chosen pane, then opens the pane that was waiting for room in its place. */
  const replacePane = (pane: WorkspacePane) => {
    const waiting = roomFor;
    setRoomFor(null);
    closePane(pane);
    waiting?.open();
  };
  const replacePickerOpen = roomFor !== null;
  const setReplacePickerOpen = (open: boolean) => { if (!open) { roomFor?.cancel?.(); setRoomFor(null); } };

  useEffect(() => {
    let alive = true;
    source.command({ type: 'git_stashes', session_id: chat.id }, 'git_stashes')
      .then((r) => { if (alive && Array.isArray(r.stashes)) setStashCount(r.stashes.length); })
      .catch(() => { if (alive) setStashCount(0); });
    return () => { alive = false; };
  }, [source, chat.id, changesTick]);

  // Find in chat, asked for from a menu while another pane or Overview covers the chat.
  const showChat = useRef(() => {});
  showChat.current = () => activatePane('chat');
  useEffect(() => onOpenFind((id) => { if (id === chat.id) showChat.current(); }), [chat.id]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (shortcutFor(e, ['git'])) {
        e.preventDefault();
        openGitRef.current();
      } else if (e.key === 'Escape' && replacePickerOpen) {
        e.preventDefault();
        setReplacePickerOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [replacePickerOpen]); // eslint-disable-line react-hooks/exhaustive-deps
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
  const paneDrop = usePaneDrop(panes, splitPanes, (pane, target, placement) => { layout.move(pane, target, placement, new Set(panes)); activatePane(pane); });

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
        // Annotate lives in the browser pane, on the desktop only.
        ...(desktopBrowser()?.setAnnotate && browserViews.some((view) => !view.hidden) ? [{ id: 'browser-annotate', title: 'Annotate page in Browser', detail: 'Browser', shortcut: 'annotate' as const, action: () => window.dispatchEvent(new Event(ANNOTATE_TOGGLE)) }] : []),
        { id: 'chat-git', title: 'Open Git pane', detail: 'This chat', shortcut: 'git' as const, action: () => openGitRef.current() },
        { id: 'chat-find', title: 'Find in chat', detail: 'This chat, from its first message', shortcut: 'find' as const, action: () => openFind(chat.id) },
        { id: 'agent-graph', title: 'Agent graph', detail: 'This chat, its handoffs, subagents and workers', action: () => openGraphPane(chat.id) },
        { id: 'agent-graph-all', title: 'Agent graph: all active chats', detail: 'Every chat that is working, waiting or recent', action: () => openGraphPane('all') },
        { id: 'device-open-pane', title: 'Device: Open pane', detail: 'Android and iOS device control', action: openDevicePane },
        { id: 'layout-reset', title: layoutText.reset, detail: 'Layout', action: () => { layout.setMaximized(false); layout.reset(); } },
        ...(layout.canUndo ? [{ id: 'layout-undo', title: layoutText.undo, detail: 'Layout', action: () => layout.undo() }] : []),
        { id: 'layout-maximize', title: layout.maximized ? layoutText.restore : layoutText.maximize, detail: 'Layout', action: () => layout.setMaximized(!layout.maximized) },
        ...(['left', 'right', 'top', 'bottom'] as const).map((edge) => ({
          id: `layout-dock-${edge}`,
          title: layoutText.dock(edge),
          detail: 'Layout',
          action: () => layout.setDock(edge),
        })),
      ],
    };
    return () => { workspaceBridgeRef.current = null; };
  });
  /** Loads the diff of one file whose changes were listed without it, then opens it. */
  const openPendingChange = (c: Change) => {
    const type = c.turn ? 'turn_diff' : 'session_changes';
    source.command({ type, session_id: c.turn?.chat ?? chat.id, turn: c.turn?.id, path: c.file }, type, 30000)
      .then((r) => {
        const loaded = diffStats(typeof r.diff === 'string' ? r.diff : '')[0];
        setOpenDiff(loaded ? { ...loaded, turn: c.turn } : { ...c, patch: typeof r.message === 'string' && r.message ? r.message : c.state === 'new' ? 'A new file. Open it from Files to read it.' : 'This change is too large to show here.', pending: false });
      })
      .catch((e: Error) => setToast(e.message));
  };
  const openChange = (c: Change) => (c.pending ? openPendingChange(c) : setOpenDiff(c));

  // Activity's Open diff: open this chat's first changed file in the diff pane.
  const diffRequestSeen = useRef<number | null>(null);
  useEffect(() => {
    if (openDiffRequest == null || diffRequestSeen.current === openDiffRequest) return;
    diffRequestSeen.current = openDiffRequest;
    source.command({ type: 'session_changes', session_id: chat.id }, 'session_changes', 30000)
      .then((r) => {
        const first = changesFromReply(r)[0];
        if (!first) setToast('This chat has no changes to show right now. Its edits may have been committed or undone.');
        else openChange(first);
      })
      .catch((e: Error) => setToast(`Could not open the diff: ${reason(e, 'no answer')}. Open Changes in Overview to try again.`))
      .finally(() => onDiffOpened?.());
  }, [openDiffRequest, chat.id]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (openPrRequest == null || restoringResources) return;
    openPrPane(openPrRequest);
    onPrOpened?.();
  }, [openPrRequest, restoringResources]); // eslint-disable-line react-hooks/exhaustive-deps

  const [pinnedPanes, setPinnedPanes] = useState<Record<string, PinnedPaneTarget>>(() => {
    try { return readPinnedPanes(localStorage.getItem(PINNED_PANES_KEY)); } catch { return {}; }
  });

  const togglePin = (pane: string) => {
    const label = chat.project || chat.title || 'Chat';
    const next = togglePanePin(pinnedPanes, pane, {
      chatId: chat.id,
      ...(chat.workspace ? { workspace: chat.workspace } : {}),
      label,
    });
    setPinnedPanes(next);
    try { localStorage.setItem(PINNED_PANES_KEY, JSON.stringify(next)); } catch { /* ignore storage quota errors */ }
  };

  const targetChatFor = (pane: string): ChatT => {
    const resolved = resolvePaneTarget(pane, chat.id, chat.workspace, pinnedPanes);
    if (!resolved.pinned) return chat;
    const match = chats?.find((c) => c.id === resolved.chatId)
      || (resolved.workspace ? chats?.find((c) => c.workspace === resolved.workspace) : undefined);
    if (match) return match;
    return {
      ...chat,
      id: resolved.chatId,
      title: resolved.label || chat.title,
      project: resolved.label || chat.project,
      ...(resolved.workspace !== undefined ? { workspace: resolved.workspace } : {}),
    };
  };

  const pinControl = (pane: string) => {
    const resolved = resolvePaneTarget(pane, chat.id, chat.workspace, pinnedPanes);
    const label = resolved.label || chat.project || chat.title || 'Chat';
    return (
      <button
        type="button"
        className={`pane-pin-btn${resolved.pinned ? ' pinned' : ''}`}
        data-pinned={resolved.pinned ? 'true' : undefined}
        aria-pressed={resolved.pinned}
        title={resolved.pinned ? `Pinned to ${label}. Select to follow the active chat` : `Pin this pane to ${label}`}
        aria-label={resolved.pinned ? `Pinned to ${label}. Follow the active chat` : `Pin this pane to ${label}`}
        onClick={(e) => {
          e.stopPropagation();
          togglePin(pane);
        }}
      >
        <Icon name="pin" size={13} />
      </button>
    );
  };

  const titlebarSlot = typeof document === 'undefined' ? null : document.getElementById('titlebar-workspace-actions');
  // Tool layout: docks the open file, diff and terminal panes beside the chat, grouped or split.
  const toolPanes = panes.filter(isToolPane);
  const toolControl = <WorkspaceToolControls dock={toolDock} split={splitTools} multiple={toolPanes.length > 1}
    onDock={(dock) => layout.arrangeTools(toolPanes, { dock })} onSplit={() => layout.arrangeTools(toolPanes, { split: !splitTools })}
    onDragDock={setDragToolDock} />;
  const moveControl = <MovePaneControl panes={panes} move={(pane, target, placement) => { layout.move(pane, target, placement, new Set(panes)); activatePane(pane); }} canUndo={layout.canUndo} onUndo={layout.undo} />;

  return (
    <div className="chat-workspace" ref={workspaceRoot} {...paneDrop.events} data-dock={layout.edge} data-overview={panelOpen}
      data-split-tree={String(!layout.maximized)} data-maximized={panelOpen && layout.maximized} style={{ '--overview-size': layout.ratio * 100 + '%' } as CSSProperties}>
      {splitPanes.activePane !== 'chat' && splitPanes.activePane !== 'overview' && !splitPanes.activePane.startsWith('browser:') && <nav className="mobile-tool-nav" aria-label="Tool navigation"><button type="button" data-back className="btn" onClick={() => activatePane('chat')}><Icon name="back" size={16} />Back to chat</button><span className="grow ellipsis">{paneLabels[splitPanes.activePane]}</span></nav>}
      {titlebarSlot ? createPortal(moveControl, titlebarSlot) : moveControl}
      {splitPanes.groups.map(({ tabs, active, position }) => (
        <div key={tabs[0]} className="split-pane-tabs tab-strip" ref={(el) => revealActiveTab(el, active)} style={{ left: `calc(${position.left} + 4px)`, top: `calc(${position.top} + 4px)`, width: `calc(${position.width} - 8px)` }} role="group" aria-label="Grouped panes" data-tab-pane={active}>
          {tabs.map((pane) => <span key={pane} className="split-pane-tab" data-active={active === pane || undefined}>
            <button type="button" className="btn" aria-pressed={active === pane} data-tab-pane={pane} draggable onDragStart={(event) => startPaneDrag(event, pane)}
              onClick={() => activatePane(pane)}>{paneLabels[pane]}</button>
            {pane !== 'chat' && <button type="button" className="icon-btn split-pane-tab-x" aria-label={`Close ${paneLabels[pane]}`}
              title={pane.startsWith('terminal:') || pane === 'terminal' ? 'Close tab. The terminal keeps running.' : pane.startsWith('chat:') ? 'Close tab. The agent keeps running.' : 'Close tab'}
              onClick={() => closePane(pane)}><Icon name="close" size={12} /></button>}
          </span>)}
          <button type="button" className="icon-btn" aria-label="Open active tab in separate pane" title="Open active tab in separate pane" onClick={() => { layout.move(active, tabs.find((pane) => pane !== active)!, 'right', new Set(panes)); activatePane(active); }}><Icon name="overview-right" size={16} /></button>
        </div>
      ))}
      <div className="chat-workspace-main" data-tool-dock={toolDock}>
      <section className="panel chat" data-pane="chat" style={splitPanes.positions.chat} aria-label="Conversation">
        <SessionToolbar
          source={source}
          chat={chat}
          changes={sessionChanges}
          gitBranch={gitBranchInfo}
          worktreeBranch={worktreeBranch}
          stashCount={stashCount}
          gitPaneOpen={gitPaneOpen}
          onOpenGit={openGitPane}
          onOpenSettings={onOpenJiraSettings}
          remoteHost={remoteChat ? machineName || (chat.workspace || '').replace(/^ssh:\/\//, '').split('/')[0] || 'a remote host' : undefined}
          previewPorts={<PreviewPorts key={conversationKey(chat)} source={source} sessionId={chat.hostedId || chat.id} onOpenPane={openBrowser} />}
          onRefresh={() => setChangesTick((t) => t + 1)}
          onToast={setToast}
          leading={<PaneDragHandle pane="chat" />}
          renderTrailing={({ openJiraPicker }) => <AddPaneMenu onOpen={() => { void source.chats().then(setAgentChoices).catch((e: Error) => setError(`Could not list other chats: ${reason(e, 'no answer')}. Open Add pane again to retry.`)); }}>
            <button type="button" className="btn" disabled={conv.isOffline} onClick={() => openTerminal('workspace', true)}>New workspace terminal</button>
            <button type="button" className="btn" disabled={conv.isOffline} onClick={() => openTerminal('agent')}>Main agent terminal</button>
            {browserHere(source) && <button type="button" className="btn" onClick={() => openBrowser()}>Browser</button>}
            <button type="button" className="btn" onClick={openDevicePane}>Device</button>
            {spotifyConnected && <button type="button" className="btn" onClick={openSpotifyPane}>Spotify</button>}
            <button type="button" className="btn" onClick={openJiraPicker}>Link Jira issue</button>
            {browserViews.some((view) => !view.hidden) && <button type="button" className="btn" onClick={() => openBrowser(undefined, true)}>New browser pane</button>}
            {pluginPanels.length > 0 && <div className="add-pane-section" role="group" aria-labelledby={`add-pane-plugins-${chat.id}`}>
              <span className="add-pane-heading" id={`add-pane-plugins-${chat.id}`}>Plugin panels</span>
              {pluginPanels.map((p) => <button key={p.key} type="button" className="btn add-pane-item" aria-label={`Open panel: ${p.title} from ${p.plugin_name}`}
                onClick={() => withRoom(`plugin:${p.key}`, p.title, () => { setPluginViews((keys) => keys.includes(p.key) ? keys : [...keys, p.key]); activatePane(`plugin:${p.key}`); })}>
                <span className="add-pane-label">{p.title}</span><span className="add-pane-tag">{pluginViews.includes(p.key) ? 'Open' : p.plugin_name}</span>
              </button>)}
            </div>}
            <div className="add-pane-section" role="group" aria-labelledby={`add-pane-chats-${chat.id}`}>
              <span className="add-pane-heading" id={`add-pane-chats-${chat.id}`}>Open another chat</span>
              {chatChoices.here.length + chatChoices.elsewhere.length === 0 && <EmptyState size="inline" title="No other chats yet." />}
              {chatChoices.here.map((item) => chatChoice(item, false))}
              {chatChoices.elsewhere.length > 0 && <>
                <span className="add-pane-subheading">Other projects</span>
                {chatChoices.elsewhere.map((item) => chatChoice(item, true))}
              </>}
            </div>
            <div className="add-pane-section" role="group" aria-labelledby={`add-pane-terminals-${chat.id}`}>
              <span className="add-pane-heading" id={`add-pane-terminals-${chat.id}`}>Attach another running agent&apos;s terminal</span>
              {paneChoices.attachable.map((item) => { const label = `${item.title || item.project} · ${item.agent}`; return <button key={item.id} type="button" className="btn add-pane-item" title={label} aria-label={label} onClick={() => attachTerminal(item.hostedId || item.id, item, false)}><span className="add-pane-label">{label}</span>{item.state === 'waiting' && <span className="add-pane-tag">Waiting</span>}</button>; })}
              {paneChoices.attachable.length === 0 && <EmptyState size="inline" title="No agents are running right now." />}
              {paneChoices.outside.length > 0 && <>
                <span className="add-pane-heading">Running outside Noyce</span>
                <p className="add-pane-note">Started in another app, so Noyce can watch these but cannot attach a terminal. If one started in a terminal, open it and choose Continue in Noyce to take it over.</p>
                {paneChoices.outside.map((item) => { const label = `${item.title || item.project} · ${item.agent}`; return <span key={item.id} className="add-pane-item add-pane-outside" title={label} aria-label={`${label}, running outside Noyce`}><span className="add-pane-label">{label}</span></span>; })}
              </>}
            </div>
          </AddPaneMenu>}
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
                  void openWorkspaceFile(source, chat.hostedId || chat.id, filePath).then(openFilePane).catch(() => undefined);
                }
              }
            }
          }}
          onToast={setToast}
        />
        <Conversation conv={conv} source={source} chat={chat} limits={limits} onChanged={onChanged}
          onOpenPreview={openPreview} onOpenChange={openChange} onOpenBrowser={openBrowser} onOpenTerminal={() => openTerminal()} onOpenTask={(task) => openTaskPane(chat.id, task)}
          onAskSideChat={(text, question) => sideChats.ask(chat, text, question)} onOpenChat={(target) => (findChat(target) ? openChatPane(target) : onOpenChat(target))} />
      </section>

      {workersPaneOpen && (
        <SendToAgent.Provider value={agentTarget(chat)}><WorkersPane source={source} chat={chat} position={splitPanes.positions.workers} layoutControl={<PaneDragHandle pane="workers" />}
          onClose={() => closePane('workers')} onOpenChat={openWorkerChat} /></SendToAgent.Provider>
      )}

      {spotifyPaneOpen && (
        <SpotifyPane source={source} position={splitPanes.positions.spotify} layoutControl={<PaneDragHandle pane="spotify" />}
          onClose={() => closePane('spotify')} onOpenSettings={onOpenSpotifySettings} />
      )}

      {gitPaneOpen && (
        <SendToAgent.Provider value={agentTarget(targetChatFor('git'))}><GitPane
          source={source}
          chat={targetChatFor('git')}
          changes={sessionChanges}
          gitBranch={gitBranchInfo}
          worktreeBranch={worktreeBranch}
          hasOrigin={hasOrigin}
          hasUnsavedFiles={dirtyFiles.length > 0}
          focusSearchSeq={gitFocusSeq}
          position={splitPanes.positions.git}
          onOpenDiff={openChange}
          onRefresh={() => setChangesTick((t) => t + 1)}
          onSendFeedback={watchOnly ? undefined : (feedback) => act(() => source.send(chat.id, feedback).then(() => load()))}
          onOpenPr={openPrPane}
          onStashesCount={setStashCount}
          layoutControl={<><PaneDragHandle pane="git" />{pinControl('git')}</>}
          onToast={setToast}
          onClose={() => setGitPaneOpen(false)}
        /></SendToAgent.Provider>
      )}

      {replacePickerOpen && (
        <div className="modal-backdrop" role="presentation" onClick={() => setReplacePickerOpen(false)}>
          <div ref={replaceDialog} className="modal replace-pane-modal" role="dialog" aria-modal="true" aria-labelledby="replace-pane-title" onClick={(e) => e.stopPropagation()}>
            <header className="diff-head">
              <h2 id="replace-pane-title" className="grow">Replace which pane?</h2>
              <button type="button" className="icon-btn" aria-label="Cancel" onClick={() => setReplacePickerOpen(false)}><Icon name="close" size={16} /></button>
            </header>
            <div className="replace-pane-body">
              <p className="small faint">The workspace is full: it shows up to {GRID_LIMIT} panes. Choose a pane to close, and {roomFor?.label} opens in its place. Terminals and chats you close keep running. Press Escape to cancel.</p>
              <div className="git-list" role="list">
                {panes.filter((p) => p !== 'chat').map((p) => (
                  <button key={p} type="button" className="menu-item" onClick={() => replacePane(p)}>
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
        const diffTarget = targetChatFor('diff');
        const tools = {
          terminal: terminal && <TerminalPane key={terminal} source={source} chat={targetChatFor('terminal')} onClose={() => setTerminalKind(null)} layoutControl={<><PaneDragHandle pane="terminal" />{pinControl('terminal')}{toolControl}</>} />,
          diff: openDiff && <DiffView key={openDiff.turn ? `turn ${openDiff.turn.id}` : diffTarget.id} readOnlyReason={openDiff.turn?.note} source={source} sessionId={diffTarget.id} change={openDiff} changes={openDiff.turn?.changes ?? sessionChanges} onSelectChange={openChange} width={diffWidth} onClose={() => setOpenDiff(null)} targets={reviewTargetList} chatTitle={diffTarget.title || diffTarget.project}
            onSendFeedback={(feedback, id, targetId) => act(() => deliverReview(targetId, feedback, id))} newChat={reviewNewChat} reviewNote={reviewNote}
            layoutControl={<><PaneDragHandle pane="diff" />{pinControl('diff')}{toolControl}</>} />,
        };
        return <SendToAgent.Provider value={agentTarget(diffTarget)}>
          <Resizer width={toolIsVertical ? diffWidth : toolHeight} onChange={toolIsVertical ? setDiffWidth : setToolHeight}
            className="tool-divider" side={toolDock} label={visible === 'file' ? 'Resize file view' : visible === 'diff' ? 'Resize diff view' : 'Resize terminal'} />
          <div className="workspace-tool-width" style={{ width: diffWidth, '--tool-height': toolHeight + 'px' } as CSSProperties}>
            <WorkspaceToolTabs tools={tools} order={toolOrder} active={visible} activate={setActiveTool}
              reorder={(order) => layout.setTools({ order })} split={splitTools} positions={splitPanes.positions} />
          </div>
        </SendToAgent.Provider>;
      })()}
      {previews.map((item) => <div key={item.path} className="workspace-tool-panel instance-pane" data-pane={`file:${item.path}`} style={splitPanes.positions[`file:${item.path}`]}>
        <SendToAgent.Provider value={agentTarget(targetChatFor(`file:${item.path}`))}><FileView source={source} chat={targetChatFor(`file:${item.path}`)} preview={item} width={diffWidth} onClose={() => closePreview(item.path)} onOpenFile={openPreview} onOpenUrl={openBrowser} onDirtyChange={(dirty) => fileDirty(item.path, dirty)}
          layoutControl={<><PaneDragHandle pane={`file:${item.path}`} />{pinControl(`file:${item.path}`)}{toolControl}</>} /></SendToAgent.Provider>
      </div>)}
      {terminalViews.map((view) => {
        const termPane = `terminal:${view.id}` as WorkspacePane;
        const termPinned = resolvePaneTarget(termPane, view.chat.id, view.chat.workspace, pinnedPanes);
        const termChat = termPinned.pinned ? targetChatFor(termPane) : view.chat;
        return (
          <div key={view.id} className="workspace-tool-panel instance-pane" data-pane={termPane} style={splitPanes.positions[termPane]}>
            <TerminalPane source={source} chat={termChat} workspace={view.workspace} terminalId={view.id} label={paneLabels[termPane]} onNew={(shell) => openTerminal('workspace', true, shell)}
              onClose={() => setTerminalViews((views) => views.filter((item) => item.id !== view.id))}
              onEnded={() => { setTerminalViews((views) => views.filter((item) => item.id !== view.id)); setToast(`${paneLabels[termPane]} ended.`); }}
              layoutControl={<><PaneDragHandle pane={termPane} />{pinControl(termPane)}{toolControl}</>} />
          </div>
        );
      })}
      {chatViews.map((id) => {
        const paneId: WorkspacePane = `chat:${id}`;
        const other = findPaneChat(id);
        const side = sideChats.sides[id];
        if (!other && side) return <SideChatStatus key={id} side={side} paneId={paneId} position={splitPanes.positions[paneId]} dragHandle={<PaneDragHandle pane={paneId} />}
          onRetry={() => sideChats.retry(id)} onClose={() => closeChatPane(id)} />;
        if (!other) return (
          <section key={id} className="panel chat chat-pane" data-pane={paneId} style={splitPanes.positions[paneId]} aria-label="Chat pane">
            <header className="diff-head chat-pane-head">
              <PaneDragHandle pane={paneId} />
              <span className="grow chat-pane-title"><b className="ellipsis">Chat</b></span>
              <button type="button" className="icon-btn" aria-label="Close chat pane" title="Close pane" onClick={() => closeChatPane(id)}><Icon name="close" size={16} /></button>
            </header>
            {chats ? (
              <EmptyState size="fill" title={wasDeleted(source, id) ? 'This chat was deleted' : 'This chat is not in the list any more'} reason={wasDeleted(source, id) ? undefined : 'It may have been deleted or archived, or it is on another computer.'}
                action={<button type="button" className="btn outline" onClick={() => closeChatPane(id)}>Close pane</button>} />
            )
              : <div className="chat-pane-missing"><LoadingState loading what="the chat" skeleton={<SkChat />} /></div>}
          </section>
        );
        return <ChatPane key={id} paneId={paneId} source={source} chat={other} limits={limits} position={splitPanes.positions[paneId]} onChanged={onChanged}
          onSwitchedSession={(nextId) => {
            // The same chat under another of its ids: the pane stays as it is.
            if (chatMatches(other, nextId)) return;
            const next = applySwitchedChatPane({ fromId: id, toId: nextId, views: chatViews, layout: layout.saved });
            if (next.changed) {
              setChatViews(next.views);
              layout.apply(next.layout, false);
            }
          }}
          onOpenMain={() => openAsMain(id, other)} onClose={() => closeChatPane(id)}
          // Files from another chat open read-only here: saving would write into this chat's folder.
          onOpenPreview={(p) => openPreview({ ...p, inRepo: false })} onOpenChange={openChange} onOpenBrowser={openBrowser}
          onOpenTerminal={() => attachTerminal(other.hostedId || other.id, other, false)} onOpenTask={(task) => openTaskPane(other.id, task)}
          onAskSideChat={(text, question) => sideChats.ask(other, text, question)}
          onOpenChat={(target) => (target === chat.id || target === chat.hostedId ? activatePane('chat') : findChat(target) ? openChatPane(target) : onOpenChat(target))} />;
      })}
      {pluginViews.map((key) => {
        const panel = pluginPanels.find((p) => p.key === key);
        const paneId: WorkspacePane = `plugin:${key}`;
        if (!panel) return (
          <section key={key} className="panel plugin-pane workspace-tool-panel instance-pane" data-pane={paneId} style={splitPanes.positions[paneId]} aria-label="Plugin panel">
            <header className="diff-head plugin-pane-head"><PaneDragHandle pane={paneId} /><span className="grow"><b>Plugin panel</b></span>
              <button type="button" className="icon-btn" aria-label="Close plugin panel" title="Close pane" onClick={() => closePane(paneId)}><Icon name="close" size={16} /></button></header>
            <p className="plugin-pane-note" role="status">This panel's plugin is off or was removed. Turn it on in Settings &gt; Plugins, or close this pane.</p>
          </section>
        );
        return <PluginPane key={key} panel={panel} chat={chat} source={source} position={splitPanes.positions[paneId]} refreshKey={changesTick}
          onClose={() => closePane(paneId)} layoutControl={<PaneDragHandle pane={paneId} />} />;
      })}
      {graphViews.map((target) => (
        <AgentGraphPane key={target} source={source} target={target} title={target === chat.id ? chat.title || chat.project : undefined}
          paneId={`graph:${target}`} position={splitPanes.positions[`graph:${target}`]} layoutControl={<PaneDragHandle pane={`graph:${target}`} />}
          onClose={() => closePane(`graph:${target}`)} onOpenChat={(id) => (id === chat.id || id === chat.hostedId ? activatePane('chat') : findChat(id) ? openChatPane(id) : onOpenChat(id))}
          onOpenGraph={openGraphPane} onOpenDiff={openGraphDiff} onToast={setToast} />
      ))}
      {taskViews.map(({ chat: of, id, label }) => {
        const paneId: WorkspacePane = `task:${of}/${id}`;
        return (
          <SendToAgent.Provider key={paneId} value={agentTarget(findPaneChat(of) ?? chat)}><TaskOutputPane paneId={paneId} source={source} chatId={of} taskId={id} label={label}
            position={splitPanes.positions[paneId]} layoutControl={<PaneDragHandle pane={paneId} />} onClose={() => closePane(paneId)} /></SendToAgent.Provider>
        );
      })}
      {prViews.map((n) => (
        <SendToAgent.Provider key={n} value={agentTarget(targetChatFor(`pr:${n}`))}><PrTab source={source} chat={targetChatFor(`pr:${n}`)} number={n} paneId={`pr:${n}`} position={splitPanes.positions[`pr:${n}`]}
          layoutControl={<><PaneDragHandle pane={`pr:${n}`} />{pinControl(`pr:${n}`)}</>} onClose={() => closePane(`pr:${n}`)} onCreated={prCreated} onSendToAgent={sendPrPrompt} onToast={setToast} /></SendToAgent.Provider>
      ))}
      {devicePaneOpen && (
        <div className="workspace-tool-panel instance-pane" data-pane="device" style={splitPanes.positions.device}>
          <DevicePane source={source} chat={chat} onClose={() => closePane('device')} layoutControl={<PaneDragHandle pane="device" />} onToast={setToast}
            onScreenshot={(dataUrl) => setLightbox({ path: 'device-screen.png', name: 'Device screen.png', kind: 'image', language: '', truncated: false, dataUrl })} />
        </div>
      )}
      {/* A closed browser pane stays mounted but hidden, and its page views hide with it. */}
      {browserViews.map((view) => <div key={view.id} className="workspace-tool-panel instance-pane" data-pane={`browser:${view.id}`} hidden={view.hidden}
        style={view.hidden ? { display: 'none' } : splitPanes.positions[`browser:${view.id}`]}>
        <BrowserPane paneId={view.id} initialUrl={view.url} request={view.request} hidden={view.hidden} source={source} chat={targetChatFor(`browser:${view.id}`)} onToast={setToast}
          agent={view === browserViews[0] ? browserAgent : null} onAgentReply={replyToBrowserAgent}
          onClose={() => {
            if (view === browserViews[0] && browserAgent) replyToBrowserAgent(browserAgent.id, { stopped: true });
            if (matchMedia('(max-width: 760px)').matches) activatePane('chat');
            else closeBrowser(`browser:${view.id}`);
          }} layoutControl={<><PaneDragHandle pane={`browser:${view.id}`} />{pinControl(`browser:${view.id}`)}</>} />
      </div>)}
      {dragToolDock && <div className="dock-targets tool-dock-targets" aria-hidden="true">
        {(['left', 'right', 'top', 'bottom'] as const).map((edge) => <div key={edge} data-edge={edge}
          onDragOver={(event) => { event.preventDefault(); event.dataTransfer.dropEffect = 'move'; }}
          onDrop={(event) => {
            event.preventDefault();
            if (event.dataTransfer.getData('application/x-noyce-tool-dock') === 'tools') layout.arrangeTools(toolPanes, { dock: edge });
            setDragToolDock(false);
          }}>{edge}</div>)}
      </div>}
      </div>
      {panelOpen && (
        <>
          <OverviewDivider layout={layout} />
          <Overview source={source} chat={chat} messages={messages} refreshKey={changesTick} position={layout.maximized ? undefined : splitPanes.positions.overview} layout={layout} onOpenChat={onOpenChat} openFile={openDiff?.file ?? null} onOpenFile={openChange} onChanges={setSessionChanges} onBranchInfo={handleBranchInfo} onPreview={openPreview} onUpdatePreview={updatePreview} onBrowser={openBrowser} onTerminal={openTerminal} agentTerminalOpen={terminal === 'agent'} workspaceTerminalOpen={workspaceShells.length > 0} terminalDisabled={conv.isOffline} onOpenPr={openPrPane} onOpenWorkers={openWorkersPane} onOpenGraph={() => openGraphPane(chat.id)} browserHidden={browserViews.length > 0 && browserViews.every((view) => view.hidden)} onOpenDevice={openDevicePane} deviceOpen={devicePaneOpen} onOpenMachines={onOpenMachineSettings} onOpenAccount={onOpenAccountSettings} />
        </>
      )}
      {lightbox?.dataUrl && <SendToAgent.Provider value={agentTarget(chat)}><Lightbox image={{ name: lightbox.name, path: lightbox.path, dataUrl: lightbox.dataUrl, gallery: lightbox.gallery, chatGallery: lightbox.chatGallery }} onClose={() => setLightbox(null)}
        onOpenInPane={(shown) => paneFromLightbox(lightbox, shown)} /></SendToAgent.Provider>}
      <SplitDividers highlightEdge={splitPanes.highlightEdge} layout={layout} colDividers={splitPanes.colDividers} rowDividers={splitPanes.rowDividers} onClosePane={closePane} />
      <DockTargets layout={layout} />
      {paneDrop.layer}
    </div>
  );
}

/** Prefer the Settings choice, then the first catalog model, then the provider default. */
async function firstModelId(source: Source, agent: string): Promise<string> {
  const picked = await source.command({ type: 'switch_target', current: agent }, 'switch_target')
    .then((r) => (r.models as Record<string, string> | undefined)?.[agent])
    .catch(() => undefined);
  if (picked) return picked;
  const models = await source.models().catch(() => []);
  return models.find((m) => m.agent === agent && m.id !== '@default')?.id ?? '@default';
}

const GIT_LETTER: Record<string, string> = { modified: 'M', added: 'A', untracked: 'U', deleted: 'D', renamed: 'R', copied: 'C', conflicted: '!' };

function changesFromReply(r: Record<string, unknown>): Change[] {
  const diff = typeof r.diff === 'string' ? r.diff : '';
  if (Array.isArray(r.files)) return changesFromFiles(r.files as Parameters<typeof changesFromFiles>[0], diff, r.truncated === true);
  // Desktops before 1.3.6 send the diff and status lines only.
  const parsed = diffStats(diff);
  return parsed.length === 0 && typeof r.status === 'string' ? changesFromStatus(r.status) : parsed;
}

function Overview({ source, chat, messages, refreshKey = 0, position, layout, onOpenChat, openFile, onOpenFile, onChanges, onBranchInfo, onPreview, onUpdatePreview, onBrowser, onTerminal, agentTerminalOpen, workspaceTerminalOpen, terminalDisabled, onOpenPr, onOpenWorkers, onOpenGraph, browserHidden, onOpenDevice, deviceOpen, onOpenMachines, onOpenAccount }: { source: Source; chat: ChatT; messages: Message[] | null; refreshKey?: number; position?: CSSProperties; layout: ReturnType<typeof useWorkspaceLayout>; onOpenChat: (id: string) => void; openFile: string | null; onOpenFile: (c: Change) => void; onChanges?: (c: Change[]) => void; onBranchInfo?: (b: GitBranch | null, wt: string | null, origin?: boolean) => void; onPreview: (p: Preview) => void; onUpdatePreview?: (p: Preview) => void; onBrowser: (url?: string) => void; onTerminal: (kind: 'agent' | 'workspace') => void; agentTerminalOpen: boolean; workspaceTerminalOpen: boolean; terminalDisabled?: boolean; onOpenPr: (target: number | 'new') => void; onOpenWorkers: () => void; onOpenGraph: () => void; browserHidden: boolean; onOpenDevice: () => void; deviceOpen: boolean; onOpenMachines?: () => void; onOpenAccount?: () => void }) {
  const [changes, setChanges] = useState<Change[] | null>(null);
  const [changesError, setChangesError] = useState('');
  // The agent runs on an SSH target: its dev server preview is on that machine, so it is not offered.
  const remote = isRemoteChat(chat);
  useEffect(() => { onChanges?.(changes ?? []); }, [changes, onChanges]);
  const [branch, setBranch] = useState<string | null>(null);
  const [showFiles, setShowFiles] = useState(true);
  const [gitBranch, setGitBranch] = useState<GitBranch | null>(null);
  // The worktree the agent made itself and works in, when that is not the chat's own folder.
  const [worksIn, setWorksIn] = useState<string | null>(null);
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
        setWorksIn(typeof r.works_in === 'string' ? r.works_in : null);
        onBranchInfo?.(nextGit, nextWt, nextHasOrigin);
      })
      .catch((e: Error) => {
        setPreviewUrl(null);
        setChangesError(e.message || 'Noyce did not answer.');
        setChanges((c) => c ?? []);
        void source.command({ type: 'worktree_status', session_id: chat.id }, 'worktree_status', 10000)
          .then((ws) => {
            // The reply carries the worktree's status; its branch is the one the chat works on.
            const status = ws.worktree as { branch?: unknown; expected_branch?: unknown } | undefined;
            const nextWt = typeof status?.expected_branch === 'string' ? status.expected_branch : typeof status?.branch === 'string' ? status.branch : null;
            if (nextWt) {
              setBranch(nextWt);
              onBranchInfo?.(null, nextWt, false);
            }
          })
          .catch(() => undefined);
      });
  }, [source, chat.id, onBranchInfo]);
  const conversation = conversationKey(chat);
  useEffect(() => { setChanges(null); setPreviewUrl(null); }, [conversation]);
  useEffect(() => { loadChanges(); }, [loadChanges, chat.lastAt, refreshKey]);
  useEffect(() => {
    const timer = window.setInterval(loadChanges, chat.state === 'running' ? 5000 : 20000);
    return () => window.clearInterval(timer);
  }, [loadChanges, chat.state]);
  useRefreshOnReturn(loadChanges);

  const added = (changes || []).reduce((n, c) => n + c.added, 0);
  const removed = (changes || []).reduce((n, c) => n + c.removed, 0);
  // A chat started outside any project folder has no changes to read; that is normal, not an error.
  const noFolder = hasNoFolder(changesError);

  return (
    <aside className="panel overview" data-pane="overview" style={position} aria-label="Overview">
      <OverviewLayout layout={layout} />
      <MachineRow source={source} chat={chat} onManage={onOpenMachines} />
      <RemoteRow source={source} chat={chat} onSignIn={onOpenAccount} />
      <button type="button" className="ov-row" disabled={terminalDisabled} aria-pressed={agentTerminalOpen} title="Opens the agent's own terminal in a pane" onClick={() => onTerminal('agent')}><Icon name="terminal" /><span className="grow">Agent terminal</span>{agentTerminalOpen && <span className="meta">Open</span>}<Icon name="forward" size={14} /></button>
      <button type="button" className="ov-row" disabled={terminalDisabled} aria-pressed={workspaceTerminalOpen} title={remote ? 'Shows shells in the chat folder on the remote host, or starts one' : 'Shows your workspace shells in a pane, or starts one'} onClick={() => onTerminal('workspace')}><Icon name="terminal" /><span className="grow">Workspace terminal</span>{workspaceTerminalOpen && <span className="meta">Open</span>}<Icon name="forward" size={14} /></button>
      <button type="button" className="ov-row" aria-expanded={showFiles} title={changesError && !noFolder ? `Could not read changes: ${changesError}` : noFolder ? 'This chat has no project folder' : undefined} onClick={() => setShowFiles((v) => !v)}>
        <Icon name="diff" /><span className="grow">Changes</span>
        {changes === null ? <span className="meta"><SkInline /></span> : changes.length === 0 ? (changesError && !noFolder ? <span className="meta">Not loaded</span> : <MetaState text="No changes" empty />) : changes.some((c) => c.pending) ? <span className="meta">{changes.length} {changes.length === 1 ? 'file' : 'files'}</span> : <><span className="add">+{added}</span><span className="del">-{removed}</span></>}
        <Icon name={showFiles ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {(gitBranch?.name || branch) && (
        <div className="ov-branch" title={gitBranch?.upstream ? `Tracks ${gitBranch.upstream}` : undefined}>
          <Icon name="branch" size={13} /><span className="ellipsis">{branch || gitBranch?.name}</span>
          {worksIn && <span className="meta ellipsis" title="The agent works in this worktree. The changes, Git and pull request shown are the ones there.">in {worksIn}</span>}
          {gitBranch && gitBranch.ahead > 0 && <span className="meta">{gitBranch.ahead} to push</span>}
          {gitBranch && gitBranch.behind > 0 && <span className="meta">{gitBranch.behind} to pull</span>}
        </div>
      )}
      {showFiles && noFolder && <EmptyState size="inline" title="This chat has no project folder, so there are no file changes to show." />}
      {showFiles && changesError && !noFolder && !changes?.length && <p className="ov-empty" role="status">Could not read changes: {changesError}</p>}
      {showFiles && changes?.length === 0 && !changesError && <EmptyState size="inline" title="No uncommitted changes." />}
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
      <StateSection source={source} chat={chat} />
      {/* Conflicts are predicted between worktrees of a project, so a chat without a folder has no row. */}
      {!noFolder && <ConflictsSection source={source} chat={chat} changes={changes} onOpenFile={onOpenFile} onOpenChat={onOpenChat} />}
      <FilesSection source={source} chat={chat} onOpen={onPreview} />
      <SourcesSection source={source} chat={chat} messages={messages} onOpen={onPreview} onUpdatePreview={onUpdatePreview} />
      <ArtifactsSection source={source} chat={chat} onOpen={onPreview} />
      <McpSection source={source} chat={chat} />
      <PrLoopSection source={source} chat={chat} onOpenPr={onOpenPr} />
      {/* Workers need a project folder to branch from, so a chat without one has no Workers row. */}
      {!noFolder && <WorkersRow source={source} chat={chat} onOpen={onOpenWorkers} />}
      <AgentGraphRow onOpen={onOpenGraph} />
      {browserHere(source) && <BrowserRow chatId={chat.id} previewUrl={previewUrl && !remote ? previewUrl : null} hidden={browserHidden} onBrowser={onBrowser} />}
      <DeviceSection onOpenDevice={onOpenDevice} deviceOpen={deviceOpen} />

      <div className="ov-sep" />
      <ActionsSection source={source} chat={chat} branch={branch} />
    </aside>
  );
}

/** The Overview's one Browser row: it opens the Browser pane (the one last used) and says what is in it. */
function BrowserRow({ chatId, previewUrl, hidden, onBrowser }: { chatId: string; previewUrl: string | null; /** Every browser pane was closed: its tabs wait in the background. */ hidden: boolean; onBrowser: (url?: string) => void }) {
  const status = useBrowserStatus(chatId);
  const host = (url: string) => { try { return new URL(url).host; } catch { return ''; } };
  const page = status?.url ? host(status.url) : '';
  const tabs = status?.tabs ?? 0;
  const meta = status?.notes ? `${notesLabel(status.notes)} to send`
    : hidden ? (tabs ? `Hidden · ${tabs} ${tabs === 1 ? 'tab' : 'tabs'}` : 'Hidden')
      : status?.open && page ? page : 'Not open';
  // With no browser yet, the worktree's own preview opens first.
  const target = !status && previewUrl ? previewUrl : undefined;
  return <button type="button" className="ov-row" title={hidden ? 'Show the browser again with the tabs you left open' : target ? `Open ${host(target)} in the Browser pane` : 'Open the Browser pane'} onClick={() => onBrowser(target)}>
    <Icon name="globe" /><span className="grow">Browser</span><MetaState text={meta} empty={meta === 'Not open'} /><Icon name="forward" size={14} />
  </button>;
}
