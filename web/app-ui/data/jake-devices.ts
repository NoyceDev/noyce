// Jake's devices: which of the person's devices have his key and can read him. A computer keeps
// the rules (crates/daemon/src/jake/devices.rs). A phone or browser asks the computer it is
// connected to. Whoever runs the account may sit in that connection, so a phone that has Jake's
// key asks and is answered sealed with it, and one that has none only looks.
import { supabase } from '../../lib/supabase';
import { generateKeyPair } from '../../lib/remote-crypto.mjs';
import { answered, ask, askSealed, follow, HOLDS, newCode, NOT_OURS, OLDER_LIST, WRONG_ANSWER, type JakeDeviceCloud, type JakeDeviceKept } from '../../lib/jake-device.mjs';
import type { Source } from './source';

export type JakeDevice = { id: string; name: string; kind: string; me: boolean };
export type JakeDevicesView = {
  on: boolean;
  /** Where the computer stands. */
  state?: 'signed_out' | 'none' | 'joining' | 'arriving' | 'ready' | 'removed' | 'cannot';
  /** How the computer was asked: at it, by a device that is only signed in, or sealed with Jake's key. */
  asked?: 'here' | 'far' | 'key';
  me?: string; generation?: number; devices?: JakeDevice[]; note?: string | null;
  recovery?: 'none' | 'saved' | 'unsaved' | 'lost';
  until?: string; wrong?: string | null; code?: string; qr?: string | null;
  account_has_jake?: boolean;
  device?: { id: string; name: string; kind: string }; approved?: string; recovery_code?: string;
  /** On a phone or browser: where this one stands itself. `behind` has a key that is not the newest. */
  phone?: { id: string; state: 'none' | 'joining' | 'ready' | 'behind'; code?: string; until?: string; wrong?: string | null; account: boolean };
};
type Reply = JakeDevicesView & { nonce?: string; sealed?: string; type?: string; message?: string };

async function send(source: Source, op: string, more: Record<string, unknown> = {}): Promise<Reply> {
  try {
    return await source.command({ type: 'jake_devices', op, ...more }, 'jake_devices', op === 'add_ssh' ? 90_000 : undefined) as unknown as Reply;
  } catch (error) {
    // A computer from before this: it has nothing to show here.
    if (error instanceof Error && /unsupported remote command|unknown command/i.test(error.message)) return { on: false };
    throw error;
  }
}

// What a phone or browser keeps, next to what Remote keeps there. Signing out deletes both.
type Kept = JakeDeviceKept & { offer: { owner_id: string }; id: string; pair: Awaited<ReturnType<typeof generateKeyPair>>; code?: string; until?: number; wrong?: boolean };
const store = <T,>(mode: IDBTransactionMode, run: (store: IDBObjectStore) => IDBRequest<T>) => new Promise<T>((resolve, reject) => {
  const open = indexedDB.open('gnomcode-remote-device', 1);
  open.onupgradeneeded = () => open.result.createObjectStore('devices');
  open.onerror = () => reject(open.error);
  open.onsuccess = () => {
    const db = open.result;
    const tx = db.transaction('devices', mode);
    const request = run(tx.objectStore('devices'));
    tx.oncomplete = () => { db.close(); resolve(request.result); };
    tx.onerror = tx.onabort = () => { db.close(); reject(tx.error); };
  };
});
const keep = async (it: Kept) => { await store('readwrite', (all) => all.put(it, 'jake')); return it; };

/** The person's account as a waiting device needs it, or null when this browser is not signed in. */
async function account(): Promise<{ owner: string; cloud: JakeDeviceCloud } | null> {
  const owner = (await supabase.auth.getSession().catch(() => null))?.data.session?.user.id;
  if (!owner) return null;
  const done = <T,>({ data, error }: { data: T; error: unknown }) => {
    if (error) throw new Error('Noyce could not reach your account. Try again.');
    return data;
  };
  const devices = () => supabase.from('noyce_jake_devices');
  return {
    owner,
    cloud: {
      list: async (row) => { done(await devices().insert({ user_id: owner, id: row.id, kind: row.kind, name: row.name, public_key: row.key, tag: row.tag })); },
      unlist: async (id) => { done(await devices().delete().eq('user_id', owner).eq('id', id)); },
      device: async (id) => {
        const row = done(await devices().select('id,public_key,answer,answered_by,answered_generation').eq('user_id', owner).eq('id', id).maybeSingle());
        return row ? { ...row, key: row.public_key as string } : null;
      },
      keys: async (id) => (done(await supabase.from('noyce_jake_keys').select('generation,sender,sealed').eq('user_id', owner).eq('recipient', id)) ?? [])
        .map((row) => ({ generation: Number(row.generation), sender: row.sender as string | null, sealed: String(row.sealed).replace(/^\\x/, '') })),
      lists: async () => {
        const columns = ['roster', 'farewell'].flatMap((name) => [name, `${name}_version`, `${name}_generation`, `${name}_format`]);
        const row = done(await supabase.from('noyce_jake_holder').select(columns.join(',')).eq('user_id', owner).maybeSingle()) as Record<string, unknown> | null;
        return ['roster', 'farewell'].map((name) => (row?.[name]
          ? { version: Number(row[`${name}_version`]), generation: Number(row[`${name}_generation`]), format: Number(row[`${name}_format`]), sealed: String(row[name]).replace(/^\\x/, '') }
          : null));
      },
    },
  };
}

