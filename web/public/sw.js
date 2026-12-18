// Noyce Progressive Web App Service Worker
// Bump the name whenever cached assets change look (icons, marks, images): activating a new
// worker deletes every older cache, so returning visitors and the phone app see the new ones.
const CACHE_NAME = 'noyce-pwa-v4';
const PRECACHE_ASSETS = [
  '/',
  '/console',
  '/offline.html',
  '/manifest.webmanifest',
  '/noyce-mark.svg',
  '/noyce-mark-small.svg',
  '/icons/noyce-192.png',
  '/icons/noyce-512.png',
  '/fonts/inter-variable.woff2',
  '/fonts/jetbrains-mono.woff2'
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => {
      return cache.addAll(PRECACHE_ASSETS).catch((err) => {
        // Precaching failed for some optional routes during build, fail open
        console.warn('[PWA SW] Pre-cache non-fatal error:', err);
      });
    }).then(() => self.skipWaiting())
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

  // Only handle GET requests from the same origin
  if (request.method !== 'GET' || url.origin !== self.location.origin) {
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
    event.respondWith(
      fetch(request)
        .then((response) => {
          // Sign-in pages carry one-time codes in the URL; never keep them. The console stays
          // cached so it opens offline.
          if (response.status === 200 && !/^\/(auth|api)(\/|$)/.test(url.pathname)) {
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

  const title = data.title || 'Noyce';
  const options = {
    body: data.body || '',
    icon: data.icon || '/icons/noyce-192.png',
    badge: data.badge || '/icons/noyce-192.png',
    tag: data.tag || 'noyce-alert',
    renotify: true,
    data: data.data || { url: '/console' },
    vibrate: [150, 50, 150]
  };

  event.waitUntil(self.registration.showNotification(title, options));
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
