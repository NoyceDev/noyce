import path from 'node:path';
import { test, expect } from './fixtures';

const ONE_PIXEL_PNG_B64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';

test('Device pane opens from Overview, renders screenshot frames, and shows drawers', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 844 });
  await page.route('**/app/app.js', (route) => route.fulfill({
    path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
    contentType: 'text/javascript',
  }));
  await page.route('**/app/app.css', (route) => route.fulfill({
    path: path.resolve(__dirname, '../app-ui/app.css'),
    contentType: 'text/css',
  }));

  // Force screenshot fallback mode in headless browser so we test the FRAMES path deterministically.
  await page.addInitScript(() => {
    delete (window as unknown as { VideoDecoder?: unknown }).VideoDecoder;
  });

  const boundApps: unknown[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'device_bind') {
      boundApps.push(body.target_app);
      return route.fulfill({ json: { type: 'device_binding', session_id: body.session_id, binding: body } });
    }
    if (body.type === 'android_devices') {
      return route.fulfill({
        json: {
          type: 'android_devices',
          devices: [{ serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'Pixel 7' }],
          default_serial: 'emulator-5554',
        },
      });
    }
    if (body.type === 'ios_simulators') {
      return route.fulfill({ json: { type: 'ios_simulators', supported: false, simulators: [] } });
    }
    if (body.type === 'device_readiness') {
      return route.fulfill({
        json: {
          type: 'device_readiness',
          kind: 'android',
          items: [
            { id: 'adb_found', label: 'ADB installed', state: 'ok' },
            { id: 'device_authorized', label: 'USB debugging authorized', state: 'ok' },
            { id: 'target_installed', label: 'Target app installed', state: 'missing', fix: 'Enter the target app package name.' },
          ],
        },
      });
    }
    if (body.type === 'android_action') {
      if (body.action === 'screenshot') {
        return route.fulfill({
          json: {
            type: 'android_action_ack',
            serial: 'emulator-5554',
            action: 'screenshot',
            png_base64: ONE_PIXEL_PNG_B64,
            width: 1080,
            height: 1920,
            rotation: 0,
          },
        });
      }
      if (body.action === 'logs') {
        return route.fulfill({
          json: {
            type: 'android_action_ack',
            serial: 'emulator-5554',
            action: 'logs',
            lines: ['I/ActivityManager: Displayed com.example.app'],
          },
        });
      }
      if (body.action === 'ui_tree') {
        return route.fulfill({
          json: {
            type: 'android_action_ack',
            serial: 'emulator-5554',
            action: 'ui_tree',
            nodes: [{ id: 'com.example:id/btn', text: 'Sign In', clickable: true }],
          },
        });
      }
      return route.fulfill({ json: { type: 'android_action_ack', serial: 'emulator-5554', action: body.action } });
    }
    return route.continue();
  });

  await openApp();
  await page.locator('.chat-row').first().click();

  const deviceRow = page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Device\b/ });
  await deviceRow.click();

  const pane = page.getByRole('region', { name: 'Device' });
  await expect(pane).toBeVisible();
  await expect(pane).toHaveAttribute('data-mode', 'frames');
  await expect(pane.locator('img.device-img')).toBeVisible();

  await pane.getByRole('button', { name: 'Logs' }).click();
  await expect(pane.getByRole('complementary', { name: 'Device logs' })).toContainText('Displayed com.example.app');

  await pane.getByRole('button', { name: 'UI tree' }).click();
  await expect(pane.getByRole('complementary', { name: 'Device UI tree' })).toContainText('Sign In');

  // The checklist asks for the package, so the field to type it in is right there.
  await expect(pane.getByRole('textbox', { name: 'App package name' })).toHaveAttribute('placeholder', 'Package name');
  await pane.getByRole('button', { name: /^Setup/ }).click();
  await pane.getByRole('complementary', { name: 'Device setup and readiness' })
    .getByRole('textbox', { name: 'Package name to test' }).fill('dev.example.app');
  await expect.poll(() => boundApps.at(-1)).toBe('dev.example.app');
});
