import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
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

test('Device pane renders genuine Android and iOS mockups, Pause/Resume icon, floating dock, and passes WCAG AA', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 844 });
  await page.route('**/app/app.js', (route) => route.fulfill({
    path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
    contentType: 'text/javascript',
  }));
  await page.route('**/app/app.css', (route) => route.fulfill({
    path: path.resolve(__dirname, '../app-ui/app.css'),
    contentType: 'text/css',
  }));
  await page.addInitScript(() => {
    delete (window as unknown as { VideoDecoder?: unknown }).VideoDecoder;
  });

  let activeAndroidFrame = { b64: ONE_PIXEL_PNG_B64, width: 1080, height: 2340 };
  let iosFrameB64 = ONE_PIXEL_PNG_B64;

  // Serve crisp mock frames directly from the screenshot endpoint so ticks never overwrite canvas state.
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'device_bind') {
      return route.fulfill({ json: { type: 'device_binding', session_id: body.session_id, binding: body } });
    }
    if (body.type === 'android_devices') {
      return route.fulfill({
        json: {
          type: 'android_devices',
          devices: [{ serial: 'cd0e1313', state: 'device', kind: 'device', model: '25062RN2DA' }],
          default_serial: 'cd0e1313',
        },
      });
    }
    if (body.type === 'ios_simulators') {
      return route.fulfill({
        json: {
          type: 'ios_simulators',
          supported: true,
          simulators: [{ udid: '11111111-2222-3333-4444-555555555555', name: 'iPhone 16 Pro', state: 'Booted', runtime: 'iOS-18-2' }],
          default_udid: '11111111-2222-3333-4444-555555555555',
        },
      });
    }
    if (body.type === 'device_readiness') {
      const hasApp = typeof body.target_app === 'string' && body.target_app.trim().length > 0;
      return route.fulfill({
        json: {
          type: 'device_readiness',
          kind: body.kind || 'android',
          foreground_app: body.kind === 'ios' ? null : 'dev.gnomcode.app',
          items: [
            { id: 'adb_found', label: 'ADB installed', state: 'ok' },
            { id: 'device_authorized', label: 'USB debugging authorized', state: 'ok' },
            { id: 'capture_ok', label: 'Screen capture ready', state: 'ok' },
            {
              id: 'target_installed',
              label: 'Target app installed',
              state: hasApp ? 'ok' : 'missing',
              fix: hasApp ? undefined : 'Enter the target app package name.',
            },
          ],
        },
      });
    }
    if (body.type === 'android_action' || body.type === 'ios_action') {
      if (body.action === 'screenshot') {
        const isIos = body.type === 'ios_action';
        return route.fulfill({
          json: {
            type: isIos ? 'ios_action_ack' : 'android_action_ack',
            serial: 'cd0e1313',
            action: 'screenshot',
            png_base64: isIos ? iosFrameB64 : activeAndroidFrame.b64,
            width: isIos ? 1080 : activeAndroidFrame.width,
            height: isIos ? 2340 : activeAndroidFrame.height,
            rotation: 0,
          },
        });
      }
      if (body.action === 'logs') {
        return route.fulfill({
          json: {
            type: 'android_action_ack',
            serial: 'cd0e1313',
            action: 'logs',
            lines: ['12-14 14:43:56.005 WidgetBridge: setSnapshot ok', '12-14 14:44:12.100 MainActivity: resumed dev.gnomcode.app'],
          },
        });
      }
      return route.fulfill({ json: { type: 'android_action_ack', serial: 'cd0e1313', action: body.action } });
    }
    return route.continue();
  });

  await openApp();
  const renderedFrames = await page.evaluate(() => {
    const mkPortrait = (title: string, subtitle: string, accent: string) => {
      const c = document.createElement('canvas');
      c.width = 540;
      c.height = 1170;
      const ctx = c.getContext('2d')!;
      const g = ctx.createLinearGradient(0, 0, 0, 1170);
      g.addColorStop(0, '#0d0a0c');
      g.addColorStop(1, '#181118');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, 540, 1170);
      ctx.fillStyle = '#fff1e0';
      ctx.font = '600 28px sans-serif';
      ctx.fillText('2:45', 40, 66);
      ctx.fillStyle = accent;
      ctx.fillRect(36, 118, 42, 42);
      ctx.fillStyle = '#fff1e0';
      ctx.font = '700 36px sans-serif';
      ctx.fillText(title, 96, 152);
      ctx.fillStyle = '#1b151e';
      ctx.fillRect(32, 206, 476, 220);
      ctx.fillStyle = '#e6d6c4';
      ctx.font = '500 28px sans-serif';
      ctx.fillText(subtitle, 56, 286);
      ctx.fillText('WidgetBridge synced live.', 56, 336);
      return c.toDataURL('image/png').split(',')[1];
    };
    const mkLandscape = () => {
      const c = document.createElement('canvas');
      c.width = 1170;
      c.height = 540;
      const ctx = c.getContext('2d')!;
      const g = ctx.createLinearGradient(0, 0, 1170, 540);
      g.addColorStop(0, '#0d0a0c');
      g.addColorStop(1, '#181118');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, 1170, 540);
      ctx.fillStyle = '#ff4d00';
      ctx.fillRect(68, 52, 44, 44);
      ctx.fillStyle = '#fff1e0';
      ctx.font = '700 42px sans-serif';
      ctx.fillText('Noyce Landscape View', 132, 90);
      ctx.fillStyle = '#1b151e';
      ctx.fillRect(68, 134, 1034, 290);
      ctx.fillStyle = '#e6d6c4';
      ctx.font = '500 34px sans-serif';
      ctx.fillText('Pixel 9 frame rotates proportionally.', 108, 220);
      return c.toDataURL('image/png').split(',')[1];
    };
    return {
      androidPortrait: mkPortrait('Antigravity chat', 'All CI checks green on PR #675.', '#ff4d00'),
      androidLandscape: mkLandscape(),
      iosPortrait: mkPortrait('iPhone 16 Pro', 'Booted iOS 18.2 Simulator', '#007aff'),
    };
  });
  activeAndroidFrame = { b64: renderedFrames.androidPortrait, width: 1080, height: 2340 };
  iosFrameB64 = renderedFrames.iosPortrait;

  await page.locator('.chat-row').first().click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Device\b/ }).click();

  const pane = page.getByRole('region', { name: 'Device' });
  await expect(pane).toBeVisible();
  await expect(pane.locator('.device-mockup[data-platform="android"]')).toBeVisible();
  await expect(pane.locator('.device-punch-hole')).toBeVisible();
  await expect(pane.locator('.device-nav-dock')).toBeVisible();
  await expect(pane.locator('img.device-img')).toBeVisible();

  // Foreground app helper populates package input with one click.
  const useFg = pane.getByRole('button', { name: 'Use dev.gnomcode.app' });
  await expect(useFg).toBeVisible();
  await useFg.click();
  await expect(pane.getByRole('textbox', { name: 'App package name' })).toHaveValue('dev.gnomcode.app');

  // Pause -> Resume icon button toggles live state cleanly.
  const pauseBtn = pane.getByRole('button', { name: 'Pause stream' });
  await pauseBtn.click();
  await expect(pane.getByRole('button', { name: 'Resume stream' })).toHaveAttribute('aria-pressed', 'true');
  await pane.getByRole('button', { name: 'Resume stream' }).click();

  // Close Overview using the real toggle so Device gets clean workspace space without overlay.
  await page.getByRole('button', { name: 'Hide overview' }).click();
  const qaDir = process.env.NOYCE_DEVICE_QA_DIR;
  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  await expect(pane.locator('img.device-img')).toHaveAttribute('src', new RegExp(renderedFrames.androidPortrait.slice(0, 48)));
  const portraitBox = await pane.locator('.device-bezel').boundingBox();
  expect(portraitBox).toBeTruthy();
  expect(portraitBox!.height).toBeGreaterThan(portraitBox!.width * 1.8);
  if (qaDir) {
    fs.mkdirSync(qaDir, { recursive: true });
    await pane.screenshot({ path: path.join(qaDir, 'device-android-dark.png') });
  }

  // Run WCAG 2.2 AA check on redesigned Device pane in dark mode.
  const darkAxe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(darkAxe.violations).toEqual([]);

  // Rotate to landscape while screenshot polling keeps reporting rotation=0: frame must stay landscape.
  activeAndroidFrame = { b64: renderedFrames.androidLandscape, width: 1080, height: 2340 };
  await pane.getByRole('button', { name: 'Rotate' }).click();
  await expect(pane.locator('.device-mockup.landscape')).toBeVisible();
  await expect(pane.locator('img.device-img')).toHaveAttribute('src', new RegExp(renderedFrames.androidLandscape.slice(0, 48)));
  await expect(pane.locator('.device-mockup.landscape')).toBeVisible();
  const landscapeBox = await pane.locator('.device-bezel').boundingBox();
  expect(landscapeBox).toBeTruthy();
  expect(landscapeBox!.width).toBeGreaterThan(landscapeBox!.height * 1.8);
  if (qaDir) {
    await pane.screenshot({ path: path.join(qaDir, 'device-android-landscape.png') });
  }
  await pane.getByRole('button', { name: 'Rotate' }).click();
  await expect(pane.locator('.device-mockup.portrait')).toBeVisible();

  // Switch to iOS Simulator frame with Dynamic Island.
  await pane.getByRole('tab', { name: 'iOS' }).click();
  await expect(pane.locator('.device-mockup[data-platform="ios"]')).toBeVisible();
  await expect(pane.locator('.device-dynamic-island')).toBeVisible();
  await expect(pane.locator('img.device-img')).toHaveAttribute('src', new RegExp(renderedFrames.iosPortrait.slice(0, 48)));
  const iosAxe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(iosAxe.violations).toEqual([]);
  if (qaDir) {
    await pane.screenshot({ path: path.join(qaDir, 'device-ios-dark.png') });
  }

  // Light theme check + Logs drawer capture (switching back must clear old iOS frame and show fresh Android frame).
  activeAndroidFrame = { b64: renderedFrames.androidPortrait, width: 1080, height: 2340 };
  await pane.getByRole('tab', { name: 'Android' }).click();
  await expect(pane.locator('img.device-img')).toHaveAttribute('src', new RegExp(renderedFrames.androidPortrait.slice(0, 48)));
  await pane.getByRole('button', { name: 'Logs' }).click();
  await expect(pane.getByRole('complementary', { name: 'Device logs' })).toBeVisible();
  await page.evaluate(() => {
    document.documentElement.dataset.theme = 'light';
  });
  const lightAxe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(lightAxe.violations).toEqual([]);
  if (qaDir) {
    await page.waitForTimeout(100);
    await pane.screenshot({ path: path.join(qaDir, 'device-android-light-logs.png') });
  }
});

