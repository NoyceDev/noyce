// The encrypted Remote channel to the user's desktop (SPEC 3.15). Finds the desktop through
// the account directory, has it approve this device once, then speaks the sealed protocol over
// the relay. Requests resolve with the first reply of the expected type; reconnects on its own.
import { createChannel, generateKeyPair } from '../../lib/remote-crypto.mjs';
import { deviceProof, enrollmentDevice, forgetDevice, rememberDevice, savedDevice, type DeviceOffer } from '../../lib/remote-device';
import { remoteRequestParts } from '../../lib/remote-upload.mjs';
import { forgetPushKid } from '../../lib/notifications';
import { supabase } from '../../lib/supabase';
import { finishLost, lostComputers, lostEntry, lostMarker } from './lost-device';
import { hostPaused, otherHostsOnline, parseHostCapabilities, pickActiveHost, type HostCapabilities, type PairedHost, type SwitchOffer } from './host-selection';
import { offlineChatStore } from './offline-history';
import { clearOutbox } from './outbox';
import { ago } from '../ui/format';
import { REMOTE_SWITCH_PLACE } from '../ui/remote-toggle';
import { CommandError } from './source';
import { canRepeat, canWait, dedupeKey, isWrite, requestPriority, RequestLane } from './request-lane';
import { remoteTiming } from './remote-timing';

export type LinkState = 'signed-out' | 'finding' | 'no-desktop' | 'approving' | 'connecting' | 'ready' | 'offline';

type Reply = { type: string; session_id?: string; [key: string]: unknown };
type Waiter = { id: string; requestType?: string; type: string; match?: (r: Reply) => boolean; resolve: (r: Reply) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> };
type Sealed = { seal(value: unknown): Promise<unknown>; open(frame: unknown): Promise<unknown> };

/** How long the page may be hidden before its link is rebuilt on return (a locked phone). */
export const RECONNECT_AFTER_AWAY_MS = 8000;

/** How long that link gets to show it still works before it is rebuilt. */
export const STILL_THERE_MS = 700;
/** How often a phone says hello until the desktop hears it. */
export const HELLO_MS = 500;
/** A start, a return to the app or a drop is not "offline" yet: it gets this long to come back. */
export const QUIET_MS = 15000;

/**
 * How long the selected computer may stay silent before another one is offered. A normal reconnect
 * is over long before: a drop is back within QUIET_MS (15 s), and two full tries, the slowest that
 * still work, take 8 s, 2 s of waiting and 20 s. Noyce starting again after an update fits too.
 */
export const NOT_ANSWERING_MS = 45000;
/** Nothing to offer yet: how soon it looks again. */
export const LOOK_AGAIN_MS = 10000;
/** Said while the relay does not answer: no computer can be reached, so none is offered. */
export const REMOTE_UNREACHABLE = 'Remote cannot be reached right now, so none of your computers can be. This connects on its own once it is back.';
/** How long a connection may take from a fresh start to ready before it is abandoned and retried. */
const HANDSHAKE_MS = 20000;
/** The first attempt after a cold open is cut short: a quiet relay then is retried at once, not after 20 s. */
export const FIRST_HANDSHAKE_MS = 8000;
/** The first retry after any failure waits this long; later ones back off from it. */
export const FIRST_RETRY_MS = 2000;
/** One directory answer is shared by every connect attempt that asks within this time. */
const DIRECTORY_SHARE_MS = 2000;
/** The last link that reached ready: lets a cold open try the relay before the account answers. */
const LAST_LINK_KEY = 'noyce-last-link';
/**
 * A link opened from the saved offer may read at once, but writes wait for the account directory
 * to confirm the desktop. If the directory errors or never answers, they go ahead after this
 * long: the end-to-end handshake still proves the desktop is the one this phone paired with.
 */
export const WRITE_GATE_MS = 10000;

/** What the link needs from the outside; tests replace these. */
export interface RemoteDeps {
  supabase: typeof supabase;
  savedDevice: typeof savedDevice;
  enrollmentDevice: typeof enrollmentDevice;
  forgetDevice: typeof forgetDevice;
  rememberDevice: typeof rememberDevice;
  deviceProof: typeof deviceProof;
  createChannel: typeof createChannel;
  generateKeyPair: typeof generateKeyPair;
  openSocket: (url: string) => WebSocket;
  lostEntry: typeof lostEntry;
}
const defaultDeps: RemoteDeps = { lostEntry, supabase, savedDevice, enrollmentDevice, forgetDevice, rememberDevice, deviceProof, createChannel, generateKeyPair, openSocket: (url) => new WebSocket(url) };

type LastLink = { owner: string; desktop: string };
function readLastLink(): LastLink | null {
  try {
    const v = JSON.parse(localStorage.getItem(LAST_LINK_KEY) || 'null');
    // The chats saved here keep theirs in the same place, under another name for the computer.
    const desktop = v?.desktop ?? v?.desktopId;
    return v && typeof v.owner === 'string' && typeof desktop === 'string' ? { owner: v.owner, desktop } : null;
  } catch { return null; }
}
function writeLastLink(v: LastLink | null) {
  try { if (v) localStorage.setItem(LAST_LINK_KEY, JSON.stringify(v)); else localStorage.removeItem(LAST_LINK_KEY); } catch { /* storage unavailable */ }
}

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

