import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { Chat, Source } from '../data/source';
import { useChatCopies } from './ChatCopies';
import {
  AGENT_GRACE_MS, allowedBrowserUrl, bookmarkFor, browserAddress, browserViewBounds, classifyBrowserError,
  aboveNotices, clearCutoff, dedupeRecentSites, downloadStatus, groupHistory, moveBrowserTab, paneCovered,
  reorderBrowserTab, restoreBrowserTabs, shouldKeepAgentToast, siteLabel, suggestAddresses,
} from './browser-tabs.mjs';
import { Icon } from './Icon';
import { useViewportMenu } from './use-viewport-menu';
import { usePopoverFocus } from './popover-focus';
import { onMenuKey } from './roving';
import { RUN_SHORTCUT, shortcutFor } from './shortcuts';
import { createPortal } from 'react-dom';
import { EmptyState } from './Primitives';
import { LoadError, SkRows, SlowNotice, useSlowLoading } from './Skeleton';
import { AnnotateBar, AnnotateButton, AnnotateTray, useAnnotate, type AnnotateBridge, type AnnotateState } from './AnnotateTray';
import { revealActiveTab } from './tabStrip';

type Bounds = { x: number; y: number; width: number; height: number; radius?: number };
type Tab = { id: string; url: string };
type BrowserEvent =
  | { kind: 'tab'; url: string }
  | { kind: 'find' }
  | { kind: 'notice'; message: string; tone?: 'info' }
  | { kind: 'palette'; mode: 'quick-open' | 'commands' | 'search' }
  | { kind: 'annotate' }
  | { kind: 'shortcut'; action: 'new-tab' | 'close-tab' | 'focus-address' };
type Navigation = {
  url: string; loading: boolean; canGoBack: boolean; canGoForward: boolean; error?: string;
  errorCode?: string; errorCategory?: string; failedUrl?: string; loadProgress?: number;
  title?: string; favicon?: string; zoom?: number; find?: { query: string; matches: number; active: number }; events?: BrowserEvent[];
  annotate?: AnnotateState;
};
type Visit = { id: string; url: string; title: string; favicon: string; time: number };
type Bookmark = { url: string; title: string; favicon: string; time: number };
/** A local port. `project` names the Noyce project whose chat or terminal started it; `other` marks a listener Noyce did not start, which may not be a web page. */
type LocalServer = { port: number; url: string; process?: string | null; project?: string; other?: boolean };
type Download = { id: string; name: string; path: string; received: number; total: number; state: string; time: number };
type TabInfo = { title: string; favicon: string; loading?: boolean };
type Library = (request: Record<string, unknown>) => Promise<Record<string, unknown>>;
type Tools = {
  history: () => void; downloads: () => void; clear: () => void; bar: boolean; toggleBar: () => void; activeDownloads: number;
};

const EMPTY_STANDALONE_CHAT: Chat = {
  id: 'standalone', title: 'Browser', agent: 'claude-code', project: '', state: 'idle', lastAt: '', subagents: [], managed: false,
};
export type BrowserRequest = {
  id: string; action: 'open' | 'list' | 'text' | 'snapshot' | 'screenshot' | 'console' | 'click' | 'type' | 'press' | 'scroll' | 'select' | 'wait' | 'layout' | 'viewport';
  url?: string; tab_id?: string; target?: { ref?: string; selector?: string }; text?: string; submit?: boolean; key?: string;
  direction?: string; value?: string; full_page?: boolean; timeout_ms?: number; width?: number; height?: number; reset?: boolean;
};
export type BrowserReply = { stopped: true } | { error: string } | { result: unknown };
type BrowserBridge = AnnotateBridge & {
  open(options: { paneId: string; workspaceKey: string; profileId?: string; url: string; bounds: Bounds }): Promise<unknown>;
  navigate(url: string, paneId: string): Promise<string>;
  setBounds(bounds: Bounds, paneId: string): Promise<void>;
  setVisible(visible: boolean, paneId: string): Promise<string | null | void>;
  state(paneId: string): Promise<Navigation>;
  history(action: 'back' | 'forward' | 'reload' | 'stop', paneId: string): Promise<void>;
  close(paneId: string): Promise<void>;
  openExternal?(url: string): Promise<void>;
  proof(action: 'text' | 'screenshot', paneId: string): Promise<string>;
  act?(job: Record<string, unknown>, paneId: string): Promise<Record<string, unknown>>;
  find?(paneId: string, query: string, forward?: boolean, next?: boolean): Promise<void>;
  stopFind?(paneId: string): Promise<void>;
  zoom?(paneId: string, direction: 'in' | 'out' | 'reset'): Promise<number>;
  print?(paneId: string): Promise<void>;
  devTools?(paneId: string): Promise<void>;
  downloads?(profileId?: string): Promise<Download[]>;
  cancelDownload?(id: string, profileId?: string): Promise<void>;
  openDownload?(id: string, profileId?: string): Promise<void>;
  showDownload?(id: string, profileId?: string): Promise<void>;
  clearFinishedDownloads?(profileId?: string): Promise<void>;
  clearData?(options: { since: number; cookies: boolean; cache: boolean }, profileId?: string): Promise<void>;
};

/** What the agent is doing, in the words the pane shows. Typed text is not shown, only its length. */
export function describeAgentAction(agent: BrowserRequest, tabUrl?: string): string {
  const element = agent.target?.ref ? `element ${agent.target.ref}` : agent.target?.selector ? `"${agent.target.selector.slice(0, 80)}"` : 'the page';
  const page = tabUrl || 'the selected tab';
  switch (agent.action) {
    case 'open': return `open ${agent.url}`;
    case 'list': return 'the tab list';
    case 'text': return `read the text of ${page}`;
    case 'snapshot': return `list the buttons, links and fields on ${page}`;
    case 'console': return `read recent errors on ${page}`;
    case 'screenshot': return `take a screenshot of ${agent.target ? element : agent.full_page ? 'the whole page' : page}`;
    case 'click': return `click ${element}`;
    case 'type': return `type ${agent.text?.length ?? 0} characters into ${element}${agent.submit ? ' and press Enter' : ''}`;
    case 'press': return `press ${agent.key}`;
    case 'scroll': return agent.target ? `scroll to ${element}` : `scroll ${agent.direction}`;
    case 'select': return `choose an option in ${element}`;
    case 'wait': return agent.target ? `wait for ${element}` : 'wait for text on the page';
    case 'layout': return `check the size of the browser pane and ${page}`;
    case 'viewport': return agent.reset ? `show ${page} at the pane's own size` : `show ${page} at ${agent.width} by ${agent.height} pixels`;
    default: return 'an unknown action';
  }
}

const browserError = (cause: unknown) => String(cause instanceof Error ? cause.message : cause)
  .replace(/^Error invoking remote method '[^']+': (?:Error: )?/, '');
const barKey = 'noyce-browser-bookmarks-bar';
export const desktopBrowser = () => typeof window === 'undefined' ? undefined
  : (window as unknown as { noyceDesktop?: { browser?: BrowserBridge } }).noyceDesktop?.browser;

/** Whether pages can show here. A phone, or a browser away from the computer, has neither the pages nor the computer's bookmarks and ports. */
export const browserHere = (source: Source) => source.kind === 'local' || Boolean(desktopBrowser());

/** The browser pane. While `hidden` (after Close preview) it keeps its tabs and pages and shows no page view. */
/** How long an agent's action is announced on the pane before it runs, so it can be declined. */
const AGENT_HOLD_MS = 2000;
/** How long a page may go on loading after it opened before an agent works with what is there. */
const SETTLE_MS = 10_000;
/** Pages that are out of view, the longest away first. Whoever shows their tab next finds them as they were. */
const resting = new Set<string>();
/** How many pages stay open out of view. One more closes the one that was away the longest. */
const MAX_RESTING = 8;
/** Pages whose tab the person closed: these close at once. */
const closing = new Set<string>();

/** How round the page's corners are: as its panel's where it reaches the bottom of it, else square. */
function cornerRadius(host: HTMLElement, bottom: number) {
  const panel = host.closest('.panel');
  if (!panel || Math.abs(panel.getBoundingClientRect().bottom - bottom) > 2) return 0;
  const style = getComputedStyle(panel);
  return Math.max(0, Math.round((parseFloat(style.borderBottomLeftRadius) || 0) - (parseFloat(style.borderBottomWidth) || 0)));
}

function readStoredTabs(key: string, legacyKey: string, initialUrl: string) {
  const initial = { tabs: [{ id: crypto.randomUUID(), url: allowedBrowserUrl(initialUrl) ? initialUrl : '' }] };
  try {
    const raw = localStorage.getItem(key) ?? (legacyKey ? localStorage.getItem(legacyKey) : null);
    return { hadSaved: raw !== null, model: restoreBrowserTabs(JSON.parse(raw || 'null') ?? initial) };
  } catch {
    return { hadSaved: false, model: restoreBrowserTabs(initial) };
  }
}

