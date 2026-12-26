// The keys that open this device's notifications. The computer seals them with one of the two, so
// the account's server and the push service carry them without being able to read them. The one
// for every chat leaves this device over the encrypted Remote link. The one for what Jake wrote
// leaves it only inside a request sealed with his key: whoever answers in a computer's place gets
// the first, and never that one.

export type PushKey = { /** Names the key, tells nothing about it. */ kid: string; /** 32 bytes in hex. */ key: string };

/** `web/public/sw.js` reads the same place. */
const DB = 'noyce-push', STORE = 'key', ID = 'mine', HIS = 'his';
/** `madeFor` names the one key of Jake's the second key was made for (keyTag in jake-remote.mjs). */
type HisKey = { madeFor: string; /** 32 bytes in hex. */ key: string };

const hex = (bytes: Uint8Array) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');

/** One read or write in the place both this page and `web/public/sw.js` know. */
export function pushStore<T>(mode: IDBTransactionMode, run: (keys: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(DB, 1);
    open.onupgradeneeded = () => open.result.createObjectStore(STORE);
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const request = run(open.result.transaction(STORE, mode).objectStore(STORE));
      request.onsuccess = () => { resolve(request.result); open.result.close(); };
      request.onerror = () => { reject(request.error); open.result.close(); };
    };
  });
}

type Native = { setPushKey?(key: PushKey): Promise<void>; setJakePushKey?(it: { key: string }): Promise<void> };
const native = () => {
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: Native } } }).Capacitor;
  return cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge ?? {} : undefined;
};

/** This device's key, made on first use. `null` where nothing could open a sealed notification. */
export async function pushKey(): Promise<PushKey | null> {
  try {
    let key = (await pushStore('readonly', (keys) => keys.get(ID))) as PushKey | undefined;
    if (!key) {
      key = { kid: hex(crypto.getRandomValues(new Uint8Array(16))), key: hex(crypto.getRandomValues(new Uint8Array(32))) };
      const made = key;
      await pushStore('readwrite', (keys) => keys.put(made, ID));
    }
    const app = native();
    if (app) {
      // An app from before 2.4.5 has no such method and gets the plain sentence.
      if (!app.setPushKey) return null;
      await app.setPushKey(key);
    }
    return key;
  } catch { return null; }
}

/**
 * The key that opens what Jake wrote in a notification, on a device that has the key of his that
 * `madeFor` names. It was never used for anything else, and each key of his gets a new one: a
 * device that was removed had the one of before, and whoever is only signed in can have the key
 * above. With `null`, on a device that has no key of his, the one of before is forgotten.
 * Answers `null` where nothing could open his words.
 */
export async function jakePushKey(madeFor: string | null): Promise<string | null> {
  try {
    const app = native();
    // An app from before this key cannot open with it, and says only that he wrote.
    if (app && !app.setJakePushKey) return null;
    const fresh = madeFor && { madeFor, key: hex(crypto.getRandomValues(new Uint8Array(32))) };
    // Read and made in one step, so two pages of this browser end with the same key.
    const had = await pushStore('readwrite', (keys) => {
      const get = keys.get(HIS) as IDBRequest<HisKey | undefined>;
      get.addEventListener('success', () => {
        if (!fresh) keys.delete(HIS);
        else if (get.result?.madeFor !== madeFor) keys.put(fresh, HIS);
      });
      return get;
    });
    const his = fresh ? (had?.madeFor === madeFor ? had : fresh).key : '';
    await app?.setJakePushKey?.({ key: his });
    return his || null;
  } catch { return null; }
}

/** What opens this device's notifications, in hex: a chat's first, then what Jake wrote. */
export async function openingKeys(): Promise<[string | undefined, string | undefined]> {
  const [mine, his] = await Promise.all([ID, HIS].map((id) => pushStore('readonly', (keys) => keys.get(id) as IDBRequest<{ key: string } | undefined>)));
  return [mine?.key, his?.key];
}
