// Jake on a phone or browser when no computer can be asked: the account keeps him sealed, this
// device has his key and opens him itself (lib/jake-vault.mjs). It keeps the rows as they came,
// still sealed, so he is there at once; then it reads what is new. What the person writes or
// answers is sealed into his inbox and waits there for the computer that runs him.
//
// Loaded only when his screen is opened (AccountSource.openJake). It never runs him: it writes no
// item, and a computer that answers is always asked first.
import { supabase } from '../../lib/supabase';
import { bytesOf, FORMAT, itemName, NEWER_KEY, NOT_HIS, OLDER_COPY, openItem, openKept, openMessage, proof, sealMessage, sumOf, type JakeItemRow, type JakeItemSeen, type JakeSealedMessage } from '../../lib/jake-vault.mjs';
import { ownKey, type JakeOwnKey } from './jake-devices';
import { searchIn, stateOf, threadOf, withWaiting, type JakeWaits } from './jake-items';
import { NOT_APPROVED, type JakeState, type JakeThread } from './jake';
import { isOfflineHistoryEnabled } from './offline-history';
import { NOT_HIS_COMPUTER } from './jake-sealed';
import { CommandError, type Reply } from './source';

const NEEDS_COMPUTER = 'This needs one of Jake\u2019s computers. Turn one on, then try again.';
const FULL = 'Too much waits for Jake already. Turn on one of his computers, then send this again.';
const BEHIND = 'Jake\u2019s key changed and this device could not follow. It shows what it had. In Jake\u2019s settings, look at Computers and phones.';
const NEWER = 'Some of this was written by a newer version of Noyce. Open Noyce again to load the update.';
const LATE = 'Something of Jake\'s in your account was written by a newer Noyce and cannot be read any more. It stays there.';
const REFUSED = 'Your account did not take this message. Try again.';
/** What the person can do here that waits for a computer. The rest changes too much to be done later. */
const LATER = ['approve', 'discard', 'start', 'cancel', 'tick', 'unremind', 'react', 'star'];
const PAGE = 200;
/** The item that says what all the others are. It is written with every change, and names a hash over the last version of each. */
const ALL = 'all';
/** How often it looks while his screen is open: without a computer, and with one. */
const LOOK_MS = 5_000;
const LOOK_LIVE_MS = 30_000;
/** Nothing waits longer than this. The account keeps the ids of taken messages for 90 days. */
const GIVE_UP_MS = 60 * 86_400_000;

type There = { generation: number; position: number; swept: number };
/** The account, as far as this device reads and writes it. */
export type JakeCloud = {
  /** Null when there is no Jake in it. */
  holder(): Promise<There | null>;
  /** Rows above a position, oldest first, or below one, newest first. */
  items(which: { above: number } | { below: number }, most: number): Promise<JakeItemRow[]>;
  /** Which of these messages a computer took. */
  taken(ids: string[]): Promise<string[]>;
  send(proof: string, message: JakeSealedMessage): Promise<void>;
};
/** The database step for this has not run: Noyce goes on as if there were no account copy. */
export class NotSetUp extends Error {}

type Kept = JakeItemRow & JakeItemSeen & { round: number };
type Waiting = JakeWaits & { message: JakeSealedMessage; sent: boolean };
/**
 * How far this device has read. Everything above `position` is new. `low` is where the first
 * reading of everything has got to, newest first; null once it is done. `round` counts such readings.
 * `all` is the newest ALL that something here was written with: the generation of its key and its
 * version. It begins again with each key, whatever a device wrote that was removed since.
 */
type Meta = { owner: string; id: string; position: number; low: number | null; round: number; all?: [number, number] };
const isOlder = (one: [number, number], than: [number, number] = [0, 0]) => one[0] < than[0] || (one[0] === than[0] && one[1] < than[1]);

const done = (error: { code?: string; message?: string } | null) => {
  if (!error) return;
  // No such table or function, as Postgres and the Data API say it.
  if (['42P01', '42883', 'PGRST202', 'PGRST205'].includes(error.code ?? '')) throw new NotSetUp();
  throw Object.assign(new Error('Noyce could not reach your account. Try again.'), { code: error.code });
};

