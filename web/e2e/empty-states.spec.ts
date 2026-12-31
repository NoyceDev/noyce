// Every place that can hold nothing says so: what will be here, and what to do next when there is
// something to do. An empty home is walked at desktop and phone size, then one chat with nothing in it.
// EMPTY_SHOTS=<folder> saves a picture of each place.
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { DatabaseSync } from 'node:sqlite';
import type { Locator, Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, expect, setTheme, test as base } from './fixtures';

const SIZES = { desktop: { width: 1440, height: 900 }, phone: { width: 390, height: 844 } } as const;
type Size = keyof typeof SIZES;
const sizes = Object.keys(SIZES) as Size[];

const test = base.extend({
  page: async ({ page }, use) => {
    await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
    await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
    await use(page);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  },
});

const command = (daemon: Daemon, body: Record<string, unknown>) => fetch(`${daemon.base}/api/v1/command`, {
  method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body),
});

/** Answers some commands in place of the daemon; `null` lets it answer itself. */
async function answer(page: Page, reply: (body: Record<string, unknown>) => unknown) {
  await page.route('**/api/v1/command', (route) => {
    const json = reply(route.request().postDataJSON() as Record<string, unknown>);
    return json ? route.fulfill({ json }) : route.fallback();
  });
}

async function shot(page: Page, size: Size, name: string) {
  if (process.env.EMPTY_SHOTS) await page.screenshot({ path: path.join(process.env.EMPTY_SHOTS, `${name.replaceAll(/[^a-z]+/gi, '-').toLowerCase()}-${size}.png`), animations: 'disabled' });
}

async function start(page: Page, daemon: Daemon, size: Size, hash: string) {
  await page.setViewportSize(SIZES[size]);
  await page.goto(`${daemon.consoleUrl}${hash}`);
  await expect(page.locator('.app')).toBeVisible();
}

interface Place { name: string; says: RegExp; open: (page: Page, size: Size) => Promise<Locator>; hash?: string; only?: Size }

