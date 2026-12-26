// Messages written while the computer cannot be reached. They wait on this device, encrypted like
// the chats saved for offline reading but in a database of their own, so clearing saved chats never
// takes an unsent message with it. Each keeps the id it was written with: sent again after a lost
// answer, the computer knows it and does not hand it to the agent twice.
import { idbReq, idbTxDone, openJson, sealJson, type OfflineScope } from './offline-history';
import { CommandError, type Reply } from './source';

export const OUTBOX_DB_NAME = 'noyce-outbox-v1';
/** A message that waited this long is sent only after the person said so. */
export const ASK_AFTER_MS = 24 * 60 * 60 * 1000;
/** A computer from before the receipts knows a message again for ten minutes; half of that is safe. */
const OLD_COMPUTER_KNOWS_MS = 5 * 60 * 1000;
/** The computer is there but did not answer: the next try. */
const TRY_AGAIN_MS = 15000;

export interface Waiting {
  id: string;
  chatId: string;
  /** The chat's name, for a chat that is no longer listed. */
  title: string;
  text: string;
  /** When it was written (ms). */
  at: number;
  /** When the person last said to send it. */
  agreedAt: number;
  /** When it was last handed to the link: it may have arrived. */
  triedAt?: number;
  /** The message it is about, in the conversation with Jake. */
  replyTo?: string;
  /** Why the computer did not take it. It is not tried again until the person says so. */
  refused?: { code: string; message: string };
}

/** Why a waiting message needs the person before it goes out. */
export type Needs = 'old' | 'unsure' | 'refused' | 'update' | null;

/** What the outbox asks of the account it belongs to. */
export interface OutboxHost {
  /** The account and computer that messages are for now. */
  scope(): OfflineScope | null;
  /** With a chat: whether what is written there now goes straight to the link. */
  ready(chatId?: string): boolean;
  /** Whether a message for this chat may wait: Jake has to know that it did. */
  keeps(chatId: string): boolean;
  /** Whether the computer keeps receipts, so that asking twice is safe at any time. */
  receipts(): boolean;
  deliver(message: Pick<Waiting, 'id' | 'chatId' | 'text' | 'at' | 'replyTo'>): Promise<Reply>;
}

export interface SendOptions {
  title?: string;
  replyTo?: string;
  /** How it goes out when it does not have to wait. */
  direct?: () => Promise<Reply>;
}

interface StoredRow { owner: string; desktopId: string; id: string; iv: Uint8Array; ciphertext: ArrayBuffer }

export interface OutboxDeps {
  idb?: IDBFactory | null;
  cryptoObj?: Crypto | null;
  now?: () => number;
  /** One page at a time sends what waits; the ids protect where the browser has no locks. */
  locks?: Pick<LockManager, 'request'> | null;
  later?: (fn: () => void, ms: number) => void;
}

const same = (row: StoredRow, scope: OfflineScope) => row.owner === scope.owner && row.desktopId === scope.desktopId;

function openDb(factory: IDBFactory): Promise<IDBDatabase> {
  const request = factory.open(OUTBOX_DB_NAME, 1);
  request.onupgradeneeded = () => {
    request.result.createObjectStore('keys');
    request.result.createObjectStore('messages');
  };
  return idbReq(request);
}

/** The encrypted messages on this device. The number they are stored under is their order. */
export class OutboxStore {
  private readonly idb: IDBFactory | null;
  private readonly cryptoObj: Crypto | null;
  constructor(deps: OutboxDeps = {}) {
    this.idb = deps.idb !== undefined ? deps.idb : typeof indexedDB !== 'undefined' ? indexedDB : null;
    this.cryptoObj = deps.cryptoObj !== undefined ? deps.cryptoObj : typeof crypto !== 'undefined' ? crypto : null;
  }

  private async use<T>(work: (db: IDBDatabase, cryptoObj: Crypto) => Promise<T>): Promise<T> {
    if (!this.idb || !this.cryptoObj?.subtle) throw new Error('This browser cannot keep messages for later.');
    const db = await openDb(this.idb);
    try { return await work(db, this.cryptoObj); } finally { db.close(); }
  }

