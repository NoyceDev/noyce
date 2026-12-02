import { BROWSER_PARTITION, contextMenuItems, shortcutFor, type MenuItem, type ZoomStore } from './browser-profile';
import type { BrowserWindow, Rectangle, WebContentsView as WebContentsViewType } from 'electron';

export interface BrowserBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface InspectedElement {
  selector: string;
  tagName: string;
  markup: string;
  styles: Record<string, string>;
  rect: BrowserBounds;
  screenshotDataUrl?: string;
}

/** Every workspace browses in the one dedicated, persistent profile, separate from the app's own session and from the user's Chrome. */
export function workspacePartition(_workspaceKey?: string): string {
  return BROWSER_PARTITION;
}

/** Something the page asked the app to do, delivered with the next state poll. */
export type BrowserEvent = { kind: 'tab'; url: string } | { kind: 'find' } | { kind: 'notice'; message: string };

export interface BrowserHooks {
  zoom?: ZoomStore;
  /** Show a native menu above the page; resolves with the chosen action or null. */
  popupMenu?: (items: MenuItem[]) => Promise<string | null>;
  writeClipboard?: (text: string) => void;
}

export interface BrowserState {
  url: string; loading: boolean; canGoBack: boolean; canGoForward: boolean; error: string;
  title: string; favicon: string; zoom: number;
  find: { query: string; matches: number; active: number };
  events: BrowserEvent[];
}

/** Only http/https URLs without embedded credentials are permitted in the embedded browser. */
export function isAllowedBrowserNavigation(input: unknown): input is string {
  if (typeof input !== 'string' || input.length > 2048 || !/^https?:\/\//i.test(input)) return false;
  try {
    const url = new URL(input);
    return (url.protocol === 'https:' || url.protocol === 'http:') && !url.username && !url.password && url.hostname !== '';
  } catch {
    return false;
  }
}

/** Strictly isolated WebPreferences: zero preload, zero Node access, sandboxed. */
export function isolatedBrowserWebPreferences(workspaceKey: string): Electron.WebPreferences {
  return {
    partition: workspacePartition(workspaceKey),
    contextIsolation: true,
    nodeIntegration: false,
    sandbox: true,
    webSecurity: true,
    allowRunningInsecureContent: false,
    preload: undefined,
  };
}

export function clampBrowserBounds(raw: unknown): BrowserBounds | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const x = Number(r.x);
  const y = Number(r.y);
  const width = Number(r.width);
  const height = Number(r.height);
  if (![x, y, width, height].every(Number.isFinite)) return null;
  return {
    x: Math.max(0, Math.round(x)),
    y: Math.max(0, Math.round(y)),
    width: Math.max(120, Math.min(4096, Math.round(width))),
    height: Math.max(120, Math.min(4096, Math.round(height))),
  };
}

export function sanitizeInspectedElement(raw: unknown): InspectedElement | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  const selector = String(obj.selector ?? '').slice(0, 256).trim();
  const tagName = String(obj.tagName ?? '').slice(0, 32).toLowerCase().trim();
  if (!selector || !tagName) return null;
  const rawMarkup = String(obj.markup ?? '').replace(/<script[\s\S]*?>[\s\S]*?<\/script>/gi, '');
  const markup = rawMarkup.slice(0, 1500);
  const styles: Record<string, string> = {};
  if (obj.styles && typeof obj.styles === 'object') {
    for (const [k, v] of Object.entries(obj.styles as Record<string, unknown>).slice(0, 16)) {
      if (typeof v === 'string' && v.length > 0) styles[k.slice(0, 32)] = v.slice(0, 128);
    }
  }
  const rect = clampBrowserBounds(obj.rect) ?? { x: 0, y: 0, width: 120, height: 120 };
  return { selector, tagName, markup, styles, rect };
}