export function cloudOf(owner: string): JakeCloud {
  const COLUMNS = 'name,version,generation,format,position,deleted,sealed';
  return {
    holder: async () => {
      const { data, error } = await supabase.from('noyce_jake_holder').select('generation,position,swept').eq('user_id', owner).maybeSingle();
      done(error);
      return data && Number(data.generation) > 0 ? { generation: Number(data.generation), position: Number(data.position), swept: Number(data.swept) } : null;
    },
    items: async (which, most) => {
      const all = supabase.from('noyce_jake_items').select(COLUMNS).eq('user_id', owner);
      const some = 'above' in which ? all.gt('position', which.above).order('position') : all.lt('position', which.below).order('position', { ascending: false });
      const { data, error } = await some.limit(most);
      done(error);
      return (data ?? []).map((it) => ({ name: it.name, version: Number(it.version), generation: Number(it.generation), format: Number(it.format), position: Number(it.position), deleted: it.deleted, sealed: bytesOf(it.sealed) }));
    },
    taken: async (ids) => {
      const { data, error } = await supabase.from('noyce_jake_inbox').select('id').eq('user_id', owner).in('id', ids).not('taken_at', 'is', null);
      done(error);
      return (data ?? []).map((it) => it.id as string);
    },
    send: async (shown, it) => {
      // False when the account has it already, which is as good.
      const { error } = await supabase.rpc('noyce_jake_send', { p_proof: `\\x${shown}`, p_device: it.from, p_id: it.id, p_generation: it.generation, p_format: it.format, p_sealed: `\\x${it.sealed}` });
      done(error);
    },
  };
}

/** What this device keeps: the rows as the account sent them, how far it has read, and what waits. */
export interface JakeShelf {
  load(): Promise<{ meta: Meta | null; rows: Kept[]; waiting: Waiting[] }>;
  save(meta: Meta, rows: Kept[]): Promise<void>;
  keep(it: Waiting): Promise<void>;
  drop(ids: string[]): Promise<void>;
  /** `rows`: only what was read, not what waits. */
  wipe(what?: 'rows'): Promise<void>;
}

/** The name is also in lib/remote-device.ts, which deletes it when the person signs out. */
export const SHELF = 'noyce-jake-account';

function shelf(): JakeShelf {
  const run = <T,>(mode: IDBTransactionMode, work: (tx: IDBTransaction) => T) => new Promise<T>((resolve, reject) => {
    const open = indexedDB.open(SHELF, 1);
    open.onupgradeneeded = () => { for (const [name, keyPath] of [['rows', 'name'], ['waiting', 'id']]) open.result.createObjectStore(name, { keyPath }); open.result.createObjectStore('meta'); };
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction(['rows', 'meta', 'waiting'], mode);
      const out = work(tx);
      tx.oncomplete = () => { db.close(); resolve(out); };
      tx.onerror = tx.onabort = () => { db.close(); reject(tx.error); };
    };
  });
  return {
    load: async () => {
      const [rows, meta, waiting] = await run('readonly', (tx) => [tx.objectStore('rows').getAll(), tx.objectStore('meta').get('meta'), tx.objectStore('waiting').getAll()] as IDBRequest[]);
      return { rows: rows.result, meta: meta.result ?? null, waiting: waiting.result };
    },
    save: (meta, rows) => run('readwrite', (tx) => {
      tx.objectStore('meta').put(meta, 'meta');
      for (const it of rows) tx.objectStore('rows').put(it);
    }),
    // Only the sealed message is written down, not what it says.
    keep: ({ id, at, message, sent }) => run('readwrite', (tx) => { tx.objectStore('waiting').put({ id, at, message, sent }); }),
    drop: (ids) => run('readwrite', (tx) => { for (const id of ids) tx.objectStore('waiting').delete(id); }),
    wipe: (what) => run('readwrite', (tx) => { for (const name of ['rows', 'meta', ...(what ? [] : ['waiting'])]) tx.objectStore(name).clear(); }),
  };
}

export type JakeAccountDeps = {
  /** Whether the selected computer answers, and which one it is. */
  live(): boolean;
  host(): string;
  /** Tells every view that something of Jake's is new. */
  changed(): void;
  ownKey?: (look: boolean) => Promise<JakeOwnKey | null>;
  cloud?: (owner: string) => JakeCloud;
  shelf?: JakeShelf;
  keeps?: () => boolean;
};

