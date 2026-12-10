import { branding } from './branding';

export function daemonUrl(value: unknown): string | null {
  if (typeof value !== 'object' || value === null) return null;
  const { port, token } = value as Record<string, unknown>;
  if (typeof port !== 'number' || !Number.isInteger(port) || port < 1 || port > 65535 ||
      typeof token !== 'string' || !/^[a-f0-9]{64}$/.test(token)) return null;
  return `http://127.0.0.1:${port}/?token=${token}`;
}

export function isDaemonNavigation(input: string, port: number): boolean {
  try {
    const url = new URL(input);
    return url.protocol === 'http:' && url.hostname === '127.0.0.1' &&
      (url.port || '80') === String(port) && !url.username && !url.password;
  } catch {
    return false;
  }
}

export function daemonEnvironment(env: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  return { ...env };
}

export function trayTooltip(value: unknown): string {
  if (typeof value !== 'object' || value === null) return 'Noyce: daemon unavailable';
  const rec = value as Record<string, unknown>;
  const count = rec.ongoing_count;
  if (typeof count !== 'number' || !Number.isSafeInteger(count) || count < 0) return 'Noyce: daemon unavailable';
  const awaiting = rec.awaiting_approval_count;
  if (typeof awaiting === 'number' && Number.isSafeInteger(awaiting) && awaiting > 0) {
    return `${count} ongoing session${count === 1 ? '' : 's'} · ${awaiting} awaiting approval (estimated)`;
  }
  return count === 0 ? 'No ongoing sessions (estimated)' : `${count} ongoing session${count === 1 ? '' : 's'} (estimated)`;
}

export function trayBadgeName(value: unknown): string {
  const count = value && typeof value === 'object' ? (value as Record<string, unknown>).ongoing_count : null;
  if (typeof count !== 'number' || !Number.isSafeInteger(count) || count < 1) return 'noyce-tray.ico';
  return `noyce-tray-${count > 9 ? '9plus' : count}.png`;
}

export function isAllowedResource(input: string, port: number): boolean {
  if (input.startsWith('data:image/')) return true;
  if (input.startsWith('blob:')) {
    try { return new URL(input).origin === new URL(`http://127.0.0.1:${port}`).origin; } catch { return false; }
  }
  try {
    const url = new URL(input);
    if (url.protocol === 'ws:') {
      return url.hostname === '127.0.0.1' && (url.port || '80') === String(port) &&
        !url.username && !url.password && !url.hash &&
        /^\/api\/v1\/sessions\/[^/]+\/pty$/.test(url.pathname);
    }
  } catch { return false; }
  return isDaemonNavigation(input, port);
}

export function isAllowedExternalUrl(input: string): boolean {
  try {
    const url = new URL(input);
    // Account sign-in with GitHub or Google opens the Supabase authorize page in the system browser.
    if (url.protocol === 'https:' && url.hostname.endsWith('.supabase.co') && url.pathname === '/auth/v1/authorize' && !url.port && !url.username && !url.password) return true;
    return url.protocol === 'https:' && url.hostname === new URL(branding.baseUrl).hostname &&
      !url.port && !url.username && !url.password && !url.search && (!url.hash || url.hash === '#privacy');
  } catch {
    return false;
  }
}

/**
 * A link the user clicked in a chat: an ordinary web address, opened in the system browser. Only
 * http and https, no embedded credentials, and a sane length; files, scripts and custom
 * protocols are never opened.
 */
export function isOpenableLink(input: string): boolean {
  if (typeof input !== 'string' || input.length > 2048) return false;
  try {
    const url = new URL(input);
    return (url.protocol === 'https:' || url.protocol === 'http:') && !url.username && !url.password && url.hostname !== '';
  } catch {
    return false;
  }
}

export function isAllowedSpotifyUri(input: unknown): input is string {
  if (typeof input !== 'string' || input.length > 128) return false;
  return input === 'spotify:' || /^spotify:(track|album|playlist|artist|episode|show):[A-Za-z0-9]{1,64}$/.test(input);
}

export function windowChrome(platform: string, dark: boolean): Pick<Electron.BrowserWindowConstructorOptions, 'titleBarStyle' | 'titleBarOverlay' | 'autoHideMenuBar'> {
  return {autoHideMenuBar:true,titleBarStyle:platform === 'darwin' ? 'hiddenInset' : 'hidden',
    ...(platform === 'darwin' ? {} : {titleBarOverlay:{color:'#00000000',symbolColor:dark ? '#ededee' : '#15191f',height:52}})};
}

export function desktopNotification(args: string[]): {title:string;body:string} | null {
  const index=args.indexOf('--noyce-notification');
  if(index < 0)return null;
  const body=args[index+1];
  // eslint-disable-next-line no-control-regex -- intentionally rejects control characters in notification text
  if(!body || body.length>512 || /[\x00-\x1f]/.test(body))return null;
  return {title:'Noyce',body};
}

export function workspaceLaunchHash(args:string[]):string | null {
  const index=args.indexOf('--noyce-open-hash'),hash=index<0?'':args[index+1];
  if(!hash || hash.length>8192 || !hash.startsWith('#sessions?'))return null;
  const query=new URLSearchParams(hash.slice('#sessions?'.length));
  return query.size===1 && Boolean(query.get('folder')) ? hash : null;
}

export function activationArguments(commandLine:string[],additionalData:unknown):string[]{
  const original=additionalData && typeof additionalData==='object' ? (additionalData as {argv?:unknown}).argv : null;
  return Array.isArray(original) && original.length<=32 && original.every(value=>typeof value==='string' && value.length<=8192) ? original : commandLine;
}
