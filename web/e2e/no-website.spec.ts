// No spec is a visit to noyce.dev. An installed Noyce checks for an update and downloads the
// public price list when it starts; a daemon the specs start does neither. Its connections to
// the outside go to a proxy here that notes the address and drops them, so nothing leaves this
// computer in this test either.
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, test } from '@playwright/test';
import branding from '../branding.json';
import { startDaemon } from './daemon';

const WEBSITE = `${new URL(branding.baseUrl).host}:443`;

async function proxyThatRefuses(): Promise<{ url: string; asked: string[]; stop(): void }> {
  const asked: string[] = [];
  const server = http.createServer();
  server.on('connect', (request, socket) => { asked.push(request.url ?? ''); socket.destroy(); });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, asked, stop: () => { server.closeAllConnections(); server.close(); } };
}

test('a daemon the specs start asks the website for nothing', async () => {
  const [quiet, told] = [await proxyThatRefuses(), await proxyThatRefuses()];
  const daemon = await startDaemon({ seed: false, noAgents: true, env: { HTTPS_PROXY: quiet.url } });
  // The same daemon with the downloads turned on, which shows that the first would have been seen.
  const asking = await startDaemon({ seed: false, noAgents: true, env: { HTTPS_PROXY: told.url, NOYCE_AUTO_UPDATE: '1' } });
  try {
    await expect.poll(() => told.asked, { timeout: 30_000 }).toContain(WEBSITE);
    // Both ask as they start; the one that may has asked by now.
    await new Promise((resolve) => setTimeout(resolve, 3_000));
    expect(quiet.asked).not.toContain(WEBSITE);
  } finally {
    await Promise.all([daemon.stop(), asking.stop()]);
    quiet.stop();
    told.stop();
  }
});
