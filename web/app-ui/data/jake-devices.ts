// Jake's devices: which of the person's devices have his key and can read him. A computer keeps
// the rules (crates/daemon/src/jake/devices.rs). A phone or browser asks the computer it is
// connected to. Whoever runs the account may sit in that connection, so a phone that has Jake's
// key asks and is answered sealed with it, and one that has none only looks. A phone keeps its
// own key and what it knows of the other devices itself (lib/jake-device.mjs): no list from the
// account and no answer from a computer replaces that.
import { supabase } from '../../lib/supabase';
import { generateKeyPair } from '../../lib/remote-crypto.mjs';
import { answered, ask, askSealed, deviceId, follow, HOLDS, newCode, staying, WRONG_ANSWER, type JakeDeviceCloud, type JakeDeviceKept, type JakeDeviceStaying } from '../../lib/jake-device.mjs';
import type { Source } from './source';

/** What the list in the account calls a device, when that is not what this device knows it as. */
export type JakeRenamed = { name: string; kind: string; since: number };
export type JakeDevice = { id: string; name: string; kind: string; me: boolean; first_seen?: number | null; listed_as?: JakeRenamed | null; removing?: boolean };
/** What the person is asked before a removal: who goes, and every device that stays, as this device knows it. */
export type JakeConfirm = {
  device: { id: string; name: string; kind: string; me: boolean };
  /** This device. */
  me: string;
  /** On a phone or browser: the computer that makes the next key. It stays. */
  by?: string;
  staying: JakeDeviceStaying[];
  /** The ids of those among them that were reported lost, and nobody said at the computer that they are back. */
  lost?: string[];
  /** Since when this device knows the others only by itself, in seconds since 1970. */
  alone_since: number | null;
};
export type JakeDevicesView = {
  on: boolean;
  /** Where the computer stands. */
  state?: 'signed_out' | 'none' | 'joining' | 'arriving' | 'ready' | 'removed' | 'cannot';
  /** How the computer was asked: at it, by a device that is only signed in, or sealed with Jake's key. */
  asked?: 'here' | 'far' | 'key';
  me?: string; generation?: number; devices?: JakeDevice[]; note?: string | null;
  recovery?: 'none' | 'saved' | 'unsaved' | 'lost';
  /** A step the account has not answered yet. It is sent again by itself. */
  pending?: string | null;
  /** Since when this computer knows the others only by itself, in seconds since 1970. */
  alone_since?: number | null;
  until?: string; wrong?: string | null; code?: string; qr?: string | null;
  account_has_jake?: boolean;
  /** The device that made a key this computer did not take, after a lost device. The person says whether that was them. */
  asks?: { id: string; name: string; kind: string; lost: boolean; first_seen?: number | null } | null;
  device?: { id: string; name: string; kind: string }; approved?: string; recovery_code?: string;
  /** A removal that was asked for without saying who stays: nothing is removed, this is the question. */
  confirm?: JakeConfirm;
  /** Why the question is asked a second time. */
  again?: string;
  /** The id of the device that was just removed. */
  removed?: string;
  /** On a phone or browser: where this one stands itself. `behind` has a key that is not the computer's; `cannot` could not follow to the next key. */
  phone?: { id: string; state: 'none' | 'joining' | 'ready' | 'behind' | 'cannot'; code?: string; until?: string; wrong?: string | null; account: boolean };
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
type Kept = JakeDeviceKept & { offer: { owner_id: string }; id: string; pair: Awaited<ReturnType<typeof generateKeyPair>>; code?: string; until?: number; wrong?: boolean; cannot?: boolean; alone_since?: number | null };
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
// A new device: a new key, and the id that is made from it. What it knew of the others stays.
const fresh = async (owner: string, known: Kept['known'] = {}): Promise<Kept> => {
  const pair = await generateKeyPair();
  return { offer: { owner_id: owner }, id: await deviceId(pair.publicHex), pair, keys: [], known };
};
/** What this phone or browser keeps of Jake, when it was let in to the account that is signed in. */
export type JakeKept = Pick<Kept, 'id' | 'pair' | 'keys' | 'members'>;
export async function keptJake(owner: string): Promise<JakeKept | null> {
  const it = await store<Kept | undefined>('readonly', (all) => all.get('jake'));
  return it?.offer.owner_id === owner && !it.cannot ? it : null;
}
const bytes = (sealed: unknown) => String(sealed).replace(/^\\x/, '');

/** The person's account as a phone or browser needs it, or null when this browser is not signed in. */
async function account(): Promise<{ owner: string; cloud: JakeDeviceCloud } | null> {
  const owner = (await supabase.auth.getSession().catch(() => null))?.data.session?.user.id;
  if (!owner) return null;
  const done = <T,>({ data, error }: { data: T; error: unknown }) => {
    if (error) throw new Error('Noyce could not reach your account. Try again.');
    return data;
  };
  return {
    owner,
    cloud: {
      // The one thing a device without a key writes: its own waiting row. Everything else of
      // Jake's asks for a proof of his key, and no table of his is written directly.
      list: async (row) => { done(await supabase.rpc('noyce_jake_list', { p_id: row.id, p_kind: row.kind, p_name: row.name, p_public_key: row.key, p_tag: row.tag ?? null })); },
      device: async (id) => {
        const row = done(await supabase.from('noyce_jake_devices').select('id,public_key,answer,answered_by,answered_generation,memory').eq('user_id', owner).eq('id', id).maybeSingle());
        return row ? { ...row, key: row.public_key as string, memory: row.memory ? bytes(row.memory) : null } : null;
      },
      keys: async (id) => (done(await supabase.from('noyce_jake_keys').select('generation,sender,sealed').eq('user_id', owner).eq('recipient', id)) ?? [])
        .map((row) => ({ generation: Number(row.generation), sender: row.sender as string | null, sealed: bytes(row.sealed) })),
      account: async () => {
        const row = done(await supabase.from('noyce_jake_holder').select('generation,roster,roster_version,roster_generation,roster_format').eq('user_id', owner).maybeSingle());
        if (!row) return null;
        const list = row.roster ? { version: Number(row.roster_version), generation: Number(row.roster_generation), format: Number(row.roster_format), sealed: bytes(row.roster) } : null;
        return { generation: Number(row.generation), list };
      },
      closed: async (generation) => {
        const row = done(await supabase.from('noyce_jake_closed').select('format,sealed').eq('user_id', owner).eq('generation', generation).maybeSingle());
        return row ? { format: Number(row.format), sealed: bytes(row.sealed) } : null;
      },
    },
  };
}

/** What this phone or browser has to read Jake from the account with (data/jake-account.ts). */
export type JakeOwnKey = { owner: string; id: string; keys: Kept['keys']; floor: number; cannot: boolean; said: string | null };

/**
 * This device's keys of Jake's, oldest first; none when no device let it in, or one took it off.
 * With `look` it follows the account to the newest key first; not reaching it changes nothing.
 */
export async function ownKey(look: boolean): Promise<JakeOwnKey | null> {
  let mine = await store<Kept | undefined>('readonly', (all) => all.get('jake'));
  const signed = await account();
  if (!mine || (signed && mine.offer.owner_id !== signed.owner)) return null;
  let said: string | null = null;
  if (look && signed && mine.keys.length) {
    const had = mine;
    const next = await follow(signed.cloud, signed.owner, { id: had.id, key: had.pair.publicHex }, had.pair, had).catch(() => null);
    if (next) {
      const { said: told = null, removed, ...rest } = { said: null, ...next };
      const after: Kept = removed ? { ...had, keys: [], approver: undefined, members: undefined, seen: undefined, listed: false, cannot: false } : { ...had, ...rest };
      said = told;
      // Settings may have shown a new code or followed the key meanwhile: what it kept stays.
      await store('readwrite', (all) => {
        const now = all.get('jake');
        now.onsuccess = () => {
          const it = now.result as Kept | undefined;
          if (it?.id === had.id && it.keys.at(-1)?.generation === had.keys.at(-1)?.generation) all.put(after, 'jake');
        };
        return now;
      });
      mine = after;
    }
  }
  return { owner: mine.offer.owner_id, id: mine.id, keys: mine.keys, floor: mine.floor ?? 1, cannot: Boolean(mine.cannot), said };
}

const REMOVED = 'This device was taken off the devices that read Jake. If that was not you, look at Computers and phones on a second device first.';
const NO_KEY = 'This device cannot read Jake yet, so it cannot ask that. Show a code here and type it on a computer that has him.';
const CODE_ELSEWHERE = 'Your recovery code has changed. This device could not get the new one: it is shown at the computer that removed the device.';

/** Asks about Jake's devices, or changes them. Throws what the computer said when it could not. */
export async function jakeDevices(source: Source, op: string, more: Record<string, unknown> = {}): Promise<JakeDevicesView> {
  if (source.kind !== 'account' || source.demo) return send(source, op, more);
  const signed = await account();
  const before = await store<Kept | undefined>('readonly', (all) => all.get('jake'));
  // Another account signed in on this browser starts with nothing. So does one whose id is not
  // made from its key: that is from before ids were, and was never let in.
  const still = before && (!signed || before.offer.owner_id === signed.owner) && before.id === await deviceId(before.pair.publicHex);
  let mine = still ? before : await keep(await fresh(signed?.owner ?? ''));
  const coarse = matchMedia('(pointer:coarse)').matches;
  const named = (it: Kept) => ({ id: it.id, key: it.pair.publicHex, kind: coarse ? 'phone' : 'browser', name: `${coarse ? 'Phone' : 'Browser'} ${it.id.slice(-4)}` });
  const waits = () => ({ ...mine, code: undefined, until: undefined, wrong: false });
  let said: string | null = null;
  if (op === 'join' || op === 'cancel') {
    if (!signed) throw new Error('Sign in to your Noyce account on this device first.');
    if (op === 'join') {
      // A new device each time, so nothing that names the old one passes for it.
      const next = { ...await fresh(signed.owner, mine.known), code: await newCode(), until: Date.now() + HOLDS * 1000, wrong: false };
      // Listed first: a code is shown only for a device the account has. This throws when it has not.
      await ask(signed.cloud, signed.owner, named(next), next.code);
      mine = await keep(next);
    } else {
      // Only here. The row says nothing without the code, and the account clears it away.
      mine = await keep(waits());
    }
    op = 'state';
  } else if (mine.code && signed) {
    if (Date.now() >= (mine.until ?? 0)) {
      mine = await keep(waits());
      said = 'The code ran out before it was typed. Show a new one.';
    } else {
      try {
        const got = await answered(signed.cloud, signed.owner, named(mine), mine.pair, mine.code);
        // What the device that let this one in knows is added to what this one knew itself.
        if (got) mine = await keep({ ...waits(), approver: got.approver, keys: got.keys, known: { ...got.known, ...mine.known }, alone_since: got.alone_since, members: undefined, seen: undefined, listed: false, cannot: false });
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
  // Follows the account: the next key through the closing list of the one it has, and the newest
  // list of devices, which it remembers by itself. True when it took a newer key.
  const caughtUp = async () => {
    const had = newest()?.generation;
    if (!signed || !had) return false;
    // Not reaching the account is tried again next time.
    const next = await follow(signed.cloud, owner, named(mine), mine.pair, mine).catch(() => null);
    if (next?.removed) {
      mine = await keep({ ...mine, keys: [], approver: undefined, members: undefined, seen: undefined, listed: false, cannot: false });
      said = REMOVED;
    } else if (next) {
      const { said: told, ...rest } = next;
      mine = await keep({ ...mine, ...rest });
      said = told ?? said;
    }
    return Boolean(newest()) && newest()!.generation !== had;
  };
  // Before the devices are shown or one is removed, this device looks at the account itself.
  if (op === 'look' || op === 'remove') await caughtUp();
  let view: Reply;
  if (!newest() || !owner) {
    // Nothing can be sealed without his key, and nothing but a look goes out in clear: a code
    // typed here would be read on the way.
    if (op !== 'state' && op !== 'look') throw new Error(said ?? NO_KEY);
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
    const known = mine.known ?? {};
    if (view.confirm) {
      // Who stays is the computer's to say, because it seals the next key for them. How each
      // device is shown is this device's own: its name, its kind and when it was first seen here.
      const gone = view.confirm.device;
      view = {
        ...view,
        confirm: {
          device: { ...gone, name: known[gone.id]?.name ?? gone.name, kind: known[gone.id]?.kind ?? gone.kind, me: gone.id === mine.id },
          me: mine.id, by: view.confirm.me, alone_since: mine.alone_since ?? null,
          staying: await staying(known, view.confirm, mine.id), lost: view.confirm.lost,
        },
      };
    }
    // A removal starts a new key. The answer to it was sealed with the one the removed device
    // still has, so the new recovery code is asked for with the new key, which this device
    // follows to first.
    if (op === 'remove' && view.removed) {
      const code = await caughtUp() ? await sealed('recovery_new').catch(() => null) : null;
      if (code) view = { ...code, removed: view.removed };
      else if (newest()) said = said ?? CODE_ELSEWHERE;
    }
    view = { ...view, devices: view.devices?.map((it) => ({ ...it, name: known[it.id]?.name ?? it.name, kind: known[it.id]?.kind ?? it.kind, first_seen: known[it.id]?.first_seen ?? null, listed_as: known[it.id]?.renamed ?? null })) };
  }
  const behind = () => Boolean(newest()) && view.state === 'ready' && newest()!.generation !== view.generation;
  return {
    ...view,
    note: said ?? view.note,
    phone: {
      id: mine.id, account: Boolean(signed),
      state: mine.code ? 'joining' : !mine.keys.length ? 'none' : mine.cannot ? 'cannot' : behind() ? 'behind' : 'ready',
      code: mine.code, until: mine.until ? new Date(mine.until).toISOString() : undefined, wrong: mine.wrong ? WRONG_ANSWER : null,
    },
  };
}
