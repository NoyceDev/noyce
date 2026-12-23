import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import type { Page, Route } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { test, expect, setTheme } from './fixtures';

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

  // A screenshot opens as a picture, where a part of it can be sent to the agent.
  await pane.getByRole('button', { name: /screenshot/i }).click();
  const picture = page.getByRole('dialog', { name: 'Device screen.png' });
  await expect(picture.getByRole('button', { name: 'Select area' })).toBeVisible();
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
  await setTheme(page, 'dark');
  await expect(pane.locator('img.device-img')).toHaveAttribute('src', new RegExp(renderedFrames.androidPortrait.slice(0, 48)));
  const portraitBox = await pane.locator('.device-bezel').boundingBox();
  expect(portraitBox).toBeTruthy();
  expect(portraitBox!.height).toBeGreaterThan(portraitBox!.width * 1.8);
  // The pane fills its slot and keeps the phone and its dock centered, wide or narrow.
  for (const width of [1440, 820]) {
    await page.setViewportSize({ width, height: 844 });
    const slot = (await page.locator('[data-pane="device"]').boundingBox())!;
    const box = (await pane.boundingBox())!;
    // The slot draws a 1 px border on each side; the pane fills what is inside it.
    const inner = await page.locator('[data-pane="device"]').evaluate((el) => el.clientWidth);
    expect(Math.abs(box.width - inner)).toBeLessThan(1);
    const center = slot.x + slot.width / 2;
    for (const part of ['.device-bezel', '.device-nav-dock']) {
      const partBox = (await pane.locator(part).boundingBox())!;
      expect(Math.abs(partBox.x + partBox.width / 2 - center)).toBeLessThan(2);
      expect(partBox.x + partBox.width).toBeLessThanOrEqual(slot.x + slot.width + 1);
    }
  }
  await page.setViewportSize({ width: 1440, height: 844 });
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
  await setTheme(page, 'light');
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
  // Icon-only bar buttons carry their name as text too: Android's WebView reported them unnamed.
  await expect(page.locator('.titlebar .sidebar-toggle')).toContainText('Show sidebar');
  await expect(page.getByTestId('activity-toggle')).toContainText('Show activity');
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

// Serve the console built from this checkout and force the screenshot path (no WebCodecs).
async function useWorktreeConsole(page: Page) {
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
}

type Reply = Record<string, unknown> | ((body: Record<string, unknown>) => Record<string, unknown>);

/** Answers device commands from `replies` (by type), records each one, and lets the rest through. */
async function mockDevices(page: Page, replies: Record<string, Reply>) {
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route: Route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const reply = replies[String(body.type)];
    if (!reply) return route.continue();
    sent.push(body);
    return route.fulfill({ json: typeof reply === 'function' ? reply(body) : reply });
  });
  return sent;
}

const SCREENSHOT = { type: 'android_action_ack', action: 'screenshot', png_base64: ONE_PIXEL_PNG_B64, width: 1080, height: 1920, rotation: 0 };
const NO_ANDROID = { type: 'android_devices', devices: [], default_serial: null };
const NO_IOS = { type: 'ios_simulators', supported: false, simulators: [], unavailable: 'iOS Simulator requires macOS with Xcode. Switch to a paired Mac host in Remote as fallback.' };
const READY = { type: 'device_readiness', items: [{ id: 'adb_found', label: 'ADB installed', state: 'ok' }, { id: 'device_authorized', label: 'USB debugging authorized', state: 'ok' }] };

async function openDevicePane(page: Page, openApp: (hash?: string) => Promise<void>) {
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Device\b/ }).click();
  const pane = page.getByRole('region', { name: 'Device' });
  await expect(pane).toBeVisible();
  return pane;
}

test('Overview has one device entry, the Device row', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await expect(overview.getByRole('button', { name: /^Device/ })).toHaveCount(1);
  await expect(overview.getByRole('button', { name: /^Device\b/ })).toBeVisible();
});

