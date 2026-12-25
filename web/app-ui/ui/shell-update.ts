// Updates the Android app itself. The app shows this console from noyce.dev, so its screens are always
// current, but what is native, such as widgets and notifications, only changes with a new APK. The APK is
// named by the same signed manifest as every other package. The native side (AppUpdatePlugin.java) holds the
// key, allows only Noyce's release address, checks the SHA-256 and hands the APK to Android, which refuses
// one signed by anyone else and one older than the installed app.
export interface ShellUpdateStatus { state: 'idle' | 'checking' | 'downloading' | 'ready' | 'allow' | 'installing' | 'error'; current: string; next: string; error: string }
export interface ShellUpdate { readonly status: ShellUpdateStatus; check(options?: { manual?: boolean }): Promise<ShellUpdateStatus>; install(): Promise<ShellUpdateStatus>; allow(): Promise<ShellUpdateStatus> }

/** The Android app's updater; undefined in a browser and on a computer. */
export const shellUpdate = () => (window as unknown as { noyceShellUpdate?: ShellUpdate }).noyceShellUpdate;

/** What the phone says about its own update, and the one thing the person can press. */
export function describeShellUpdate(u: ShellUpdateStatus): { text: string; error: string; action: { label: string; run: 'install' | 'allow' | 'check' } | null } {
  const next = u.next ? `Noyce ${u.next}` : 'The new version';
  switch (u.state) {
    case 'checking': return { text: 'Checking for a new version...', error: '', action: null };
    case 'downloading': return { text: `${next} is downloading.`, error: '', action: null };
    case 'ready': return { text: `${next} is ready. Android may ask you to confirm; Noyce closes, and you open it again. Your chats stay on your computer.`, error: u.error, action: { label: 'Install', run: 'install' } };
    case 'allow': return { text: `Android asks once whether Noyce may install its own updates. Turn on "Allow from this source" on the next page, then come back.`, error: u.error, action: { label: 'Open the switch', run: 'allow' } };
    case 'installing': return { text: `Android is installing ${next}. Open Noyce again when it closes.`, error: '', action: null };
    case 'error': return { text: '', error: u.error, action: { label: 'Try again', run: 'check' } };
    default: return { text: u.current ? `You have Noyce ${u.current}.` : '', error: '', action: { label: 'Check now', run: 'check' } };
  }
}

export function runShellUpdate(run: 'install' | 'allow' | 'check'): void {
  const updater = shellUpdate();
  if (updater) void (run === 'check' ? updater.check({ manual: true }) : updater[run]());
}

export interface AppUpdatePlugin {
  info(): Promise<{ version: string; key: string }>;
  download(what: { url: string; sha256: string }): Promise<unknown>;
  install(): Promise<{ needs?: string }>;
  allow(): Promise<{ allowed: boolean }>;
}

const newer = (current: string, next: string) => {
  const [a, b] = [current, next].map((it) => /^(\d+)\.(\d+)\.(\d+)$/.exec(it)?.slice(1).map(Number));
  if (!a || !b) return false;
  const at = a.findIndex((n, i) => n !== b[i]);
  return at >= 0 && b[at] > a[at];
};
const bytes = (hex: string) => Uint8Array.from(hex.match(/../g) ?? [], (it) => parseInt(it, 16));

/** Whether Noyce signed this package. A WebView from before Ed25519 cannot tell; Android's own check of the APK remains. */
async function signed(text: string, signature: string, key: string): Promise<boolean> {
  if (!/^[0-9a-f]{128}$/i.test(signature) || !/^[0-9a-f]{64}$/i.test(key)) return false;
  let imported: CryptoKey;
  try {
    imported = await crypto.subtle.importKey('raw', bytes(key), { name: 'Ed25519' }, false, ['verify']);
  } catch (error) {
    return (error as Error).name === 'NotSupportedError';
  }
  return crypto.subtle.verify('Ed25519', imported, bytes(signature), new TextEncoder().encode(text));
}

const enabled = () => { try { return localStorage.getItem('noyce_phone_auto_update') !== '0'; } catch { return true; } };

export function createShellUpdate(plugin: AppUpdatePlugin, { fetchFn = (url: string) => fetch(url, { cache: 'no-store' }), isOn = enabled, changed = () => { window.dispatchEvent(new Event('noyce-shell-update')); } } = {}): ShellUpdate {
  let status: ShellUpdateStatus = { state: 'idle', current: '', next: '', error: '' };
  const set = (next: Partial<ShellUpdateStatus>) => { status = { ...status, ...next }; changed(); return status; };
  const reason = (error: unknown) => (error as Error)?.message || 'It did not work.';

  async function check({ manual = false } = {}) {
    if (!['idle', 'error'].includes(status.state) || (!manual && !isOn())) return status;
    try {
      const { version: current, key } = await plugin.info();
      set({ state: 'checking', current, error: '' });
      const answer = await fetchFn('/downloads/latest.json');
      if (!answer.ok) throw new Error('The update server did not answer. Try again later.');
      const { version, platforms } = await answer.json();
      const asset = platforms?.android;
      if (!asset || !newer(current, version)) return set({ state: 'idle', next: '' });
      if (!await signed(`noyce-update-asset:v1\n${version}\nandroid\n${asset.sha256}`, String(asset.asset_signature), key)) throw new Error('The update could not be verified, so it was not downloaded.');
      set({ state: 'downloading', next: version });
      await plugin.download({ url: asset.url, sha256: asset.sha256 });
      return set({ state: 'ready' });
    } catch (error) {
      // Being offline is no news to anyone who did not ask.
      return set(manual ? { state: 'error', error: reason(error) } : { state: 'idle' });
    }
  }

  /** Hands the APK to Android. When the person has not allowed installs from Noyce yet, the state says `allow`. */
  async function install() {
    set({ state: 'installing', error: '' });
    try {
      const { needs } = await plugin.install();
      return set({ state: needs === 'allow' ? 'allow' : 'installing' });
    } catch (error) {
      return set({ state: 'ready', error: reason(error) });
    }
  }

  /** Opens Android's own switch for installs from Noyce, and goes on when the person comes back with it on. */
  async function allow() {
    const { allowed } = await plugin.allow();
    return allowed ? install() : set({ state: 'allow', error: 'The switch is still off, so Android cannot install the update. Nothing was changed.' });
  }

  return { get status() { return status; }, check, install, allow };
}

/** Starts the updater in the Android app; does nothing in a browser and in an app from before it had one. */
export function startShellUpdate(): void {
  const page = window as unknown as { noyceShellUpdate?: ShellUpdate; Capacitor?: { Plugins?: { AppUpdate?: AppUpdatePlugin } } };
  const plugin = page.Capacitor?.Plugins?.AppUpdate;
  if (!plugin || page.noyceShellUpdate) return;
  const updater = createShellUpdate(plugin);
  page.noyceShellUpdate = updater;
  window.setTimeout(() => void updater.check(), 3000);
  // An app left open for days looks again when the person comes back to it.
  document.addEventListener('visibilitychange', () => { if (!document.hidden) void updater.check(); });
}
