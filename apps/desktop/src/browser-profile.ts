import { readFileSync, writeFileSync, mkdirSync, renameSync, promises as fsp } from 'fs';
import path from 'path';

/** Built-in default profile identifier matching `noyce_core::profiles::DEFAULT_PROFILE_ID`. */
export const DEFAULT_BROWSER_PROFILE_ID = 'default';

/** Persistent Electron partition for the built-in Personal profile (`persist:noyce-profile-default`). */
export const BROWSER_PARTITION = `persist:noyce-profile-${DEFAULT_BROWSER_PROFILE_ID}`;

/** Validates and normalizes an optional profile ID (`default`, or 1..=28 lowercase slug without `__`). */
export function normalizeBrowserProfileId(profileId?: unknown): string {
  if (profileId === undefined || profileId === null || profileId === '') return DEFAULT_BROWSER_PROFILE_ID;
  if (typeof profileId !== 'string') throw new Error('Invalid browser profile');
  const trimmed = profileId.trim();
  if (!trimmed) return DEFAULT_BROWSER_PROFILE_ID;
  if (!/^[a-z0-9][a-z0-9_-]{0,27}$/.test(trimmed) || trimmed.includes('__')) {
    throw new Error('Invalid browser profile');
  }
  return trimmed;
}

/** Returns the persistent Electron session partition name for `profileId`. */
export function partitionForProfile(profileId?: unknown): string {
  return `persist:noyce-profile-${normalizeBrowserProfileId(profileId)}`;
}

/** The host part of a page address, used as the per-site key. */
export function siteKey(input: string): string {
  try { return new URL(input).host; } catch { return ''; }
}

const ZOOM_LEVELS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5];

/** Next zoom level in the same steps Chrome uses. */
export function stepZoom(current: number, direction: 'in' | 'out'): number {
  const index = ZOOM_LEVELS.reduce((best, level, i) => Math.abs(level - current) < Math.abs(ZOOM_LEVELS[best] - current) ? i : best, 0);
  const next = Math.max(0, Math.min(ZOOM_LEVELS.length - 1, index + (direction === 'in' ? 1 : -1)));
  return ZOOM_LEVELS[next];
}

/** A small JSON document in the app's data folder. Unreadable or missing files read as empty. */
export class JsonFile<T extends object> {
  constructor(private readonly file: string | null, private readonly empty: () => T) {}
  read(): T {
    if (!this.file) return this.empty();
    try {
      const value: unknown = JSON.parse(readFileSync(this.file, 'utf8'));
      return value && typeof value === 'object' && !Array.isArray(value) ? value as T : this.empty();
    } catch { return this.empty(); }
  }
  /** Set when the last save failed; the value still applies until restart. Cleared by a good save. */
  lastError: string | null = null;
  private pending: T | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private writing: Promise<void> | null = null;

  /**
   * Saves now. The file is written beside the old one and renamed over it, so an interrupted
   * save leaves the previous settings rather than a truncated file.
   */
  write(value: T): void {
    if (!this.file) return;
    try {
      mkdirSync(path.dirname(this.file), { recursive: true });
      const temp = `${this.file}.tmp`;
      writeFileSync(temp, JSON.stringify(value), { mode: 0o600 });
      renameSync(temp, this.file);
      this.lastError = null;
    } catch (cause) {
      this.lastError = cause instanceof Error ? cause.message : String(cause);
    }
  }

  /**
   * Saves soon, off the main thread's critical path: many changes in a burst (a page setting
   * dozens of cookies) become one write instead of rewriting the whole file each time.
   */
  writeSoon(value: T, delayMs = 750): void {
    if (!this.file) return;
    this.pending = value;
    if (this.timer) return;
    this.timer = setTimeout(() => { this.timer = null; void this.drain(); }, delayMs);
  }

  private async drain(): Promise<void> {
    if (this.writing) { await this.writing; }
    const value = this.pending;
    if (!value || !this.file) return;
    this.pending = null;
    const file = this.file;
    this.writing = (async () => {
      try {
        await fsp.mkdir(path.dirname(file), { recursive: true });
        const temp = `${file}.tmp`;
        await fsp.writeFile(temp, JSON.stringify(value), { mode: 0o600 });
        await fsp.rename(temp, file);
        this.lastError = null;
      } catch (cause) {
        this.lastError = cause instanceof Error ? cause.message : String(cause);
      }
    })();
    await this.writing;
    this.writing = null;
    if (this.pending) await this.drain();
  }