const REMOVED = 'This device was taken off the devices that read Jake. Add it again from one that has him.';
const NO_KEY = 'This device cannot read Jake yet, so it cannot ask that. Show a code here and type it on a computer that has him.';
const CODE_ELSEWHERE = 'Your recovery code has changed. This device does not have the new key yet: make a new recovery code at a computer that has Jake.';

/** Asks about Jake's devices, or changes them. Throws what the computer said when it could not. */
export async function jakeDevices(source: Source, op: string, more: Record<string, unknown> = {}): Promise<JakeDevicesView> {
  if (source.kind !== 'account' || source.demo) return send(source, op, more);
  const signed = await account();
  const before = await store<Kept | undefined>('readonly', (all) => all.get('jake'));
  // Another account signed in on this browser starts with nothing.
  let mine = before && (!signed || before.offer.owner_id === signed.owner) ? before
    : await keep({ offer: { owner_id: signed?.owner ?? '' }, id: crypto.randomUUID().replaceAll('-', ''), pair: await generateKeyPair(), keys: [] });
  const coarse = matchMedia('(pointer:coarse)').matches;
  const me = { id: mine.id, key: mine.pair.publicHex, kind: coarse ? 'phone' : 'browser', name: `${coarse ? 'Phone' : 'Browser'} ${mine.id.slice(-4)}` };
  const waits = () => ({ ...mine, code: undefined, until: undefined, wrong: false });
  let said: string | null = null;
  if (op === 'join' || op === 'cancel') {
    if (!signed) throw new Error('Sign in to your Noyce account on this device first.');
    if (op === 'join') {
      mine = await keep({ ...mine, keys: [], approver: undefined, members: undefined, seen: undefined, code: await newCode(), until: Date.now() + HOLDS * 1000, wrong: false });
      await ask(signed.cloud, signed.owner, me, mine.code!);
    } else {
      await signed.cloud.unlist(mine.id).catch(() => undefined);
      mine = await keep(waits());
    }
    op = 'state';
  } else if (mine.code && signed) {
    if (Date.now() >= (mine.until ?? 0)) {
      await signed.cloud.unlist(mine.id).catch(() => undefined);
      mine = await keep(waits());
      said = 'The code ran out before it was typed. Show a new one.';
    } else {
      try {
        const got = await answered(signed.cloud, signed.owner, me, mine.pair, mine.code);
        if (got) mine = await keep({ ...waits(), ...got });
      } catch (error) {
        // Only an answer that is there and wrong is said. Not reaching the account is tried again.
        if (error instanceof Error && error.message === WRONG_ANSWER && !mine.wrong) mine = await keep({ ...mine, wrong: true });
      }
    }
  }
  const owner = mine.offer.owner_id;
  const newest = () => mine.keys.at(-1);
  // Sealed with Jake's newest key: nothing of it is read or changed on the way to the computer.
  const sealed = async (what: string, inside: Record<string, unknown> = {}) => {
    const reply = await askSealed(({ op: passed, ...rest }) => send(source, passed, rest), newest()!, owner, { op: what, ...inside }) as Reply;
    if (reply.type === 'error') throw new Error(reply.message || 'The computer could not do that.');
    return reply;
  };
  // Takes a newer key from a device that the sealed list names. True when it took one.
  const caughtUp = async () => {
    const had = newest()?.generation;
    if (!signed || !had) return false;
    try {
      const next = await follow(signed.cloud, owner, me, mine.pair, mine);
      if (next.removed) {
        mine = await keep({ ...mine, keys: [], approver: undefined, members: undefined, seen: undefined });
        said = REMOVED;
      } else if (next.keys.length !== mine.keys.length || next.seen !== mine.seen) mine = await keep({ ...mine, ...next });
    } catch (error) {
      // What the account answered wrongly is said. Not reaching it is tried again next time.
      if (error instanceof Error && (error.message === OLDER_LIST || error.message === NOT_OURS)) said = error.message;
    }
    return Boolean(newest()) && newest()!.generation !== had;
  };
  let view: Reply;
  if (!newest() || !owner) {
    // Nothing can be sealed without his key, and nothing but a look goes out in clear: a code
    // typed here would be read on the way.
    if (op !== 'state' && op !== 'look') throw new Error(NO_KEY);
    view = await send(source, op);
  } else {
    try {
      view = await sealed(op, more);
    } catch (error) {
      // The computer may have a newer key than this device: follow it and ask once more.
      if (await caughtUp()) view = await sealed(op, more);
      else if (op === 'state' || op === 'look') view = await send(source, op);
      else throw error;
    }
    // A removal starts a new key. The answer to it was sealed with the one the removed device
    // still has, so the new recovery code is asked for with the new key.
    if (op === 'remove' && newest() && view.generation !== newest()!.generation) {
      if (await caughtUp()) view = await sealed('recovery_new');
      else said = said ?? CODE_ELSEWHERE;
    }
  }
  const behind = () => Boolean(newest()) && view.state === 'ready' && newest()!.generation !== view.generation;
  return {
    ...view,
    note: said ?? view.note,
    phone: {
      id: mine.id, account: Boolean(signed),
      state: mine.code ? 'joining' : !mine.keys.length ? 'none' : behind() ? 'behind' : 'ready',
      code: mine.code, until: mine.until ? new Date(mine.until).toISOString() : undefined, wrong: mine.wrong ? WRONG_ANSWER : null,
    },
  };
}
