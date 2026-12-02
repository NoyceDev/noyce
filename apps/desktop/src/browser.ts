import { createHash } from 'crypto';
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

/** Deterministic, workspace-isolated Electron session partition for visited pages. */
export function workspacePartition(workspaceKey: string): string {
  const hash = createHash('sha256').update(workspaceKey.trim() || 'default').digest('hex').slice(0, 16);
  return `persist:gnomcode-browser-${hash}`;
}

/** Only http/https URLs without embedded credentials are permitted in the embedded browser. */
export function isAllowedBrowserNavigation(input: unknown): input is string {
  if (typeof input !== 'string' || input.length === 0 || input.length > 2048) return false;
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

  constructor(
    private readonly host: BrowserWindow,
    private readonly createView: (opts: Electron.WebContentsViewConstructorOptions) => WebContentsViewType,
  ) {}

  async open(workspaceKey: string, url: string, bounds: BrowserBounds): Promise<{ url: string; partition: string }> {
    if (!isAllowedBrowserNavigation(url)) throw new Error('Only http and https URLs are allowed');
    if (this.view && this.workspaceKey !== workspaceKey) this.close();
    this.workspaceKey = workspaceKey;
    if (!this.view) {
      const prefs = isolatedBrowserWebPreferences(workspaceKey);
      const view = this.createView({ webPreferences: prefs });
      view.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      view.webContents.on('will-navigate', (event, targetUrl) => {
        if (!isAllowedBrowserNavigation(targetUrl)) event.preventDefault();
      });
      view.webContents.on('will-redirect', (event, targetUrl) => {
        if (!isAllowedBrowserNavigation(targetUrl)) event.preventDefault();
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
    if (!isAllowedBrowserNavigation(url)) throw new Error('Only http and https URLs are allowed');
    return this.load(url);
  }

  private async load(url: string): Promise<string> {
    const navigation = ++this.navigation;
    const view = this.view;
    if (!view) throw new Error('Open a browser preview first');
    try {
      await view.webContents.loadURL(url);
      return view.webContents.getURL() || url;
    } catch (error) {
      if (navigation !== this.navigation) return this.view?.webContents.getURL() || url;
      this.close();
      const refused = String(error).includes('ERR_CONNECTION_REFUSED');
      throw new Error(refused ? 'Nothing is responding at this address. Start the development server or choose another URL.' : 'Could not load this preview. Check the address and connection, then try again.', { cause: error });
    }
  }

  setBounds(bounds: BrowserBounds): void {
    this.view?.setBounds(bounds);
  }

  setVisible(visible: boolean): void {
    this.view?.setVisible(visible);
  }

  state(): { url: string; loading: boolean; canGoBack: boolean; canGoForward: boolean } {
    const contents = this.view?.webContents;
    return { url: contents?.getURL() ?? '', loading: contents?.isLoading() ?? false, canGoBack: contents?.navigationHistory.canGoBack() ?? false, canGoForward: contents?.navigationHistory.canGoForward() ?? false };
  }

  history(action: 'back' | 'forward' | 'reload'): void {
    const contents = this.view?.webContents;
    if (!contents) return;
    if (action === 'reload') contents.reload();
    else if (action === 'back' && contents.navigationHistory.canGoBack()) contents.navigationHistory.goBack();
    else if (action === 'forward' && contents.navigationHistory.canGoForward()) contents.navigationHistory.goForward();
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
