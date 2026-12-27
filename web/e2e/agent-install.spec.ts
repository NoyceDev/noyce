import { chmod, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { expect, test } from './fixtures';
import { type Daemon, startDaemon } from './daemon';

// Installing an agent from the app: the exact command is shown and asked about, runs in a terminal
// the person sees, and the agent is there afterwards without a restart.

const APP_JS = process.env.NOYCE_E2E_APP_JS || path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');
const COMMAND = 'npm install -g @openai/codex';

let daemon: Daemon | undefined;
let bin = '';
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});
test.afterEach(async () => {
  await daemon?.stop();
  daemon = undefined;
  if (bin) await rm(bin, { recursive: true, force: true });
  bin = '';
});

/** A daemon with no agent, and an `npm` that only writes down what it was asked and makes a `codex`. */
async function withFakeNpm() {
  bin = await mkdtemp(path.join(tmpdir(), 'noyce-e2e-npm-'));
  const npm = path.join(bin, 'npm');
  await writeFile(npm, `#!/bin/sh\necho "fake npm got: $*"\nprintf '#!/bin/sh\\necho 1.0.0\\n' > '${bin}/codex'\n/bin/chmod 755 '${bin}/codex'\n`);
  await chmod(npm, 0o755);
  daemon = await startDaemon({
    noAgents: true,
    binFirst: bin,
    // The terminal's shell finds this npm only, and a real one could not download anything.
    seedWith: (home) => writeFile(path.join(home, '.bashrc'), `PATH='${bin}'\n`),
    env: { SHELL: '/bin/bash', npm_config_offline: 'true' },
  });
}

for (const [width, height] of [[1280, 800], [320, 640]] as const) {
  test(`Install asks with the exact command, runs it in a terminal and finds the agent at ${width} px`, async ({ page }) => {
    test.skip(process.platform === 'win32', 'stand-in npm is a shell script');
    await withFakeNpm();
    await page.setViewportSize({ width, height });
    const sent: string[] = [];
    page.on('request', (r) => { if (r.url().includes('/api/v1/command')) sent.push(r.postDataJSON()?.type); });
    await page.goto(daemon!.consoleUrl);
    // A phone opens on Home.
    if (width < 760) await page.getByRole('button', { name: 'New chat', exact: true }).click();
    const card = page.getByRole('region', { name: 'Set up an agent' });
    const install = card.getByRole('button', { name: /^Install .*Codex$/ });
    await expect(install).toBeVisible({ timeout: 30000 });
    await install.click();
    const ask = page.getByRole('dialog', { name: /^Install .*Codex\?$/ }).or(page.getByRole('alertdialog', { name: /^Install .*Codex\?$/ }));
    await expect(ask).toContainText(COMMAND);
    await expect(ask).toContainText('Noyce does not ask for administrator rights.');
    await ask.getByRole('button', { name: 'Cancel' }).click();
    await expect(ask).toHaveCount(0);
    expect(sent).not.toContain('agent_terminal');

    await install.click();
    await ask.getByRole('button', { name: 'Install', exact: true }).click();
    const terminal = page.getByRole('dialog', { name: /^Install .*Codex$/ });
    await expect(terminal).toBeVisible({ timeout: 15000 });
    await expect(terminal).toContainText('fake npm got: install -g @openai/codex', { timeout: 15000 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    // The message box comes back by itself once the agent is there.
    await expect(page.locator('#composer-input')).toBeVisible({ timeout: 30000 });
    await terminal.getByRole('button', { name: 'Done' }).click();
    await expect(terminal).toHaveCount(0);
    await expect.poll(() => sent).toContain('agent_terminal_close');
    await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Codex');
  });
}

test('only a command Noyce knows for that agent is run', async () => {
  await withFakeNpm();
  const send = async (body: object) => (await fetch(`${daemon!.base}/api/v1/command`, {
    method: 'POST', headers: { Authorization: `Bearer ${daemon!.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body),
  })).json();
  const reply = await send({ type: 'agent_terminal', agent: 'codex', command: `${COMMAND}; echo more` });
  expect(reply.type).toBe('error');
  expect(reply.message).toContain('has changed since it was shown');
});