  /** Writes anything still waiting, synchronously; for app quit. */
  flush(): void {
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    if (this.pending) { const value = this.pending; this.pending = null; this.write(value); }
  }
}

/** Zoom level remembered for each site across restarts. */
export class ZoomStore {
  private levels: Record<string, number>;
  constructor(private readonly store: JsonFile<Record<string, number>>) { this.levels = store.read(); }
  get(url: string): number {
    const level = this.levels[siteKey(url)];
    return typeof level === 'number' && level >= 0.25 && level <= 5 ? level : 1;
  }
  set(url: string, level: number): number {
    const site = siteKey(url);
    const clamped = Math.max(0.25, Math.min(5, level));
    if (!site) return clamped;
    if (Math.abs(clamped - 1) < 0.001) delete this.levels[site]; else this.levels[site] = clamped;
    this.store.write(this.levels);
    return clamped;
  }
  step(url: string, direction: 'in' | 'out' | 'reset'): number {
    return this.set(url, direction === 'reset' ? 1 : stepZoom(this.get(url), direction));
  }
}

export type PermissionDecision = 'allow' | 'deny';
const PROMPTED_PERMISSIONS = new Set(['media', 'geolocation', 'notifications', 'clipboard-read', 'fullscreen']);
const ALWAYS_ALLOWED = new Set(['clipboard-sanitized-write', 'fullscreen', 'pointerLock']);

/** Site permissions the user decided on, kept in the persistent profile folder. */
export class PermissionStore {
  private decisions: Record<string, PermissionDecision>;
  constructor(private readonly store: JsonFile<Record<string, PermissionDecision>>) { this.decisions = store.read(); }
  private key(origin: string, permission: string): string { return `${origin}|${permission}`; }
  /** Remembered decision, 'allow' for harmless permissions, 'deny' for unknown ones, or 'ask' when the user should decide. */
  check(origin: string, permission: string): PermissionDecision | 'ask' {
    if (ALWAYS_ALLOWED.has(permission)) return 'allow';
    const saved = this.decisions[this.key(origin, permission)];
    if (saved) return saved;
    return PROMPTED_PERMISSIONS.has(permission) && origin ? 'ask' : 'deny';
  }
  remember(origin: string, permission: string, decision: PermissionDecision): void {
    this.decisions[this.key(origin, permission)] = decision;
    this.store.write(this.decisions);
  }
  clear(): void { this.decisions = {}; this.store.write(this.decisions); }
}

/** When each cookie first appeared, so Clear browsing data can remove only a time range. */
export class CookieClock {
  private seen: Record<string, number>;
  constructor(private readonly store: JsonFile<Record<string, number>>) { this.seen = store.read(); }
  static key(cookie: { domain?: string; path?: string; name: string }): string {
    return `${cookie.domain ?? ''}|${cookie.path ?? '/'}|${cookie.name}`;
  }
  note(key: string, time: number): void {
    if (this.seen[key] !== undefined) return;
    this.seen[key] = time;
    this.store.writeSoon(this.seen);
  }
  forget(key: string): void {
    if (this.seen[key] === undefined) return;
    delete this.seen[key];
    this.store.writeSoon(this.seen);
  }
  /** Saves anything still waiting; called when the app quits. */
  flush(): void { this.store.flush(); }
  /** Cookies first seen at or after the cutoff; cookies from before tracking began are never included. */
  since(cutoff: number): string[] { return Object.entries(this.seen).filter(([, time]) => time >= cutoff).map(([key]) => key); }
}

export interface DownloadEntry {
  id: string;
  name: string;
  path: string;
  received: number;
  total: number;
  state: 'progressing' | 'completed' | 'cancelled' | 'interrupted';
  time: number;
}

/** Downloads in this app session, newest first. */
export class DownloadList {
  private entries: DownloadEntry[] = [];
  add(entry: Omit<DownloadEntry, 'received' | 'state'>): DownloadEntry {
    const created: DownloadEntry = { ...entry, name: entry.name.slice(0, 255), received: 0, state: 'progressing' };
    this.entries = [created, ...this.entries].slice(0, 50);
    return created;
  }
  update(id: string, patch: Partial<Pick<DownloadEntry, 'received' | 'total' | 'state' | 'path'>>): void {
    const entry = this.entries.find((item) => item.id === id);
    if (entry && entry.state === 'progressing') Object.assign(entry, patch);
  }
  get(id: string): DownloadEntry | undefined { return this.entries.find((item) => item.id === id); }
  list(): DownloadEntry[] { return this.entries.map((entry) => ({ ...entry })); }
  clearFinished(): void { this.entries = this.entries.filter((entry) => entry.state === 'progressing'); }
}

