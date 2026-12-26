import {jakePushKey,pushKey,type PushKey} from './push-key';
import {supabase} from './supabase';
/**
 * Noyce notification service for desktop browsers and mobile Progressive Web Apps.
 * Supports Web Notification API, Service Worker showNotification, and optional Web Audio chime.
 */

export type NotificationStatus = 'granted' | 'denied' | 'default' | 'unsupported';

export interface NotificationPayload {
  title: string;
  body?: string;
  tag?: string;
  data?: Record<string, unknown>;
  icon?: string;
  silent?: boolean;
}

/** Check if Notification API is supported in this browser/device environment */
export function isNotificationSupported(): boolean {
  return typeof window !== 'undefined' && 'Notification' in window;
}

/** Current permission status */
export function getNotificationPermission(): NotificationStatus {
  if (nativePush()) {
    try { return localStorage.getItem(NATIVE_PUSH_KEY) === 'granted' ? 'granted' : 'default'; } catch { return 'default'; }
  }
  if (!isNotificationSupported()) return 'unsupported';
  return window.Notification.permission;
}

/** Whether alerts really reach this device: allowed, and with an address the account can send to. */
export async function deviceNotificationsOn(): Promise<boolean> {
  if (getNotificationPermission() !== 'granted') return false;
  if (nativePush()) return true;
  try {
    const registration = await navigator.serviceWorker?.getRegistration();
    return Boolean(await registration?.pushManager.getSubscription());
  } catch { return false; }
}

/** Check if currently running in installed standalone PWA mode */
export function isStandalonePWA(): boolean {
  if (typeof window === 'undefined') return false;
  const isStandaloneMedia = window.matchMedia('(display-mode: standalone)').matches;
  const isIOSStandalone = (window.navigator as unknown as { standalone?: boolean }).standalone === true;
  return isStandaloneMedia || isIOSStandalone;
}

/** Request notification permission from user */
export async function requestNotificationPermission(): Promise<boolean> {
  const push = nativePush();
  if (push) {
    const granted = (await push.requestPermissions().catch(() => ({ receive: 'denied' }))).receive === 'granted';
    try { localStorage.setItem(NATIVE_PUSH_KEY, granted ? 'granted' : 'denied'); } catch { /* storage unavailable */ }
    return granted;
  }
  if (!isNotificationSupported()) return false;
  try {
    const permission = await window.Notification.requestPermission();
    return permission === 'granted';
  } catch (err) {
    console.warn('[Noyce] Notification request error:', err);
    return false;
  }
}

/** Play a subtle geometric tone using Web Audio API (no external file dependency) */
function playChime() {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();

    osc.type = 'sine';
    osc.frequency.setValueAtTime(587.33, ctx.currentTime); // D5
    osc.frequency.exponentialRampToValueAtTime(880, ctx.currentTime + 0.12); // A5

    gain.gain.setValueAtTime(0.08, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.25);

    osc.connect(gain);
    gain.connect(ctx.destination);

    osc.start();
    osc.stop(ctx.currentTime + 0.25);
  } catch {
    // Audio context may be restricted before user gesture
  }
}

/** Send notification to desktop or mobile PWA */
export async function sendAppNotification(payload: NotificationPayload): Promise<boolean> {
  if (!isNotificationSupported()) return false;
  if (window.Notification.permission !== 'granted') return false;

  const title = payload.title || 'Noyce';
  const icon = payload.icon || '/icons/noyce-192.png';
  const options: NotificationOptions & { renotify?: boolean; vibrate?: number[] } = {
    body: payload.body || '',
    icon,
    badge: '/icons/noyce-badge.png',
    tag: payload.tag || 'noyce-alert',
    data: payload.data || { url: '/console' },
    renotify: true
  };

  if (!payload.silent) {
    playChime();
  }

  // Mobile PWA / Service Worker path (required for mobile notifications)
  if ('serviceWorker' in navigator) {
    try {
      const reg = await navigator.serviceWorker.getRegistration();
      if (reg && 'showNotification' in reg) {
        await reg.showNotification(title, {
          ...options,
          // Vibration pattern: buzz 150ms, pause 50ms, buzz 150ms
          ...({ vibrate: [150, 50, 150] } as unknown as object)
        });
        return true;
      }
    } catch (err) {
      console.warn('[Noyce] ServiceWorker notification error, falling back to window.Notification:', err);
    }
  }

  // Desktop browser fallback
  try {
    const notification = new window.Notification(title, options);
    notification.onclick = () => {
      window.focus();
      notification.close();
    };
    return true;
  } catch (err) {
    console.warn('[Noyce] Desktop notification error:', err);
    return false;
  }
}

