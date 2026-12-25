// "Remove this device everywhere". A computer takes the step itself and remembers what is still
// owed (crates/daemon/src/account_devices/lost.rs). A phone or browser asks the account: any
// signed-in device may, and no computer has to be on. What was pressed and not answered is kept
// here and sent again, as the same press, until the account has it.
import { supabase } from '../../lib/supabase';
import { deviceCode, vouch } from '../../lib/lost-device.mjs';
import { forgetDevice } from '../../lib/remote-device';
import { forgetPushKid } from '../../lib/notifications';
import { keptJake, ownKey, type JakeKept } from './jake-devices';
import type { Source } from './source';

export type LostComputer = { id: string; name: string; last_seen_at?: string | null };
/** A device that waits at another computer for a yes, and the code it shows. */
export type LostWaiting = { computer: string; computer_name: string; id: string; name: string; code: string };
export type LostView = {
  signed_in: boolean;
  /** False until the account has the step: then nothing of it is shown. */
  set_up?: boolean;
  offline?: boolean;
  /** How many times a device was reported lost, the last one's name, and when (ISO time). */
  step?: number | null; name?: string | null; at?: string | null;
  me?: string | null;
  computers?: LostComputer[];
  /** A step that was pressed and is not in the account yet. */
  owed?: { name: string; message: string } | null;
  /** Lost devices that still have Jake's key, as far as this device can tell. */
  jake_left?: { id: string; name: string }[];
  /** A lost device was, or may have been, among Jake's: it could read the sign-ins the computers share. */
  read_jake?: boolean;
  asking?: LostWaiting[];
  /** After the step: whether the account has it. */
  done?: boolean;
};
/** `desktop` is the lost computer in Remote's list, `jake` the lost device among Jake's. */
export type LostPress = { name: string; desktop?: string; jake?: string };

/** In the place of an id: a device was lost and nobody can say which. The account writes it too, when it has no room for another name. */
const UNNAMED = '0'.repeat(32);
/**
 * In the place of Jake's id for the lost device, when it is not known whether it reads him. It may
 * be any of them then, so no computer takes the yes of one before the person said there whose it is.
 */
export const MAY_READ_JAKE = UNNAMED;
const LATER = 'Your account could not be reached. This is done as soon as it can be, also when you close this. Until then the lost device keeps its access.';
const GONE = 'That device is not waiting any more, or it shows another code now.';
const NO_YES = 'The yes of this device does not count: it does not read Jake, or it was reported lost. Say yes at the computer itself.';
const NOT_YET = 'Your account does not have this step yet. Update Noyce, or sign out on the other device.';

type Marker = { step: number; at: string | null; name: string | null; desktops: string[]; jake_devices: string[] };
type Cloud = typeof supabase;
type Failed = { code?: string; message?: string } | null;

/** What the account knows of lost devices. `none`: it does not have the step yet. `ended`: this sign-in was ended. */
export async function lostMarker(cloud: Cloud): Promise<Marker | 'none' | 'ended'> {
  // A stand-in for the account that knows no functions.
  if (typeof cloud.rpc !== 'function') return 'none';
  return read(await cloud.rpc('noyce_lost_state').abortSignal(AbortSignal.timeout(10_000)));
}
function read({ data, error }: { data: unknown; error: Failed }): Marker | 'none' | 'ended' {
  if (error?.code === 'PGRST202') return 'none';
  if (error?.code === 'PT401' || error?.message === 'signed_out') return 'ended';
  const it = data as Marker | null;
  if (error || typeof it?.step !== 'number') throw new Error(LATER);
  return { ...it, desktops: it.desktops ?? [], jake_devices: it.jake_devices ?? [] };
}

// The press that is still owed, and the computers that were reported lost, for while the account
// does not answer.
type Owed = LostPress & { owner: string; press: string };
const OWED = 'noyce-lost-device';
const LOST = 'noyce-lost-computers';
const kept = <T,>(key: string): T | null => { try { return JSON.parse(localStorage.getItem(key) || 'null') as T | null; } catch { return null; } };
const store = (key: string, it: unknown) => { try { if (it) localStorage.setItem(key, JSON.stringify(it)); else localStorage.removeItem(key); } catch { /* storage unavailable */ } };
const owedBy = (owner: string) => { const it = kept<Owed>(OWED); return it?.owner === owner ? it : null; };

/** What this phone was told before stays: whoever has the lost device is signed in too, and may have the account say less. */
function stillLost(owner: string, told: string[]): string[] {
  const last = kept<{ owner: string; ids: string[] }>(LOST);
  const ids = [...new Set([...told, ...(last?.owner === owner ? last.ids : [])])];
  if (ids.length) store(LOST, { owner, ids });
  return ids;
}

