import { mkdir } from 'node:fs/promises';
import { test } from '@playwright/test';
import { BASE } from './lib';

// The pictures the homepage shows in its laptops and phones until the app in them is running
// (components/landing/AppFrame.tsx), as PNG in NOYCE_README_OUT/landing. Convert to web/public/media/landing/*.webp:
// ffmpeg -i checkout.png -quality 82 checkout.webp
const OUT = `${process.env.NOYCE_README_OUT || './readme-record/out'}/landing`;
const SHOTS = [
  { chat: 'checkout', query: '', phone: 737 },
  { chat: 'pipeline', query: '', phone: 772 },
  { chat: 'flaky', query: '&beside=pipeline', phone: 737 },
];

for (const { chat, query, phone } of SHOTS) {
  for (const [name, width, height] of [[chat, 1040, 650], [`${chat}-phone`, 393, phone]] as const) {
    test(name, async ({ browser }) => {
      await mkdir(OUT, { recursive: true });
      const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 2 });
      await page.goto(`${BASE}/demo?theme=black&chat=${chat}${query}`);
      await page.locator('textarea').first().waitFor();
      await page.waitForTimeout(2500);
      await page.screenshot({ path: `${OUT}/${name}.png` });
      await page.close();
    });
  }
}
