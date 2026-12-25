// The key that opens this device's notifications. The computer seals them with it, so the account's
// server and the push service carry them without being able to read them. It leaves this device only
// over the encrypted Remote link.

export type PushKey = { /** Names the key, tells nothing about it. */ kid: string; /** 32 bytes in hex. */ key: string };

/** `web/public/sw.js` reads the same place. */
const DB = 'noyce-push', STORE = 'key', ID = 'mine';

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

type Native = { setPushKey?(key: PushKey): Promise<void> };

/** This device's key, made on first use. `null` where nothing could open a sealed notification. */
export async function pushKey(): Promise<PushKey | null> {
  try {
    let key = (await pushStore('readonly', (keys) => keys.get(ID))) as PushKey | undefined;
    if (!key) {
      key = { kid: hex(crypto.getRandomValues(new Uint8Array(16))), key: hex(crypto.getRandomValues(new Uint8Array(32))) };
      const made = key;
      await pushStore('readwrite', (keys) => keys.put(made, ID));
    }
    const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: Native } } }).Capacitor;
    if (cap?.isNativePlatform?.()) {
      // An app from before 2.4.5 has no such method and gets the plain sentence.
      if (!cap.Plugins?.WidgetBridge?.setPushKey) return null;
      await cap.Plugins.WidgetBridge.setPushKey(key);
    }
    return key;
  } catch { return null; }
}