/** The computers that were reported lost. A phone never goes to one of them by itself, and to none when the account cannot say which one it was. */
export async function lostComputers(cloud: Cloud, owner: string): Promise<(id: string) => boolean> {
  const marker = await lostMarker(cloud).catch(() => null);
  const ids = stillLost(owner, marker && typeof marker === 'object' ? marker.desktops : []);
  return (id) => ids.includes(id) || ids.includes(UNNAMED);
}

/** Sends the step. True when the account has it, false when it does not know the step yet. */
async function press(cloud: Cloud, it: Owed): Promise<boolean> {
  const answer = read(await cloud.rpc('noyce_lost_device', { p_press: it.press, p_name: it.name, p_desktop: it.desktop ?? null, p_jake: it.jake ?? null }).abortSignal(AbortSignal.timeout(20_000)));
  if (answer === 'none') { store(OWED, null); return false; }
  // Somebody ended this sign-in too, so what this device was asked to do is not its to do now.
  if (answer === 'ended') { store(OWED, null); throw new Error('This device was signed out itself. Sign in again, then look whether the lost device is still in the list.'); }
  store(OWED, null);
  stillLost(it.owner, answer.desktops);
  // The step took this device off every computer as well. It asks each of them anew, with a new
  // key; the messages that wait here stay. Jake's key is kept under its own name.
  const { data } = await cloud.from('spawnt_desktops').select('id').eq('user_id', it.owner);
  for (const { id } of [...(data ?? []), ...(it.desktop ? [{ id: it.desktop }] : [])] as { id: string }[]) await forgetDevice(it.owner, id).catch(() => undefined);
  // The addresses for notifications are gone from the account: this device gives its own again.
  forgetPushKid();
  return true;
}

let finishing: Promise<boolean> | null = null;
let again: ReturnType<typeof setTimeout> | undefined;
/** Finishes a step that is still owed. True when it did. Asked at every contact with the account, and every half minute until then. */
export function finishLost(cloud: Cloud, owner: string): Promise<boolean> {
  const it = owedBy(owner);
  if (!it || typeof cloud.rpc !== 'function') return Promise.resolve(false);
  finishing ??= press(cloud, it).catch(() => false).finally(() => {
    finishing = null;
    clearTimeout(again);
    if (owedBy(owner)) again = setTimeout(() => void finishLost(cloud, owner), 30_000);
  });
  return finishing;
}

/**
 * What this device has of Jake, as of now. Nobody may have opened his devices here since the loss:
 * without this look the phone would not say what is left to do, and its yes would miss a computer.
 */
const newestJake = async (owner: string) => { await ownKey(true).catch(() => null); return keptJake(owner); };

/** This device as it says yes, or null when it is not one of Jake's, or was reported lost itself. */
const mayVouch = (jake: JakeKept | null, marker: Marker) => (jake?.keys.length && !marker.jake_devices.includes(jake.id)
  ? { local: jake.pair, me: jake.id, members: jake.members ?? [] } : null);

/**
 * What a request of this device at a computer needs. As one of Jake's devices it writes its own yes
 * (`own`), and where that computer knew it before the loss nobody has to walk there. Otherwise the
 * person says yes at the computer, comparing this code. `anew`: it has no key to ask with any more
 * and starts over. Its own key is the only one it says yes for: the one in the account may have been
 * put there by somebody else. Null when no device was ever lost, or the account does not say.
 */
export async function lostEntry(cloud: Cloud, owner: string, computer: string, request: string, publicKey?: string, jake = newestJake): Promise<{ code: string; own: boolean } | 'anew' | null> {
  const marker = await lostMarker(cloud).catch(() => null);
  if (!marker || typeof marker !== 'object' || marker.step < 1) return null;
  if (!publicKey) {
    await cloud.from('spawnt_device_requests').delete().eq('user_id', owner).eq('desktop_id', computer).eq('id', request);
    return 'anew';
  }
  const mine = mayVouch(await jake(owner).catch(() => null), marker);
  let own = false;
  if (mine) {
    const yes = await vouch(mine, { account: owner, step: marker.step, computer, request, publicKey });
    const { error } = await cloud.from('spawnt_device_requests').update({ vouch: yes }).eq('user_id', owner).eq('desktop_id', computer).eq('id', request);
    own = !error;
  }
  return { code: await deviceCode(publicKey), own };
}

const signedIn = async () => (await supabase.auth.getSession().catch(() => null))?.data.session?.user.id;

