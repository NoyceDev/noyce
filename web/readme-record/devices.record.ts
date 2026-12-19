import { click, hold, mark, movePane, openDemo, test, typeSlow, unpinSidebar } from './lib';

// Devices: an agent tests a made-up notes app on the demo emulator through noyce_device. Each tool
// step shows in the chat and the Device pane beside it changes (data/demo-device.ts).
test('devices', async ({ page }) => {
  await openDemo(page);
  await page.getByText('Test sign-in on the emulator').first().click();
  await hold(page, 900);
  await page.getByRole('button', { name: /^Device/ }).first().click();
  await page.locator('.device-img').waitFor();
  await unpinSidebar(page);
  await page.getByRole('button', { name: 'Hide overview' }).click().catch(() => {});
  await hold(page, 500);
  await movePane(page, 'Device', 'Right of', 'Chat');
  await hold(page, 900);
  mark();
  await hold(page, 700);
  await click(page, page.getByPlaceholder(/^Reply/), 300);
  await typeSlow(page, 'Test the sign-in flow on the emulator.', 30);
  await page.keyboard.press('Enter');
  // Open the step list as soon as the first step lands, so each new step shows as it runs.
  const steps = page.getByRole('button', { name: /noyce_device/ }).last();
  await steps.waitFor({ timeout: 10_000 });
  await click(page, steps, 200);
  await page.mouse.move(470, 600, { steps: 15 });
  await page.getByText(/Sign-in works on the emulator/).waitFor({ timeout: 30_000 });
  await hold(page, 2600);
});
