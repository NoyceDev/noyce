// As much of IndexedDB as the console and the service worker use, in memory.
const later = (request, result) => {
  const heard = [];
  request.addEventListener = (_, run) => heard.push(run);
  request.result = result;
  setImmediate(() => { heard.forEach((run) => run()); request.onsuccess?.(); });
  return request;
};

export function fakeIdb() {
  /** What is stored, by database and store. */
  const all = {};
  return {
    all,
    open(name) {
      const fresh = !all[name];
      const stores = all[name] ??= {};
      const table = (store) => {
        const map = stores[store];
        return {
          get: (key) => later({}, map.get(key)),
          put: (value, key) => later({}, void map.set(key, structuredClone(value))),
          delete: (key) => later({}, void map.delete(key)),
          clear: () => later({}, void map.clear()),
          getAll: () => later({}, [...map.values()]),
          getAllKeys: () => later({}, [...map.keys()]),
        };
      };
      const db = {
        objectStoreNames: { contains: (store) => store in stores },
        createObjectStore: (store) => { stores[store] ??= new Map(); },
        transaction() {
          const tx = { objectStore: table };
          // After the requests of the transaction, as in a browser.
          setImmediate(() => setImmediate(() => tx.oncomplete?.()));
          return tx;
        },
        close() {},
      };
      const request = { result: db, transaction: { abort() { delete all[name]; request.aborted = true; } } };
      setImmediate(() => {
        if (fresh) request.onupgradeneeded?.();
        if (request.aborted) request.onerror?.(); else request.onsuccess?.();
      });
      return request;
    },
  };
}