export class JakeAccount {
  private readonly deps: Required<JakeAccountDeps>;
  private key: JakeOwnKey | null = null;
  private meta: Meta | null = null;
  /** What this device remembers of each row, and its plain name when it could be read. */
  private seen = new Map<string, JakeItemSeen & { round: number; plain?: string; gone?: boolean }>();
  /** Rows that count from a lower version than was seen here, each with its hash. One of his devices wrote them; `settle` decides whether they are the last ones. */
  private older = new Map<string, { row: JakeItemRow; digest: string }>();
  private items = new Map<string, unknown>();
  private waiting: Waiting[] = [];
  private off = false;
  private inAccount = false;
  private note: string | null = null;
  /** Something read that this device did not take, said until his screen is opened again. */
  private odd: string | null = null;
  /** Computers that answer and do not have him. */
  private notHis = new Set<string>();
  private syncing: Promise<void> | null = null;
  private syncedAt = 0;
  private mustFollow = true;
  private readonly loaded: Promise<void>;

  constructor(deps: JakeAccountDeps) {
    this.deps = { ownKey, cloud: cloudOf, shelf: shelf(), keeps: isOfflineHistoryEnabled, ...deps };
    this.loaded = this.load().catch(() => undefined);
  }

  /** Keeps up with the account while his screen is open. Answers how to stop. */
  open(): () => void {
    const look = () => {
      if (document.hidden || (this.deps.live() && Date.now() - this.syncedAt < LOOK_LIVE_MS)) return;
      void this.sync();
    };
    this.mustFollow = true;
    this.odd = null;
    // Asked again each time: the database step may have run since.
    this.off = false;
    void this.sync();
    const timer = window.setInterval(look, LOOK_MS);
    document.addEventListener('visibilitychange', look);
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', look); };
  }

  /** What this device kept, newest first, so the conversation is there before the rest. */
  private async load(): Promise<void> {
    this.key = await this.deps.ownKey(false);
    const kept = await this.deps.shelf.load();
    const { key } = this;
    // Without his key, or with that of another sign-in or an earlier approval, nothing here is this device's.
    if (!key?.keys.length || (kept.meta && (kept.meta.owner !== key.owner || kept.meta.id !== key.id))) return this.forget();
    for (const it of kept.waiting) {
      const inside = await openMessage(key.keys, key.owner, it.message).then((text) => JSON.parse(text) as JakeWaits, () => null);
      if (inside && Date.now() - Date.parse(it.at) < GIVE_UP_MS) this.waiting.push({ ...inside, id: it.id, at: it.at, message: it.message, sent: it.sent });
      else await this.deps.shelf.drop([it.id]);
    }
    this.waiting.sort((a, b) => Date.parse(a.at) - Date.parse(b.at));
    // The person keeps no chats on this device.
    if (!this.deps.keeps()) return this.deps.shelf.wipe('rows');
    if (!kept.meta) return undefined;
    this.meta = kept.meta;
    const rows = kept.rows.sort((a, b) => b.position - a.position);
    for (const { version, generation, digest, understood, round, name, deleted } of rows) this.seen.set(name, { version, generation, digest, understood, round, gone: deleted });
    // Also what only the Noyce from before an update could not read, unless it is too old by now.
    const there = rows.filter((it) => !it.deleted && it.format <= FORMAT && (it.understood || it.generation >= key.floor));
    for (let at = 0; at < there.length; at += PAGE) {
      await Promise.all(there.slice(at, at + PAGE).map(async (row) => {
        const it = await openKept(key.keys, key.owner, row).catch(() => null);
        if (it) { this.items.set(it.name, it.value); Object.assign(this.seen.get(row.name)!, { plain: it.name, understood: true }); }
        // Not readable any more: it is read again as if new.
        else this.seen.delete(row.name);
      }));
      if (at === 0) this.first();
    }
    this.deps.changed();
    return undefined;
  }

  /** Resolves when there is something to show, or nothing will come. */
  private first: () => void = () => undefined;
  private readonly shown = new Promise<void>((resolve) => { this.first = resolve; });

  /** Waits for `shown`, also when his screen was closed before it could look. */
  private look(): Promise<void> {
    if (!this.syncedAt) void this.sync();
    return this.shown;
  }

  private async forget(): Promise<void> {
    this.items.clear(); this.seen.clear(); this.older.clear(); this.waiting = []; this.meta = null;
    await this.deps.shelf.wipe();
  }

  /** Whether this device can show him from the account, and what is written to him can wait there. */
  get useful(): boolean { return !this.off && Boolean(this.key?.keys.length) && (this.items.size > 0 || this.waiting.length > 0); }

