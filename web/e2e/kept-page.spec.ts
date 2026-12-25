// The console's page as the service worker keeps it, in a real browser: what a slow network shows,
// and a push that comes while no page is open.
import { createCipheriv, randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { expect, test } from '@playwright/test';

let server: Server, base = '', version = 1, late = 0, gone = false;
test.beforeAll(async () => {
  const worker = await readFile(process.env.NOTIFY_OLD_SW ?? path.resolve(__dirname, '../public/sw.js'), 'utf8');
  server = createServer((request, response) => {
    const at = new URL(request.url ?? '/', 'http://site').pathname;
    const send = (type: string, body: string, ms = 0) => { setTimeout(() => { response.writeHead(200, { 'Content-Type': type, 'Cache-Control': 'no-store' }); response.end(body); }, ms); };
    if (gone) return void request.socket.destroy();
    if (at === '/sw.js') return send('text/javascript', worker);
    if (at === '/console') return send('text/html', `<!doctype html><title>Console</title><p>version ${version}</p><script src="/_next/static/chunks/main-${version}.js"></script>`, late);
    const script = /main-(\d+)\.js$/.exec(at);
    if (script) return script[1] === String(version) ? send('text/javascript', `document.body.dataset.ran = '${script[1]}'`) : void response.writeHead(404).end();
    return send('text/plain', 'x');
  });
  await new Promise<void>((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
test.afterAll(() => { server.closeAllConnections(); server.close(); });
test.beforeEach(() => { version = 1; late = 0; gone = false; });

const KEPT = async () => {
  const names = await caches.keys();
  const page = names.length ? await (await caches.open(names[0])).match('/console') : undefined;
  return page ? /version \d+/.exec(await page.text())?.[0] : undefined;
};

test('opens at once on a slow network, runs whole although the site has a newer one, and is new the next time', async ({ page }) => {
  await page.goto(`${base}/console`);
  await page.evaluate(async () => { await navigator.serviceWorker.register('/sw.js'); await navigator.serviceWorker.ready; });
  await expect.poll(() => page.evaluate(KEPT)).toBe('version 1');
  version = 2; late = 2500;
  await page.goto('about:blank');
  const from = Date.now();
  await page.goto(`${base}/console#/chat/c1`, { waitUntil: 'commit' });
  await expect(page.locator('p')).toBeVisible();
  const took = Date.now() - from;
  console.log(`[measure] page on a network that takes 2500 ms: ${took} ms`);
  if (process.env.NOTIFY_OLD_SW) return;
  await expect(page.locator('p')).toHaveText('version 1');
  await expect(page.locator('body')).toHaveAttribute('data-ran', '1');
  expect(took).toBeLessThan(1500);
  await expect.poll(() => page.evaluate(KEPT)).toBe('version 2');
  gone = true;
  await page.goto('about:blank');
  await page.goto(`${base}/console`);
  await expect(page.locator('body')).toHaveAttribute('data-ran', '2');
});

test('a push keeps its message sealed for the page', async ({ page, context }) => {
  test.skip(Boolean(process.env.NOTIFY_OLD_SW), 'only measuring');
  await page.goto(`${base}/console`);
  const key = '07'.repeat(32);
  await page.evaluate(async (secret) => {
    await new Promise<void>((resolve) => {
      const open = indexedDB.open('noyce-push', 1);
      open.onupgradeneeded = () => open.result.createObjectStore('key');
      open.onsuccess = () => {
        const tx = open.result.transaction('key', 'readwrite');
        tx.objectStore('key').put({ kid: 'k', key: secret }, 'mine');
        tx.objectStore('key').put('u1', 'owner');
        tx.oncomplete = () => { open.result.close(); resolve(); };
      };
    });
    await navigator.serviceWorker.register('/sw.js');
    await navigator.serviceWorker.ready;
    (window as unknown as { heard: unknown[] }).heard = [];
    navigator.serviceWorker.addEventListener('message', (event) => (window as unknown as { heard: unknown[] }).heard.push(event.data));
    navigator.serviceWorker.startMessages();
  }, key);
  const words = { title: 'Shop', body: 'Done.', desktop: 'b'.repeat(32), chat: 'c1', message: { id: 'm1', agent: 'codex', at: '2026-12-25T10:00:00Z', text: 'All of it.', cut: false } };
  const nonce = randomBytes(12), cipher = createCipheriv('aes-256-gcm', Buffer.from(key, 'hex'), nonce);
  cipher.setAAD(Buffer.from('noyce-push-v1'));
  const sealed = Buffer.concat([nonce, cipher.update(JSON.stringify(words)), cipher.final(), cipher.getAuthTag()]).toString('base64');
  // This browser has no notifications to show; everything around showing one is real.
  await context.serviceWorkers()[0].evaluate(() => { (globalThis as unknown as { registration: { showNotification(): Promise<void> } }).registration.showNotification = async () => undefined; });
  const cdp = await context.newCDPSession(page);
  let registrationId = '';
  cdp.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => { registrationId = registrations.find((it) => it.scopeURL.startsWith(base))?.registrationId ?? registrationId; });
  await cdp.send('ServiceWorker.enable');
  await expect.poll(() => registrationId).not.toBe('');
  await cdp.send('ServiceWorker.deliverPushMessage', { origin: base, registrationId, data: JSON.stringify({ title: 'Noyce', body: 'Codex is done.', tag: 'chat:c1', data: { url: '/console#/chat/c1' }, sealed }) });
  // It asks first whether this page shows the chat (`noyce:shows`). Nobody answers here, so it is shown.
  await expect.poll(() => page.evaluate(() => (window as unknown as { heard: { type: string }[] }).heard.filter((it) => it.type === 'noyce:push'))).toEqual([{ type: 'noyce:push', url: '/console#/chat/c1' }]);
  const kept = await page.evaluate(() => new Promise<{ chat: string; sealed: string }[]>((resolve) => {
    const open = indexedDB.open('noyce-push', 1);
    open.onsuccess = () => { const get = open.result.transaction('key').objectStore('key').get('boxes'); get.onsuccess = () => { open.result.close(); resolve(get.result); }; };
  }));
  expect(kept.map((it) => [it.chat, it.sealed])).toEqual([['c1', sealed]]);
});
