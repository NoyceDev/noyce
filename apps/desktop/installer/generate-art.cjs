// Draws the installer artwork from the Noyce mark (web/public/noyce-mark.svg) and the DESIGN.md
// palette: the Windows setup wizard images (BMP, one per display scale) and the macOS disk image
// background (PNG, 1x and 2x). No dependencies; run `node installer/generate-art.cjs` from
// apps/desktop after changing the design, and commit the output.
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');

const palette = {
  mark: '#C9F24B',
  markOnLight: '#33450A',
  canvasDark: '#000000',
  raisedDark: '#0D0D0D',
  borderDark: '#1C1C1C',
  heatDark: ['#0D0D0D', '#1F2B08', '#4C650C', '#8CB518', '#C9F24B'],
  canvasLight: '#F6F6EC',
  raisedLight: '#FCFCF6',
  borderLight: '#DEDFCE',
  heatLight: ['#ECEDDD', '#DDF686', '#AEDB2A', '#6A8B10', '#33450A'],
  white: '#ffffff',
};
const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));

// The mark, the same shape as web/public/noyce-mark.svg (256 units): a square with 48 unit corners and
// two wedges, each with a rounded tip of radius 8.
const MARK = (() => {
  const arc = (cx, cy, r, from, to) => Array.from({ length: 25 }, (_, i) => {
    const t = (from + (to - from) * i / 24) * Math.PI / 180;
    return [cx + r * Math.cos(t), cy + r * Math.sin(t)];
  });
  const half = [[115.81, 24], ...arc(168, 144, 8, 160, 0), [176, 24], ...arc(184, 72, 48, -90, 0), ...arc(184, 184, 48, 0, 90)];
  return [...half, ...half.map(([x, y]) => [256 - x, 256 - y])];
})();
const mark = (x, y, size, color) => [{ poly: MARK.map(([px, py]) => [x + px * size / 256, y + py * size / 256]), color }];
const rect = (x, y, w, h, color) => ({ poly: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]], color });

function inside(poly, px, py) {
  let hit = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i], [xj, yj] = poly[j];
    if ((yi > py) !== (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi) hit = !hit;
  }
  return hit;
}

// Paints shapes (in 1x units) at `scale`, 4x4 supersampled. Returns RGB rows.
function render(width, height, scale, background, shapes) {
  const w = Math.round(width * scale), h = Math.round(height * scale);
  const pixels = Buffer.alloc(w * h * 3);
  const bg = rgb(background);
  const prepared = shapes.map(shape => ({ ...shape, rgb: rgb(shape.color), box: shape.poly.reduce((b, [x, y]) => [Math.min(b[0], x), Math.min(b[1], y), Math.max(b[2], x), Math.max(b[3], y)], [Infinity, Infinity, -Infinity, -Infinity]) }));
  const n = 4;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const sum = [0, 0, 0];
      for (let sy = 0; sy < n; sy++) {
        for (let sx = 0; sx < n; sx++) {
          const px = (x + (sx + 0.5) / n) / scale, py = (y + (sy + 0.5) / n) / scale;
          let color = bg;
          for (const shape of prepared) {
            const [x0, y0, x1, y1] = shape.box;
            if (px >= x0 && px <= x1 && py >= y0 && py <= y1 && inside(shape.poly, px, py)) color = shape.rgb;
          }
          sum[0] += color[0]; sum[1] += color[1]; sum[2] += color[2];
        }
      }
      const o = (y * w + x) * 3;
      for (let c = 0; c < 3; c++) pixels[o + c] = Math.round(sum[c] / (n * n));
    }
  }
  return { w, h, pixels };
}

