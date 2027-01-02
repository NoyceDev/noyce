// The app frame shared by desktop, web and phone. Navigation lives in the URL hash so
// Back/Forward and reloads keep your place.
import { chatMatches } from '../data/snapshot-chats';
import { sidebarChatHits } from './message-search';
import { explainServiceError } from '../ui/service-error';
import { gatedRefresh, newRefreshGate } from './refresh-gate';
import { Select, SelectOption } from '../ui/Select';
import { getNotificationPermission, keepPushSealed, requestNotificationPermission, triggerServerPushTest } from '../../lib/notifications';
import { type CSSProperties, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Approval, Chat as ChatItem, DeleteChatOptions, Project, ProviderLimits, Source, Today } from '../data/source';
import { StatusBar } from './StatusBar';
import { UpdateNotice } from '../ui/UpdateNotice';
import { ComputerUseStrip } from '../ui/ComputerUseStrip';
import { CopyOffer } from '../ui/ChatCopies';
import { costTotal, unpricedNote, compact, ago, reason } from '../ui/format';
import { ReopenBar } from '../ui/ReopenBar';
import { TidyBar } from '../ui/TidyBar';
import { type PlaceAction, isSnoozed, placeChat, placeUndo, snoozeChoices } from '../ui/chat-place';
import { WaitingBar } from '../screens/WaitingMessages';
import { Icon, Mark } from '../ui/Icon';
import { LoadingState, SkChat } from '../ui/Skeleton';
import { EmptyState } from '../ui/Primitives';
import { Search, type WorkspaceBridge } from './Search';
import { type PaletteMode } from './quick-open';
import { ariaKeys, inBrackets, keyLabel, keysOf, RUN_SHORTCUT, shellKeys, shortcutFor, type ShortcutId, useOverrides } from '../ui/shortcuts';
import { useRefreshOnReturn, useTransientNotice } from '../ui/live';
import { stepOf, useStepChat } from '../data/step-chat';
import { announceChange, useDataChanged, wasDeleted, type DataTopic } from '../data/changes';
import { useBusy } from '../ui/busy';
import { drafts } from '../ui/drafts';
import { draftFor, startText, type PullRequest } from '../data/pull-requests';
import { seedComposer } from './Composer';
import { BrowserPane, browserHere, desktopBrowser } from '../ui/BrowserPane';
import { AgentBrowsers, type BrowserJob, useBrowserJobs } from '../ui/AgentBrowsers';
import { OPEN_SPOTIFY_PANE, useSpotify } from '../ui/useSpotify';
import { playOnThisComputer } from '../ui/spotify';
import { syncNativeBars } from '../../lib/theme';
import { usePluginThemeSync } from '../data/plugins';
import { Resizer, useStoredWidth } from '../ui/Resizer';
import { closeTop } from '../ui/back';
import { shouldCollapseSidebar, sidebarOpenFor } from '../ui/sidebar-resize';
import { Home } from '../screens/Home';
import { shouldHoldNotFound, type InitialLaunch } from '../screens/new-chat-seed';
import { Chat } from '../screens/Chat';
import { carrySwitchedChat } from '../screens/switchSession';
import { Settings, sectionOf, type SettingsSection } from '../screens/Settings';
import { desktopAccountState, onDesktopAccountChanged, type DesktopAccountSession, type DesktopAccountState } from '../ui/account-status';
import { Compare } from '../screens/Compare';
import { Insights } from '../screens/Insights';
import { Jake } from '../screens/Jake';
import { usePhoneStatus, useWidgets } from '../ui/StayConnected';
import { moodOfAll, outfitOf, useJakeState } from '../data/jake';
import { NEEDS_KEY, toldNeedsKey } from '../data/jake-sealed';
import { JakeFace } from '../ui/jake/JakeFace';
import { Automations } from '../screens/Automations';
import { Sidebar } from './Sidebar';
import { InstallHost } from '../ui/AgentInstall';
import { ProjectTrustHost } from '../ui/ProjectTrust';
import { conflictIndex, entriesOf, type ConflictEntry } from '../ui/conflicts';
import { ActivityPane } from './ActivityPane';
import { activityBadge, activityButtonLabel } from '../ui/activity-feed';
import { ChatActions } from '../ui/ChatActions';
import { openFind } from '../ui/FindInChat';
import { hostSwitchRows } from '../data/host-selection';
import { projectHere } from '../data/new-chat-place';
import { useWorkspaceLayout } from '../ui/WorkspaceLayout';
import { WORKER_ALERT_EVENT } from './WorkersPane';
import type { WorkerAlert } from '../ui/workers';
import { useDismissMenus } from '../ui/dismiss';
import { OPEN_SETUP_EVENT, SetupChecklist, SetupWizard, focusWhenShown, useSetup } from '../ui/Onboarding';
import { demoBackend, desktopBackend } from '../data/onboarding';
import { installLinkClicks } from '../ui/links';
import { legacyLink } from '../ui/deep-link';
import { linkTone, linkWord } from '../ui/link-status';
import { SwitchComputer } from './SwitchComputer';
import { showsNow } from '../../lib/tapped';
import { chatOutOfReach, useTapped } from './tapped';
import { LinkPill } from '../ui/LinkPill';
import { LinkMenu } from '../ui/LinkMenu';
import { freshState as freshSetupState, type StepId } from '../ui/setup-flow';
import { ProfileSwitcher } from '../ui/ProfileSwitcher';
import { activateUnifiedProfile, listUnifiedProfiles, type UnifiedProfile } from '../data/profiles';
import { PullRequests } from '../screens/PullRequests';
import { Tasks } from '../screens/Tasks';
import { activeTab } from './active-tab';
import { Running } from '../ui/Running';
import { MobileHosts } from '../screens/MobileHosts';
import { Switch } from '../screens/Settings';
import { AppBoundary, ViewBoundary } from '../ui/ErrorBoundary';
import { keepSame } from '../data/keep-same';
import { useSteady } from '../ui/steady';
import type { RemoteToggleState } from '../data/source';
import { phoneChatsText, REMOTE_ON_LOCK, REMOTE_SWITCH, remoteToggleError } from '../ui/remote-toggle';
import { usePref } from '../ui/prefs';
import { limitsOriginOfWorkspace } from '../data/limits-origin';
import { usePopoverFocus } from '../ui/popover-focus';
import { Toast, toastIsProblem } from '../ui/Toast';

function DesktopRemotePill({
  source,
  remoteToggle,
  account,
  onSignIn,
  onRetryAccount,
  onUpdated,
  onOpenSettings,
}: {
  source: Source;
  remoteToggle: RemoteToggleState;
  account: DesktopAccountState;
  onSignIn: () => void;
  onRetryAccount: () => void;
  onUpdated: (next: RemoteToggleState) => void;
  onOpenSettings: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [toggleError, setToggleError] = useState('');
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.stopPropagation(); setOpen(false); }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open]);
  usePopoverFocus(open, () => wrapRef.current?.querySelector<HTMLElement>('.desktop-remote-popover'));

  const update = async (patch: { enabled?: boolean; auto_on_lock?: boolean; share_all?: boolean }) => {
    if (!source.setRemoteToggle || busy) return;
    setBusy(true);
    setToggleError('');
    try {
      const next = await source.setRemoteToggle(patch);
      onUpdated(next);
      announceChange(source, ['devices']);
    } catch (error) {
      // The switch keeps the state the computer last confirmed.
      setToggleError(remoteToggleError(error));
    } finally {
      setBusy(false);
    }
  };

  const signedOut = account.status === 'signed-out';
  const label = signedOut ? 'Remote: Signed out' : remoteToggle.effective_enabled
    ? (remoteToggle.screen_locked && !remoteToggle.enabled ? 'Remote: Locked' : 'Remote: On')
    : 'Remote: Off';

  return (
    <div className="desktop-remote-wrap bar-secondary" ref={wrapRef}>
      <button
        type="button"
        className={`desktop-remote-trigger${remoteToggle.effective_enabled ? ' on' : ''}`}
        data-testid="desktop-remote-toggle"
        aria-haspopup="dialog"
        aria-expanded={open}
        title={signedOut ? `${label}. Phone access needs an account.` : remoteToggle.effective_enabled
          ? `${label}. Your phone can reach the chats you share with it.`
          : `${label}. No phone access and no push notifications.`}
        onClick={() => setOpen((v) => !v)}
      >
        <Icon name={signedOut || !remoteToggle.effective_enabled ? 'cloud-off' : remoteToggle.screen_locked && !remoteToggle.enabled ? 'lock' : 'cloud'} size={16} />
        {!signedOut && remoteToggle.effective_enabled && <span className="host-dot online" aria-hidden="true" />}
        <span className="sr-only">{label}</span>
      </button>
      {open && (
        <div className="menu desktop-remote-popover" role="dialog" aria-label="Remote access">
          {signedOut && (
            <div className="desktop-remote-row">
              <div className="grow"><strong>This desktop is signed out</strong><div className="set-desc">Phone access needs an account.</div></div>
              <button type="button" className="btn primary" onClick={() => { setOpen(false); onSignIn(); }}>Sign in</button>
            </div>
          )}
          {account.status === 'error' && (
            <div className="desktop-remote-row">
              <div className="grow"><strong>Could not read your account status</strong><div className="set-desc">{account.error} Phone access may be paused.</div></div>
              <button type="button" className="btn outline" onClick={onRetryAccount}>Retry</button>
            </div>
          )}
          <div className="desktop-remote-row">
            <div className="grow">
              <strong>{REMOTE_SWITCH}</strong>
              <div className="set-desc">
                {remoteToggle.effective_enabled
                  ? phoneChatsText(remoteToggle.share_all)
                  : 'Off: no phone access and no push notifications.'}
              </div>
            </div>
            <Switch
              on={remoteToggle.enabled}
              disabled={busy}
              label={REMOTE_SWITCH}
              onChange={(enabled) => void update({ enabled })}
            />
          </div>
          <div className="desktop-remote-row">
            <div className="grow">
              <strong>{REMOTE_ON_LOCK}</strong>
            </div>
            <Switch
              on={remoteToggle.auto_on_lock}
              disabled={busy}
              label={REMOTE_ON_LOCK}
              onChange={(auto_on_lock) => void update({ auto_on_lock })}
            />
          </div>
          {toggleError && <p className="error" role="alert">{toggleError}</p>}
          <hr />
          <button
            type="button"
            className="menu-item"
            onClick={() => { setOpen(false); onOpenSettings(); }}
          >
            <Icon name="settings" size={14} />
            <span className="grow">Devices and phone settings...</span>
          </button>
        </div>
      )}
    </div>
  );
}

