// Updates the Android app itself: the console inside it refreshes on its own (bundle-refresh.mjs), but what is
// native, such as widgets and notifications, only changes with a new APK. The new APK is named by the same signed
// manifest; the native side (AppUpdatePlugin.java) downloads it, checks its SHA-256 and hands it to Android.
// Android itself refuses an APK signed by anyone else, and one older than the installed app.
import { isAllowedConsoleUrl, isNewerSemver, isPhoneAutoUpdateEnabled, verifyAssetSignature } from './bundle-refresh.mjs';

const RELEASES = 'https://github.com/NoyceDev/noyce/releases/download';

export function createShellUpdate({
  plugin,
  publicKeyHex,
  // Only a debug build passes one (boot.mjs).
  testServer = '',
  manifestUrl = testServer ? `${testServer}/latest.json` : 'https://noyce.dev/downloads/latest.json',
  fetchFn = (...args) => globalThis.fetch(...args),
  cryptoObj = globalThis.crypto,
  enabled = isPhoneAutoUpdateEnabled,
  changed = () => globalThis.dispatchEvent?.(new Event('noyce-shell-update')),
}) {
  // state: idle | checking | downloading | ready | allow | installing | error
  let status = { state: 'idle', current: '', next: '', error: '' };
  const set = (next) => { status = { ...status, ...next }; changed(); };
  const trusted = (url) => isAllowedConsoleUrl(url, [RELEASES]) || (testServer !== '' && String(url).startsWith(`${testServer}/`));
  const reason = (error) => String(error?.message || error || 'It did not work.');

  async function check({ manual = false } = {}) {
    if (['checking', 'downloading', 'ready', 'allow', 'installing'].includes(status.state)) return status;
    if (!manual && !enabled()) return status;
    try {
      const { version: current } = await plugin.info();
      set({ state: 'checking', current, error: '' });
      const answer = await fetchFn(manifestUrl, { cache: 'no-store' });
      if (!answer.ok) throw new Error('The update server did not answer. Try again later.');
      const manifest = await answer.json();
      const asset = manifest?.platforms?.android;
      if (!asset || !isNewerSemver(current, manifest.version)) { set({ state: 'idle', next: '' }); return status; }
      const signature = await verifyAssetSignature({ version: manifest.version, platform: 'android', sha256: asset.sha256, assetSignature: asset.asset_signature }, publicKeyHex, cryptoObj);
      if (signature !== 'valid' || !trusted(asset.url)) throw new Error('The update could not be verified, so it was not downloaded.');
      set({ state: 'downloading', next: manifest.version });
      await plugin.download({ url: asset.url, sha256: asset.sha256 });
      set({ state: 'ready' });
    } catch (error) {
      // Being offline is no news to anyone who did not ask.
      set(manual ? { state: 'error', error: reason(error) } : { state: 'idle' });
    }
    return status;
  }

  /** Hands the APK to Android. When the person has not allowed installs from Noyce yet, the state says `allow`. */
  async function install() {
    set({ state: 'installing', error: '' });
    try {
      const { needs } = await plugin.install();
      set({ state: needs === 'allow' ? 'allow' : 'installing' });
    } catch (error) {
      set({ state: 'ready', error: reason(error) });
    }
    return status;
  }

  /** Opens Android's own switch for installs from Noyce, and goes on when the person comes back with it on. */
  async function allow() {
    const { allowed } = await plugin.allow();
    return allowed ? install() : (set({ state: 'allow', error: 'The switch is still off, so Android cannot install the update. Nothing was changed.' }), status);
  }

  return { get status() { return status; }, check, install, allow };
}