export type BrowserShortcut =
  | 'find'
  | 'zoom-in'
  | 'zoom-out'
  | 'zoom-reset'
  | 'devtools'
  | 'quick-open'
  | 'commands'
  | 'search'
  | 'annotate'
  | 'reload'
  | 'hard-reload'
  | 'back'
  | 'forward'
  | 'new-tab'
  | 'close-tab'
  | 'focus-address';

export type BrowserErrorCategory = '' | 'offline' | 'dns' | 'refused' | 'ssl' | 'timeout' | 'aborted' | 'generic';

export interface ClassifiedLoadError {
  category: BrowserErrorCategory;
  code: string;
  message: string;
}

/** Classifies Chromium/Electron load error strings into structured categories for themed error pages. */
export function classifyLoadError(detail: string): ClassifiedLoadError {
  const codeMatch = /ERR_[A-Z0-9_]+/.exec(detail);
  const code = codeMatch ? codeMatch[0] : '';
  if (detail.includes('ERR_INTERNET_DISCONNECTED') || detail.includes('ERR_NETWORK_CHANGED') || detail.includes('ERR_ADDRESS_UNREACHABLE')) {
    return {
      category: 'offline',
      code: code || 'ERR_INTERNET_DISCONNECTED',
      message: 'You appear to be offline. Check your internet connection and retry.',
    };
  }
  if (detail.includes('ERR_CONNECTION_REFUSED') || detail.includes('ERR_CONNECTION_RESET') || detail.includes('ERR_EMPTY_RESPONSE')) {
    return {
      category: 'refused',
      code: code || 'ERR_CONNECTION_REFUSED',
      message: 'Could not load the page because nothing is listening at this address. Start the development server or check its port.',
    };
  }
  if (detail.includes('ERR_NAME_NOT_RESOLVED')) {
    return {
      category: 'dns',
      code: code || 'ERR_NAME_NOT_RESOLVED',
      message: 'Could not load the page because the host name could not be found. Check the address and try again.',
    };
  }
  if (detail.includes('ERR_CERT_') || detail.includes('ERR_SSL_') || detail.includes('ERR_INSECURE_RESPONSE')) {
    return {
      category: 'ssl',
      code: code || 'ERR_CERT_AUTHORITY_INVALID',
      message: 'Could not load the page because its security certificate could not be verified. Fix the certificate or choose another address.',
    };
  }
  if (detail.includes('ERR_CONNECTION_TIMED_OUT') || detail.includes('ERR_TIMED_OUT')) {
    return {
      category: 'timeout',
      code: code || 'ERR_TIMED_OUT',
      message: 'The site took too long to respond. Check the server or your network and try again.',
    };
  }
  if (detail.includes('ERR_ABORTED')) {
    return {
      category: 'aborted',
      code: code || 'ERR_ABORTED',
      message: 'The page did not finish opening because navigation was interrupted. If a download prompt appeared, choose whether to save it, or retry the page.',
    };
  }
  return {
    category: 'generic',
    code,
    message: 'Could not load the page because the browser connection failed. Check the address and connection, then retry.',
  };
}

/** Noyce's own shortcuts as the person set them in Settings > Keyboard (web/app-ui/ui/shortcuts.ts). */
export interface ShellKey { action: 'search' | 'quick-open' | 'commands' | 'annotate'; key: string; control: boolean; meta: boolean; alt: boolean; shift: boolean }
const OWN_ACTIONS = ['search', 'quick-open', 'commands', 'annotate'];
let ownKeys: ShellKey[] | null = null;

/** Takes the keys the console sends. Anything that is not such a list is refused. */
export function setShellKeys(keys: unknown): void {
  const valid = (item: unknown): item is ShellKey => {
    const k = item as ShellKey;
    return Boolean(k) && OWN_ACTIONS.includes(k.action) && typeof k.key === 'string' && k.key.length > 0 && k.key.length <= 20
      && [k.control, k.meta, k.alt, k.shift].every((flag) => typeof flag === 'boolean');
  };
  if (!Array.isArray(keys) || keys.length > OWN_ACTIONS.length || !keys.every(valid)) throw new Error('Invalid shortcuts');
  ownKeys = keys;
}

