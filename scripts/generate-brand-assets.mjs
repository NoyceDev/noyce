// Generate every platform mark from the approved SVG. Run after npm ci --prefix web.
// SHARP_FROM=<folder with node_modules/sharp> uses another sharp install (for example a Linux one
// when web/node_modules was installed on Windows).
import { createRequire } from 'node:module';
import { readFile, writeFile, mkdir, readdir, rm } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
const require = createRequire(process.env.SHARP_FROM
  ? pathToFileURL(`${process.env.SHARP_FROM}/package.json`)
  : new URL('../web/package.json', import.meta.url));
const sharp = require('sharp');
// Two finished app icons: `black` (a lime N on a black tile, the one in use) and `lime` (the same inverted).
// `node scripts/generate-brand-assets.mjs lime` switches every platform to the other one. Whichever is not in use
// is written to docs/brand/icon-<name>/. Splash screens are the lime N on the app canvas.
const LIME = '#C9F24B';
const BLACK = '#000000';
const STYLES = { black: { tile: BLACK, n: LIME }, lime: { tile: LIME, n: BLACK } };
const style = process.argv[2] ?? 'black';
if (!STYLES[style]) throw new Error(`Unknown icon style: ${style} (use black or lime)`);
const spare = style === 'black' ? 'lime' : 'black';
const root = new URL('../', import.meta.url);
const mark = await readFile(new URL('web/public/noyce-mark.svg', root), 'utf8');
const MARK_PATH = mark.match(/ d="([^"]+)"/)[1];
/** The mark alone, in one colour. */
const markAt = (px, fill = LIME) => sharp(Buffer.from(mark.replace(/fill="[^"]+"/, `fill="${fill}"`)), { density: Math.min(2400, Math.max(72, px)) }).resize(px, px).png().toBuffer();
/** The app icon. `tile` is the tile's share of the box, `radius` its corner as a share of the tile (0 for platforms
 *  that cut the corners themselves), `glyph` the N's share of the tile. */
function iconSvg({ tile = 1, radius = 0.225, glyph = 0.69, look = style } = {}) {
  const { tile: ground, n } = STYLES[look];
  const t = 1024 * tile, o = (1024 - t) / 2, g = t * glyph / 256, m = (1024 - 256 * g) / 2;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">`
    + `<rect x="${o}" y="${o}" width="${t}" height="${t}" rx="${t * radius}" fill="${ground}"/>`
    + `<path fill="${n}" transform="translate(${m} ${m}) scale(${g})" d="${MARK_PATH}"/></svg>\n`;
}
const iconAt = (px, options = {}) => sharp(Buffer.from(iconSvg({ glyph: px <= 24 ? 0.8 : px <= 48 ? 0.74 : 0.69, ...options })
  .replace('<svg ', `<svg width="${px}" height="${px}" `))).png().toBuffer();
const directory = new URL('web/public/icons/', root);
await mkdir(directory, { recursive: true });
const sizes = [16, 24, 32, 48, 64, 128, 192, 256, 384, 512, 1024];
for (const size of sizes) {
  const png = await iconAt(size);
  await writeFile(new URL(`noyce-${size}.png`, directory), png);
}
for (const size of [192, 512]) await writeFile(new URL(`noyce-maskable-${size}.png`, directory), await iconAt(size, { radius: 0, glyph: 0.56 }));
// Android draws a notification badge from its shape alone, so it is the N without the tile.
await writeFile(new URL('noyce-badge.png', directory), await markAt(96, '#FFFFFF'));
for (const path of ['web/public/noyce-icon.svg', 'docs/readme/media/logo.svg']) await writeFile(new URL(path, root), iconSvg());
const iconSizes = [16, 24, 32, 48, 64, 128, 256];
// Legacy Windows tray/GDI+ cannot draw PNG-compressed small ICO frames.
// Keep the large frame compressed, and encode small frames as Windows DIBs.
// The corners outside the rounded tile are transparent, as Windows 11 icons are.
async function windowsIcon(look = style) {
const frames = new Map();
for (const size of iconSizes) {
  const windowsImage = await iconAt(size, { look });
  if (size === 256) { frames.set(size, await sharp(windowsImage).png().toBuffer()); continue; }
  const pixels = await sharp(windowsImage).ensureAlpha().raw().toBuffer();
  const maskStride = Math.ceil(size / 32) * 4;
  const dib = Buffer.alloc(40 + size * size * 4 + maskStride * size);
  dib.writeUInt32LE(40, 0); dib.writeInt32LE(size, 4); dib.writeInt32LE(size * 2, 8);
  dib.writeUInt16LE(1, 12); dib.writeUInt16LE(32, 14);
  dib.writeUInt32LE(size * size * 4, 20);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const input = (y * size + x) * 4, output = 40 + ((size - 1 - y) * size + x) * 4;
    dib[output] = pixels[input + 2]; dib[output + 1] = pixels[input + 1];
    dib[output + 2] = pixels[input]; dib[output + 3] = pixels[input + 3];
    if (!pixels[input + 3]) dib[40 + size * size * 4 + (size - 1 - y) * maskStride + (x >> 3)] |= 128 >> (x % 8);
  }
  frames.set(size, dib);
}
const header = Buffer.alloc(6 + iconSizes.length * 16);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(iconSizes.length, 4);
let offset = header.length;
for (const [index, size] of iconSizes.entries()) {
  const entry = 6 + index * 16;
  header[entry] = header[entry + 1] = size === 256 ? 0 : size;
  header.writeUInt16LE(1, entry + 4);
  header.writeUInt16LE(32, entry + 6);
  header.writeUInt32LE(frames.get(size).length, entry + 8);
  header.writeUInt32LE(offset, entry + 12);
  offset += frames.get(size).length;
}
return Buffer.concat([header, ...iconSizes.map(size => frames.get(size))]);
}
const ico = await windowsIcon();
for (const path of ['scripts/noyce-tray.ico', 'web/public/downloads/noyce-tray.ico']) await writeFile(new URL(path, root), ico);
for (const path of ['scripts/noyce.ico', 'web/app/favicon.ico', 'web/public/downloads/noyce.ico']) {
  await writeFile(new URL(path, root), ico);
}
await writeFile(new URL('web/app/apple-icon.png', root), await iconAt(180, { radius: 0, glyph: 0.62 }));
// Modern macOS icon family: 512 and 1024 px PNG representations.
// Apple's icon grid: the tile takes 824 of 1024.
async function macIcon(look = style) {
  const chunks = await Promise.all([[512, 'ic09'], [1024, 'ic10']].map(async ([size, type]) => {
    const image = await iconAt(size, { tile: 824 / 1024, look });
    const chunk = Buffer.alloc(8);
    chunk.write(type);
    chunk.writeUInt32BE(image.length + 8, 4);
    return Buffer.concat([chunk, image]);
  }));
  const icns = Buffer.alloc(8);
  icns.write('icns');
  icns.writeUInt32BE(8 + chunks.reduce((sum, chunk) => sum + chunk.length, 0), 4);
  return Buffer.concat([icns, ...chunks]);
}
await writeFile(new URL('noyce.icns', directory), await macIcon());

// Android: launcher icons, adaptive-icon foregrounds and splash screens, each at the size the
// existing file has. Icons sit on the tile; splash screens on the app canvas.
const res = new URL('mobile/android/app/src/main/res/', root);
const launcherGround = new URL('values/ic_launcher_background.xml', res);
await writeFile(launcherGround, (await readFile(launcherGround, 'utf8')).replace(/#[0-9A-F]{6}/i, STYLES[style].tile));
for (const [folder, size] of [['mdpi', 48], ['hdpi', 72], ['xhdpi', 96], ['xxhdpi', 144], ['xxxhdpi', 192]]) {
  await writeFile(new URL(`mipmap-${folder}/ic_launcher.png`, res), await iconAt(size));
  await writeFile(new URL(`mipmap-${folder}/ic_launcher_round.png`, res), await iconAt(size, { radius: 0.5, glyph: 0.56 }));
  // Adaptive foreground: 108dp canvas, mark kept inside the 66dp safe zone.
  const canvas = size * 2.25;
  const glyph = Math.round(canvas * 0.4);
  const inset = Math.floor((canvas - glyph) / 2);
  await writeFile(new URL(`mipmap-${folder}/ic_launcher_foreground.png`, res), await sharp(await markAt(glyph, STYLES[style].n))
    .extend({ top: inset, left: inset, bottom: canvas - glyph - inset, right: canvas - glyph - inset, background: { r: 0, g: 0, b: 0, alpha: 0 } })
    .png().toBuffer());
}
for (const folder of (await readdir(res)).filter(name => name === 'drawable' || name.startsWith('drawable-'))) {
  const file = new URL(`${folder}/splash.png`, res);
  let meta;
  try { meta = await sharp(await readFile(file)).metadata(); } catch { continue; }
  const glyph = Math.round(Math.min(meta.width, meta.height) * 0.22);
  await writeFile(file, await sharp({ create: { width: meta.width, height: meta.height, channels: 4, background: BLACK } })
    .composite([{ input: await markAt(glyph), gravity: 'centre' }]).png().toBuffer());
}
// The other icon, finished and ready to use.
await rm(new URL(`docs/brand/icon-${style}/`, root), { recursive: true, force: true });
const spareFolder = new URL(`docs/brand/icon-${spare}/`, root);
await mkdir(spareFolder, { recursive: true });
await writeFile(new URL('noyce-icon.svg', spareFolder), iconSvg({ look: spare }));
await writeFile(new URL('noyce.ico', spareFolder), await windowsIcon(spare));
await writeFile(new URL('noyce.icns', spareFolder), await macIcon(spare));
for (const size of [256, 1024]) await writeFile(new URL(`noyce-${size}.png`, spareFolder), await iconAt(size, { look: spare }));
console.log('Generated Windows, macOS, Linux, Android, favicon and Apple assets from noyce-mark.svg');
