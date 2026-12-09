// The encrypted Remote channel to the user's desktop (SPEC 3.15). Finds the desktop through
// the account directory, has it approve this device once, then speaks the sealed protocol over
// the relay. Requests resolve with the first reply of the expected type; reconnects on its own.
import { createChannel, generateKeyPair } from '../../lib/remote-crypto.mjs';
import { deviceProof, enrollmentDevice, forgetDevice, rememberDevice, savedDevice, type DeviceOffer } from '../../lib/remote-device';
import { remoteRequestParts } from '../../lib/remote-upload.mjs';
import { supabase } from '../../lib/supabase';
import { parseHostCapabilities, pickActiveHost, type HostCapabilities, type PairedHost } from './host-selection';
import { offlineChatStore } from './offline-history';
import { ago } from '../ui/format';
import { CommandError } from './source';

export type LinkState = 'signed-out' | 'finding' | 'no-desktop' | 'approving' | 'connecting' | 'ready' | 'offline';

type Reply = { type: string; session_id?: string; [key: string]: unknown };
type Waiter = { id: string; requestType?: string; type: string; match?: (r: Reply) => boolean; resolve: (r: Reply) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> };
type Sealed = { seal(value: unknown): Promise<unknown>; open(frame: unknown): Promise<unknown> };

/** How long the page may be hidden before its link is rebuilt on return (a locked phone). */
export const RECONNECT_AFTER_AWAY_MS = 8000;

/** How long a connection may take from a fresh start to ready before it is abandoned and retried. */
const HANDSHAKE_MS = 20000;

/**
 * Settles with `promise`, or fails once `ms` pass. A phone back from the background can leave the
 * session or device-key lookup waiting for good, and the link must never wait on it forever.
 */
/** Setup failures the phone explains on their own line; thrown and matched by these exact values. */
export const SETUP_TIMEOUT = 'A setup step did not answer';
export const DESKTOP_TOO_OLD = 'Update your desktop app.';
export const PAIRING_GONE = 'Missing device key';

export function within<T>(promise: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const limit = new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(SETUP_TIMEOUT)), ms); });
  return Promise.race([promise, limit]).finally(() => clearTimeout(timer));
}

const ACTIVE_HOST_KEY = 'noyce-active-host';
// Matches the Devices list. The heartbeat is every 5 s but stamped by the desktop's own clock, so
// this is only a hint: it never stops a phone that is already approved from trying the relay.
const ONLINE_WINDOW_MS = 3 * 60 * 1000;

/**
 * What the phone shows when setting up a link fails: what went wrong and what to do. Only known
 * setup failures get their own line; anything else is treated as a directory or relay that did not answer.
 */
export function setupFailureReason(error: unknown, online: boolean): string {
  if (!online) return 'This device is offline. It reconnects on its own once it is back online.';
  const message = error instanceof Error ? error.message : '';
  if (message === DESKTOP_TOO_OLD) return 'Noyce on your computer is older than this app. Update Noyce on your computer; this phone connects once it is updated.';
  if (message === PAIRING_GONE) return 'This phone\'s saved pairing with your desktop was removed, so it will ask your desktop to approve it again. Accept the prompt in Noyce on your computer.';
  if (message === SETUP_TIMEOUT) return 'Setting up the link took too long on this device. Retrying in 15 seconds.';
  return 'Could not reach the account directory or the relay. Retrying in 15 seconds.';
}

export class RemoteLink {
  state: LinkState = 'finding';
  desktopName = '';
  desktopId = '';
  /** A desktop the person switched to this session: kept even while it is away. */
  private switchedTo = '';
  hosts: PairedHost[] = [];
  capabilities: HostCapabilities | null = null;
  reason = '';
  private listeners = new Set<() => void>();
  private changeListeners = new Set<(change: { topics: string[]; deleted: string[]; chats?: string[] }) => void>();
  private terminalListeners = new Set<(frame: { session_id: string; data_b64: string; cols?: number; rows?: number }) => void>();
  private socket: WebSocket | null = null;
  private channel: Sealed | null = null;
  private waiters: Waiter[] = [];
  private nextRequestId = 0;
  private chunks = '';
  private outgoing: Promise<void> = Promise.resolve();
  private incoming: Promise<void> = Promise.resolve();
  private epoch = 0;
  private retry: ReturnType<typeof setTimeout> | null = null;
  /** Failed attempts in a row; spaces retries out so a flapping link never hammers the relay. */
  private failures = 0;
  private started = false;
  private hiddenAt = 0;

  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** Change notices the desktop pushes over the link (see data/changes.ts); older desktops send none. */
  onDataChanged(fn: (change: { topics: string[]; deleted: string[]; chats?: string[] }) => void): () => void {
    this.changeListeners.add(fn);
    return () => this.changeListeners.delete(fn);
  }

