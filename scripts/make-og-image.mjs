#!/usr/bin/env node
// Renders web/public/og-image.png (1200x630) from the self-hosted font and mark, so the social image
// follows web/public/og-image-spec.md and stays in step with the site's headline.
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';

const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('playwright');
const pub = fileURLToPath(new URL('../web/public/', import.meta.url));
const font = readFileSync(path.join(pub, 'fonts', 'inter-variable.woff2')).toString('base64');
const mark = readFileSync(path.join(pub, 'gnomcode-mark.svg')).toString('base64');
const html = `<!doctype html><meta charset="utf-8"><style>
@font-face{font-family:Inter;src:url(data:font/woff2;base64,${font});font-weight:100 900}
*{box-sizing:border-box;margin:0}body{width:1200px;height:630px;background:#070708;color:#f4f4f5;font-family:Inter,sans-serif;padding:64px;display:flex;flex-direction:column;justify-content:space-between}
.brand{display:flex;align-items:center;gap:16px;font-size:30px;font-weight:600}.brand img{width:44px;height:44px}
h1{font-size:78px;line-height:1.05;letter-spacing:-.03em;font-weight:650;max-width:980px}
.row{display:flex;gap:28px;font-size:30px;color:#a1a1aa;font-weight:500}.row span+span:before{content:"\\00b7";margin-right:28px;color:#52525b}
</style><div class="brand"><img src="data:image/svg+xml;base64,${mark}" alt="">gnomcode</div>
<h1>When one AI coding agent runs out, keep going in another.</h1>
<div class="row"><span>Claude Code</span><span>Codex</span><span>Antigravity</span></div>`;
const browser = await chromium.launch({ headless: true, executablePath: process.env.GNOMCODE_TEST_BROWSER });
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.setContent(html);
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: path.join(pub, 'og-image.png') });
await browser.close();
console.log('wrote', pathToFileURL(path.join(pub, 'og-image.png')).href);
