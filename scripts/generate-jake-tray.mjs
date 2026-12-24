// Draws the frames of Jake's tray icon into scripts/jake-tray. The shape, colours and poses are
// those of web/app-ui/ui/jake/motion.mjs, with larger eyes so he reads at 16 px. Which frames
// play, and for how long, is in apps/desktop/src/tray-jake.ts. Also draws his picture for
// notifications and his outfits for the Android widget. Run after npm ci --prefix web.
import { createRequire } from 'node:module';
import { mkdir, readFile, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
const sharp = createRequire(new URL('../web/package.json', import.meta.url))('sharp');

/** eye: [width, height]; look: where the eyes are; tilt and ears in degrees; up: how high he hops. */
const rest = { eye: [30, 50], look: [0, 0], tilt: 0, ears: 0, up: 0, smile: false };
const FRAMES = {
  watching: [{}, { eye: [30, 22] }, { eye: [30, 6] }, { look: [-12, 0] }, { look: [12, 0] }],
  working: [-14, -7, 0, 7, 14].map((x, i) => ({ eye: [30, 34], look: [x, 6], tilt: 2, ears: -7, up: i % 2 ? -3 : 0 })),
  waiting: [-9, -4, 1].map((tilt) => ({ eye: [38, 42], look: [0, -3], tilt, ears: 8 })),
  done: [0, 10, 18].map((up) => ({ smile: true, ears: 5, up })),
};

function draw(pose, mono) {
  const { eye: [w, h], look: [x, y], tilt, ears, up, smile } = { ...rest, ...pose };
  const eyes = [116, 184].map((cx) => (smile
    ? `<path d="M${cx - 18} 170 Q${cx} 142 ${cx + 18} 170" fill="none" stroke="#1B1512" stroke-width="13" stroke-linecap="round"/>`
    : `<rect x="${cx + x - w / 2}" y="${162 + y - h / 2}" width="${w}" height="${h}" rx="${Math.min(w, h) / 2}" fill="#1B1512"/>`)).join('');
  const colour = mono ? '#000' : '#DD9064';
  // A menu bar icon has one colour, so its eyes are holes.
  const holes = mono ? `<mask id="m"><rect x="-100" y="-100" width="500" height="500" fill="#fff"/>${eyes.replaceAll('#1B1512', '#000')}</mask>` : '';
  return Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="40 30 220 220">${holes}<g transform="translate(0 ${-up}) rotate(${tilt} 150 234)">
    <g ${mono ? 'mask="url(#m)"' : ''} fill="${colour}"><path d="M60 132 L82 50 L134 102 Z" transform="rotate(${-ears} 95 128)"/><path d="M240 132 L218 50 L166 102 Z" transform="rotate(${ears} 205 128)"/><path d="M56 138 Q56 96 100 96 H200 Q244 96 244 138 V190 A44 44 0 0 1 200 234 H100 A44 44 0 0 1 56 190 Z"/></g>${mono ? '' : eyes}</g></svg>`);
}

const out = new URL('jake-tray/', import.meta.url);
await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });
for (const [mood, poses] of Object.entries(FRAMES)) for (const [i, pose] of poses.entries()) {
  // macOS takes 18 pt black pictures called ...Template and tints them itself.
  for (const [name, size, mono] of [['', 32, false], ['Template', 18, true], ['Template@2x', 36, true]])
    await sharp(draw(pose, mono), { density: 300 }).resize(size, size).png({ palette: true }).toFile(fileURLToPath(new URL(`${mood}-${i}${name}.png`, out)));
}

// His head on a dark tile: who a notification is from.
const head = await sharp(draw({}, false), { density: 300 }).resize(136, 136).png().toBuffer();
const tile = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="192" height="192"><rect width="192" height="192" rx="44" fill="#000000"/></svg>');
const picture = await sharp(tile).composite([{ input: head, top: 26, left: 28 }]).png({ palette: true }).toBuffer();
for (const to of ['../web/public/icons/jake-192.png', '../mobile/android/app/src/main/res/drawable-nodpi/jake.png'])
  await sharp(picture).toFile(fileURLToPath(new URL(to, import.meta.url)));

// In each outfit, for his home-screen widget.
for (const outfit of ['plain', 'builder', 'detective', 'reviewer', 'night', 'assistant', 'bouncer', 'morning']) {
  // Room for what he holds and its light, which reach past the drawing.
  const svg = (await readFile(new URL(`../docs/brand/jake/${outfit}.svg`, import.meta.url), 'utf8')).replace('viewBox="0 0 300 280"', 'viewBox="-30 -12 336 314"');
  await sharp(Buffer.from(svg), { density: 200 }).resize(240, 224, { fit: 'contain', background: '#0000' }).png({ palette: true })
    .toFile(fileURLToPath(new URL(`../mobile/android/app/src/main/res/drawable-nodpi/jake_${outfit === 'assistant' ? 'secretary' : outfit}.png`, import.meta.url)));
}
