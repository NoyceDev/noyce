import { expect, test } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { homedir } from 'node:os';
import path from 'node:path';
import { startDaemon } from './daemon';

const require = createRequire(__filename);

function hostPlaywrightBrowsersPath(): string {
  const configured = process.env.PLAYWRIGHT_BROWSERS_PATH?.trim();
  if (configured) return configured;
  if (process.platform === 'win32') {
    return path.join(process.env.LOCALAPPDATA || path.join(homedir(), 'AppData', 'Local'), 'ms-playwright');
  }
  if (process.platform === 'darwin') {
    return path.join(homedir(), 'Library', 'Caches', 'ms-playwright');
  }
  return path.join(process.env.XDG_CACHE_HOME || path.join(homedir(), '.cache'), 'ms-playwright');
}

function playwrightModuleEntry(): string {
  try {
    return require.resolve('playwright');
  } catch {
    return require.resolve('playwright-core');
  }
}

test('headless Playwright browser executes all 12 actions and isolates profile cookies', async () => {
  test.setTimeout(90_000);

  const server = createServer((req, res) => {
    const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
    if (reqUrl.pathname === '/api/fail') {
      res.writeHead(500, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'simulated-500' }));
      return;
    }
    if (reqUrl.pathname === '/set-cookie') {
      const val = reqUrl.searchParams.get('val') || '';
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Set-Cookie': `session_val=${val}; Path=/; SameSite=Lax`,
      });
      res.end(`<!doctype html><html><title>Set Cookie</title><body><p id="cookie-status">set:${val}</p></body></html>`);
      return;
    }
    if (reqUrl.pathname === '/read-cookie') {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html><html><title>Read Cookie</title><body><p id="cookie-read">cookie:${req.headers.cookie || 'none'}</p></body></html>`);
      return;
    }
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    res.end(`<!doctype html>
<html>
<head><title>Headless Test App</title></head>
<body>
  <main>
    <h1>Headless Fixture</h1>
    <label for="name-input">Full name</label>
    <input id="name-input" type="text" aria-label="Full name" />
    <label for="pw-input">Passphrase</label>
    <input id="pw-input" type="password" aria-label="Passphrase" />
    <label for="cc-input">Card number</label>
    <input id="cc-input" type="text" autocomplete="cc-number" aria-label="Card number" />
    <label for="role-select">Role</label>
    <select id="role-select" aria-label="Role">
      <option value="eng">Engineer</option>
      <option value="ops">Operations</option>
    </select>
    <button id="go-btn" type="button">Submit Form</button>
    <div id="status">idle</div>
    <div id="key-status">no-key</div>
  </main>
  <div style="height: 2200px">spacer</div>
  <script>
    const input = document.getElementById('name-input');
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        document.getElementById('key-status').textContent = 'enter-pressed:' + input.value;
      }
    });
    document.getElementById('go-btn').addEventListener('click', () => {
      console.error('boom-console-err');
      fetch('/api/fail?token=secret123').catch(() => undefined);
      setTimeout(() => {
        const el = document.createElement('p');
        el.id = 'submitted-banner';
        el.textContent = 'Saved ' + input.value + ' / ' + document.getElementById('role-select').value;
        document.getElementById('status').replaceWith(el);
      }, 150);
    });
  </script>