/** Shown with the sign-in button: nobody pressed Sign out here. */
const SIGNED_OUT_NOTE = 'This device was signed out: from another tab or device, or because its sign-in ran out. That also happens when a lost device is removed everywhere. Messages still waiting here to be sent are then lost.';

const notConnected = (state: LinkState) => new Error(state === 'approving'
  ? 'Your computer has not accepted this device yet. Open Noyce on it and choose Accept.'
  : 'Your desktop is not connected.');
const LOST = 'Connection lost';

/** A computer this device no longer belongs to leaves nothing here: no saved chats, no waiting messages. */
async function forgetScope(owner: string, desktopId: string): Promise<void> {
  await clearOutbox(owner, desktopId);
  await offlineChatStore.clearScope(owner, desktopId);
}

const LINK_ID_KEY = 'noyce-link-id';
/**
 * What this phone calls itself at the relay, so the connection it left behind makes way at once.
 * The app keeps it for good. A browser tab makes a new one each time: a copied tab must not be
 * taken for the one it was copied from.
 */
function linkId(): string {
  const fresh = crypto.randomUUID();
  const shell = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean } }).Capacitor;
  if (!shell?.isNativePlatform?.()) return fresh;
  try {
    const kept = localStorage.getItem(LINK_ID_KEY) || fresh;
    localStorage.setItem(LINK_ID_KEY, kept);
    return kept;
  } catch { return fresh; }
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
  if (message === SETUP_TIMEOUT) return 'Setting up the link took too long on this device. Retrying shortly.';
  return 'Could not reach the account directory or the relay. Retrying shortly.';
}

/** What a phone says about a computer whose Remote switch is off: where exactly to turn it on. */
export function remoteOffReason(desktop: string): string {
  return `Remote is off on ${desktop || 'your desktop'}. On that computer, open Noyce and turn on ${REMOTE_SWITCH_PLACE}. This connects on its own once it is on.`;
}

export class RemoteLink {
  private readonly id = linkId();
  state: LinkState = 'finding';
  desktopName = '';
  desktopId = '';
  /** A desktop the person switched to, or was connected to, this session: kept even while it is
      away, so an open chat never changes computer by itself. */
  private switchedTo = '';
  hosts: PairedHost[] = [];
  capabilities: HostCapabilities | null = null;
  /**
   * Set by the account source: answers a request about Jake sealed with his key, or null for one
   * that is not his (data/jake-sealed.ts). `raw` sends one request as it is.
   */
  jake: ((value: Record<string, unknown>, type: string, timeoutMs: number, raw: (value: Record<string, unknown>, type: string, timeoutMs?: number) => Promise<Reply>) => Promise<Reply> | null) | null = null;
  reason = '';
  signedOutNote = '';
  private listeners = new Set<() => void>();
  protected changeListeners = new Set<(change: { topics: string[]; deleted: string[]; chats?: string[]; cursor?: string }) => void>();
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
  private quietUntil = 0;
  /** Said to be offline: the tries that follow stay silent until one works or the person asks. */
  private down = false;
  /** Another computer to ask about; see [`Connection.switchOffer`]. */
  switchOffer: SwitchOffer | null = null;
  /** Asked in this outage already; it ends when a computer answers or another one is picked. */
  private asked = false;
  private silence: ReturnType<typeof setTimeout> | null = null;
  private hostsAt = 0;
  /** The relay this account's computers use, once known, and whether it last failed to answer. */
  private relay = '';
  private relayDown = false;
  /** Frames heard so far, to tell a live socket from one that only looks open. */
  private heard = 0;
  private readonly deps: RemoteDeps;
  private readonly lane = new RequestLane();
  /** In-flight reads that identical requests may join; `stale` ones started before the latest change or write. */
  private readonly inflightReads = new Map<string, { promise: Promise<Reply>; started: boolean; stale: boolean }>();
  private writesOpen = true;
  private writeWaiters: Array<() => void> = [];
  private writeGateTimer: ReturnType<typeof setTimeout> | null = null;
  private readonly shared = new Map<string, { at: number; promise: Promise<unknown> }>();

  constructor(deps: Partial<RemoteDeps> = {}) { this.deps = { ...defaultDeps, ...deps }; }

  /** One lookup per key at a time, and its answer reused for a moment: connect attempts that overlap share it. */
  private share<T>(key: string, fn: () => Promise<T>): Promise<T> {
    const hit = this.shared.get(key);
    if (hit && Date.now() - hit.at < DIRECTORY_SHARE_MS) return hit.promise as Promise<T>;
    const entry = { at: Date.now(), promise: fn() as Promise<unknown> };
    this.shared.set(key, entry);
    entry.promise.catch(() => { if (this.shared.get(key) === entry) this.shared.delete(key); });
    return entry.promise as Promise<T>;
  }

  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** Change notices the desktop pushes over the link (see data/changes.ts); older desktops send none. */
  onDataChanged(fn: (change: { topics: string[]; deleted: string[]; chats?: string[]; cursor?: string }) => void): () => void {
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
    this.fresh();
    void this.connect();
  }