  /** Pushed terminal output frames (`terminal_output`) when `terminal_subscribe` is active. */
  onTerminalOutput(fn: (frame: { session_id: string; data_b64: string; cols?: number; rows?: number }) => void): () => void {
    this.terminalListeners.add(fn);
    return () => this.terminalListeners.delete(fn);
  }

  /** Rebuilds the link now (the Reconnect button). */
  reconnect() {
    this.reason = '';
    this.failures = 0;
    void this.connect();
  }

  /** Switches the active paired desktop host and reconnects immediately. */
  selectHost(desktopId: string) {
    if (!desktopId || desktopId === this.desktopId) return;
    try { localStorage.setItem(ACTIVE_HOST_KEY, desktopId); } catch { /* storage unavailable */ }
    this.desktopId = desktopId;
    this.switchedTo = desktopId;
    const match = this.hosts.find((h) => h.id === desktopId);
    if (match) this.desktopName = match.name;
    this.capabilities = null;
    this.reason = '';
    this.failures = 0;
    this.listeners.forEach((fn) => fn());
    void this.connect();
  }

  private set(state: LinkState) {
    if (state === 'ready') { this.reason = ''; this.failures = 0; }
    this.state = state;
    this.listeners.forEach((fn) => fn());
  }

  start() {
    if (this.started) return;
    this.started = true;
    void this.connect();
    // Signing out (or in) on another tab or device must move this link too.
    supabase.auth.onAuthStateChange((event) => {
      if (event === 'SIGNED_OUT') { this.reason = ''; this.failures = 0; void this.connect(); }
    });
    // A phone that was locked or lost signal keeps a socket that looks open but is dead, and the
    // relay may still hold it. On coming back, reconnect unless the link was never away.
    const comeBack = () => {
      if (this.state === 'signed-out' || this.state === 'no-desktop' || this.state === 'approving') return;
      const away = this.hiddenAt ? Date.now() - this.hiddenAt : 0;
      this.hiddenAt = 0;
      if (away > RECONNECT_AFTER_AWAY_MS || this.state !== 'ready' || !this.socket || this.socket.readyState !== WebSocket.OPEN) void this.connect();
    };
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') this.hiddenAt = Date.now();
      else comeBack();
    });
    window.addEventListener('pageshow', comeBack);
    window.addEventListener('online', () => { if (this.state !== 'ready') void this.connect(); });
  }

  /** Sends a request and resolves with the first reply of `type` (optionally matching). */
  request(value: Record<string, unknown>, type: string, match?: (r: Reply) => boolean, timeoutMs = 15000): Promise<Reply> {
    return new Promise((resolve, reject) => {
      if (this.state !== 'ready') return reject(new Error('Your desktop is not connected.'));
      // The desktop echoes this back, so a reply is matched to the request that asked for it. Two
      // requests of one type about one chat (two files in the editor) answer out of order when the
      // desktop reads them concurrently, and `type` alone would hand one the other's answer.
      const id = typeof value.request_id === 'string' ? value.request_id : `rq-${(this.nextRequestId += 1).toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
      const sent = { ...value, request_id: id };
      const waiter: Waiter = { id, requestType: typeof value.type === 'string' ? value.type : undefined, type, match, resolve, reject, timer: setTimeout(() => {
        this.waiters = this.waiters.filter((w) => w !== waiter);
        reject(new Error('Your desktop did not answer. Check that it is awake.'));
      }, timeoutMs) };
      this.waiters.push(waiter);
      this.send(sent).catch((e: Error) => {
        clearTimeout(waiter.timer);
        this.waiters = this.waiters.filter((w) => w !== waiter);
        reject(e);
      });
    });
  }

  private send(value: object): Promise<void> {
    const socket = this.socket;
    const channel = this.channel;
    this.outgoing = this.outgoing.catch(() => undefined).then(async () => {
      if (!socket || !channel || socket.readyState !== WebSocket.OPEN || socket !== this.socket) throw new Error('Connection closed');
      for (const part of remoteRequestParts(value)) {
        const frame = await channel.seal(part);
        socket.send(new TextEncoder().encode(JSON.stringify(frame)));
        // A dead socket never drains; waiting on it would hold every later send, on every later link.
        while (socket.bufferedAmount > 256 * 1024) {
          if (socket !== this.socket || socket.readyState !== WebSocket.OPEN) throw new Error('Connection closed');
          await new Promise((r) => setTimeout(r, 20));
        }
      }
    });
    return this.outgoing;
  }

  private deliver(reply: Reply) {
    // Not an answer to any request: the desktop telling this device that its data changed.
    if (reply.type === 'changed') {
      const topics = Array.isArray(reply.topics) ? reply.topics.map(String) : [];
      const deleted = Array.isArray(reply.deleted) ? reply.deleted.map(String) : [];
      const chats = Array.isArray(reply.chats) ? reply.chats.map(String) : undefined;
      if (topics.length) this.changeListeners.forEach((fn) => fn({ topics, deleted, chats }));
      return;
    }
    if (reply.type === 'terminal_output' && typeof reply.session_id === 'string' && typeof reply.data_b64 === 'string') {
      const frame = {
        session_id: reply.session_id,
        data_b64: reply.data_b64,
        cols: typeof reply.cols === 'number' ? reply.cols : undefined,
        rows: typeof reply.rows === 'number' ? reply.rows : undefined,
      };
      this.terminalListeners.forEach((fn) => fn(frame));
      return;
    }
    // A desktop that echoes the request id answers exactly one waiter, whatever order replies
    // arrive in. Older desktops send none, so the type and request_type paths below still stand.
    // Only when the reply is the one this request waits for: a request whose answer arrives later
    // as its own message must not be settled by an echo that happens to carry the same id.
    if (typeof reply.request_id === 'string') {
      const exact = this.waiters.findIndex((w) => w.id === reply.request_id && (reply.type === 'error' || w.type === reply.type));
      if (exact >= 0) {
        const [waiter] = this.waiters.splice(exact, 1);
        clearTimeout(waiter.timer);
        if (reply.type === 'error') waiter.reject(new CommandError(reply));
        else waiter.resolve(reply);
      }
      // A reply that names its request and finds no one waiting is late: its asker has already
      // timed out. Falling through to match it by type alone would hand it to a different
      // request of the same kind, which is how one file's contents reached another file's tab.
      return;
    }
    if (reply.type === 'error') {
      // The desktop names the request an error answers; older desktops do not, so fall back to
      // the oldest request rather than leave it waiting.
      const named = typeof reply.request_type === 'string' ? this.waiters.findIndex((w) => w.requestType === reply.request_type) : -1;
      const waiter = named >= 0 ? this.waiters.splice(named, 1)[0] : typeof reply.request_type === 'string' ? undefined : this.waiters.shift();
      if (waiter) {
        clearTimeout(waiter.timer);
        waiter.reject(new CommandError(reply));
      }
      return;
    }
    const index = this.waiters.findIndex((w) => w.type === reply.type && (!w.match || w.match(reply)));
    if (index < 0) return;
    const [waiter] = this.waiters.splice(index, 1);
    clearTimeout(waiter.timer);
    waiter.resolve(reply);
  }

  /** Picks the newest desktop with account access on and returns its approved offer. */
  private async findOffer(owner: string, epoch: number): Promise<{ offer: DeviceOffer; name: string } | 'pending' | 'away' | 'remote-off' | null> {
    const hosts = await supabase.from('spawnt_desktops').select('id,name,last_seen_at,remote_enabled').eq('user_id', owner).abortSignal(AbortSignal.timeout(10000));
    if (hosts.error) throw new Error('Directory unavailable');
    const nowMs = Date.now();
    this.hosts = [...(hosts.data || [])]
      .sort((a, b) => Date.parse(b.last_seen_at) - Date.parse(a.last_seen_at))
      .map((h) => ({
        id: h.id,
        name: h.name || 'Your desktop',
        lastSeenAt: h.last_seen_at,
        online: Number.isFinite(Date.parse(h.last_seen_at)) && nowMs - Date.parse(h.last_seen_at) < ONLINE_WINDOW_MS,
        remoteEnabled: Boolean(h.remote_enabled),
      }));
    let preferredId = this.desktopId;
    if (!preferredId) {
      try { preferredId = localStorage.getItem(ACTIVE_HOST_KEY) || ''; } catch { preferredId = ''; }
    }
    const desktop = pickActiveHost(this.hosts, preferredId || null, Boolean(this.switchedTo) && this.switchedTo === preferredId);
    if (!desktop) {
      // Desktops exist but none has Remote on: say so rather than "no desktop is shared".
      if (!this.hosts.length) return null;
      this.desktopId = this.hosts[0].id;
      this.desktopName = this.hosts[0].name;
      return 'remote-off';
    }
    this.desktopId = desktop.id;
    this.desktopName = desktop.name || 'Your desktop';
    for (let attempt = 0; attempt < 10; attempt++) {
      if (epoch !== this.epoch) return null;
      let saved = await within(enrollmentDevice(owner, desktop.id), 10000);
      const requests = await supabase.from('spawnt_device_requests').select('id,state,revoked,offer').eq('user_id', owner).eq('desktop_id', desktop.id).eq('id', saved.offer.request_id!).abortSignal(AbortSignal.timeout(10000));
      if (requests.error) throw new Error('Directory unavailable');
      const request = requests.data?.[0];
      if (request?.revoked) {
        await forgetDevice(owner, desktop.id);
        continue;
      }
      if (!request) {
        if (!saved.enrollment) {
          await forgetDevice(owner, desktop.id);
          saved = await enrollmentDevice(owner, desktop.id);
        }
        const kind = matchMedia('(pointer:coarse)').matches ? 'Phone' : 'Browser';
        const { error } = await supabase.from('spawnt_device_requests').insert({ user_id: owner, desktop_id: desktop.id, id: saved.offer.request_id, public_key: saved.enrollment!.publicHex, name: `${kind} ${saved.offer.request_id!.slice(-4)}` });
        if (error) throw error;
      }
      if (request?.offer && request.state === 'approved') return { offer: { ...request.offer, owner_id: owner, desktop_id: desktop.id, request_id: request.id }, name: this.desktopName };
      // Waiting here for an approval from a desktop that is away would never end. The request is
      // already filed, so the desktop shows it when it comes back.
      if (!desktop.online) return 'away';
      this.set('approving');
      await new Promise((r) => setTimeout(r, 3000));
    }
    return epoch === this.epoch ? 'pending' : null;
  }

  private async connect() {
    const epoch = ++this.epoch;
    if (this.retry) clearTimeout(this.retry);
    this.socket?.close();
    this.socket = null;
    this.channel = null;
    // Each link starts with empty queues: work stuck on an old link must not hold up this one.
    this.outgoing = Promise.resolve();
    this.incoming = Promise.resolve();
    this.chunks = '';
    try {
      const { data: { session } } = await within(supabase.auth.getSession(), 10000);
      if (epoch !== this.epoch) return;
      if (!session) return this.set('signed-out');
      this.set(this.state === 'ready' ? 'connecting' : 'finding');
      // Approval can take a while (the desktop shows a prompt); the directory calls inside time out on their own.
      const found = await this.findOffer(session.user.id, epoch);
      if (epoch !== this.epoch) return;
      if (found === 'pending') {
        this.reason = 'Your desktop has not approved this phone yet. Open Noyce on it and accept, then it connects on its own.';
        this.set('offline');
        this.retry = setTimeout(() => void this.connect(), 5000);
        return;
      }
      if (found === 'away' || found === 'remote-off') {
        const host = this.hosts.find((h) => h.id === this.desktopId);
        const seen = host?.lastSeenAt ? ` It was last seen ${ago(host.lastSeenAt)} ago.` : '';
        this.reason = found === 'away'
          ? `${this.desktopName} is not online.${seen} Open Noyce on it and check it is signed in to your account (Settings, Account); this connects on its own once it is back.`
          : `Remote is turned off on ${this.desktopName}. Turn it on there in Settings, Devices and phone.`;
        this.set('offline');
        this.retry = setTimeout(() => void this.connect(), 15000);
        return;
      }
      if (!found) return this.set('no-desktop');
      const link = found.offer;
      if (!/^[a-zA-Z0-9_-]{16,128}$/.test(link.room) || !/^[0-9a-f]{64}$/.test(link.key) || link.protocol_version !== 3) throw new Error(DESKTOP_TOO_OLD);
      const saved = await within(savedDevice(session.user.id, link.desktop_id!), 10000);
      let proofKey = saved?.proofKey || null;
      const keys = proofKey ? await generateKeyPair() : saved?.enrollment;
      // Removed since it was looked up (another tab, sign-out, app lock); the next try pairs again.
      if (!keys) throw new Error(PAIRING_GONE);
      this.set('connecting');
      const ws = new WebSocket(`${link.relay.replace(/\/$/, '')}/${link.room}?role=phone`);
      ws.binaryType = 'arraybuffer';
      this.socket = ws;
      // A socket that opens but never finishes the handshake would sit at "connecting" for good.
      let unanswered = false;
      let removed = false;
      const handshake = setTimeout(() => { if (ws === this.socket && this.state !== 'ready') { unanswered = true; ws.close(); } }, HANDSHAKE_MS);
      let helloTimer: ReturnType<typeof setInterval> | undefined;
      const hello = () => { if (ws.readyState === WebSocket.OPEN) ws.send(new TextEncoder().encode(JSON.stringify({ type: 'hello', public_key: keys.publicHex }))); };
      let opened = false;
      ws.onopen = () => { opened = true; hello(); helloTimer = setInterval(hello, 2000); };
      ws.onmessage = (event) => {
        this.incoming = this.incoming.then(async () => {
          if (ws !== this.socket || epoch !== this.epoch) return;
          const frame = JSON.parse(new TextDecoder().decode(event.data as ArrayBuffer));
          if (frame.type === 'challenge') {
            clearInterval(helloTimer);
            if (!/^[a-f0-9]{32}$/.test(frame.nonce)) throw new Error('Invalid challenge');
            this.channel = (await createChannel(keys, link.key, `${link.room}:${frame.nonce}`, 'phone')) as Sealed;
            if (proofKey) {
              const proof = await deviceProof(proofKey, `${link.room}:${frame.nonce}:${keys.publicHex}`);
              await this.send({ type: 'resume', proof });
            } else await this.send({ type: 'enroll' });
            return;
          }
          const message = (await this.channel!.open(frame)) as Reply & { data?: string; final?: boolean };
          if (message.type !== 'chunk' || typeof message.data !== 'string') throw new Error('Invalid response');
          this.chunks += message.data;
          if (!message.final) return;
          const reply = JSON.parse(this.chunks) as Reply;
          this.chunks = '';
          if (reply.type === 'trusted' && typeof reply.secret === 'string') {
            proofKey = await rememberDevice(link, reply.secret);
            this.set('ready');
            void this.refreshCapabilities();
          } else if (reply.type === 'resumed') {
            this.set('ready');
            void this.refreshCapabilities();
          }
          else if (reply.type === 'resume_rejected') {
            removed = true;
            await forgetDevice(session.user.id, link.desktop_id);
            await offlineChatStore.clearScope(session.user.id, link.desktop_id).catch(() => undefined);
            ws.close();
          } else this.deliver(reply);
        }).catch(() => ws.close());
      };
      ws.onclose = (event) => {
        clearInterval(helloTimer);
        clearTimeout(handshake);
        if (ws !== this.socket || epoch !== this.epoch) return;
        this.waiters.splice(0).forEach((w) => { clearTimeout(w.timer); w.reject(new Error('Connection lost')); });
        this.reason = removed ? 'This phone was removed from your desktop. It will ask your desktop to approve it again; accept the prompt there.'
          : event.reason === 'Peer disconnected' ? 'Your desktop went away. It may be asleep or closed.'
          : navigator.onLine === false ? 'This device is offline.'
          : unanswered ? 'Your desktop did not answer. Wake it and make sure Noyce is open; this retries on its own.'
          : !opened ? 'Another device may already be connected to your desktop, or the relay is unreachable.'
          : 'The connection dropped. Reconnecting on its own.';
        this.set('offline');
        // 2s, 4s, 8s ... up to 30s; a link that came up resets this.
        this.retry = setTimeout(() => void this.connect(), Math.min(30000, 2000 * 2 ** Math.min(this.failures++, 4)));
      };
    } catch (error) {
      if (epoch !== this.epoch) return;
      this.reason = setupFailureReason(error, navigator.onLine !== false);
      this.set('offline');
      this.retry = setTimeout(() => void this.connect(), 15000);
    }
  }

  private async refreshCapabilities() {
    try {
      const reply = await this.request({ type: 'host_capabilities' }, 'host_capabilities', undefined, 5000);
      const parsed = parseHostCapabilities(reply);
      if (parsed) {
        this.capabilities = parsed;
        this.listeners.forEach((fn) => fn());
      }
    } catch { /* older daemon without host_capabilities */ }
  }
}
