import { classifyLoadError, contextMenuItems, partitionForProfile, shortcutFor, type BrowserErrorCategory, type MenuItem, type ZoomStore } from './browser-profile';
import type { BrowserWindow, IpcMain, IpcMainInvokeEvent, WebContentsView as WebContentsViewType } from 'electron';
import { AGENT_WORLD, CONTROL_CSS, PageLog, SENSITIVE_FIELD, agentScript, keyInput, viewportEmulation, type AgentJob, type Size } from './browser-agent';
import { ANNOTATE_WORLD, MAX_NOTES, annotateCall, annotateColors, annotateScript, captureRect, type AnnotateColors, type Rect } from './annotate';

export interface BrowserBounds {
  x: number;
  y: number;
  width: number;
  height: number;
  /** How round the corners are, for a page that ends in a corner of its panel. */
  radius?: number;
}

/** One note the user pinned on the page, with what the agent needs to find and change it. */
export interface AnnotationNote {
  id: string;
  kind: 'element' | 'area';
  note: string;
  url: string;
  selector?: string;
  tagName?: string;
  markup?: string;
  text?: string;
  styles?: Record<string, string>;
  /** PNG of the element or area as it looked when the note was added; absent when it could not be captured. */
  image?: string;
  /** True when part of the element was outside the visible page, so the picture shows only the visible part. */
  partial?: boolean;
}

/** Each profile browses in its own isolated persistent partition (`persist:noyce-profile-<id>`), separate from other profiles and Chromium. */
export function workspacePartition(profileId?: string): string {
  return partitionForProfile(profileId);
}

/** Something the page asked the app to do, delivered with the next state poll. */
export type BrowserEvent =
  | { kind: 'tab'; url: string }
  | { kind: 'find' }
  | { kind: 'notice'; message: string; tone?: 'info' }
  | { kind: 'palette'; mode: 'quick-open' | 'commands' | 'search' }
  | { kind: 'annotate' }
  | { kind: 'shortcut'; action: 'new-tab' | 'close-tab' | 'focus-address' };

export interface BrowserHooks {
  zoom?: ZoomStore;
  /** Show a native menu above the page; resolves with the chosen action or null. */
  popupMenu?: (items: MenuItem[]) => Promise<string | null>;
  writeClipboard?: (text: string) => void;
}

export interface BrowserState {
  url: string; loading: boolean; canGoBack: boolean; canGoForward: boolean; error: string;
  errorCode: string; errorCategory: BrowserErrorCategory; failedUrl: string; loadProgress: number;
  title: string; favicon: string; zoom: number;
  find: { query: string; matches: number; active: number };
  events: BrowserEvent[];
  /** Annotate on this page: whether it is on, how many notes, and a number that changes whenever the notes do. */
  annotate: { active: boolean; count: number; revision: number };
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

/** Whether two addresses are the same page once normalized (Chromium adds the trailing slash and lowercases the host). */
function sameAddress(a: string, b: string): boolean {
  try { return new URL(a).href === new URL(b).href; } catch { return a === b; }
}

/** Strictly isolated WebPreferences: zero preload, zero Node access, sandboxed. */
export function isolatedBrowserWebPreferences(profileId?: string): Electron.WebPreferences {
  return {
    partition: workspacePartition(profileId),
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
  const radius = Number(r.radius ?? NaN);
  return {
    x: Math.max(0, Math.round(x)),
    y: Math.max(0, Math.round(y)),
    width: Math.max(120, Math.min(4096, Math.round(width))),
    height: Math.max(120, Math.min(4096, Math.round(height))),
    ...(Number.isFinite(radius) ? { radius: Math.max(0, Math.min(64, Math.round(radius))) } : {}),
  };
}

const clip = (value: unknown, max: number) => String(value ?? '').slice(0, max);

/** A note as the page script reported it, bounded and with scripts removed. Null when it is not a note. */
export function sanitizeAnnotation(raw: unknown, url: string): AnnotationNote | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  const id = clip(obj.id, 40);
  const note = clip(obj.note, 2000).trim();
  const kind = obj.kind === 'area' ? 'area' : obj.kind === 'element' ? 'element' : null;
  if (!/^[a-z0-9]{1,40}$/i.test(id) || !note || !kind) return null;
  const result: AnnotationNote = { id, kind, note, url };
  if (kind === 'element') {
    const selector = clip(obj.selector, 300).trim();
    const tagName = clip(obj.tagName, 32).toLowerCase().trim();
    if (!selector || !/^[a-z][a-z0-9-]*$/.test(tagName)) return null;
    result.selector = selector;
    result.tagName = tagName;
    result.markup = clip(obj.markup, 4000).replace(/<script\b[\s\S]*?<\/script\s*>/gi, '<script></script>').slice(0, 2000);
    result.text = clip(obj.text, 160);
    const styles: Record<string, string> = {};
    if (obj.styles && typeof obj.styles === 'object') {
      for (const [k, v] of Object.entries(obj.styles as Record<string, unknown>).slice(0, 20)) {
        if (typeof v === 'string' && v.length > 0 && /^[a-z-]{1,40}$/.test(k)) styles[k] = v.slice(0, 120);
      }
    }
    result.styles = styles;
  }
  return result;
}

export class EmbeddedBrowserController {
  private view: WebContentsViewType | null = null;
  /** The page size an agent set with the viewport action, until reset. */
  private emulated: Size | null = null;
  private workspaceKey = 'default';
  private profileId = 'default';
  private partition = workspacePartition();
  private navigation = 0;
  private error = '';
  private errorCode = '';
  private errorCategory: BrowserErrorCategory = '';
  private failedUrl = '';
  private loadProgress = 0;
  private favicon = '';
  private events: BrowserEvent[] = [];
  private find = { query: '', matches: 0, active: 0 };
  private notes: AnnotationNote[] = [];
  private annotating = false;
  private annotateRevision = 0;
  private annotateUrl = '';
  /** The address the newest load() asked for; cleared when the page or Back/Forward starts another navigation, whose abort of ours is then no error. */
  private loading = '';
  private annotateColors: AnnotateColors = annotateColors(null);
  private annotateTimer: ReturnType<typeof setInterval> | null = null;
  private draining = false;
  private visibleToken = 0;
  private readonly log = new PageLog();
  private detachNetworkLog: (() => void) | null = null;

