// Jake mascot motion. Framework-free ES module, no dependencies.
// mountJake(container, options) draws Jake into `container` and animates him.
// Moods: 'watching' | 'working' | 'waiting' | 'done'. Outfits: the keys of OUTFITS.
// Presentation only: the daemon decides both from Jake's real task state.

const NS = 'http://www.w3.org/2000/svg';
const COLOURS = { light: '#FFB38A', mid: '#DD9064', dark: '#B85A2A', eye: '#1B1512' };

/** Per-mood targets. eye = [width, height] in drawing units. */
export const MOODS = {
  watching: { eye: [24, 44], hi: 0, smile: 0, tilt: 0, ears: 0, lanes: 0 },
  working: { eye: [24, 28], hi: 0, smile: 0, tilt: 2, ears: -7, lanes: 1 },
  waiting: { eye: [32, 34], hi: 1, smile: 0, tilt: -6, ears: 7, lanes: 0 },
  done: { eye: [26, 8], hi: 0, smile: 1, tilt: 0, ears: 4, lanes: 0 },
  // Faces of an outfit. lid = how far the eyelid covers the eye, slant = its angle, shut = closed eyes.
  sleepy: { eye: [26, 8], hi: 0, smile: 0, tilt: 7, ears: 12, lanes: 0, shut: 1 },
  suspicious: { eye: [28, 38], hi: 0, smile: 0, tilt: -4, ears: -5, lanes: 0, lid: 0.42, slant: 7 },
  smug: { eye: [30, 38], hi: 1, smile: 0, tilt: 5, ears: 2, lanes: 0, lid: 0.45, slant: -3 },
};

/** Every outfit, with the face that goes with it when that is not the mood's own. */
export const OUTFITS = {
  plain: null, builder: null, detective: 'suspicious', reviewer: 'smug', night: 'sleepy', secretary: null, bouncer: null, morning: 'done',
};

/** What an icon shows of the drawing; a hat needs more room than his ears. */
const ICON_BOX = { plain: '46 40 208 208', reviewer: '46 40 208 208', bouncer: '46 40 208 208', night: '54 16 236 236', morning: '52 38 224 224' };

/** He keeps his clothes on at least this long, so quick changes of work do not flicker. */
export const KEEP_MS = 5000;

const el = (tag, attrs, parent) => {
  const n = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  if (parent) parent.append(n);
  return n;
};

function draw(container, label, close) {
  const svg = el('svg', { viewBox: close ? '46 40 208 208' : '0 0 300 280', role: 'img', 'aria-label': label });
  svg.style.overflow = close ? 'hidden' : 'visible';
  const lanes = el('g', { 'aria-hidden': 'true' }, svg);
  const laneEls = [
    ['M236 44 L246 20 H256 L246 44 Z', COLOURS.light],
    ['M252 44 L262 20 H272 L262 44 Z', COLOURS.mid],
    ['M268 44 L278 20 H288 L278 44 Z', COLOURS.dark],
  ].map(([d, fill]) => el('path', { d, fill, opacity: 0 }, lanes));
  const shadow = el('ellipse', { cx: 150, cy: 262, rx: 86, ry: 8, fill: '#000', opacity: 0.35, display: close ? 'none' : 'inline' }, svg);
  const body = el('g', {}, svg);
  const head = el('g', {}, body);
  const earL = el('g', {}, head);
  el('path', { d: 'M60 132 L82 50 L134 102 Z', fill: COLOURS.mid }, earL);
  el('path', { d: 'M80 78 L83.75 64 L104 88 Z', fill: COLOURS.light }, earL);
  const earR = el('g', {}, head);
  el('path', { d: 'M240 132 L218 50 L166 102 Z', fill: COLOURS.mid }, earR);
  el('path', { d: 'M220 78 L216.25 64 L196 88 Z', fill: COLOURS.light }, earR);
  el('path', { d: 'M56 138 Q56 96 100 96 H200 Q244 96 244 138 V190 A44 44 0 0 1 200 234 H100 A44 44 0 0 1 56 190 Z', fill: COLOURS.mid }, head);
  const suit = el('g', {}, head);
  const eyes = el('g', {}, head);
  const pupils = [118, 182].map((cx) => ({ cx, r: el('rect', { fill: COLOURS.eye }, eyes) }));
  const highlights = [124, 188].map((cx) => el('circle', { cx, cy: 155, r: 5, fill: COLOURS.light, opacity: 0 }, eyes));
  const arches = [118, 182].map((cx) => ({ cx, p: el('path', { fill: 'none', stroke: COLOURS.eye, 'stroke-width': 10, 'stroke-linecap': 'round', opacity: 0 }, eyes) }));
  // Eyelids are the colour of his head and slide down over the eyes.
  const lids = [118, 182].map((cx, i) => ({ cx, dir: i ? -1 : 1, r: el('rect', { x: cx - 30, width: 60, height: 60, fill: COLOURS.mid, opacity: 0 }, eyes) }));
  const closed = [118, 182].map((cx) => el('path', { d: `M${cx - 17} 160 Q${cx} 176 ${cx + 17} 160`, fill: 'none', stroke: COLOURS.eye, 'stroke-width': 9, 'stroke-linecap': 'round', opacity: 0 }, eyes));
  const face = el('g', {}, head);
  const hat = el('g', {}, head);
  const held = el('g', {}, body);
  const fx = el('g', { 'aria-hidden': 'true' }, svg);
  container.append(svg);
  return { svg, laneEls, shadow, body, head, earL, earR, eyes, pupils, highlights, arches, lids, closed, suit, face, hat, held, fx };
}

