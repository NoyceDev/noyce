import { click, hold, hideChrome, mark, movePane, openDaemon, test, typeSlow } from './lib';

// Workspace: Quick Open a file into Monaco, open a terminal beside it, run a command in the repo.
test('workspace', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await page.locator('.chat-row', { hasText: 'saved addresses' }).first().click();
  await hold(page, 800);
  await click(page, page.getByRole('button', { name: 'Workspace terminal' }).first(), 1500);
  // A short prompt so no user or machine name shows in the terminal.
  await page.locator('.xterm').first().click();
  await page.keyboard.type(process.platform === 'win32' ? "function prompt { '$ ' }; Clear-Host" : "export PS1='$ '; clear", { delay: 10 });
  await page.keyboard.press('Enter');
  await hold(page, 500);
  await hideChrome(page);
  await page.getByRole('button', { name: 'Hide overview' }).click().catch(() => {});
  await hold(page, 500);
  mark();
  await page.keyboard.press('Control+p');
  const quick = page.getByRole('dialog', { name: 'Quick open' });
  await quick.waitFor();
  await typeSlow(page, 'CheckoutForm', 60);
  await hold(page, 500);
  await page.keyboard.press('Enter');
  await hold(page, 1000);
  await movePane(page, 'CheckoutForm', 'Tab with', 'Chat');
  await hold(page, 800);
  await page.locator('.xterm').first().click();
  await typeSlow(page, 'git log --oneline', 45);
  await page.keyboard.press('Enter');
  await hold(page, 1800);
});
