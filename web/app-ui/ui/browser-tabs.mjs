const limit = 9;
const addressError = 'Could not open this address because it is invalid or uses an unsupported protocol. Enter an HTTP or HTTPS address without credentials, or type a search.';

/** @param {unknown} value @returns {value is string} */
export function allowedBrowserUrl(value) {
  if (typeof value !== 'string' || value.length > 2048 || !/^https?:\/\//i.test(value)) return false;
  try {
    const url = new URL(value);
    return !!url.hostname && !url.username && !url.password;
  } catch {
    return false;
  }
}

/** @param {string} input */
export function browserAddress(input) {
  const value = input.trim();
  const local = /^(localhost|127(?:\.\d{1,3}){3}|\[::1\])(?=[:/?#]|$)/i.test(value);
  const host = /^(?:[\w-]+\.)+[\w-]+(?=[:/?#]|$)/.test(value);
  const scheme = /^[a-z][a-z0-9+.-]*:/i.test(value);
  const target = local ? 'http://' + value
    : host ? 'https://' + value
    : scheme ? value
    : 'https://www.google.com/search?' + new URLSearchParams({ q: value });
  if (!value || !allowedBrowserUrl(target)) throw new Error(addressError);
  return new URL(target).href;
}

/** @typedef {{ id: string, url: string }} BrowserTab */

/** @param {{ tabs?: unknown, active?: unknown } | null} saved */
export function restoreBrowserTabs(saved) {
  /** @type {BrowserTab[]} */
  const tabs = [];
  if (Array.isArray(saved?.tabs)) {
    for (const tab of saved.tabs.slice(0, limit)) {
      if (typeof tab?.id === 'string' && /^[\w-]{1,40}$/.test(tab.id)
        && (tab.url === '' || allowedBrowserUrl(tab.url)) && !tabs.some(({ id }) => id === tab.id)) {
        tabs.push({ id: tab.id, url: tab.url });
      }
    }
  }
  return { tabs, active: tabs.find(({ id }) => id === saved?.active)?.id ?? tabs[0]?.id ?? '' };
}

/** @template {BrowserTab} T @param {T[]} tabs @param {string} id @param {number} offset */
export function moveBrowserTab(tabs, id, offset) {
  const from = tabs.findIndex((tab) => tab.id === id);
  const to = from + offset;
  if (from < 0 || to < 0 || to >= tabs.length) return tabs;
  const next = [...tabs];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

/** @template {BrowserTab} T @param {T[]} tabs @param {string} fromId @param {string} toId */
export function reorderBrowserTab(tabs, fromId, toId) {
  if (!fromId || !toId || fromId === toId) return tabs;
  const from = tabs.findIndex((tab) => tab.id === fromId);
  const to = tabs.findIndex((tab) => tab.id === toId);
  if (from < 0 || to < 0) return tabs;
  const next = [...tabs];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

const hour = 3_600_000;
const ranges = { hour, day: 24 * hour, week: 7 * 24 * hour };

/** Earliest time to clear for a range; 0 means all time. @param {string} range @param {number} now */
export function clearCutoff(range, now) {
  if (range === 'all') return 0;
  if (!(range in ranges)) throw new Error('Could not clear browsing data because the time range is unknown. Choose last hour, last day, last week or all time.');
  return now - ranges[/** @type {'hour'|'day'|'week'} */ (range)];
}

/** @typedef {{ id: string, url: string, title: string, favicon: string, time: number }} Visit */
/** @typedef {{ url: string, title: string, favicon: string, time: number }} Bookmark */

/**
 * Address-bar suggestions: bookmarks first, then recent history, without duplicates.
 * @param {string} draft @param {Visit[]} history @param {Bookmark[]} bookmarks @param {number} [max]
 * @returns {{ url: string, title: string, favicon: string, kind: 'bookmark' | 'history' }[]}
 */
export function suggestAddresses(draft, history, bookmarks, max = 6) {
  const needle = draft.trim().toLowerCase();
  if (!needle) return [];
  const seen = new Set();
  const out = [];
  for (const [kind, list] of /** @type {const} */ ([['bookmark', bookmarks], ['history', history]])) {
    for (const item of list) {
      if (out.length >= max) return out;
      if (!allowedBrowserUrl(item.url) || seen.has(item.url)) continue;
      if (!item.url.toLowerCase().includes(needle) && !item.title.toLowerCase().includes(needle)) continue;
      seen.add(item.url);
      out.push({ url: item.url, title: item.title, favicon: item.favicon, kind });
    }
  }
  return out;
}

/** History split into Today, Yesterday and dated groups, newest first. @param {Visit[]} entries @param {number} now */
export function groupHistory(entries, now) {
  const day = (/** @type {number} */ time) => { const d = new Date(time); return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime(); };
  const today = day(now);
  /** @type {{ label: string, entries: Visit[] }[]} */
  const groups = [];
  for (const entry of entries) {
    const start = day(entry.time);
    const label = start === today ? 'Today' : start === day(today - 1) ? 'Yesterday'
      : new Date(start).toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' });
    const last = groups[groups.length - 1];
    if (last?.label === label) last.entries.push(entry); else groups.push({ label, entries: [entry] });
  }
  return groups;
}

/** @param {number} bytes */
export function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

/** @param {{ state: string, received: number, total: number }} download */
export function downloadStatus({ state, received, total }) {
  if (state === 'completed') return `Done, ${formatBytes(received)}`;
  if (state === 'cancelled') return 'Cancelled';
  if (state === 'interrupted') return 'Failed because the connection or disk stopped the transfer. Retry the download from the page or free disk space.';
  return total > 0 ? `${Math.min(100, Math.floor((received / total) * 100))}% of ${formatBytes(total)}` : `${formatBytes(received)} downloaded`;
}

/** @param {string} url */
export function siteLabel(url) {
  if (!url) return 'New tab';
  try { return new URL(url).host; } catch { return 'New tab'; }
}

/** @param {{ url: string, title: string, favicon: string }} tab @param {number} time @returns {Bookmark | null} */
export function bookmarkFor(tab, time) {
  if (!allowedBrowserUrl(tab.url)) return null;
  return { url: tab.url, title: tab.title || siteLabel(tab.url), favicon: tab.favicon, time };
}

/** Small layers and menus the page view must not cover, by what they are. */
const coverSelector = '.modal-backdrop, dialog[open], [aria-modal="true"], [role="dialog"], [role="alertdialog"], [role="menu"], [role="tooltip"], '
  + '[popover], .menu, .add-pane-menu, .side-toolbar, .ask-peek, details[open] > :not(summary), .chat-workspace[data-resizing="true"]';

/** @param {{ x: number, y: number, right: number, bottom: number, width: number, height: number }} rect @param {{ x: number, y: number, right: number, bottom: number }} bounds */
const overlaps = (rect, bounds) => rect.width > 0 && rect.height > 0 && rect.x < bounds.right && rect.right > bounds.x
  && rect.y < bounds.bottom && rect.bottom > bounds.y;

/** Where a layer of any kind is looked for, as parts of the page area's width and height. */
const PROBES = [0.1, 0.5, 0.9];

/**
 * Whether app UI overlaps the page area. The page is a native view drawn above the whole app, so
 * it is hidden while anything would be under it: a known kind of small layer, or whatever else the
 * browser finds on top of the area.
 * @param {Element} target
 * @param {ParentNode & Partial<Pick<Document, 'elementFromPoint'>>} [root]
 * @param {(element: Element) => { visibility: string, position: string }} [styleOf]
 */
export function paneCovered(target, root = document, styleOf = (element) => getComputedStyle(element)) {
  const bounds = target.getBoundingClientRect();
  const known = [...root.querySelectorAll(coverSelector)].some((element) => {
    // A closed <details> still lays out its popup (Chromium hides it with content-visibility, not
    // display), so a closed menu has a real size although nothing is drawn. Counting it kept the page
    // hidden behind the closed chat menus of the sidebar rows, leaving the page area blank.
    if (element.closest('details:not([open])')) return false;
    if (typeof element.checkVisibility === 'function' && !element.checkVisibility({ visibilityProperty: true })) return false;
    const style = styleOf(element);
    if (style.visibility === 'hidden' || (element.parentElement?.matches('details')
      && style.position !== 'absolute' && style.position !== 'fixed')) return false;
    return overlaps(element.getBoundingClientRect(), bounds);
  });
  if (known || !root.elementFromPoint) return known;
  const own = target.closest('.browser-tab-page') ?? target;
  return PROBES.some((across) => PROBES.some((down) => {
    const top = root.elementFromPoint?.(bounds.x + bounds.width * across, bounds.y + bounds.height * down);
    return Boolean(top) && !own.contains(top ?? null) && !top?.contains(target) && !top?.closest('.toast');
  }));
}

/**
 * The page area above any notice. A notice can stay for long, so the page ends above it and goes on.
 * @template {{ x: number, y: number, width: number, height: number }} T
 * @param {T} area @param {ParentNode} [root] @returns {T}
 */
export function aboveNotices(area, root = document) {
  const bounds = { ...area, right: area.x + area.width, bottom: area.y + area.height };
  const tops = [...root.querySelectorAll('.toast')].map((note) => note.getBoundingClientRect())
    .filter((rect) => overlaps(rect, bounds)).map((rect) => Math.floor(rect.y));
  return tops.length ? { ...area, height: Math.max(0, Math.min(...tops) - area.y) } : area;
}

/** @typedef {{ id: string, url: string, request?: number, hidden?: boolean }} BrowserView */

/**
 * Browser panes after Close preview. The pane is hidden, not removed: its tabs and their pages stay
 * as they were, and the next Browser preview shows them again.
 * @template {BrowserView} T @param {T[]} views @param {string} id @returns {T[]}
 */
export function hideBrowserView(views, id) {
  return views.map((view) => view.id === id && !view.hidden ? { ...view, hidden: true } : view);
}

/**
 * Browser panes after opening the browser: the pane with `id` (else the first) is shown again, with
 * the address as a new request when there is one. A new pane with `id` is added when there is none
 * yet, or when `fresh` asks for another pane.
 * @param {BrowserView[]} views @param {string | undefined} url @param {string} id @param {boolean} [fresh] @returns {BrowserView[]}
 */
export function showBrowserView(views, url, id, fresh = false) {
  const existing = fresh ? undefined : views.find((view) => view.id === id) ?? views[0];
  if (!existing) return [...views, { id, url: url ?? '' }];
  return views.map((view) => view !== existing ? view
    : url !== undefined ? { id: view.id, url, request: (view.request ?? 0) + 1 }
      : view.hidden ? { ...view, hidden: false } : view);
}

/** How long the steady agent indicator stays up after an action finishes while the chat still runs. */
export const AGENT_GRACE_MS = 5000;

/** Constant strip reserved below the native view while the floating agent pill is visible. */
export const AGENT_STRIP_PX = 44;

/**
 * Compute native view bounds, reserving a constant strip while the agent pill is visible so
 * consecutive agent actions never shift the view.
 * @param {{ x: number, y: number, width: number, height: number }} host
 * @param {boolean} agentActive
 * @returns {{ x: number, y: number, width: number, height: number }}
 */
export function browserViewBounds(host, agentActive) {
  return {
    x: host.x,
    y: host.y,
    width: host.width,
    height: Math.max(0, host.height - (agentActive ? AGENT_STRIP_PX : 0)),
  };
}

/**
 * Whether to keep the steady agent indicator up for the grace window after an action completes.
 * @param {{ stopped?: boolean, error?: string, result?: unknown }} reply
 * @param {string} chatState
 * @returns {boolean}
 */
export function shouldKeepAgentToast(reply, chatState) {
  return 'result' in reply && chatState === 'running';
}

/**
 * Classifies browser load errors into structured display copy and retry behavior.
 * @param {string} [message]
 * @param {string} [category]
 * @param {string} [code]
 */
export function classifyBrowserError(message = '', category = '', code = '') {
  const raw = String(message || '');
  const cat = category
    || (/offline|ERR_INTERNET_DISCONNECTED|ERR_NETWORK_CHANGED|ERR_ADDRESS_UNREACHABLE/i.test(raw) ? 'offline'
      : /ERR_CONNECTION_REFUSED|nothing is listening|Start the development server/i.test(raw) ? 'refused'
      : /ERR_NAME_NOT_RESOLVED|host name could not be found/i.test(raw) ? 'dns'
      : /ERR_CERT_|ERR_SSL_|certificate/i.test(raw) ? 'ssl'
      : /ERR_.*TIMED_OUT|too long to respond/i.test(raw) ? 'timeout'
      : /ERR_ABORTED|interrupted/i.test(raw) ? 'aborted'
      : 'generic');
  const detectedCode = code || (/ERR_[A-Z0-9_]+/.exec(raw)?.[0] ?? '');
  switch (cat) {
    case 'offline':
      return {
        category: 'offline',
        code: detectedCode || 'ERR_INTERNET_DISCONNECTED',
        title: 'You are offline',
        hint: 'Check your Wi-Fi or Ethernet connection. Noyce will retry automatically when you come back online.',
        retryable: true,
        autoRetrySec: 0,
      };
    case 'refused':
      return {
        category: 'refused',
        code: detectedCode || 'ERR_CONNECTION_REFUSED',
        title: 'Local server is not running',
        hint: 'Nothing is listening at this address yet. Start your dev server or wait for the automatic retry.',
        retryable: true,
        autoRetrySec: 5,
      };
    case 'dns':
      return {
        category: 'dns',
        code: detectedCode || 'ERR_NAME_NOT_RESOLVED',
        title: 'Site cannot be reached',
        hint: 'The domain name could not be resolved. Check the spelling or search for it instead.',
        retryable: true,
        autoRetrySec: 0,
      };
    case 'ssl':
      return {
        category: 'ssl',
        code: detectedCode || 'ERR_CERT_AUTHORITY_INVALID',
        title: 'Connection is not secure',
        hint: 'The security certificate for this site could not be verified.',
        retryable: true,
        autoRetrySec: 0,
      };
    case 'timeout':
      return {
        category: 'timeout',
        code: detectedCode || 'ERR_TIMED_OUT',
        title: 'Site took too long to respond',
        hint: 'The server did not reply in time. Check that it is healthy and retry.',
        retryable: true,
        autoRetrySec: 0,
      };
    case 'aborted':
      return {
        category: 'aborted',
        code: detectedCode || 'ERR_ABORTED',
        title: 'Navigation was interrupted',
        hint: 'Loading stopped before the page finished opening.',
        retryable: true,
        autoRetrySec: 0,
      };
    default:
      return {
        category: 'generic',
        code: detectedCode,
        title: 'Could not open this page',
        hint: raw || 'Check the address and connection, then try again.',
        retryable: true,
        autoRetrySec: 0,
      };
  }
}

/**
 * Returns unique recent sites (deduped by origin + pathname, newest first) for the Start Page.
 * @param {Visit[]} visits
 * @param {number} [limitCount]
 * @returns {Visit[]}
 */
export function dedupeRecentSites(visits, limitCount = 8) {
  const sorted = [...(Array.isArray(visits) ? visits : [])].sort((a, b) => (b.time || 0) - (a.time || 0));
  const seen = new Set();
  /** @type {Visit[]} */
  const out = [];
  for (const item of sorted) {
    if (!allowedBrowserUrl(item?.url)) continue;
    let key = item.url;
    try {
      const u = new URL(item.url);
      key = `${u.origin}${u.pathname}`;
    } catch { /* fallback to full url */ }
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(item);
    if (out.length >= limitCount) break;
  }
  return out;
}
