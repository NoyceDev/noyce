#!/usr/bin/env node
// Renders the pictures for GitHub, X, Discord and the rest into docs/brand/social, from the mark, Jake's own
// drawings (docs/brand/jake), the self-hosted fonts and the site's app pictures. The link preview is also the site's
// web/public/og-image.png.
// node scripts/make-brand-kit.mjs [name...]   only the pictures whose file name contains one of the names
import { createRequire } from 'node:module';
import { copyFileSync, mkdirSync, readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const root = new URL('../', import.meta.url);
const text = (path) => readFileSync(new URL(path, root), 'utf8');
const data = (path, type) => `data:${type};base64,${readFileSync(new URL(path, root)).toString('base64')}`;
const { productName, description } = JSON.parse(text('web/branding.json'));
const LIME = '#C9F24B', LEAF = '#8CB518', MOSS = '#4C650C', CREAM = '#F5EEE5';
const markPath = text('web/public/noyce-mark.svg').match(/ d="([^"]+)"/)[1];
const mark = (size, fill = LIME) => `<svg width="${size}" height="${size}" viewBox="24 24 208 208" style="flex:none"><path fill="${fill}" d="${markPath}"/></svg>`;
const jakes = Object.fromEntries(readdirSync(new URL('docs/brand/jake/', root)).map((file) => [file.replace('.svg', ''), text(`docs/brand/jake/${file}`)]));
const app = (name) => data(`web/public/media/landing/${name}.webp`, 'image/webp');

const at = (x, y, w, h, inner = '', style = '') => `<div style="position:absolute;left:${x}px;top:${y}px;width:${w}px;${h === null ? '' : `height:${h}px;`}${style}">${inner}</div>`;
const brand = (x, y, size) => at(x, y, size * 6, size, `${mark(size)}<b style="font:600 ${size * 0.86}px/1 Geist;letter-spacing:-.02em">${productName}</b>`, `display:flex;align-items:center;gap:${size * 0.34}px`);
const head = (x, y, w, size, lines, style = '') => at(x, y, w, null, lines.join('<br>'), `font:500 ${size}px/1 Geist;letter-spacing:-.045em;white-space:nowrap;${style}`);
const line = (x, y, w, size, words, style = '') => at(x, y, w, null, words, `font:400 ${size}px/1.4 Inter;color:#c8c2b9;text-wrap:balance;${style}`);

/** Grass: a row of blades with a base under it. The same numbers every time, so a picture never changes by itself. */
function grass(w, h, { blade = h * 0.45, fill = LIME, seed = 7, gap = blade * 0.24 } = {}) {
  let n = seed;
  const next = () => (n = (n * 16807) % 2147483647) / 2147483647;
  let d = `M0 ${h}V${blade}`;
  for (let x = -gap; x < w + gap; x += gap * (0.7 + next() * 0.6)) {
    const tall = blade * (0.35 + next() * 0.6), lean = (next() - 0.5) * blade * 0.5, wide = gap * (0.9 + next() * 0.5);
    d += `L${x.toFixed(1)} ${blade}Q${(x + lean * 0.2).toFixed(1)} ${(blade - tall * 0.6).toFixed(1)} ${(x + wide / 2 + lean).toFixed(1)} ${(blade - tall).toFixed(1)}Q${(x + wide * 0.8 + lean * 0.3).toFixed(1)} ${(blade - tall * 0.5).toFixed(1)} ${(x + wide).toFixed(1)} ${blade}`;
  }
  return `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" style="display:block"><path fill="${fill}" d="${d}V${h}Z"/></svg>`;
}
/** Jakes standing in the grass. `who` is [name, x, size]; `ground` is how much of the picture's bottom is grass. */
function meadow(w, h, ground, who, blade = ground * 0.62, seed = 7) {
  const top = h - ground;
  return at(0, top - blade * 0.72, w, ground * 2, grass(w, ground * 2, { blade, fill: MOSS, seed: seed + 11 }))
    + at(0, top - blade * 0.42, w, ground * 2, grass(w, ground * 2, { blade, fill: LEAF, seed: seed + 5 }))
    + who.map(([name, x, size, lift = 0]) => at(x, top - size * 0.83 + blade * 0.62 - lift, size, size * 280 / 300, jakes[name].replace('<svg ', '<svg width="100%" height="100%" '))).join('')
    + at(0, top, w, ground * 1.7, grass(w, ground * 1.7, { blade: blade * 0.8, seed }));
}
/** The app on a lime field whose edge leans 20 degrees, like the cuts in the mark. */
function appField(w, h, x, picture, { ax, ay, aw }) {
  const lean = h * Math.tan(20 * Math.PI / 180);
  return at(0, 0, w, h, '', `background:${LIME};clip-path:polygon(${x}px 0,100% 0,100% 100%,${x + lean}px 100%)`)
    + at(ax, ay, aw, aw * 0.625, '', `background:#000 url(${picture}) 0 0/cover;border-radius:${aw * 0.016}px;box-shadow:0 0 0 ${aw * 0.006}px #000,0 ${aw * 0.03}px ${aw * 0.07}px rgba(20,30,0,.45)`);
}
const PAY = ['You pay for all of them.', 'Use all of them.'], GRASS = ['Touch grass.', 'Jake’s got the code.'];

