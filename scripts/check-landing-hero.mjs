// Browser check for the marketing pages: homepage hero and agents carousel, the shared header and
// footer, the phone menu, reduced motion, and the signed-in account link.
// Usage: node scripts/check-landing-hero.mjs [base-url]
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdir, readFile } from 'node:fs/promises';
const { chromium, expect } = createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const browser = await chromium.launch({headless:true, executablePath:process.env.NOYCE_TEST_BROWSER});
const base = process.argv[2] || 'http://127.0.0.1:43929';
await mkdir('.tmp/marketing', {recursive:true});
const fits = page => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
// Three independent parts, each in its own page, run together.
async function homepage() {
  const page = await browser.newPage({reducedMotion:'reduce'});
  for (const width of [390, 768, 1440]) {
    await page.setViewportSize({width, height:1000});
    await page.goto(base, {waitUntil:'load'});
    assert.ok(await page.locator('#hero-title').isVisible(), 'hero headline shows');
    await expect(page.locator('.nl-switch .nl-lid'), `the switch scene shows at ${width}px`).toBeVisible();
    await expect(page.frameLocator('.nl-switch iframe').getByRole('button', { name: 'Switch to Codex', exact: true })).toBeVisible({timeout:20000});
    await page.locator('#demo').scrollIntoViewIfNeeded();
    await expect(page.frameLocator('#demo iframe').locator('textarea').first()).toBeVisible({timeout:20000});
    assert.equal(await page.locator('#demo iframe').count(), 1, 'the side by side section has one live app');
    assert.ok((await page.locator('#demo iframe').boundingBox()).height >= 400, 'demo has enough height to use');
    assert.equal(await page.locator('#content > section#agents').count(), 1, 'agents carousel is its own section');
    const marks = page.locator('.pm-marquee img');
    assert.ok(await marks.count() >= 17, 'every agent in the carousel has a logo');
    await marks.evaluateAll(imgs => Promise.all(imgs.map(img => { img.loading = 'eager'; return img.decode().catch(() => {}); })));
    assert.ok(await marks.evaluateAll(imgs => imgs.every(img => img.complete && img.naturalWidth > 0)), 'every agent logo loads');
    assert.ok(await fits(page), `homepage fits ${width}px`);
    if (width === 390) {
      assert.equal(await page.locator('.pm-header-actions .pm-btn').isVisible(), false, 'phone header hides Download behind the menu');
      const menu = page.locator('.pm-menu');
      await menu.click();
      assert.equal(await menu.getAttribute('aria-expanded'), 'true');
      assert.ok(await page.locator('#site-navigation .pm-nav-login').isVisible(), 'phone menu exposes account access');
      await page.keyboard.press('Escape');
      assert.equal(await menu.getAttribute('aria-expanded'), 'false', 'Escape closes the phone menu');
    }
    await page.screenshot({path:`.tmp/marketing/home-${width}.png`});
  }
}
async function routes() {
  const page = await browser.newPage({reducedMotion:'reduce'});
  for (const route of ['/features', '/docs', '/docs/getting-started', '/downloads', '/changelog', '/privacy', '/no-such-page']) for (const width of [390, 1440]) {
    await page.setViewportSize({width, height:900});
    await page.goto(base + route, {waitUntil:'load'});
    assert.equal(await page.locator('header.pm-header').count(), 1, `${route} has the site header`);
    assert.equal(await page.locator('footer.pm-footer').count(), 1, `${route} has the site footer`);
    assert.ok(await fits(page), `${route} fits ${width}px`);
  }
}
async function motionAndAccount() {
  const page = await browser.newPage({reducedMotion:'no-preference'});
  await page.setViewportSize({width:1440, height:900});
  await page.goto(base, {waitUntil:'load'});
  const row = '.pm-marquee-row.r1';
  const first = await page.locator(row).evaluate(node => getComputedStyle(node).transform);
  await page.waitForFunction(([sel, first]) => getComputedStyle(document.querySelector(sel)).transform !== first, [row, first]);
  await page.locator('.pm-marquee').hover();
  await page.waitForFunction(sel => document.querySelector(sel).getAnimations()[0]?.playState === 'paused', row);
  const agent = page.locator('.pm-marquee-row.r1 li').nth(2);
  await agent.hover();
  await expect(agent).toHaveCSS('cursor', 'default');
  await expect(agent).toHaveCSS('opacity', '1');
  await expect(page.locator('.pm-marquee-row.r2 li').first()).toHaveCSS('opacity', '0.28');
  await page.waitForFunction(() => {
    const hovered = document.querySelector('.pm-marquee li:hover');
    return hovered && new DOMMatrixReadOnly(getComputedStyle(hovered).transform).a > 1.15;
  });
  await page.emulateMedia({reducedMotion:'reduce'});
  await page.waitForFunction(sel => getComputedStyle(document.querySelector(sel)).animationName === 'none', row);
  // The signed-in header uses the account project the site was built with: web/.env.local when it
  // sets one, otherwise the public default in web/lib/supabase.ts.
  const env = await readFile(new URL('../web/.env.local', import.meta.url), 'utf8').catch(() => '');
  const lib = await readFile(new URL('../web/lib/supabase.ts', import.meta.url), 'utf8');
  const project = (env.match(/NEXT_PUBLIC_SUPABASE_URL\s*=\s*["']?https:\/\/([^.]+)/) || lib.match(/https:\/\/([a-z0-9]+)\.supabase\.co/))?.[1];
  assert.ok(project, 'account project found');
  {
    const context = await browser.newContext({viewport:{width:1440, height:900}, reducedMotion:'reduce'});
    await context.addInitScript(project => {
      const user = {id:'00000000-0000-4000-8000-000000000001', aud:'authenticated', role:'authenticated', email:'preview@example.invalid'};
      localStorage.setItem(`sb-${project}-auth-token`, JSON.stringify({access_token:'preview-token', refresh_token:'preview-refresh', expires_at:Math.floor(Date.now()/1000)+3600, expires_in:3600, token_type:'bearer', user}));
    }, project);
    await context.route('**/auth/v1/**', route => route.fulfill({status:200, contentType:'application/json', body:JSON.stringify({id:'00000000-0000-4000-8000-000000000001', aud:'authenticated', role:'authenticated', email:'preview@example.invalid'})}));
    const signedIn = await context.newPage();
    for (const route of ['/', '/docs']) {
      await signedIn.goto(base + route, {waitUntil:'load'});
      const account = signedIn.locator('.pm-header-actions .pm-login');
      await expect(account).toHaveText('Console');
      assert.equal(await account.getAttribute('href'), '/console');
    }
    await context.close();
  }
}
try {
  await Promise.all([homepage(), routes(), motionAndAccount()]);
  console.log('PASS: hero, agent logos, shared header and footer on 7 routes, phone menu, carousel motion and pause, reduced motion.');
} finally { await browser.close(); }