</body>
</html>`);
  });

  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const address = server.address() as { port: number };
  const fixtureBase = `http://127.0.0.1:${address.port}`;

  const daemon = await startDaemon({
    seed: false,
    env: {
      PLAYWRIGHT_BROWSERS_PATH: hostPlaywrightBrowsersPath(),
      NOYCE_PLAYWRIGHT_MODULE: playwrightModuleEntry(),
    },
  });

  try {
    const cmd = async (payload: Record<string, unknown>) => {
      const res = await fetch(`${daemon.base}/api/v1/command`, {
        method: 'POST',
        headers: {
          Authorization: `Bearer ${daemon.token}`,
          'Content-Type': 'application/json',
        },
        body: JSON.stringify(payload),
      });
      expect(res.ok).toBe(true);
      return await res.json() as { type: string; message?: string; result?: Record<string, any> };
    };

    // Create a second profile ("work").
    const profRes = await fetch(`${daemon.base}/api/v1/profiles`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${daemon.token}`,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({ name: 'Work' }),
    });
    expect(profRes.ok).toBe(true);
    const profJson = await profRes.json() as { profile: { id: string } };
    expect(profJson.profile.id).toBe('work');

    // Unknown explicit profile fails closed.
    const unknownProf = await cmd({
      type: 'browser_agent',
      action: 'list',
      session_id: 'no-such-pane',
      profile_id: 'missing-profile',
      headless: true,
    });
    expect(unknownProf.type).toBe('error');
    expect(unknownProf.message).toContain('missing-profile');

    // 1. open & list
    const opened = await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'agent-session',
      profile_id: 'default',
      url: `${fixtureBase}/`,
      headless: true,
    });
    expect(opened.type).toBe('browser_agent');
    const tabId = opened.result?.tab_id as string;
    expect(tabId).toBeTruthy();

    const listed = await cmd({
      type: 'browser_agent',
      action: 'list',
      session_id: 'agent-session',
      profile_id: 'default',
      headless: true,
    });
    expect(listed.result?.active).toBe(tabId);
    expect(listed.result?.tabs).toHaveLength(1);

    // 2. snapshot
    const snap = await cmd({
      type: 'browser_agent',
      action: 'snapshot',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      headless: true,
    });
    const elements = snap.result?.page_content?.elements as Array<Record<string, unknown>>;
    expect(Array.isArray(elements)).toBe(true);
    expect(elements.some((el) => el.name === 'Submit Form')).toBe(true);
    expect(snap.result?.notice).toContain('page_content');

    // 3. type (normal, password masked, sensitive card refused)
    const typedName = await cmd({
      type: 'browser_agent',
      action: 'type',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#name-input',
      text: 'Ada Lovelace',
      headless: true,
    });
    expect(typedName.type).toBe('browser_agent');
    expect(typedName.result?.typed_characters).toBe(12);

    // 4. press Enter while focused on #name-input
    const pressed = await cmd({
      type: 'browser_agent',
      action: 'press',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      key: 'Enter',
      headless: true,
    });
    expect(pressed.result?.pressed).toBe('Enter');

    const typedPw = await cmd({
      type: 'browser_agent',
      action: 'type',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#pw-input',
      text: 'super-secret-pw',
      headless: true,
    });
    expect(typedPw.type).toBe('browser_agent');
    expect(typedPw.result?.secret).toBe(true);
    expect(JSON.stringify(typedPw)).not.toContain('super-secret-pw');

    const refusedCc = await cmd({
      type: 'browser_agent',
      action: 'type',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#cc-input',
      text: '4111',
      headless: true,
    });
    expect(refusedCc.type).toBe('error');
    expect(refusedCc.message).toContain('payment, bank or verification-code');

    // 5. select, click, wait, scroll
    const selected = await cmd({
      type: 'browser_agent',
      action: 'select',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#role-select',
      value: 'ops',
      headless: true,
    });
    expect(selected.result?.selected).toBe('Operations');

    const clicked = await cmd({
      type: 'browser_agent',
      action: 'click',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#go-btn',
      headless: true,
    });
    expect(clicked.type).toBe('browser_agent');
    expect(clicked.result?.clicked?.tag).toBe('button');

    const waited = await cmd({
      type: 'browser_agent',
      action: 'wait',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      selector: '#submitted-banner',
      timeout_ms: 5000,
      headless: true,
    });
    expect(waited.result?.found).toBe(true);

    const scrolled = await cmd({
      type: 'browser_agent',
      action: 'scroll',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      direction: 'down',
      headless: true,
    });
    expect(scrolled.result?.scroll_y).toBeGreaterThan(0);

    // 6. text
    const readText = await cmd({
      type: 'browser_agent',
      action: 'text',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      headless: true,
    });
    expect(readText.result?.page_content?.text).toContain('Saved Ada Lovelace / ops');
    expect(readText.result?.page_content?.text).toContain('enter-pressed:Ada Lovelace');

    // 7. screenshot saved under <home>/proof/browser with PNG magic bytes
    const shot = await cmd({
      type: 'browser_agent',
      action: 'screenshot',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      headless: true,
    });
    const shotPath = shot.result?.path as string;
    expect(shotPath).toContain(path.join('proof', 'browser'));
    const bytes = await readFile(shotPath);
    expect([...bytes.subarray(0, 8)]).toEqual([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

    // 8. console captures JS console.error + failed fetch HTTP 500 and strips query tokens
    const consoleRes = await cmd({
      type: 'browser_agent',
      action: 'console',
      session_id: 'agent-session',
      profile_id: 'default',
      tab_id: tabId,
      headless: true,
    });
    const messages = consoleRes.result?.page_content?.messages as Array<{ kind: string; message: string; source?: string }>;
    expect(messages.some((m) => m.kind === 'console' && m.message.includes('boom-console-err'))).toBe(true);
    const netErr = messages.find((m) => m.kind === 'network' && m.message.includes('HTTP 500'));
    expect(netErr).toBeDefined();
    expect(netErr?.source).toBe(`${fixtureBase}/api/fail`);
    expect(JSON.stringify(consoleRes)).not.toContain('secret123');

    // 9. Profile cookie isolation: default vs work
    await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'cookie-default',
      profile_id: 'default',
      url: `${fixtureBase}/set-cookie?val=alpha`,
      headless: true,
    });
    const defaultReadTab = await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'cookie-default',
      profile_id: 'default',
      url: `${fixtureBase}/read-cookie`,
      headless: true,
    });
    const defaultCookieText = await cmd({
      type: 'browser_agent',
      action: 'text',
      session_id: 'cookie-default',
      profile_id: 'default',
      tab_id: defaultReadTab.result?.tab_id,
      headless: true,
    });
    expect(defaultCookieText.result?.page_content?.text).toContain('cookie:session_val=alpha');

    // Work profile must not see Default's cookie.
    const workReadBefore = await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'cookie-work',
      profile_id: 'work',
      url: `${fixtureBase}/read-cookie`,
      headless: true,
    });
    const workTextBefore = await cmd({
      type: 'browser_agent',
      action: 'text',
      session_id: 'cookie-work',
      profile_id: 'work',
      tab_id: workReadBefore.result?.tab_id,
      headless: true,
    });
    expect(workTextBefore.result?.page_content?.text).toContain('cookie:none');

    // Work sets its own cookie; Default remains isolated.
    await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'cookie-work',
      profile_id: 'work',
      url: `${fixtureBase}/set-cookie?val=beta`,
      headless: true,
    });
    const defaultVerifyTab = await cmd({
      type: 'browser_agent',
      action: 'open',
      session_id: 'cookie-default',
      profile_id: 'default',
      url: `${fixtureBase}/read-cookie`,
      headless: true,
    });
    const defaultVerifyText = await cmd({
      type: 'browser_agent',
      action: 'text',
      session_id: 'cookie-default',
      profile_id: 'default',
      tab_id: defaultVerifyTab.result?.tab_id,
      headless: true,
    });
    expect(defaultVerifyText.result?.page_content?.text).toContain('cookie:session_val=alpha');
    expect(defaultVerifyText.result?.page_content?.text).not.toContain('beta');
  } finally {
    await daemon.stop();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }
});
