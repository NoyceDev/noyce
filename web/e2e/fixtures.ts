import Axe from '@axe-core/playwright';
import { type Page, test as base, expect } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';

interface Fixtures {
  /** Opens the app the way the desktop shell does and waits until it is interactive. */
  openApp: (hash?: string) => Promise<void>;
  /** Off by default: when on, the model catalog reports Claude Code installed, see `page`. */
  claudeInstalled: boolean;
  /** More agents the model catalog reports installed, for specs that need two (Compare with). */
  alsoInstalled: string[];
}

/** Makes the model catalog at `origin` report these agents installed, as on a computer that has their CLIs. */
export async function reportInstalled(page: Page, origin: string, agents: string[]): Promise<void> {
  await page.route(`${origin}/api/v1/model-catalog**`, async (route) => {
    try {
      const response = await route.fetch();
      const json = await response.json() as { providers?: { agent?: string; installed?: boolean | null }[] };
      for (const p of json.providers ?? []) if (p.agent && agents.includes(p.agent) && p.installed === false) p.installed = true;
      await route.fulfill({ response, json });
    } catch {
      // Navigation, reload, or test-owned daemon shutdown can reset an in-flight background fetch.
      await route.abort().catch(() => undefined);
    }
  });
}

/** Waits until what fades or slides in now has done so. */
function settled(page: Page): Promise<void> {
  return page.evaluate(async () => {
    // Reading layout applies the new styles now, so their transitions are running below.
    void document.documentElement.offsetHeight;
    // Endless animations (loading shimmer) never finish, nor do those on elements that are not
    // rendered (inside a closed <details>): only the rest are awaited.
    const ending = document.getAnimations().filter((a) => Number.isFinite(Number(a.effect?.getComputedTiming().endTime))
      && ((a.effect as KeyframeEffect | null)?.target?.checkVisibility() ?? true));
    await Promise.all(ending.map((a) => a.finished.catch(() => undefined)));
  });
}

/**
 * Switches the console to `theme` and waits until its colour transitions have finished, so a check
 * that reads colours (axe colour contrast, a screenshot) never sees a mid-transition blend.
 */
export async function setTheme(page: Page, theme: string): Promise<void> {
  await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
  await settled(page);
}

/**
 * axe, which reads colours: a button that becomes enabled while it looks has its new colours at
 * once, not a blend of both.
 */
export class AxeBuilder extends Axe {
  readonly #view: Page;

  constructor(options: { page: Page }) {
    super(options);
    this.#view = options.page;
  }

  override async analyze(): ReturnType<Axe['analyze']> {
    const sheet = await this.#view.evaluateHandle(() => {
      const still = new CSSStyleSheet();
      still.replaceSync('*, ::before, ::after { transition: none !important; }');
      document.adoptedStyleSheets.push(still);
      return still;
    });
    await settled(this.#view);
    try {
      return await super.analyze();
    } finally {
      await sheet.evaluate((still) => { document.adoptedStyleSheets = document.adoptedStyleSheets.filter((it) => it !== still); });
    }
  }
}

/** One real daemon per worker; every test opens the app in a fresh browser context. */
export const test = base.extend<Fixtures, { daemon: Daemon }>({
  daemon: [
    async ({}, use) => {
      const daemon = await startDaemon();
      await use(daemon);
      await daemon.stop();
    },
    { scope: 'worker' },
  ],
  claudeInstalled: [false, { option: true }],
  alsoInstalled: [[], { option: true }],
  // CI machines have no agent CLIs, and a new chat with none shows a setup card instead of the
  // message box (issue #709). A spec that needs the new chat's message box turns this on
  // (`test.use({ claudeInstalled: true })`): its console then runs as on a developer's computer
  // with Claude Code installed. Every other spec sees what the daemon really reports. A spec that
  // starts its own daemon calls `reportInstalled` for it.
  page: async ({ page, daemon, claudeInstalled, alsoInstalled }, use) => {
    const agents = [...(claudeInstalled ? ['claude'] : []), ...alsoInstalled];
    if (agents.length) await reportInstalled(page, daemon.base, agents);
    await use(page);
  },
  openApp: async ({ page, daemon }, use) => {
    await use(async (hash = '') => {
      await page.goto(`${daemon.consoleUrl}${hash}`);
      await expect(page.locator('.app')).toBeVisible();
    });
    // The console keeps polling; a route handler still awaiting a response when the test ends
    // would fail with "Response has been disposed". Let in-flight handlers finish quietly.
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  },
});

export { expect };