export function BrowserPane({
  paneId,
  initialUrl,
  request,
  hidden = false,
  agent,
  onAgentReply,
  source,
  chat,
  profileId,
  profileName,
  profileColor,
  standalone = false,
  onClose,
  layoutControl,
  onToast,
}: {
  paneId: string;
  initialUrl: string;
  request?: number;
  hidden?: boolean;
  source: Source;
  chat?: Chat;
  profileId?: string;
  profileName?: string;
  profileColor?: string;
  standalone?: boolean;
  onClose: () => void;
  layoutControl: ReactNode;
  /** Shows a short message in the chat, such as "Sent 3 notes to Claude Code". */
  onToast?: (message: string) => void;
  agent?: BrowserRequest | null;
  onAgentReply?: (id: string, reply: BrowserReply) => void;
}) {
  const resolvedProfileId = (chat ? chat.profileId : profileId) || 'default';
  const resolvedProfileLabel = chat?.profileLabel || profileName || (resolvedProfileId === 'default' ? 'Personal' : resolvedProfileId);
  const scopeKey = chat ? `${chat.id}:${paneId}` : `standalone:${paneId}`;
  const key = `noyce-browser-tabs:${resolvedProfileId}:${scopeKey}`;
  const legacyKey = chat && resolvedProfileId === 'default' ? `noyce-browser-tabs:${chat.id}:${paneId}` : '';

  const [model, setModel] = useState(() => readStoredTabs(key, legacyKey, initialUrl).model);
  // Tabs brought back from a previous session are not new visits, so reopening them must not add history entries.
  const [restored, setRestored] = useState(() => {
    const { hadSaved, model: m } = readStoredTabs(key, legacyKey, initialUrl);
    return new Set(hadSaved ? m.tabs.map((tab) => tab.id) : []);
  });
  const [switcher, setSwitcher] = useState(false);
  const [notice, setNotice] = useState(initialUrl && !allowedBrowserUrl(initialUrl)
    ? 'Could not open the link because its address is unsupported. Open an HTTP or HTTPS address without credentials.'
    : '');
  const [agentStatus, setAgentStatus] = useState('');
  const [page, setPage] = useState<'page' | 'history' | 'downloads'>('page');
  const [clearing, setClearing] = useState(false);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [recentSites, setRecentSites] = useState<Visit[]>([]);
  const [localServers, setLocalServers] = useState<LocalServer[] | null>(null);
  const [serversError, setServersError] = useState('');
  const [serversLoading, setServersLoading] = useState(false);
  const [barOn, setBarOn] = useState(() => { try { return localStorage.getItem(barKey) !== 'off'; } catch { return true; } });
  const [info, setInfo] = useState<Record<string, TabInfo>>({});
  const [downloadCount, setDownloadCount] = useState(0);
  const [navigation, setNavigation] = useState<{ tabId: string; url: string; n: number } | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dropId, setDropId] = useState<string | null>(null);
  const [focusAddressSeq, setFocusAddressSeq] = useState(0);

  const library: Library = (req) => source.command({ type: 'browser_library', profile_id: resolvedProfileId, ...req }, 'browser_library', 5000);
  const libraryRef = useRef(library);
  libraryRef.current = library;
  const label = (tab: Tab) => info[tab.id]?.title?.trim() || siteLabel(tab.url);

  const loadBookmarks = () => libraryRef.current({ action: 'bookmark_list', query: '' })
    .then((reply) => setBookmarks(Array.isArray(reply.entries) ? reply.entries as Bookmark[] : []))
    .catch((cause: unknown) => setNotice(`Could not load your bookmarks. ${browserError(cause)} Close and reopen the browser, then try again.`));

  const loadRecentSites = () => libraryRef.current({ action: 'list', query: '' })
    .then((reply) => setRecentSites(Array.isArray(reply.entries) ? reply.entries as Visit[] : []))
    .catch(() => setRecentSites([]));

  const loadLocalServers = () => {
    setServersLoading(true);
    source.command({ type: 'local_ports' }, 'local_ports', 4000)
      .then((reply) => { setServersError(''); setLocalServers([
        ...(Array.isArray(reply.servers) ? reply.servers as LocalServer[] : []),
        ...(Array.isArray(reply.other) ? (reply.other as LocalServer[]).map((srv) => ({ ...srv, other: true })) : []),
      ]); })
      // The last list may no longer run, so it is not kept under an error.
      .catch((cause: Error) => { setLocalServers(null); setServersError(cause.message || 'no answer'); })
      .finally(() => setServersLoading(false));
  };

  const [running, setRunning] = useState<{ id: string; tabId: string } | null>(null);
  const runningRef = useRef(running);
  const [agentGrace, setAgentGrace] = useState(false);
  const graceTimer = useRef(0);
  const clearGrace = () => {
    window.clearTimeout(graceTimer.current);
    graceTimer.current = 0;
    setAgentGrace(false);
  };
  const armGrace = () => {
    window.clearTimeout(graceTimer.current);
    setAgentGrace(true);
    graceTimer.current = window.setTimeout(() => {
      graceTimer.current = 0;
      setAgentGrace(false);
    }, AGENT_GRACE_MS);
  };
  const lastRequest = useRef(request);
  const hydratedKeyRef = useRef('');
  const prevKeyRef = useRef(key);
  const active = model.tabs.find((tab) => tab.id === model.active);
  const bridge = desktopBrowser();
  const pane = useRef<HTMLElement>(null);
  const nativeId = (id: string) => `${resolvedProfileId}:${paneId.slice(0, 24)}:${id}`.slice(0, 80);
  const agentId = agent?.id;
  const chatState = chat?.state ?? 'idle';

  useEffect(() => () => window.clearTimeout(graceTimer.current), []);
  useEffect(() => {
    if (agent) {
      window.clearTimeout(graceTimer.current);
      graceTimer.current = 0;
      setAgentGrace(false);
    }
  }, [agent]);
  useEffect(() => {
    if (chatState !== 'running' && agentGrace) clearGrace();
  }, [chatState, agentGrace]);

  useEffect(() => {
    const current = runningRef.current;
    if (current && current.id !== agentId) {
      runningRef.current = null;
      setRunning(null);
      setNotice('The agent action expired. Ask the agent to request it again.');
      void bridge?.history('stop', `${resolvedProfileId}:${paneId.slice(0, 24)}:${current.tabId}`.slice(0, 80)).catch(() => undefined);
    }
  }, [agentId, bridge, paneId, resolvedProfileId]);

  useEffect(() => {
    void loadBookmarks();
    void loadRecentSites();
  }, [resolvedProfileId]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => { loadLocalServers(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // Hydrate durable tab state from SQLite on mount or when the resolved profile changes.
  useEffect(() => {
    let alive = true;
    const keyChanged = prevKeyRef.current !== key;
    prevKeyRef.current = key;
    const localSnapshot = readStoredTabs(key, legacyKey, keyChanged ? '' : initialUrl);
    if (keyChanged) {
      setModel(localSnapshot.model);
      setRestored(new Set(localSnapshot.hadSaved ? localSnapshot.model.tabs.map((t) => t.id) : []));
      setPage('page');
      setInfo({});
    }
    hydratedKeyRef.current = '';
    libraryRef.current({ action: 'tabs_load', scope_key: scopeKey })
      .then((reply) => {
        if (!alive) return;
        const dbState = reply.state as { tabs?: unknown; active?: unknown } | null | undefined;
        if (!localSnapshot.hadSaved && dbState && Array.isArray(dbState.tabs) && dbState.tabs.length > 0) {
          const next = restoreBrowserTabs(dbState);
          if (next.tabs.length > 0) {
            setModel(next);
            setRestored(new Set(next.tabs.map((t) => t.id)));
          }
        }
      })
      .catch(() => undefined)
      .finally(() => { if (alive) hydratedKeyRef.current = key; });
    return () => { alive = false; };
  }, [key, scopeKey]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    try { localStorage.setItem(barKey, barOn ? 'on' : 'off'); } catch { /* The bar still toggles for this session. */ }
  }, [barOn]);
  useEffect(() => {
    if (!bridge?.downloads) return;
    let alive = true;
    const timer = window.setInterval(() => {
      void bridge.downloads!(resolvedProfileId).then((list) => { if (alive) setDownloadCount(list.filter((item) => item.state === 'progressing').length); }).catch(() => undefined);
    }, 1000);
    return () => { alive = false; clearInterval(timer); };
  }, [bridge, resolvedProfileId]);
  useEffect(() => {
    try { localStorage.setItem(key, JSON.stringify(model)); } catch { /* Tabs still work without storage. */ }
    if (hydratedKeyRef.current !== key) return;
    const timer = window.setTimeout(() => {
      void libraryRef.current({ action: 'tabs_save', scope_key: scopeKey, state: model }).catch(() => undefined);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [key, scopeKey, model]);

  useEffect(() => {
    if (lastRequest.current === request) return;
    lastRequest.current = request;
    setNotice('');
    if (typeof initialUrl === 'string' && initialUrl !== '' && !allowedBrowserUrl(initialUrl)) {
      setNotice('Could not open the link because its address is unsupported. Open an HTTP or HTTPS address without credentials.');
      return;
    }
    const existing = model.tabs.find((tab) => tab.url === initialUrl);
    if (existing) setModel({ ...model, active: existing.id });
    else if (model.tabs.length < 9) {
      const tab = { id: crypto.randomUUID(), url: initialUrl };
      setModel({ tabs: [...model.tabs, tab], active: tab.id });
    } else setNotice('Could not open the link because all nine tabs are in use. Close a tab and try again.');
  }, [initialUrl, model, request]);

  const select = (id: string) => {
    setModel((current) => ({ ...current, active: id }));
    setSwitcher(false);
  };
  const add = () => {
    if (model.tabs.length >= 9) return;
    const tab = { id: crypto.randomUUID(), url: '' };
    setModel((current) => ({ tabs: [...current.tabs, tab], active: tab.id }));
    setSwitcher(false);
    setNotice('');
    setPage('page');
  };
  const openInNewTab = (url: string) => {
    if (!allowedBrowserUrl(url)) { setNotice('Could not open the link because its address is unsupported. Open an HTTP or HTTPS address without credentials.'); return; }
    setModel((current) => {
      if (current.tabs.length >= 9) { setNotice('Could not open the link in a new tab because all nine tabs are in use. Close a tab and try again.'); return current; }
      const tab = { id: crypto.randomUUID(), url };
      return { tabs: [...current.tabs, tab], active: tab.id };
    });
    setPage('page');
  };
  const openHere = (url: string) => {
    setPage('page');
    if (!active) { openInNewTab(url); return; }
    setNavigation((current) => ({ tabId: active.id, url, n: (current?.n ?? 0) + 1 }));
  };
  const toggleBookmark = async (tab: Tab, title: string, favicon: string) => {
    const saved = bookmarks.find((item) => item.url === tab.url);
    const record = saved ? null : bookmarkFor({ url: tab.url, title, favicon }, Date.now());
    if (!saved && !record) { setNotice('Could not bookmark this page because it has no web address yet. Open a page first.'); return; }
    try {
      await library(saved ? { action: 'bookmark_remove', url: tab.url } : { action: 'bookmark_save', bookmark: record });
      setNotice('');
      await loadBookmarks();
    } catch (cause) { setNotice(`Could not ${saved ? 'remove' : 'save'} the bookmark. ${browserError(cause)} Check that Noyce is running and try again.`); }
  };
  const removeBookmarkByUrl = async (url: string) => {
    try {
      await library({ action: 'bookmark_remove', url });
      setNotice('');
      await loadBookmarks();
    } catch (cause) { setNotice(`Could not remove the bookmark. ${browserError(cause)}`); }
  };
  const close = (id: string) => {
    closing.add(nativeId(id));
    setModel((current) => {
      const index = current.tabs.findIndex((tab) => tab.id === id);
      const tabs = current.tabs.filter((tab) => tab.id !== id);
      return { tabs, active: current.active === id ? tabs[Math.min(index, tabs.length - 1)]?.id ?? '' : current.active };
    });
    setNotice('');
  };
  const finish = (id: string, reply: BrowserReply) => {
    if (runningRef.current?.id !== id) return;
    runningRef.current = null;
    setRunning(null);
    setNotice('error' in reply ? reply.error : '');
    if (shouldKeepAgentToast(reply, chatState)) armGrace();
    else clearGrace();
    onAgentReply?.(id, reply);
  };
  const stopAgent = () => {
    if (!agent) { clearGrace(); return; }
    const current = runningRef.current;
    if (current) {
      void bridge?.history('stop', nativeId(current.tabId)).catch(() => undefined);
      finish(agent.id, { stopped: true });
    } else {
      clearGrace();
      onAgentReply?.(agent.id, { stopped: true });
    }
  };
  const runAgent = () => {
    if (!agent || !bridge || runningRef.current) return;
    const { id, action, url, tab_id } = agent;
    if (action === 'list') {
      if (chatState === 'running') armGrace();
      onAgentReply?.(id, { result: { tabs: model.tabs, active: model.active } });
      return;
    }
    const tab = action === 'open' && allowedBrowserUrl(url) && model.tabs.length < 9
      ? { id: crypto.randomUUID(), url } : model.tabs.find((item) => item.id === tab_id);
    if (!tab) {
      const error = action === 'open'
        ? 'Could not open the agent tab because the tab limit was reached or the URL is invalid. Close a tab and request an HTTP or HTTPS address.'
        : 'Could not run the agent action because the tab is closed. List the available tabs and request the action again.';
      setNotice(error);
      onAgentReply?.(id, { error });
      return;
    }
    const task = { id, tabId: tab.id };
    runningRef.current = task;
    setRunning(task);
    setNotice('');
    setSwitcher(false);
    setModel((current) => ({ active: tab.id, tabs: action === 'open' ? [...current.tabs, tab] : current.tabs }));
  };
  const runPending = useRef(runAgent);
  runPending.current = runAgent;
  useEffect(() => {
    if (!agentId || !bridge || running) return;
    const timer = window.setTimeout(() => runPending.current(), AGENT_HOLD_MS);
    return () => clearTimeout(timer);
  }, [agentId, bridge, running]);

  const handleShortcut = (action: 'new-tab' | 'close-tab' | 'focus-address') => {
    if (action === 'new-tab') add();
    else if (action === 'close-tab' && model.active) {
      if (running?.tabId === model.active) stopAgent();
      close(model.active);
    } else if (action === 'focus-address') {
      setPage('page');
      setFocusAddressSeq((n) => n + 1);
    }
  };

  const agentToastVisible = Boolean(agent || agentGrace);

  return <section ref={pane} className={`panel browser-pane${standalone ? ' browser-pane-standalone' : ''}`} aria-label="Browser preview"
    onKeyDown={(event) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      const keyName = event.key.toLowerCase();
      if (keyName === 't') { event.preventDefault(); handleShortcut('new-tab'); }
      else if (keyName === 'w' && model.active) { event.preventDefault(); handleShortcut('close-tab'); }
      else if (keyName === 'l') { event.preventDefault(); handleShortcut('focus-address'); }
    }}>
    <header className="diff-head browser-pane-head">
      {layoutControl}
      <b className="grow">Browser</b>
      {(standalone || resolvedProfileId !== 'default') && (
        <span className="browser-profile-chip" title={`Browser profile: ${resolvedProfileLabel}`}>
          <span className="profile-dot" style={{ backgroundColor: profileColor || 'var(--accent)' }} aria-hidden="true" />
          <span>{resolvedProfileLabel}</span>
        </span>
      )}
      <button type="button" className="btn sm browser-switcher" aria-expanded={switcher} onClick={() => setSwitcher(!switcher)}>Tabs ({model.tabs.length})</button>
      <button type="button" data-back className="icon-btn browser-close-pane" aria-label="Close preview" title={standalone ? 'Close browser' : 'Close preview'} onClick={onClose}>
        <Icon name="close" size={14} />
      </button>
    </header>
    {agentToastVisible && <div className="browser-agent-toast" role="status" aria-live="polite">
      <span className="browser-agent-dot" aria-hidden="true" />
      <span className="browser-agent-label">Agent is using this tab</span>
      <button type="button" className="btn sm" onClick={stopAgent}>Stop agent</button>
    </div>}
    {agentStatus && <p className="small faint browser-message" role="status">{agentStatus}</p>}
    <div className="browser-toolbar browser-tabs" data-expanded={switcher}>
      <div className="browser-tab-strip tab-strip" ref={(el) => revealActiveTab(el, model.active)} role="group" aria-label="Browser tabs">
        {model.tabs.map((tab, index) => <div
          className="browser-tab"
          key={tab.id}
          draggable={model.tabs.length > 1}
          data-dragging={dragId === tab.id ? 'true' : undefined}
          data-drop-target={dropId === tab.id && dragId !== tab.id ? 'true' : undefined}
          onDragStart={(event) => {
            setDragId(tab.id);
            event.dataTransfer.effectAllowed = 'move';
            try { event.dataTransfer.setData('text/plain', tab.id); } catch { /* noop */ }
          }}
          onDragOver={(event) => {
            event.preventDefault();
            event.dataTransfer.dropEffect = 'move';
            if (dragId && dragId !== tab.id) setDropId(tab.id);
          }}
          onDrop={(event) => {
            event.preventDefault();
            const fromId = dragId || event.dataTransfer.getData('text/plain');
            if (fromId && fromId !== tab.id) {
              setModel((current) => ({ ...current, tabs: reorderBrowserTab(current.tabs, fromId, tab.id) }));
            }
            setDragId(null);
            setDropId(null);
          }}
          onDragEnd={() => { setDragId(null); setDropId(null); }}>
          <button
            type="button"
            className="btn sm"
            title={tab.url || 'New tab'}
            aria-pressed={tab.id === model.active}
            onMouseDown={(event) => { if (event.button === 1) event.preventDefault(); }}
            onAuxClick={(event) => {
              if (event.button === 1) {
                event.preventDefault();
                if (running?.tabId === tab.id) stopAgent();
                close(tab.id);
              }
            }}
            onClick={() => select(tab.id)}
            onKeyDown={(event) => {
              if (event.altKey && (event.key === 'ArrowLeft' || event.key === 'ArrowRight')) {
                event.preventDefault();
                setModel((current) => ({ ...current, tabs: moveBrowserTab(current.tabs, tab.id, event.key === 'ArrowLeft' ? -1 : 1) }));
              }
            }}>
            {info[tab.id]?.loading
              ? <span className="browser-tab-spinner" aria-hidden="true" />
              : <Favicon src={info[tab.id]?.favicon} />}
            <span className="browser-tab-label">{label(tab)}</span>
          </button>
          <button type="button" className="icon-btn browser-tab-close" aria-label={`Close tab: ${label(tab)}`} title="Close tab (Ctrl+W)" data-index={index + 1}
            onClick={() => { if (running?.tabId === tab.id) stopAgent(); close(tab.id); }}><Icon name="close" size={13} /></button>
        </div>)}
        <button type="button" className="icon-btn browser-new-tab" aria-label="New tab" title="New tab (Ctrl+T)" onClick={add} disabled={model.tabs.length >= 9}>
          <Icon name="plus" size={14} />
        </button>
      </div>
    </div>
    {barOn && bookmarks.length > 0 && <div className="browser-toolbar browser-bookmarks" role="toolbar" aria-label="Bookmarks">
      {bookmarks.map((item) => <button key={item.url} type="button" className="btn sm browser-bookmark" title={item.url} onClick={() => openHere(item.url)}>
        <Favicon src={item.favicon} /><span className="browser-tab-label">{item.title || siteLabel(item.url)}</span></button>)}
    </div>}
    {notice && <p className="error browser-message" role="alert">{notice}</p>}
    {page === 'history' && <HistoryPanel library={library} onOpen={openHere} onClear={() => setClearing(true)} onBack={() => setPage('page')} />}
    {page === 'downloads' && <DownloadsPanel bridge={bridge} profileId={resolvedProfileId} onBack={() => setPage('page')} />}
    {clearing && <ClearDataDialog source={source} library={library} bridge={bridge} profileId={resolvedProfileId} onDone={(message) => { setClearing(false); setNotice(''); setAgentStatus(message); void loadRecentSites(); }} onCancel={() => setClearing(false)} />}
    {!active && page === 'page' && <EmptyState size="fill" icon={<Icon name="globe" size={28} />} title="No tabs open" action={<button type="button" className="btn primary" onClick={add}>Open a tab</button>} />}
    {model.tabs.map((tab) => <BrowserTab key={`${resolvedProfileId}:${tab.id}`} tab={tab} restored={restored.has(tab.id)} nativeId={nativeId(tab.id)}
      visible={tab.id === model.active && !switcher && !hidden} native={page === 'page'} bridge={bridge} source={source} chat={chat}
      profileId={resolvedProfileId} localServers={localServers} serversError={serversError} serversLoading={serversLoading} onRefreshServers={loadLocalServers}
      recentSites={dedupeRecentSites(recentSites, 8)} onRemoveBookmark={(u) => void removeBookmarkByUrl(u)}
      onVisited={() => { void loadRecentSites(); }} onShortcut={handleShortcut} focusAddressSeq={focusAddressSeq} onToast={onToast}
      library={library} bookmarks={bookmarks} onBookmark={(title, favicon) => void toggleBookmark(tab, title, favicon)}
      navigation={navigation?.tabId === tab.id ? navigation : null} onNewTab={openInNewTab}
      onInfo={(title, favicon, loading) => setInfo((current) => current[tab.id]?.title === title && current[tab.id]?.favicon === favicon && current[tab.id]?.loading === loading ? current : { ...current, [tab.id]: { title, favicon, loading } })}
      tools={{ history: () => setPage('history'), downloads: () => setPage('downloads'), clear: () => setClearing(true), bar: barOn, toggleBar: () => setBarOn(!barOn), activeDownloads: downloadCount }}
      agent={running?.id === agent?.id && running?.tabId === tab.id ? agent : null} agentActive={agentToastVisible} finishAgent={finish} onAgentStop={stopAgent}
      onUrl={(url) => setModel((current) => current.tabs.some((item) => item.id === tab.id && item.url !== url)
        ? { ...current, tabs: current.tabs.map((item) => item.id === tab.id ? { ...item, url } : item) }
        : current)} />)}
  </section>;
}

function BrowserTab({ tab, restored, nativeId, visible, native, bridge, source, chat, profileId, localServers, serversError, serversLoading, onRefreshServers, recentSites, onRemoveBookmark, onVisited, onShortcut, focusAddressSeq, onUrl, agent, agentActive, finishAgent, onAgentStop, library, bookmarks, onBookmark, navigation: pending, onNewTab, onInfo, tools, onToast }: {
  tab: Tab; restored: boolean; nativeId: string; visible: boolean; native: boolean; bridge?: BrowserBridge; source: Source; chat?: Chat;
  profileId: string; localServers: LocalServer[] | null; serversError: string; serversLoading: boolean; onRefreshServers: () => void; recentSites: Visit[];
  onRemoveBookmark: (url: string) => void; onVisited: () => void;
  onShortcut: (action: 'new-tab' | 'close-tab' | 'focus-address') => void; focusAddressSeq: number;
  onUrl: (url: string) => void; onToast?: (message: string) => void;
  agent?: BrowserRequest | null; agentActive: boolean; finishAgent: (id: string, reply: BrowserReply) => void;
  onAgentStop: () => void; library: Library; bookmarks: Bookmark[]; onBookmark: (title: string, favicon: string) => void;
  navigation: { url: string; n: number } | null; onNewTab: (url: string) => void; onInfo: (title: string, favicon: string, loading?: boolean) => void; tools: Tools;
}) {
  const host = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const findInput = useRef<HTMLInputElement>(null);
  const started = useRef(false);
  const [draft, setDraft] = useState(tab.url);
  // True while the user has typed in the address bar and not yet submitted or left it: the page's address must not replace their words.
  const editing = useRef(false);
  const [failure, setFailure] = useState('');
  const [note, setNote] = useState('');
  // An information notice (not a problem) shows in quiet text instead of the error colour.
  const [noteInfo, setNoteInfo] = useState(false);
  // A page size an agent set with the viewport action, shown with a way back to the pane's size.
  const [agentSize, setAgentSize] = useState<{ width: number; height: number } | null>(null);
  const [failedUrl, setFailedUrl] = useState('');
  const [menu, setMenu] = useState(false);
  const menuRef = useViewportMenu<HTMLDivElement>(menu);
  usePopoverFocus(menu, () => menuRef.current);
  const [findOpen, setFindOpen] = useState(false);
  const [findText, setFindText] = useState('');
  const [focused, setFocused] = useState(false);
  const [hits, setHits] = useState<Visit[]>([]);
  const [activeHit, setActiveHit] = useState(-1);
  const [navigation, setNavigation] = useState<Navigation>({ url: '', loading: false, canGoBack: false, canGoForward: false });
  const [snapshot, setSnapshot] = useState('');
  const visibleRef = useRef(visible && native);
  visibleRef.current = visible && native;
  const reportUrl = useRef(onUrl);
  reportUrl.current = onUrl;
  const openTab = useRef(onNewTab);
  openTab.current = onNewTab;
  const reportInfo = useRef(onInfo);
  reportInfo.current = onInfo;
  const shortcutRef = useRef(onShortcut);
  shortcutRef.current = onShortcut;
  const visitedRef = useRef(onVisited);
  visitedRef.current = onVisited;
  const visit = useRef<{ id: string; url: string; title: string; favicon: string } | null>(null);
  const annotateToggle = useRef<() => void>(() => undefined);
  // Things the page asked for arrive with each state read; every read must hand them on, or they are lost.
  const handleEvents = useRef((events: BrowserEvent[] | undefined) => {
    for (const event of events ?? []) {
      if (event.kind === 'tab') openTab.current(event.url);
      else if (event.kind === 'find') { setFindOpen(true); window.setTimeout(() => findInput.current?.select(), 0); }
      else if (event.kind === 'annotate') annotateToggle.current();
      else if (event.kind === 'shortcut') shortcutRef.current(event.action);
      // The page had the keyboard: hand the action to the app's own palette handler.
      else if (event.kind === 'palette') window.dispatchEvent(new CustomEvent(RUN_SHORTCUT, { detail: event.mode }));
      else { setNote(event.message); setNoteInfo(event.tone === 'info'); }
    }
  });
  const workspaceKey = chat?.workspace || chat?.id || `profile:${profileId}`;
  const browserProfileId = profileId;
  const agentActiveRef = useRef(agentActive);
  agentActiveRef.current = agentActive;
  const syncRef = useRef<(() => void) | null>(null);
  useEffect(() => { syncRef.current?.(); }, [agentActive]);
  useEffect(() => {
    if (visible && focusAddressSeq > 0) {
      input.current?.focus();
      input.current?.select();
    }
  }, [visible, focusAddressSeq]);
  const bounds = () => {
    const rect = host.current?.getBoundingClientRect();
    const area = aboveNotices(browserViewBounds({ x: Math.round(rect?.x ?? 0), y: Math.round(rect?.y ?? 0), width: Math.round(rect?.width ?? 0), height: Math.round(rect?.height ?? 0) }, agentActiveRef.current));
    return host.current ? { ...area, radius: cornerRadius(host.current, area.y + area.height) } : area;
  };
  const suggestions = focused && draft !== tab.url ? suggestAddresses(draft, hits, bookmarks) : [];
  const bookmarked = bookmarks.some((item) => item.url === tab.url);

  useEffect(() => {
    if (!focused || !draft.trim()) { setHits([]); return; }
    let alive = true;
    const timer = window.setTimeout(() => {
      library({ action: 'list', query: draft.trim() })
        .then((reply) => { if (alive) setHits(Array.isArray(reply.entries) ? reply.entries as Visit[] : []); })
        .catch(() => { if (alive) setHits([]); });
    }, 150);
    return () => { alive = false; clearTimeout(timer); };
  }, [draft, focused]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!menu) return;
    const close = (event: PointerEvent) => { if (!(event.target as HTMLElement).closest('.browser-tools')) setMenu(false); };
    document.addEventListener('pointerdown', close);
    return () => document.removeEventListener('pointerdown', close);
  }, [menu]);

  // Every finished page load is a history entry; its title and icon fill in when the page reports them.
  const remember = (state: Navigation) => {
    if (state.error || state.loading || !allowedBrowserUrl(state.url)) return;
    const title = state.title ?? '';
    const favicon = state.favicon ?? '';
    const current = visit.current;
    if (!current || current.url !== state.url) {
      visit.current = { id: crypto.randomUUID(), url: state.url, title, favicon };
      void library({ action: 'record', visit: { ...visit.current, time: Date.now() } })
        .then(() => visitedRef.current())
        .catch(() => undefined);
    } else if (current.title !== title || current.favicon !== favicon) {
      visit.current = { ...current, title, favicon };
      void library({ action: 'update', visit: { ...visit.current, time: Date.now() } })
        .then(() => visitedRef.current())
        .catch(() => undefined);
    }
  };

  useEffect(() => {
    if (!bridge || !host.current) return;
    if (resting.delete(nativeId)) {
      started.current = true;
      visit.current ??= { id: crypto.randomUUID(), url: tab.url, title: '', favicon: '' };
    }
    let alive = true;
    let lastBounds = '';
    let lastVisible: boolean | undefined;
    let frame = 0;
    const sync = () => {
      if (!alive || !started.current) return;
      const rect = bounds();
      const show = visibleRef.current && !document.hidden && rect.width > 0 && rect.height > 0
        && getComputedStyle(host.current!).visibility !== 'hidden' && !paneCovered(host.current!);
      const encoded = JSON.stringify(rect);
      if (encoded !== lastBounds) { lastBounds = encoded; void bridge.setBounds(rect, nativeId).catch(() => undefined); }
      if (show !== lastVisible) {
        lastVisible = show;
        if (show) {
          setSnapshot('');
          void bridge.setVisible(true, nativeId).catch(() => undefined);
        } else {
          void bridge.setVisible(false, nativeId).then((url) => {
            if (alive && lastVisible === false && typeof url === 'string' && url) setSnapshot(url);
          }).catch(() => undefined);
        }
      }
    };
    const schedule = () => { cancelAnimationFrame(frame); frame = requestAnimationFrame(sync); };
    syncRef.current = schedule;
    const resize = new ResizeObserver(schedule);
    const changes = new MutationObserver(schedule);
    resize.observe(host.current);
    changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'open', 'data-resizing'] });
    const timer = window.setInterval(() => {
      if (!started.current) return;
      sync();
      void bridge.state(nativeId).then((state) => {
        if (!alive) return;
        handleEvents.current(state.events);
        setNavigation((current) => current.url === state.url && current.loading === state.loading
          && current.canGoBack === state.canGoBack && current.canGoForward === state.canGoForward
          && current.error === state.error && current.errorCode === state.errorCode && current.errorCategory === state.errorCategory
          && current.loadProgress === state.loadProgress
          && current.title === state.title && current.favicon === state.favicon
          && current.zoom === state.zoom && current.find?.matches === state.find?.matches && current.find?.active === state.find?.active
          && current.find?.query === state.find?.query && current.annotate?.active === state.annotate?.active
          && current.annotate?.revision === state.annotate?.revision ? current : state);
        reportInfo.current(state.title ?? '', state.favicon ?? '', state.loading);
        remember(state);
        // A committed address shows at once, even while the page still loads; a failed load shows the address that failed.
        if (!state.error && allowedBrowserUrl(state.url)) reportUrl.current(state.url);
        const shown = state.error ? state.failedUrl || state.url : state.url;
        if (!editing.current && allowedBrowserUrl(shown)) setDraft(shown);
      }).catch(() => {
        if (alive) setFailure('The tab stopped responding because its desktop view is unavailable. Close the tab and open it again.');
      });
    }, 300);
    window.addEventListener('resize', schedule);
    document.addEventListener('toggle', schedule, true);
    document.addEventListener('visibilitychange', schedule);
    return () => {
      alive = false;
      syncRef.current = null;
      resize.disconnect();
      changes.disconnect();
      cancelAnimationFrame(frame);
      window.clearInterval(timer);
      window.removeEventListener('resize', schedule);
      document.removeEventListener('visibilitychange', schedule);
      document.removeEventListener('toggle', schedule, true);
      const closed = closing.delete(nativeId);
      if (started.current && closed) void bridge.close(nativeId).catch(() => undefined);
      else if (started.current) {
        // Another chat or page is on screen: the page stays as it is until its tab shows again.
        void bridge.setVisible(false, nativeId).catch(() => undefined);
        resting.add(nativeId);
        for (const oldest of resting) {
          if (resting.size <= MAX_RESTING) break;
          resting.delete(oldest);
          void bridge.close(oldest).catch(() => undefined);
        }
      }
      started.current = false;
    };
  }, [bridge, nativeId, browserProfileId]); // eslint-disable-line react-hooks/exhaustive-deps

  const load = async (url: string) => {
    setFailure('');
    setFailedUrl('');
    setDraft(url);
    setFocused(false);
    editing.current = false;
    if (!bridge) { reportUrl.current(url); return url; }
    try {
      const opening = started.current ? bridge.navigate(url, nativeId)
        : bridge.open({ paneId: nativeId, workspaceKey, profileId: browserProfileId, url, bounds: bounds() });
      started.current = true;
      setNavigation((state) => ({ ...state, loading: true, loadProgress: 0.25, error: '', errorCode: '', errorCategory: '' }));
      reportInfo.current(tab.url ? siteLabel(tab.url) : siteLabel(url), '', true);
      await opening;
      let result = await bridge.state(nativeId);
      // A page may replace the load we asked for with its own (a check on the first visit, a redirect
      // in the page): it is still loading then, not failed.
      for (const until = Date.now() + SETTLE_MS; result.loading && !result.error && Date.now() < until;) {
        // Each look takes the page's events with it.
        handleEvents.current(result.events);
        await new Promise((resolve) => { window.setTimeout(resolve, 250); });
        result = await bridge.state(nativeId);
      }
      handleEvents.current(result.events);
      setNavigation(result);
      reportInfo.current(result.title ?? '', result.favicon ?? '', result.loading);
      if (allowedBrowserUrl(result.url) && !result.error) {
        remember(result);
        reportUrl.current(result.url);
        if (!editing.current) setDraft(result.url);
        return result.url;
      }
      return undefined;
    } catch (cause) {
      setFailedUrl(url);
      setFailure(browserError(cause));
      reportInfo.current(siteLabel(url), '', false);
    }
  };
  const loadRef = useRef(load);
  loadRef.current = load;
  useEffect(() => {
    if (visible && bridge && tab.url && !started.current && !agent) {
      if (restored && !visit.current) visit.current = { id: crypto.randomUUID(), url: tab.url, title: '', favicon: '' };
      void loadRef.current(tab.url);
    }
  }, [visible, bridge, tab.url, agent]);
  useEffect(() => {
    if (pending) void loadRef.current(pending.url);
  }, [pending?.n]); // eslint-disable-line react-hooks/exhaustive-deps

  const executeAgent = useRef(finishAgent);
  executeAgent.current = finishAgent;
  useEffect(() => {
    if (!agent || !bridge) return;
    const run = async () => {
      if (agent.action === 'open' && allowedBrowserUrl(agent.url)) {
        const opened = await loadRef.current(agent.url);
        if (!opened) throw new Error('Could not open the agent tab because the page did not load. See the tab error and retry.');
        return { tab_id: tab.id, url: opened };
      }
      if (!started.current && tab.url && !await loadRef.current(tab.url)) throw new Error('Could not use the agent tab because its page did not load. Retry the tab, then request the action again.');
      if (agent.action === 'text' || (agent.action === 'screenshot' && !agent.full_page && !agent.target)) {
        const proof = await bridge.proof(agent.action, nativeId);
        return agent.action === 'text' ? { text: proof, untrusted: true } : { path: proof };
      }
      if (!bridge.act) throw new Error('Could not run the agent action because this Noyce Desktop is too old to control the browser pane. Update Noyce and retry.');
      const { id: _id, tab_id: _tab, url: _url, ...job } = agent;
      const result = { tab_id: tab.id, ...await bridge.act(job, nativeId) };
      if (agent.action === 'viewport') setAgentSize(agent.reset ? null : { width: agent.width ?? 0, height: agent.height ?? 0 });
      return result;
    };
    void run().then(
      (result) => executeAgent.current(agent.id, { result }),
      (cause: unknown) => executeAgent.current(agent.id, { error: browserError(cause).slice(0, 1024) }),
    );
  }, [agent, bridge, nativeId, tab.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const act = async (action: () => Promise<unknown>) => {
    setNote('');
    try { await action(); }
    catch (cause) { setNoteInfo(false); setNote(`Could not complete the browser action. ${browserError(cause)} Choose an available page and try again.`); }
  };
  const openFind = () => {
    if (!bridge?.find || !started.current) { setNoteInfo(false); setNote('Could not search the page because no page is open in this tab. Open a page, then press Ctrl+F.'); return; }
    setFindOpen(true);
    window.setTimeout(() => findInput.current?.select(), 0);
  };
  const closeFind = () => {
    setFindOpen(false);
    setFindText('');
    void bridge?.stopFind?.(nativeId).catch(() => undefined);
  };
  const find = (text: string, forward = true, next = false) => void act(async () => { await bridge?.find?.(nativeId, text, forward, next); });
  const zoom = (direction: 'in' | 'out' | 'reset') => void act(async () => { await bridge?.zoom?.(nativeId, direction); });
  const choose = (url: string) => { setActiveHit(-1); void load(url); };
  const run = (action: () => void) => () => { setMenu(false); action(); };
  const error = failure || navigation.error;
  const slow = useSlowLoading(navigation.loading && !error);
  const zoomLevel = navigation.zoom ?? 1;
  const matches = navigation.find;
  const desktopOnly = (name: string) => (bridge ? undefined : `${name} needs Noyce Desktop.`);
  const pageReady = !!bridge && started.current && !navigation.loading && !error && allowedBrowserUrl(navigation.url);
  const annotate = useAnnotate({ bridge, nativeId, state: chat ? navigation.annotate : undefined, chat: chat ?? EMPTY_STANDALONE_CHAT, source, ready: pageReady && Boolean(chat), visible: visible && native, onToast });
  annotateToggle.current = () => { if (chat && (pageReady || annotate.active)) annotate.toggle(); };
  const shownUrl = allowedBrowserUrl(navigation.url) ? navigation.url : allowedBrowserUrl(tab.url) ? tab.url : '';
  useEffect(() => {
    if (!chat) return;
    publishStatus(chat.id, nativeId, { url: shownUrl, notes: annotate.notes.length, open: visible && native && started.current });
  }, [chat, chat?.id, nativeId, shownUrl, annotate.notes.length, visible, native]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => { if (chat) publishStatus(chat.id, nativeId, null); }, [chat, chat?.id, nativeId]);

  const progressPct = Math.round(Math.max(0.15, Math.min(0.95, navigation.loadProgress ?? 0.35)) * 100);
  const retryUrl = failedUrl || navigation.failedUrl || tab.url;

  return <div className="browser-tab-page" hidden={!visible || !native} onKeyDown={(event) => {
    if (event.key === 'Escape' && chat && annotate.active && !event.defaultPrevented) { event.preventDefault(); annotate.toggle(); return; }
    if (event.key === 'F5' && !event.altKey && !event.ctrlKey && !event.metaKey) {
      if (started.current && bridge) { event.preventDefault(); void act(() => bridge.history('reload', nativeId)); }
      return;
    }
    if (chat && shortcutFor(event.nativeEvent, ['annotate'])) { event.preventDefault(); annotateToggle.current(); return; }
    if (event.altKey && !(event.ctrlKey || event.metaKey)) {
      if (event.key === 'ArrowLeft' && bridge && navigation.canGoBack) { event.preventDefault(); void act(() => bridge.history('back', nativeId)); }
      else if (event.key === 'ArrowRight' && bridge && navigation.canGoForward) { event.preventDefault(); void act(() => bridge.history('forward', nativeId)); }
      return;
    }
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
    const keyName = event.key.toLowerCase();
    if (keyName === 'r' && bridge && started.current) { event.preventDefault(); void act(() => bridge.history('reload', nativeId)); }
    else if (keyName === 'f') { event.preventDefault(); openFind(); }
    else if (keyName === '=' || keyName === '+') { event.preventDefault(); zoom('in'); }
    else if (keyName === '-') { event.preventDefault(); zoom('out'); }
    else if (keyName === '0') { event.preventDefault(); zoom('reset'); }
  }}>
    <form className="browser-toolbar" onSubmit={(event) => {
      event.preventDefault();
      try { void load(browserAddress(draft)); } catch (cause) { setFailure(browserError(cause)); }
    }}>
      {bridge && <div className="browser-nav" role="group" aria-label="Page navigation">
        <button type="button" className="icon-btn" aria-label="Go back" title="Back (Alt+Left)" disabled={!navigation.canGoBack} onClick={() => void act(() => bridge.history('back', nativeId))}><Icon name="back" size={14} /></button>
        <button type="button" className="icon-btn" aria-label="Go forward" title="Forward (Alt+Right)" disabled={!navigation.canGoForward} onClick={() => void act(() => bridge.history('forward', nativeId))}><Icon name="forward" size={14} /></button>
        <button type="button" className="icon-btn" aria-label={navigation.loading || agent ? 'Stop' : 'Reload'} title={navigation.loading || agent ? 'Stop (Esc)' : 'Reload (Ctrl+R)'} disabled={!started.current} onClick={() => {
          if (agent) onAgentStop();
          else void act(() => bridge.history(navigation.loading ? 'stop' : 'reload', nativeId));
        }}><Icon name={navigation.loading || agent ? 'stop' : 'reload'} size={14} /></button>
      </div>}
      <div className="browser-address-wrap">
        <input ref={input} className="browser-address" type="text" aria-label="Address or search" placeholder="Search or enter an address" autoCapitalize="none" spellCheck={false} value={draft}
          aria-autocomplete="list" aria-controls={suggestions.length > 0 ? "browser-suggestions" : undefined} aria-activedescendant={activeHit >= 0 ? `browser-suggestion-${activeHit}` : undefined}
          onFocus={() => setFocused(true)} onBlur={() => { setFocused(false); setActiveHit(-1); editing.current = false; }}
          onChange={(event) => { editing.current = true; setDraft(event.target.value); setActiveHit(-1); }}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown' && suggestions.length) { event.preventDefault(); setActiveHit((activeHit + 1) % suggestions.length); }
            else if (event.key === 'ArrowUp' && suggestions.length) { event.preventDefault(); setActiveHit((activeHit - 1 + suggestions.length) % suggestions.length); }
            else if (event.key === 'Enter' && activeHit >= 0 && suggestions[activeHit]) { event.preventDefault(); choose(suggestions[activeHit].url); }
            else if (event.key === 'Escape') { setActiveHit(-1); setFocused(false); editing.current = false; }
          }} />
        <button type="submit" className="icon-btn browser-go" aria-label="Open" title="Open address (Enter)">
          <Icon name="forward" size={13} />
        </button>
        {navigation.loading && (
          <div className="browser-progress-bar" role="progressbar" aria-label="Loading page" aria-valuemin={0} aria-valuemax={100} aria-valuenow={progressPct}>
            <span style={{ width: `${progressPct}%` }} />
          </div>
        )}
        {suggestions.length > 0 && <div className="menu browser-suggest" id="browser-suggestions" role="listbox" aria-label="Suggestions from history and bookmarks">
          {suggestions.map((item, index) => <div key={item.url} id={`browser-suggestion-${index}`} role="option" aria-selected={index === activeHit}
            className="menu-item browser-suggestion" data-active={index === activeHit} onPointerDown={(event) => { event.preventDefault(); choose(item.url); }}>
            <Icon name={item.kind === 'bookmark' ? 'star' : 'clock'} size={14} />
            <span className="grow"><span className="browser-suggest-title">{item.title || siteLabel(item.url)}</span><span className="sub small"> {item.url}</span></span>
          </div>)}
        </div>}
      </div>
      <button type="button" className="icon-btn browser-star" aria-pressed={bookmarked} aria-label={bookmarked ? 'Remove bookmark' : 'Bookmark this page'} title={bookmarked ? 'Remove bookmark' : 'Bookmark this page'}
        disabled={!allowedBrowserUrl(tab.url) || (!!bridge && navigation.url !== tab.url)} onClick={() => onBookmark(navigation.title ?? '', navigation.favicon ?? '')}><Icon name="star" size={14} /></button>
      {zoomLevel !== 1 && <button type="button" className="btn sm" title="Reset zoom for this site" aria-label={`Zoom ${Math.round(zoomLevel * 100)} percent, reset`} onClick={() => zoom('reset')}>{Math.round(zoomLevel * 100)}%</button>}
      {navigation.loading && <span className="sr-only" role="status">Loading page</span>}
      {chat && <AnnotateButton annotate={annotate} ready={pageReady} />}
      <div className="browser-tools">
        <button type="button" className="icon-btn browser-tools-btn" aria-haspopup="menu" aria-expanded={menu} aria-label="Browser tools" title="Browser tools" onClick={() => setMenu(!menu)}>
          <Icon name="more" size={15} />{tools.activeDownloads > 0 && <span className="browser-badge" aria-label={`${tools.activeDownloads} downloading`}>{tools.activeDownloads}</span>}</button>
        {menu && <div ref={menuRef} className="menu browser-menu" role="menu" aria-label="Browser tools" onKeyDown={(event) => { if (event.key === 'Escape') setMenu(false); else onMenuKey(event, () => setMenu(false)); }}>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.find} title={desktopOnly('Find in page')} onClick={run(openFind)}><span className="grow">Find in page</span><span className="sub small">Ctrl+F</span></button>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.zoom} title={desktopOnly('Zoom')} onClick={run(() => zoom('in'))}><span className="grow">Zoom in</span><span className="sub small">Ctrl +</span></button>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.zoom} onClick={run(() => zoom('out'))}><span className="grow">Zoom out</span><span className="sub small">Ctrl -</span></button>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.zoom} onClick={run(() => zoom('reset'))}><span className="grow">Reset zoom</span><span className="sub small">Ctrl 0</span></button>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.print} title={desktopOnly('Print')} onClick={run(() => void act(async () => { await bridge?.print?.(nativeId); }))}><span className="grow">Print</span></button>
          <button type="button" role="menuitem" className="menu-item" disabled={!bridge?.devTools} title={desktopOnly('Developer tools')} onClick={run(() => void act(async () => { await bridge?.devTools?.(nativeId); }))}><span className="grow">Developer tools</span><span className="sub small">F12</span></button>
          <div className="menu-sep" role="separator" />
          <button type="button" role="menuitem" className="menu-item" onClick={run(tools.history)}><span className="grow">History</span></button>
          <button type="button" role="menuitem" className="menu-item" onClick={run(tools.downloads)}><span className="grow">Downloads</span>{tools.activeDownloads > 0 && <span className="sub small">{tools.activeDownloads} active</span>}</button>
          <button type="button" role="menuitem" className="menu-item" onClick={run(tools.toggleBar)}><span className="grow">{tools.bar ? 'Hide bookmarks bar' : 'Show bookmarks bar'}</span></button>
          <button type="button" role="menuitem" className="menu-item" onClick={run(tools.clear)}><span className="grow">Clear browsing data</span></button>
          {tab.url && <><div className="menu-sep" role="separator" />
            {bridge?.openExternal
              ? <button type="button" role="menuitem" className="menu-item" onClick={run(() => void act(() => bridge.openExternal!(tab.url)))}><span className="grow">Open in external browser</span></button>
              : <a role="menuitem" className="menu-item" href={tab.url} target="_blank" rel="noopener noreferrer" onClick={() => setMenu(false)}><span className="grow">Open in external browser</span></a>}</>}
        </div>}
      </div>
    </form>
    {findOpen && <div className="browser-toolbar browser-find" role="search" aria-label="Find in page">
      <input ref={findInput} className="browser-address" type="text" aria-label="Find in page" placeholder="Find in page" value={findText} autoFocus
        onChange={(event) => { setFindText(event.target.value); find(event.target.value); }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') { event.preventDefault(); if (findText) find(findText, !event.shiftKey, true); }
          else if (event.key === 'Escape') { event.preventDefault(); closeFind(); }
        }} />
      <span className="small faint" role="status">{!findText ? '' : matches && matches.matches > 0 ? `${matches.active} of ${matches.matches}` : 'No matches'}</span>
      <button type="button" className="icon-btn" aria-label="Previous result" title="Previous (Shift+Enter)" disabled={!findText} onClick={() => find(findText, false, true)}><Icon name="chevronUp" size={16} /></button>
      <button type="button" className="icon-btn" aria-label="Next result" title="Next (Enter)" disabled={!findText} onClick={() => find(findText, true, true)}><Icon name="chevronDown" size={16} /></button>
      <button type="button" className="icon-btn" aria-label="Close find" title="Close (Esc)" onClick={closeFind}><Icon name="close" size={16} /></button>
    </div>}
    {chat && <AnnotateBar annotate={annotate} />}
    {slow && <SlowNotice what="the page" hint="The site may be slow to respond." compact />}
    {agentSize && (
      <p className="browser-info browser-message" role="status">
        The agent shows this page at {agentSize.width} by {agentSize.height} pixels.{' '}
        <button type="button" className="btn sm" onClick={() => void act(async () => { await bridge?.act?.({ action: 'viewport', reset: true }, nativeId); setAgentSize(null); })}>Show at pane size</button>
      </p>
    )}
    {note && <p className={`${noteInfo ? 'browser-info' : 'error'} browser-message`} role={noteInfo ? 'status' : 'alert'}>{note} <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" onClick={() => setNote('')}><Icon name="close" size={15} /></button></p>}
    {error && (
      <BrowserErrorPage
        error={error}
        category={navigation.errorCategory}
        code={navigation.errorCode}
        failedUrl={retryUrl}
        onRetry={(url) => void load(url)}
        onSearch={(q) => void load(browserAddress(q))}
      />
    )}
    <div ref={host} className="browser-view-host" style={error ? { display: 'none' } : undefined}>
      {snapshot && <img className="browser-view-snapshot" src={snapshot} alt="" draggable={false} />}
      {!tab.url && !started.current && !error ? (
        <BrowserStartPage
          bookmarks={bookmarks}
          localServers={localServers}
          serversError={serversError}
          serversLoading={serversLoading}
          onRefreshServers={onRefreshServers}
          recentSites={recentSites}
          onOpen={(url) => void load(url)}
          onRemoveBookmark={onRemoveBookmark}
          onSearch={(raw) => {
            try { void load(browserAddress(raw)); } catch (cause) { setFailure(browserError(cause)); }
          }}
        />
      ) : !bridge && !error && (
        <EmptyState size="fill" icon={<Icon name="globe" size={28} />} title="Pages open in Noyce Desktop" reason="This device cannot embed the page because it lacks the isolated desktop browser. Open it in the system browser or use Noyce Desktop." />
      )}
    </div>
    {chat && <AnnotateTray annotate={annotate} chat={chat} />}
  </div>;
}