const DESIGN_MODE_ENABLE_SCRIPT = `(() => {
  if (window.__gnomcodeDesignMode) return true;
  const state = { enabled: true, last: null };
  const cssPath = (el) => {
    const parts = [];
    let cur = el;
    while (cur && cur.nodeType === 1 && parts.length < 5) {
      let part = cur.tagName.toLowerCase();
      if (cur.id) { parts.unshift(part + '#' + cur.id); break; }
      const cls = Array.from(cur.classList || []).slice(0, 2).join('.');
      if (cls) part += '.' + cls;
      parts.unshift(part);
      cur = cur.parentElement;
    }
    return parts.join(' > ');
  };
  const onClick = (e) => {
    if (!state.enabled) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.target;
    if (!(el instanceof Element)) return;
    const cs = getComputedStyle(el);
    const r = el.getBoundingClientRect();
    state.last = {
      selector: cssPath(el),
      tagName: el.tagName.toLowerCase(),
      markup: el.outerHTML.slice(0, 1500),
      styles: {
        display: cs.display, position: cs.position, width: cs.width, height: cs.height,
        color: cs.color, backgroundColor: cs.backgroundColor, fontSize: cs.fontSize, fontFamily: cs.fontFamily
      },
      rect: { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) }
    };
  };
  document.addEventListener('click', onClick, true);
  window.__gnomcodeDesignMode = { state, dispose: () => document.removeEventListener('click', onClick, true) };
  return true;
})();`;

export class EmbeddedBrowserController {
  private view: WebContentsViewType | null = null;
  private workspaceKey = 'default';
  private navigation = 0;
  private error = '';
  private favicon = '';
  private events: BrowserEvent[] = [];
  private find = { query: '', matches: 0, active: 0 };

  constructor(
    private readonly host: BrowserWindow,
    private readonly createView: (opts: Electron.WebContentsViewConstructorOptions) => WebContentsViewType,
    private readonly hooks: BrowserHooks = {},
  ) {}

  private queue(event: BrowserEvent): void {
    if (this.events.length < 20) this.events.push(event);
  }

