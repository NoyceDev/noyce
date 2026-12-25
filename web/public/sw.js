// Noyce Progressive Web App Service Worker
// Bump the name whenever cached assets change look (icons, marks, images): activating a new
// worker deletes every older cache, so returning visitors and the phone app see the new ones.
const CACHE_NAME = 'noyce-pwa-v5';
const PRECACHE_ASSETS = [
  '/',
  '/offline.html',
  '/manifest.webmanifest',
  '/noyce-mark.svg',
  '/noyce-icon.svg',
  '/icons/noyce-192.png',
  '/icons/noyce-512.png',
  '/fonts/inter-variable.woff2',
  '/fonts/jetbrains-mono.woff2'
];

const CONSOLE = '/console';
/** Where a notification of Jake's opens. */
const JAKE = '/console#/jake';
/** How long opening the console waits for a new page before it shows the one kept here. */
const PATIENCE_MS = 300;

/**
 * Keeps the console's page, once every script and style it names is here too: a kept page then
 * opens whole without a network, also after the site has a newer one.
 */
async function keepConsole(response) {
  if (response.status !== 200 || response.redirected) return;
  const cache = await caches.open(CACHE_NAME);
  const page = await response.clone().text();
  const files = new Set(Array.from(page.matchAll(/static\/(?:chunks|css|media)\/[^"'\\\s)<>]+/g), ([file]) => `/_next/${file}`));
  await Promise.all(Array.from(files, async (file) => (await cache.match(file)) || cache.add(file)));
  await cache.put(CONSOLE, response);
}

/** The newest page when it comes soon, else the kept one. Asked to reload, the person wants the newest. */
async function openConsole(request, fresh) {
  const kept = await caches.match(CONSOLE);
  if (!kept) return fresh;
  const newest = fresh.then((response) => (response.status < 500 ? response : kept), () => kept);
  if (request.cache === 'reload' || request.cache === 'no-cache') return newest;
  return Promise.race([newest, new Promise((resolve) => { setTimeout(() => resolve(kept), PATIENCE_MS); })]);
}

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => {
      return cache.addAll(PRECACHE_ASSETS).catch((err) => {
        // Precaching failed for some optional routes during build, fail open
        console.warn('[PWA SW] Pre-cache non-fatal error:', err);
      });
    }).then(() => fetch(CONSOLE)).then(keepConsole).catch(() => {}).then(() => self.skipWaiting())
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys().then((keys) => {
      return Promise.all(
        keys.map((key) => {
          if (key !== CACHE_NAME) {
            return caches.delete(key);
          }
        })
      );
    }).then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  const url = new URL(request.url);

  // Only GET requests from the same origin, and never what was asked for fresh, such as the list of updates
  if (request.method !== 'GET' || url.origin !== self.location.origin || request.cache === 'no-store') {
    return;
  }

  // Fonts never change under the same name: cache first. Icons, marks and images go through the
  // stale-while-revalidate path below, so a changed file shows on the next visit.
  if (url.pathname.startsWith('/fonts/') || url.pathname.endsWith('.woff2')) {
    event.respondWith(
      caches.match(request).then((cached) => {
        if (cached) return cached;
        return fetch(request).then((response) => {
          if (response.status === 200) {
            const copy = response.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
          }
          return response;
        });
      })
    );
    return;
  }

  // Navigation and pages: network first, fallback to cache, then offline page
  if (request.mode === 'navigate') {
    const page = fetch(request);
    const isConsole = url.pathname === CONSOLE;
    if (isConsole) event.waitUntil(page.then((response) => keepConsole(response.clone())).catch(() => {}));
    event.respondWith(
      (isConsole ? openConsole(request, page) : page)
        .then((response) => {
          // Sign-in pages carry one-time codes in the URL; never keep them.
          if (!isConsole && response.status === 200 && !/^\/(auth|api)(\/|$)/.test(url.pathname)) {
            const copy = response.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
          }
          return response;
        })
        .catch(async () => {
          const cached = await caches.match(request);
          if (cached) return cached;
          const offline = await caches.match('/offline.html');
          return offline || new Response('Offline - Noyce is unavailable without network', {
            status: 503,
            headers: { 'Content-Type': 'text/plain' }
          });
        })
    );
    return;
  }

  // Other GET assets (scripts, styles): stale-while-revalidate
  event.respondWith(
    caches.match(request).then((cached) => {
      const fetchPromise = fetch(request).then((networkResponse) => {
        if (networkResponse.status === 200) {
          const copy = networkResponse.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
        }
        return networkResponse;
      }).catch(() => cached);
      return cached || fetchPromise;
    })
  );
});

const bytes = (hex) => Uint8Array.from(hex.match(/../g), (it) => parseInt(it, 16));

/** Runs `ask` where web/lib/push-key.ts keeps this device's keys, and answers what it read. */
const pushStore = (mode, ask) => new Promise((resolve, reject) => {
  const open = indexedDB.open('noyce-push', 1);
  // Never made here: a page that opens it first would find no place for the key.
  open.onupgradeneeded = () => open.transaction.abort();
  open.onerror = () => reject(open.error);
  open.onsuccess = () => {
    const get = ask(open.result.transaction('key', mode).objectStore('key'));
    get.onsuccess = () => { resolve(get.result); open.result.close(); };
    get.onerror = () => { reject(get.error); open.result.close(); };
  };
});

/**
 * Keeps a notification sealed as it came, for the page to open (web/lib/pushed.ts): one per chat,
 * ten at most. Only while the page says for whom, which is while chats are saved on this device.
 */
async function keep(chat, sealed) {
  if (!(await pushStore('readonly', (store) => store.get('owner')))) return;
  const boxes = (await pushStore('readonly', (store) => store.get('boxes'))) || [];
  const day = Date.now() - 86400000;
  await pushStore('readwrite', (store) => store.put([{ chat, at: Date.now(), sealed }, ...boxes.filter((it) => it.chat !== chat && it.at > day)].slice(0, 10), 'boxes'));
}

/**
 * What the computer wrote, opened with one of this device's keys (web/lib/push-key.ts keeps them).
 * On a device that has Jake's key, what he wrote opens only with its key for him: the other one
 * goes to whatever answers as a computer.
 */
async function opened(data) {
  if (!data.sealed) return data;
  try {
    const about = data.data && data.data.url === JAKE;
    const mine = (about && await pushStore('readonly', (store) => store.get('his'))) || await pushStore('readonly', (store) => store.get('mine'));
    const box = Uint8Array.from(atob(data.sealed), (it) => it.charCodeAt(0));
    const key = await crypto.subtle.importKey('raw', bytes(mine.key), 'AES-GCM', false, ['decrypt']);
    const text = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: box.slice(0, 12), additionalData: new TextEncoder().encode('noyce-push-v1') }, key, box.slice(12));
    const { title, body, chat, message } = JSON.parse(new TextDecoder().decode(text));
    // His conversation is named only by what opened as his.
    if (message && (chat === 'jake') === Boolean(about)) await keep(chat, data.sealed).catch(() => {});
    return { ...data, title, body };
  } catch {
    // The plain sentence still says that there is something.
    return data;
  }
}

