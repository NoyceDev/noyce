#!/usr/bin/env node
// Renders web/public/og-image.png (1200x630) from the self-hosted font and mark, so the social image
// follows web/public/og-image-spec.md and stays in step with the site's headline.
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';

const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const pub = fileURLToPath(new URL('../web/public/', import.meta.url));
const display = readFileSync(path.join(pub, 'fonts', 'geist-variable.woff2')).toString('base64');
const body = readFileSync(path.join(pub, 'fonts', 'inter-variable.woff2')).toString('base64');
// The brand row draws the mark at 40 px, below the lanes' legible size, so it uses the solid cut.
const mark = readFileSync(path.join(pub, 'noyce-mark-small.svg')).toString('base64');
const name = JSON.parse(readFileSync(new URL('../web/branding.json', import.meta.url), 'utf8')).productName;
const html = `<!doctype html><meta charset="utf-8"><style>
@font-face{font-family:Geist;src:url(data:font/woff2;base64,${display});font-weight:100 900}
@font-face{font-family:Inter;src:url(data:font/woff2;base64,${body});font-weight:100 900}
*{box-sizing:border-box;margin:0}body{width:1200px;height:630px;background:#02080a;color:#f5eee5;font-family:Inter,sans-serif;padding:72px;display:flex;flex-direction:column;justify-content:space-between}
.brand{display:flex;align-items:center;gap:16px;font:600 32px/1 Geist,sans-serif;letter-spacing:-.02em}.brand img{width:40px;height:40px}
h1{font:500 96px/1 Geist,sans-serif;letter-spacing:-.048em}
p{margin-top:28px;font-size:30px;line-height:1.4;color:#c8c2b9;max-width:900px}
.row{display:flex;gap:28px;font-size:24px;color:#9c958c;font-weight:500}
</style><div class="brand"><img src="data:image/svg+xml;base64,${mark}" alt="">${name}</div>
<div><h1>Every coding agent,<br>at once.</h1><p>The open-source Agentic Development Environment for Claude Code, Codex, Antigravity and any coding CLI.</p></div>
<div class="row"><span>Windows</span><span>macOS</span><span>Linux</span><span>Android</span></div>`;
const browser = await chromium.launch({ headless: true, executablePath: process.env.NOYCE_TEST_BROWSER });
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.setContent(html);
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: path.join(pub, 'og-image.png') });
await browser.close();
console.log('wrote', pathToFileURL(path.join(pub, 'og-image.png')).href);