  /** Reads what is new and sends what waits. One at a time. */
  sync(): Promise<void> {
    this.syncing ??= this.loaded.then(() => this.round()).catch((error) => {
      if (error instanceof NotSetUp) this.off = true;
      // Anything else is tried again at the next look.
    }).finally(() => { this.syncing = null; this.syncedAt = Date.now(); this.first(); });
    return this.syncing;
  }

  private async round(): Promise<void> {
    if (this.off) return;
    const before = `${this.note}`;
    this.key = this.mustFollow || !this.key ? await this.deps.ownKey(true) : this.key;
    if (!this.key?.owner) return;
    const cloud = this.deps.cloud(this.key.owner);
    const there = await cloud.holder();
    this.inAccount = Boolean(there);
    if (!there) return;
    if (this.key.keys.length && there.generation !== this.key.keys.at(-1)!.generation) this.key = await this.deps.ownKey(true) ?? this.key;
    this.mustFollow = false;
    const { key } = this;
    if (!key.keys.length) {
      // No device let this one in, or one took it off: what it kept goes.
      const had = this.items.size > 0;
      await this.forget();
      if (had) this.deps.changed();
      return;
    }
    this.note = key.said ?? this.odd ?? this.unread();
    if (key.cannot || there.generation !== key.keys.at(-1)!.generation) this.note ??= BEHIND;
    else if (this.meta && there.position < this.meta.position) this.note = OLDER_COPY;
    else {
      // Not getting a message in keeps nobody from reading.
      await this.push(cloud).catch((error) => { if (error instanceof NotSetUp) throw error; });
      // Asked before the items: what a computer took is among them, so nothing blinks out between.
      const sent = this.waiting.filter((it) => it.sent).map((it) => it.message.id);
      const taken = sent.length ? await cloud.taken(sent) : [];
      await this.read(cloud, there);
      await this.drop((it) => taken.includes(it.message.id) || (it.kind === 'say' && this.items.has(`row/jake_message/${it.id}`)));
    }
    if (`${this.note}` !== before) this.deps.changed();
  }

  /** What there is to say of what is in the account and could not be read here. */
  private unread(): string | null {
    const all = [...this.seen.values()].filter((it) => !it.understood && !it.gone);
    return all.some((it) => it.generation >= this.key!.floor) ? NEWER : all.length ? LATE : null;
  }

  private async read(cloud: JakeCloud, there: There): Promise<void> {
    const key = this.key!;
    // Nothing read yet, or deletions were cleared away that this device never heard of: all of it.
    if (!this.meta || there.swept > this.meta.position) {
      this.meta = { owner: key.owner, id: key.id, position: there.position, low: there.position + 1, round: (this.meta?.round ?? 0) + 1, all: this.meta?.all };
    }
    const from = this.meta.position;
    let any = false;
    const above = async (more: boolean) => {
      while (more) {
        const rows = await cloud.items({ above: this.meta!.position }, PAGE);
        if (!rows.length) break;
        any = true;
        await this.take(rows, { position: rows.at(-1)!.position });
        more = rows.length === PAGE;
      }
    };
    await above(there.position > from);
    // The first reading goes on where it stopped, also after the app was closed.
    const whole = this.meta.low !== null;
    while (this.meta.low) {
      const rows = await cloud.items({ below: this.meta.low }, PAGE);
      any = true;
      await this.take(rows, { low: rows.length === PAGE ? rows.at(-1)!.position : 0 });
    }
    const left = () => whole ? [...this.seen].filter(([, it]) => !it.gone && it.round !== this.meta!.round).map(([name]) => name) : [];
    if (left().length || this.older.size) {
      // What changed while it was read moved up.
      await above(true);
      await this.settle(whole, left());
    }
    if (whole) await this.take([], { low: null });
    // Rows can be cleared away while it reads.
    if (any && ((await cloud.holder())?.swept ?? 0) > from) this.meta = { ...this.meta, position: 0 };
  }

