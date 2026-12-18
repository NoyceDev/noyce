// Generate every platform mark from the approved SVG. Run after npm ci --prefix web.
// SHARP_FROM=<folder with node_modules/sharp> uses another sharp install (for example a Linux one
// when web/node_modules was installed on Windows).
import { createRequire } from 'node:module';
import { readFile, writeFile, mkdir, readdir } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
const require = createRequire(process.env.SHARP_FROM
  ? pathToFileURL(`${process.env.SHARP_FROM}/package.json`)
  : new URL('../web/package.json', import.meta.url));
const sharp = require('sharp');
// Petrol & Copper: copper mark on petrol-black tiles; splash screens use the app canvas.
const TILE = '#07171D';
const CANVAS = '#040D11';
const root = new URL('../', import.meta.url);
const lanes = await readFile(new URL('web/public/noyce-mark.svg', root));
// The lanes blur when the mark is drawn smaller than this; below it every asset uses the solid cut.
const SMALL_BELOW = 56;
const small = await readFile(new URL('web/public/noyce-mark-small.svg', root));
const markSource = (px) => (px < SMALL_BELOW ? small : lanes);
const directory = new URL('web/public/icons/', root);
await mkdir(directory, { recursive: true });
const sizes = [16, 24, 32, 48, 64, 128, 192, 256, 384, 512, 1024];
const images = new Map();
for (const size of sizes) {
  const png = await sharp(markSource(size)).resize(size, size).png().toBuffer();
  images.set(size, png);
  await writeFile(new URL(`noyce-${size}.png`, directory), png);
}
for (const size of [192, 512]) {
  const markSize = Math.round(size * 0.75);
  const inset = Math.floor((size - markSize) / 2);
  const maskable = await sharp(markSource(markSize))
    .resize(markSize, markSize)
    .extend({
      top: inset, left: inset, bottom: size - markSize - inset, right: size - markSize - inset,
      background: TILE
    })
    .flatten({ background: TILE })
    .png()
    .toBuffer();
  await writeFile(new URL(`noyce-maskable-${size}.png`, directory), maskable);
}
const iconSizes = [16, 24, 32, 48, 64, 128, 256];
// Legacy Windows tray/GDI+ cannot draw PNG-compressed small ICO frames.
// Keep the large frame compressed, and encode small frames as Windows DIBs.
async function windowsIcon(scale) {
const frames = new Map();
for (const size of iconSizes) {
  const markSize = Math.round(size * scale);
  const inset = Math.floor((size - markSize) / 2);
  const windowsImage = await sharp(markSource(markSize)).resize(markSize, markSize).extend({
    top: inset, left: inset, bottom: size - markSize - inset, right: size - markSize - inset,
    background: TILE
  }).flatten({ background: TILE }).png().toBuffer();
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
const ico = await windowsIcon(0.65);
const trayIco = await windowsIcon(1);
for (const path of ['scripts/noyce-tray.ico', 'web/public/downloads/noyce-tray.ico']) await writeFile(new URL(path, root), trayIco);
const badgeDirectory = new URL('scripts/tray-badges/', root);
await mkdir(badgeDirectory, { recursive: true });
for (let count = 1; count <= 10; count++) {
  const label = count === 10 ? '9+' : String(count);
  const badge = Buffer.from(`<svg width="32" height="32" xmlns="http://www.w3.org/2000/svg"><rect x="13" y="13" width="18" height="18" fill="#B85A2A" stroke="${TILE}" stroke-width="2"/><text x="22" y="26" text-anchor="middle" font-family="Arial" font-size="${count === 10 ? 10 : 14}" font-weight="bold" fill="#FFFFFF">${label}</text></svg>`);
  const icon = await sharp(images.get(32)).flatten({ background: TILE }).composite([{ input: badge }]).png().toBuffer();
  await writeFile(new URL(`noyce-tray-${count === 10 ? '9plus' : count}.png`, badgeDirectory), icon);
}
for (const path of ['scripts/noyce.ico', 'web/app/favicon.ico', 'web/public/downloads/noyce.ico']) {
  await writeFile(new URL(path, root), ico);
}
await writeFile(new URL('web/app/apple-icon.png', root), await sharp(lanes).resize(180, 180).flatten({ background: TILE }).png().toBuffer());
// Modern macOS icon family: 512 and 1024 px PNG representations.
const chunks = [ [512, 'ic09'], [1024, 'ic10'] ].map(([size, type]) => {
  const chunk = Buffer.alloc(8);
  chunk.write(type);
  chunk.writeUInt32BE(images.get(size).length + 8, 4);
  return Buffer.concat([chunk, images.get(size)]);
});
const icns = Buffer.alloc(8);
icns.write('icns');
icns.writeUInt32BE(8 + chunks.reduce((sum, chunk) => sum + chunk.length, 0), 4);
await writeFile(new URL('noyce.icns', directory), Buffer.concat([icns, ...chunks]));

// Android: launcher icons, adaptive-icon foregrounds and splash screens, each at the size the
// existing file has. Icons sit on the petrol-black tile; splash screens on the app canvas.
const BLACK = TILE;
const res = new URL('mobile/android/app/src/main/res/', root);
const markAt = (size) => sharp(markSource(size)).resize(size, size).png().toBuffer();
async function launcher(size, round) {
  const shape = round
    ? `<circle cx="${size / 2}" cy="${size / 2}" r="${size / 2}" fill="${BLACK}"/>`
    : `<rect width="${size}" height="${size}" rx="${Math.round(size * 0.18)}" fill="${BLACK}"/>`;
  const base = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}">${shape}</svg>`);
  const mark = Math.round(size * 0.56);
  const inset = Math.floor((size - mark) / 2);
  return sharp(base).composite([{ input: await markAt(mark), top: inset, left: inset }]).png().toBuffer();
}
for (const [folder, size] of [['mdpi', 48], ['hdpi', 72], ['xhdpi', 96], ['xxhdpi', 144], ['xxxhdpi', 192]]) {
  await writeFile(new URL(`mipmap-${folder}/ic_launcher.png`, res), await launcher(size, false));
  await writeFile(new URL(`mipmap-${folder}/ic_launcher_round.png`, res), await launcher(size, true));
  // Adaptive foreground: 108dp canvas, mark kept inside the 66dp safe zone.
  const canvas = size * 2.25;
  const mark = Math.round(canvas * 0.5);
  const inset = Math.floor((canvas - mark) / 2);
  await writeFile(new URL(`mipmap-${folder}/ic_launcher_foreground.png`, res), await sharp(await markAt(mark))
    .extend({ top: inset, left: inset, bottom: canvas - mark - inset, right: canvas - mark - inset, background: { r: 0, g: 0, b: 0, alpha: 0 } })
    .png().toBuffer());
}
for (const folder of (await readdir(res)).filter(name => name === 'drawable' || name.startsWith('drawable-'))) {
  const file = new URL(`${folder}/splash.png`, res);
  let meta;
  try { meta = await sharp(await readFile(file)).metadata(); } catch { continue; }
  const mark = Math.round(Math.min(meta.width, meta.height) * 0.22);
  await writeFile(file, await sharp({ create: { width: meta.width, height: meta.height, channels: 4, background: CANVAS } })
    .composite([{ input: await markAt(mark), gravity: 'centre' }]).png().toBuffer());
}
// macOS menu bar template: the solid cut in black on transparency (macOS tints it), 18 pt at 1x and 2x.
const template = Buffer.from((await readFile(new URL('web/public/noyce-mark-small.svg', root), 'utf8')).replace(/fill="#[0-9A-Fa-f]{6}"/g, 'fill="#000000"'));
for (const [size, name] of [[18, 'noyce-trayTemplate.png'], [36, 'noyce-trayTemplate@2x.png']]) {
  await writeFile(new URL(`scripts/${name}`, root), await sharp(template).resize(size, size).png().toBuffer());
}
console.log('Generated Windows, macOS, Linux, Android, favicon and Apple assets from noyce-mark.svg and noyce-mark-small.svg');