function bmp({ w, h, pixels }) {
  const stride = Math.ceil(w * 3 / 4) * 4;
  const out = Buffer.alloc(54 + stride * h);
  out.write('BM', 0); out.writeUInt32LE(out.length, 2); out.writeUInt32LE(54, 10);
  out.writeUInt32LE(40, 14); out.writeInt32LE(w, 18); out.writeInt32LE(h, 22);
  out.writeUInt16LE(1, 26); out.writeUInt16LE(24, 28); out.writeUInt32LE(stride * h, 34);
  out.writeInt32LE(2835, 38); out.writeInt32LE(2835, 42);
  for (let y = 0; y < h; y++) {
    const row = 54 + (h - 1 - y) * stride;
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 3;
      out[row + x * 3] = pixels[i + 2]; out[row + x * 3 + 1] = pixels[i + 1]; out[row + x * 3 + 2] = pixels[i];
    }
  }
  return out;
}

const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc = buf => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type), data]);
  const sum = Buffer.alloc(4); sum.writeUInt32BE(crc(body));
  return Buffer.concat([len, body, sum]);
}
function png({ w, h, pixels }, dpi) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) pixels.copy(raw, y * (w * 3 + 1) + 1, y * w * 3, (y + 1) * w * 3);
  const header = Buffer.alloc(13); header.writeUInt32BE(w, 0); header.writeUInt32BE(h, 4); header[8] = 8; header[9] = 2;
  const phys = Buffer.alloc(9); const ppm = Math.round(dpi / 0.0254); phys.writeUInt32BE(ppm, 0); phys.writeUInt32BE(ppm, 4); phys[8] = 1;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header), chunk('pHYs', phys), chunk('IDAT', zlib.deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0))]);
}

// Windows wizard side panel (Welcome and Finish pages), 164x314 at 100%.
function wizardImage() {
  const shapes = [
    ...mark(32, 72, 100, palette.mark),
  ];
  // The activity heat ramp, as in the app's usage view.
  shapes.push(rect(38, 250, 86, 1, palette.borderDark));
  palette.heatDark.forEach((color, i) => shapes.push(rect(38 + i * 18, 262, 14, 14, color)));
  return { width: 164, height: 314, background: palette.canvasDark, shapes };
}

// Windows wizard header icon (inner pages), 55x55 at 100%.
function wizardSmallImage() {
  return { width: 55, height: 55, background: palette.white, shapes: mark(3, 3, 49, palette.markOnLight) };
}

// macOS disk image window, 540x380 points: the app icon goes at (140, 190), Applications at (400, 190).
function dmgBackground() {
  const shapes = [
    rect(0, 0, 540, 380, palette.canvasLight),
    rect(0, 320, 540, 1, palette.borderLight),
    // Arrow from the app to Applications, in the ink colour.
    rect(222, 186, 82, 8, palette.heatLight[4]),
    { poly: [[300, 174], [322, 190], [300, 206]], color: palette.heatLight[4] },
    ...mark(24, 340, 22, palette.markOnLight),
  ];
  palette.heatLight.forEach((color, i) => shapes.push(rect(436 + i * 16, 345, 12, 12, color)));
  return { width: 540, height: 380, background: palette.canvasLight, shapes };
}

function main() {
  const root = __dirname;
  const windows = path.join(root, 'windows');
  const macos = path.join(root, 'macos');
  fs.mkdirSync(windows, { recursive: true });
  fs.mkdirSync(macos, { recursive: true });
  // Inno Setup picks the closest file for the display scale.
  const scales = [100, 150, 200, 250];
  for (const [name, spec] of [['wizard-image', wizardImage()], ['wizard-small-image', wizardSmallImage()]]) {
    for (const scale of scales) {
      const image = render(spec.width, spec.height, scale / 100, spec.background, spec.shapes);
      fs.writeFileSync(path.join(windows, `${name}-${scale}.bmp`), bmp(image));
    }
  }
  const dmg = dmgBackground();
  fs.writeFileSync(path.join(macos, 'dmg-background.png'), png(render(dmg.width, dmg.height, 1, dmg.background, dmg.shapes), 72));
  fs.writeFileSync(path.join(macos, 'dmg-background@2x.png'), png(render(dmg.width, dmg.height, 2, dmg.background, dmg.shapes), 144));
  console.log('Installer artwork written.');
}

if (require.main === module) main();
module.exports = { render, bmp, png };