  /**
   * Decides about rows that count from one again and about `left`, what the account does not have
   * any more. Neither is believed on its word alone: only when what the computer that wrote last
   * said of all of it, sealed, is what was read (`settle` in crates/daemon/src/jake/account.rs).
   */
  private async settle(whole: boolean, left: string[]): Promise<void> {
    const name = await itemName(this.key!.keys.at(-1)!, ALL), all = this.seen.get(name);
    const there = [...this.seen].filter(([one, it]) => one !== name && !it.gone && !left.includes(one) && !this.older.has(one)).map(([, it]) => it.digest);
    const again = [...this.older.values()].filter((it) => !it.row.deleted).map((it) => it.digest);
    const proven = all && !left.includes(name) && !this.older.has(name) && !isOlder([all.generation, all.version], this.meta!.all) && this.items.get(ALL) === await sumOf([...there, ...again]);
    if (!proven) { this.note = this.odd = OLDER_COPY; return; }
    const older = [...this.older.values()].map((it) => it.row);
    this.older.clear();
    if (older.length) await this.take(older, {}, true);
    const keep: Kept[] = [];
    for (const one of whole ? left : []) {
      const it = { ...this.seen.get(one)!, gone: true, round: this.meta!.round };
      if (it.plain) this.items.delete(it.plain);
      this.seen.set(one, it);
      keep.push({ name: one, version: it.version, generation: it.generation, digest: it.digest, understood: it.understood, format: 1, position: 0, deleted: true, sealed: '', round: it.round });
    }
    if (this.note === LATE || this.note === NEWER) this.note = this.unread();
    if (this.deps.keeps()) await this.deps.shelf.save(this.meta!, keep).catch(() => undefined);
    this.first(); this.deps.changed();
  }

  /** Opens rows and writes them down together with how far this device has got. `anew`: whatever was seen of them. */
  private async take(rows: JakeItemRow[], far: Partial<Meta>, anew = false): Promise<void> {
    const key = this.key!;
    const next = { ...this.meta!, ...far };
    const keep: Kept[] = [];
    let changed = false;
    await Promise.all(rows.map(async (row) => {
      const had = this.seen.get(row.name);
      let it;
      try {
        it = await openItem(key.keys, key.floor, key.owner, row, anew ? undefined : had);
        this.older.delete(row.name);
      } catch (error) {
        const why = error instanceof Error ? error.message : NOT_HIS;
        // This device needs that key first. The page is read again once it has it.
        if (why === NEWER_KEY) { this.mustFollow = true; throw error; }
        const read = why === OLDER_COPY ? await openItem(key.keys, key.floor, key.owner, row).catch(() => null) : null;
        if (read) this.older.set(row.name, { row, digest: read.seen.digest });
        else this.note = this.odd = why === OLDER_COPY ? OLDER_COPY : NOT_HIS;
        // Not taken, and not gone either: this device keeps its own.
        if (had) had.round = next.round;
        return;
      }
      if (!it) { had!.round = next.round; keep.push({ ...row, ...had!, round: next.round }); return; }
      if (!it.seen.understood) this.note = row.generation < key.floor ? LATE : NEWER;
      changed = true;
      if (had?.plain && it.seen.understood) this.items.delete(had.plain);
      if (it.name) this.items.set(it.name, it.value);
      const all: [number, number] = [row.generation, Number.isSafeInteger(it.with) ? it.with! : 0];
      if (!isOlder(all, next.all)) next.all = all;
      this.seen.set(row.name, { ...it.seen, round: next.round, plain: it.name ?? had?.plain, gone: Boolean(it.deleted) });
      keep.push({ ...row, ...it.seen, round: next.round });
    }));
    this.meta = next;
    if (this.deps.keeps()) await this.deps.shelf.save(next, keep).catch(() => undefined);
    if (changed) { this.first(); this.deps.changed(); }
  }

  /** Puts what waits on this device into the account. */
  private async push(cloud: JakeCloud): Promise<void> {
    const key = this.key!;
    const newest = key.keys.at(-1)!;
    for (const it of this.waiting.filter((one) => !one.sent && !one.error)) {
      if (it.message.generation !== newest.generation) it.message = await sealMessage(newest, key.owner, it.message.id, key.id, await openMessage(key.keys, key.owner, it.message));
      try {
        await cloud.send(await proof(newest, key.owner), it.message);
        it.sent = true;
        await this.deps.shelf.keep(it).catch(() => undefined);
      } catch (error) {
        const code = (error as { code?: string }).code;
        // The key moved on since this device looked: it follows first.
        if (['PT403', 'PT404', 'PT409'].includes(code ?? '')) this.mustFollow = true;
        if (code !== 'PT413' && !/^2\d/.test(code ?? '')) throw error;
        // The account looked at it and said no.
        it.error = code === 'PT413' ? FULL : REFUSED;
        if (it.kind === 'do') { this.note = this.odd = it.error; await this.drop((one) => one === it); }
        this.deps.changed();
      }
    }
  }