  async open(workspaceKey: string, url: string, bounds: BrowserBounds): Promise<{ url: string; partition: string }> {
    if (!isAllowedBrowserNavigation(url)) throw new Error('Could not open the page because its protocol or credentials are unsupported. Enter an HTTP or HTTPS address without credentials.');
    if (this.view && this.workspaceKey !== workspaceKey) this.close();
    this.workspaceKey = workspaceKey;
    if (!this.view) {
      const prefs = isolatedBrowserWebPreferences(workspaceKey);
      const view = this.createView({ webPreferences: prefs });
      view.setVisible(false);
      // target=_blank and window.open become tabs in this pane; the page never gets its own window.
      view.webContents.setWindowOpenHandler(({ url: target }) => {
        if (isAllowedBrowserNavigation(target)) this.queue({ kind: 'tab', url: target });
        else this.queue({ kind: 'notice', message: 'A page tried to open an unsupported address in a new window, so it was blocked. Only HTTP and HTTPS addresses open as tabs.' });
        return { action: 'deny' };
      });
      view.webContents.on('page-favicon-updated', (_event, icons: string[]) => {
        this.favicon = icons.find((icon) => /^https?:\/\//i.test(icon)) ?? '';
      });
      view.webContents.on('did-navigate', (_event, target: string) => {
        this.favicon = '';
        this.applyZoom(target);
      });
      view.webContents.on('did-navigate-in-page', (_event, target: string) => this.applyZoom(target));
      view.webContents.on('found-in-page', (_event, result: { matches: number; activeMatchOrdinal: number; finalUpdate: boolean }) => {
        this.find = { ...this.find, matches: result.matches, active: result.activeMatchOrdinal };
      });
      view.webContents.on('before-input-event', (event, input) => {
        const action = shortcutFor(input);
        if (!action) return;
        event.preventDefault();
        this.shortcut(action);
      });
      view.webContents.on('context-menu', (_event, params) => { void this.showMenu(params); });
      const guard = (event: { preventDefault(): void }, targetUrl: string) => {
        if (isAllowedBrowserNavigation(targetUrl)) return;
        event.preventDefault();
        this.error = 'The page tried to open an unsupported address. Enter an HTTP or HTTPS address without credentials.';
      };
      view.webContents.on('will-navigate', guard);
      view.webContents.on('will-redirect', (details) => {
        if (details.isMainFrame) guard(details, details.url);
      });
      view.webContents.on('did-start-navigation', (details) => {
        if (details.isMainFrame && !details.isSameDocument) this.error = '';
      });
      view.webContents.on('did-fail-load', (_event, code, detail, _url, mainFrame) => {
        if (mainFrame && code !== -3) this.error = loadError(detail);
      });
      view.webContents.on('render-process-gone', () => {
        this.close();
        this.error = 'The page stopped because its browser process exited. Close the tab and open it again.';
      });
      this.host.contentView.addChildView(view);
      this.view = view;
    }
    this.view.setBounds(bounds);
    const loaded = await this.load(url);
    return { url: loaded, partition: workspacePartition(workspaceKey) };
  }

  async navigate(url: string): Promise<string> {
    if (!this.view) throw new Error('Embedded browser is not open');
    if (!isAllowedBrowserNavigation(url)) throw new Error('Could not open the page because its address is unsupported. Enter an HTTP or HTTPS address without credentials.');
    return this.load(url);
  }

  private async load(url: string): Promise<string> {
    const navigation = ++this.navigation;
    this.error = '';
    const view = this.view;
    if (!view) throw new Error('Open a browser preview first');
    try {
      await view.webContents.loadURL(url);
      return view.webContents.getURL() || url;
    } catch (error) {
      if (navigation !== this.navigation) return this.view?.webContents.getURL() || url;
      this.error ||= loadError(String(error));
      throw new Error(this.error, { cause: error });
    }
  }

  setBounds(bounds: BrowserBounds): void {
    this.view?.setBounds(bounds);
  }

  setVisible(visible: boolean): void {
    this.view?.setVisible(visible);
  }

  state(): BrowserState {
    const contents = this.view?.webContents;
    const url = contents?.getURL() ?? '';
    const events = this.events;
    this.events = [];
    return {
      url, loading: contents?.isLoading() ?? false,
      canGoBack: contents?.navigationHistory.canGoBack() ?? false, canGoForward: contents?.navigationHistory.canGoForward() ?? false,
      error: this.error, title: contents?.getTitle?.() ?? '', favicon: this.favicon,
      zoom: this.hooks.zoom?.get(url) ?? 1, find: { ...this.find }, events,
    };
  }

  private applyZoom(url: string): void {
    if (this.hooks.zoom && this.view) this.view.webContents.setZoomFactor(this.hooks.zoom.get(url));
  }

  /** Zoom the page and remember the level for its site. */
  zoom(direction: 'in' | 'out' | 'reset'): number {
    const contents = this.view?.webContents;
    if (!contents || !this.hooks.zoom) return 1;
    const level = this.hooks.zoom.step(contents.getURL(), direction);
    contents.setZoomFactor(level);
    return level;
  }

  /** Search the page; an empty query clears the highlights. */
  findInPage(query: string, forward = true, next = false): void {
    const contents = this.view?.webContents;
    if (!contents) return;
    const text = query.slice(0, 256);
    if (!text) { this.find = { query: '', matches: 0, active: 0 }; contents.stopFindInPage('clearSelection'); return; }
    this.find = { query: text, matches: next ? this.find.matches : 0, active: next ? this.find.active : 0 };
    contents.findInPage(text, { forward, findNext: next });
  }

  stopFind(): void {
    this.find = { query: '', matches: 0, active: 0 };
    this.view?.webContents.stopFindInPage('clearSelection');
  }

  print(): void {
    const contents = this.view?.webContents;
    if (!contents || contents.isLoading() || !isAllowedBrowserNavigation(contents.getURL())) {
      this.queue({ kind: 'notice', message: 'Could not print because no page is loaded. Wait for the page to load, then print again.' });
      return;
    }
    contents.print({}, (success, reason) => {
      if (!success && reason && reason !== 'cancelled') this.queue({ kind: 'notice', message: `Could not print the page because the printer reported "${reason}". Check the printer and try again.` });
    });
  }

  toggleDevTools(): void {
    const contents = this.view?.webContents;
    if (!contents) return;
    if (contents.isDevToolsOpened()) contents.closeDevTools(); else contents.openDevTools({ mode: 'detach' });
  }

  private shortcut(action: ReturnType<typeof shortcutFor>): void {
    if (action === 'find') this.queue({ kind: 'find' });
    else if (action === 'print') this.print();
    else if (action === 'devtools') this.toggleDevTools();
    else if (action === 'zoom-in') this.zoom('in');
    else if (action === 'zoom-out') this.zoom('out');
    else if (action === 'zoom-reset') this.zoom('reset');
  }

  private async showMenu(params: { linkURL: string; selectionText: string; isEditable: boolean; editFlags: { canPaste: boolean; canCopy: boolean; canCut: boolean }; x: number; y: number }): Promise<void> {
    const contents = this.view?.webContents;
    if (!contents || !this.hooks.popupMenu) return;
    const choice = await this.hooks.popupMenu(contextMenuItems({
      ...params, canGoBack: contents.navigationHistory.canGoBack(), canGoForward: contents.navigationHistory.canGoForward(),
    }));
    if (choice === 'open-link' && isAllowedBrowserNavigation(params.linkURL)) this.queue({ kind: 'tab', url: params.linkURL });
    else if (choice === 'copy-link' && isAllowedBrowserNavigation(params.linkURL)) this.hooks.writeClipboard?.(params.linkURL);
    else if (choice === 'inspect') contents.inspectElement(params.x, params.y);
    else if (choice === 'back' || choice === 'forward' || choice === 'reload') this.history(choice);
  }

  history(action: 'back' | 'forward' | 'reload' | 'stop'): void {
    const contents = this.view?.webContents;
    if (!contents) return;
    this.error = '';
    if (action === 'stop') { this.navigation++; contents.stop(); }
    else if (action === 'reload') contents.reload();
    else if (action === 'back' && contents.navigationHistory.canGoBack()) contents.navigationHistory.goBack();
    else if (action === 'forward' && contents.navigationHistory.canGoForward()) contents.navigationHistory.goForward();
  }

  async pageProof(action: 'text' | 'screenshot'): Promise<string | Buffer> {
    const contents = this.view?.webContents;
    const navigation = this.navigation;
    if (!contents || !isAllowedBrowserNavigation(contents.getURL()) || contents.isLoading() || this.error) {
      throw new Error('Could not read the tab because it has no loaded page. Wait for it to load or open another address.');
    }
    const original = contents.getURL();
    let result: string | Buffer;
    try {
      if (action === 'text') {
        const text: unknown = await contents.executeJavaScript('document.body?.innerText.slice(0, 50000) ?? ""');
        result = typeof text === 'string' ? text.slice(0, 50_000) : '';
      } else {
        const image = await contents.capturePage();
        if (image.isEmpty()) throw new Error('Empty capture');
        result = image.toPNG();
      }
    } catch (cause) {
      throw new Error('Could not collect proof because the page did not respond to the capture. Select the tab, wait for it to load, and retry.', { cause });
    }
    if (navigation !== this.navigation || contents.isDestroyed() || contents.getURL() !== original) {
      throw new Error('The agent action ended because the tab changed or was stopped. Request it again from the current page.');
    }
    return result;
  }

  async setDesignMode(enabled: boolean): Promise<boolean> {
    if (!this.view) throw new Error('Embedded browser is not open');
    if (enabled) {
      await this.view.webContents.executeJavaScript(DESIGN_MODE_ENABLE_SCRIPT);
      return true;
    }
    await this.view.webContents.executeJavaScript('if (window.__gnomcodeDesignMode) { window.__gnomcodeDesignMode.dispose(); delete window.__gnomcodeDesignMode; } false;');
    return false;
  }

  async inspectLast(includeScreenshot: boolean): Promise<InspectedElement | null> {
    if (!this.view) throw new Error('Embedded browser is not open');
    const raw = await this.view.webContents.executeJavaScript('window.__gnomcodeDesignMode?.state?.last ?? null');
    const element = sanitizeInspectedElement(raw);
    if (!element) return null;
    if (includeScreenshot) {
      const crop: Rectangle = {
        x: element.rect.x,
        y: element.rect.y,
        width: Math.max(1, element.rect.width),
        height: Math.max(1, element.rect.height),
      };
      const image = await this.view.webContents.capturePage(crop);
      element.screenshotDataUrl = image.toDataURL();
    }
    return element;
  }

  close(): void {
    this.navigation++;
    if (!this.view) return;
    try { this.host.contentView.removeChildView(this.view); } catch { /* window already closing */ }
    try { this.view.webContents.close(); } catch { /* already closed */ }
    this.view = null;
  }
}

function loadError(detail: string): string {
  if (detail.includes('ERR_CONNECTION_REFUSED')) return 'Could not load the page because nothing is listening at this address. Start the development server or check its port.';
  if (detail.includes('ERR_NAME_NOT_RESOLVED')) return 'Could not load the page because the host name could not be found. Check the address and try again.';
  if (detail.includes('ERR_CERT_')) return 'Could not load the page because its security certificate could not be verified. Fix the certificate or choose another address.';
  if (detail.includes('ERR_ABORTED')) return 'The page did not finish opening because navigation was interrupted. If a download prompt appeared, choose whether to save it, or retry the page.';
  return 'Could not load the page because the browser connection failed. Check the address and connection, then retry.';
}
