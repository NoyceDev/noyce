// The app frame shared by desktop, web and phone. Navigation lives in the URL hash so
// Back/Forward and reloads keep your place.
import { sidebarChatHits } from './message-search';
import { Select, SelectOption } from '../ui/Select';
import { getNotificationPermission, requestNotificationPermission, triggerServerPushTest } from '../../lib/notifications';
import { type CSSProperties, useCallback, useEffect, useRef, useState } from 'react';
import type { Approval, Chat as ChatItem, Project, ProviderLimits, Source, Today } from '../data/source';
import { money, compact, ago, reason } from '../ui/format';
import { Icon, Mark } from '../ui/Icon';
import { LoadingState, SkChat } from '../ui/Skeleton';
import { Search, type WorkspaceBridge } from './Search';
import { shortcutAction, type PaletteMode } from './quick-open';
import { useRefreshOnReturn } from '../ui/live';
import { applyAccent, readAccent, syncNativeBars } from '../../lib/theme';
import { Resizer, useStoredWidth } from '../ui/Resizer';
import { Home } from '../screens/Home';
import { Chat } from '../screens/Chat';
import { Settings, type SettingsSection } from '../screens/Settings';
import { desktopAccountState, onDesktopAccountChanged, shouldShowSignedOutBanner, type DesktopAccountSession, type DesktopAccountState } from '../ui/account-status';
import { Compare } from '../screens/Compare';
import { Insights } from '../screens/Insights';
import { Automations } from '../screens/Automations';
import { Sidebar } from './Sidebar';
import { conflictIndex, entriesOf, type ConflictEntry } from '../ui/conflicts';
import { ActivityPane } from './ActivityPane';
import { JiraPicker } from './JiraPicker';
import { ChatActions } from '../ui/ChatActions';
import { hostSwitchRows } from '../data/host-selection';
import { useWorkspaceLayout } from '../ui/WorkspaceLayout';
import { useDismissMenus } from '../ui/dismiss';

type Route = { view: 'home' | 'chat' | 'insights' | 'automations' | 'compare'; chatId: string | null };