  constructor(
    private readonly host: BrowserWindow,
    private readonly createView: (opts: Electron.WebContentsViewConstructorOptions) => WebContentsViewType,
    private hooks: BrowserHooks = {},
  ) {}

  private queue(event: BrowserEvent): void {
    if (this.events.length < 20) this.events.push(event);
  }

  async open(
    workspaceKey: string,
    url: string,
    bounds: BrowserBounds,
    opts?: { profileId?: string; hooks?: BrowserHooks },
  ): Promise<{ url: string; partition: string }> {
    if (!isAllowedBrowserNavigation(url)) throw new Error('Could not open the page because its protocol or credentials are unsupported. Enter an HTTP or HTTPS address without credentials.');
    const nextPartition = workspacePartition(opts?.profileId);
    if (this.view && (this.workspaceKey !== workspaceKey || this.partition !== nextPartition)) this.close();
    this.workspaceKey = workspaceKey;
    this.profileId = opts?.profileId || 'default';
    this.partition = nextPartition;
    if (opts?.hooks) this.hooks = opts.hooks;
    if (!this.view) {
      const prefs = isolatedBrowserWebPreferences(this.profileId);
      const view = this.createView({ webPreferences: prefs });
      view.setVisible(false);
      // OAuth/window.open popups keep their opener in the same isolated profile partition; new tabs route to the pane strip.
      view.webContents.setWindowOpenHandler(({ url: target, disposition }) => {
        if (!isAllowedBrowserNavigation(target)) {
          this.queue({ kind: 'notice', message: 'A page tried to open an unsupported address in a new window, so it was blocked. Only HTTP and HTTPS addresses open as tabs.' });
          return { action: 'deny' };
        }
        if (disposition === 'new-window') {
          return {
            action: 'allow',
            overrideBrowserWindowOptions: {
              width: 520,
              height: 680,
              autoHideMenuBar: true,
              parent: this.host,
              webPreferences: isolatedBrowserWebPreferences(this.profileId),
            },
          };
        }
        this.queue({ kind: 'tab', url: target });
        return { action: 'deny' };
      });
      view.webContents.on('did-create-window', (childWindow) => {
        const popupContents = childWindow.webContents;
        popupContents.on('will-navigate', (event, targetUrl) => {
          if (!isAllowedBrowserNavigation(targetUrl)) event.preventDefault();
        });
        popupContents.on('will-redirect', (details) => {
          if (details.isMainFrame && !isAllowedBrowserNavigation(details.url)) details.preventDefault();
        });
      });
      view.webContents.on('page-favicon-updated', (_event, icons: string[]) => { void this.loadFavicon(icons); });
      view.webContents.on('did-navigate', (_event, target: string, status?: number) => {
        if (typeof status === 'number' && status >= 400) this.log.add('network', `HTTP ${status}`, target);
        this.favicon = '';
        this.applyZoom(target);
        this.pageChanged(target, false);
      });
      view.webContents.on('did-navigate-in-page', (_event, target: string, isMainFrame?: boolean) => {
        this.applyZoom(target);
        if (isMainFrame !== false) this.pageChanged(target, true);
      });
      view.webContents.on('found-in-page', (_event, result: { matches: number; activeMatchOrdinal: number; finalUpdate: boolean }) => {
        this.find = { ...this.find, matches: result.matches, active: result.activeMatchOrdinal };
      });
      view.webContents.on('before-input-event', (event, input) => {
        if (this.annotating && input.type === 'keyDown' && input.key === 'Escape') {
          event.preventDefault();
          void this.annotateEscape();
          return;
        }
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
      view.webContents.on('did-start-loading', () => {
        this.loadProgress = 0.25;
      });
      view.webContents.on('dom-ready', () => {
        this.loadProgress = Math.max(this.loadProgress, 0.7);
      });
      view.webContents.on('did-finish-load', () => {
        this.loadProgress = this.error ? 0 : 1;
      });
      view.webContents.on('did-stop-loading', () => {
        this.loadProgress = this.error ? 0 : 1;
      });
      view.webContents.on('did-start-navigation', (details) => {
        if (details.isMainFrame && !details.isSameDocument) {
          // The page (a link, window.location) replaced the load we started: its abort must not show as an error.
          if (!sameAddress(details.url, this.loading)) this.loading = '';
          this.error = '';
          this.errorCode = '';
          this.errorCategory = '';
          this.failedUrl = '';
          this.loadProgress = 0.2;
        }
      });
      view.webContents.on('did-fail-load', (_event, code, detail, failedUrl, mainFrame) => {
        if (code !== -3) this.log.add('network', `${detail} (${code})`, String(failedUrl));
        if (mainFrame && code !== -3) {
          const classified = classifyLoadError(detail);
          this.error = classified.message;
          this.errorCode = classified.code;
          this.errorCategory = classified.category;
          this.failedUrl = String(failedUrl || '');
          this.loadProgress = 0;
        }
      });
      view.webContents.on('console-message', (...args: unknown[]) => {
        // Electron 35+ passes one event with level and message; older versions pass them as arguments.
        const details = args[0] as { level?: unknown; message?: unknown; sourceId?: unknown };
        const level = details?.level ?? args[1];
        if (level !== 'error' && level !== 3) return;
        this.log.add('console', String(details?.message ?? args[2] ?? ''), String(details?.sourceId ?? args[4] ?? ''));
      });
      view.webContents.on('render-process-gone', () => {
        this.close();
        this.error = 'The page stopped because its browser process exited. Close the tab and open it again.';
      });
      this.detachNetworkLog?.();
      this.detachNetworkLog = attachNetworkLog(view.webContents, this.log);
      view.webContents.on('destroyed', () => this.detachNetworkLog?.());
      this.host.contentView.addChildView(view);
      this.view = view;
    }
    this.setBounds(bounds);
    const loaded = await this.load(url);
    return { url: loaded, partition: this.partition };
  }

  async navigate(url: string): Promise<string> {
    if (!this.view) throw new Error('Embedded browser is not open');
    if (!isAllowedBrowserNavigation(url)) throw new Error('Could not open the page because its address is unsupported. Enter an HTTP or HTTPS address without credentials.');
    return this.load(url);
  }

  private async load(url: string): Promise<string> {
    const navigation = ++this.navigation;
    this.loading = url;
    this.error = '';
    this.errorCode = '';
    this.errorCategory = '';
    this.failedUrl = '';
    this.loadProgress = 0.2;
    const view = this.view;
    if (!view) throw new Error('Open a browser preview first');
    try {
      await view.webContents.loadURL(url);
      this.loadProgress = 1;
      return view.webContents.getURL() || url;
    } catch (error) {
      if (navigation !== this.navigation || this.loading !== url) return this.view?.webContents.getURL() || url;
      const classified = classifyLoadError(String(error));
      this.error ||= classified.message;
      this.errorCode ||= classified.code;
      this.errorCategory ||= classified.category;
      this.failedUrl ||= url;
      this.loadProgress = 0;
      throw new Error(this.error, { cause: error });
    }
  }

  setBounds({ radius = 0, ...bounds }: BrowserBounds): void {
    this.view?.setBounds(bounds);
    this.view?.setBorderRadius?.(radius);
  }

  setVisible(visible: boolean): void {
    this.visibleToken++;
    this.view?.setVisible(visible);
  }

  /** Capture a fast JPEG snapshot before hiding the native view so overlays never leave a blank pane. */
  async hideWithSnapshot(): Promise<string | null> {
    const token = ++this.visibleToken;
    const contents = this.view?.webContents;
    let shot: string | null = null;
    if (contents && typeof contents.capturePage === 'function') {
      try {
        const image = await contents.capturePage();
        if (!image.isEmpty?.()) {
          shot = typeof image.toJPEG === 'function'
            ? `data:image/jpeg;base64,${image.toJPEG(80).toString('base64')}`
            : image.toDataURL();
        }
      } catch {
        shot = null;
      }
    }
    if (token === this.visibleToken) this.view?.setVisible(false);
    return shot;
  }

  state(): BrowserState {
    const contents = this.view?.webContents;
    const url = contents?.getURL() ?? '';
    const loading = contents?.isLoading() ?? false;
    const events = this.events;
    this.events = [];
    return {
      url, loading,
      canGoBack: contents?.navigationHistory.canGoBack() ?? false, canGoForward: contents?.navigationHistory.canGoForward() ?? false,
      error: this.error, errorCode: this.errorCode, errorCategory: this.errorCategory,
      failedUrl: this.failedUrl, loadProgress: loading ? Math.max(0.25, Math.min(0.92, this.loadProgress)) : (this.error ? 0 : 1),
      title: contents?.getTitle?.() ?? '', favicon: this.favicon,
      zoom: this.hooks.zoom?.get(url) ?? 1, find: { ...this.find }, events,
      annotate: { active: this.annotating, count: this.notes.length, revision: this.annotateRevision },
    };
  }

  /**
   * The site's icon as a data URL, read through the browser profile so it gets the site's cookies.
   * The app page may not load images from other sites, so a plain address would show as broken.
   */
  private async loadFavicon(icons: string[]): Promise<void> {
    const contents = this.view?.webContents;
    const navigation = this.navigation;
    const page = contents?.getURL() ?? '';
    this.favicon = '';
    const inline = icons.find((icon) => /^data:image\/(png|gif|jpeg|webp|x-icon|vnd\.microsoft\.icon|svg\+xml)[;,]/i.test(icon) && icon.length <= 48_000);
    if (inline) { this.favicon = inline; return; }
    const url = icons.find((icon) => isAllowedBrowserNavigation(icon));
    if (!contents || !url) return;
    try {
      const response = await contents.session.fetch(url, { redirect: 'follow' });
      const type = (response.headers.get('content-type') ?? '').split(';')[0].trim().toLowerCase();
      if (!response.ok || !faviconType(type, url)) return;
      const bytes = Buffer.from(await response.arrayBuffer());
      if (bytes.length === 0 || bytes.length > 32_000) return;
      if (contents.isDestroyed() || navigation !== this.navigation || contents.getURL() !== page) return;
      this.favicon = `data:${faviconType(type, url)};base64,${bytes.toString('base64')}`;
    } catch {
      // No icon: the tab shows a globe.
    }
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
    else if (action === 'quick-open' || action === 'commands' || action === 'search') this.queue({ kind: 'palette', mode: action });
    else if (action === 'annotate') this.queue({ kind: 'annotate' });
    else if (action === 'new-tab' || action === 'close-tab' || action === 'focus-address') this.queue({ kind: 'shortcut', action });
    else if (action === 'devtools') this.toggleDevTools();
    else if (action === 'zoom-in') this.zoom('in');
    else if (action === 'zoom-out') this.zoom('out');
    else if (action === 'zoom-reset') this.zoom('reset');
    else if (action === 'reload') this.history('reload');
    else if (action === 'hard-reload') this.view?.webContents.reloadIgnoringCache?.();
    else if (action === 'back') this.history('back');
    else if (action === 'forward') this.history('forward');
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
    // Reload after a failed load retries the address that failed, not the page shown before it.
    if (action === 'reload' && this.failedUrl && isAllowedBrowserNavigation(this.failedUrl)) { void this.load(this.failedUrl).catch(() => undefined); return; }
    this.loading = '';
    this.error = '';
    this.errorCode = '';
    this.errorCategory = '';
    this.failedUrl = '';
    if (action === 'stop') { this.navigation++; contents.stop(); }
    else if (action === 'reload') contents.reload();
    else if (action === 'back' && contents.navigationHistory.canGoBack()) contents.navigationHistory.goBack();
    else if (action === 'forward' && contents.navigationHistory.canGoForward()) contents.navigationHistory.goForward();
  }

  /**
   * Runs one agent action on the open page with trusted input events, and returns what the agent
   * is told. Typing refuses payment, bank and verification-code fields; text typed into a password field
   * is never echoed back. While it runs the page
   * shows an outline, and Stop (history 'stop') ends it.
   */
  async agentAct(job: AgentJob): Promise<Record<string, unknown> | Buffer> {
    const contents = this.view?.webContents;
    if (!contents || !isAllowedBrowserNavigation(contents.getURL()) || this.error) {
      throw new Error('Could not run the agent action because the tab has no loaded page. Open an address first.');
    }
    const navigation = this.navigation;
    const stopped = () => navigation !== this.navigation || contents.isDestroyed();
    const page = async (step: Parameters<typeof agentScript>[0]) => {
      const result = await contents.executeJavaScriptInIsolatedWorld(AGENT_WORLD, [{ code: agentScript(step, job) }]) as Record<string, unknown> | null;
      if (!result || typeof result !== 'object') throw new Error('The page did not respond to the agent action. Wait for it to load and retry.');
      if (typeof result.error === 'string') throw new Error(result.error);
      return result;
    };
    const zoom = contents.getZoomFactor?.() ?? 1;
    const css = await contents.insertCSS(CONTROL_CSS).catch(() => null);
    const run = async (): Promise<Record<string, unknown> | Buffer> => {
      switch (job.action) {
        case 'snapshot': return { url: contents.getURL(), ...await page('snapshot') };
        case 'console': return { url: contents.getURL(), messages: this.log.list() };
        case 'layout':
        case 'viewport': {
          const bounds = this.view?.getBounds();
          const pane = { width: bounds?.width ?? 0, height: bounds?.height ?? 0 };
          if (job.action === 'viewport') {
            if (job.reset) {
              contents.disableDeviceEmulation();
              this.emulated = null;
            } else {
              const want = { width: Number(job.width), height: Number(job.height) };
              if (!pane.width || !pane.height) throw new Error('Could not size the page because the browser pane is hidden. Ask the user to show the browser pane, then retry.');
              contents.enableDeviceEmulation(viewportEmulation(pane, want));
              this.emulated = want;
            }
            await settle();
          }
          const viewport = await contents.executeJavaScript('({ width: innerWidth, height: innerHeight })') as Size;
          return { pane, viewport, emulated: this.emulated !== null, url: contents.getURL() };
        }
        case 'click': {
          const spot = await page('locate');
          if (spot.disabled) throw new Error('Could not click because the element is disabled.');
          const x = Math.round(Number(spot.x) * zoom);
          const y = Math.round(Number(spot.y) * zoom);
          contents.sendInputEvent({ type: 'mouseMove', x, y });
          contents.sendInputEvent({ type: 'mouseDown', x, y, button: 'left', clickCount: 1 });
          contents.sendInputEvent({ type: 'mouseUp', x, y, button: 'left', clickCount: 1 });
          await settle();
          return { clicked: spot.element, ...(spot.covered_by ? { covered_by: spot.covered_by } : {}), url: contents.getURL() };
        }
        case 'type': {
          const field = await page('focus');
          if (stopped()) throw new Error(STOPPED);
          // Check again right before the text goes in: the page may have moved focus.
          if ((await page('active')).sensitive) throw new Error(SENSITIVE_FIELD);
          await contents.insertText(job.text ?? '');
          if (job.submit) await this.press('Enter');
          await settle();
          return { typed_characters: (job.text ?? '').length, into: field.element, ...(field.secret ? { secret: true } : {}), submitted: job.submit === true, url: contents.getURL() };
        }
        case 'press': {
          await this.press(job.key ?? '');
          await settle();
          return { pressed: job.key, url: contents.getURL() };
        }
        case 'select': return { ...await page('select'), url: contents.getURL() };
        case 'scroll': return { ...await page('scroll'), url: contents.getURL() };
        case 'wait': {
          const until = Date.now() + Math.min(15_000, Math.max(100, job.timeout_ms ?? 5000));
          while (!stopped()) {
            if (!contents.isLoading() && (await page('present').catch(() => ({ found: false }))).found) return { found: true, url: contents.getURL() };
            if (Date.now() > until) return { found: false, url: contents.getURL() };
            await new Promise((resolve) => setTimeout(resolve, 200));
          }
          throw new Error(STOPPED);
        }
        case 'screenshot': {
          if (job.target) {
            const spot = await page('locate');
            const area = captureRect(spot.rect as Rect, spot.viewport as { width: number; height: number }, zoom);
            if (!area) throw new Error('Could not capture the element because it has no visible area.');
            await settle();
            return (await contents.capturePage(area.rect)).toPNG();
          }
          if (job.full_page) return await fullPage(contents);
          return (await contents.capturePage()).toPNG();
        }
        default: throw new Error('Could not run the agent action because it is unknown.');
      }
    };
    let result: Record<string, unknown> | Buffer;
    try {
      result = await run();
    } finally {
      if (css && !contents.isDestroyed()) void contents.removeInsertedCSS(css).catch(() => undefined);
    }
    if (stopped()) throw new Error(STOPPED);
    return result;
  }

  private async press(key: string): Promise<void> {
    const contents = this.view?.webContents;
    const input = keyInput(key);
    if (!contents || !input) throw new Error('Could not press the key because it is not supported.');
    contents.sendInputEvent({ type: 'keyDown', keyCode: input.keyCode, modifiers: input.modifiers });
    if (input.keyCode === 'Enter' || input.keyCode === 'Space') contents.sendInputEvent({ type: 'char', keyCode: input.keyCode === 'Enter' ? '\r' : ' ', modifiers: input.modifiers });
    contents.sendInputEvent({ type: 'keyUp', keyCode: input.keyCode, modifiers: input.modifiers });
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

  private async inWorld<T>(code: string): Promise<T | null> {
    const contents = this.view?.webContents;
    if (!contents || contents.isDestroyed()) return null;
    return await contents.executeJavaScriptInIsolatedWorld(ANNOTATE_WORLD, [{ code }]) as T | null;
  }

  /** Turns Annotate on or off. Only a loaded http or https page can be annotated. */
  async setAnnotate(enabled: boolean, colors?: unknown): Promise<boolean> {
    const contents = this.view?.webContents;
    if (!enabled) {
      if (!this.annotating) return false;
      this.annotating = false;
      this.stopDraining();
      await this.drain().catch(() => undefined);
      await this.inWorld(annotateCall('stop()')).catch(() => undefined);
      this.annotateRevision++;
      return false;
    }
    if (!contents) throw new Error('Could not turn on Annotate because no page is open in this tab. Open a page, then try again.');
    if (contents.isLoading() || !isAllowedBrowserNavigation(contents.getURL()) || this.error) {
      throw new Error('Could not turn on Annotate because the page has not finished loading. Wait for it to load, then try again. Annotate works on http and https pages.');
    }
    if (colors !== undefined) this.annotateColors = annotateColors(colors);
    try {
      await this.inWorld(annotateScript(this.annotateColors, 'start()'));
    } catch (cause) {
      throw new Error('Could not turn on Annotate because the page did not accept the note tools. Reload the page, then try again.', { cause });
    }
    if (!this.annotateUrl || this.notes.length === 0) this.annotateUrl = contents.getURL();
    this.annotating = true;
    this.annotateRevision++;
    this.annotateTimer ??= setInterval(() => { void this.drain().catch(() => undefined); }, 120);
    return true;
  }

  /** The notes on this page, oldest first, with their pictures. */
  annotations(): AnnotationNote[] {
    return this.notes.map((note) => ({ ...note, styles: note.styles ? { ...note.styles } : undefined }));
  }

  async updateAnnotation(id: string, note: string): Promise<void> {
    const text = note.trim().slice(0, 2000);
    const found = this.notes.find((item) => item.id === id);
    if (!found) throw new Error('Could not change the note because it was already removed. Add it again on the page.');
    if (!text) throw new Error('Could not save an empty note. Write what should change, or remove the note.');
    found.note = text;
    await this.renderNotes();
  }

  async removeAnnotation(id: string): Promise<void> {
    this.notes = this.notes.filter((item) => item.id !== id);
    await this.renderNotes();
  }

  async clearAnnotations(): Promise<void> {
    this.notes = [];
    await this.renderNotes();
  }

  private stopDraining(): void {
    if (this.annotateTimer) clearInterval(this.annotateTimer);
    this.annotateTimer = null;
  }

  private async renderNotes(): Promise<void> {
    this.annotateRevision++;
    const list = this.notes.map((item, index) => ({ id: item.id, n: index + 1, note: item.note }));
    await this.inWorld(annotateCall(`render(${JSON.stringify(list)}, ${this.notes.length >= MAX_NOTES})`)).catch(() => undefined);
  }

  /** Takes the notes the page script collected, and pictures each new one before showing its pin. */
  private async drain(): Promise<void> {
    if (this.draining) return;
    this.draining = true;
    try {
      const batch = await this.inWorld<{ events: Record<string, unknown>[]; viewport: { width: number; height: number } }>(annotateCall('drain()'));
      if (!batch || !Array.isArray(batch.events) || batch.events.length === 0) return;
      const url = this.annotateUrl || this.view?.webContents.getURL() || '';
      for (const event of batch.events.slice(0, MAX_NOTES)) {
        if (event.type === 'remove') this.notes = this.notes.filter((item) => item.id !== event.id);
        else if (event.type === 'update') {
          const found = this.notes.find((item) => item.id === event.id);
          if (found && typeof event.note === 'string' && event.note.trim()) found.note = event.note.trim().slice(0, 2000);
        } else if (event.type === 'add' && this.notes.length < MAX_NOTES) {
          const note = sanitizeAnnotation(event, url);
          if (!note) continue;
          await this.capture(note);
          this.notes.push(note);
        }
      }
      await this.renderNotes();
    } finally {
      this.draining = false;
    }
  }

  private async capture(note: AnnotationNote): Promise<void> {
    const contents = this.view?.webContents;
    if (!contents) return;
    try {
      const where = await this.inWorld<{ rect: Rect; viewport: { width: number; height: number } }>(annotateCall(`where(${JSON.stringify(note.id)})`));
      if (!where) return;
      const crop = captureRect(where.rect, where.viewport, contents.getZoomFactor(), note.kind === 'element' ? 6 : 0);
      if (!crop) return;
      let image = await contents.capturePage(crop.rect);
      if (image.isEmpty()) return;
      const size = image.getSize();
      if (size.width > 1600) image = image.resize({ width: 1600, quality: 'good' });
      note.image = image.toDataURL();
      note.partial = crop.clipped;
    } catch {
      // The note still goes out with its words and code; the tray says the picture is missing.
    }
  }

  private async annotateEscape(): Promise<void> {
    const result = await this.inWorld<string>(annotateCall('escape()')).catch(() => null);
    if (result === 'note') return;
    await this.setAnnotate(false).catch(() => undefined);
  }

  /** A new page drops its notes: they point at elements that are gone. */
  private pageChanged(url: string, sameDocument: boolean): void {
    if (sameDocument && url.split('#')[0] === this.annotateUrl.split('#')[0]) return;
    const had = this.notes.length;
    const wasOn = this.annotating;
    this.notes = [];
    this.annotating = false;
    this.annotateUrl = '';
    this.stopDraining();
    if (sameDocument) void this.inWorld(annotateCall('dispose()')).catch(() => undefined);
    if (had || wasOn) this.annotateRevision++;
    if (had) this.queue({ kind: 'notice', message: `Your ${had === 1 ? 'note was' : `${had} notes were`} cleared because the page changed. Turn on Annotate to add notes on this page.`, tone: 'info' });
  }

  close(): void {
    this.navigation++;
    this.stopDraining();
    this.annotating = false;
    this.notes = [];
    if (!this.view) return;
    this.detachNetworkLog?.();
    this.detachNetworkLog = null;
    try { this.host.contentView.removeChildView(this.view); } catch { /* window already closing */ }
    try { this.view.webContents.close(); } catch { /* already closed */ }
    this.view = null;
  }
}

const STOPPED = 'The agent action ended because the user stopped it or the tab changed. Ask the user before trying again.';

const sessionLogs = new WeakMap<Electron.Session, Map<number, PageLog>>();

/** A request address for the agent's log: origin and path only. Queries and fragments carry tokens, signatures and OAuth codes; so do credentials in the authority. */
export function loggableRequestUrl(raw: string): string {
  try {
    const url = new URL(raw);
    return `${url.protocol}//${url.host}${url.pathname}`;
  } catch {
    return raw.split(/[?#]/)[0];
  }
}

/** Routes failed fetch/XHR requests on a shared session to the owning tab's PageLog. */
function attachNetworkLog(contents: Electron.WebContents, log: PageLog): () => void {
  const session = contents.session;
  const webRequest = session?.webRequest;
  if (!session || !webRequest || typeof contents.id !== 'number') return () => {};
  let logs = sessionLogs.get(session);
  if (!logs) {
    logs = new Map();
    sessionLogs.set(session, logs);
    const active = logs;
    const isApi = (type?: string) => type === 'xhr' || type === 'fetch';
    webRequest.onCompleted((details) => {
      if (!isApi(details.resourceType) || details.statusCode < 400 || typeof details.webContentsId !== 'number') return;
      active.get(details.webContentsId)?.add('network', `${details.method || 'GET'} HTTP ${details.statusCode}`, loggableRequestUrl(details.url));
    });
    webRequest.onErrorOccurred((details) => {
      if (!isApi(details.resourceType) || details.error === 'net::ERR_ABORTED' || typeof details.webContentsId !== 'number') return;
      active.get(details.webContentsId)?.add('network', `${details.method || 'GET'} ${details.error}`, loggableRequestUrl(details.url));
    });
  }
  logs.set(contents.id, log);
  return () => {
    logs?.delete(contents.id);
  };
}

/** Gives the page a moment to react to input before the agent is answered. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 300));

/** The whole page as a PNG, through the DevTools protocol (capturePage sees only the viewport). */
async function fullPage(contents: Electron.WebContents): Promise<Buffer> {
  const devtools = contents.debugger;
  if (devtools.isAttached()) throw new Error('Could not capture the full page while developer tools are open. Close them, or take a normal screenshot.');
  devtools.attach('1.3');
  try {
    const metrics = await devtools.sendCommand('Page.getLayoutMetrics') as { cssContentSize?: { width: number; height: number } };
    const size = metrics.cssContentSize ?? { width: 1280, height: 800 };
    const shot = await devtools.sendCommand('Page.captureScreenshot', {
      format: 'png', captureBeyondViewport: true,
      clip: { x: 0, y: 0, width: Math.min(4096, Math.ceil(size.width)), height: Math.min(16_384, Math.ceil(size.height)), scale: 1 },
    }) as { data: string };
    return Buffer.from(shot.data, 'base64');
  } finally {
    try { devtools.detach(); } catch { /* already detached */ }
  }
}

/** The image type to label a fetched site icon with, or null when it is not an image a tab can show. */
export function faviconType(contentType: string, url: string): string | null {
  const allowed = ['image/png', 'image/gif', 'image/jpeg', 'image/webp', 'image/x-icon', 'image/vnd.microsoft.icon', 'image/svg+xml'];
  if (allowed.includes(contentType)) return contentType;
  // Many servers send .ico files without a proper type.
  if ((contentType === '' || contentType === 'application/octet-stream') && /\.ico(?:[?#]|$)/i.test(url)) return 'image/x-icon';
  return null;
}

/** Unused legacy wrapper removed in favor of `classifyLoadError`. */

/** The browser pane's Annotate calls. `check` refuses any sender but the app's own page. */
export function registerAnnotateIpc(ipc: IpcMain, check: (event: IpcMainInvokeEvent) => void, browserFor: (paneId: unknown) => EmbeddedBrowserController): void {
  const noteId = (id: unknown) => {
    if (typeof id !== 'string' || !/^[a-z0-9]{1,40}$/i.test(id)) throw new Error('Invalid note');
    return id;
  };
  ipc.handle('desktop:browser-annotate', async (event, enabled: unknown, paneId: unknown, colors: unknown) => {
    check(event);
    if (typeof enabled !== 'boolean') throw new Error('Invalid annotate flag');
    return browserFor(paneId).setAnnotate(enabled, colors);
  });
  ipc.handle('desktop:browser-annotations', (event, paneId: unknown) => { check(event); return browserFor(paneId).annotations(); });
  ipc.handle('desktop:browser-annotation-update', async (event, paneId: unknown, id: unknown, note: unknown) => {
    check(event);
    if (typeof note !== 'string') throw new Error('Invalid note');
    await browserFor(paneId).updateAnnotation(noteId(id), note);
  });
  ipc.handle('desktop:browser-annotation-remove', async (event, paneId: unknown, id: unknown) => { check(event); await browserFor(paneId).removeAnnotation(noteId(id)); });
  ipc.handle('desktop:browser-annotation-clear', async (event, paneId: unknown) => { check(event); await browserFor(paneId).clearAnnotations(); });
}