type KeyInput = { type: string; key: string; code?: string; control?: boolean; meta?: boolean; alt?: boolean; shift?: boolean };

function pressed(input: KeyInput, own: ShellKey): boolean {
  // A key without Ctrl, Cmd or Alt belongs to the page: it may be typed into a box there.
  if (!(own.control || own.meta || own.alt)) return false;
  if (Boolean(input.control) !== own.control || Boolean(input.meta) !== own.meta || Boolean(input.alt) !== own.alt || Boolean(input.shift) !== own.shift) return false;
  if (input.key.toLowerCase() === own.key.toLowerCase()) return true;
  // Another alphabet or Option types a different character on the same key.
  return /^[a-z0-9]$/i.test(own.key) && !/^[a-z0-9]$/i.test(input.key) && (input.code === `Key${own.key.toUpperCase()}` || input.code === `Digit${own.key}`);
}

/** Keyboard shortcuts handled for the page, because a page view takes the keyboard away from the app. */
export function shortcutFor(input: KeyInput): BrowserShortcut | null {
  if (input.type !== 'keyDown') return null;
  const own = ownKeys?.find((keys) => pressed(input, keys));
  if (own) return own.action;
  if (input.key === 'F12') return 'devtools';
  if (input.key === 'F5' && !input.alt && !input.control && !input.meta) return 'reload';
  if (input.alt && !input.control && !input.meta && !input.shift) {
    if (input.key === 'ArrowLeft') return 'back';
    if (input.key === 'ArrowRight') return 'forward';
  }
  if (!(input.control || input.meta) || input.alt) return null;
  const key = input.key.toLowerCase();
  if (key === 'r') return input.shift ? 'hard-reload' : 'reload';
  if (key === 't' && !input.shift) return 'new-tab';
  if (key === 'w' && !input.shift) return 'close-tab';
  if (key === 'l' && !input.shift) return 'focus-address';
  if (key === 'f' && !input.shift) return 'find';
  // Until the console says which keys are the person's: Ctrl+P, Ctrl+Shift+P and Ctrl+K belong to
  // Noyce (quick open, commands, search), not to the page. Print stays in the browser pane menu.
  // Ctrl+Shift+A turns Annotate on or off, so it works while the page has the keyboard.
  if (!ownKeys) {
    if (key === 'p') return input.shift ? 'commands' : 'quick-open';
    if (key === 'k' && !input.shift) return 'search';
    if (key === 'a' && input.shift) return 'annotate';
  }
  if (key === '+' || key === '=') return 'zoom-in';
  if (key === '-' || key === '_') return 'zoom-out';
  if (key === '0') return 'zoom-reset';
  if (key === 'i' && input.shift) return 'devtools';
  return null;
}

export interface MenuItem { label?: string; type?: 'separator'; enabled?: boolean; action?: string; role?: 'copy' | 'paste' | 'cut' | 'selectAll'; }

/** The page right-click menu: native, because it must appear above the page view. */
export function contextMenuItems(params: { linkURL?: string; selectionText?: string; isEditable?: boolean; editFlags?: { canPaste?: boolean; canCopy?: boolean; canCut?: boolean }; canGoBack?: boolean; canGoForward?: boolean }): MenuItem[] {
  const items: MenuItem[] = [];
  const linkOk = !!params.linkURL && /^https?:\/\//i.test(params.linkURL);
  if (linkOk) {
    items.push({ label: 'Open link in new tab', action: 'open-link' }, { label: 'Copy link address', action: 'copy-link' }, { type: 'separator' });
  }
  if (params.isEditable) items.push({ label: 'Cut', role: 'cut', enabled: params.editFlags?.canCut !== false });
  if (params.isEditable || params.selectionText) items.push({ label: 'Copy', role: 'copy', enabled: params.editFlags?.canCopy !== false });
  if (params.isEditable) items.push({ label: 'Paste', role: 'paste', enabled: params.editFlags?.canPaste !== false });
  if (items.length && items[items.length - 1].type !== 'separator') items.push({ type: 'separator' });
  items.push(
    { label: 'Back', action: 'back', enabled: !!params.canGoBack },
    { label: 'Forward', action: 'forward', enabled: !!params.canGoForward },
    { label: 'Reload', action: 'reload' },
    { type: 'separator' },
    { label: 'Inspect', action: 'inspect' },
  );
  return items;
}