  private async drop(which: (it: Waiting) => boolean): Promise<void> {
    const gone = this.waiting.filter(which);
    if (!gone.length) return;
    this.waiting = this.waiting.filter((it) => !gone.includes(it));
    await this.deps.shelf.drop(gone.map((it) => it.id)).catch(() => undefined);
    this.deps.changed();
  }

  private async queue(what: JakeWaits): Promise<void> {
    const key = this.key!;
    // The inbox takes 32 hex digits. The id he knows the message by is inside, the same as over a
    // live link, so one that arrived there too counts once.
    const id = what.id.replaceAll('-', '');
    const { id: name, at, ...rest } = what;
    const inside = JSON.stringify({ ...rest, id: name, at, ...(what.kind === 'say' && { files: [] }) });
    const message = await sealMessage(key.keys.at(-1)!, key.owner, /^[0-9a-f]{32}$/.test(id) ? id : crypto.randomUUID().replaceAll('-', ''), key.id, inside);
    const it: Waiting = { ...what, message, sent: false };
    // Tried again after an error, it replaces the one before.
    this.waiting = [...this.waiting.filter((one) => one.id !== what.id), it];
    await this.deps.shelf.keep(it).catch(() => undefined);
    // Not behind a reading of everything: it goes out now, and again at the next look if it could not.
    if (!this.off) void this.push(this.deps.cloud(key.owner)).then(() => this.sync(), () => undefined);
  }

  /** One request of his screen: to the computer when it answers, else from the account. */
  async command(request: Record<string, unknown>, ask: () => Promise<Reply>): Promise<Reply> {
    const op = String(request.op ?? 'state');
    if (this.deps.live() && !this.notHis.has(this.deps.host())) {
      const host = this.deps.host();
      try {
        const reply = await ask();
        // This computer has no Jake of its own, and the person's is in the account.
        if (op === 'state' && (reply as unknown as JakeState).settings?.met === false) {
          await this.look();
          if (this.useful) { this.notHis.add(host); this.deps.changed(); return this.answer(op, request); }
        }
        return Array.isArray(reply.messages) && op !== 'search' ? { ...withWaiting(reply as unknown as JakeThread, this.waiting), type: 'jake' } : reply;
      } catch (error) {
        // A computer without his key is asked nothing about him by a device that has it: the account answers.
        if (error instanceof Error && error.message === NOT_HIS_COMPUTER) {
          await this.look();
          if (this.useful) return this.answer(op, request);
        }
        const refused = error instanceof CommandError;
        const reads = op === 'state' || op === 'thread';
        // It may have arrived before the line broke: the same id makes it count once.
        if ((refused && !reads) || (!reads && op !== 'say') || !this.useful) throw error;
        return this.answer(op, request);
      }
    }
    await this.look();
    if (this.useful) return this.answer(op, request);
    if (!this.off && this.inAccount && !this.key?.keys.length) throw new Error(NOT_APPROVED);
    return ask();
  }

  private async answer(op: string, request: Record<string, unknown>): Promise<Reply> {
    const since = typeof request.since === 'string' ? request.since : undefined;
    const thread = () => ({ type: 'jake', ...threadOf(this.items, this.waiting, since) });
    const state = () => ({ type: 'jake', ...stateOf(this.items, this.waiting), account: { note: this.note } });
    if (op === 'state') return state();
    if (op === 'thread') return thread();
    if (op === 'seen' || op === 'wake') return { type: 'jake' };
    if (op === 'search') return { type: 'jake', messages: searchIn(this.items, this.waiting, String(request.text ?? ''), request.starred === true) };
    if (op === 'memory' && request.text === undefined) return { type: 'jake', text: String(this.items.get('memory/me') ?? '') };
    const at = new Date().toISOString();
    if (op === 'say') {
      await this.queue({ kind: 'say', id: String(request.id), at, text: String(request.text ?? ''), ...(typeof request.reply_to === 'string' && { reply_to: request.reply_to }), ...(typeof request.zone === 'string' && { zone: request.zone }) });
      return thread();
    }
    if (!LATER.includes(op)) throw new Error(NEEDS_COMPUTER);
    const { type: _type, since: _since, ...what } = request;
    await this.queue({ kind: 'do', id: crypto.randomUUID(), at, request: { ...what, op } });
    return op === 'react' || op === 'star' ? thread() : state();
  }
}