/** Test notification for user verification */
export async function triggerTestNotification(): Promise<boolean> {
  const granted = await requestNotificationPermission();
  if (!granted) return false;

  return sendAppNotification({
    title: 'Noyce Notifications Ready',
    body: 'Alerts are configured for agent turns, approvals and completions on this device.',
    tag: 'noyce-test',
    data: { url: '/console' }
  });
}

/** Register PWA service worker */
export function registerPwaServiceWorker(): void {
  if (typeof window === 'undefined' || !('serviceWorker' in navigator)) return;

  window.addEventListener('load', () => {
    navigator.serviceWorker.register('/sw.js').then((reg) => {
      // Check for updates
      reg.addEventListener('updatefound', () => {
        const installingWorker = reg.installing;
        if (!installingWorker) return;
        installingWorker.addEventListener('statechange', () => {
          if (installingWorker.state === 'installed' && navigator.serviceWorker.controller) {
            console.info('[Noyce] PWA updated in background.');
          }
        });
      });
    }).catch((err) => {
      console.warn('[Noyce] Service worker registration failed:', err);
    });
  });
}

function urlBase64ToUint8Array(base64String: string): ArrayBuffer {
  const padding = '='.repeat((4 - (base64String.length % 4)) % 4);
  const base64 = (base64String + padding).replace(/-/g, '+').replace(/_/g, '/');
  const rawData = window.atob(base64);
  const buffer = new ArrayBuffer(rawData.length);
  const outputArray = new Uint8Array(buffer);
  for (let i = 0; i < rawData.length; ++i) {
    outputArray[i] = rawData.charCodeAt(i);
  }
  return buffer;
}

export interface PushSubscriptionResult {
  ok: boolean;
  subscription?: PushSubscription;
  error?: string;
}

type NativePush = {
  requestPermissions(): Promise<{ receive: string }>;
  register(): Promise<void>;
  unregister?(): Promise<void>;
  addListener(event: string, handler: (value: { value?: string; error?: string; notification?: { data?: { url?: string } } }) => void): Promise<unknown>;
};

function nativePush(): NativePush | undefined {
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { PushNotifications?: NativePush } } }).Capacitor;
  return cap?.isNativePlatform?.() ? cap.Plugins?.PushNotifications : undefined;
}

let nativeListeners = false;
const NATIVE_PUSH_KEY = 'noyce-native-push';
/** This phone's Firebase token, kept so signing out can remove it from the account. */
const NATIVE_TOKEN_KEY = 'noyce-native-push-token';

/** Registers with Firebase and resolves this phone's token (the same token each time). */
function nativeToken(push: NativePush, timeoutMs: number): Promise<string> {
  return new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('Notification setup timed out. Try again.')), timeoutMs);
    void push.addListener('registration', (value) => { clearTimeout(timer); if (value.value) resolve(value.value); });
    void push.addListener('registrationError', (value) => { clearTimeout(timer); reject(new Error(value.error || 'Notification setup failed.')); });
    void push.register();
  });
}

/**
 * A tap on a notification opens what it is about. Asked for as the page starts: the app holds the
 * tap that started it until somebody listens, and waiting for the computer would only show it late.
 */
export function openTapped(): void {
  const push = nativePush();
  if (!push || nativeListeners) return;
  nativeListeners = true;
  void push.addListener('pushNotificationActionPerformed', (action) => {
    const url = action.notification?.data?.url;
    if (url && url.startsWith('/')) window.location.assign(url);
  });
}

/** Which key the account's server was told of. */
const PUSH_KID_KEY = 'noyce-push-kid';
const toldKid = (key: PushKey | null) => { try { localStorage.setItem(PUSH_KID_KEY, key?.kid ?? ''); } catch { /* storage unavailable */ } };
/** The account may have dropped this device's address (a lost device, an ended sign-in): it is given again at the next connection. */
export const forgetPushKid = () => { try { localStorage.removeItem(PUSH_KID_KEY); } catch { /* storage unavailable */ } };