  /** What failed before no longer counts, and what fails now is quiet for a moment. */
  private fresh() {
    this.failures = 0;
    this.down = false;
    this.quietUntil = Date.now() + QUIET_MS;
    // Time in the background or without a network says nothing about the computer.
    if (this.silence) this.waitForAnswer();
  }

  /** Counts the silence from now; the end of it is `askToSwitch`. */
  private waitForAnswer(ms = NOT_ANSWERING_MS) {
    this.stopWaiting();
    this.silence = setTimeout(() => void this.askToSwitch(), ms);
  }

  private stopWaiting() {
    if (this.silence) clearTimeout(this.silence);
    this.silence = null;
  }

  /** The selected computer has been silent for long: offers another one, if there is one. */
  private async askToSwitch() {
    this.waitForAnswer(LOOK_AGAIN_MS);
    const waiting = this.silence;
    // No list of computers since the silence began: this device may be the one without a network.
    if (navigator.onLine === false || Date.now() - this.hostsAt > NOT_ANSWERING_MS) return;
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
    const others = otherHostsOnline(this.hosts, this.desktopId);
    if (!others.length) return;
    const known = await Promise.all(others.map((h) => this.approvedOn(h.id))).catch(() => null);
    // Not known: it looks again, rather than say that a computer has not accepted this device.
    if (!known || waiting !== this.silence) return;
    const reached = await this.relayAnswers();
    if (waiting !== this.silence) return;
    this.relayDown = !reached;
    if (!reached) {
      if (this.state === 'offline') this.set('offline');
      return;
    }
    if (this.reason === REMOTE_UNREACHABLE) this.reason = '';
    this.stopWaiting();
    this.asked = true;
    const at = Math.max(0, known.indexOf(true));
    const selected = this.hosts.find((h) => h.id === this.desktopId);
    this.switchOffer = { id: others[at].id, name: others[at].name, approved: known[at], off: Boolean(selected && (!selected.remoteEnabled || hostPaused(selected))) };
    this.listeners.forEach((fn) => fn());
  }

  /** Whether the relay takes a connection, tried in a room of its own that nobody else is in. */
  private async relayAnswers(): Promise<boolean> {
    if (!this.relay) return true;
    let ws: WebSocket | undefined;
    try {
      ws = this.deps.openSocket(`${this.relay}/reach-${crypto.randomUUID()}?role=phone`);
      const socket = ws;
      return await within(new Promise<boolean>((resolve) => {
        socket.onopen = () => resolve(true);
        socket.onclose = () => resolve(false);
      }), 5000);
    } catch { return false; } finally { ws?.close(); }
  }

  /** Whether that computer accepted this device, and has not removed it since. */
  private async approvedOn(desktopId: string): Promise<boolean> {
    const { data: { session } } = await within(this.deps.supabase.auth.getSession(), 5000);
    if (!session) return false;
    const saved = await within(this.deps.savedDevice(session.user.id, desktopId), 5000);
    if (!saved?.offer.request_id) return false;
    const { data, error } = await this.deps.supabase.from('spawnt_device_requests').select('id,state,revoked,offer').eq('user_id', session.user.id).eq('desktop_id', desktopId).eq('id', saved.offer.request_id).abortSignal(AbortSignal.timeout(5000));
    if (error) throw error;
    this.relay ||= data?.[0]?.offer?.relay?.replace(/\/$/, '') ?? '';
    return Boolean(data?.[0] && !data[0].revoked && data[0].state === 'approved');
  }

  /** The person stays with the selected computer. */
  keepWaiting() {
    this.switchOffer = null;
    this.listeners.forEach((fn) => fn());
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
    this.switchOffer = null;
    this.asked = false;
    this.fresh();
    this.listeners.forEach((fn) => fn());
    void this.connect();
  }

  /**
   * Removes a computer from the account, with this device's pairing to it: for a desktop that is
   * gone or was set up again. One that still runs Noyce signed in adds itself back.
   */
  async forgetHost(desktopId: string) {
    const { data: { session } } = await this.deps.supabase.auth.getSession();
    if (!session) throw new Error('this device is signed out. Sign in again, then retry');
    const owner = session.user.id;
    const { error } = await this.deps.supabase.from('spawnt_desktops').delete().eq('user_id', owner).eq('id', desktopId);
    if (error) throw new Error('the account service refused the change. Try again in a moment');
    await this.deps.forgetDevice(owner, desktopId).catch(() => undefined);
    await forgetScope(owner, desktopId).catch(() => undefined);
    this.shared.delete(`hosts:${owner}`);
    this.hosts = this.hosts.filter((h) => h.id !== desktopId);
    try { if (localStorage.getItem(ACTIVE_HOST_KEY) === desktopId) localStorage.removeItem(ACTIVE_HOST_KEY); } catch { /* storage unavailable */ }
    if (desktopId === this.desktopId) {
      this.desktopId = '';
      this.switchedTo = '';
      this.reconnect();
    }
    this.listeners.forEach((fn) => fn());
  }