/** Every picture: [file, width, height, scale, contents]. */
const PICTURES = [];
const add = (file, w, h, inner, scale = 1, back = '#000') => PICTURES.push({ file, w, h, scale, inner, back });

// Links and posts about the product.
const share = (w, h) => {
  const u = w / 1280;
  return appField(w, h, 720 * u, app('checkout'), { ax: 830 * u, ay: h / 2 - 200 * u, aw: 720 * u })
    + brand(64 * u, 60 * u, 40 * u) + head(64 * u, h / 2 - 124 * u, 700 * u, 86 * u, ['You pay for', 'all of them.', 'Use all of them.'])
    + line(64 * u, h - 118 * u, 470 * u, 23 * u, `${description}.`);
};
add('github-social-preview-1280x640', 1280, 640, share(1280, 640));
add('link-preview-1200x630', 1200, 630, share(1200, 630));
add('x-post-1600x900', 1600, 900, share(1600, 900));

// Headers. X hides the bottom left behind the profile picture and can cut 60 px off the top and bottom.
add('x-header-1500x500', 1500, 500, head(84, 92, 700, 84, GRASS) + line(86, 278, 680, 20, `${description}.`)
  + meadow(1500, 500, 92, [['builder', 700, 215], ['reviewer', 1262, 200], ['bouncer', 880, 270], ['assistant', 1100, 210]]), 2);
add('discord-server-banner-960x540', 960, 540, at(0, 116, 960, null, GRASS.join('<br>'), 'font:500 82px/1 Geist;letter-spacing:-.045em;text-align:center')
  + meadow(960, 540, 104, [['builder', 40, 190], ['detective', 216, 196], ['bouncer', 372, 230], ['reviewer', 566, 196], ['morning', 742, 190]]), 2);
add('discord-invite-background-1920x1080', 1920, 1080, brand(72, 64, 52)
  + meadow(1920, 1080, 170, [['builder', 60, 330], ['detective', 340, 300], ['bouncer', 1270, 360], ['reviewer', 1580, 310]]));
add('discord-event-cover-800x320', 800, 320, head(44, 44, 480, 60, GRASS) + meadow(800, 320, 62, [['bouncer', 560, 200]]), 2);
add('discord-profile-banner-680x240', 680, 240, meadow(680, 240, 60, [['builder', 216, 130], ['bouncer', 350, 160], ['assistant', 516, 130]]) + brand(36, 34, 40), 2);
// YouTube shows only the middle 1235 x 338 on phones, and the whole picture on a TV.
add('youtube-banner-2560x1440', 2560, 1440, head(690, 600, 800, 88, GRASS) + line(694, 786, 460, 21, `${description}.`)
  + meadow(2560, 1440, 556, [['detective', 150, 290], ['builder', 400, 260], ['bouncer', 1500, 330], ['reviewer', 1950, 270], ['morning', 2210, 290]], 74));
// LinkedIn covers the bottom left of both with the logo or the photo.
add('linkedin-company-cover-1128x191', 1128, 191, head(300, 36, 500, 47, GRASS) + meadow(1128, 191, 36, [['builder', 742, 96], ['bouncer', 846, 122], ['reviewer', 978, 98]]), 2);
add('linkedin-personal-cover-1584x396', 1584, 396, head(430, 70, 600, 70, GRASS) + line(432, 226, 460, 21, `${description}.`)
  + meadow(1584, 396, 70, [['builder', 1024, 170], ['bouncer', 1180, 220], ['reviewer', 1384, 172]]), 2);
