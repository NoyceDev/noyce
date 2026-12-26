// What the notifications of this device were about, until the page has put it into the saved chats.
// The service worker or the Android app keeps each one sealed, as it came; only this page opens it.
import { openingKeys, pushStore } from './push-key';

/** What the computer sealed along with the words of a notification. */
export interface Pushed {
  title: string;
  desktop: string;
  chat: string;
  message: { id: string; agent: string; at: string; text: string; cut: boolean };
}
/** One per chat, the newest first. `at` is when it came. */
type Box = { chat: string; at: number; sealed: string };
type Kept = { owner: string; boxes: Box[] };

/** Said on the page when a notification came or was tapped: a saved chat may have a new message. */
export const PUSHED_EVENT = 'noyce-pushed';
const MAX_AGE_MS = 24 * 60 * 60 * 1000;
/** His conversation, as the chat a notification is about. */
const JAKE = 'jake';

type Native = { keepPushed?(it: { owner: string }): Promise<void>; pushed?(): Promise<Kept>; dropPushed?(it: { sealed: string }): Promise<void> };
/** The Android app's own store; `undefined` in a browser. An app from before this has none of the methods. */
function app(): Native | undefined {
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: Native } } }).Capacitor;
  return cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge ?? {} : undefined;
}

/**
 * From now on what comes is kept, for `owner`; without one nothing is. What was kept for somebody
 * else, or while it was on, goes.
 */
export async function keepPushed(owner: string): Promise<void> {
  try {
    const native = app();
    if (native) return void await native.keepPushed?.({ owner });
    if (((await pushStore('readonly', (it) => it.get('owner'))) ?? '') === owner) return;
    await pushStore('readwrite', (it) => { it.delete('boxes'); return it.put(owner, 'owner'); });
  } catch { /* no storage: nothing is kept */ }
}

/** Forgets one of them, or all. */
export async function dropPushed(sealed = ''): Promise<void> {
  try {
    const native = app();
    if (native) return void await native.dropPushed?.({ sealed });
    await pushStore('readwrite', (it) => {
      const all = it.get('boxes');
      all.addEventListener('success', () => it.put(((all.result as Box[] | undefined) ?? []).filter((box) => sealed && box.sealed !== sealed), 'boxes'));
      return all;
    });
  } catch { /* no storage: nothing was kept */ }
}

/** What is kept for `owner`, opened. What cannot be opened is left to run out. */
export async function openPushed(owner: string): Promise<{ sealed: string; it: Pushed }[]> {
  try {
    const native = app();
    const kept = native ? await native.pushed?.() : { owner: await pushStore('readonly', (it) => it.get('owner')) as string, boxes: await pushStore('readonly', (it) => it.get('boxes')) as Box[] };
    if (!kept?.boxes?.length || kept.owner !== owner) return [];
    const [mine, his] = await Promise.all((await openingKeys()).map((key) => key && crypto.subtle.importKey('raw', Uint8Array.from(key.match(/../g)!, (it) => parseInt(it, 16)), 'AES-GCM', false, ['decrypt'])));
    const opened = await Promise.all(kept.boxes.filter((box) => Date.now() - box.at < MAX_AGE_MS).map(async ({ chat, sealed }) => {
      try {
        // On a device that has Jake's key, only its key for him opens what he wrote: the other one
        // goes to whatever answers as a computer.
        const key = (chat === JAKE && his) || mine;
        if (!key) return [];
        const box = Uint8Array.from(atob(sealed), (it) => it.charCodeAt(0));
        const text = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: box.slice(0, 12), additionalData: new TextEncoder().encode('noyce-push-v1') }, key, box.slice(12));
        const it = JSON.parse(new TextDecoder().decode(text)) as Partial<Pushed>;
        return it.desktop && it.chat && it.chat === chat && it.message?.id && it.message.text ? [{ sealed, it: it as Pushed }] : [];
      } catch { return []; }
    }));
    return opened.flat();
  } catch { return []; }
}
