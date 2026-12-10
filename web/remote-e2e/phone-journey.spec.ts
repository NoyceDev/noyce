import { expect, test, type Locator, type Page } from '@playwright/test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

// Phone-side timings against a real daemon, a local relay and a local Supabase
// (scripts/remote-harness). Run with `node scripts/remote-harness/run.mjs`.
//
// Two numbers per measurement: `limit` fails the run (lenient on purpose, so the harness is
// green on today's code and catches regressions), `goal` is where the phone app speed plan
// wants to end up. Both are in the timings JSON. Override a limit with HARNESS_LIMIT_<NAME>_MS.

interface HarnessState {
  consoleUrl: string;
  supabaseUrl: string;
  session: unknown;
  seedPrompt: string;
  seedReply: string;
  slowMs: number;
  outDir: string;
}

const state: HarnessState = JSON.parse(readFileSync(process.env.HARNESS_STATE ?? '', 'utf8'));
const outDir = process.env.HARNESS_OUT ?? state.outDir;

const limit = (name: string, fallback: number) => Number(process.env[`HARNESS_LIMIT_${name}_MS`] ?? fallback);
const budgets = {
  // Cold open to the console reporting `ready` for an already paired phone. Goal 5 s.
  coldOpenToReady: { limit: limit('COLD_OPEN', 45_000), goal: 5_000 },
  // Cold open to the cached chat list rendered from the local IndexedDB store. Goal 1.5 s.
  coldOpenFromStore: { limit: limit('COLD_OPEN_STORE', 5_000), goal: 1_500 },
  // Tap a chat to its transcript on screen.
  chatOpen: { limit: limit('CHAT_OPEN', 60_000), goal: 2_000 },
  // Send a message to the fake agent's reply on screen (the fake agent itself waits 400 ms).
  sendToReply: { limit: limit('SEND_TO_REPLY', 15_000), goal: 2_000 },
  // EXPECTED TO IMPROVE (plan P2): the terminal is polled every 350 ms and each keystroke waits
  // behind that poll. Goal is 300 ms p50; the limit is lenient until P2 lands.
  terminalEchoMedian: { limit: limit('TERMINAL_ECHO', 15_000), goal: 300 },
  // EXPECTED TO IMPROVE (plan P1): a slow request the desktop runs inline (a git pull whose
  // remote answers after `slowMs`) holds up everything behind it. Goal: a chat reply during
  // the pull arrives as fast as without it. The limit only says "does not hang for good".
  sendDuringSlowRequest: { limit: limit('P1_PROBE', 60_000), goal: 2_000 },
};

const ready = '[data-testid="active-host-pill"][data-state="ready"]';

async function shot(page: Page, project: string, name: string) {
  mkdirSync(path.join(outDir, 'screenshots'), { recursive: true });
  await page.screenshot({ path: path.join(outDir, 'screenshots', `${project}-${name}.png`) });
}

const median = (values: number[]) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];

async function sendMessage(page: Page, text: string) {
  await page.getByPlaceholder(/^Reply/).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
}

/** Time from `action` to the locator showing, on the page clock (rAF-polled, not test-runner polled). */
async function timeUntilVisible(action: () => Promise<unknown>, target: Locator): Promise<number> {
  const started = Date.now();
  await action();
  await target.first().waitFor({ state: 'visible', timeout: 60_000 });
  return Date.now() - started;
}