/** Opens each place, takes its picture and checks that it says `says` in the shared form. */
async function walk(page: Page, daemon: () => Daemon, size: Size, places: Place[]) {
  for (const place of places) {
    if (place.only && place.only !== size) continue;
    await test.step(place.name, async () => {
      // Each place opens on its own: the panes of the last one are not remembered.
      if (page.url() !== 'about:blank') await page.evaluate(() => localStorage.clear());
      await page.goto('about:blank');
      await start(page, daemon(), size, place.hash ?? '');
      const area = await place.open(page, size);
      const empty = area.locator('.empty-state').filter({ hasText: place.says });
      // The first look for devices can take a while on a busy computer.
      await expect.soft(empty.first(), `${place.name} (${size}) says nothing`).toBeVisible({ timeout: 20_000 });
      await shot(page, size, place.name);
      // Nothing is cut off or pushes the page sideways.
      expect.soft(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${place.name} (${size}) scrolls sideways`).toBeLessThanOrEqual(0);
    });
  }
}

const main = (page: Page) => page.getByRole('main');
const settings = (section: string) => async (page: Page) => {
  await page.getByRole('button', { name: 'Settings', exact: true }).last().click();
  await page.getByRole('dialog').getByRole('button', { name: section, exact: true }).click();
  return page.getByRole('dialog');
};

const HOME: Place[] = [
  { name: 'Chats', says: /No chats yet/, open: async (page, size) => {
    if (size === 'phone') await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
    return page.getByRole('navigation', { name: 'Projects and chats' });
  } },
  { name: 'Insights', hash: '#/insights', says: /No usage yet/, open: async (page) => main(page) },
  { name: 'Running', hash: '#/running', says: /Nothing is running/, open: async (page) => main(page) },
  { name: 'Tasks', hash: '#/tasks', says: /No projects yet/, open: async (page) => main(page) },
  { name: 'Scheduled tasks', hash: '#/automations', says: /No scheduled tasks yet/, open: async (page) => main(page) },
  { name: 'Automation runs', hash: '#/automations', says: /No runs yet/, open: async (page) => { await page.getByRole('tab', { name: 'Runs' }).click(); return main(page); } },
  { name: 'Bots', hash: '#/automations', says: /No bots yet/, open: async (page) => { await page.getByRole('tab', { name: 'Bots' }).click(); return main(page); } },
  { name: 'Activity', says: /No new activity/, open: async (page) => { await page.getByTestId('activity-toggle').click(); return page.getByTestId('activity-pane'); } },
  { name: 'Search', says: /Nothing matches/, open: async (page) => {
    await page.keyboard.press('Control+K');
    await page.getByRole('dialog').getByRole('textbox').fill('zzzz-nothing');
    return page.getByRole('dialog');
  } },
  { name: 'Message search', says: /No messages match/, open: async (page) => {
    await page.keyboard.press('Control+K');
    await page.getByRole('dialog').getByRole('tab', { name: 'Messages' }).click();
    await page.getByRole('dialog').getByRole('textbox').fill('zzzz-nothing');
    return page.getByRole('dialog');
  } },
  { name: 'Settings search', says: /No settings match/, open: async (page) => {
    await page.getByRole('button', { name: 'Settings', exact: true }).last().click();
    await page.getByRole('dialog').getByRole('searchbox').fill('zzzz-nothing');
    return page.getByRole('dialog');
  } },
  { name: 'MCP servers', says: /No servers yet/, open: settings('MCP servers') },
  { name: 'Plugins', says: /No plugins yet/, open: settings('Plugins') },
  { name: 'Browser', hash: '#/browser', says: /No project previews/, open: async (page) => main(page) },
];

for (const size of sizes) {
  base.describe(`an empty home, ${size}`, () => {
    let daemon: Daemon;
    test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true, seed: false }); });
    test.afterAll(async () => { await daemon.stop(); });

    test('every main screen says what will be there', async ({ page }) => {
      test.setTimeout(180_000);
      await walk(page, () => daemon, size, HOME);
    });
  });
}

base.describe('the main screens with nothing in them', () => {
  let daemon: Daemon;
  test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true, seed: false }); });
  test.afterAll(async () => { await daemon.stop(); });

  for (const place of HOME.filter((it) => it.hash)) {
    test(`${place.name}: every look, 320 px at twice the text size, and a very wide window`, async ({ page }) => {
      await start(page, daemon, 'desktop', place.hash!);
      const empty = (await place.open(page, 'desktop')).locator('.empty-state').filter({ hasText: place.says }).first();
      await expect(empty).toBeVisible({ timeout: 20_000 });
      for (const theme of ['dark', 'light', 'hc']) {
        await setTheme(page, theme);
        const found = await new AxeBuilder({ page }).include('.empty-state').analyze();
        expect(found.violations.map((v) => `${theme} ${v.id}`)).toEqual([]);
      }
      await page.setViewportSize({ width: 2560, height: 1200 });
      await expect(empty).toBeInViewport({ ratio: 1 });
      await page.setViewportSize({ width: 320, height: 700 });
      await page.evaluate(() => document.documentElement.style.setProperty('--text-scale', '2'));
      await expect(empty).toBeVisible();
      const cut = await empty.evaluate((el) => [el, ...el.querySelectorAll('*')].filter((it) => { const box = it.getBoundingClientRect(); return box.left < 0 || box.right > window.innerWidth + 1; }).length);
      expect(cut).toBe(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
    });
  }
});

const paneButton = async (page: Page, size: Size, name: RegExp) => {
  if (size === 'phone') await page.getByRole('button', { name: 'Show overview' }).click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name }).first().click();
};
const section = (name: RegExp) => async (page: Page, size: Size) => {
  if (size === 'phone') await page.getByRole('button', { name: 'Show overview' }).click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  const row = overview.getByRole('button', { name }).first();
  if (await row.getAttribute('aria-expanded') === 'false') await row.click();
  return overview;
};
const CHAT = '#/chat/codex:one';
const PANES: Place[] = [
  { name: 'Chat', hash: CHAT, says: /No messages yet/, open: async (page) => page.getByRole('region', { name: 'Conversation' }) },
  { name: 'Git', hash: CHAT, says: /No stashes/, open: async (page) => {
    await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
    return page.locator('[data-pane="git"]');
  } },
  { name: 'Agent graph', hash: CHAT, says: /No chats are active/, open: async (page) => {
    await answer(page, (body) => body.type === 'agent_graph' ? { type: 'agent_graph', revision: 'r0', nodes: [], edges: [] } : null);
    await page.keyboard.press('Control+Shift+P');
    await page.getByPlaceholder(/Type a command/i).fill('Agent graph: all');
    await page.keyboard.press('Enter');
    return page.locator('[data-pane^="graph:"]');
  } },
  { name: 'Workers', hash: CHAT, says: /No workers in this chat/, open: async (page, size) => { await paneButton(page, size, /^Workers/); return page.locator('[data-pane="workers"]'); } },
  { name: 'Device', hash: CHAT, says: /No device connected/, open: async (page, size) => { await paneButton(page, size, /^Device\b/); return page.locator('[data-pane="device"]'); } },
  { name: 'Overview files', hash: CHAT, says: /This folder is empty/, open: section(/^Files/) },
  { name: 'Overview sources', hash: CHAT, says: /No sources yet/, open: section(/^Sources/) },
  { name: 'Overview changes', hash: CHAT, says: /No uncommitted changes/, open: section(/^Changes/) },
  { name: 'Spotify', hash: CHAT, says: /Your library is empty/, open: async (page) => {
    await page.keyboard.press('Control+Shift+P');
    await page.getByPlaceholder(/Type a command/i).fill('Spotify: Open');
    await page.getByText('Spotify: Open library and player').click();
    return page.locator('[data-pane="spotify"]');
  } },
];

base.describe('a chat with nothing in it', () => {
  let daemon: Daemon;
  let folder = '';
  test.beforeAll(async () => {
    // Chats in the temp folder are hidden, so the project is not there.
    const results = path.resolve(__dirname, '../test-results');
    await mkdir(results, { recursive: true });
    folder = await mkdtemp(path.join(results, 'empty-'));
    execFileSync('git', ['init', '-q', '-b', 'main', folder]);
    daemon = await startDaemon({ seed: false });
    const db = new DatabaseSync(path.join(daemon.home, 'state.db'));
    db.exec('PRAGMA busy_timeout = 10000');
    // An hour ago: a chat that was just used counts as running and shows Working.
    const now = new Date(Date.now() - 3_600_000).toISOString();
    db.prepare("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('demo', 'demo', ?, 'shop')").run(folder);
    db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES ('codex:one', 'codex', 'cli', 'demo', 'Check the plan', 'idle', ?, ?)").run(now, now);
    db.close();
  });
  test.afterAll(async () => { await daemon.stop(); await rm(folder, { recursive: true, force: true }); });

  for (const size of sizes) {
    test(`every pane says what will be there, ${size}`, async ({ page }) => {
      test.setTimeout(120_000);
      await answer(page, (body) => body.type === 'spotify' ? { type: 'spotify', connected: true, playback: null, devices: [], playlists: [], items: [], queue: [], tracks: [] } : null);
      await walk(page, () => daemon, size, PANES);
    });
  }
});

base.describe('Jake after the chat is cleared', () => {
  let daemon: Daemon;
  test.beforeAll(async () => {
    daemon = await startDaemon({ noAgents: true, seed: false });
    await command(daemon, { type: 'jake', op: 'meet', on: false });
    await command(daemon, { type: 'jake', op: 'clear', keep_important: false });
  });
  test.afterAll(async () => { await daemon.stop(); });

  for (const size of sizes) {
    test(`he is there with something to ask, ${size}`, async ({ page }) => {
      await start(page, daemon, size, '#/jake');
      const thread = page.getByRole('log', { name: 'Messages' });
      const welcome = thread.locator('.jake-welcome');
      await shot(page, size, 'Jake cleared');
      await expect(welcome).toBeVisible();
      await expect(welcome.locator('svg').first()).toBeVisible();
      await expect(welcome.getByText('What should Jake do next?')).toBeVisible();
      // His whole face shows, above the words and in the middle of them.
      const [face, icon, title] = await Promise.all(['.jake-face', '.state-icon', '.empty-title'].map(async (it) => (await welcome.locator(it).boundingBox())!));
      expect(face.y + face.height).toBeLessThanOrEqual(title.y);
      expect(Math.abs(face.x + face.width / 2 - (title.x + title.width / 2))).toBeLessThan(2);
      expect(icon.width).toBeGreaterThanOrEqual(face.width);
      const tries = welcome.getByRole('button');
      await expect(tries).toHaveCount(4);
      // He has said nothing, so nothing looks like a message of his.
      await expect(thread.locator('.jake-bubble')).toHaveCount(0);
      await expect(thread.locator('time')).toHaveCount(0);
      // One group in the middle of the room it has, not a row at the bottom of a black screen.
      const [room, group] = [(await thread.boundingBox())!, (await welcome.boundingBox())!];
      const above = group.y - room.y;
      const write = (await page.locator('.jake-write').boundingBox())!;
      const below = write.y - (group.y + group.height);
      expect(above).toBeGreaterThan(0);
      expect(below).toBeGreaterThan(0);
      expect(Math.abs(above - below)).toBeLessThan(room.height * 0.2);
      for (const theme of ['dark', 'light', 'hc']) {
        await setTheme(page, theme);
        const found = await new AxeBuilder({ page }).include('.jake-welcome').analyze();
        expect(found.violations.map((v) => `${theme} ${v.id}`)).toEqual([]);
      }
    });
  }

  test('it fits 320 px with text at twice the size, and by keyboard', async ({ page }) => {
    await start(page, daemon, 'phone', '#/jake');
    await page.setViewportSize({ width: 320, height: 700 });
    await page.evaluate(() => document.documentElement.style.setProperty('--text-scale', '2'));
    const welcome = page.locator('.jake-welcome');
    await expect(welcome).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
    const last = welcome.getByRole('button').last();
    await last.focus();
    await expect(last).toBeInViewport({ ratio: 1 });
  });

  test('a message of his puts the welcome away', async ({ page }) => {
    let seen = false;
    await answer(page, (body) => body.type === 'jake' && body.op === 'thread' && seen
      ? { type: 'jake', messages: [{ id: 'x', text: 'The build is green.', at: new Date().toISOString(), mine: false, about: null, task_id: null, error: null, reply_to: null, reactions: [], starred: false }], typing: false, doing: null, earlier: false } : null);
    await start(page, daemon, 'desktop', '#/jake');
    await expect(page.locator('.jake-welcome')).toBeVisible();
    seen = true;
    await page.reload();
    await expect(page.getByText('The build is green.')).toBeVisible();
    await expect(page.locator('.jake-welcome')).toHaveCount(0);
  });

  test('a search that fails does not say nothing was found', async ({ page }) => {
    await answer(page, (body) => body.type === 'jake' && body.op === 'search' ? { type: 'error', message: 'The history is locked.' } : null);
    await start(page, daemon, 'desktop', '#/jake');
    await page.getByRole('button', { name: 'Search messages' }).click();
    const find = page.locator('.jake-find');
    await find.getByRole('searchbox').fill('plumber');
    await expect(find.getByRole('alert')).toContainText('The history is locked.');
    await expect(find.getByText('Nothing found')).toHaveCount(0);
  });
});

base.describe('a read that failed is not an empty place', () => {
  let daemon: Daemon;
  test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true, seed: false }); });
  test.afterAll(async () => { await daemon.stop(); });

  test('chats', async ({ page }) => {
    let broken = true;
    await page.route(/\/api\/v1\/sessions(\?.*)?$/, (route) => broken ? route.fulfill({ status: 500, json: { error: 'The database is locked.' } }) : route.fallback());
    await start(page, daemon, 'desktop', '');
    const list = page.getByRole('navigation', { name: 'Projects and chats' });
    await expect(list.getByRole('alert')).toBeVisible();
    await expect(list.getByText(/No chats yet/)).toHaveCount(0);
    broken = false;
    await list.getByRole('button', { name: 'Retry' }).click();
    await expect(list.getByText(/No chats yet/)).toBeVisible();
    await expect(list.getByRole('alert')).toHaveCount(0);
  });

  test('Running', async ({ page }) => {
    await answer(page, (body) => body.type === 'running' ? { type: 'error', message: 'Running status unavailable.' } : null);
    await start(page, daemon, 'desktop', '#/running');
    await expect(main(page).getByRole('alert')).toContainText('Running status unavailable.');
    await expect(main(page).getByText(/Nothing is running/)).toHaveCount(0);
  });

  test('project previews on the browser start page', async ({ page }) => {
    await answer(page, (body) => body.type === 'local_ports' ? { type: 'error', message: 'The ports could not be read.' } : null);
    await start(page, daemon, 'desktop', '#/browser');
    await expect(main(page).getByText(/Could not load the project previews/)).toBeVisible();
    await expect(main(page).getByText(/No project previews/)).toHaveCount(0);
  });

  test('projects in Tasks', async ({ page }) => {
    await page.route(/\/api\/v1\/projects(\?.*)?$/, (route) => route.fulfill({ status: 500, json: { error: 'The database is locked.' } }));
    await start(page, daemon, 'desktop', '#/tasks');
    await expect(main(page).getByRole('alert')).toContainText('Could not load your projects');
    await expect(main(page).locator('.empty-state')).toHaveCount(0);
  });

  for (const [message, says] of [['This session has no worktree.', /worktree is gone/], ['The disk did not answer.', /Could not load the changes: The disk did not answer/]] as const) {
    test(`a run's worktree: ${message}`, async ({ page }) => {
      const at = new Date().toISOString();
      await answer(page, (body) => body.type === 'automation_runs_list' ? { type: 'automation_runs_list', runs: [{ id: 'r1', name: 'Nightly', agent: 'codex', source: 'job', event_key: 'now:1', status: 'completed', launched: true, session_id: 'codex:one', created_at: at, started_at: at, finished_at: at }] }
        : body.type === 'worktree_status' ? { type: 'error', message }
          : body.type === 'session_changes' ? { type: 'session_changes', diff: '' } : null);
      await start(page, daemon, 'desktop', '#/automations');
      await page.getByRole('tab', { name: 'Runs' }).click();
      await page.getByRole('button', { name: 'Review changes' }).click();
      await expect(main(page).getByText(says)).toBeVisible();
      // Nothing to throw away is offered when nobody could read it.
      await expect(page.getByRole('button', { name: 'Discard' })).toHaveCount(0);
    });
  }
});