// Phones cut Facebook's cover to its middle.
add('facebook-cover-851x315', 851, 315, head(130, 44, 420, 54, GRASS) + meadow(851, 315, 62, [['builder', 410, 104], ['bouncer', 530, 156]]), 2);
add('reddit-banner-1920x384', 1920, 384, head(330, 84, 700, 84, GRASS) + meadow(1920, 384, 74, [['builder', 1130, 180], ['bouncer', 1300, 240], ['reviewer', 1530, 190]]));
add('bluesky-mastodon-header-1500x500', 1500, 500, head(84, 92, 700, 84, GRASS) + line(86, 278, 680, 20, `${description}.`)
  + meadow(1500, 500, 92, [['detective', 700, 210], ['bouncer', 880, 270], ['morning', 1120, 215]]), 2);
add('google-play-feature-1024x500', 1024, 500, head(64, 130, 560, 74, GRASS) + brand(64, 54, 36) + meadow(1024, 500, 92, [['bouncer', 700, 260]]));

// Posts.
add('square-post-1080x1080', 1080, 1080, brand(72, 72, 52) + head(72, 210, 900, 132, ['Touch grass.', 'Jake’s got', 'the code.'])
  + meadow(1080, 1080, 190, [['builder', 40, 290], ['bouncer', 340, 400], ['reviewer', 740, 290]]));
add('portrait-post-1080x1350', 1080, 1350, brand(72, 72, 52) + head(72, 200, 900, 116, PAY.flatMap((it) => it === PAY[0] ? ['You pay for', 'all of them.'] : [it]))
  + at(0, 820, 1080, 530, '', `background:${LIME}`)
  + at(72, 666, 936, 585, '', `background:#000 url(${app('checkout')}) 0 0/cover;border-radius:18px;box-shadow:0 0 0 1px #2c2c2c,0 30px 70px rgba(20,30,0,.5)`));
add('story-1080x1920', 1080, 1920, brand(90, 270, 56) + head(90, 420, 900, 136, ['Touch grass.', 'Jake’s got', 'the code.']) + line(94, 870, 760, 38, `${description}.`)
  + meadow(1080, 1920, 420, [['builder', 24, 300], ['bouncer', 310, 440], ['reviewer', 756, 300]], 118));
add('youtube-thumbnail-1280x720', 1280, 720, head(64, 90, 800, 126, ['Touch grass.', 'Jake’s got', 'the code.']) + meadow(1280, 720, 130, [['bouncer', 800, 430]]));

// Profile pictures: a full square, because every site cuts its own corners or a circle.
const face = (size, ground, n) => at(0, 0, size, size, mark(size * 0.54, n), `background:${ground};display:grid;place-items:center`);
add('profile-picture-1024', 1024, 1024, face(1024, '#000', LIME));
add('profile-picture-lime-1024', 1024, 1024, face(1024, LIME, '#000'), 1, LIME);
add('profile-picture-400', 400, 400, face(400, '#000', LIME));
add('product-hunt-thumbnail-240', 240, 240, face(240, '#000', LIME));

const out = new URL('docs/brand/social/', root);
mkdirSync(out, { recursive: true });
const wanted = process.argv.slice(2);
const font = (name, file) => `@font-face{font-family:${name};src:url(${data(`web/public/fonts/${file}`, 'font/woff2')});font-weight:100 900}`;
const css = `${font('Geist', 'geist-variable.woff2')}${font('Inter', 'inter-variable.woff2')}*{box-sizing:border-box;margin:0}body{position:relative;overflow:hidden;color:${CREAM}}`;
const todo = PICTURES.filter(({ file }) => !wanted.length || wanted.some((it) => file.includes(it)));
const browser = await chromium.launch({ executablePath: process.env.NOYCE_TEST_BROWSER });
const shoot = async (list) => { for (const { file, w, h, scale, inner, back } of list) {
  const page = await browser.newPage({ viewport: { width: w, height: h }, deviceScaleFactor: scale });
  await page.setContent(`<!doctype html><meta charset="utf-8"><style>${css}body{width:${w}px;height:${h}px;background:${back}}</style>${inner}`);
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: fileURLToPath(new URL(`${file}.png`, out)) });
  await page.close();
} };
await Promise.all([0, 1, 2, 3].map((n) => shoot(todo.filter((_, i) => i % 4 === n))));
await browser.close();
if (todo.some(({ file }) => file.startsWith('link-preview'))) copyFileSync(new URL('link-preview-1200x630.png', out), new URL('web/public/og-image.png', root));
console.log(`${todo.length} pictures in docs/brand/social`);