/** A console that is open somewhere fetches what is new, so it is there when the person looks. */
async function tellPages(message) {
  for (const client of await self.clients.matchAll({ type: 'window', includeUncontrolled: true })) if (client.url.includes(CONSOLE)) client.postMessage(message);
}

/** Whether the person has it on screen, so a notification would say nothing new. */
async function onScreen(url) {
  // Safari takes the permission away from a page that gets a push and shows nothing.
  const { userAgent = '' } = self.navigator || {};
  if (/iPhone|iPad|Macintosh/.test(userAgent) && !/Chrome|Firefox/.test(userAgent)) return false;
  const pages = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
  const answers = pages.filter((page) => page.visibilityState === 'visible' && page.url.includes(CONSOLE)).map((page) => new Promise((answer) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = ({ data }) => { port1.close(); answer(data === true); };
    setTimeout(() => { port1.close(); answer(false); }, 700);
    page.postMessage({ type: 'noyce:shows', url }, [port2]);
  }));
  return (await Promise.all(answers)).includes(true);
}

// Push notification received
self.addEventListener('push', (event) => {
  let data = { title: 'Noyce Notification', body: 'New agent event or prompt update.', tag: 'noyce-event' };
  try {
    if (event.data) {
      data = event.data.json();
    }
  } catch {
    if (event.data) {
      data.body = event.data.text();
    }
  }

  event.waitUntil(opened(data).then(async (data) => {
    const url = (data.data && data.data.url) || CONSOLE;
    if (await onScreen(url).catch(() => false)) return tellPages({ type: 'noyce:push', url });
    const his = url === JAKE;
    return self.registration.showNotification(data.title || 'Noyce', {
      body: data.body || '',
      icon: his ? '/icons/jake-192.png' : '/icons/noyce-192.png',
      badge: '/icons/noyce-badge.png',
      tag: data.tag || 'noyce-alert',
      renotify: true,
      data: data.data || { url: '/console' },
      vibrate: [150, 50, 150]
    }).then(() => tellPages({ type: 'noyce:push', url }));
  }));
});

// Notification click event
self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const targetUrl = (event.notification.data && event.notification.data.url) ? event.notification.data.url : '/console';

  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then(async (clientList) => {
      for (const client of clientList) {
        if (client.url.includes('/console') && 'focus' in client) {
          client.postMessage({ type: 'noyce:open-notification', url: targetUrl });
          if ('navigate' in client && targetUrl !== '/console') {
            try { await client.navigate(targetUrl); } catch { /* postMessage handles hash route */ }
          }
          return client.focus();
        }
      }
      if (self.clients.openWindow) {
        return self.clients.openWindow(targetUrl);
      }
    })
  );
});