base.describe('Spotify', () => {
  let daemon: Daemon;
  test.beforeAll(async () => {
    daemon = await startDaemon();
  });
  test.afterAll(async () => { await daemon.stop(); });

  test('a library, a list and what is up next that could not be read say so', async ({ page }) => {
    let broken = true;
    await answer(page, (body) => body.type !== 'spotify' ? null
      : broken && ['playlists', 'recent', 'queue', 'playlist_items'].includes(String(body.action)) ? { type: 'error', message: 'Spotify is busy.' }
        : { type: 'spotify', connected: true, playback: null, devices: [], playlists: [], queue: [], tracks: [] });
    await start(page, daemon, 'desktop', '');
    await page.locator('.chat-row').first().click();
    await page.keyboard.press('Control+Shift+P');
    await page.getByPlaceholder(/Type a command/i).fill('Spotify: Open');
    await page.getByText('Spotify: Open library and player').click();
    const pane = page.locator('[data-pane="spotify"]');
    await expect(pane.getByText(/Could not load all of your library/)).toBeVisible();
    await expect(pane.getByText(/Your library is empty/)).toHaveCount(0);
    await pane.getByRole('radio', { name: 'Up next' }).click();
    await expect(pane.getByText(/Could not load what is up next/)).toBeVisible();
    broken = false;
    await pane.getByRole('button', { name: /^Retry loading what is up next/ }).click();
    await expect(pane.getByText(/Nothing is up next/)).toBeVisible();
  });
});