  private set(state: LinkState) {
    if (state === 'connecting' || state === 'finding' || state === 'offline') {
      if (!this.silence && !this.asked) this.waitForAnswer();
    } else {
      // It answered, or something else is wrong than a silent computer.
      this.stopWaiting();
      this.switchOffer = null;
      if (state === 'ready') { this.asked = false; this.switchedTo = this.desktopId; }
    }
    if (state === 'offline' && this.relayDown && navigator.onLine !== false) this.reason = REMOTE_UNREACHABLE;
    if (state === 'offline') this.down = true;
    else if (this.down && (state === 'connecting' || state === 'finding')) return;
    else this.down = false;
    if (state === 'ready') { this.reason = ''; this.failures = 0; }
    this.state = state;
    this.listeners.forEach((fn) => fn());
  }

  start() {
    if (this.started) return;
    this.started = true;
    this.fresh();
    void this.connect();
    // Signing out (or in) on another tab or device must move this link too.
    supabase.auth.onAuthStateChange((event) => {
      if (event === 'SIGNED_OUT') { forgetPushKid(); this.signedOutNote = SIGNED_OUT_NOTE; this.reason = ''; this.failures = 0; void this.connect(); }
    });
    const comeBack = () => {
      const away = this.hiddenAt ? Date.now() - this.hiddenAt : 0;
      this.hiddenAt = 0;
      this.cameBack(away);
    };
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') this.hiddenAt = Date.now();
      else comeBack();
    });
    window.addEventListener('pageshow', comeBack);
    window.addEventListener('online', () => { if (this.state !== 'ready') { this.fresh(); void this.connect(); } });
  }

  /**
   * The page is on screen again after `away` ms. A phone that was locked or lost signal keeps a
   * socket that looks open but may be dead, so after a while it has to answer; one that does stays.
   */
  cameBack(away: number) {
    if (this.state === 'signed-out' || this.state === 'no-desktop' || this.state === 'approving') return;
    // visibilitychange and pageshow can describe the same return from a file picker.
    if (!away && (this.state === 'connecting' || this.state === 'finding')) return;
    if (this.state !== 'ready' || !this.socket || this.socket.readyState !== 1) {
      this.fresh();
      void this.connect();
      return;
    }
    if (away <= RECONNECT_AFTER_AWAY_MS) return;
    const { epoch, heard } = this;
    void this.refreshCapabilities();
    setTimeout(() => {
      if (epoch !== this.epoch || heard !== this.heard) return;
      this.fresh();
      void this.connect();
    }, STILL_THERE_MS);
  }

  /**
   * Sends a request and resolves with the first reply of `type` (optionally matching). An identical
   * read already in flight is shared rather than asked twice; interactive requests go first and
   * bulk reads wait their turn, so one screen's burst never holds up the chat being opened.
   */
  request(value: Record<string, unknown>, type: string, match?: (r: Reply) => boolean, timeoutMs = 15000): Promise<Reply> {
    if (this.state !== 'ready') {
      if (!canWait(value.type)) return Promise.reject(notConnected(this.state));
      return this.back().then(() => this.request(value, type, match, timeoutMs));
    }
    const write = isWrite(value.type);
    if (write && !this.writesOpen) {
      return new Promise<void>((resolve) => this.writeWaiters.push(resolve)).then(() => this.request(value, type, match, timeoutMs));
    }
    const key = dedupeKey(value, type);
    const raw = (sent: Record<string, unknown>, as: string, ms?: number) => this.dispatch(sent, as, sent === value ? match : undefined, ms);
    const ask = () => this.lane.run(requestPriority(value.type), () => this.jake?.(value, type, timeoutMs, raw) ?? this.dispatch(value, type, match, timeoutMs));
    // Sent into a connection that broke: nobody knows whether it arrived.
    // A computer that keeps receipts knows an action again by its id, so that may be asked twice too.
    const repeats = canRepeat(value) || (typeof value.once === 'string' && this.capabilities?.features.receipts === true);
    const send = () => !repeats ? ask() : ask().catch((error: Error) => {
      if (error.message !== LOST) throw error;
      return this.back().then(ask);
    });
    if (write) {
      // What this changes makes any read still in flight out of date: a read asked after it must not join one.
      this.markReadsStale();
      const sent = send();
      const settled = () => this.markReadsStale();
      sent.then(settled, settled);
      return sent;
    }
    if (!key) return send();
    const open = this.inflightReads.get(key);
    if (open && !open.stale) return open.promise;
    // A stale read is already out, so one fresh read waits behind it and every later request joins that
    // one: a burst of change notices still costs one extra read, not one per notice.
    const entry = { promise: undefined as unknown as Promise<Reply>, started: !open, stale: false };
    const begin = () => { entry.started = true; return send(); };
    entry.promise = open ? open.promise.then(begin, begin) : begin();
    this.inflightReads.set(key, entry);
    const forget = () => { if (this.inflightReads.get(key) === entry) this.inflightReads.delete(key); };
    entry.promise.then(forget, forget);
    return entry.promise;
  }

  /** Waits for a link that is being made. One that is down, or that takes too long, is not waited for. */
  back(): Promise<void> {
    return new Promise((resolve, reject) => {
      const settle = (waited = false) => {
        if (!waited && (this.state === 'connecting' || this.state === 'finding')) return;
        clearTimeout(timer);
        this.listeners.delete(look);
        if (this.state === 'ready') resolve(); else reject(notConnected(this.state));
      };
      const look = () => settle();
      const timer = setTimeout(() => settle(true), QUIET_MS);
      this.listeners.add(look);
      settle();
    });
  }

  private markReadsStale() {
    this.inflightReads.forEach((entry) => { if (entry.started) entry.stale = true; });
  }

  private closeWrites() {
    this.writesOpen = false;
    if (this.writeGateTimer) clearTimeout(this.writeGateTimer);
    this.writeGateTimer = setTimeout(() => this.openWrites(), WRITE_GATE_MS);
  }

  private openWrites() {
    this.writesOpen = true;
    if (this.writeGateTimer) clearTimeout(this.writeGateTimer);
    this.writeGateTimer = null;
    this.writeWaiters.splice(0).forEach((resolve) => resolve());
  }

  protected dispatch(value: Record<string, unknown>, type: string, match?: (r: Reply) => boolean, timeoutMs = 15000): Promise<Reply> {
    return new Promise((resolve, reject) => {
      if (this.state !== 'ready') return reject(notConnected(this.state));
      // The desktop echoes this back, so a reply is matched to the request that asked for it. Two
      // requests of one type about one chat (two files in the editor) answer out of order when the
      // desktop reads them concurrently, and `type` alone would hand one the other's answer.
      const id = typeof value.request_id === 'string' ? value.request_id : `rq-${(this.nextRequestId += 1).toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
      const sent = { ...value, request_id: id };
      const startedAt = typeof performance !== 'undefined' ? performance.now() : Date.now();
      const reqType = typeof value.type === 'string' ? value.type : type;
      const done = (fn: (v: Reply) => void) => (v: Reply) => {
        remoteTiming.recordRequest(reqType, (typeof performance !== 'undefined' ? performance.now() : Date.now()) - startedAt);
        fn(v);
      };
      const waiter: Waiter = { id, requestType: typeof value.type === 'string' ? value.type : undefined, type, match, resolve: done(resolve), reject, timer: setTimeout(() => {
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
      const cursor = typeof reply.cursor === 'string' ? reply.cursor : undefined;
      // A read started before this notice describes the old state; a refetch must ask again.
      this.markReadsStale();
      if (topics.length) this.changeListeners.forEach((fn) => fn({ topics, deleted, chats, cursor }));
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

  /** Whether a computer is in the account now: one may have been added or removed since the list was read. */
  async hasHost(desktopId: string): Promise<boolean> {
    const has = () => this.hosts.some((h) => h.id === desktopId);
    try {
      const { data: { session } } = await within(this.deps.supabase.auth.getSession(), 10000);
      if (!session) throw new Error('Signed out');
      await this.readHosts(session.user.id);
    } catch (error) {
      if (!has()) throw error;
    }
    return has();
  }

  /** The account's computers, the last seen first. */
  private async readHosts(owner: string): Promise<void> {
    const hosts = await this.share(`hosts:${owner}`, async () => {
      const read = (columns: string) => this.deps.supabase.from('spawnt_desktops').select(columns).eq('user_id', owner).abortSignal(AbortSignal.timeout(10000));
      const withAccepting = await read('id,name,last_seen_at,remote_enabled,accepting');
      // An account directory without the newer column answers without it.
      const [answer, lost] = await Promise.all([withAccepting.error ? read('id,name,last_seen_at,remote_enabled') : withAccepting, lostComputers(this.deps.supabase, owner)]);
      return { ...answer, lost };
    }) as { lost: (id: string) => boolean; data: { id: string; name: string; last_seen_at: string; remote_enabled: boolean; accepting?: boolean | null }[] | null; error: unknown };
    if (hosts.error) throw new Error('Directory unavailable');
    const nowMs = Date.now();
    this.hostsAt = nowMs;
    this.hosts = [...(hosts.data || [])]
      .sort((a, b) => Date.parse(b.last_seen_at) - Date.parse(a.last_seen_at))
      .map((h) => ({
        id: h.id,
        name: h.name || 'Your desktop',
        lastSeenAt: h.last_seen_at,
        online: Number.isFinite(Date.parse(h.last_seen_at)) && nowMs - Date.parse(h.last_seen_at) < ONLINE_WINDOW_MS,
        remoteEnabled: Boolean(h.remote_enabled),
        accepting: typeof h.accepting === 'boolean' ? h.accepting : null,
        lost: hosts.lost(h.id),
      }));
  }

  /** An empty list can also be the answer to a sign-in that was ended from another device. */
  private async signInEnded(): Promise<boolean> {
    if (await lostMarker(this.deps.supabase).catch(() => null) !== 'ended') return false;
    await this.deps.supabase.auth.signOut({ scope: 'local' });
    return true;
  }

  /** Picks the newest desktop with account access on and returns its approved offer. */
  private async findOffer(owner: string, epoch: number): Promise<{ offer: DeviceOffer; name: string } | 'pending' | 'away' | 'remote-off' | 'paused' | null> {
    // A lost device that was removed here while the account could not be reached goes first.
    if (await finishLost(this.deps.supabase, owner)) this.shared.clear();
    await this.readHosts(owner);
    if (!this.hosts.length && await this.signInEnded()) return null;
    let entry: Awaited<ReturnType<typeof lostEntry>> | undefined;
    let preferredId = this.desktopId;
    if (!preferredId) {
      try { preferredId = localStorage.getItem(ACTIVE_HOST_KEY) || ''; } catch { preferredId = ''; }
    }
    const desktop = pickActiveHost(this.hosts, preferredId || null, Boolean(this.switchedTo) && this.switchedTo === preferredId);
    if (!desktop) {
      // Desktops exist but none has Remote on: say so rather than "no desktop is shared".
      const [first] = this.hosts.filter((h) => !h.lost);
      if (!first) return null;
      this.desktopId = first.id;
      this.desktopName = first.name;
      return 'remote-off';
    }
    this.desktopId = desktop.id;
    this.desktopName = desktop.name || 'Your desktop';
    if (!desktop.remoteEnabled) return 'remote-off';
    // Its own Remote switch is off: asking it to approve this phone would only repeat until it is on.
    if (hostPaused(desktop)) return 'paused';
    for (let attempt = 0; attempt < 10; attempt++) {
      if (epoch !== this.epoch) return null;
      let saved = await within(this.deps.enrollmentDevice(owner, desktop.id), 10000);
      const requestId = saved.offer.request_id!;
      const requests = await this.share(`request:${owner}:${desktop.id}:${requestId}`, async () => this.deps.supabase.from('spawnt_device_requests').select('id,state,revoked,offer').eq('user_id', owner).eq('desktop_id', desktop.id).eq('id', requestId).abortSignal(AbortSignal.timeout(10000)));
      if (requests.error) throw new Error('Directory unavailable');
      const request = requests.data?.[0];
      if (request?.revoked) {
        await this.deps.forgetDevice(owner, desktop.id);
        await forgetScope(owner, desktop.id).catch(() => undefined);
        continue;
      }
      if (!request) {
        if (!saved.enrollment) {
          await this.deps.forgetDevice(owner, desktop.id);
          await forgetScope(owner, desktop.id).catch(() => undefined);
          saved = await this.deps.enrollmentDevice(owner, desktop.id);
        }
        const kind = matchMedia('(pointer:coarse)').matches ? 'Phone' : 'Browser';
        const { error } = await this.deps.supabase.from('spawnt_device_requests').insert({ user_id: owner, desktop_id: desktop.id, id: saved.offer.request_id, public_key: saved.enrollment!.publicHex, name: `${kind} ${saved.offer.request_id!.slice(-4)}` });
        if (error) throw error;
      }
      if (request?.offer && request.state === 'approved') return { offer: { ...request.offer, owner_id: owner, desktop_id: desktop.id, request_id: request.id }, name: this.desktopName };
      // Waiting here for an approval from a desktop that is away would never end. The request is
      // already filed, so the desktop shows it when it comes back.
      if (!desktop.online) return 'away';
      // After a lost device the computer waits for a yes: this device's own, or the person's there.
      // Its own counts within seconds, or not at all: then the person reads what to do.
      if (entry === undefined) entry = await this.deps.lostEntry(this.deps.supabase, owner, desktop.id, saved.offer.request_id!, saved.enrollment?.publicHex);
      if (entry === 'anew') {
        // The yes it had ended, and with it the key that computer knew it by. The messages that wait here stay.
        entry = undefined;
        await this.deps.forgetDevice(owner, desktop.id);
        continue;
      }
      this.reason = entry && (!entry.own || attempt > 2) ? `Since you removed a lost device, ${this.desktopName} lets a device in only after your yes. In Noyce there, open Settings, Devices and phone, and choose Let in next to this code: ${entry.code}` : '';
      this.set('approving');
      await new Promise((r) => setTimeout(r, 3000));
    }
    return epoch === this.epoch ? 'pending' : null;
  }

  /** Retry delay: 2 s first, then 4, 8, up to `cap`; a link that came up resets the count. */
  private retryDelay(cap: number): number {
    return Math.min(cap, FIRST_RETRY_MS * 2 ** Math.min(this.failures++, 4));
  }

  /**
   * Starts the link. A phone that has connected before opens the relay socket at once from the
   * last good offer and device key while the account session and the directory answer; the
   * directory then confirms it, and a socket it does not confirm is dropped for the fresh offer.
   */
  private async connect() {
    const epoch = ++this.epoch;
    if (this.retry) clearTimeout(this.retry);
    // The old socket's close callback belongs to the previous epoch and cannot settle these.
    this.waiters.splice(0).forEach((w) => { clearTimeout(w.timer); w.reject(new Error(LOST)); });
    this.socket?.close();
    this.socket = null;
    this.channel = null;
    this.set('connecting');
    // Each link starts with empty queues: work stuck on an old link must not hold up this one.
    this.outgoing = Promise.resolve();
    this.incoming = Promise.resolve();
    this.chunks = '';
    this.openWrites();
    this.inflightReads.clear();
    let early: { owner: string; room: string; key: string; cancel: () => void } | null = null;
    try {
      const sessionRead = within(this.deps.supabase.auth.getSession(), 10000);
      // Only read a result that is later used; a rejection is handled where it is awaited.
      sessionRead.catch(() => undefined);
      early = await this.openFromCache(epoch);
      const { data: { session } } = await sessionRead;
      if (epoch !== this.epoch) return;
      if (!session) { early?.cancel(); writeLastLink(null); return this.set('signed-out'); }
      if (!early) this.set(this.state === 'ready' ? 'connecting' : 'finding');
      // Approval can take a while (the desktop shows a prompt); the directory calls inside time out on their own.
      let found: Awaited<ReturnType<RemoteLink['findOffer']>>;
      try {
        found = await this.findOffer(session.user.id, epoch);
      } catch (error) {
        // The directory not answering says nothing against a socket that is already working on its own.
        if (early && epoch === this.epoch) return;
        throw error;
      }
      if (epoch !== this.epoch) return;
      if (early) {
        const same = typeof found === 'object' && found !== null && found.offer.room === early.room && found.offer.key === early.key && session.user.id === early.owner;
        if (same) { this.openWrites(); return; }
        // The directory does not stand behind what the cache said: drop that socket and start over from the directory.
        early.cancel();
        early = null;
      }
      if (found === 'pending') {
        this.reason ||= 'Your desktop has not approved this phone yet. Open Noyce on it and accept, then it connects on its own.';
        this.set('offline');
        this.retry = setTimeout(() => void this.connect(), 5000);
        return;
      }
      if (found === 'paused') {
        this.reason = remoteOffReason(this.desktopName);
        this.set('offline');
        this.retry = setTimeout(() => void this.connect(), 15000);
        return;
      }
      if (found === 'away' || found === 'remote-off') {
        const host = this.hosts.find((h) => h.id === this.desktopId);
        const seen = host?.lastSeenAt ? ` It was last seen ${ago(host.lastSeenAt)} ago.` : '';
        this.reason = found === 'away'
          ? `${this.desktopName} is not online.${seen} Open Noyce on it and check it is signed in to your account (Settings, Account); this connects on its own once it is back.`
          : remoteOffReason(this.desktopName);
        this.set('offline');
        this.retry = setTimeout(() => void this.connect(), 15000);
        return;
      }
      if (!found) return this.set('no-desktop');
      const link = found.offer;
      if (!/^[a-zA-Z0-9_-]{16,128}$/.test(link.room) || !/^[0-9a-f]{64}$/.test(link.key) || link.protocol_version !== 3) throw new Error(DESKTOP_TOO_OLD);
      const saved = await within(this.deps.savedDevice(session.user.id, link.desktop_id!), 10000);
      if (epoch !== this.epoch) return;
      // Removed since it was looked up (another tab, sign-out, app lock); the next try pairs again.
      if (!saved?.proofKey && !saved?.enrollment) throw new Error(PAIRING_GONE);
      this.set('connecting');
      await this.openSocket(epoch, session.user.id, link, saved.proofKey || null, saved.proofKey ? undefined : saved.enrollment);
    } catch (error) {
      early?.cancel();
      if (epoch !== this.epoch) return;
      console.warn('[remote] link setup failed:', error instanceof Error ? `${error.name}: ${error.message}` : String(error));
      this.reason = setupFailureReason(error, navigator.onLine !== false);
      // The first failure of a cold open is retried quickly and quietly: it is often one slow step.
      const quiet = navigator.onLine !== false && (Date.now() < this.quietUntil || (this.failures === 0 && this.state !== 'ready'));
      this.set(quiet ? 'connecting' : 'offline');
      this.retry = setTimeout(() => void this.connect(), this.retryDelay(15000));
    }
  }

  /** Opens the relay from the saved offer and device key, without waiting for the account. Null when nothing usable is saved. */
  private async openFromCache(epoch: number): Promise<{ owner: string; room: string; key: string; cancel: () => void } | null> {
    const saidLast = readLastLink();
    if (!saidLast) return null;
    // Another computer was chosen since: its own saved offer, never the last one's.
    const last = { owner: saidLast.owner, desktop: this.desktopId || saidLast.desktop };
    let saved: Awaited<ReturnType<RemoteDeps['savedDevice']>>;
    try { saved = await within(this.deps.savedDevice(last.owner, last.desktop), 3000); } catch { return null; }
    if (epoch !== this.epoch) return null;
    const offer = saved?.offer;
    if (!saved?.proofKey || !offer || !/^[a-zA-Z0-9_-]{16,128}$/.test(offer.room) || !/^[0-9a-f]{64}$/.test(offer.key) || offer.protocol_version !== 3 || !offer.relay) return null;
    const link = { ...offer, owner_id: last.owner, desktop_id: last.desktop };
    if (!this.desktopId) this.desktopId = last.desktop;
    this.set('connecting');
    // Reads may start as soon as the link is ready; writes wait for the directory to confirm it.
    this.closeWrites();
    const handle = await this.openSocket(epoch, last.owner, link, saved.proofKey, undefined);
    return { owner: last.owner, room: offer.room, key: offer.key, cancel: () => { if (this.socket === handle) { this.socket = null; this.channel = null; } handle.close(); this.openWrites(); } };
  }

  private async openSocket(epoch: number, owner: string, link: DeviceOffer, savedProof: CryptoKey | null, enrollment: Awaited<ReturnType<typeof generateKeyPair>> | undefined): Promise<WebSocket> {
    let proofKey = savedProof;
    const keys = proofKey ? await this.deps.generateKeyPair() : enrollment!;
    this.relay = link.relay.replace(/\/$/, '');
    const ws = this.deps.openSocket(`${this.relay}/${link.room}?role=phone&id=${this.id}`);
    ws.binaryType = 'arraybuffer';
    this.socket = ws;
    // A socket that opens but never finishes the handshake would sit at "connecting" for good.
    let unanswered = false;
    let removed = false;
    const handshake = setTimeout(() => { if (ws === this.socket && this.state !== 'ready') { unanswered = true; ws.close(); } }, this.failures === 0 ? FIRST_HANDSHAKE_MS : HANDSHAKE_MS);
    let helloTimer: ReturnType<typeof setInterval> | undefined;
    const hello = () => { if (ws.readyState === WebSocket.OPEN) ws.send(new TextEncoder().encode(JSON.stringify({ type: 'hello', public_key: keys.publicHex }))); };
    let opened = false;
    ws.onopen = () => { opened = true; this.relayDown = false; console.info('[remote] relay socket open'); remoteTiming.markSocketOpen(); hello(); helloTimer = setInterval(hello, HELLO_MS); };
    ws.onmessage = (event) => {
      this.incoming = this.incoming.then(async () => {
        if (ws !== this.socket || epoch !== this.epoch) return;
        this.heard += 1;
        const frame = JSON.parse(new TextDecoder().decode(event.data as ArrayBuffer));
        if (frame.type === 'challenge') {
          console.info('[remote] challenge received');
          clearInterval(helloTimer);
          if (!/^[a-f0-9]{32}$/.test(frame.nonce)) throw new Error('Invalid challenge');
          this.channel = (await this.deps.createChannel(keys, link.key, `${link.room}:${frame.nonce}`, 'phone')) as Sealed;
          if (proofKey) {
            const proof = await this.deps.deviceProof(proofKey, `${link.room}:${frame.nonce}:${keys.publicHex}`);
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
          proofKey = await this.deps.rememberDevice(link, reply.secret);
          writeLastLink({ owner, desktop: link.desktop_id! });
          remoteTiming.markReady();
          this.set('ready');
          void this.refreshCapabilities();
        } else if (reply.type === 'resumed') {
          writeLastLink({ owner, desktop: link.desktop_id! });
          remoteTiming.markReady();
          this.set('ready');
          void this.refreshCapabilities();
        }
        else if (reply.type === 'resume_rejected') {
          removed = true;
          await this.deps.forgetDevice(owner, link.desktop_id);
          await forgetScope(owner, link.desktop_id!).catch(() => undefined);
          writeLastLink(null);
          ws.close();
        } else this.deliver(reply);
      }).catch((error) => { console.warn('[remote] frame failed:', error instanceof Error ? `${error.name}: ${error.message}` : String(error)); ws.close(); });
    };
    ws.onclose = (event) => {
      console.info(`[remote] relay socket closed code=${event.code} reason=${event.reason} opened=${opened} unanswered=${unanswered}`);
      clearInterval(helloTimer);
      clearTimeout(handshake);
      if (ws !== this.socket || epoch !== this.epoch) return;
      this.waiters.splice(0).forEach((w) => { clearTimeout(w.timer); w.reject(new Error(LOST)); });
      // A working link that dropped mostly comes right back.
      if (this.state === 'ready') this.quietUntil = Date.now() + QUIET_MS;
      // The very first handshake timing out is not "offline": try again quietly in 2 s.
      const quiet = !removed && navigator.onLine !== false
        && (Date.now() < this.quietUntil || (this.failures === 0 && (unanswered || !opened)));
      this.reason = quiet ? ''
        : removed ? 'This phone was removed from your desktop. It will ask your desktop to approve it again; accept the prompt there.'
        : event.reason === 'Peer disconnected' ? 'Your desktop went away. It may be asleep or closed.'
        : navigator.onLine === false ? 'This device is offline.'
        : unanswered ? 'Your desktop did not answer. Wake it and make sure Noyce is open; this retries on its own.'
        : !opened ? 'Another device may already be connected to your desktop, or the relay is unreachable.'
        : 'The connection dropped. Reconnecting on its own.';
      this.set(quiet ? 'connecting' : 'offline');
      // 2s, 4s, 8s ... up to 30s; a link that came up resets this.
      this.retry = setTimeout(() => void this.connect(), this.retryDelay(30000));
    };
    return ws;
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