type Route = { view: 'home' | 'chat' | 'insights' | 'automations' | 'browser' | 'compare' | 'tasks' | 'hosts' | 'running' | 'pulls' | 'jake'; chatId: string | null };

const legacy = () => legacyLink(window.location.hash);

function readRoute(): Route {
  const hash = window.location.hash.replace(/^#\/?/, '');
  const [view, id] = hash.split('/');
  if (view === 'chat' && id) return { view: 'chat', chatId: decodeURIComponent(id) };
  if (view === 'compare' && id) return { view: 'compare', chatId: decodeURIComponent(id) };
  if (view === 'insights' || view === 'automations' || view === 'browser' || view === 'tasks' || view === 'hosts' || view === 'running' || view === 'pulls' || view === 'jake') return { view, chatId: null };
  // Old links: the phone's PRs & Linear tab is now Tasks.
  if (view === 'prs') return { view: 'tasks', chatId: null };
  return { view: 'home', chatId: null };
}

/** The unsent text of New chat (the Composer's own default key). */
const NEW_CHAT_DRAFT = 'new';

function hashGo(view: string, id?: string) {
  window.location.hash = id ? `#/${view}/${encodeURIComponent(id)}` : `#/${view}`;
}

/**
 * Says, quietly in the status bar, when an agent is using the browser in a chat the person is
 * not looking at, and takes them there to watch or stop it. The action runs whether or not its
 * pane is on screen; this replaced a full-width banner that pushed every pane down.
 */
function BrowserUseChip({ jobs, chats, activeChat, onOpen }: { jobs: BrowserJob[]; chats: ChatItem[] | null; activeChat: string | null; onOpen: (id: string) => void }) {
  // The chat being looked at shows the agent on its own pane already, under any of its ids.
  const active = chats?.find((chat) => chat.id === activeChat);
  const elsewhere = jobs.filter((job) => job.session_id !== activeChat && job.session_id !== active?.hostedId);
  if (!elsewhere.length) return null;
  const first = elsewhere[0];
  const chat = chats?.find((c) => c.id === first.session_id || c.hostedId === first.session_id);
  const title = chat?.title || 'another chat';
  const label = elsewhere.length === 1
    ? `An agent is using the browser in ${title}. Open that chat to watch or stop it.`
    : `Agents are using the browser in ${elsewhere.length} other chats. Open ${title} to watch or stop it.`;
  return (
    <button type="button" className="status-browser" aria-label={label} title={label} onClick={() => onOpen(chat?.id || first.session_id)}>
      <Icon name="globe" size={13} />
      <span className="ellipsis">{elsewhere.length === 1 ? title : `${elsewhere.length} chats`}</span>
    </button>
  );
}

/** The check for approvals has failed for this long before it is shown as an error. */
const APPROVAL_TROUBLE_MS = 60_000;

/** Approvals waiting in any chat, answerable from any screen. Never approves anything by itself. */
function ApprovalBar({ source, chats, his, activeChat, onOpen }: { source: Source; chats: ChatItem[] | null; /** Jake's sessions; what he asks is in the conversation with him. */ his: string[] | undefined; /** `jake` on his screen. */ activeChat: string | null; onOpen: (id: string) => void }) {
  const [pending, setPending] = useState<Approval[]>([]);
  const [failed, setFailed] = useState('');
  // A check that fails repeats by itself: said quietly at first, and as an error only when it lasts.
  const [pollError, setPollError] = useState<{ text: string; lasting: boolean } | null>(null);
  const failing = useRef({ misses: 0, since: 0 });
  // A new approval, or one answered on another device, shows here at once.
  const [heard, setHeard] = useState(0);
  useDataChanged(source, ['approvals'], () => setHeard((n) => n + 1));
  const deciding = useBusy();
  useEffect(() => {
    let live = true;
    let inFlight = false;
    const load = () => {
      if (inFlight) return;
      inFlight = true;
      void source.approvals().then((all) => { failing.current.misses = 0; if (live) { setPending((shown) => keepSame(shown, all)); setPollError(null); } })
        .catch((e: Error) => {
          const now = failing.current;
          if (!now.misses) now.since = Date.now();
          now.misses += 1;
          if (live && now.misses >= 2) setPollError({ text: explainServiceError(e, 'Noyce', 'the connection did not answer').text, lasting: Date.now() - now.since >= APPROVAL_TROUBLE_MS });
        })
        .finally(() => { inFlight = false; });
    };
    load();
    const timer = window.setInterval(load, 4000);
    return () => { live = false; window.clearInterval(timer); };
  }, [source, heard]);
  // The chat you are looking at already shows its own approvals.
  const jakes = (a: Approval) => Boolean(a.jake || his?.includes(a.chatId));
  const visible = pending.filter((a) => !(activeChat === 'jake' && jakes(a)) && a.chatId !== activeChat && !chats?.some((chat) => chat.id === activeChat && chat.hostedId === a.chatId));
  const shown = visible.slice(0, 3);
  const hidden = visible.slice(3);
  if (!shown.length && !pollError) return null;
  const decide = (a: Approval, allow: boolean) => void deciding.run(a.id, () => {
    setFailed('');
    return source.decide(a.id, allow, false).then(() => { setPending((p) => p.filter((x) => x.id !== a.id)); announceChange(source, ['approvals', 'activity', 'chats']); })
      .catch((e: Error) => setFailed(`Could not ${allow ? 'allow' : 'deny'} that request: ${reason(e, 'the computer did not answer')}. It is still waiting; open the chat to answer it there.`));
  });
  return (
    <section className="approval-bar" aria-label="Waiting for you">
      {shown.map((a) => {
        const chat = chats?.find((c) => c.id === a.chatId || c.hostedId === a.chatId);
        return (
          <div key={a.id} className="approval-row" role="group" aria-label={a.bot ? 'Approval for a bot request' : `Approval for ${chat?.title || 'a chat'}`}>
            <div className="grow">
              <b>{jakes(a) ? 'Jake needs you' : a.bot ? 'A bot request needs you' : `${chat?.title || 'A chat'} needs you`}</b>
              <div className="set-desc ellipsis" title={a.summary}>{a.summary}</div>
            </div>
            <button type="button" className="btn" onClick={() => (a.bot ? hashGo('automations') : onOpen(jakes(a) ? 'jake' : a.chatId))}>Open</button>
            {/* A question is answered on its card in the chat, and a write is read in full there:
                never a blind allow from this bar. */}
            {!a.questions?.length && !a.detail && !jakes(a) && <>
              <button type="button" className="btn" disabled={deciding.busy(a.id)} onClick={() => decide(a, false)}>{a.bot ? 'Decline' : 'Deny'}</button>
              <button type="button" className="btn primary" disabled={deciding.busy(a.id)} onClick={() => decide(a, true)}>{deciding.busy(a.id) ? 'Sending...' : a.bot ? 'Approve' : 'Allow once'}</button>
            </>}
          </div>
        );
      })}
      {hidden.length > 0 && <button type="button" className="btn" onClick={() => onOpen(hidden[0].chatId)}>{hidden.length} more waiting</button>}
      {pollError && (pollError.lasting
        ? <p className="error small" role="alert">Could not check approvals. {pollError.text} Retrying.</p>
        : <p className="faint small" role="status">Checking for approvals takes longer than usual. Retrying.</p>)}
      {failed && <p className="error small" role="alert">{failed}</p>}
    </section>
  );
}

/** What the app frame's lists show, so changes to any of them reload it. */
const LIST_TOPICS: DataTopic[] = ['chats', 'projects', 'worktrees'];
const ACTIVITY_TOPICS: DataTopic[] = ['activity', 'approvals'];
const CHAT_ACTION_TOPICS: DataTopic[] = ['chats', 'activity', 'graph'];

const NOTIFY_ASKED = 'noyce-notify-asked';

/** Asked once, right after a phone or browser first connects: alerts are the reason to carry it. */
function NotifyPrompt() {
  const [show, setShow] = useState(() => {
    try { return getNotificationPermission() === 'default' && !localStorage.getItem(NOTIFY_ASKED); } catch { return false; }
  });
  const [note, setNote] = useState('');
  const done = useCallback(() => { try { localStorage.setItem(NOTIFY_ASKED, '1'); } catch { /* storage unavailable */ } setShow(false); }, []);
  // Allowed or blocked from the system settings or the browser's own prompt: nothing left to ask.
  useEffect(() => {
    const check = () => { if (getNotificationPermission() !== 'default') done(); };
    window.addEventListener('focus', check);
    document.addEventListener('visibilitychange', check);
    return () => { window.removeEventListener('focus', check); document.removeEventListener('visibilitychange', check); };
  }, [done]);
  if (!show) return null;
  return (
    <section className="onboard-card" aria-label="Notifications">
      <div className="grow">
        <b>Get notified when an agent needs you</b>
        <div className="set-desc">Approvals, finished tasks and limits running out reach this device, even when the app is closed.{note && <> {note}</>}</div>
      </div>
      <button type="button" className="btn primary" onClick={async () => {
        try {
          const granted = await requestNotificationPermission();
          // The test alert is a courtesy and must never keep the card open.
          if (granted) void triggerServerPushTest().catch(() => undefined);
          else setNote('Not allowed. You can turn this on later in Settings, Notifications.');
        } catch (e) {
          setNote(`Could not turn on notifications: ${reason(e, 'the browser refused')}. Try again from Settings, Notifications.`);
        } finally {
          done();
        }
      }}>Turn on</button>
      <button type="button" className="btn" onClick={done}>Not now</button>
    </section>
  );
}

type AppProps = {
  source: Source;
  /** Keeps navigation in memory instead of the page URL, for the live demo on the website's landing page. */
  embedded?: boolean;
  setupDemo?: false | 'local' | 'wsl';
  initialChat?: string | null;
};

export function App(props: AppProps) {
  return <AppBoundary source={props.source}><AppFrame {...props} /></AppBoundary>;
}

function AppFrame({ source, embedded = false, setupDemo = false, initialChat = null }: AppProps) {
  const spotify = useSpotify(source, { enabled: source.kind === 'local' });
  const spotifyConnected = source.kind === 'local' && spotify.connected === true;
  useDismissMenus();
  useEffect(() => installLinkClicks(), []);
  const [link, setLink] = useState(source.connection?.state ?? 'ready');
  const [hostSnap, setHostSnap] = useState(() => ({
    name: source.connection?.desktopName || '',
    id: source.connection?.desktopId || '',
    hosts: source.connection?.hosts || [],
    caps: source.connection?.capabilities || null,
  }));
  useEffect(() => {
    const c = source.connection;
    if (!c) return;
    const sync = () => {
      setLink(c.state);
      setHostSnap({ name: c.desktopName, id: c.desktopId || '', hosts: c.hosts || [], caps: c.capabilities || null });
    };
    sync();
    return c.onChange(sync);
  }, [source]);
  const [route, setRoute] = useState<Route>(() => (embedded ? (initialChat ? { view: 'chat', chatId: initialChat } : { view: 'home', chatId: null }) : readRoute()));
  const go = (view: string, id?: string) => {
    if (phone()) {
      // Home is closed here. The address changes a moment later, and somebody may be back by then.
      wentTo.current = `${view}/${id ?? null}`;
      setSidebarOpen(false);
      setPanelOpen(false);
      setActivityOpen(false);
    }
    if (embedded) setRoute({ view: view as Route['view'], chatId: id ?? null });
    else hashGo(view, id);
  };
  /** Where a closed chat or a notice about no chat leads: a phone's Home, elsewhere New chat. */
  const goHome = () => {
    go('home');
    if (phone()) setSidebarOpen(true);
  };
  const [chats, setChats] = useState<ChatItem[] | null>(null);
  // Predicted merge conflicts between worktrees, shown as a badge on the chats involved.
  const [conflicts, setConflicts] = useState<Map<string, ConflictEntry>>(new Map());
  const [worktreesHeard, setWorktreesHeard] = useState(0);
  useDataChanged(source, ['worktrees', 'git'], () => setWorktreesHeard((n) => n + 1), 1500);
  useEffect(() => {
    let live = true;
    let inFlight = false;
    const poll = () => {
      if (document.visibilityState !== 'visible' || inFlight) return;
      inFlight = true;
      source.command({ type: 'conflicts' }, 'conflicts', 15000)
        .then((r) => { if (live) setConflicts((shown) => keepSame(shown, conflictIndex(entriesOf(r)))); })
        .catch(() => undefined)
        .finally(() => { inFlight = false; });
    };
    poll();
    const timer = window.setInterval(poll, 30000);
    return () => { live = false; window.clearInterval(timer); };
  }, [source, worktreesHeard]);
  const [limits, setLimits] = useState<ProviderLimits[] | null>(null);
  const [limitsError, setLimitsError] = useState('');
  const [today, setToday] = useState<Today | null>(null);
  const [name, setName] = useState<string | null>(null);
  // The agent a new chat starts with: the last one picked in this browser or app.
  const [agent, setAgent] = usePref('new-chat-agent', 'claude-code');
  const [sidebarWidth, setSidebarWidth] = useStoredWidth('noyce-app-sidebar', 300, 220, 460);
  const [activityWidth, setActivityWidth] = useStoredWidth('noyce-app-activity', 340, 260, 520);
  const [activityOpen, setActivityOpen] = useState(false);
  // Open Activity items that need the person (waiting, failed), resolved from live state by the
  // daemon and without the ones dismissed. Informational events never count.
  const [activityCount, setActivityCount] = useState(0);
  const activityInFlight = useRef(false);
  const refreshActivityCount = useCallback(() => {
    if (!source.activityFeed) { setActivityCount(0); return; }
    if (activityInFlight.current) return;
    activityInFlight.current = true;
    source.activityFeed({ needsAttention: true, limit: 1 })
      .then((res) => setActivityCount(res.total))
      .catch(() => undefined)
      .finally(() => { activityInFlight.current = false; });
  }, [source]);
  useEffect(() => {
    refreshActivityCount();
    const timer = window.setInterval(() => { if (!document.hidden) refreshActivityCount(); }, 10000);
    return () => window.clearInterval(timer);
  }, [refreshActivityCount]);
  useRefreshOnReturn(refreshActivityCount);
  // On a phone the sidebar is Home, the screen Noyce opens with unless a link says where to, and the
  // overview is a full-screen sheet, closed until asked for.
  const phone = () => typeof matchMedia === 'function' && matchMedia('(max-width: 760px)').matches;
  // Matches the tablet rule in app.css that floats the Overview over the chat.
  const floatingOverview = () => typeof matchMedia === 'function' && matchMedia('(min-width: 761px) and (max-width: 1100px)').matches;
  const [sidebarOpen, setSidebarOpen] = useState(() => {
    if (phone()) return !embedded && !window.location.hash.replace(/^#\/?/, '');
    try { return localStorage.getItem('noyce-app-sidebar-open') !== 'closed'; } catch { return true; }
  });
  useEffect(() => {
    if (phone()) return;
    try { localStorage.setItem('noyce-app-sidebar-open', sidebarOpen ? 'open' : 'closed'); } catch { /* storage unavailable */ }
  }, [sidebarOpen]);
  // Crossing between the phone layout and a wide one resets the sidebar for that layout and
  // flips isPhone (on a phone inside a chat the sidebar button is a back arrow).
  const [isPhone, setIsPhone] = useState(phone);
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const query = matchMedia('(max-width: 760px)');
    const onChange = () => {
      setIsPhone(query.matches);
      let stored: string | null = null;
      try { stored = localStorage.getItem('noyce-app-sidebar-open'); } catch { /* storage unavailable */ }
      setSidebarOpen(sidebarOpenFor(query.matches, stored));
    };
    query.addEventListener('change', onChange);
    return () => query.removeEventListener('change', onChange);
  }, []);
  const sidebarToggleRef = useRef<HTMLButtonElement>(null);
  const sidebarShellRef = useRef<HTMLDivElement>(null);
  // Unpinned on desktop, the rail opens while the pointer rests on it or focus is inside it, and
  // closes when both leave.
  const [sidebarPeek, setSidebarPeek] = useState(false);
  // Hover opens the same sidebar the toggle opens (in the layout, same width animation), so a
  // pane beside it, the browser view included, shifts over instead of being covered.
  const setPeek = (open: boolean) => setSidebarPeek(open);
  const peekTimer = useRef<number | undefined>(undefined);
  const schedulePeek = (open: boolean, delay: number) => {
    window.clearTimeout(peekTimer.current);
    peekTimer.current = window.setTimeout(() => {
      const shell = sidebarShellRef.current;
      // A menu or field inside keeps it open until focus leaves too.
      if (!open && shell && (shell.matches(':hover') || shell.contains(document.activeElement))) return;
      setPeek(open);
    }, delay);
  };
  useEffect(() => () => window.clearTimeout(peekTimer.current), []);
  useEffect(() => { if (sidebarOpen) setSidebarPeek(false); }, [sidebarOpen]);
  // Picking a chat or a page from the hover sidebar puts it away, even with the pointer still on it;
  // it opens again when the pointer comes back.
  const routeKey = `${route.view}|${route.chatId ?? ''}`;
  useEffect(() => {
    window.clearTimeout(peekTimer.current);
    setSidebarPeek(false);
    const shell = sidebarShellRef.current;
    if (shell && document.activeElement instanceof HTMLElement && shell.contains(document.activeElement)) document.activeElement.blur();
  }, [routeKey]);
  const canPeek = () => !phone() && window.matchMedia?.('(hover: hover) and (pointer: fine)').matches;
  const toggleSidebar = () => {
    if (phone() && Boolean(current) && route.view === 'chat' && panelOpen && !sidebarOpen) {
      setPanelOpen(false);
      return;
    }
    setSidebarOpen((open) => {
      const next = !open;
      if (next && phone()) {
        setPanelOpen(false);
        setActivityOpen(false);
      }
      if (!next && sidebarShellRef.current?.querySelector('.sidebar-tree-wrap')?.contains(document.activeElement)) {
        window.requestAnimationFrame(() => sidebarToggleRef.current?.focus());
      }
      return next;
    });
  };
  const [settingsOpen, setSettingsOpen] = useState(false);
  const tab = activeTab(route.view, sidebarOpen, settingsOpen);
  // Which source the Tasks page opens on when something asks for one (Settings > Jira).
  const [tasksProvider, setTasksProvider] = useState<'github' | 'linear' | 'jira' | ''>('');
  const [settingsInitial, setSettingsInitial] = useState<SettingsSection | undefined>(undefined);
  // Jake's name and search are in the bar, as a chat's title is.
  const [jakeBar, setJakeBar] = useState<HTMLElement | null>(null);
  const openSettings = useCallback((section?: SettingsSection) => {
    setSettingsInitial(section);
    setSettingsOpen(true);
  }, []);
  const closeSettings = useCallback(() => {
    setSettingsOpen(false);
    setSettingsInitial(undefined);
  }, []);
  // First-run setup: the desktop app and the browser console on this computer (or the website
  // demo with ?setup=1). Phones and the website keep the notification card instead.
  const setupBackend = useMemo(() => (setupDemo ? demoBackend(source, { wsl: setupDemo === 'wsl' }) : embedded ? null : desktopBackend(source)), [source, setupDemo, embedded]);
  const setup = useSetup(setupBackend);
  const { setOpen: setSetupOpen, start: startSetup } = setup;
  // Setup steps aside for Settings (to sign in, say) and comes back when Settings closes.
  const [setupPaused, setSetupPaused] = useState(false);
  useEffect(() => {
    if (!settingsOpen && setupPaused) { setSetupPaused(false); setSetupOpen(true); }
  }, [settingsOpen, setupPaused, setSetupOpen]);
  useEffect(() => {
    const onOpen = (e: Event) => {
      const step = (e as CustomEvent<{ step?: StepId }>).detail?.step;
      closeSettings();
      startSetup(step);
    };
    window.addEventListener(OPEN_SETUP_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_SETUP_EVENT, onOpen);
  }, [closeSettings, startSetup]);
  const [desktopAccount, setDesktopAccount] = useState<DesktopAccountState>(() => desktopAccountState(null));
  const refreshDesktopAccount = useCallback(() => {
    if (source.kind !== 'local' || !source.desktop) return;
    source.desktop.get<DesktopAccountSession>('auth/session')
      .then((session) => setDesktopAccount(desktopAccountState(session)))
      .catch((e: unknown) => setDesktopAccount(desktopAccountState(null, explainServiceError(e, 'The desktop', 'Could not check account status').text)));
  }, [source]);
  useEffect(() => {
    if (source.kind !== 'local' || !source.desktop) return;
    refreshDesktopAccount();
    return onDesktopAccountChanged(refreshDesktopAccount);
  }, [source, refreshDesktopAccount]);
  const [searchMode, setSearchMode] = useState<PaletteMode | null>(null);
  const [focusEventId, setFocusEventId] = useState<string | null>(null);
  // The Pull requests page's Open tab: which chat should open which pull request.
  const [prRequest, setPrRequest] = useState<{ chatId: string; number: number } | null>(null);
  // Activity's Open diff: which chat should open its diff, and a number that changes per request.
  const [diffRequest, setDiffRequest] = useState<{ chatId: string; seq: number } | null>(null);
  const workspaceBridgeRef = useRef<WorkspaceBridge | null>(null);
  usePluginThemeSync(source);
  // The phone's status and navigation bars take the colors at the top and bottom of what is on screen.
  useEffect(() => { syncNativeBars(); }, [route.view, route.chatId, settingsOpen, sidebarOpen, link]);
  // Panes fade under their top edge only once scrolled (see .is-scrolled in app.css).
  useEffect(() => {
    const onScroll = (e: Event) => { const el = e.target; if (el instanceof HTMLElement) el.classList.toggle('is-scrolled', el.scrollTop > 2); };
    document.addEventListener('scroll', onScroll, true);
    return () => document.removeEventListener('scroll', onScroll, true);
  }, []);
  const [profiles, setProfiles] = useState<UnifiedProfile[]>([]);
  const [activeProfileId, setActiveProfileId] = useState('default');
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const [remoteToggle, setRemoteToggle] = useState<RemoteToggleState | null>(null);

  const loadProfilesAndRemote = () => {
    listUnifiedProfiles(source)
      .then((res) => {
        setProfiles(res.profiles);
        setActiveProfileId(res.activeProfileId);
      })
      .catch(() => { /* ignore when offline or unsupported */ });
    if (source.remoteToggle) {
      source.remoteToggle()
        .then((next) => setRemoteToggle(next))
        .catch(() => { /* ignore when unsupported */ });
    }
  };

  useEffect(() => {
    loadProfilesAndRemote();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source]);

  useDataChanged(source, ['profiles', 'devices', 'settings'], loadProfilesAndRemote);

  useEffect(() => {
    // Quick open and the other keys of the whole app (shortcuts.ts). Taken first (capture on window)
    // and stopped, so the browser's Print dialog and the browser pane's own keys never run as well.
    const run = (action: PaletteMode | 'profiles') => {
      if (action === 'profiles') setProfileMenuOpen((v) => !v);
      else setSearchMode(action);
    };
    const onKey = (e: KeyboardEvent) => {
      const action = shortcutFor(e, ['search', 'quick-open', 'commands', 'profiles']);
      if (!action) return;
      e.preventDefault();
      e.stopPropagation();
      run(action);
    };
    // A page in the desktop's browser pane had the keyboard: the shell names the action instead.
    const onAsked = (event: Event) => {
      const action = (event as CustomEvent<ShortcutId>).detail;
      if (action === 'search' || action === 'quick-open' || action === 'commands') run(action);
    };
    window.addEventListener(RUN_SHORTCUT, onAsked);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener(RUN_SHORTCUT, onAsked);
    };
  }, []);
  // The desktop shell reads the keys of a page in the browser pane, so it has to know the person's.
  const shortcutKeys = useOverrides();
  useEffect(() => {
    const bridge = (window as unknown as { noyceDesktop?: { setShortcuts?: (keys: ReturnType<typeof shellKeys>) => Promise<void> } }).noyceDesktop;
    void bridge?.setShortcuts?.(shellKeys(shortcutKeys)).catch(() => undefined);
  }, [shortcutKeys]);
  const [projects, setProjects] = useState<Project[]>([]);
  // Until each list was read once, an empty one is not known to be empty.
  const [projectsRead, setProjectsRead] = useState<'no' | 'yes' | 'failed'>('no');
  const [chatsError, setChatsError] = useState('');
  const [startIn, setStartIn] = useState<Project | null>(null);
  // Start a chat on a pull request: the project and text New chat was opened with for it.
  const [startOn, setStartOn] = useState<{ project: Project; url: string; text: string } | null>(null);
  const startOnPull = (pr: PullRequest, project: Project) => {
    const text = startText(pr);
    seedComposer(NEW_CHAT_DRAFT, draftFor(text, drafts.get(NEW_CHAT_DRAFT), startOn?.text ?? ''));
    setStartOn({ project, url: pr.url, text });
    setStartIn(project);
    go('home');
  };
  // Translate an old-style link once, then keep the URL in the new form.
  useEffect(() => {
    if (embedded) return;
    const apply = () => {
      const old = legacy();
      if (old.settings) openSettings(sectionOf(old.section));
      if (old.folder) setStartIn({ id: old.folder, name: old.folder.split(/[\\/]/).filter(Boolean).pop() || old.folder, folder: old.folder, archived: false });
      if (old.route) window.history.replaceState(null, '', `${window.location.pathname}${window.location.search}${old.route}`);
      if (old.route) setRoute(readRoute());
    };
    apply();
    window.addEventListener('hashchange', apply);
    return () => window.removeEventListener('hashchange', apply);
  }, [embedded]);
  const notice = useTransientNotice(toastIsProblem);
  const [, setToast] = notice;
  const [workerAlert, setWorkerAlert] = useState<WorkerAlert | null>(null);
  useEffect(() => {
    const onAlert = (event: Event) => {
      const detail = (event as CustomEvent<WorkerAlert>).detail;
      if (detail?.sessionId) setWorkerAlert(detail);
    };
    window.addEventListener(WORKER_ALERT_EVENT, onAlert);
    return () => window.removeEventListener(WORKER_ALERT_EVENT, onAlert);
  }, []);
  // Project archive and restore run once per project: a second press while one runs does nothing.
  const projectBusy = useBusy();
  // Any navigation leaves the phone's Home, except the one that leads there, and closes the overview sheet.
  const wentTo = useRef(`${route.view}/${route.chatId}`);
  useEffect(() => {
    const here = `${route.view}/${route.chatId}`;
    if (wentTo.current === here) return;
    wentTo.current = here;
    if (phone()) {
      setSidebarOpen(false);
      setPanelOpen(false);
    }
  }, [route.view, route.chatId]);
  // The chat of a step on another of Jake's computers. Its overview stays there.
  const away = useStepChat(source, route.view === 'chat' ? stepOf(route.chatId) : null);
  const [panelWanted, setPanelOpen] = useState(() => {
    // On a tablet the Overview floats over the chat, so it starts closed like a drawer.
    if (phone() || floatingOverview()) return false;
    try { return localStorage.getItem('noyce-app-panel') !== 'closed'; } catch { return true; }
  });
  const panelOpen = panelWanted && !away;
  // The floating tablet Overview closes when the chat behind it is touched, like a drawer.
  useEffect(() => {
    if (!panelOpen) return;
    const onDown = (event: PointerEvent) => {
      if (!floatingOverview()) return;
      const target = event.target as Element | null;
      if (target?.closest('.chat-workspace') && !target.closest('.overview')) setPanelOpen(false);
    };
    document.addEventListener('pointerdown', onDown, true);
    return () => document.removeEventListener('pointerdown', onDown, true);
  }, [panelOpen]);
  const setPhonePanel = (next: boolean | ((prev: boolean) => boolean)) => {
    setPanelOpen((prev) => {
      const resolved = typeof next === 'function' ? next(prev) : next;
      if (resolved && phone()) {
        setSidebarOpen(false);
        setActivityOpen(false);
      }
      return resolved;
    });
  };
  const toggleActivity = () => {
    setActivityOpen((prev) => {
      const next = !prev;
      if (next && phone()) {
        setSidebarOpen(false);
        setPanelOpen(false);
      }
      return next;
    });
  };
  useEffect(() => {
    try { localStorage.setItem('noyce-app-panel', panelWanted ? 'open' : 'closed'); } catch { /* storage unavailable */ }
  }, [panelWanted]);

  const searchContent = useCallback(async (query: string) => {
    const reply = await source.command({ type: 'search', query }, 'search', 15000);
    const hits = (reply.hits as { chat_id: string; snippet: string }[]) || [];
    return sidebarChatHits(hits);
  }, [source]);
  // Only the newest list read may land: an older read still in flight (a timer's, from before a
  // delete) must not put a deleted chat back on screen.
  const listRead = useRef(0);
  // One round of list reads at a time: asks made meanwhile (a reply streaming in asks about once
  // a second) become one more round after it, instead of piling up on a busy computer.
  const listGate = useRef(newRefreshGate());
  // A read without news leaves the list on screen as it is, so nothing is drawn again for it.
  const showChats = useCallback((list: ChatItem[]) => setChats((shown) => keepSame(shown, list.filter((c) => !wasDeleted(source, c.id, c.hostedId)))), [source]);
  const latestRefresh = useRef<() => void>(() => undefined);
  const refresh = useCallback(() => {
    if (link === 'signed-out') return;
    gatedRefresh(listGate.current, () => {
      const read = ++listRead.current;
      return Promise.allSettled([
        source.chats().then((list) => { if (read === listRead.current) { showChats(list); setChatsError(''); } })
          .catch((e: Error) => { if (read === listRead.current) setChatsError(e.message || 'no answer'); }),
        source.limits().then((l) => { setLimits((shown) => keepSame(shown, l)); setLimitsError(''); }).catch((e: Error) => { setLimitsError(e.message || 'no answer'); setLimits((l) => l ?? []); }),
        source.today().then((t) => setToday((shown) => keepSame(shown, t))).catch(() => undefined),
        source.projects().then((list) => { setProjects((shown) => keepSame(shown, list)); setProjectsRead('yes'); }).catch(() => setProjectsRead((was) => (was === 'yes' ? was : 'failed'))),
      ]);
    }, () => latestRefresh.current());
    refreshDesktopAccount();
  }, [source, link, refreshDesktopAccount, showChats]);
  latestRefresh.current = refresh;
  const selectComputer = (id: string) => {
    source.connection?.selectHost?.(id);
    // What is saved from it shows at once; a round of reads still open may wait for the last one.
    const read = ++listRead.current;
    source.chats().then((list) => { if (read === listRead.current) { showChats(list); setChatsError(''); } }).catch(() => undefined);
    refresh();
  };
  const switchComputer = (id: string) => {
    selectComputer(id);
    // The open chat stays on the computer it is on.
    if (route.view === 'chat') goHome();
  };
  // A message notice moves chats up the list and changes their status; limits, totals and projects
  // do not change with it, so only the chat list is read (the phone link carries every read).
  const chatsGate = useRef(newRefreshGate());
  const latestRefreshChats = useRef<() => void>(() => undefined);
  const refreshChats = useCallback(() => {
    if (link === 'signed-out') return;
    gatedRefresh(chatsGate.current, () => {
      const read = ++listRead.current;
      return source.chats().then((list) => { if (read === listRead.current) { showChats(list); setChatsError(''); } })
        .catch((e: Error) => { if (read === listRead.current) setChatsError(e.message || 'no answer'); });
    }, () => latestRefreshChats.current());
  }, [source, link, showChats]);
  latestRefreshChats.current = refreshChats;
  useEffect(() => {
    const sw = typeof navigator !== 'undefined' ? navigator.serviceWorker : undefined;
    if (!sw) return;
    const onMsg = (event: MessageEvent<{ type?: string; url?: string }>) => {
      if (event.data?.type !== 'noyce:open-notification' || typeof event.data.url !== 'string') return;
      const hashIdx = event.data.url.indexOf('#');
      if (hashIdx >= 0 && !embedded) {
        window.location.hash = event.data.url.slice(hashIdx);
        setRoute(readRoute());
      }
      refresh();
    };
    sw.addEventListener('message', onMsg);
    return () => sw.removeEventListener('message', onMsg);
  }, [embedded, refresh]);

  // A chat just started has no history yet and is listed as a placeholder; refresh quickly for a while so
  // the real chat replaces it as soon as the agent writes its first lines.
  const [launchedAt, setLaunchedAt] = useState(0);
  const [initialLaunch, setInitialLaunch] = useState<InitialLaunch | null>(null);
  const consumeInitialLaunch = useCallback((launch: InitialLaunch) => {
    setInitialLaunch((cur) => (cur && cur.chatId === launch.chatId && cur.sentAt === launch.sentAt ? null : cur));
  }, []);
  useEffect(() => {
    if (!launchedAt) return;
    const timer = window.setInterval(() => { if (Date.now() - launchedAt > 60000) window.clearInterval(timer); else refresh(); }, 2000);
    return () => window.clearInterval(timer);
  }, [launchedAt, refresh]);

  useRefreshOnReturn(refresh);
  // Any change to chats or projects, made here, in another window or on the phone, reloads the
  // lists at once. A deleted chat leaves the screen before the new list even arrives.
  useDataChanged(source, LIST_TOPICS, (change) => {
    if (change.deleted?.length) setChats((list) => list && list.filter((c) => !wasDeleted(source, c.id, c.hostedId)));
    refresh();
  });
  useDataChanged(source, ACTIVITY_TOPICS, refreshActivityCount);
  useDataChanged(source, ['limits'], refresh);
  // New agent messages (stored by the daemon's live ingest) move chats up the list and change
  // their status; a long reply refreshes the lists about once a second, not on every line.
  useDataChanged(source, ['messages'], () => { refreshChats(); refreshActivityCount(); }, 800);
  useEffect(() => {
    refresh();
    source.userName().then(setName).catch(() => undefined);
    // Out of sight only what the computer says has changed is read; a return reads it all.
    const timer = window.setInterval(() => { if (!document.hidden) refresh(); }, 15000);
    const onHash = () => { if (!embedded) setRoute(readRoute()); };
    window.addEventListener('hashchange', onHash);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('hashchange', onHash);
    };
  }, [refresh, source, embedded]);

  // A subagent opens like any chat; it is found inside its parent.
  const jake = useJakeState(source, link === 'ready');
  // This device's key for what is shown on its lock screen, for the computer it is connected to.
  useEffect(() => {
    if (link === 'ready' && source.connection) keepPushSealed((request, reply) => source.command(request, reply)).catch(() => { /* an older desktop: plain sentences */ });
  }, [link, source]);
  // A device that read Jake before he needed his key is told once how to be let in.
  useEffect(() => {
    if (jake.error === NEEDS_KEY && !toldNeedsKey()) setToast(NEEDS_KEY, { label: 'Jake\u2019s settings', run: () => openSettings('Jake') });
  }, [jake.error, setToast, openSettings]);
  // The sessions Jake speaks in are his; the person talks to him on his own screen.
  const hisChats = useRef(jake.state?.chats);
  hisChats.current = keepSame(hisChats.current, jake.state?.chats);
  const ownChats = useMemo(() => {
    // Nothing to show while the link is being made is loading, not an empty list.
    if (!chats?.length && linkTone(link) === 'pending') return null;
    const his = new Set(hisChats.current);
    return his.size ? chats?.filter((c) => !his.has(c.id) && !his.has(c.hostedId ?? '')) ?? null : chats;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chats, link, hisChats.current]);
  const jakeMood = moodOfAll(jake.state, chats);
  const browserJobs = useBrowserJobs(source, link === 'ready');
  usePhoneStatus(source, ownChats, jake.state);
  useWidgets(source, ownChats, jake.state);
  const found = route.chatId ? (chats || []).flatMap((c) => [c, ...c.subagents]).find((c) => chatMatches(c, route.chatId!)) : null;
  // A list read over a wobbly connection can briefly leave out the open chat; keep showing it
  // rather than blanking the screen. A chat that is really gone disappears on the next good read.
  const shown = useRef<{ route: string; chat: ChatItem; misses: number } | null>(null);
  const seenList = useRef<ChatItem[] | null>(null);
  if (found && route.chatId) shown.current = { route: route.chatId, chat: found, misses: 0 };
  else if (shown.current && chats !== seenList.current) shown.current = { ...shown.current, misses: shown.current.misses + 1 };
  seenList.current = chats;
  // A chat deleted (here or on another device) is never kept: its screen says so instead.
  const deletedOpen = Boolean(route.chatId && !found && wasDeleted(source, route.chatId, shown.current?.chat.id, shown.current?.chat.hostedId));
  const kept = !deletedOpen && shown.current && shown.current.route === route.chatId && shown.current.misses < 2 ? shown.current.chat : null;
  const current = away ? away.chat : found || kept;
  const tapped = useTapped(source, embedded, link, {
    missing: route.view === 'chat' && !current && !deletedOpen && chats !== null ? route.chatId : null,
    select: selectComputer, onRoute: () => { setRoute(readRoute()); if (readRoute().view === 'home') goHome(); }, say: setToast,
  });
  const outOfReach = route.view === 'chat' && !current && !deletedOpen && source.connection
    ? chatOutOfReach({ tapped, hash: window.location.hash, link, connection: source.connection, onHome: goHome }) : null;
  const openChatOrigin = route.view === 'chat' && !settingsOpen ? limitsOriginOfWorkspace(current?.workspace) : '';
  const workspaceLayout = useWorkspaceLayout(current?.workspace || current?.id || '');

  // What the sidebar can do, the same functions for as long as the app is open: it is drawn again
  // for what it shows, not for every draw of the app around it.
  const sidebarDoes = {
    onChanged: useSteady((id: string, action: string, until?: string) => chatChanged(id, action, until)),
    onNewChatIn: useSteady((p: Project) => { setStartIn(p); go('home'); }),
    onArchive: useSteady((p: Project, archived: boolean) => void projectBusy.run(`archive:${p.id}`, () => source.archiveProject(p.id, archived).then(() => announceChange(source, ['projects', 'chats'])).then(() => setToast(archived ? `${p.name} archived. Its usage still counts in Insights.` : `${p.name} restored.`)).catch((e: Error) => setToast(`Could not ${archived ? 'archive' : 'restore'} ${p.name}: ${reason(e, 'the computer did not answer')}. Nothing changed; try again.`)))),
    onDeleteChats: useSteady((list: ChatItem[], options?: DeleteChatOptions) => void deleteChats(list, options)),
    onNavigate: useSteady((v: string) => go(v)),
    onOpenChat: useSteady((id: string) => { setFocusEventId(null); go('chat', id); }),
    onSettings: useSteady(() => openSettings()),
  };

  // Before the return below: a hook after it is skipped when signed out, and React stops the whole page.
  useEffect(() => {
    const shell = window as { noyceBack?: () => boolean };
    // Every screen of a phone has a way back to Home in its bar ([data-back]).
    shell.noyceBack = closeTop;
    return () => { delete shell.noyceBack; };
  });
  // The desktop app, the phone app and the browser's push worker ask before they show a notification.
  useEffect(() => {
    const shell = window as { noyceShows?: (url: string) => boolean };
    shell.noyceShows = (url) => !document.hidden && !settingsOpen && showsNow(url, route.view, [route.chatId, current?.id, current?.hostedId]);
    return () => { delete shell.noyceShows; };
  });
  if (link === 'signed-out') {
    return (
      <div className="app signin-screen">
        <Mark size={48} />
        <h1>Sign in to reach your desktop</h1>
        <p className="set-desc">Use the same account you signed in with on your computer.</p>
        {source.connection?.signedOutNote && <p className="set-desc" role="status">{source.connection.signedOutNote}</p>}
        <a className="btn primary lg" href="/auth">Sign in</a>
        <UpdateNotice source={source} />
      </div>
    );
  }

  const switchRows = hostSwitchRows(hostSnap.hosts, hostSnap.id, link);
  const chatChanged = async (id: string, action: string, until?: string) => {
    if ((action === 'delete' || action === 'archive' || action === 'snooze') && current?.id === id) goHome();
    const said = placeUndo(action, until);
    if (said) setToast(said.text, { label: 'Undo', run: () => moveChat(id, said.undo) });
    // Every view in this window updates now; other windows and devices hear it from the desktop.
    announceChange(source, CHAT_ACTION_TOPICS, action === 'delete' ? [id] : []);
  };
  const moveChat = (id: string, action: PlaceAction, until?: Date) => void placeChat(source, id, action, until)
    .then(() => chatChanged(id, action, until?.toISOString()))
    .catch((e) => setToast(`Could not change this chat: ${reason(e, 'the computer did not answer')}. Try again.`));
  const deleteChats = async (list: ChatItem[], options?: DeleteChatOptions) => {
    const results = await Promise.allSettled(list.map((c) => source.deleteChat(c.id, options)));
    const done = list.filter((_, i) => results[i].status === 'fulfilled');
    for (const c of done) drafts.forget(c);
    const failed = results.flatMap((r) => (r.status === 'rejected' ? [r.reason] : []));
    if (done.some((c) => c.id === current?.id)) goHome();
    // Whatever was deleted leaves every list, even when some deletes failed.
    announceChange(source, CHAT_ACTION_TOPICS, done.map((c) => c.id));
    if (!failed.length) {
      setToast(`${done.length} ${done.length === 1 ? 'chat' : 'chats'} deleted. Usage totals are unchanged.`);
      return;
    }
    const why = reason(failed[0], 'the computer did not answer');
    setToast(`${done.length ? `${done.length} deleted, but ` : ''}${failed.length} ${failed.length === 1 ? 'chat was' : 'chats were'} not deleted: ${why}. ${failed.length === 1 ? 'It is' : 'They are'} still listed; try again.`);
  };
  const phoneOverviewOpen = isPhone && Boolean(current) && route.view === 'chat' && panelOpen && !sidebarOpen;
  const backHome = isPhone && !sidebarOpen && !phoneOverviewOpen;
  const onHome = isPhone && sidebarOpen && !settingsOpen;
  // Icon-only bar buttons also carry their name as text: Android's WebView reported some of them
  // with no name from aria-label alone.
  const sidebarLabel = phoneOverviewOpen ? 'Back to chat' : isPhone ? 'Back to Home' : (sidebarOpen ? 'Unpin sidebar' : 'Pin sidebar open');
  return (
    <div className="app">
      {/* On a phone with a chat open the bar keeps the sidebar, the title, the overview and one
          overflow menu; search and the computer move into that menu (see .titlebar[data-chat]). */}
      <header className="titlebar" data-jake={route.view === 'jake' && !settingsOpen && !onHome ? 'true' : undefined} data-chat={Boolean(current && route.view === 'chat' && !onHome)} data-home={onHome || undefined} data-settings={settingsOpen ? 'true' : undefined}>
        <Mark />
        {!settingsOpen && !onHome && <button type="button" ref={sidebarToggleRef} data-back={phoneOverviewOpen || backHome || undefined} className="icon-btn sidebar-toggle" style={{ marginLeft: 12 }} aria-label={sidebarLabel} title={isPhone ? sidebarLabel : sidebarOpen ? 'Unpin sidebar: it opens when you point at it' : 'Pin sidebar open'} aria-expanded={isPhone ? undefined : sidebarOpen} aria-controls={isPhone ? undefined : 'app-sidebar-shell'} aria-pressed={isPhone ? undefined : sidebarOpen} onClick={toggleSidebar}><Icon name={isPhone ? 'back' : 'sidebar'} size={18} /><span className="sr-only">{sidebarLabel}</span></button>}
        <button type="button" className="icon-btn history-button" style={settingsOpen ? { marginLeft: 12 } : undefined} aria-label={settingsOpen ? 'Close settings' : 'Back'} onClick={() => (settingsOpen ? closeSettings() : embedded ? go('home') : window.history.back())}><Icon name="back" size={18} /></button>
        {!embedded && !settingsOpen && <button type="button" className="icon-btn history-button" aria-label="Forward" onClick={() => window.history.forward()}><Icon name="forward" size={18} /></button>}
        <button type="button" className="icon-btn bar-secondary" aria-label="Search" aria-keyshortcuts={[keysOf('search', shortcutKeys), keysOf('quick-open', shortcutKeys)].filter(Boolean).map((keys) => ariaKeys(keys)).join(' ') || undefined} title={`Quick open${inBrackets(keysOf('quick-open', shortcutKeys))}`} onClick={() => setSearchMode('search')}><Icon name="search" size={18} /></button>
        {current && !onHome && <div className="crumb"><span>{current.project}</span><span aria-hidden="true">/</span><b>{current.title}</b></div>}
        {route.view === 'jake' && !settingsOpen && <div className="titlebar-jake" ref={setJakeBar} />}
        {current && !onHome && !away && route.view === 'chat' && <ChatActions key={current.id} chat={current} source={source} onChanged={chatChanged} onFind={() => openFind(current.id)} phoneItems={(close) => <>
          <button type="button" className="menu-item" onClick={() => { close(); setSearchMode('search'); }}><Icon name="search" size={16} /><span className="grow">Search</span></button>
          {source.connection && (switchRows.length && source.connection.selectHost ? <div role="group" aria-label="Computer">
            <div className="label">Computer</div>
            {switchRows.map((h) => <button key={h.id} type="button" className="menu-item" aria-current={h.current || undefined} disabled={h.disabled}
              onClick={() => { close(); if (!h.current) switchComputer(h.id); }}>
              <span className={`host-dot ${h.current ? linkTone(link) : h.status === 'Online' ? 'online' : 'offline'}`} aria-hidden="true" />
              <span className="grow ellipsis">{h.name}</span><span className="sub">{h.status}</span>
              {h.current && <Icon name="check" size={16} />}
            </button>)}
          </div> : <button type="button" className="menu-item" onClick={() => { close(); setSettingsOpen(true); }}>
            <span className={`host-dot ${linkTone(link)}`} aria-hidden="true" />
            <span className="grow ellipsis">{hostSnap.name || 'No computer'}</span><span className="sub">{linkWord(link)}</span>
          </button>)}
        </>} />}
        <span className="spacer" />
        {source.connection && (
          <div className="host-pill bar-secondary" data-testid="active-host-pill" data-state={link}>
            <span className={`host-dot ${linkTone(link)}`} role="img" aria-label={linkWord(link)} title={linkWord(link)} />
            {hostSnap.hosts.length > 1 && source.connection.selectHost ? (
              <Select
                className="host-select"
                aria-label="Active host"
                value={hostSnap.id}
                onValueChange={switchComputer}
              >
                {hostSnap.hosts.map((h) => (
                  <SelectOption key={h.id} value={h.id} disabled={!h.remoteEnabled}>
                    {h.name}{h.online ? '' : ' (offline)'}
                  </SelectOption>
                ))}
              </Select>
            ) : (
              <button type="button" className="host-btn" onClick={() => setSettingsOpen(true)} title={hostSnap.caps ? `${hostSnap.caps.platform} (${hostSnap.caps.arch})` : undefined}>
                {hostSnap.name || 'No host'}
              </button>
            )}
          </div>
        )}
        {profiles.length > 0 && (
          <ProfileSwitcher
            source={source}
            profiles={profiles}
            activeProfileId={activeProfileId}
            open={profileMenuOpen}
            onOpenChange={setProfileMenuOpen}
            onActivated={(id) => { setActiveProfileId(id); refresh(); }}
            onManageProfiles={() => { setSettingsInitial('Profiles'); setSettingsOpen(true); }}
          />
        )}
        {source.kind === 'local' && remoteToggle && (
          <DesktopRemotePill
            source={source}
            remoteToggle={remoteToggle}
            account={desktopAccount}
            onSignIn={() => openSettings('Account')}
            onRetryAccount={refreshDesktopAccount}
            onUpdated={setRemoteToggle}
            onOpenSettings={() => { setSettingsInitial('Devices and phone'); setSettingsOpen(true); }}
          />
        )}
        {today && (() => {
          const cost = costTotal(today);
          const said = ['Today: ' + cost, `${compact(today.tokens)} tokens`, unpricedNote(today)].filter(Boolean).join(', ');
          return <span className="today" title={said} data-testid="today-cost"><Icon name="insights" size={14} /><span aria-hidden="true">{cost}</span><span className="sr-only">{said}</span></span>;
        })()}
        <span id="titlebar-workspace-actions" className="titlebar-workspace-actions" />
        <button
          type="button"
          data-testid="activity-toggle"
          className="icon-btn activity-toggle"
          aria-label={activityButtonLabel(activityOpen, activityCount)}
          title={activityButtonLabel(activityOpen, activityCount)}
          aria-pressed={activityOpen}
          onClick={toggleActivity}
        >
          <Icon name="activity" size={18} />
          <span className="sr-only">{activityButtonLabel(activityOpen, activityCount)}</span>
          {activityBadge(activityCount) && <span className="activity-toggle-count" aria-hidden="true" data-testid="activity-toggle-count">{activityBadge(activityCount)!.text}</span>}
        </button>
        {/* The Overview button keeps its place when there is no chat open, so Activity never moves. */}
        {route.view === 'chat' && current && !away && !onHome ? (
          <button type="button" className="icon-btn" aria-label={panelOpen ? 'Hide overview' : 'Show overview'} title={panelOpen ? 'Hide overview' : 'Show overview'} aria-pressed={panelOpen} onClick={() => setPhonePanel((v) => !v)}><Icon name={`overview-${workspaceLayout.edge}`} size={18} /><span className="sr-only">{panelOpen ? 'Hide overview' : 'Show overview'}</span></button>
        ) : <span className="icon-btn titlebar-slot" aria-hidden="true" />}
      </header>

      {searchMode && (
        <Search
          mode={searchMode}
          chats={(ownChats || []).filter((c) => !c.archived).flatMap((c) => [c, ...c.subagents])}
          projects={projects}
          workspace={route.view === 'chat' ? workspaceBridgeRef.current : null}
          onSearchMessages={source.searchMessages ? (q, f) => source.searchMessages!(q, f) : undefined}
          commands={[
            { id: 'nav-home', title: 'New chat', detail: 'Navigation', action: () => go('home') },
            { id: 'nav-tasks', title: 'Tasks', detail: 'Navigation', action: () => go('tasks') },
            { id: 'nav-pulls', title: 'Pull requests', detail: 'Navigation', action: () => go('pulls') },
            { id: 'nav-hosts', title: 'Hosts', detail: 'Navigation', action: () => go('hosts') },
            { id: 'nav-jake', title: 'Jake', detail: 'Navigation', action: () => go('jake') },
            { id: 'nav-insights', title: 'Insights', detail: 'Navigation', action: () => go('insights') },
            { id: 'nav-running', title: 'Running', detail: 'Navigation', action: () => go('running') },
            { id: 'nav-automations', title: 'Automations', detail: 'Navigation', action: () => go('automations') },
            ...(browserHere(source) ? [{ id: 'nav-browser', title: 'Open browser', detail: 'Navigation', action: () => go('browser') }] : []),
            { id: 'nav-profiles', title: 'Manage profiles', detail: 'Settings', action: () => { setSettingsInitial('Profiles'); setSettingsOpen(true); } },
            { id: 'nav-keys', title: 'Keyboard shortcuts', detail: 'Settings', action: () => openSettings('Keyboard') },
            ...profiles.map((p) => ({
              id: `profile-${p.id}`,
              title: `Switch profile: ${p.name}`,
              detail: p.id === activeProfileId ? 'Active profile' : 'Profile',
              action: () => {
                void activateUnifiedProfile(source, p.id).then((nextId) => {
                  setActiveProfileId(nextId);
                  announceChange(source, ['profiles', 'settings', 'chats']);
                  refresh();
                });
              },
            })),
            { id: 'nav-settings', title: 'Settings', detail: 'Navigation', action: () => setSettingsOpen(true) },
            { id: 'nav-sidebar', title: isPhone ? 'Home' : (sidebarOpen ? 'Unpin sidebar' : 'Pin sidebar open'), detail: 'Navigation', action: isPhone ? () => setSidebarOpen(true) : toggleSidebar },
            { id: 'nav-activity', title: activityOpen ? 'Hide activity' : 'Show activity', detail: 'Layout', action: toggleActivity },
            ...(current && !away ? [{
              id: 'nav-overview',
              title: panelOpen ? 'Hide overview' : 'Show overview',
              detail: 'Layout',
              action: () => setPhonePanel((open) => !open),
            }] : []),
            ...(current && !away && route.view === 'chat' ? [
              { id: 'chat-pin', title: current.pinned ? 'Unpin chat' : 'Pin chat', detail: 'This chat', action: () => moveChat(current.id, current.pinned ? 'unpin' : 'pin') },
              ...(isSnoozed(current) ? [{ id: 'chat-unsnooze', title: 'Bring back snoozed chat', detail: 'This chat', action: () => moveChat(current.id, 'unsnooze') }]
                : snoozeChoices().map((it) => ({ id: `chat-snooze-${it.label}`, title: `Snooze chat: ${it.label}`, detail: 'This chat', action: () => moveChat(current.id, 'snooze', it.at) }))),
              { id: 'chat-archive', title: current.archived ? 'Restore chat' : 'Archive chat', detail: 'This chat', action: () => moveChat(current.id, current.archived ? 'restore' : 'archive') },
            ] : []),
            ...(spotifyConnected && current && route.view === 'chat' ? [
              { id: 'spotify-open-pane', title: 'Spotify: Open library and player', detail: 'Spotify', action: () => window.dispatchEvent(new Event(OPEN_SPOTIFY_PANE)) },
              { id: 'spotify-switch-device', title: 'Spotify: Switch device', detail: 'Spotify', action: () => window.dispatchEvent(new Event(OPEN_SPOTIFY_PANE)) },
            ] : []),
            ...(spotifyConnected ? [
              {
                id: 'spotify-play-pause',
                title: 'Spotify: Play / Pause',
                detail: 'Spotify',
                action: () => {
                  void source.command({ type: 'spotify', action: 'status' }, 'spotify').then(async (r) => {
                    const playback = r.playback as { is_playing?: boolean; track?: unknown } | null;
                    if (playback?.is_playing) return void await source.command({ type: 'spotify', action: 'pause' }, 'spotify');
                    if (playback?.track) return void await source.command({ type: 'spotify', action: 'play' }, 'spotify');
                    const failure = await playOnThisComputer(source);
                    if (failure) setToast(failure);
                  }).catch((e) => setToast(e instanceof Error ? e.message : 'Spotify did not respond.'));
                },
              },
              {
                id: 'spotify-next',
                title: 'Spotify: Next track',
                detail: 'Spotify',
                action: () => {
                  void source.command({ type: 'spotify', action: 'next' }, 'spotify')
                    .catch((e) => setToast(e instanceof Error ? e.message : 'Spotify did not respond.'));
                },
              },
              {
                id: 'spotify-previous',
                title: 'Spotify: Previous track',
                detail: 'Spotify',
                action: () => {
                  void source.command({ type: 'spotify', action: 'previous' }, 'spotify')
                    .catch((e) => setToast(e instanceof Error ? e.message : 'Spotify did not respond.'));
                },
              },
            ] : []),
            ...(source.kind === 'local' && route.view !== 'chat' ? [
              { id: 'spotify-settings', title: 'Spotify: Settings', detail: 'Spotify', action: () => openSettings('Spotify') },
            ] : []),
          ]}
          onOpen={(id, eventId) => { setFocusEventId(eventId ?? null); go('chat', id); }}
          onOpenProject={(p) => { setStartIn(p); go('home'); }}
          onClose={() => setSearchMode(null)}
        />
      )}
      {link === 'ready' && source.connection && <NotifyPrompt />}
      <UpdateNotice source={source} />
      <CopyOffer source={source} />
      {link === 'ready' && <ComputerUseStrip source={source} />}
      {link === 'ready' && <ApprovalBar source={source} chats={chats} his={jake.state?.chats} activeChat={route.view === 'jake' ? 'jake' : route.chatId} onOpen={(id) => (id === 'jake' ? go('jake') : go('chat', id))} />}
      {link === 'ready' && <ReopenBar source={source} />}
      {link === 'ready' && <TidyBar source={source} onToast={setToast} />}
      {link === 'ready' && <WaitingBar source={source} open={route.view === 'jake' ? 'jake' : route.chatId} listed={(id) => id === 'jake' || Boolean(chats?.some((it) => it.id === id || it.hostedId === id))} onOpen={(id) => (id === 'jake' ? go('jake') : go('chat', id))} />}
      {source.connection && <LinkPill id="link-pill" connection={source.connection} link={link} asOf={source.dataAsOf?.()} />}
      <div className="body" data-sidebar-open={sidebarOpen}>
        <div id="app-sidebar-shell" ref={sidebarShellRef} className="sidebar-shell" data-collapsed={!sidebarOpen && !sidebarPeek} data-peek={!sidebarOpen && sidebarPeek ? 'true' : undefined}
          style={{ '--sidebar-width': sidebarWidth + 'px' } as CSSProperties}
          onPointerEnter={() => { if (!sidebarOpen && canPeek()) schedulePeek(true, 300); }}
          onPointerLeave={() => { if (!sidebarOpen) schedulePeek(false, 280); }}
          onFocus={() => { if (!sidebarOpen && !phone()) schedulePeek(true, 0); }}
          onBlur={(event) => { if (!sidebarOpen && !event.currentTarget.contains(event.relatedTarget as Node | null)) schedulePeek(false, 120); }}
          onKeyDown={(event) => { if (event.key === 'Escape' && sidebarPeek && !sidebarOpen) { setPeek(false); sidebarToggleRef.current?.focus(); } }}>
          <Sidebar phone={isPhone} collapsed={!sidebarOpen && !sidebarPeek} conflicts={conflicts} source={source} chats={ownChats} chatsError={chatsError} jakeWaits={jake.state?.mood === 'waiting'} jakeMood={jakeMood} jakeOutfit={outfitOf(jake.state)} jakeLine={jake.state?.line} projects={projects} searchContent={searchContent} width={sidebarWidth}
            view={route.view} chatId={route.chatId} {...sidebarDoes} />
        </div>
        {sidebarOpen && <Resizer width={sidebarWidth} onChange={(w) => { if (shouldCollapseSidebar(w)) setSidebarOpen(false); else setSidebarWidth(w); }} side="left" label="Resize sidebar" />}
        <ViewBoundary source={source} resetKey={routeKey} onReport={() => openSettings('Report a problem')}>
        {route.view === 'home' && (
          <Home key={startIn ? `${startIn.place?.kind === 'ssh' ? startIn.place.machine_id : ''}:${startIn.folder}` : 'home'} startIn={startIn} ownWorktree={startOn !== null && startOn.project === startIn} source={source} name={name} chats={ownChats?.filter((chat) => !chat.archived && !isSnoozed(chat)) ?? null} limits={limits} agent={agent} onAgent={setAgent} onOpenChat={(id) => go('chat', id)} onLaunched={(id, initial) => { setInitialLaunch(initial ? { chatId: id, ...initial } : null); if (startOn && initial?.prompt.includes(startOn.url)) { source.command({ type: 'pull_request_chat', url: startOn.url, session_id: id }, 'pull_request_chat').catch(() => undefined); setStartOn(null); } refresh(); setLaunchedAt(Date.now()); go('chat', id); }} onCompare={(a, b) => { refresh(); setLaunchedAt(Date.now()); go('compare', `${a},${b}`); }}
            checklist={setupBackend && !setup.open ? <SetupChecklist backend={setupBackend} mode={setup.mode} state={setup.state} chats={chats} onUpdate={setup.update} onOpen={(step) => startSetup(step)} /> : undefined} />
        )}
        {route.view === 'chat' && current && <Chat key={route.chatId || current.id} source={away?.source ?? source} chat={current} chats={chats} limits={limits} onOpenChat={(id) => go('chat', id)} onOpenJiraSettings={() => openSettings('Jira')} onOpenMachineSettings={source.kind === 'local' ? () => openSettings('Machines') : undefined} onOpenAccountSettings={() => openSettings('Account')} spotifyConnected={spotifyConnected} onOpenSpotifySettings={() => openSettings('Spotify')} panelOpen={panelOpen} onOpenPanel={away ? undefined : () => setPhonePanel(true)} onClosePanel={() => setPanelOpen(false)} layout={workspaceLayout} onChanged={refresh} onSwitchedSession={(nextId) => { if (nextId !== route.chatId && !chatMatches(current, nextId)) { if (current) shown.current = carrySwitchedChat(current, nextId); go('chat', nextId); } }} workspaceBridgeRef={workspaceBridgeRef} focusEventId={focusEventId} onFocused={() => setFocusEventId(null)}
          initialLaunch={initialLaunch && chatMatches(current, initialLaunch.chatId) ? initialLaunch : null}
          onInitialLaunchConsumed={consumeInitialLaunch}
          openPrRequest={prRequest && chatMatches(current, prRequest.chatId) ? prRequest.number : null} onPrOpened={() => setPrRequest(null)}
          openDiffRequest={diffRequest && chatMatches(current, diffRequest.chatId) ? diffRequest.seq : null} onDiffOpened={() => setDiffRequest(null)} />}
        {route.view === 'chat' && !current && (
          <main className="panel chat-missing">{away?.error ? <p role="alert">{away.error}</p> : outOfReach && !away ? outOfReach : chats === null || away || shouldHoldNotFound(route.chatId, initialLaunch) ? <div style={{ width: 'min(720px, 100%)', margin: '0 auto', alignSelf: 'flex-start', padding: 28 }}><LoadingState loading error={chats === null && !away ? chatsError : ''} what="your chats" onRetry={refresh} skeleton={<SkChat />} /></div> : deletedOpen ? (
            <EmptyState size="fill" title="This chat was deleted" action={<button type="button" className="btn primary" onClick={() => go('home')}>New chat</button>} />
          ) : (
            <EmptyState size="fill" title="This chat is not on this computer" reason="It may have been deleted, or the list is out of date. Refresh the list to look again."
              action={<div className="row">
                <button type="button" className="btn" onClick={refresh}>Refresh list</button>
                <button type="button" className="btn primary" onClick={goHome}>Back to Home</button>
              </div>} />
          )}</main>
        )}
        {route.view === 'compare' && route.chatId && route.chatId.split(',').length === 2 && <Compare source={source} ids={route.chatId.split(',') as [string, string]} chats={chats} onOpenChat={(id) => go('chat', id)} onChanged={refresh} onDone={() => go('home')} />}
        {route.view === 'tasks' && (
          <Tasks
            key={tasksProvider || 'saved'}
            source={source}
            projects={projectsRead === 'yes' ? projects : null}
            projectsFailed={projectsRead === 'failed'}
            chats={ownChats}
            initialProvider={tasksProvider || undefined}
            onOpenChat={(id) => { refresh(); go('chat', id); }}
            onOpenSettings={(section) => openSettings(section as Parameters<typeof openSettings>[0])}
            onNotice={setToast}
          />
        )}
        {route.view === 'pulls' && <PullRequests source={source} onOpenChat={(id) => go('chat', id)} onOpenTab={(chatId, number) => { setPrRequest({ chatId, number }); go('chat', chatId); }} onStart={startOnPull} onOpenSettings={openSettings} />}
        {route.view === 'hosts' && (
          <MobileHosts
            source={source}
            hosts={source.connection?.hosts || []}
            activeHostId={source.connection?.desktopId || ''}
            linkState={source.connection?.state || 'ready'}
            remoteToggle={remoteToggle}
            onSelectHost={(id) => source.connection?.selectHost?.(id)}
            onOpenDevicesSettings={() => { setSettingsInitial('Devices and phone'); setSettingsOpen(true); }}
            onRemoteToggleUpdated={setRemoteToggle}
          />
        )}
        {route.view === 'insights' && <Insights source={source} limits={limits} limitsError={(linkTone(link) !== 'pending' && limitsError) || undefined} onRetryLimits={refresh} onOpenLimitsSettings={source.kind === 'local' ? () => openSettings('Agents') : undefined} />}
        {route.view === 'automations' && <Automations source={source} />}
        {route.view === 'jake' && <Jake source={source} bar={jakeBar} onOpenChat={(id) => go('chat', id)} onOpenSettings={() => openSettings('Jake')} />}
        {route.view === 'running' && <Running source={source} onOpenChat={(id) => go('chat', id)} />}
        {route.view === 'browser' && !browserHere(source) && (
          <main className="panel page"><EmptyState size="fill" title="The browser is on your computer" reason="Open Noyce there to use it. Links you tap here open in this device's own browser." /></main>
        )}
        {route.view === 'browser' && browserHere(source) && (
          <main className="browser-standalone-wrap">
            <BrowserPane
              key={activeProfileId}
              standalone
              paneId="standalone"
              initialUrl=""
              source={source}
              profileId={activeProfileId}
              profileName={profiles.find((p) => p.id === activeProfileId)?.name}
              profileColor={profiles.find((p) => p.id === activeProfileId)?.color}
              onClose={goHome}
              layoutControl={null}
              onToast={setToast}
            />
          </main>
        )}
        </ViewBoundary>
        {activityOpen && (
          <>
            <Resizer width={activityWidth} onChange={setActivityWidth} side="right" label="Resize activity" className="activity-resizer" />
            <div className="activity-shell" style={{ '--activity-width': activityWidth + 'px' } as CSSProperties}>
              <ActivityPane
                source={source}
                onOpenChat={(id) => { if (phone()) setActivityOpen(false); go('chat', id); }}
                onOpenDiff={(id) => { if (phone()) setActivityOpen(false); setDiffRequest({ chatId: id, seq: Date.now() }); go('chat', id); }}
                onClose={() => setActivityOpen(false)}
                onChanged={refreshActivityCount}
              />
            </div>
          </>
        )}
      </div>
      <AgentBrowsers source={source} chats={chats} activeChat={route.view === 'chat' ? route.chatId || null : null} jobs={browserJobs} />
      <StatusBar source={source} spotify={spotify} limits={limits} origin={openChatOrigin} onOpenInsights={() => { setSettingsOpen(false); go('insights'); }} onReport={() => openSettings('Report a problem')}
        extra={link === 'ready' ? <BrowserUseChip jobs={browserJobs} chats={chats} activeChat={route.chatId} onOpen={(id) => go('chat', id)} /> : null} />

      {/* Inside a chat the phone gives the tabs' height to the conversation; Home brings them back. */}
      <nav className="tabs" aria-label="Main" data-in-chat={route.view === 'chat' && !sidebarOpen && !settingsOpen ? 'true' : undefined}>
        <button type="button" className="tab" aria-current={tab === 'home' ? 'page' : undefined} onClick={() => { setSettingsOpen(false); setPanelOpen(false); setActivityOpen(false); setSidebarOpen(true); }}><Icon name="home" size={21} />Home</button>
        <button type="button" className="tab" aria-description={jake.state?.line} aria-current={tab === 'jake' ? 'page' : undefined} onClick={() => { setSettingsOpen(false); go('jake'); }}><span className="jake-spot" data-waits={jake.state?.mood === 'waiting' || undefined}><JakeFace mood={jakeMood} outfit={outfitOf(jake.state)} size={21} close /></span>Jake{jake.state?.mood === 'waiting' && <span className="sr-only">, needs you</span>}</button>
        <button type="button" className="tab" aria-current={tab === 'tasks' ? 'page' : undefined} onClick={() => { setSettingsOpen(false); setSidebarOpen(false); setPanelOpen(false); setActivityOpen(false); go('tasks'); }}><Icon name="issue" size={21} />Tasks</button>
        <button type="button" className="tab" aria-current={tab === 'settings' ? 'page' : undefined} onClick={() => { setSidebarOpen(false); setPanelOpen(false); setActivityOpen(false); setSettingsOpen(true); }}><Icon name="settings" size={21} />Settings</button>
      </nav>
      {settingsOpen && <Settings source={source} onClose={closeSettings} initial={settingsInitial} onOpenJake={() => { closeSettings(); go('jake'); }} onOpenInsights={() => { closeSettings(); go('insights'); }} onOpenJira={() => { closeSettings(); setTasksProvider('jira'); go('tasks'); }} onSwitchComputer={switchComputer} onLaunched={(id) => { closeSettings(); refresh(); setLaunchedAt(Date.now()); go('chat', id); }} />}
      <ProjectTrustHost source={source} chats={chats} />
      <InstallHost source={source} />
      {setupBackend && setup.open && !settingsOpen && (
        <SetupWizard backend={setupBackend} source={source} state={setup.state ?? freshSetupState()} onChange={setup.update} saveError={setup.saveError}
          onClose={() => setSetupOpen(false)}
          onMeetJake={() => { setSetupOpen(false); go('jake'); }}
          onOpenSettings={(section) => { setSetupOpen(false); setSetupPaused(true); openSettings(section); }}
          onFinish={({ agent: picked, project }) => {
            setSetupOpen(false);
            // A real first chat: the message box, in the chosen project, with the chosen agent. Nothing is sent.
            if (picked) setAgent(picked);
            // The listed project brings where it lives, so the new chat runs there too.
            if (project) setStartIn(projectHere(projects, project.folder) ?? { id: project.folder, name: project.name, folder: project.folder, archived: false });
            go('home');
            if (picked) focusWhenShown('composer-input');
          }} />
      )}
      {workerAlert && (
        <div className="toast toast-corner" role="alert" aria-label={`Worker ${workerAlert.label} needs attention`}>
          <button
            type="button"
            className="toast-corner-body"
            onClick={() => {
              const target = workerAlert.sessionId;
              setWorkerAlert(null);
              go('chat', target);
            }}
          >
            <span className="dot waiting" aria-hidden="true" />
            <span className="toast-corner-text">
              <strong>{workerAlert.label}</strong>
              <span className="toast-corner-reason">{workerAlert.reason}</span>
            </span>
          </button>
          <button
            type="button"
            className="icon-btn toast-corner-close"
            aria-label="Dismiss worker alert"
            onClick={() => setWorkerAlert(null)}
          >
            <Icon name="close" size={14} />
          </button>
        </div>
      )}
      <Toast of={notice} />
      {source.connection?.selectHost && <SwitchComputer connection={source.connection} onSwitch={switchComputer} />}
      <LinkMenu />
    </div>
  );
}