test('phone journey: pair, cold open, chat, send, terminal, slow-request probe', async ({ browser }, testInfo) => {
  const project = testInfo.project.name;
  const viewport = testInfo.project.use.viewport!;
  const key = `sb-${new URL(state.supabaseUrl).hostname.split('.')[0]}-auth-token`;
  const context = await browser.newContext({ viewport, hasTouch: true });
  // The test user is signed in by seeding the session supabase-js keeps in local storage.
  await context.addInitScript(([k, v]) => { if (!localStorage.getItem(k)) localStorage.setItem(k, v); }, [key, JSON.stringify(state.session)] as const);
  const timings: Record<string, number | number[]> = {};

  // Pair: first open. The desktop approves a signed-in account's device on its own once Remote is on.
  let page = await context.newPage();
  const pairStart = Date.now();
  await page.goto(state.consoleUrl);
  await page.locator(ready).waitFor({ state: 'attached', timeout: 90_000 });
  timings.pairToReadyMs = Date.now() - pairStart;
  await shot(page, project, '1-paired');
  await page.close();

  // Cold open: a new page for the paired device; the clock stops when the link reports ready.
  page = await context.newPage();
  const coldStart = Date.now();
  await page.goto(state.consoleUrl);
  await page.locator(ready).waitFor({ state: 'attached', timeout: 90_000 });
  timings.coldOpenToReadyMs = Date.now() - coldStart;
  await shot(page, project, '2-cold-open');

  // Chat open.
  const tabs = page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' });
  if (await tabs.isVisible()) await tabs.click();
  timings.chatOpenMs = await timeUntilVisible(
    () => page.getByRole('button', { name: /Harness seed message/ }).first().click(),
    page.getByText(state.seedReply),
  );
  await shot(page, project, '3-chat-open');

  // Send to reply with the fake agent.
  const text = `hello ${project}`;
  timings.sendToReplyMs = await timeUntilVisible(() => sendMessage(page, text), page.getByText(`Fake reply to: ${text}`));
  await shot(page, project, '4-reply');

  // Terminal keystroke echo.
  const overview = page.getByRole('button', { name: 'Show overview' });
  if (await overview.isVisible()) await overview.click();
  await page.getByRole('button', { name: /Agent terminal/ }).click();
  await page.locator('.xterm').first().waitFor({ timeout: 30_000 });
  await page.locator('.xterm-helper-textarea').first().focus();
  const echoes: number[] = [];
  for (const letter of ['Q', 'W', 'E']) {
    const started = Date.now();
    await page.keyboard.type(letter);
    await page.waitForFunction((l) => (document.querySelector('.xterm-rows')?.textContent ?? '').includes(l), letter, { polling: 'raf', timeout: 60_000 });
    echoes.push(Date.now() - started);
  }
  // Leave the agent's input line empty for the next step.
  for (let i = 0; i < echoes.length; i++) await page.keyboard.press('Backspace');
  timings.terminalEchoMs = echoes;
  timings.terminalEchoMedianMs = median(echoes);
  await shot(page, project, '5-terminal');

  // P1 probe: start the slow pull in the Git pane, go back to the chat, send, time the reply.
  const toChat = page.getByRole('button', { name: 'Back to chat', exact: true });
  if (await toChat.isVisible()) await toChat.click();
  await page.getByRole('button', { name: /^Git:/ }).click();
  await page.getByRole('button', { name: 'Pull', exact: true }).click();
  // On a phone the Git pane fills the screen; closing it returns to the chat and leaves the pull running.
  if (!(await page.getByPlaceholder(/^Reply/).isVisible())) await page.getByRole('button', { name: 'Close Git pane' }).click();
  const probe = `probe ${project}`;
  timings.sendDuringSlowRequestMs = await timeUntilVisible(() => sendMessage(page, probe), page.getByText(`Fake reply to: ${probe}`));
  timings.slowRequestMs = state.slowMs;
  await shot(page, project, '6-slow-request');
  await page.close();

  // Cold open from local store: after the store is populated, a fresh page paints the cached
  // session list from IndexedDB before/without waiting on a full network round-trip.
  const storePage = await context.newPage();
  const storeStart = Date.now();
  await storePage.goto(state.consoleUrl);
  const storeTabs = storePage.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' });
  if (await storeTabs.isVisible().catch(() => false)) await storeTabs.click();
  await storePage.getByRole('button', { name: /Harness seed message/ }).first().waitFor({ state: 'visible', timeout: 30_000 });
  timings.coldOpenFromStoreMs = Date.now() - storeStart;
  await storePage.close();
  await context.close();

  const results = {
    project,
    viewport,
    measuredAt: new Date().toISOString(),
    timings,
    budgets,
    notes: {
      fakeAgentDelayMs: 400,
      terminalEcho: 'expected to improve with plan P2 (push instead of 350 ms polling)',
      sendDuringSlowRequest: 'expected to improve with plan P1 (no head-of-line blocking on the desktop)',
    },
  };
  mkdirSync(outDir, { recursive: true });
  writeFileSync(path.join(outDir, `timings-${project}.json`), `${JSON.stringify(results, null, 2)}\n`);
  console.log(JSON.stringify(results.timings));

  expect.soft(timings.coldOpenToReadyMs, 'cold open to ready').toBeLessThanOrEqual(budgets.coldOpenToReady.limit);
  expect.soft(timings.coldOpenFromStoreMs, 'cold open from store').toBeLessThanOrEqual(budgets.coldOpenFromStore.limit);
  expect.soft(timings.chatOpenMs, 'chat open').toBeLessThanOrEqual(budgets.chatOpen.limit);
  expect.soft(timings.sendToReplyMs, 'send to reply').toBeLessThanOrEqual(budgets.sendToReply.limit);
  expect.soft(timings.terminalEchoMedianMs, 'terminal echo (expected to improve, P2)').toBeLessThanOrEqual(budgets.terminalEchoMedian.limit);
  expect.soft(timings.sendDuringSlowRequestMs, 'reply during slow request (expected to improve, P1)').toBeLessThanOrEqual(budgets.sendDuringSlowRequest.limit);
});