function BrowserStartPage({
  bookmarks,
  localServers,
  serversError,
  serversLoading,
  onRefreshServers,
  recentSites,
  onOpen,
  onRemoveBookmark,
  onSearch,
}: {
  bookmarks: Bookmark[];
  localServers: LocalServer[] | null;
  serversError: string;
  serversLoading: boolean;
  onRefreshServers: () => void;
  recentSites: Visit[];
  onOpen: (url: string) => void;
  onRemoveBookmark: (url: string) => void;
  onSearch: (input: string) => void;
}) {
  const [query, setQuery] = useState('');
  const previews = (localServers ?? []).filter((srv) => !srv.other);
  const others = (localServers ?? []).filter((srv) => srv.other);
  return (
    <div className="browser-start-page">
      <div className="browser-start-inner">
        <form
          className="browser-start-search"
          aria-label="Start page search or address"
          onSubmit={(event) => {
            event.preventDefault();
            if (query.trim()) onSearch(query);
          }}
        >
          <Icon name="search" size={16} />
          <input
            type="text"
            className="browser-start-input"
            aria-label="Search web or enter address"
            placeholder="Search Google or enter an address (e.g. localhost:3000)"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            autoCapitalize="none"
            spellCheck={false}
          />
          <button type="submit" className="icon-btn" aria-label="Search or open" disabled={!query.trim()}>
            <Icon name="forward" size={15} />
          </button>
        </form>

        <section className="browser-start-section" aria-label="Project previews">
          <div className="browser-start-head">
            <h3>Project previews</h3>
            <button type="button" className="icon-btn" aria-label="Refresh project previews" title="Refresh project previews" disabled={serversLoading} onClick={onRefreshServers}>
              <Icon name="refresh" size={13} />
            </button>
          </div>
          {previews.length === 0 ? (
            serversError ? <LoadError what="the project previews" reason={serversError} onRetry={onRefreshServers} compact />
              : localServers === null ? <SkRows n={2} />
                : <EmptyState size="inline" title="No project previews running." reason="Start a dev server from a chat or terminal in Noyce and it shows up here." />
          ) : (
            <div className="browser-start-grid">
              {previews.map((srv) => (
                <button key={srv.port} type="button" className="browser-start-card" onClick={() => onOpen(srv.url)}>
                  <span className="browser-srv-dot" aria-hidden="true" />
                  <span className="grow">
                    <span className="browser-start-title">{srv.project || `localhost:${srv.port}`}</span>
                    <span className="browser-start-sub">localhost:{srv.port}{srv.process ? ` · ${srv.process}` : ''}</span>
                  </span>
                  <Icon name="forward" size={13} />
                </button>
              ))}
            </div>
          )}
          {others.length > 0 && (
            <details className="browser-start-other">
              <summary>Other local ports ({others.length})</summary>
              <p className="faint small">Started outside Noyce. Many of these are not web pages.</p>
              <ul>
                {others.map((srv) => (
                  <li key={srv.port}>
                    <button type="button" className="link-btn" onClick={() => onOpen(srv.url)}>localhost:{srv.port}</button>
                    {srv.process && <span className="faint small"> {srv.process}</span>}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </section>

        <section className="browser-start-section" aria-label="Pinned bookmarks">
          <div className="browser-start-head">
            <h3>Bookmarks</h3>
          </div>
          {bookmarks.length === 0 ? (
            <EmptyState size="inline" title="No bookmarks yet." reason="Bookmark a page with the star button to pin it here." />
          ) : (
            <div className="browser-start-grid">
              {bookmarks.map((bm) => (
                <div key={bm.url} className="browser-start-card-wrap">
                  <button type="button" className="browser-start-card" title={bm.url} onClick={() => onOpen(bm.url)}>
                    <Favicon src={bm.favicon} />
                    <span className="grow">
                      <span className="browser-start-title">{bm.title || siteLabel(bm.url)}</span>
                      <span className="browser-start-sub">{siteLabel(bm.url)}</span>
                    </span>
                  </button>
                  <button
                    type="button"
                    className="icon-btn browser-start-unpin"
                    aria-label={`Remove bookmark: ${bm.title || siteLabel(bm.url)}`}
                    title="Remove bookmark"
                    onClick={() => onRemoveBookmark(bm.url)}
                  >
                    <Icon name="close" size={12} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </section>

        {recentSites.length > 0 && (
          <section className="browser-start-section" aria-label="Recent sites">
            <div className="browser-start-head">
              <h3>Recent</h3>
            </div>
            <div className="browser-start-grid">
              {recentSites.map((item) => (
                <button key={item.id} type="button" className="browser-start-card" title={item.url} onClick={() => onOpen(item.url)}>
                  <Favicon src={item.favicon} />
                  <span className="grow">
                    <span className="browser-start-title">{item.title || siteLabel(item.url)}</span>
                    <span className="browser-start-sub">{siteLabel(item.url)}</span>
                  </span>
                </button>
              ))}
            </div>
          </section>
        )}
      </div>
    </div>
  );
}

function BrowserErrorPage({
  error,
  category,
  code,
  failedUrl,
  onRetry,
  onSearch,
}: {
  error: string;
  category?: string;
  code?: string;
  failedUrl: string;
  onRetry: (url: string) => void;
  onSearch: (query: string) => void;
}) {
  const info = classifyBrowserError(error, category, code);
  const [countdown, setCountdown] = useState(info.autoRetrySec);
  const [autoCancelled, setAutoCancelled] = useState(false);

  useEffect(() => {
    setCountdown(info.autoRetrySec);
    setAutoCancelled(false);
  }, [info.category, info.code, info.autoRetrySec, failedUrl]);

  useEffect(() => {
    if (info.autoRetrySec <= 0 || autoCancelled || !failedUrl) return;
    if (countdown <= 0) {
      onRetry(failedUrl);
      return;
    }
    const timer = window.setTimeout(() => setCountdown((c) => c - 1), 1000);
    return () => window.clearTimeout(timer);
  }, [info.autoRetrySec, autoCancelled, countdown, failedUrl, onRetry]);

  useEffect(() => {
    if (info.category !== 'offline' || !failedUrl) return;
    const onOnline = () => onRetry(failedUrl);
    window.addEventListener('online', onOnline);
    return () => window.removeEventListener('online', onOnline);
  }, [info.category, failedUrl, onRetry]);

  const iconName = info.category === 'offline' ? 'wifi-off'
    : info.category === 'refused' ? 'server'
    : info.category === 'dns' ? 'globe'
    : info.category === 'ssl' ? 'lock'
    : info.category === 'timeout' ? 'clock'
    : 'alert-triangle';

  return (
    <div className="browser-error-page" role="region" aria-label={info.title} data-category={info.category}>
      <div className="browser-error-card">
        <div className="browser-error-icon" aria-hidden="true">
          <Icon name={iconName} size={26} />
        </div>
        <h2 className="browser-error-title">{info.title}</h2>
        <p className="browser-error-hint">{info.hint}</p>
        {failedUrl && <div className="browser-error-url">{failedUrl}</div>}
        {info.code && <div className="browser-error-code">{info.code}</div>}
        <div className="browser-error-actions">
          {failedUrl && (
            <button type="button" className="btn primary" onClick={() => onRetry(failedUrl)}>
              <Icon name="reload" size={14} />
              <span>Retry</span>
            </button>
          )}
          {info.category === 'dns' && failedUrl && (
            <button type="button" className="btn outline" onClick={() => onSearch(siteLabel(failedUrl))}>
              <Icon name="search" size={14} />
              <span>Search web</span>
            </button>
          )}
          {info.autoRetrySec > 0 && !autoCancelled && failedUrl && (
            <div className="browser-error-auto">
              <span>Retrying in {countdown}s</span>
              <button type="button" className="btn sm ghost" onClick={() => setAutoCancelled(true)}>Cancel</button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/**
 * A site's icon. The desktop hands it over as a data URL read through the browser's own profile; anything
 * else, a missing icon or one that fails to load shows a plain globe, never a broken image.
 */
export function Favicon({ src }: { src?: string }) {
  const [failed, setFailed] = useState('');
  const usable = !!src && src.startsWith('data:image/') && failed !== src;
  return usable
    ? <img className="browser-favicon" src={src} alt="" width={14} height={14} onError={() => setFailed(src)} />
    : <span className="browser-favicon browser-favicon-globe" aria-hidden="true"><Icon name="globe" size={14} /></span>;
}

/** What the Overview's Browser row shows for a chat: the page in the open tab and the notes not sent yet. */
export type BrowserStatus = { url: string; notes: number; open: boolean; /** Tabs in this chat's browser panes, summed by browserStatus. */ tabs?: number };
const statuses = new Map<string, Map<string, BrowserStatus>>();
const STATUS_EVENT = 'noyce:browser-status';
function publishStatus(chatId: string, tabId: string, status: BrowserStatus | null) {
  const forChat = statuses.get(chatId) ?? new Map<string, BrowserStatus>();
  const before = JSON.stringify(forChat.get(tabId) ?? null);
  if (status) forChat.set(tabId, status); else forChat.delete(tabId);
  statuses.set(chatId, forChat);
  if (before !== JSON.stringify(status)) window.dispatchEvent(new Event(STATUS_EVENT));
}
export function browserStatus(chatId: string): BrowserStatus | null {
  const list = [...(statuses.get(chatId)?.values() ?? [])];
  if (!list.length) return null;
  const shown = list.find((item) => item.open && item.url) ?? list.find((item) => item.url);
  return { url: shown?.url ?? '', notes: list.reduce((sum, item) => sum + item.notes, 0), open: list.some((item) => item.open), tabs: list.length };
}
export function useBrowserStatus(chatId: string): BrowserStatus | null {
  const [status, setStatus] = useState(() => browserStatus(chatId));
  useEffect(() => {
    const update = () => setStatus((current) => { const next = browserStatus(chatId); return JSON.stringify(next) === JSON.stringify(current) ? current : next; });
    update();
    window.addEventListener(STATUS_EVENT, update);
    return () => window.removeEventListener(STATUS_EVENT, update);
  }, [chatId]);
  return status;
}

function PageHeader({ title, onBack, children }: { title: string; onBack: () => void; children?: ReactNode }) {
  return <header className="browser-page-head">
    <button type="button" className="btn sm" onClick={onBack}><Icon name="back" size={14} />Back to page</button>
    <h2 className="grow">{title}</h2>{children}
  </header>;
}

function HistoryPanel({ library, onOpen, onClear, onBack }: { library: Library; onOpen: (url: string) => void; onClear: () => void; onBack: () => void }) {
  const [query, setQuery] = useState('');
  const [entries, setEntries] = useState<Visit[] | null>(null);
  const [problem, setProblem] = useState('');
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let alive = true;
    const timer = window.setTimeout(() => {
      library({ action: 'list', query: query.trim() })
        .then((reply) => { if (alive) { setProblem(''); setEntries(Array.isArray(reply.entries) ? reply.entries as Visit[] : []); } })
        .catch((cause: unknown) => { if (alive) setProblem(`Could not load your history. ${browserError(cause)} Check that Noyce is running, then retry.`); });
    }, query ? 150 : 0);
    return () => { alive = false; clearTimeout(timer); };
  }, [query, attempt]); // eslint-disable-line react-hooks/exhaustive-deps
  const groups = groupHistory(entries ?? [], Date.now());
  return <section className="browser-page" aria-label="History">
    <PageHeader title="History" onBack={onBack}><button type="button" className="btn sm" onClick={onClear}>Clear browsing data</button></PageHeader>
    <div className="browser-toolbar"><input className="browser-address" type="search" aria-label="Search history" placeholder="Search history by title or address" value={query} onChange={(event) => setQuery(event.target.value)} /></div>
    <div className="browser-page-body">
      {problem && <p className="error browser-message" role="alert">{problem} <button type="button" className="btn sm" onClick={() => setAttempt(attempt + 1)}>Retry</button></p>}
      {!problem && entries === null && <SkRows n={6} />}
      {!problem && entries?.length === 0 && <EmptyState size="fill" title={query ? 'No pages match this search' : 'No history yet'} reason={query ? 'Try a different word or part of the address.' : 'Pages you open in the browser show here.'} />}
      {groups.map((group) => <div key={group.label} className="browser-history-group">
        <h3 className="label">{group.label}</h3>
        {group.entries.map((entry) => <button key={entry.id} type="button" className="menu-item browser-history-row" onClick={() => onOpen(entry.url)}>
          <Favicon src={entry.favicon} />
          <span className="grow"><span className="browser-suggest-title">{entry.title || siteLabel(entry.url)}</span><span className="sub small"> {entry.url}</span></span>
          <span className="sub small">{new Date(entry.time).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })}</span>
        </button>)}
      </div>)}
    </div>
  </section>;
}

function DownloadsPanel({ bridge, profileId, onBack }: { bridge?: BrowserBridge; profileId: string; onBack: () => void }) {
  const [read, setItems] = useState<Download[] | null>(null);
  const items = read ?? [];
  const [problem, setProblem] = useState('');
  useEffect(() => {
    if (!bridge?.downloads) return;
    let alive = true;
    const poll = () => bridge.downloads!(profileId).then((list) => { if (alive) setItems(list); }).catch((cause: unknown) => { if (alive) setProblem(`Could not read your downloads. ${browserError(cause)} Close and reopen the browser, then try again.`); });
    void poll();
    const timer = window.setInterval(() => void poll(), 500);
    return () => { alive = false; clearInterval(timer); };
  }, [bridge, profileId]);
  const act = (action: () => Promise<unknown>) => { setProblem(''); void action().catch((cause: unknown) => setProblem(browserError(cause))); };
  return <section className="browser-page" aria-label="Downloads">
    <PageHeader title="Downloads" onBack={onBack}>
      {bridge?.clearFinishedDownloads && <button type="button" className="btn sm" disabled={!items.some((item) => item.state !== 'progressing')} onClick={() => act(() => bridge.clearFinishedDownloads!(profileId))}>Clear finished</button>}
    </PageHeader>
    <div className="browser-page-body">
      {problem && <p className="error browser-message" role="alert">{problem}</p>}
      {!bridge?.downloads && <EmptyState size="fill" title="Downloads need Noyce Desktop" reason="Open this page in the desktop app to save files." />}
      {bridge?.downloads && read === null && !problem && <SkRows n={3} />}
      {read?.length === 0 && !problem && <EmptyState size="fill" title="No downloads yet" reason="Files you save from a page show here with their progress." />}
      {items.map((item) => <div key={item.id} className="browser-download" role="group" aria-label={item.name}>
        <div className="grow">
          <div className="browser-suggest-title">{item.name}</div>
          <div className="small faint" role="status">{downloadStatus(item)}</div>
          {item.state === 'progressing' && <div className="browser-progress" role="progressbar" aria-label={`Progress of ${item.name}`} aria-valuemin={0} aria-valuemax={100}
            aria-valuenow={item.total > 0 ? Math.floor((item.received / item.total) * 100) : undefined}><span style={{ width: item.total > 0 ? `${Math.min(100, (item.received / item.total) * 100)}%` : '30%' }} /></div>}
        </div>
        {item.state === 'progressing' && <button type="button" className="btn sm outline" onClick={() => act(() => bridge!.cancelDownload!(item.id, profileId))}>Cancel</button>}
        {item.state === 'completed' && <button type="button" className="btn sm outline" onClick={() => act(() => bridge!.openDownload!(item.id, profileId))}>Open</button>}
        <button type="button" className="btn sm" onClick={() => act(() => bridge!.showDownload!(item.id, profileId))}>Show in folder</button>
      </div>)}
    </div>
  </section>;
}

function ClearDataDialog({ source, library, bridge, profileId, onDone, onCancel }: { source: Source; library: Library; bridge?: BrowserBridge; profileId: string; onDone: (message: string) => void; onCancel: () => void }) {
  const [range, setRange] = useState<'hour' | 'day' | 'week' | 'all'>('hour');
  const [history, setHistory] = useState(true);
  const [cookies, setCookies] = useState(false);
  const [cache, setCache] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const inCopies = Boolean(useChatCopies(source.desktop).status?.copies.length);
  const cancel = useRef<HTMLButtonElement>(null);
  // A ref, so a new onCancel from the parent does not move focus back to Cancel.
  const cancelled = useRef(onCancel);
  cancelled.current = onCancel;
  useEffect(() => {
    cancel.current?.focus();
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') cancelled.current(); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  const ranges = [['hour', 'Last hour'], ['day', 'Last 24 hours'], ['week', 'Last 7 days'], ['all', 'All time']] as const;
  const confirm = async () => {
    setBusy(true);
    setProblem('');
    const since = clearCutoff(range, Date.now());
    try {
      if (history) await library({ action: 'clear', since });
      if ((cookies || cache) && bridge?.clearData) await bridge.clearData({ since, cookies, cache }, profileId);
      onDone('Browsing data cleared.');
    } catch (cause) {
      setBusy(false);
      setProblem(`Could not clear browsing data. ${browserError(cause)} Nothing else was removed. Try again, or restart Noyce if it keeps failing.`);
    }
  };
  const toggle = (label: string, value: boolean, set: (value: boolean) => void, hint: string, disabled = false) => <div className="set-row browser-clear-row">
    <div className="grow"><div id={`clear-${label.toLowerCase().replace(/\s+/g, '-')}`}>{label}</div><div className="small faint">{hint}</div></div>
    <button type="button" role="switch" className="switch" aria-checked={value} aria-labelledby={`clear-${label.toLowerCase().replace(/\s+/g, '-')}`} disabled={disabled} onClick={() => set(!value)}><span /></button>
  </div>;
  return createPortal(<div className="modal-backdrop browser-clear-backdrop" onPointerDown={(event) => { if (event.target === event.currentTarget) onCancel(); }}>
    <div className="modal confirm browser-clear" role="alertdialog" aria-modal="true" aria-labelledby="clear-title" aria-describedby="clear-body">
      <h2 id="clear-title">Clear browsing data</h2>
      <p id="clear-body">This removes the selected data from the Noyce browser only. Your Chrome and the rest of Noyce are not touched. It cannot be undone.</p>
      <div className="browser-ranges" role="group" aria-label="Time range">
        {ranges.map(([value, text]) => <button key={value} type="button" className="btn sm outline" aria-pressed={range === value} onClick={() => setRange(value)}>{text}</button>)}
      </div>
      {toggle('Browsing history', history, setHistory, `Pages you visited and their titles.${inCopies ? ' Older ones may still be in the copies of your chats, which you can delete in Settings > About.' : ''}`)}
      {toggle('Cookies and site data', cookies, setCookies, bridge?.clearData ? 'Signs you out of sites. Sign-ins from before this version cannot be limited to a time range and stay unless you pick All time.' : 'Needs Noyce Desktop.', !bridge?.clearData)}
      {toggle('Cached files', cache, setCache, bridge?.clearData ? 'Saved copies of pages and images. Any range clears the whole cache.' : 'Needs Noyce Desktop.', !bridge?.clearData)}
      {problem && <p className="error" role="alert">{problem}</p>}
      <div className="confirm-actions">
        <button type="button" ref={cancel} className="btn outline lg" onClick={onCancel}>Cancel</button>
        <button type="button" className="btn danger-solid lg" disabled={busy || !(history || cookies || cache)} onClick={() => void confirm()}>{busy ? 'Clearing...' : 'Clear data'}</button>
      </div>
    </div>
  </div>, document.body);
}