test('phone (390px): Overview Back button closes Overview cleanly without opening hidden sidebar', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/app/app.js', (route) => route.fulfill({
    path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
    contentType: 'text/javascript',
  }));
  await page.route('**/app/app.css', (route) => route.fulfill({
    path: path.resolve(__dirname, '../app-ui/app.css'),
    contentType: 'text/css',
  }));

  await openApp();
  await page.getByRole('button', { name: 'Show sidebar' }).click();
  await page.locator('.chat-row').first().click();

  const workspace = page.locator('.chat-workspace');
  const sidebarShell = page.locator('#app-sidebar-shell');
  await expect(sidebarShell).toHaveAttribute('data-collapsed', 'true');

  // Open Overview sheet on mobile.
  await page.getByRole('button', { name: 'Show overview' }).click();
  await expect(workspace).toHaveAttribute('data-overview', 'true');
  await expect(page.getByRole('complementary', { name: 'Overview' })).toBeVisible();

  // Verify Overview fills down to viewport bottom without the hidden bottom tab gap.
  const ovBox = await page.getByRole('complementary', { name: 'Overview' }).boundingBox();
  expect(ovBox).not.toBeNull();
  expect(Math.round((ovBox!.y + ovBox!.height))).toBeGreaterThanOrEqual(840);

  const qaDir = process.env.NOYCE_DEVICE_QA_DIR;
  if (qaDir) {
    fs.mkdirSync(qaDir, { recursive: true });
    await page.waitForTimeout(300);
    await page.screenshot({ path: path.join(qaDir, 'mobile-overview-back-390.png') });
  }

  // Clicking top-left Back button closes Overview back to Chat (and keeps sidebar collapsed!).
  const backToChatBtn = page.locator('.titlebar').getByRole('button', { name: 'Back to chat' });
  await expect(backToChatBtn).toBeVisible();
  await backToChatBtn.click();

  await expect(workspace).toHaveAttribute('data-overview', 'false');
  await expect(sidebarShell).toHaveAttribute('data-collapsed', 'true');

  // Next click ("Back to chats") opens the chat list cleanly.
  await page.locator('.titlebar').getByRole('button', { name: 'Back to chats' }).click();
  await expect(sidebarShell).toHaveAttribute('data-collapsed', 'false');
});