  private async key(db: IDBDatabase, cryptoObj: Crypto): Promise<CryptoKey> {
    const saved = () => idbReq<CryptoKey | undefined>(db.transaction('keys', 'readonly').objectStore('keys').get('master'));
    const known = await saved();
    if (known) return known;
    const made = await cryptoObj.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
    // Another tab may have made one meanwhile: the first one stays.
    const tx = db.transaction('keys', 'readwrite');
    const done = idbTxDone(tx);
    const store = tx.objectStore('keys');
    const first = await idbReq<CryptoKey | undefined>(store.get('master'));
    if (!first) store.put(made, 'master');
    await done;
    return first ?? made;
  }

  private async rows(store: IDBObjectStore): Promise<[IDBValidKey, StoredRow][]> {
    const [keys, rows] = await Promise.all([idbReq<IDBValidKey[]>(store.getAllKeys()), idbReq<StoredRow[]>(store.getAll())]);
    return keys.map((key, i): [IDBValidKey, StoredRow] => [key, rows[i]]).sort((a, b) => Number(a[0]) - Number(b[0]));
  }

  /** In the order they were written. */
  async list(scope: OfflineScope): Promise<Waiting[]> {
    if (!this.idb) return [];
    return this.use(async (db, cryptoObj) => {
      const rows = await this.rows(db.transaction('messages', 'readonly').objectStore('messages'));
      const mine = rows.filter(([, row]) => same(row, scope));
      if (!mine.length) return [];
      const key = await this.key(db, cryptoObj);
      const opened = await Promise.all(mine.map(([, row]) => openJson<Waiting>(cryptoObj, key, row.iv, row.ciphertext)));
      return opened.filter((it) => it !== null);
    });
  }

  /** Keeps a new message after all others, or a changed one in its place. False: a changed one is gone. */
  async save(scope: OfflineScope, message: Waiting, isNew: boolean, id = message.id): Promise<boolean> {
    return this.use(async (db, cryptoObj) => {
      const { iv, ciphertext } = await sealJson(cryptoObj, await this.key(db, cryptoObj), message);
      const tx = db.transaction('messages', 'readwrite');
      const done = idbTxDone(tx);
      const store = tx.objectStore('messages');
      const rows = await this.rows(store);
      const at = rows.find(([, row]) => same(row, scope) && row.id === id)?.[0];
      if (at !== undefined || isNew) store.put({ ...scope, id: message.id, iv, ciphertext }, at ?? Number(rows.at(-1)?.[0] ?? 0) + 1);
      await done;
      return at !== undefined || isNew;
    });
  }

  /** Removes the messages `match` picks. */
  async drop(match: (row: { owner: string; desktopId: string; id: string }) => boolean): Promise<void> {
    if (!this.idb) return;
    await this.use(async (db) => {
      const tx = db.transaction('messages', 'readwrite');
      const done = idbTxDone(tx);
      const store = tx.objectStore('messages');
      for (const [key, row] of await this.rows(store)) if (match(row)) store.delete(key);
      await done;
    });
  }
}

export class Outbox {
  /** What waits for the selected computer, oldest first. */
  items: Waiting[] = [];
  /** The one that is on its way now. */
  sending: string | null = null;
  /** The one whose words are being changed. It does not go out meanwhile. */
  editing: string | null = null;
  private readonly host: OutboxHost;
  private readonly store: OutboxStore;
  private readonly now: () => number;
  private readonly locks: Pick<LockManager, 'request'> | null;
  private readonly later: (fn: () => void, ms: number) => void;
  private readonly listeners = new Set<() => void>();
  /** Being sent straight from the message box: not shown as waiting while the answer is due. */
  private readonly direct = new Set<string>();
  private readonly tabs: BroadcastChannel | null;
  private flushing: Promise<void> | null = null;
  private again = false;

