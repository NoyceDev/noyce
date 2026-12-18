import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdir } from 'node:fs/promises';
const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('playwright');
const base = process.argv[2] || 'http://127.0.0.1:43915';
const guides = ['getting-started', 'model-switching', 'remote-access', 'supported-agents', 'quota-and-cost', 'model-pricing', 'automate-multiple-agents', 'prompt-from-phone', 'faq', 'quota-limits-explained', 'privacy', 'claude-code-vs-codex', 'switch-when-limit-reached', 'approve-from-phone', 'project-trust', 'search-ai-coding-history', 'compare-ai-coding-agents', 'android-app', 'github-integration', 'gitlab-integration', 'bitbucket-integration', 'jira-integration', 'slack-integration', 'account-profiles', 'workers', 'tasks', 'pull-requests', 'git-pane', 'worktrees', 'workspace-layout', 'editor-and-diff', 'terminals', 'browser-pane', 'devices-and-targets', 'remote-ssh', 'proof', 'composer', 'quick-actions', 'plugins', 'writing-plugins', 'automations', 'bots', 'insights', 'notifications', 'settings-reference', 'cli-reference', 'mcp-tools', 'mcp-servers', 'diagnostics', 'handoff-evals', 'export-chat', 'agent-graph', 'updates', 'install-unsigned'];
const routes = ['/', '/downloads', '/docs', '/changelog', '/privacy', '/terms', ...guides.map(slug => `/docs/${slug}`)];
const browser = await chromium.launch({ headless: true, executablePath: process.env.NOYCE_TEST_BROWSER });
const titles = new Set();
const descriptions = new Set();
try {
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  for (const route of routes) {
    const response = await page.goto(base + route, { waitUntil: 'networkidle' });
    assert.equal(response.status(), 200, route);
    const title = await page.title();
    assert.ok(!titles.has(title), `duplicate title: ${title}`); titles.add(title);
    const description = await page.locator('meta[name="description"]').getAttribute('content');
    assert.ok(description && description.length <= 150, `description: ${route}`);
    assert.ok(!descriptions.has(description), `duplicate description: ${route}`); descriptions.add(description);
    assert.equal(await page.locator('link[rel="canonical"]').getAttribute('href'), `https://noyce.dev${route === '/' ? '' : route}`);
    assert.equal(await page.locator('meta[property="og:image"]').getAttribute('content'), 'https://noyce.dev/og-image.png');
    assert.equal(await page.locator('meta[property="og:type"]').getAttribute('content'), route.startsWith('/docs/') ? 'article' : 'website', `og:type: ${route}`);
    for (const script of await page.locator('script[type="application/ld+json"]').allTextContents()) JSON.parse(script);
    const text = await page.locator('body').innerText();
    assert.ok(!/\bTODO\b|\bTBD\b|\bplaceholder\b|coming soon|\p{Emoji_Presentation}/iu.test(text), `unfinished copy: ${route}`);
    if (route.startsWith('/docs/')) {
      assert.ok((await page.locator('article > p').first().innerText()).length > 60, `direct answer: ${route}`);
      assert.ok(await page.getByRole('heading', { name: 'Related guides', exact: true }).count());
    }
    for (const href of await page.locator('article a[href^="/"]').evaluateAll(nodes => [...new Set(nodes.map(n => n.getAttribute('href').split('#')[0]))])) {
      // Release assets redirect to the GitHub release, which a version bump creates only after merging,
      // so check the redirect target instead of following it; other links must load.
      const response = await page.request.get(base + href, { maxRedirects: href.startsWith('/downloads/') ? 0 : 20 });
      const location = response.headers()['location'] || '';
      const releaseRedirect = href.startsWith('/downloads/') && response.status() >= 300 && response.status() < 400 && location.startsWith('https://github.com/NoyceDev/noyce/releases/download/v');
      assert.ok(response.ok() || releaseRedirect, `broken link: ${route} -> ${href}`);
    }
  }
  await page.goto(base + '/docs/faq');
  const faq = (await page.locator('script[type="application/ld+json"]').allTextContents()).map(text => JSON.parse(text)).find(schema => schema['@type'] === 'FAQPage');
  assert.ok(faq.mainEntity.length >= 15);
  assert.equal(await page.locator('article h3').count(), faq.mainEntity.length);
  const imageResponse = await page.request.get(base + '/og-image.png');
  assert.ok(imageResponse.ok(), 'social preview image exists');
  assert.ok(imageResponse.headers()['content-type'].startsWith('image/png'));
  for (const route of ['/auth', '/console']) {
    const html = await (await page.request.get(base + route)).text();
    assert.match(html, /name="robots" content="noindex, nofollow[^"]*"/, `private route: ${route}`);
  }
  const sitemap = await (await page.request.get(base + '/sitemap.xml')).text();
  for (const route of routes) assert.ok(sitemap.includes(`<loc>https://noyce.dev${route === '/' ? '' : route}</loc>`), `sitemap: ${route}`);
  assert.ok(!/\/console<|\/auth<|\/settings</.test(sitemap));
  const robots = await (await page.request.get(base + '/robots.txt')).text();
  for (const rule of ['Disallow: /api/', 'Disallow: /console', 'User-Agent: GPTBot', 'User-Agent: PerplexityBot', 'User-Agent: ClaudeBot']) assert.ok(robots.toLowerCase().includes(rule.toLowerCase()), rule);
  // Crawlers need the stylesheets and scripts under /_next/ to render a page.
  assert.ok(!/disallow: \/_next/i.test(robots), 'robots.txt must not block /_next/');
  // Old addresses redirect to the one app route, and every page carries the security headers.
  for (const [from, to] of [['/remote', '/console'], ['/app', '/console'], ['/settings', '/console#settings']]) {
    const moved = await page.request.get(base + from, { maxRedirects: 0 });
    assert.equal(moved.status(), 308, `redirect: ${from}`);
    assert.equal(moved.headers()['location'], to, `redirect target: ${from}`);
  }
  const headers = (await page.request.get(base + '/')).headers();
  assert.match(headers['content-security-policy'] || '', /default-src 'self'/, 'content security policy');
  assert.match(headers['content-security-policy'] || '', /frame-ancestors 'self'/, 'frame ancestors');
  assert.equal(headers['x-content-type-options'], 'nosniff');
  assert.ok(headers['referrer-policy'] && headers['permissions-policy'], 'referrer and permissions policy');
  assert.ok(!headers['x-powered-by'], 'no framework banner');
  assert.match((await page.request.get(base + '/console')).headers()['x-robots-tag'] || '', /noindex/, 'private app is noindex');
  await mkdir('.tmp/marketing-seo', { recursive: true });
  for (const width of [390, 1440]) for (const theme of ['dark', 'light']) {
    await page.setViewportSize({ width, height: 900 });
    for (const route of ['/', '/docs/model-switching', '/privacy', '/terms', '/downloads', '/pricing']) {
      await page.goto(base + route, { waitUntil: 'networkidle' });
      await page.evaluate(theme => { document.documentElement.dataset.theme = theme; localStorage.setItem('noyce-theme', theme); }, theme);
      await page.evaluate(() => document.fonts.ready);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `overflow: ${route} ${width}`);
      await page.screenshot({ path: `.tmp/marketing-seo/${route.replaceAll('/', '-') || 'home'}-${width}-${theme}.png`, fullPage: true });
    }
  }
  console.log(`Verified ${routes.length} public routes, metadata, links, schemas, sitemap, robots and responsive layouts.`);
} finally { await browser.close(); }
