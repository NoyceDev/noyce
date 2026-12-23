import { expect, test } from '@playwright/test';
const routes = ['/', '/features', '/downloads', '/docs', '/docs/getting-started', '/docs/supported-agents', '/docs/model-switching', '/docs/remote-access', '/docs/prompt-from-phone', '/docs/quota-and-cost', '/docs/model-pricing', '/docs/automate-multiple-agents', '/docs/faq', '/docs/jake', '/docs/quota-limits-explained', '/docs/privacy', '/docs/claude-code-vs-codex', '/docs/switch-when-limit-reached', '/docs/handoff-brief', '/docs/approve-from-phone', '/docs/search-ai-coding-history', '/docs/compare-ai-coding-agents', '/docs/android-app', '/docs/workspace-ide', '/docs/orchestration-and-qa', '/docs/remote-and-extensibility', '/docs/github-integration', '/docs/gitlab-integration', '/docs/bitbucket-integration', '/docs/jira-integration', '/docs/slack-integration', '/docs/account-profiles', '/docs/workers', '/docs/tasks', '/docs/pull-requests', '/docs/git-pane', '/docs/worktrees', '/docs/workspace-layout', '/docs/editor-and-diff', '/docs/terminals', '/docs/browser-pane', '/docs/devices-and-targets', '/docs/remote-ssh', '/docs/composer', '/docs/quick-actions', '/docs/plugins', '/docs/writing-plugins', '/docs/automations', '/docs/bots', '/docs/insights', '/docs/notifications', '/docs/settings-reference', '/docs/cli-reference', '/docs/mcp-tools', '/docs/mcp-servers', '/docs/diagnostics', '/docs/handoff-evals', '/docs/export-chat', '/docs/agent-graph', '/docs/updates', '/docs/project-trust', '/privacy', '/terms'];
for (const width of [390, 1440]) {
 for (const theme of ['dark','light']) {
  test(`marketing and docs remain readable at ${width}px ${theme}`, async ({ page }, info) => {
    test.setTimeout(180000);
    await page.setViewportSize({ width, height: 900 });
    await page.addInitScript(theme=>localStorage.setItem('noyce-theme',theme),theme);
    for (const route of routes) {
      const response = await page.goto(route);
      expect(response?.status(), route).toBe(200);
      await expect(page.locator('h1').first()).toBeVisible();
      expect(await page.locator('body').innerText(),route).not.toMatch(/\bfree\b|\bpayment\b|\bpaid\b/i);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), route).toBeLessThanOrEqual(1);
      await page.screenshot({ path: info.outputPath(route.replaceAll('/', '_') + '.png'), fullPage: true });
    }
  });
}

}