  constructor(host: OutboxHost, deps: OutboxDeps = {}) {
    this.host = host;
    this.store = new OutboxStore(deps);
    this.now = deps.now ?? (() => Date.now());
    this.locks = deps.locks !== undefined ? deps.locks : (typeof navigator !== 'undefined' && navigator.locks) || null;
    this.later = deps.later ?? ((fn, ms) => { setTimeout(fn, ms); });
    this.tabs = typeof window !== 'undefined' && typeof BroadcastChannel !== 'undefined' ? new BroadcastChannel(OUTBOX_DB_NAME) : null;
    if (this.tabs) this.tabs.onmessage = () => void this.reload();
  }

  onChange = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  };

  /** Reads what waits, after the computer or the account changed. */
  async reload(): Promise<void> {
    const scope = this.host.scope();
    const all = scope ? await this.store.list(scope).catch(() => null) : [];
    if (all === null || !this.stillFor(scope)) return;
    this.items = all.filter((it) => !this.direct.has(it.id));
    this.listeners.forEach((fn) => fn());
  }

  private async changed(): Promise<void> {
    await this.reload();
    this.tabs?.postMessage('');
  }

  private stillFor(scope: OfflineScope | null): boolean {
    const now = this.host.scope();
    return scope?.owner === now?.owner && scope?.desktopId === now?.desktopId;
  }

  /** What the person has to say before `message` goes out. A clock that jumped, either way, asks. */
  needs(message: Waiting): Needs {
    if (message.refused) return 'refused';
    if (!this.host.keeps(message.chatId)) return 'update';
    if (Math.abs(this.now() - message.agreedAt) >= ASK_AFTER_MS) return 'old';
    if (message.triedAt !== undefined && !this.host.receipts() && Math.abs(this.now() - message.triedAt) > OLD_COMPUTER_KNOWS_MS) return 'unsure';
    return null;
  }

  /**
   * Sends a message now, or keeps it when the computer cannot be reached: the reply then has the
   * status `waiting`. It is stored before it goes out, so closing the app does not lose it. A
   * message the computer refuses is not kept: its words go back to the message box.
   */
  async send(chatId: string, text: string, id: string, { title = '', replyTo, direct }: SendOptions = {}): Promise<Reply> {
    const scope = this.host.scope();
    const now = this.now();
    const message: Waiting = { id, chatId, title, text, at: now, agreedAt: now, ...(replyTo ? { replyTo } : {}) };
    const go = direct ?? (() => this.host.deliver(message));
    if (!scope || !this.host.keeps(chatId)) return go();
    const behind = (await this.store.list(scope).catch(() => [])).some((it) => it.chatId === chatId && it.id !== id);
    const waits = behind || !this.host.ready(chatId);
    const waiting: Reply = { type: 'prompt_ack', status: 'waiting', id };
    if (waits) {
      try { await this.store.save(scope, message, true); } catch (error) {
        // No storage here, as in a private window: it goes out if the link comes back in a moment.
        if (behind) throw error;
        return go();
      }
      await this.changed();
      void this.flush();
      return waiting;
    }
    this.direct.add(id);
    const kept = await this.store.save(scope, { ...message, triedAt: now }, true).catch(() => false);
    try {
      if (!this.stillFor(scope)) throw new Error('The connected computer changed.');
      const reply = await go();
      await this.forget(scope, id);
      return reply;
    } catch (error) {
      if (error instanceof CommandError || !kept) {
        await this.forget(scope, id);
        throw error;
      }
      // Nobody knows whether it arrived. The same id asks again.
      this.direct.delete(id);
      await this.changed();
      void this.flush();
      return waiting;
    } finally {
      this.direct.delete(id);
      // One written right after it waited for its turn.
      if (this.items.length) void this.flush();
    }
  }

  private forget(scope: OfflineScope, id: string): Promise<void> {
    return this.store.drop((row) => same(row as StoredRow, scope) && row.id === id).catch(() => undefined);
  }

  /**
   * The person says to send it, maybe with other words, also after it was asked about or refused.
   * One that may have arrived keeps its id: the computer says if it did. False: it is gone already.
   */
  async agree(id: string, text?: string): Promise<boolean> {
    const scope = this.host.scope();
    const known = this.items.find((it) => it.id === id);
    if (!scope || !known || this.sending === id) return false;
    const { refused, triedAt, ...rest } = known;
    // It may be there already and the person wants it sent all the same: that is a new message.
    const anew = refused?.code === 'uncertain' || refused?.code === 'other_words' || (this.host.ready() && this.needs(known) === 'unsure');
    const next: Waiting = { ...rest, text: text ?? known.text, agreedAt: this.now(), ...(anew ? { id: `ui-${crypto.randomUUID()}` } : triedAt === undefined ? {} : { triedAt }) };
    const kept = await this.store.save(scope, next, false, id);
    await this.changed();
    void this.flush();
    return kept;
  }

  /** Keeps one here while its words are changed; null lets it go. */
  hold(id: string | null): void {
    if (this.sending === id && id) return;
    this.editing = id;
    this.listeners.forEach((fn) => fn());
    if (!id) void this.flush();
  }

  async remove(id: string): Promise<void> {
    const scope = this.host.scope();
    if (!scope || this.sending === id) return;
    await this.forget(scope, id);
    await this.changed();
    void this.flush();
  }

  /** Puts back one that was just removed, after the others. */
  async restore(message: Waiting): Promise<void> {
    const scope = this.host.scope();
    if (!scope) return;
    await this.store.save(scope, message, true);
    await this.changed();
    void this.flush();
  }

  /** Sends what waits, in order. One that needs the person holds back the later ones of its chat. */
  flush(): Promise<void> {
    if (this.flushing) { this.again = true; return this.flushing; }
    const work = async () => { do { this.again = false; await this.sendAll(); } while (this.again); };
    const run = this.locks ? this.locks.request(OUTBOX_DB_NAME, work) : work();
    this.flushing = Promise.resolve(run).then(() => undefined, () => undefined).finally(() => { this.flushing = null; });
    return this.flushing;
  }

  private async sendAll(): Promise<void> {
    const scope = this.host.scope();
    if (!scope) return;
    const seen = new Set<string>();
    while (this.host.ready() && this.stillFor(scope)) {
      const held = new Set<string>();
      // Read again each time: another tab may have changed or removed one.
      const next = (await this.store.list(scope)).find((it) => {
        if (!held.has(it.chatId) && !seen.has(it.id) && !this.needs(it) && !this.direct.has(it.id) && this.editing !== it.id) return true;
        held.add(it.chatId);
        return false;
      });
      if (!next || !this.host.ready() || !this.stillFor(scope)) break;
      seen.add(next.id);
      this.sending = next.id;
      try {
        // Removed in another tab a moment ago: it does not go out.
        if (!await this.store.save(scope, { ...next, triedAt: this.now() }, false)) continue;
        // Another computer was picked while it was saved.
        if (!this.stillFor(scope)) break;
        this.listeners.forEach((fn) => fn());
        const reply = await this.host.deliver(next);
        await this.forget(scope, next.id);
        if (typeof window !== 'undefined') window.dispatchEvent(new CustomEvent('noyce:outbox-sent', { detail: { chat: next.chatId, id: next.id, text: next.text, status: reply.status } }));
      } catch (error) {
        // Another computer was picked meanwhile: what it says is not about this message.
        if (!this.stillFor(scope)) break;
        if (!(error instanceof CommandError)) {
          if (this.host.ready()) this.later(() => void this.flush(), TRY_AGAIN_MS);
          break;
        }
        const refused = { code: typeof error.reply.code === 'string' ? error.reply.code : '', message: error.message };
        await this.store.save(scope, { ...next, triedAt: this.now(), refused }, false);
      } finally {
        this.sending = null;
        await this.changed();
      }
    }
  }
}

/** Drops what waits for a computer this device no longer has, or, without one, everything. */
export async function clearOutbox(owner?: string, desktopId?: string): Promise<void> {
  await new OutboxStore().drop((row) => (!owner || row.owner === owner) && (!desktopId || row.desktopId === desktopId)).catch(() => undefined);
  if (typeof window !== 'undefined' && typeof BroadcastChannel !== 'undefined') {
    const tabs = new BroadcastChannel(OUTBOX_DB_NAME);
    tabs.postMessage('');
    tabs.close();
  }
}
