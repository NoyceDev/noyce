import { test } from '@playwright/test';
import { mkdir } from 'node:fs/promises';
import { BASE } from './lib';

// Website stills from the demo, as PNG in NOYCE_README_OUT/screens (converted to web/public/screens/*.webp
// afterwards): the hero shots at 2x, and chat, Insights and phone shots in dark and light.
const OUT = `${process.env.NOYCE_README_OUT || './readme-record/out'}/screens`;
type Shot = { name: string; width: number; height: number; scale: number; theme: 'dark' | 'light'; view: 'chat' | 'insights' };
const SHOTS: Shot[] = [
  { name: 'heat-chat', width: 1280, height: 800, scale: 1.875, theme: 'dark', view: 'chat' },
  { name: 'heat-insights', width: 1280, height: 800, scale: 1.875, theme: 'dark', view: 'insights' },
  { name: 'heat-phone-chat', width: 390, height: 844, scale: 2, theme: 'dark', view: 'chat' },
  ...(['dark', 'light'] as const).flatMap((theme): Shot[] => [
    { name: `chat-${theme}`, width: 1280, height: 800, scale: 1, theme, view: 'chat' },
    { name: `insights-${theme}`, width: 1280, height: 800, scale: 1, theme, view: 'insights' },
    { name: `phone-chat-${theme}`, width: 390, height: 800, scale: 1, theme, view: 'chat' },
    { name: `phone-insights-${theme}`, width: 390, height: 800, scale: 1, theme, view: 'insights' },
  ]),
];

test('screens', async ({ browser }) => {
  test.setTimeout(180_000);
  await mkdir(OUT, { recursive: true });
  for (const shot of SHOTS) {
    const phone = shot.width < 700;
    const context = await browser.newContext({ viewport: { width: shot.width, height: shot.height }, deviceScaleFactor: shot.scale, colorScheme: shot.theme, hasTouch: phone });
    const page = await context.newPage();
    await page.clock.setFixedTime(new Date('2026-12-05T10:30:00'));
    await page.goto(`${BASE}/demo?theme=${shot.theme}`);
    await page.getByText('What are we building today?').waitFor();
    if (shot.view === 'chat') {
      if (phone) await page.getByRole('button', { name: /Continue "Build the checkout/ }).click();
      else await page.getByText('Build the checkout flow').first().click();
    } else {
      if (phone) {
        // The phone reaches Insights from its Settings tab.
        await page.getByRole('button', { name: 'Settings' }).last().click();
        await page.getByRole('button', { name: /Insights/ }).first().click();
      } else await page.getByRole('button', { name: 'Insights' }).first().click();
    }
    await page.waitForTimeout(1500);
    await page.mouse.move(-10, -10);
    await page.screenshot({ path: `${OUT}/${shot.name}.png` });
    await context.close();
  }
});