async function phoneView(): Promise<LostView> {
  const owner = await signedIn();
  if (!owner) return { signed_in: false };
  await finishLost(supabase, owner);
  const owed = owedBy(owner);
  const more = { signed_in: true, owed: owed && { name: owed.name, message: LATER } };
  const marker = await lostMarker(supabase).catch(() => null);
  if (marker === null) return { ...more, set_up: true, offline: true };
  if (marker === 'none' || marker === 'ended') return { ...more, set_up: false };
  const jake = marker.step > 0 ? await newestJake(owner).catch(() => null) : null;
  const computers = ((await supabase.from('spawnt_desktops').select('id,name,last_seen_at').eq('user_id', owner)).data ?? []) as LostComputer[];
  const asking: LostWaiting[] = [];
  if (marker.step > 0 && mayVouch(jake, marker)) {
    const { data } = await supabase.from('spawnt_device_requests').select('desktop_id,id,name,public_key').eq('user_id', owner).eq('state', 'pending').eq('revoked', false).is('vouch', null);
    for (const it of (data ?? []) as { desktop_id: string; id: string; name: string; public_key: string }[]) {
      const at = computers.find((one) => one.id === it.desktop_id);
      if (at) asking.push({ computer: at.id, computer_name: at.name, id: it.id, name: it.name, code: await deviceCode(it.public_key) });
    }
  }
  return {
    ...more, set_up: true, offline: false, step: marker.step, name: marker.name, at: marker.at, computers, asking, read_jake: marker.jake_devices.length > 0,
    jake_left: (jake?.members ?? []).filter((it) => marker.jake_devices.includes(it.id)).map(({ id, name }) => ({ id, name })),
  };
}

const far = (source: Source) => source.kind === 'account' && !source.demo;

/** What was lost, what is still owed, and who waits for a yes. */
export async function lostView(source: Source): Promise<LostView> {
  if (far(source)) return phoneView();
  return await source.desktop?.get<LostView>('remote/lost') ?? { signed_in: false };
}

/** Takes the step. `done` is false when the account did not answer: it is then done at the next contact. */
export async function removeEverywhere(source: Source, it: LostPress): Promise<LostView> {
  if (!far(source)) return source.desktop!.post<LostView>('remote/lost', it);
  const owner = await signedIn();
  if (!owner) throw new Error('This device is signed out. Sign in again, then retry.');
  const before = owedBy(owner);
  // Pressed again while the first press is still owed: the same step, not a second one.
  const owed = before?.name === it.name ? before : { ...it, name: it.name.slice(0, 80), owner, press: crypto.randomUUID().replaceAll('-', '') };
  store(OWED, owed);
  let done = false;
  try {
    if (!await press(supabase, owed)) throw new Error(NOT_YET);
    done = true;
  } catch (error) {
    // Kept for the next contact, unless the account said why not.
    if (!owedBy(owner)) throw error;
  }
  source.connection?.reconnect?.();
  return { ...await phoneView(), done };
}

/** Says yes, from here, to a device that waits at another computer and shows this code. */
export async function letInFrom(source: Source, it: LostWaiting): Promise<LostView> {
  if (!far(source)) return source.desktop!.post<LostView>('remote/lost', { type: 'vouch', computer: it.computer, device_id: it.id, code: it.code });
  const owner = await signedIn();
  const marker = owner ? await lostMarker(supabase) : null;
  const mine = owner && marker && typeof marker === 'object' ? mayVouch(await newestJake(owner), marker) : null;
  if (!owner || !mine || !marker || typeof marker !== 'object') throw new Error(NO_YES);
  const rows = () => supabase.from('spawnt_device_requests');
  const { data, error } = await rows().select('public_key,revoked').eq('user_id', owner).eq('desktop_id', it.computer).eq('id', it.id).maybeSingle();
  if (error) throw new Error(LATER);
  const publicKey = data?.public_key as string | undefined;
  // The yes is for the key whose code the person saw, not for whatever stands in the account now.
  if (!publicKey || data?.revoked || await deviceCode(publicKey) !== it.code) throw new Error(GONE);
  const yes = await vouch(mine, { account: owner, step: marker.step, computer: it.computer, request: it.id, publicKey });
  const wrote = await rows().update({ vouch: yes }).eq('user_id', owner).eq('desktop_id', it.computer).eq('id', it.id).eq('public_key', publicKey);
  if (wrote.error) throw new Error(LATER);
  return phoneView();
}

/** Jake's devices by the names the account keeps, for a phone that cannot read him itself. Null when it does not answer. */
export async function namedInAccount(): Promise<{ id: string; name: string; kind: string }[] | null> {
  const owner = await signedIn();
  if (!owner) return [];
  const { data, error } = await supabase.from('noyce_jake_devices').select('id,name,kind').eq('user_id', owner);
  return error ? null : data as { id: string; name: string; kind: string }[];
}