test('android: the pane picks the default emulator, reads its logs and passes axe', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  await mockDevices(page, {
    android_devices: {
      type: 'android_devices',
      default_serial: 'emulator-5554',
      devices: [
        { serial: 'R5CT12345', state: 'device', kind: 'device', model: 'Pixel 7' },
        { serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'sdk_gphone64' },
      ],
    },
    ios_simulators: NO_IOS,
    device_readiness: READY,
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => (body.action === 'logs'
      ? { type: 'android_action_ack', serial: body.serial, action: 'logs', lines: ['I/ActivityManager: Displayed dev.gnomcode.app'], note: 'No app is picked, so these are the logs of the app in front (dev.gnomcode.app).' }
      : { ...SCREENSHOT, serial: body.serial }),
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByRole('combobox', { name: 'Android device' })).toContainText('emulator-5554');
  await pane.getByRole('button', { name: 'Logs' }).click();
  await expect(pane.getByRole('complementary', { name: 'Device logs' })).toContainText('Displayed dev.gnomcode.app');
  await expect(pane.getByRole('complementary', { name: 'Device logs' })).toContainText('logs of the app in front');

  const axe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('ios: off macOS the pane says the simulator needs a Mac', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  await mockDevices(page, { android_devices: NO_ANDROID, ios_simulators: NO_IOS, device_readiness: READY });
  const pane = await openDevicePane(page, openApp);
  await pane.getByRole('tab', { name: 'iOS', exact: true }).click();
  await expect(pane.getByText('iOS Simulator requires macOS', { exact: true })).toBeVisible();
  await expect(pane.getByText(/paired Mac host in Remote/i)).toBeVisible();

  const axe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('the pane has no Desktop tab, since window capture is not available', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  await mockDevices(page, { android_devices: NO_ANDROID, ios_simulators: NO_IOS, device_readiness: READY });
  const pane = await openDevicePane(page, openApp);
  const platforms = pane.getByRole('tablist', { name: 'Device platform' });
  await expect(platforms.getByRole('tab')).toHaveText(['Android', 'iOS']);
  await expect(pane.getByRole('button', { name: 'Capture window' })).toHaveCount(0);
});

test('with no device connected, Open setup guide shows how to connect one', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  const sent = await mockDevices(page, {
    android_devices: NO_ANDROID,
    ios_simulators: NO_IOS,
    device_readiness: {
      type: 'device_readiness',
      items: [
        { id: 'adb_found', label: 'ADB installed', state: 'ok' },
        { id: 'device_present', label: 'Device connected', state: 'missing', fix: 'Plug in a phone with USB debugging on, or start an emulator.' },
      ],
    },
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByText('No device connected', { exact: true })).toBeVisible();
  await pane.getByRole('button', { name: 'Open setup guide' }).click();
  const setup = pane.getByRole('complementary', { name: 'Device setup and readiness' });
  await expect(setup).toContainText('Plug in a phone with USB debugging on');
  await expect(setup.getByText('Connect a device', { exact: true })).toBeVisible();
  await setup.getByRole('tab', { name: 'Wi-Fi' }).click();
  await expect(setup.getByRole('button', { name: 'Show QR code' })).toBeVisible();
  await setup.getByRole('tab', { name: 'Pairing code' }).click();
  await expect(setup.getByRole('textbox', { name: 'Pairing code' })).toBeVisible();
  await expect(setup.getByRole('link', { name: /Learn more/ })).toHaveAttribute('href', 'https://noyce.dev/docs/devices-and-targets');
  expect(sent.find((c) => c.type === 'device_readiness')).toMatchObject({ kind: 'android' });
  expect(sent.find((c) => c.type === 'device_readiness')?.device_id).toBeUndefined();

  const axe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('Wi-Fi: pairing with a QR code shows the code, says each step and connects the phone', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  const phone = { serial: '192.168.1.5:42905', state: 'device', kind: 'device', model: 'Redmi', wireless: true };
  let paired = false;
  const steps = ['waiting', 'found', 'paired', 'connected'];
  const sent = await mockDevices(page, {
    android_devices: () => ({ type: 'android_devices', devices: paired ? [phone] : [], default_serial: null }),
    ios_simulators: NO_IOS,
    device_readiness: { type: 'device_readiness', items: [{ id: 'device_present', label: 'Device connected', state: 'missing', fix: 'Pair over Wi-Fi.' }] },
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => {
      if (body.action === 'qr_pair_start') return { type: 'android_action_ack', action: 'qr_pair_start', name: 'noyce-abc123', svg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29"><rect width="29" height="29" fill="#fff"/></svg>' };
      if (body.action === 'qr_pair_poll') {
        const state = steps.shift() ?? 'connected';
        if (state === 'connected') paired = true;
        return { type: 'android_action_ack', action: 'qr_pair_poll', name: body.name, state, ...(state === 'connected' ? { serial: phone.serial } : {}) };
      }
      return { ...SCREENSHOT, serial: body.serial };
    },
  });
  const pane = await openDevicePane(page, openApp);
  await pane.getByRole('button', { name: 'Open setup guide' }).click();
  const setup = pane.getByRole('complementary', { name: 'Device setup and readiness' });
  await setup.getByRole('tab', { name: 'Wi-Fi' }).click();
  await setup.getByRole('button', { name: 'Show QR code' }).click();
  await expect(setup.getByRole('img', { name: /QR code to scan/ })).toBeVisible();
  await expect(setup.getByRole('status')).toHaveText('Waiting for the phone to scan...');
  await expect(setup.getByRole('status')).toHaveText('Pairing...');
  await expect(pane.getByRole('combobox', { name: 'Android device' })).toContainText('192.168.1.5:42905', { timeout: 15000 });
  await expect(setup.getByRole('img', { name: /QR code to scan/ })).toHaveCount(0);
  const polls = sent.filter((c) => c.action === 'qr_pair_poll');
  expect(polls.every((c) => c.name === 'noyce-abc123')).toBe(true);
  expect(JSON.stringify(sent)).not.toContain('password');

  const axe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('Wi-Fi: a failed QR pairing says why, and Cancel ends the flow on the daemon', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  let fail = false;
  const sent = await mockDevices(page, {
    android_devices: NO_ANDROID,
    ios_simulators: NO_IOS,
    device_readiness: READY,
    android_action: (body) => {
      if (body.action === 'qr_pair_start') return { type: 'android_action_ack', action: 'qr_pair_start', name: 'noyce-x', svg: '<svg xmlns="http://www.w3.org/2000/svg"/>' };
      if (body.action === 'qr_pair_poll') return fail
        ? { type: 'error', message: 'The phone did not appear within 90 seconds. Use Pair device with pairing code instead.' }
        : { type: 'android_action_ack', action: 'qr_pair_poll', state: 'waiting' };
      return { type: 'android_action_ack', action: body.action };
    },
  });
  const pane = await openDevicePane(page, openApp);
  await pane.getByRole('button', { name: 'Open setup guide' }).click();
  const setup = pane.getByRole('complementary', { name: 'Device setup and readiness' });
  await setup.getByRole('tab', { name: 'Wi-Fi' }).click();
  await setup.getByRole('button', { name: 'Show QR code' }).click();
  await setup.getByRole('button', { name: 'Cancel' }).click();
  await expect.poll(() => sent.find((c) => c.action === 'qr_pair_cancel')).toMatchObject({ name: 'noyce-x' });
  await expect(setup.getByRole('button', { name: 'Show QR code' })).toBeVisible();
  fail = true;
  await setup.getByRole('button', { name: 'Show QR code' }).click();
  await expect(pane.getByText(/did not appear within 90 seconds/)).toBeVisible();
  await expect(setup.getByRole('button', { name: 'Show QR code' })).toBeVisible();
});

test('a Wi-Fi device can be disconnected from Setup and the pane falls back to no device', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  let connected = true;
  const phone = { serial: '192.168.1.5:42905', state: 'device', kind: 'device', model: 'Redmi', wireless: true };
  const sent = await mockDevices(page, {
    android_devices: () => ({ type: 'android_devices', devices: connected ? [phone] : [], default_serial: connected ? phone.serial : null }),
    ios_simulators: NO_IOS,
    device_readiness: READY,
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => {
      if (body.action === 'disconnect') {
        connected = false;
        return { type: 'android_action_ack', action: 'disconnect', output: `disconnected ${body.host}` };
      }
      return { ...SCREENSHOT, serial: body.serial };
    },
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByRole('combobox', { name: 'Android device' })).toContainText('192.168.1.5:42905');
  await pane.getByRole('button', { name: 'Setup', exact: true }).click();
  const setup = pane.getByRole('complementary', { name: 'Device setup and readiness' });
  const disconnect = setup.getByRole('button', { name: 'Disconnect' });
  await expect(disconnect).toHaveAttribute('title', /stays paired/);
  await disconnect.click();
  await expect.poll(() => sent.find((c) => c.action === 'disconnect')).toMatchObject({ host: '192.168.1.5:42905' });
  await expect(pane.getByText('No device connected', { exact: true })).toBeVisible();
});

test('a USB device offers no Disconnect', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  await mockDevices(page, {
    android_devices: { type: 'android_devices', devices: [{ serial: 'R5CT12345', state: 'device', kind: 'device', model: 'Pixel 7', wireless: false }], default_serial: 'R5CT12345' },
    ios_simulators: NO_IOS,
    device_readiness: READY,
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => ({ ...SCREENSHOT, serial: body.serial }),
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByRole('combobox', { name: 'Android device' })).toContainText('R5CT12345');
  await pane.getByRole('button', { name: 'Setup', exact: true }).click();
  await expect(pane.getByRole('complementary', { name: 'Device setup and readiness' })).toBeVisible();
  await expect(pane.getByRole('button', { name: 'Disconnect' })).toHaveCount(0);
});

test('the package hint follows the app in front and never offers the home screen', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  let front: string | null = null;
  await mockDevices(page, {
    android_devices: { type: 'android_devices', devices: [{ serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'Pixel 7' }], default_serial: 'emulator-5554' },
    ios_simulators: NO_IOS,
    device_readiness: { ...READY, foreground_app: null },
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => (body.action === 'foreground_app'
      ? { type: 'android_action_ack', action: 'foreground_app', serial: body.serial, foreground_app: front }
      : { ...SCREENSHOT, serial: body.serial }),
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByRole('combobox', { name: 'Android device' })).toContainText('emulator-5554');
  front = 'com.letterboxd.letterboxd';
  await expect(pane.getByRole('button', { name: 'Use com.letterboxd.letterboxd' })).toBeVisible({ timeout: 12000 });
  front = null;
  await expect(pane.getByRole('button', { name: /^Use com\./ })).toHaveCount(0, { timeout: 12000 });
});

test('Launch app sends the package on Android and the bundle ID on iOS, and Setup boots a simulator', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  const sent = await mockDevices(page, {
    android_devices: { type: 'android_devices', devices: [{ serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'Pixel 7' }], default_serial: 'emulator-5554' },
    ios_simulators: { type: 'ios_simulators', supported: true, simulators: [{ udid: 'SIM-1', name: 'iPhone 16', state: 'Shutdown', runtime: 'iOS 18' }] },
    device_readiness: (body) => (body.kind === 'ios'
      ? { type: 'device_readiness', items: [{ id: 'xcode_found', label: 'Xcode installed', state: 'ok' }, { id: 'simulator_booted', label: 'Simulator booted', state: 'missing', fix: 'Boot an iOS Simulator from Xcode or the Device pane.' }] }
      : READY),
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => (body.action === 'launch' ? { type: 'android_action_ack', serial: body.serial, action: 'launch', package: body.package } : SCREENSHOT),
    ios_action: (body) => (body.action === 'launch' ? { type: 'ios_action_ack', udid: body.udid, action: 'launch' } : { ...SCREENSHOT, type: 'ios_action_ack' }),
  });
  const pane = await openDevicePane(page, openApp);
  await expect(pane.getByRole('button', { name: 'Launch app' })).toHaveCount(0);
  await pane.getByRole('textbox', { name: 'App package name' }).fill('dev.example.app');
  await pane.getByRole('button', { name: 'Launch app' }).click();
  await expect.poll(() => sent.find((c) => c.type === 'android_action' && c.action === 'launch')).toMatchObject({ serial: 'emulator-5554', package: 'dev.example.app' });
  await expect(page.getByText('Launched dev.example.app.')).toBeVisible();

  await pane.getByRole('tab', { name: 'iOS', exact: true }).click();
  await pane.getByRole('textbox', { name: 'App bundle ID' }).fill('com.example.ios');
  await pane.getByRole('button', { name: 'Launch app' }).click();
  await expect.poll(() => sent.find((c) => c.type === 'ios_action' && c.action === 'launch')).toMatchObject({ udid: 'SIM-1', bundle_id: 'com.example.ios' });

  await pane.getByRole('button', { name: /^Setup/ }).click();
  await pane.getByRole('button', { name: 'Boot iPhone 16' }).click();
  await expect.poll(() => sent.find((c) => c.type === 'ios_action' && c.action === 'boot')).toMatchObject({ udid: 'SIM-1' });
});

test.describe('on Remote', () => {
  let fixture: Awaited<ReturnType<typeof componentFixture>>;
  test.beforeAll(async () => { fixture = await componentFixture('fixtures/device-remote.tsx'); });
  test.afterAll(async () => { await fixture?.dispose(); });
  test.beforeEach(async ({ page }) => {
    await page.route('http://device-remote.test/**', (route) => {
      const pathname = new URL(route.request().url()).pathname;
      if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
      if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
      return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html lang="en"><title>Device</title><link rel="stylesheet" href="/app.css"><main><div id="fixture"></div></main><script src="/fixture.js"></script></html>' });
    });
  });

  // Every control whose command the desktop refuses from Remote.
  const offered = async (page: Page) => {
    const found: string[] = [];
    for (const name of ['Logs', 'UI tree', 'Back', 'Home', 'Recents', 'Launch app', 'Open setup guide', 'Fix in Setup', 'Stop agent']) {
      if (await page.getByRole('button', { name, exact: true }).count()) found.push(name);
    }
    if (await page.getByRole('button', { name: /^Setup/ }).count()) found.push('Setup');
    return found;
  };
  const refusedSent = (page: Page) => page.evaluate(() => (window as unknown as { refused: string[] }).refused);

  test('the pane shows the screen and screenshots only, and says why', async ({ page }) => {
    await page.goto('http://device-remote.test/?scenario=device');
    const pane = page.getByRole('region', { name: 'Device' });
    await expect(pane.locator('img.device-img')).toBeVisible();
    // No app to bind or launch from here, so no field that would do nothing.
    await expect(pane.getByRole('textbox', { name: 'App package name' })).toHaveCount(0);
    await expect(pane.getByText(/From a phone or browser you can watch this device and take screenshots/)).toBeVisible();
    await expect(pane.getByRole('link', { name: /Learn more/ })).toHaveAttribute('href', 'https://noyce.dev/docs/devices-and-targets');
    expect(await offered(page)).toEqual([]);
    await pane.getByRole('button', { name: 'Screenshot' }).click();
    await expect(pane.getByRole('alert')).toHaveCount(0);
    expect(await refusedSent(page)).toEqual([]);

    const axe = await new AxeBuilder({ page }).include('.device-pane').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axe.violations).toEqual([]);
  });

  test('with no device, the pane does not offer a setup the desktop refuses', async ({ page }) => {
    await page.goto('http://device-remote.test/?scenario=none');
    const pane = page.getByRole('region', { name: 'Device' });
    await expect(pane.getByText('Connect a phone, emulator or simulator to the computer running Noyce.')).toBeVisible();
    expect(await offered(page)).toEqual([]);
    expect(await refusedSent(page)).toEqual([]);
  });

  test('an error does not point to a Setup it cannot open', async ({ page }) => {
    await page.goto('http://device-remote.test/?scenario=error');
    const pane = page.getByRole('region', { name: 'Device' });
    await expect(pane.getByRole('alert')).toContainText('device went away');
    expect(await offered(page)).toEqual([]);
  });
});

test('android: when live video falls back, the pane says why and reports it to the daemon', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  // Keep a stand-in VideoDecoder so the pane tries the video stream first.
  await page.addInitScript(() => {
    (window as unknown as { VideoDecoder: unknown }).VideoDecoder = class {
      state = 'unconfigured';
      configure() { this.state = 'configured'; }
      decode() {}
      close() { this.state = 'closed'; }
    };
  });
  await page.routeWebSocket(/\/api\/v1\/device\/stream/, (ws) => {
    ws.send(JSON.stringify({ type: 'fallback', reason: 'scrcpy-server on the phone stopped.' }));
  });
  const sent = await mockDevices(page, {
    android_devices: { type: 'android_devices', default_serial: 'emulator-5554', devices: [{ serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'sdk_gphone64' }] },
    ios_simulators: NO_IOS,
    device_readiness: READY,
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => ({ ...SCREENSHOT, serial: body.serial }),
  });
  const pane = await openDevicePane(page, openApp);
  const note = pane.getByRole('status').filter({ hasText: 'Live video unavailable' });
  await expect(note).toHaveText(/Live video unavailable: scrcpy-server on the phone stopped\. Showing screenshots\./);
  await expect(pane.getByRole('img', { name: 'Live device screen' })).toBeVisible();
  await expect.poll(() => sent.some((b) => b.type === 'device_readiness' && b.stream_error === 'scrcpy-server on the phone stopped.')).toBe(true);
});

test('a long device name is cut short before the toolbar buttons and shown whole in a tooltip', async ({ page, openApp }) => {
  await useWorktreeConsole(page);
  const label = 'Xiaomi 25062RN2DA Long Model Name · cd0e1313-with-a-long-serial (device)';
  await mockDevices(page, {
    android_devices: { type: 'android_devices', default_serial: 'cd0e1313-with-a-long-serial', devices: [{ serial: 'cd0e1313-with-a-long-serial', state: 'device', kind: 'device', model: 'Xiaomi 25062RN2DA Long Model Name' }] },
    ios_simulators: NO_IOS,
    device_readiness: READY,
    device_bind: (body) => ({ type: 'device_binding', session_id: body.session_id }),
    android_action: (body) => ({ ...SCREENSHOT, serial: body.serial }),
  });
  const pane = await openDevicePane(page, openApp);
  const picker = pane.getByRole('combobox', { name: 'Android device' });
  await expect(picker).toHaveAttribute('title', label);
  const value = picker.locator('.control-select-value');
  const valueBox = await value.boundingBox();
  const pickerBox = await picker.boundingBox();
  expect(valueBox && pickerBox).toBeTruthy();
  // The text stays inside its own box, so it can never draw over the buttons.
  expect(valueBox!.x + valueBox!.width).toBeLessThanOrEqual(pickerBox!.x + pickerBox!.width + 0.5);
  for (const name of ['Pause stream', 'Refresh devices', /^Setup/]) {
    const button = await pane.getByRole('button', { name }).first().boundingBox();
    expect(button).toBeTruthy();
    expect(pickerBox!.x + pickerBox!.width).toBeLessThanOrEqual(button!.x + 0.5);
  }
});