/**
 * On every connection to a computer: gives it the key it seals this device's notifications with,
 * and tells the server which key that is when it does not know yet.
 */
export async function keepPushSealed(command: (request: Record<string, unknown> & { type: string }, reply: string) => Promise<unknown>): Promise<void> {
  if (getNotificationPermission() !== 'granted') return;
  const key = await pushKey();
  if (!key) return;
  await command({ type: 'push_key', ...key }, 'push_key');
  let told: string | null = null;
  try { told = localStorage.getItem(PUSH_KID_KEY); } catch { /* storage unavailable */ }
  if (told !== key.kid) await subscribeToPushServer();
}

/**
 * This device's key for what Jake writes in a notification, for the key of his that `madeFor`
 * names, while it shows notifications. It is given to a computer only sealed with that key of his
 * (app-ui/data/jake-sealed.ts). With `null`, on a device without his key, it is forgotten.
 */
export const jakePushKeyHere = (madeFor: string | null): Promise<string | null> =>
  madeFor && getNotificationPermission() !== 'granted' ? Promise.resolve(null) : jakePushKey(madeFor);

/** Android app: registers this phone with Firebase and saves its token to the account. */
async function subscribeNativePush(push: NativePush, key: PushKey | null): Promise<PushSubscriptionResult> {
  const { receive } = await push.requestPermissions();
  if (receive !== 'granted') return { ok: false, error: 'Notification permission was denied.' };
  const token = await nativeToken(push, 15000);
  try { localStorage.setItem(NATIVE_TOKEN_KEY, token); } catch { /* storage unavailable */ }
  openTapped();
  const { data: { session } } = await supabase.auth.getSession();
  if (!session) return { ok: false, error: 'Sign in before enabling background notifications.' };
  const saved = await fetch('/api/push/subscription', { method: 'POST', signal: AbortSignal.timeout(15000), headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${session.access_token}` }, body: JSON.stringify({ fcm_token: token, kid: key?.kid }) });
  if (saved.ok) toldKid(key);
  return saved.ok ? { ok: true } : { ok: false, error: 'Could not save background notification setup. Try again when connected.' };
}

/** Subscribe mobile PWA or browser to VAPID Web Push server; the Android app uses Firebase. */
export async function subscribeToPushServer(): Promise<PushSubscriptionResult> {
  const push = nativePush();
  const key = await pushKey();
  if (push) {
    try { return await subscribeNativePush(push, key); }
    catch (err: unknown) { return { ok: false, error: err instanceof Error ? err.message : 'Notification setup failed.' }; }
  }
  if (!isNotificationSupported() || !('serviceWorker' in navigator)) {
    const isIos = typeof navigator !== 'undefined' && /iPad|iPhone|iPod/.test(navigator.userAgent);
    const standalone = typeof window !== 'undefined' && (window.matchMedia?.('(display-mode: standalone)').matches || (navigator as { standalone?: boolean }).standalone === true);
    if (isIos && !standalone) {
      return { ok: false, error: 'On iPhone/iPad, add Noyce to your Home Screen first to enable notifications.' };
    }
    return { ok: false, error: 'Push notifications are not supported on this browser.' };
  }

  const permission = await requestNotificationPermission();
  if (!permission) {
    return { ok: false, error: 'Notification permission was denied.' };
  }

  try {
    const keyRes = await fetch('/api/push/vapid-key',{signal:AbortSignal.timeout(15000)});
    const { configured, publicKey } = await keyRes.json();
    if (!configured || !publicKey) {
      return { ok: false, error: 'Server VAPID keys are not configured yet.' };
    }

    let timer:ReturnType<typeof setTimeout> | undefined;
    const reg=await Promise.race([
      navigator.serviceWorker.register('/sw.js').then(()=>navigator.serviceWorker.ready),
      new Promise<ServiceWorkerRegistration>((_,reject)=>{timer=setTimeout(()=>reject(new Error('Notification setup timed out. Reload this app and try again.')),10000);})
    ]).finally(()=>{if(timer)clearTimeout(timer);});
    let sub = await reg.pushManager.getSubscription();
    if (!sub) {
      sub = await reg.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: urlBase64ToUint8Array(publicKey)
      });
    }

    const {data:{session}}=await supabase.auth.getSession();
    if(!session)return {ok:false,error:'Sign in before enabling background notifications.'};
    const saved=await fetch('/api/push/subscription',{method:'POST',signal:AbortSignal.timeout(15000),headers:{'Content-Type':'application/json',Authorization:`Bearer ${session.access_token}`},body:JSON.stringify({...sub.toJSON(),kid:key?.kid})});
    if(!saved.ok)return {ok:false,error:'Could not save background notification setup. Try again when connected.'};
    toldKid(key);
    return { ok: true, subscription: sub };
  } catch (err: unknown) {
    const message = err instanceof Error ? err.message : 'Subscription failed';
    return { ok: false, error: message };
  }
}

/** Send a cold server-side Web Push test via VAPID */
export async function triggerServerPushTest(): Promise<{ ok: boolean; message: string }> {
  try {
    const registered=await subscribeToPushServer();
    if(!registered.ok)return {ok:false,message:registered.error || 'Notification registration failed.'};
    const {data:{session}}=await supabase.auth.getSession();
    if(!session)return {ok:false,message:'Sign in to test background notifications.'};
    const res = await fetch('/api/push/send', {
      method: 'POST',
      signal:AbortSignal.timeout(15000),
      headers: { 'Content-Type': 'application/json',Authorization:`Bearer ${session.access_token}` },
      body: JSON.stringify({event_id:`test-${crypto.randomUUID()}`,kind:'agent_event'})
    });

    const data = await res.json();
    if (res.ok && data.ok && data.devices > 0) {
      return { ok: true, message: 'The push service accepted the test. Check this device’s notification center.' };
    }
    return { ok: false, message: data.error || 'Push send rejected.' };
  } catch (err: unknown) {
    const message = err instanceof Error ? err.message : 'Server push failed';
    return { ok: false, message };
  }
}

/** Deletes one push address from the account. Without a session there is nothing to authorize it. */
async function removeAddress(destination: unknown, timeoutMs: number): Promise<boolean> {
  const {data:{session}}=await supabase.auth.getSession();
  if(!session)return true;
  const response=await fetch('/api/push/subscription',{method:'DELETE',signal:AbortSignal.timeout(timeoutMs),headers:{'Content-Type':'application/json',Authorization:`Bearer ${session.access_token}`},body:JSON.stringify(destination)});
  return response.ok;
}

/**
 * Revokes only this device's destination (browser push or the Android app); other devices keep theirs.
 * With localOnly the account copy is left alone, for when the account itself is already deleted.
 */
export async function disableDeviceNotifications({timeoutMs=10000,localOnly=false}:{timeoutMs?:number;localOnly?:boolean}={}):Promise<boolean>{
  try {
    const push=nativePush();
    if(push){
      let token:string|null=null;
      try{token=localStorage.getItem(NATIVE_TOKEN_KEY);}catch{/* storage unavailable */}
      // Phones that enabled notifications before the token was kept: ask Firebase for it again.
      if(!token && !localOnly && getNotificationPermission()==='granted')token=await nativeToken(push,timeoutMs);
      if(token && !localOnly && !(await removeAddress({fcm_token:token},timeoutMs)))return false;
      await push.unregister?.();
      try{localStorage.removeItem(NATIVE_TOKEN_KEY);localStorage.removeItem(NATIVE_PUSH_KEY);}catch{/* storage unavailable */}
      return true;
    }
    if(!('serviceWorker' in navigator))return true;
    const registration=await navigator.serviceWorker.getRegistration();
    const subscription=await registration?.pushManager.getSubscription();
    if(!subscription)return true;
    if(!localOnly && !(await removeAddress(subscription,timeoutMs)))return false;
    return await subscription.unsubscribe();
  }catch{return false;}
}

/**
 * Signing out: removes this device's push address while the session can still authorize it.
 * Never throws and gives up after timeoutMs, so a slow or failed removal never blocks signing out.
 */
export function removeDevicePushBeforeSignOut(timeoutMs=3000):Promise<boolean>{
  let timer:ReturnType<typeof setTimeout>|undefined;
  return Promise.race([
    disableDeviceNotifications({timeoutMs}),
    new Promise<boolean>((resolve)=>{timer=setTimeout(()=>resolve(false),timeoutMs);}),
  ]).finally(()=>clearTimeout(timer));
}