/** Links from the tray, notifications and the old console still land in the right place. */
function legacy(): { route?: string; settings?: boolean; folder?: string } {
  const raw = window.location.hash.replace(/^#/, '');
  if (raw.startsWith('/')) return {};
  const [name, query] = raw.split('?');
  if (name === 'usage' || name === 'limits' || name === 'projects') return { route: '#/insights' };
  if (name === 'settings' || name.startsWith('settings-') || name === 'auth') return { route: '#/home', settings: true };
  if (name === 'sessions' || name === 'chat' || name === 'overview') {
    const folder = new URLSearchParams(query || '').get('folder') || undefined;
    return { route: '#/home', folder };
  }
  return {};
}

function readRoute(): Route {
  const hash = window.location.hash.replace(/^#\/?/, '');
  const [view, id] = hash.split('/');
  if (view === 'chat' && id) return { view: 'chat', chatId: decodeURIComponent(id) };
  if (view === 'compare' && id) return { view: 'compare', chatId: decodeURIComponent(id) };
  if (view === 'insights' || view === 'automations') return { view, chatId: null };
  return { view: 'home', chatId: null };
}

function hashGo(view: string, id?: string) {
  window.location.hash = id ? `#/${view}/${encodeURIComponent(id)}` : `#/${view}`;
}

/** Approvals waiting in any chat, answerable from any screen. Never approves anything by itself. */
function ApprovalBar({ source, chats, activeChat, onOpen }: { source: Source; chats: ChatItem[] | null; activeChat: string | null; onOpen: (id: string) => void }) {
  const [pending, setPending] = useState<Approval[]>([]);
  const [failed, setFailed] = useState('');
  const [pollError, setPollError] = useState('');
  useEffect(() => {
    let live = true;
    let misses = 0;
    const load = () => source.approvals().then((all) => { misses = 0; if (live) { setPending(all); setPollError(''); } })
      .catch((e: Error) => { misses += 1; if (live && misses >= 2) setPollError(e?.message || 'the connection did not answer'); });
    load();
    const timer = window.setInterval(load, 4000);
    return () => { live = false; window.clearInterval(timer); };
  }, [source]);
  // The chat you are looking at already shows its own approvals.
  const visible = pending.filter((a) => a.chatId !== activeChat && !chats?.some((chat) => chat.id === activeChat && chat.hostedId === a.chatId));
  const shown = visible.slice(0, 3);
  const hidden = visible.slice(3);
  if (!shown.length && !pollError) return null;
  const decide = (a: Approval, allow: boolean) => {
    setFailed('');
    source.decide(a.id, allow, false).then(() => setPending((p) => p.filter((x) => x.id !== a.id)))
      .catch((e: Error) => setFailed(`Could not ${allow ? 'allow' : 'deny'} that request: ${reason(e, 'the computer did not answer')}. It is still waiting; open the chat to answer it there.`));
  };
  return (
    <section className="approval-bar" aria-label="Waiting for you">
      {shown.map((a) => {
        const chat = chats?.find((c) => c.id === a.chatId || c.hostedId === a.chatId);
        return (
          <div key={a.id} className="approval-row" role="group" aria-label={`Approval for ${chat?.title || 'a chat'}`}>
            <div className="grow">
              <b>{chat?.title || 'A chat'} needs you</b>
              <div className="set-desc ellipsis" title={a.summary}>{a.summary}</div>
            </div>
            <button type="button" className="btn" onClick={() => onOpen(a.chatId)}>Open</button>
            <button type="button" className="btn" onClick={() => decide(a, false)}>Deny</button>
            <button type="button" className="btn primary" onClick={() => decide(a, true)}>Allow once</button>
          </div>
        );
      })}
      {hidden.length > 0 && <button type="button" className="btn" onClick={() => onOpen(hidden[0].chatId)}>{hidden.length} more waiting</button>}
      {pollError && <p className="error small" role="alert">Could not check approvals: {pollError}. Retrying.</p>}
      {failed && <p className="error small" role="alert">{failed}</p>}
    </section>
  );
}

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

const LINK_TEXT: Record<string, string> = {
  finding: 'Finding your desktop...',
  approving: 'Waiting for your desktop to accept this device. Keep Noyce open on it.',
  connecting: 'Connecting to your desktop...',
  offline: 'Your desktop is offline. Showing the last numbers it shared.',
  'no-desktop': 'No desktop is shared with this account yet. On your desktop, open Settings, Devices and phone.',
};

/**
 * `embedded` keeps navigation in memory instead of the page URL, for the live demo on the
 * website's landing page.
 */
export function App({ source, embedded = false }: { source: Source; embedded?: boolean }) {
  useDismissMenus();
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
  const [route, setRoute] = useState<Route>(() => (embedded ? { view: 'home', chatId: null } : readRoute()));
  const go = (view: string, id?: string) => {
    if (phone()) setSidebarOpen(false);
    if (embedded) setRoute({ view: view as Route['view'], chatId: id ?? null });
    else hashGo(view, id);
  };
  const [chats, setChats] = useState<ChatItem[] | null>(null);
  // Predicted merge conflicts between worktrees, shown as a badge on the chats involved.
  const [conflicts, setConflicts] = useState<Map<string, ConflictEntry>>(new Map());
  useEffect(() => {
    let live = true;
    const poll = () => {
      if (document.visibilityState !== 'visible') return;
      source.command({ type: 'conflicts' }, 'conflicts', 15000)
        .then((r) => { if (live) setConflicts(conflictIndex(entriesOf(r))); })
        .catch(() => undefined);
    };
    poll();
    const timer = window.setInterval(poll, 30000);
    return () => { live = false; window.clearInterval(timer); };
  }, [source]);
  const [limits, setLimits] = useState<ProviderLimits[] | null>(null);
  const [limitsError, setLimitsError] = useState('');
  const [today, setToday] = useState<Today | null>(null);
  const [name, setName] = useState<string | null>(null);
  const [agent, setAgent] = useState('claude-code');
  const [sidebarWidth, setSidebarWidth] = useStoredWidth('noyce-app-sidebar', 300, 220, 460);
  const [activityWidth, setActivityWidth] = useStoredWidth('noyce-app-activity', 340, 260, 520);
  const [activityOpen, setActivityOpen] = useState(false);
  // On a phone the sidebar and overview are full-screen sheets, closed until asked for.
  const phone = () => typeof matchMedia === 'function' && matchMedia('(max-width: 760px)').matches;
  const [sidebarOpen, setSidebarOpen] = useState(() => {
    if (phone()) return false;
    try { return localStorage.getItem('noyce-app-sidebar-open') !== 'closed'; } catch { return true; }
  });
  useEffect(() => {
    if (phone()) return;
    try { localStorage.setItem('noyce-app-sidebar-open', sidebarOpen ? 'open' : 'closed'); } catch { /* storage unavailable */ }
  }, [sidebarOpen]);
  const sidebarToggleRef = useRef<HTMLButtonElement>(null);
  const sidebarShellRef = useRef<HTMLDivElement>(null);
  const toggleSidebar = () => {
    setSidebarOpen((open) => {
      const next = !open;
      if (!next && sidebarShellRef.current?.querySelector('.sidebar-tree-wrap')?.contains(document.activeElement)) {
        window.requestAnimationFrame(() => sidebarToggleRef.current?.focus());
      }
      return next;
    });
  };
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [jiraPickerOpen, setJiraPickerOpen] = useState(false);
  const [settingsInitial, setSettingsInitial] = useState<SettingsSection | undefined>(undefined);
  const openSettings = useCallback((section?: SettingsSection) => {
    setSettingsInitial(section);
    setSettingsOpen(true);
  }, []);
  const closeSettings = useCallback(() => {
    setSettingsOpen(false);
    setSettingsInitial(undefined);
  }, []);
  const [desktopAccount, setDesktopAccount] = useState<DesktopAccountState>(() => desktopAccountState(null));
  const refreshDesktopAccount = useCallback(() => {
    if (source.kind !== 'local' || !source.desktop) return;
    source.desktop.get<DesktopAccountSession>('auth/session')
      .then((session) => setDesktopAccount(desktopAccountState(session)))
      .catch((e: unknown) => setDesktopAccount(desktopAccountState(null, e instanceof Error ? e.message : 'Could not check account status')));
  }, [source]);
  useEffect(() => {
    if (source.kind !== 'local' || !source.desktop) return;
    refreshDesktopAccount();
    return onDesktopAccountChanged(refreshDesktopAccount);
  }, [source, refreshDesktopAccount]);
  const [searchMode, setSearchMode] = useState<PaletteMode | null>(null);
  const [focusEventId, setFocusEventId] = useState<string | null>(null);
  const workspaceBridgeRef = useRef<WorkspaceBridge | null>(null);
  // A chosen accent is derived for the current light, dark or high-contrast theme.
  useEffect(() => { applyAccent(readAccent()); }, []);
  // The phone's status and navigation bars take the colors at the top and bottom of what is on screen.
  useEffect(() => { syncNativeBars(); }, [route.view, route.chatId, settingsOpen, sidebarOpen, link]);
  // Panes fade under their top edge only once scrolled (see .is-scrolled in app.css).
  useEffect(() => {
    const onScroll = (e: Event) => { const el = e.target; if (el instanceof HTMLElement) el.classList.toggle('is-scrolled', el.scrollTop > 2); };
    document.addEventListener('scroll', onScroll, true);
    return () => document.removeEventListener('scroll', onScroll, true);
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const next = shortcutAction(e);
      if (next) {
        e.preventDefault();
        setSearchMode(next);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, []);
  const [projects, setProjects] = useState<Project[]>([]);
  const [startIn, setStartIn] = useState<Project | null>(null);
  // Translate an old-style link once, then keep the URL in the new form.
  useEffect(() => {
    if (embedded) return;
    const apply = () => {
      const old = legacy();
      if (old.settings) setSettingsOpen(true);
      if (old.folder) setStartIn({ id: old.folder, name: old.folder.split(/[\\/]/).filter(Boolean).pop() || old.folder, folder: old.folder, archived: false });
      if (old.route) window.history.replaceState(null, '', `${window.location.pathname}${window.location.search}${old.route}`);
      if (old.route) setRoute(readRoute());
    };
    apply();
    window.addEventListener('hashchange', apply);
    return () => window.removeEventListener('hashchange', apply);
  }, [embedded]);
  const [toast, setToast] = useState('');
  // Any navigation closes the phone sidebar sheet.
  useEffect(() => { if (phone()) setSidebarOpen(false); }, [route.view, route.chatId]);
  const [panelOpen, setPanelOpen] = useState(() => {
    if (phone()) return false;
    try { return localStorage.getItem('noyce-app-panel') !== 'closed'; } catch { return true; }
  });
  useEffect(() => {
    try { localStorage.setItem('noyce-app-panel', panelOpen ? 'open' : 'closed'); } catch { /* storage unavailable */ }
  }, [panelOpen]);

  const searchContent = useCallback(async (query: string) => {
    const reply = await source.command({ type: 'search', query }, 'search', 15000);
    const hits = (reply.hits as { chat_id: string; snippet: string }[]) || [];
    return sidebarChatHits(hits);
  }, [source]);
  const refresh = useCallback(() => {
    if (link === 'signed-out') return;
    source.chats().then(setChats).catch(() => setChats((c) => c ?? []));
    source.limits().then((l) => { setLimits(l); setLimitsError(''); }).catch((e: Error) => { setLimitsError(e.message || 'no answer'); setLimits((l) => l ?? []); });
    source.today().then(setToday).catch(() => undefined);
    source.projects().then(setProjects).catch(() => undefined);
    refreshDesktopAccount();
  }, [source, link, refreshDesktopAccount]);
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
  useEffect(() => {
    if (!launchedAt) return;
    const timer = window.setInterval(() => { if (Date.now() - launchedAt > 60000) window.clearInterval(timer); else refresh(); }, 2000);
    return () => window.clearInterval(timer);
  }, [launchedAt, refresh]);

  useRefreshOnReturn(refresh);
  useEffect(() => {
    refresh();
    source.userName().then(setName).catch(() => undefined);
    const timer = window.setInterval(refresh, 15000);
    const onHash = () => { if (!embedded) setRoute(readRoute()); };
    window.addEventListener('hashchange', onHash);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('hashchange', onHash);
    };
  }, [refresh, source, embedded]);

  // A subagent opens like any chat; it is found inside its parent.
  const found = route.chatId ? (chats || []).flatMap((c) => [c, ...c.subagents]).find((c) => c.id === route.chatId || c.hostedId === route.chatId) : null;
  // A list read over a wobbly connection can briefly leave out the open chat; keep showing it
  // rather than blanking the screen. A chat that is really gone disappears on the next good read.
  const shown = useRef<{ route: string; chat: ChatItem; misses: number } | null>(null);
  const seenList = useRef<ChatItem[] | null>(null);
  if (found && route.chatId) shown.current = { route: route.chatId, chat: found, misses: 0 };
  else if (shown.current && chats !== seenList.current) shown.current = { ...shown.current, misses: shown.current.misses + 1 };
  seenList.current = chats;
  const kept = shown.current && shown.current.route === route.chatId && shown.current.misses < 2 ? shown.current.chat : null;
  const current = found || kept;
  const workspaceLayout = useWorkspaceLayout(current?.workspace || current?.id || '');

  if (link === 'signed-out') {
    return (
      <div className="app signin-screen">
        <Mark size={48} />
        <h1>Sign in to reach your desktop</h1>
        <p className="set-desc">Use the same account you signed in with on your computer.</p>
        <a className="btn primary lg" href="/auth">Sign in</a>
      </div>
    );
  }

  const switchRows = hostSwitchRows(hostSnap.hosts, hostSnap.id, link);
  const chatChanged = async (id: string, action: string) => {
    if ((action === 'delete' || action === 'archive') && current?.id === id) go('home');
    await refresh();
  };
  return (
    <div className="app">
      {/* On a phone with a chat open the bar keeps the sidebar, the title, the overview and one
          overflow menu; search and the computer move into that menu (see .titlebar[data-chat]). */}
      <header className="titlebar" data-chat={Boolean(current && route.view === 'chat')}>
        <Mark />
        <button type="button" ref={sidebarToggleRef} className="icon-btn sidebar-toggle" style={{ marginLeft: 12 }} aria-label={sidebarOpen ? 'Hide sidebar' : 'Show sidebar'} aria-expanded={sidebarOpen} aria-controls="app-sidebar-shell" aria-pressed={sidebarOpen} onClick={toggleSidebar}><Icon name="sidebar" size={18} /></button>
        <button type="button" className="icon-btn history-button" aria-label="Back" onClick={() => (embedded ? go('home') : window.history.back())}><Icon name="back" size={18} /></button>
        {!embedded && <button type="button" className="icon-btn history-button" aria-label="Forward" onClick={() => window.history.forward()}><Icon name="forward" size={18} /></button>}
        <button type="button" className="icon-btn bar-secondary" aria-label="Search" aria-keyshortcuts="Control+K Control+P" title="Quick open (Ctrl+P / Ctrl+K)" onClick={() => setSearchMode('search')}><Icon name="search" size={18} /></button>
        {current && <div className="crumb"><span>{current.project}</span><span aria-hidden="true">/</span><b>{current.title}</b></div>}
        {current && route.view === 'chat' && <ChatActions key={current.id} chat={current} source={source} onChanged={chatChanged} phoneItems={(close) => <>
          <button type="button" className="menu-item" onClick={() => { close(); setSearchMode('search'); }}><Icon name="search" size={16} /><span className="grow">Search</span></button>
          {source.connection && (switchRows.length && source.connection.selectHost ? <div role="group" aria-label="Computer">
            <div className="label">Computer</div>
            {switchRows.map((h) => <button key={h.id} type="button" className="menu-item" aria-current={h.current || undefined} disabled={h.disabled}
              onClick={() => { close(); if (!h.current) { source.connection?.selectHost?.(h.id); refresh(); } }}>
              <span className={`host-dot ${h.current ? (link === 'ready' ? 'online' : 'offline') : h.status === 'Online' ? 'online' : 'offline'}`} aria-hidden="true" />
              <span className="grow ellipsis">{h.name}</span><span className="sub">{h.status}</span>
              {h.current && <Icon name="check" size={16} />}
            </button>)}
          </div> : <button type="button" className="menu-item" onClick={() => { close(); setSettingsOpen(true); }}>
            <span className={`host-dot ${link === 'ready' ? 'online' : 'offline'}`} aria-hidden="true" />
            <span className="grow ellipsis">{hostSnap.name || 'No computer'}</span><span className="sub">{link === 'ready' ? 'Connected' : 'Offline'}</span>
          </button>)}
        </>} />}
        <span className="spacer" />
        {source.connection && (
          <div className="host-pill bar-secondary" data-testid="active-host-pill" data-state={link}>
            <span className={`host-dot ${link === 'ready' ? 'online' : 'offline'}`} aria-hidden="true" />
            {hostSnap.hosts.length > 1 && source.connection.selectHost ? (
              <Select
                className="host-select"
                aria-label="Active host"
                value={hostSnap.id}
                onValueChange={(nextValue) => { source.connection?.selectHost?.(nextValue); refresh(); }}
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
        {today && <span className="today">Today {money(today.costUsd, today.basis)} · {compact(today.tokens)} tokens</span>}
        <span id="titlebar-workspace-actions" className="titlebar-workspace-actions" />
        <button
          type="button"
          className="icon-btn"
          data-testid="activity-toggle"
          aria-label={activityOpen ? 'Hide activity' : 'Show activity'}
          title={activityOpen ? 'Hide activity' : 'Show activity'}
          aria-pressed={activityOpen}
          onClick={() => setActivityOpen((v) => !v)}
        >
          <Icon name="activity" size={18} />
        </button>
        {route.view === 'chat' && current && (
          <button type="button" className="icon-btn" aria-label={panelOpen ? 'Hide overview' : 'Show overview'} aria-pressed={panelOpen} onClick={() => setPanelOpen((v) => !v)}><Icon name={`overview-${workspaceLayout.edge}`} size={18} /></button>
        )}
      </header>

      {searchMode && (
        <Search
          mode={searchMode}
          chats={(chats || []).filter((c) => !c.archived).flatMap((c) => [c, ...c.subagents])}
          projects={projects}
          workspace={route.view === 'chat' ? workspaceBridgeRef.current : null}
          onSearchMessages={source.searchMessages ? (q, f) => source.searchMessages!(q, f) : undefined}
          commands={[
            { id: 'nav-home', title: 'New chat', detail: 'Navigation', action: () => go('home') },
            { id: 'nav-insights', title: 'Insights', detail: 'Navigation', action: () => go('insights') },
            { id: 'nav-automations', title: 'Automations', detail: 'Navigation', action: () => go('automations') },
            { id: 'nav-settings', title: 'Settings', detail: 'Navigation', action: () => setSettingsOpen(true) },
            { id: 'nav-sidebar', title: sidebarOpen ? 'Hide sidebar' : 'Show sidebar', detail: 'Navigation', action: toggleSidebar },
            { id: 'nav-activity', title: activityOpen ? 'Hide activity' : 'Show activity', detail: 'Layout', action: () => setActivityOpen((open) => !open) },
            ...(current ? [{
              id: 'nav-overview',
              title: panelOpen ? 'Hide overview' : 'Show overview',
              detail: 'Layout',
              action: () => setPanelOpen((open) => !open),
            }] : []),
          ]}
          onOpen={(id, eventId) => { setFocusEventId(eventId ?? null); go('chat', id); }}
          onOpenProject={(p) => { setStartIn(p); go('home'); }}
          onClose={() => setSearchMode(null)}
        />
      )}
      {link === 'ready' && source.connection && <NotifyPrompt />}
      {shouldShowSignedOutBanner(source.kind, desktopAccount) && (
        <section className="notice account-banner" role="status" aria-label="Account status">
          <div className="grow">
            <b>This desktop is signed out</b>
            <div className="set-desc">Phone Remote needs an account. Signing in turns nothing on by itself: choose what to share in Settings afterwards.</div>
            <div className="set-desc-short">Phone Remote needs an account</div>
          </div>
          <button type="button" className="btn primary" onClick={() => openSettings('Account')}>Sign in</button>
        </section>
      )}
      {source.kind === 'local' && desktopAccount.status === 'error' && (
        <section className="notice account-banner" role="status" aria-label="Account status">
          <div className="grow">
            <b>Could not read your account status</b>
            <div className="set-desc">The desktop did not answer ({desktopAccount.error}), so Phone Remote may be paused. Retry, or check Settings, Diagnostics.</div>
          </div>
          <button type="button" className="btn primary" onClick={refreshDesktopAccount}>Retry</button>
        </section>
      )}
      {link === 'ready' && <ApprovalBar source={source} chats={chats} activeChat={route.chatId} onOpen={(id) => go('chat', id)} />}
      {link !== 'ready' && LINK_TEXT[link] && (
        <div className="link-bar" role="status">
          <span className="grow">{link === 'offline' && source.connection?.reason ? `Showing the last numbers it shared. ${source.connection.reason}` : LINK_TEXT[link]}{(() => { const at = source.dataAsOf?.(); const rel = at ? ago(at) : ''; return rel ? (rel === 'now' ? ' Last updated just now.' : ` Last updated ${rel} ago.`) : ''; })()}</span>
          {source.connection?.reconnect && <button type="button" className="btn" onClick={() => source.connection!.reconnect!()}>Reconnect</button>}
        </div>
      )}
      <div className="body" data-sidebar-open={sidebarOpen}>
        <div id="app-sidebar-shell" ref={sidebarShellRef} className="sidebar-shell" data-collapsed={!sidebarOpen}
          style={{ '--sidebar-width': sidebarWidth + 'px' } as CSSProperties}>
          <Sidebar conflicts={conflicts} source={source} onChanged={chatChanged} chats={chats} projects={projects} searchContent={searchContent} width={sidebarWidth}
            onNewChatIn={(p) => { setStartIn(p); go('home'); }}
            onArchive={(p, archived) => source.archiveProject(p.id, archived).then(refresh).then(() => setToast(archived ? `${p.name} archived. Its usage still counts in Insights.` : `${p.name} restored.`)).catch((e: Error) => setToast(e.message))}
            onDeleteChats={(list) => Promise.all(list.map((c) => source.deleteChat(c.id))).then(refresh).then(() => setToast(`${list.length} ${list.length === 1 ? 'chat' : 'chats'} deleted. Usage totals are unchanged.`)).catch((e: Error) => setToast(e.message))} view={route.view} chatId={route.chatId} onNavigate={(v) => go(v)} onOpenChat={(id) => { setFocusEventId(null); go('chat', id); }} onSettings={() => openSettings()} onOpenJira={() => setJiraPickerOpen(true)} />
        </div>
        {sidebarOpen && <Resizer width={sidebarWidth} onChange={setSidebarWidth} side="left" label="Resize sidebar" />}
        {route.view === 'home' && (
          <Home key={startIn?.folder || 'home'} startIn={startIn} source={source} name={name} chats={chats?.filter((chat) => !chat.archived) ?? null} limits={limits} agent={agent} onAgent={setAgent} onOpenChat={(id) => go('chat', id)} onLaunched={(id) => { refresh(); setLaunchedAt(Date.now()); go('chat', id); }} onCompare={(a, b) => { refresh(); setLaunchedAt(Date.now()); go('compare', `${a},${b}`); }} />
        )}
        {route.view === 'chat' && current && <Chat key={route.chatId || current.id} source={source} chat={current} limits={limits} onOpenChat={(id) => go('chat', id)} panelOpen={panelOpen} onOpenPanel={() => setPanelOpen(true)} onClosePanel={() => setPanelOpen(false)} layout={workspaceLayout} onChanged={refresh} workspaceBridgeRef={workspaceBridgeRef} focusEventId={focusEventId} onFocused={() => setFocusEventId(null)} />}
        {route.view === 'chat' && !current && (
          <main className="panel empty" style={{ flex: 1 }}>{chats === null ? <div style={{ width: 'min(720px, 100%)', margin: '0 auto', alignSelf: 'flex-start', padding: 28 }}><LoadingState loading what="the conversation" skeleton={<SkChat />} /></div> : 'This chat is not on this computer.'}</main>
        )}
        {route.view === 'compare' && route.chatId && route.chatId.split(',').length === 2 && <Compare source={source} ids={route.chatId.split(',') as [string, string]} chats={chats} onOpenChat={(id) => go('chat', id)} onChanged={refresh} onDone={() => go('home')} />}
        {route.view === 'insights' && <Insights source={source} limits={limits} limitsError={limitsError || undefined} onRetryLimits={refresh} />}
        {route.view === 'automations' && <Automations source={source} />}
        {activityOpen && (
          <>
            <Resizer width={activityWidth} onChange={setActivityWidth} side="right" label="Resize activity" />
            <div className="activity-shell" style={{ '--activity-width': activityWidth + 'px' } as CSSProperties}>
              <ActivityPane
                source={source}
                onOpenChat={(id) => { if (phone()) setActivityOpen(false); go('chat', id); }}
                onOpenDiff={(id) => { if (phone()) setActivityOpen(false); setPanelOpen(true); go('chat', id); }}
                onClose={() => setActivityOpen(false)}
              />
            </div>
          </>
        )}
      </div>

      <nav className="tabs" aria-label="Main">
        <button type="button" className="tab" aria-current={route.view === 'home' && !sidebarOpen && !settingsOpen ? 'page' : undefined} onClick={() => { setSettingsOpen(false); go('home'); }}><Icon name="home" size={21} />Home</button>
        <button type="button" className="tab" aria-current={(route.view === 'chat' || sidebarOpen) && !settingsOpen ? 'page' : undefined} onClick={() => { setSettingsOpen(false); setSidebarOpen(true); }}><Icon name="chats" size={21} />Chats</button>
        <button type="button" className="tab" aria-current={route.view === 'insights' && !sidebarOpen && !settingsOpen ? 'page' : undefined} onClick={() => { setSettingsOpen(false); go('insights'); }}><Icon name="insights" size={21} />Insights</button>
        <button type="button" className="tab" aria-current={settingsOpen ? 'page' : undefined} onClick={() => { setSidebarOpen(false); setSettingsOpen(true); }}><Icon name="settings" size={21} />Settings</button>
      </nav>
      {settingsOpen && <Settings source={source} onClose={closeSettings} initial={settingsInitial} onOpenJira={() => { closeSettings(); setJiraPickerOpen(true); }} onLaunched={(id) => { closeSettings(); refresh(); setLaunchedAt(Date.now()); go('chat', id); }} />}
      {jiraPickerOpen && source.desktop && (
        <JiraPicker
          source={source}
          projects={projects}
          onClose={() => setJiraPickerOpen(false)}
          onOpenSettings={() => openSettings('Jira')}
          onNotice={setToast}
          onStartedChat={(id) => { refresh(); setLaunchedAt(Date.now()); go('chat', id); }}
        />
      )}
      {toast && <div className="toast" role="status" onAnimationEnd={() => setToast('')}>{toast}</div>}
    </div>
  );
}