const PAW = '#CC7F54', TOE = '#B0683F';

/** Draw an outfit into Jake's layers. Returns how much larger his right eye looks (behind a magnifying glass). */
function drawOutfit(name, { suit, face, hat, held }) {
  const path = (parent, d, fill, more = {}) => el('path', { d, fill, ...more }, parent);
  const line = (parent, d, stroke, width, more = {}) => el('path', { d, fill: 'none', stroke, 'stroke-width': width, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', ...more }, parent);
  const box = (parent, x, y, width, height, rx, fill, more = {}) => el('rect', { x, y, width, height, rx, fill, ...more }, parent);
  const dot = (parent, cx, cy, r, fill, more = {}) => el('circle', { cx, cy, r, fill, ...more }, parent);
  const paw = (cx, cy) => {
    box(held, cx - 19, cy - 15, 38, 31, 15, PAW);
    line(held, `M${cx - 6} ${cy + 5} v7 M${cx + 6} ${cy + 5} v7`, TOE, 3);
  };

  switch (name) {
    case 'builder': {
      path(hat, 'M88 102 Q88 38 150 38 Q212 38 212 102 Z', '#F4B63F');
      path(hat, 'M100 96 Q100 52 136 46 L136 96 Z', '#FFCE6B');
      box(hat, 136, 32, 28, 70, 11, '#FFD98A');
      box(hat, 70, 94, 160, 15, 7.5, '#D9932B');
      const hammer = el('g', { transform: 'rotate(18 244 214)' }, held);
      box(hammer, 239, 150, 11, 84, 5, '#8A5A3A');
      box(hammer, 218, 136, 54, 24, 6, '#C9D3D6');
      box(hammer, 218, 136, 16, 24, 6, '#97A5AA');
      paw(240, 222);
      paw(66, 232);
      return 0;
    }
    case 'detective': {
      path(hat, 'M92 98 Q92 42 122 38 Q150 54 178 38 Q208 42 208 98 Z', '#7A5F4B');
      path(hat, 'M104 90 Q104 52 124 46 Q132 52 140 54 L136 90 Z', '#927460');
      box(hat, 91, 80, 118, 18, 3, '#2C211B');
      el('ellipse', { cx: 150, cy: 101, rx: 112, ry: 13, fill: '#634B3A' }, hat);
      line(held, 'M210 194 L236 228', '#8A5A3A', 13);
      dot(face, 182, 162, 37, '#CFEAF0', { 'fill-opacity': 0.2 });
      dot(face, 182, 162, 37, 'none', { stroke: '#E3C48E', 'stroke-width': 8 });
      line(face, 'M160 150 Q164 138 176 135', '#FFFFFF', 5, { opacity: 0.75 });
      paw(240, 232);
      return 0.34;
    }
    case 'reviewer': {
      for (const cx of [118, 182]) dot(face, cx, 162, 29, '#FFFFFF', { 'fill-opacity': 0.14, stroke: '#F5EEE5', 'stroke-width': 6 });
      line(face, 'M147 158 Q150 154 153 158', '#F5EEE5', 6);
      line(face, 'M89 156 L60 148 M211 156 L240 148', '#F5EEE5', 6);
      path(held, 'M150 240 L122 226 Q116 240 122 256 Z M150 240 L178 226 Q184 240 178 256 Z', '#2E6B73');
      box(held, 141, 231, 18, 19, 6, '#8FB7BE');
      const pen = el('g', { transform: 'rotate(28 242 210)' }, held);
      box(pen, 236, 140, 15, 74, 5, '#D9412F');
      path(pen, 'M236 142 L243.5 118 L251 142 Z', '#F5DCC0');
      path(pen, 'M240.7 127 L243.5 118 L246.3 127 Z', '#1B1512');
      box(pen, 236, 196, 15, 9, 0, '#F5EEE5');
      paw(240, 224);
      return 0;
    }
    case 'night': {
      path(hat, 'M82 98 Q96 26 172 32 Q250 38 262 122 Q240 98 216 98 Z', '#4A63A8');
      path(hat, 'M96 92 Q108 46 160 42 Q124 58 122 92 Z', '#6480C8');
      for (const [x, y, r] of [[150, 62, 5], [186, 74, 4], [212, 58, 4.5], [168, 84, 3]]) dot(hat, x, y, r, '#F4DFA0');
      box(hat, 72, 88, 156, 22, 11, '#EEF2FA');
      dot(hat, 262, 126, 15, '#EEF2FA');
      dot(held, 52, 208, 50, '#F4C95F', { opacity: 0.38, style: 'filter: blur(16px)' });
      line(held, 'M38 180 Q52 158 66 180', '#C9A25C', 5);
      box(held, 34, 178, 36, 8, 4, '#C9A25C');
      box(held, 37, 186, 30, 38, 5, '#FFE9A8');
      path(held, 'M52 194 Q62 206 52 219 Q42 206 52 194 Z', '#F08A35');
      box(held, 33, 222, 38, 9, 4, '#C9A25C');
      paw(60, 240);
      return 0;
    }
    case 'secretary': {
      line(hat, 'M58 142 Q58 66 150 66 Q242 66 242 142', '#F1F4F5', 12);
      box(hat, 42, 128, 28, 52, 13, '#25433F');
      box(hat, 230, 128, 28, 52, 13, '#25433F');
      box(hat, 47, 138, 9, 32, 4.5, '#4FB3A9');
      box(hat, 244, 138, 9, 32, 4.5, '#4FB3A9');
      line(hat, 'M56 178 Q60 214 104 212', '#F1F4F5', 6);
      box(hat, 98, 204, 24, 15, 7.5, '#25433F');
      const board = el('g', { transform: 'rotate(9 238 218)' }, held);
      box(board, 204, 176, 62, 78, 7, '#8A5A3A');
      box(board, 210, 186, 50, 62, 3, '#FBF6EC');
      box(board, 222, 170, 26, 13, 5, '#C9D3D6');
      line(board, 'M218 200 l4 4 7 -8 M218 216 l4 4 7 -8', '#2E8C80', 4);
      line(board, 'M236 201 h17 M236 217 h17 M218 233 h35', '#C9BBA6', 4);
      paw(214, 240);
      return 0;
    }
    case 'bouncer': {
      // The jacket follows the curve of his own body, so it ends where he does.
      path(suit, 'M56.500 194 L110 205 H190 L243.500 194 A44 44 0 0 1 200 234.500 H100 A44 44 0 0 1 56.500 194 Z', '#1B1D24');
      path(suit, 'M110 204 H190 L156 234.500 H144 Z', '#F5F2EC');
      path(suit, 'M142 204 H158 L154 213 L159 234.500 H141 L146 213 Z', '#B8322A');
      path(suit, 'M92 201 L112 204.500 L145 234.500 H122 Z M208 201 L188 204.500 L155 234.500 H178 Z', '#30333D');
      paw(70, 232);
      paw(230, 232);
      path(face, 'M82 142 H146 V158 Q142 184 118 184 Q86 184 82 142 Z M154 142 H218 Q214 184 182 184 Q158 184 154 158 Z', '#0A0A0D');
      box(face, 74, 138, 152, 11, 5, '#0A0A0D');
      line(face, 'M96 154 L108 172 M168 154 L180 172', '#FFFFFF', 6, { opacity: 0.28 });
      line(hat, 'M240 150 q12 6 4 14 q-10 7 2 14 q12 7 2 14 q-10 7 0 16', '#F1F4F5', 4);
      dot(hat, 240, 150, 7, '#F1F4F5');
      return 0;
    }
    case 'morning': {
      box(held, 200, 186, 52, 54, 9, '#F5EEE5');
      line(held, 'M252 200 q22 0 18 17 q-3 13 -20 11', '#F5EEE5', 8);
      box(held, 200, 206, 52, 11, 0, '#2E6B73');
      line(held, 'M214 176 q-7 -10 0 -19 q7 -9 0 -18 M236 176 q-7 -10 0 -19 q7 -9 0 -18', '#F5EEE5', 5, { opacity: 0.5, class: 'jk-steam' });
      paw(204, 234);
      return 0;
    }
    default:
      return 0;
  }
}

// Damped spring: overshoot and settle instead of fixed loops.
const spring = (v, k = 170, d = 16) => ({ x: v, v: 0, t: v, k, d });
const step = (s, dt) => { s.v += ((s.t - s.x) * s.k - s.v * s.d) * dt; s.x += s.v * dt; };
const rand = (a, b) => a + Math.random() * (b - a);
/** 0..1..0 once in every `every` seconds, from `from` for `length` seconds. */
const beat = (time, every, from, length) => { const p = (time % every - from) / length; return p > 0 && p < 1 ? Math.sin(p * Math.PI) ** 2 : 0; };
const clampEar = (a) => Math.max(-14, Math.min(14, a));

/**
 * Draw and animate Jake inside `container`.
 * @param {HTMLElement} container
 * @param {{mood?: keyof typeof MOODS, label?: string, outfit?: string, followPointer?: boolean, lanes?: boolean, close?: boolean}} [options] `close`: only his head, for the size of an icon
 * @returns {{setMood(m: keyof typeof MOODS): void, setOutfit(name: string): void, destroy(): void, readonly mood: string, readonly outfit: string}}
 */
export function mountJake(container, options = {}) {
  const { label = 'Jake', close = false, followPointer = !close, lanes = !close } = options;
  const v = draw(container, label, close);
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)');
  const S = {
    gx: spring(0, 120, 14), gy: spring(0, 120, 14),
    ew: spring(24, 220, 18), eh: spring(44, 220, 18),
    hi: spring(0, 90, 14), smile: spring(0, 90, 14),
    tilt: spring(0, 60, 11), nod: spring(0, 90, 10),
    earL: spring(0, 220, 13), earR: spring(0, 220, 13),
    sq: spring(1, 380, 14), lanes: spring(0, 40, 12),
    lid: spring(0, 160, 17), slant: spring(0, 160, 17), shut: spring(0, 130, 18),
    wear: spring(1, 190, 13), turn: spring(0, 46, 13),
  };
  let mood = 'watching', time = 0, last = performance.now(), raf = 0, prevTilt = 0;
  let open = 1, blinkT = 0, nextBlink = 2, nextGlance = 1, nextFlick = 4, nextRead = 0, readX = -8;
  let hopY = 0, hopV = 0, nextHop = 0.6, hopDelay = -1, hops = 0, pointer = null, lastPointer = -10;
  // `known`: somebody said what he wears. `next`: what he turns round to put on.
  let outfit = 'plain', known = false, next = null, since = 0, later = 0, bigEye = 0, seen = true;
  let tool = null, toolTurn = 0, carry = [0, 0, 0], nextZ = 0;
  const bits = [];
  /** What needs the person shows on his face whatever he wears. */
  const looks = () => (mood !== 'waiting' && OUTFITS[outfit]) || mood;

  const onPointer = (e) => {
    const r = v.svg.getBoundingClientRect();
    if (!r.width) return;
    pointer = [(e.clientX - (r.left + r.width / 2)) / r.width, (e.clientY - (r.top + r.height * 0.55)) / r.height];
    lastPointer = time;
  };
  if (followPointer) window.addEventListener('pointermove', onPointer, { passive: true });

  function setMood(m) {
    if (!MOODS[m]) return;
    mood = m;
    pose();
    S.earL.v += rand(-60, 60); S.earR.v += rand(-60, 60); S.sq.v += 2.2;
    if (reduce.matches) render(0, true);
  }

  function pose() {
    const M = MOODS[looks()];
    S.lid.t = M.lid ?? 0; S.slant.t = M.slant ?? 0; S.shut.t = M.shut ?? 0;
    S.ew.t = M.eye[0]; S.eh.t = M.eye[1]; S.hi.t = M.hi; S.smile.t = M.smile;
    S.tilt.t = M.tilt; S.lanes.t = lanes ? M.lanes : 0;
    // In an icon there is no room above him.
    hops = close ? 0 : 3; nextHop = 0.25;
  }

  function dress(name) {
    outfit = name;
    container.dataset.outfit = name;
    for (const layer of [v.suit, v.face, v.hat, v.held]) layer.replaceChildren();
    bigEye = drawOutfit(name, v);
    if (close) {
      // As an icon he fills the box. What he holds is a speck there: only what is on his head stays.
      if (name !== 'morning') v.held.replaceChildren();
      v.svg.setAttribute('viewBox', ICON_BOX[name] ?? '34 24 232 232');
    }
    const node = v.held.querySelector('g');
    const at = node?.getAttribute('transform')?.match(/-?[\d.]+/g)?.map(Number);
    tool = node && at ? { node, at } : null;
    toolTurn = 0; carry = [0, 0, 0];
    pose();
  }

  /** Change clothes: he turns round once and is dressed when he faces you again. */
  function setOutfit(name) {
    const to = Object.hasOwn(OUTFITS, name) ? name : 'plain';
    window.clearTimeout(later);
    if (known && to === (next ?? outfit)) return;
    const now = performance.now();
    if (!known) { known = true; dress(to); render(0, true); return; }
    // What needs the person never waits.
    const left = to === 'bouncer' ? 0 : since + KEEP_MS - now;
    if (since && left > 0) { later = window.setTimeout(() => setOutfit(to), left); return; }
    since = now;
    if (reduce.matches || !seen || document.hidden) { next = null; dress(to); render(0, true); return; }
    next = to;
    S.turn.x = 0; S.turn.v = 0; S.turn.t = 1;
  }

  /** What he does with his things. Only the parts that are drawn move. */
  function habit(dt) {
    const wave = Math.sin(time * 1.6);
    if (outfit === 'builder') {
      // Lifts the hammer, then two quick knocks.
      const lift = beat(time, 3, 0.2, 0.9), knock = Math.max(beat(time, 3, 1.0, 0.3), beat(time, 3, 1.4, 0.3));
      toolTurn = knock * 34 - lift * 22;
      if (knock > 0.9) S.sq.v += 14 * dt;
      S.nod.t += knock * 5;
    } else if (outfit === 'detective') {
      // Leans from side to side behind the glass.
      S.gx.t = wave * 11; S.gy.t = Math.sin(time * 2.7) * 3;
      S.tilt.t = MOODS[looks()].tilt + wave * 5;
      carry = [wave * 5, 0, 0];
    } else if (outfit === 'reviewer') {
      // Reads a line, then ticks it.
      const tick = beat(time, 3.2, 2.2, 0.8);
      S.gx.t = -9 + Math.min(1, (time % 3.2) / 2.2) * 18; S.gy.t = 3;
      S.nod.t = tick * 6; toolTurn = Math.sin(time * 26) * 7 * tick; carry = [-6 * tick, 0, 0];
    } else if (outfit === 'night') {
      // The lantern swings while he nods off.
      carry = [0, 0, Math.sin(time * 1.4) * 6];
    } else if (outfit === 'secretary') {
      // Down to the clipboard, a few notes, up again.
      const down = beat(time, 4.4, 0.6, 2.6);
      if (down > 0.1) { S.gx.t = 10 * down; S.gy.t = 8 * down; }
      S.nod.t = down * 4 + (down > 0.5 ? Math.sin(time * 14) * 1.2 : 0); toolTurn = -7 * down;
    } else if (outfit === 'bouncer') {
      // Looks along the queue without hurry, and nods at you.
      S.gx.t = Math.sin(time * 0.9) * 11; S.tilt.t = Math.sin(time * 0.9) * 3; S.nod.t = beat(time, 5, 3.4, 0.7) * 9;
    } else if (outfit === 'morning') {
      // A sip now and then.
      const sip = beat(time, 5, 2, 1.8);
      carry = [-40 * sip, -8 * sip, -14 * sip]; S.nod.t = -3 * sip;
    }
  }

  /** A small z that floats off him while he dozes. */
  function snooze(dt) {
    if (outfit !== 'night' || close || (nextZ -= dt) > 0) return;
    nextZ = 1.6;
    const node = el('path', { d: 'M-8 -8 H8 L-8 8 H8', fill: 'none', stroke: COLOURS.light, 'stroke-width': 4, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', opacity: 0 }, v.fx);
    bits.push({ node, x: 150 + rand(60, 96), y: rand(64, 100), vx: rand(6, 20), vy: rand(-46, -32), age: 0, life: 2.4, size: rand(0.8, 1.4) });
  }

  function drift(dt) {
    for (let i = bits.length - 1; i >= 0; i--) {
      const b = bits[i];
      b.age += dt; b.x += (b.vx + Math.sin(b.age * 4) * 14) * dt; b.y += b.vy * dt;
      if (b.age >= b.life) { b.node.remove(); bits.splice(i, 1); continue; }
      const p = b.age / b.life;
      b.node.setAttribute('transform', `translate(${b.x.toFixed(1)} ${b.y.toFixed(1)}) scale(${(b.size * Math.min(1, p * 5)).toFixed(3)})`);
      b.node.setAttribute('opacity', (p < 0.6 ? 1 : (1 - p) / 0.4).toFixed(3));
    }
  }

  function blink(dt) {
    if (blinkT > 0) {
      blinkT -= dt;
      const p = 1 - Math.max(0, blinkT) / 0.18;
      open = Math.max(0.06, p < 0.4 ? 1 - p / 0.4 : (p - 0.4) / 0.6);
      return;
    }
    open = 1;
    if ((nextBlink -= dt) <= 0) { blinkT = 0.18; nextBlink = Math.random() < 0.2 ? 0.25 : rand(2.2, 6); }
  }

  function behave(dt) {
    const now = looks(), M = MOODS[now];
    if ((nextFlick -= dt) <= 0) { (Math.random() < 0.5 ? S.earL : S.earR).v += rand(-110, 110); nextFlick = rand(3, 8); }
    if (now === 'watching' || now === 'suspicious' || now === 'smug') {
      if (pointer && time - lastPointer < 2.5) {
        S.gx.t = Math.max(-11, Math.min(11, pointer[0] * 30));
        S.gy.t = Math.max(-7, Math.min(7, pointer[1] * 22));
      } else if ((nextGlance -= dt) <= 0) { S.gx.t = rand(-10, 10); S.gy.t = rand(-5, 4); nextGlance = rand(0.9, 3.2); }
      S.nod.t = 0;
    } else if (now === 'sleepy') {
      S.gx.t = 0; S.gy.t = 5; S.nod.t = Math.sin(time * 1.4) * 3 + 2;
    } else if (now === 'working') {
      if ((nextRead -= dt) <= 0) {
        readX += rand(3, 5);
        const wrapped = readX > 9;
        if (wrapped) { readX = -9; S.gy.t = S.gy.t > 6 ? 3 : S.gy.t + 2.5; }
        S.gx.t = readX; nextRead = wrapped ? 0.35 : rand(0.16, 0.3);
      }
      if (S.gy.t < 3) S.gy.t = 3;
      S.nod.t = 1.5 + Math.sin(time * 1.3) * 1.2;
    } else if (now === 'waiting') {
      S.gx.t = Math.sin(time * 0.7) * 2; S.gy.t = -2; S.nod.t = 0;
      S.tilt.t = M.tilt + Math.sin(time * 1.1) * 1.5;
    } else {
      S.gx.t = 0; S.gy.t = 0; S.nod.t = 0;
      // A few hops; then he is just pleased.
      if (hops > 0 && (nextHop -= dt) <= 0 && hopY === 0 && hopDelay < 0) { hops--; S.sq.v -= 3.2; hopDelay = 0.11; nextHop = rand(1.4, 2.4); }
    }
    habit(dt); snooze(dt); drift(dt);
    if (hopDelay >= 0 && (hopDelay -= dt) < 0) { hopV = -260; S.sq.v += 4; }
    const tiltVel = (S.tilt.x - prevTilt) / Math.max(dt, 1e-3);
    prevTilt = S.tilt.x;
    S.earL.t = -M.ears - tiltVel * 0.06; S.earR.t = M.ears - tiltVel * 0.06;
  }

  function render(dt, snap) {
    if (snap) for (const s of Object.values(S)) { s.x = s.t; s.v = 0; }
    const breathe = reduce.matches ? 0 : Math.sin(time * 2 * Math.PI / 3.8);
    if (hopY < 0 || hopV !== 0) {
      hopV += 900 * dt; hopY += hopV * dt;
      if (hopY >= 0) { hopY = 0; hopV = 0; S.sq.v -= 3.5; }
    }
    // A turn is a card flip seen from the front: his width goes through zero, and he changes clothes there.
    const flip = Math.abs(Math.cos(S.turn.x * Math.PI * 2));
    if (next && S.turn.x > 0.25) { const to = next; next = null; dress(to); S.wear.x = 0; S.wear.v = 0; S.sq.v += 3; }
    const sx = S.sq.x * (1 + breathe * 0.006) * Math.max(0.04, flip), sy = (2 - S.sq.x) * (1 + breathe * 0.012);
    v.body.setAttribute('transform', `translate(0 ${hopY.toFixed(2)}) translate(150 234) scale(${sx.toFixed(4)} ${sy.toFixed(4)}) translate(-150 -234)`);
    v.shadow.setAttribute('rx', (86 * (1 + hopY / 300)).toFixed(1));
    v.shadow.setAttribute('opacity', (0.35 * (1 + hopY / 200)).toFixed(3));
    v.head.setAttribute('transform', `rotate(${(S.tilt.x + S.nod.x * 0.3).toFixed(2)} 150 234) translate(0 ${S.nod.x.toFixed(2)})`);
    v.earL.setAttribute('transform', `rotate(${clampEar(S.earL.x).toFixed(2)} 95 128)`);
    v.earR.setAttribute('transform', `rotate(${clampEar(S.earR.x).toFixed(2)} 205 128)`);
    v.eyes.setAttribute('transform', `translate(${S.gx.x.toFixed(2)} ${S.gy.x.toFixed(2)})`);
    // Clothes drop onto him from above; what he holds grows out of his paw.
    const on = S.wear.x, there = Math.max(0, Math.min(1, on * 2.4)).toFixed(3);
    v.hat.setAttribute('transform', `translate(0 ${((on - 1) * 110).toFixed(2)}) rotate(${((1 - on) * 16 - S.earL.x * 0.12).toFixed(2)} 150 96)`);
    // The shades turn with his head; a glass and spectacles only follow his eyes a little.
    v.face.setAttribute('transform', `translate(${(S.gx.x * (outfit === 'bouncer' ? 0.8 : 0.35)).toFixed(2)} ${((on - 1) * 60 + S.gy.x * 0.35).toFixed(2)})`);
    v.held.setAttribute('transform', `translate(${carry[0].toFixed(2)} ${((1 - on) * 34 + S.nod.x * 0.8 + carry[1]).toFixed(2)}) rotate(${carry[2].toFixed(2)} ${outfit === 'night' ? '60 240' : '226 234'})`);
    if (tool) tool.node.setAttribute('transform', `rotate(${(tool.at[0] + toolTurn).toFixed(2)} ${tool.at[1]} ${tool.at[2]})`);
    for (const layer of [v.suit, v.face, v.hat, v.held]) layer.setAttribute('opacity', there);
    // Behind the shades there is nothing to see.
    const plainEye = outfit === 'bouncer' ? 0 : Math.max(0, Math.min(1, 1 - S.smile.x - S.shut.x));
    const w = S.ew.x, h = Math.max(2, S.eh.x * open * (1 - S.smile.x * 0.85)), r = Math.min(w, h) / 2;
    for (const { cx, r: rect } of v.pupils) {
      const big = cx === 182 ? 1 + bigEye * Math.min(1, on) : 1, bw = w * big, bh = h * big;
      rect.setAttribute('x', (cx - bw / 2).toFixed(2)); rect.setAttribute('y', (162 - bh / 2).toFixed(2));
      rect.setAttribute('width', bw.toFixed(2)); rect.setAttribute('height', bh.toFixed(2));
      rect.setAttribute('rx', (r * big).toFixed(2)); rect.setAttribute('ry', (r * big).toFixed(2));
      rect.setAttribute('opacity', plainEye.toFixed(3));
    }
    for (const { cx, dir, r: rect } of v.lids) {
      const tall = S.eh.x * (cx === 182 ? 1 + bigEye : 1), edge = 162 - tall / 2 + tall * S.lid.x;
      rect.setAttribute('y', (edge - 60).toFixed(2));
      rect.setAttribute('transform', `rotate(${(S.slant.x * dir).toFixed(2)} ${cx} ${edge.toFixed(2)})`);
      rect.setAttribute('opacity', S.lid.x > 0.03 && plainEye > 0.5 ? '1' : '0');
    }
    for (const n of v.closed) n.setAttribute('opacity', Math.max(0, S.shut.x).toFixed(3));
    for (const c of v.highlights) c.setAttribute('opacity', (S.hi.x * open * plainEye * (S.lid.x > 0.2 ? 0 : 1)).toFixed(3));
    for (const { cx, p } of v.arches) {
      p.setAttribute('d', `M${cx - 17} 168 Q${cx} ${150 - S.smile.x * 4} ${cx + 17} 168`);
      p.setAttribute('opacity', Math.max(0, S.smile.x).toFixed(3));
    }
    const L = Math.max(0, S.lanes.x);
    v.laneEls.forEach((n, i) => n.setAttribute('opacity', (L * (0.3 + 0.7 * Math.max(0, Math.sin(time * 4 - i * 0.9)))).toFixed(3)));
  }

  // No frames while nobody can see him, or when the person wants no motion.
  function frame(now) {
    raf = 0;
    if (reduce.matches || !seen || document.hidden) return;
    // An icon is always in view: fewer frames do.
    if (close && now - last < 40) return run();
    const dt = Math.min(close ? 0.05 : 0.033, (now - last) / 1000);
    last = now; time += dt;
    blink(dt); behave(dt);
    for (const s of Object.values(S)) step(s, dt);
    render(dt);
    run();
  }
  function run() { if (!raf) raf = requestAnimationFrame(frame); }
  const onReduce = () => { if (reduce.matches) render(0, true); else run(); };
  const onVisible = () => { last = performance.now(); run(); };
  document.addEventListener('visibilitychange', onVisible);
  const sight = typeof IntersectionObserver === 'function'
    ? new IntersectionObserver(([it]) => { seen = it.isIntersecting; onVisible(); }) : null;
  sight?.observe(container);
  reduce.addEventListener('change', onReduce);

  setMood(options.mood || 'watching');
  if (options.outfit) setOutfit(options.outfit);
  render(0, true);
  run();

  return {
    setMood,
    setOutfit,
    get mood() { return mood; },
    get outfit() { return next ?? outfit; },
    destroy() {
      cancelAnimationFrame(raf);
      window.clearTimeout(later);
      window.removeEventListener('pointermove', onPointer);
      reduce.removeEventListener('change', onReduce);
      document.removeEventListener('visibilitychange', onVisible);
      sight?.disconnect();
      v.svg.remove();
    },
  };
}
