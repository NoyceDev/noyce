// Jake mascot motion: draws Jake as SVG and animates him with damped springs.
// Presentation only. The first four moods are the app's; the others are for play on the site.

import { drawOutfit, type JakeOutfit } from "./jake-outfits";

const NS = "http://www.w3.org/2000/svg";
const COLOURS = { light: "#FFB38A", mid: "#DD9064", dark: "#B85A2A", eye: "#1B1512" };

export type JakeMood = "watching" | "working" | "waiting" | "done" | "sleepy" | "suspicious" | "smug" | "startled" | "dizzy" | "love" | "annoyed";

/** lid = how far the eyelid covers the eye (0..1), slant = its angle, shut = closed eyes, heart and swirl replace the eyes. */
type MoodTarget = { eye: [number, number]; hi: number; smile: number; tilt: number; ears: number; lanes: number; lid?: number; slant?: number; shut?: number; heart?: number; swirl?: number };

/** Per-mood targets. eye = [width, height] in drawing units. */
export const MOODS: Record<JakeMood, MoodTarget> = {
  watching: { eye: [24, 44], hi: 0, smile: 0, tilt: 0, ears: 0, lanes: 0 },
  working: { eye: [24, 28], hi: 0, smile: 0, tilt: 2, ears: -7, lanes: 1 },
  waiting: { eye: [32, 34], hi: 1, smile: 0, tilt: -6, ears: 7, lanes: 0 },
  done: { eye: [26, 8], hi: 0, smile: 1, tilt: 0, ears: 4, lanes: 0 },
  sleepy: { eye: [26, 8], hi: 0, smile: 0, tilt: 7, ears: 12, lanes: 0, shut: 1 },
  suspicious: { eye: [28, 38], hi: 0, smile: 0, tilt: -4, ears: -5, lanes: 0, lid: 0.42, slant: 7 },
  smug: { eye: [30, 38], hi: 1, smile: 0, tilt: 5, ears: 2, lanes: 0, lid: 0.45, slant: -3 },
  startled: { eye: [36, 54], hi: 1, smile: 0, tilt: 0, ears: -10, lanes: 0 },
  dizzy: { eye: [26, 26], hi: 0, smile: 0, tilt: 0, ears: 9, lanes: 0, swirl: 1 },
  love: { eye: [26, 26], hi: 0, smile: 0, tilt: -3, ears: 5, lanes: 0, heart: 1 },
  annoyed: { eye: [28, 34], hi: 0, smile: 0, tilt: 0, ears: 13, lanes: 0, lid: 0.5, slant: 15 },
};

export type JakeHandle = {
  readonly mood: JakeMood;
  readonly outfit: JakeOutfit;
  setMood(mood: JakeMood): void;
  /** Change clothes. He turns once like a card and is dressed when he faces you again. */
  setOutfit(outfit: JakeOutfit): void;
  hop(): void;
  /** One full turn on the spot. */
  spin(): void;
  /** Squash him, as when he catches something. */
  squash(): void;
  destroy(): void;
};

function el(tag: string, attrs: Record<string, string | number>, parent?: Element): SVGElement {
  const node = document.createElementNS(NS, tag) as SVGElement;
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
  parent?.append(node);
  return node;
}

type Spring = { x: number; v: number; t: number; k: number; d: number };
const spring = (value: number, k = 170, d = 16): Spring => ({ x: value, v: 0, t: value, k, d });
const step = (s: Spring, dt: number) => { s.v += ((s.t - s.x) * s.k - s.v * s.d) * dt; s.x += s.v * dt; };
const rand = (a: number, b: number) => a + Math.random() * (b - a);
const clampEar = (a: number) => Math.max(-14, Math.min(14, a));

/** Draw and animate Jake inside `container`. */
export function mountJake(container: HTMLElement, options: { mood?: JakeMood; outfit?: JakeOutfit; label?: string; followPointer?: boolean; /** Only his head, as an icon: no floor, no air around him. */ close?: boolean } = {}): JakeHandle {
  const { label = "Jake", followPointer = true, close = false } = options;
  const svg = el("svg", { viewBox: "0 0 300 280", role: "img", "aria-label": label });
  svg.style.overflow = "visible";
  const lanes = el("g", { "aria-hidden": "true" }, svg);
  const laneEls = ([["M236 44 L246 20 H256 L246 44 Z", COLOURS.light], ["M252 44 L262 20 H272 L262 44 Z", COLOURS.mid], ["M268 44 L278 20 H288 L278 44 Z", COLOURS.dark]] as const)
    .map(([d, fill]) => el("path", { d, fill, opacity: 0 }, lanes));
  const shadow = el("ellipse", { cx: 150, cy: 262, rx: 86, ry: 8, fill: "#000", opacity: 0.35, display: close ? "none" : "inline" }, svg);
  const body = el("g", {}, svg);
  const head = el("g", {}, body);
  const earL = el("g", {}, head);
  el("path", { d: "M60 132 L82 50 L134 102 Z", fill: COLOURS.mid }, earL);
  el("path", { d: "M80 78 L83.75 64 L104 88 Z", fill: COLOURS.light }, earL);
  const earR = el("g", {}, head);
  el("path", { d: "M240 132 L218 50 L166 102 Z", fill: COLOURS.mid }, earR);
  el("path", { d: "M220 78 L216.25 64 L196 88 Z", fill: COLOURS.light }, earR);
  el("path", { d: "M56 138 Q56 96 100 96 H200 Q244 96 244 138 V190 A44 44 0 0 1 200 234 H100 A44 44 0 0 1 56 190 Z", fill: COLOURS.mid }, head);
  const suit = el("g", {}, head);
  const eyes = el("g", {}, head);
  const pupils = [118, 182].map((cx) => ({ cx, rect: el("rect", { fill: COLOURS.eye }, eyes) }));
  const highlights = [124, 188].map((cx) => el("circle", { cx, cy: 155, r: 5, fill: COLOURS.light, opacity: 0 }, eyes));
  const arches = [118, 182].map((cx) => ({ cx, path: el("path", { fill: "none", stroke: COLOURS.eye, "stroke-width": 10, "stroke-linecap": "round", opacity: 0 }, eyes) }));
  // Eyelids are the colour of his head and slide down over the eyes.
  const lids = [118, 182].map((cx, i) => ({ cx, dir: i ? -1 : 1, rect: el("rect", { x: cx - 30, width: 60, height: 60, fill: COLOURS.mid, opacity: 0 }, eyes) }));
  const closed = [118, 182].map((cx) => el("path", { d: `M${cx - 17} 160 Q${cx} 176 ${cx + 17} 160`, fill: "none", stroke: COLOURS.eye, "stroke-width": 9, "stroke-linecap": "round", opacity: 0 }, eyes));
  const hearts = [118, 182].map((cx) => ({ cx, path: el("path", { d: "M0 17 C-26 -1 -17 -20 -7 -18 C-3 -17 0 -13 0 -10 C0 -13 3 -17 7 -18 C17 -20 26 -1 0 17 Z", fill: "#C2352B", opacity: 0 }, eyes) }));
  const swirls = [118, 182].map((cx) => ({ cx, path: el("path", { d: "M0 0 C5 -6 11 0 7 6 C1 14 -13 9 -12 -3 C-10 -17 9 -20 17 -7", fill: "none", stroke: COLOURS.eye, "stroke-width": 6, "stroke-linecap": "round", opacity: 0 }, eyes) }));
  const face = el("g", {}, head);
  const hat = el("g", {}, head);
  const held = el("g", {}, body);
  const fx = el("g", { "aria-hidden": "true" }, svg);
  container.append(svg);

  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const S = {
    gx: spring(0, 120, 14), gy: spring(0, 120, 14),
    ew: spring(24, 220, 18), eh: spring(44, 220, 18),
    hi: spring(0, 90, 14), smile: spring(0, 90, 14),
    tilt: spring(0, 60, 11), nod: spring(0, 90, 10),
    earL: spring(0, 220, 13), earR: spring(0, 220, 13),
    sq: spring(1, 380, 14), lanes: spring(0, 40, 12),
    lid: spring(0, 160, 17), slant: spring(0, 160, 17), shut: spring(0, 130, 18), heart: spring(0, 200, 14), swirl: spring(0, 160, 18),
    wear: spring(1, 190, 13), shades: spring(0, 150, 13), turn: spring(0, 46, 13),
  };
  const springs = Object.values(S);
  let mood: JakeMood = "watching", time = 0, last = performance.now(), raf = 0, prevTilt = 0;
  let open = 1, blinkT = 0, nextBlink = 2, nextGlance = 1, nextFlick = 4, nextRead = 0, readX = -8;
  let hopY = 0, hopV = 0, nextHop = 0.6, hopDelay = -1, lastPointer = -10;
  let pointer: [number, number] | null = null;
  let outfit: JakeOutfit = options.outfit ?? "plain", nextOutfit: JakeOutfit | null = null, flip = 1, bigEye = 0;
  let nextFx = 0, visible = true;
  // While the page is paused he does nothing by himself, but still answers whoever plays with him: seconds left of that.
  let awake = 0;
  const paused = () => document.documentElement.dataset.jakeStill !== undefined;
  const stir = (seconds = 2.5) => { awake = Math.max(awake, seconds); };
  const bits: { node: SVGElement; x: number; y: number; vx: number; vy: number; age: number; life: number; size: number }[] = [];

  function dress(next: JakeOutfit) {
    outfit = next;
    for (const layer of [suit, face, hat, held]) layer.replaceChildren();
    // As an icon he fills the box; a hat and what he holds need a little more room.
    if (close) svg.setAttribute("viewBox", next === "plain" ? "46 40 208 208" : "22 22 256 256");
    bigEye = drawOutfit(next, { suit, face, hat, held }, el);
  }

  /** Small things that float off him: z when he sleeps, hearts, stars. */
  function emit(kind: "z" | "heart" | "star") {
    const shape = { z: "M-8 -8 H8 L-8 8 H8", heart: "M0 9 C-14 0 -9 -11 -4 -10 C-1 -9 0 -7 0 -5 C0 -7 1 -9 4 -10 C9 -11 14 0 0 9 Z", star: "M0 -10 L3 -3 L10 0 L3 3 L0 10 L-3 3 L-10 0 L-3 -3 Z" }[kind];
    const node = el("path", kind === "z" ? { d: shape, fill: "none", stroke: COLOURS.light, "stroke-width": 4, "stroke-linecap": "round", "stroke-linejoin": "round" } : { d: shape, fill: kind === "heart" ? "#E8604C" : "#F4C95F" }, fx);
    const side = kind === "z" ? 1 : Math.random() < 0.5 ? -1 : 1;
    bits.push({ node, x: 150 + side * rand(50, 96), y: rand(64, 110), vx: side * rand(6, 26), vy: rand(-62, -38), age: 0, life: kind === "z" ? 2.4 : 1.5, size: rand(0.8, 1.5) });
  }

  const onPointer = (event: PointerEvent) => {
    const r = svg.getBoundingClientRect();
    if (!r.width) return;
    pointer = [(event.clientX - (r.left + r.width / 2)) / r.width, (event.clientY - (r.top + r.height * 0.55)) / r.height];
    lastPointer = time;
    stir(0.6);
  };
  if (followPointer) window.addEventListener("pointermove", onPointer, { passive: true });

  function hop() {
    if (reduce.matches || hopY !== 0 || hopDelay >= 0) return;
    stir();
    S.sq.v -= 3.2; hopDelay = 0.11;
  }

  function setOutfit(next: JakeOutfit) {
    if (next === (nextOutfit ?? outfit)) return;
    if (reduce.matches || !visible) { nextOutfit = null; dress(next); render(0, true); return; }
    stir();
    nextOutfit = next;
    S.turn.x = 0; S.turn.v = 0; S.turn.t = 1;
  }

  function spin() {
    if (reduce.matches) return;
    stir();
    S.turn.x = 0; S.turn.v = 4; S.turn.t = 3;
  }

  function setMood(next: JakeMood) {
    stir();
    mood = next;
    const M: MoodTarget = MOODS[next];
    S.lid.t = M.lid ?? 0; S.slant.t = M.slant ?? 0; S.shut.t = M.shut ?? 0; S.heart.t = M.heart ?? 0; S.swirl.t = M.swirl ?? 0;
    S.shades.t = next === "startled" || next === "dizzy" || next === "love" ? 1 : 0;
    nextFx = 0.15;
    if (next === "startled") hop();
    S.ew.t = M.eye[0]; S.eh.t = M.eye[1]; S.hi.t = M.hi; S.smile.t = M.smile; S.tilt.t = M.tilt; S.lanes.t = M.lanes;
    S.earL.v += rand(-60, 60); S.earR.v += rand(-60, 60); S.sq.v += 2.2;
    if (next === "done") nextHop = 0.25;
    if (reduce.matches) render(0, true);
  }

  function blink(dt: number) {
    if (blinkT > 0) {
      blinkT -= dt;
      const p = 1 - Math.max(0, blinkT) / 0.18;
      open = Math.max(0.06, p < 0.4 ? 1 - p / 0.4 : (p - 0.4) / 0.6);
      return;
    }
    open = 1;
    if ((nextBlink -= dt) <= 0) { blinkT = 0.18; nextBlink = Math.random() < 0.2 ? 0.25 : rand(2.2, 6); }
  }

  /** `alone`: also what he does by himself, such as looking around. */
  function behave(dt: number, alone: boolean) {
    const M = MOODS[mood];
    if (alone && (nextFlick -= dt) <= 0) { (Math.random() < 0.5 ? S.earL : S.earR).v += rand(-110, 110); nextFlick = rand(3, 8); }
    if ((alone || (awake > 0 && mood !== "sleepy")) && (mood === "sleepy" || mood === "love" || mood === "dizzy") && (nextFx -= dt) <= 0) {
      emit(mood === "sleepy" ? "z" : mood === "love" ? "heart" : "star");
      nextFx = mood === "sleepy" ? 1.1 : 0.34;
    }
    if (mood === "sleepy" || mood === "love") { S.gx.t = 0; S.gy.t = mood === "sleepy" ? 5 : 0; S.nod.t = Math.sin(time * 1.4) * 3 + 2; }
    else if (mood === "dizzy") { S.gx.t = Math.cos(time * 5) * 4; S.gy.t = Math.sin(time * 5) * 3; S.tilt.t = Math.sin(time * 3.4) * 9; }
    else if (mood === "watching" || mood === "suspicious" || mood === "smug" || mood === "startled" || mood === "annoyed") {
      if (pointer && time - lastPointer < 2.5) {
        S.gx.t = Math.max(-11, Math.min(11, pointer[0] * 30));
        S.gy.t = Math.max(-7, Math.min(7, pointer[1] * 22));
      } else if (alone && (nextGlance -= dt) <= 0) { S.gx.t = rand(-10, 10); S.gy.t = rand(-5, 4); nextGlance = rand(0.9, 3.2); }
      S.nod.t = 0;
    } else if (mood === "working") {
      if ((nextRead -= dt) <= 0) {
        readX += rand(3, 5);
        const wrapped = readX > 9;
        if (wrapped) { readX = -9; S.gy.t = S.gy.t > 6 ? 3 : S.gy.t + 2.5; }
        S.gx.t = readX; nextRead = wrapped ? 0.35 : rand(0.16, 0.3);
      }
      if (S.gy.t < 3) S.gy.t = 3;
      S.nod.t = 1.5 + Math.sin(time * 1.3) * 1.2;
    } else if (mood === "waiting") {
      S.gx.t = Math.sin(time * 0.7) * 2; S.gy.t = -2; S.nod.t = 0;
      S.tilt.t = M.tilt + Math.sin(time * 1.1) * 1.5;
    } else {
      S.gx.t = 0; S.gy.t = 0; S.nod.t = 0;
      if (alone && (nextHop -= dt) <= 0) { hop(); nextHop = rand(1.4, 2.4); }
    }
    if (hopDelay >= 0 && (hopDelay -= dt) < 0) { hopV = -260; S.sq.v += 4; }
    const tiltVel = (S.tilt.x - prevTilt) / Math.max(dt, 1e-3);
    prevTilt = S.tilt.x;
    S.earL.t = -M.ears - tiltVel * 0.06; S.earR.t = M.ears - tiltVel * 0.06;
  }

  function render(dt: number, snap = false) {
    if (snap) for (const s of springs) { s.x = s.t; s.v = 0; }
    const breathe = reduce.matches ? 0 : Math.sin(time * 2 * Math.PI / 3.8);
    if (hopY < 0 || hopV !== 0) {
      hopV += 900 * dt; hopY += hopV * dt;
      if (hopY >= 0) { hopY = 0; hopV = 0; S.sq.v -= 3.5; }
    }
    // A turn is a card flip seen from the front: his width goes through zero, and he changes clothes there.
    flip = Math.cos(S.turn.x * Math.PI * 2);
    if (nextOutfit && S.turn.x > 0.25) { dress(nextOutfit); nextOutfit = null; S.wear.x = 0; S.wear.v = 0; S.sq.v += 3; }
    const facing = Math.abs(flip) < 0.04 ? 0.04 : Math.abs(flip);
    const sx = S.sq.x * (1 + breathe * 0.006) * facing, sy = (2 - S.sq.x) * (1 + breathe * 0.012);
    body.setAttribute("transform", `translate(0 ${hopY.toFixed(2)}) translate(150 234) scale(${sx.toFixed(4)} ${sy.toFixed(4)}) translate(-150 -234)`);
    shadow.setAttribute("rx", (86 * (1 + hopY / 300)).toFixed(1));
    shadow.setAttribute("opacity", (0.35 * (1 + hopY / 200)).toFixed(3));
    head.setAttribute("transform", `rotate(${(S.tilt.x + S.nod.x * 0.3).toFixed(2)} 150 234) translate(0 ${S.nod.x.toFixed(2)})`);
    earL.setAttribute("transform", `rotate(${clampEar(S.earL.x).toFixed(2)} 95 128)`);
    earR.setAttribute("transform", `rotate(${clampEar(S.earR.x).toFixed(2)} 205 128)`);
    eyes.setAttribute("transform", `translate(${S.gx.x.toFixed(2)} ${S.gy.x.toFixed(2)})`);
    // Clothes drop onto him from above; what he holds grows out of his paw.
    const on = S.wear.x, hidden = Math.max(0, Math.min(1, on * 2.4));
    hat.setAttribute("transform", `translate(0 ${((on - 1) * 110).toFixed(2)}) rotate(${((1 - on) * 16 - S.earL.x * 0.12).toFixed(2)} 150 96)`);
    hat.setAttribute("opacity", hidden.toFixed(3));
    face.setAttribute("transform", `translate(${(S.gx.x * 0.35).toFixed(2)} ${((on - 1) * 60 + S.gy.x * 0.35 + S.shades.x * (outfit === "bouncer" ? 27 : 0)).toFixed(2)})`);
    face.setAttribute("opacity", hidden.toFixed(3));
    held.setAttribute("transform", `translate(0 ${((1 - on) * 34 + S.nod.x * 0.8).toFixed(2)})`);
    held.setAttribute("opacity", hidden.toFixed(3));
    suit.setAttribute("opacity", hidden.toFixed(3));
    // Behind the shades there is nothing to see until they slide down.
    const seenEye = outfit === "bouncer" ? Math.max(0, Math.min(1, S.shades.x * 2)) : 1;
    const plainEye = Math.max(0, Math.min(1, 1 - S.smile.x - S.shut.x - S.heart.x - S.swirl.x)) * seenEye;
    const w = S.ew.x, h = Math.max(2, S.eh.x * open * (1 - S.smile.x * 0.85)), r = Math.min(w, h) / 2;
    for (const { cx, rect } of pupils) {
      const big = cx === 182 ? 1 + bigEye * Math.min(1, on) : 1, bw = w * big, bh = h * big;
      rect.setAttribute("x", (cx - bw / 2).toFixed(2)); rect.setAttribute("y", (162 - bh / 2).toFixed(2));
      rect.setAttribute("width", bw.toFixed(2)); rect.setAttribute("height", bh.toFixed(2));
      rect.setAttribute("rx", (r * big).toFixed(2)); rect.setAttribute("ry", (r * big).toFixed(2));
      rect.setAttribute("opacity", plainEye.toFixed(3));
    }
    for (const { cx, dir, rect } of lids) {
      const tall = S.eh.x * (cx === 182 ? 1 + bigEye : 1), edge = 162 - tall / 2 + tall * S.lid.x;
      rect.setAttribute("y", (edge - 60).toFixed(2));
      rect.setAttribute("transform", `rotate(${(S.slant.x * dir).toFixed(2)} ${cx} ${edge.toFixed(2)})`);
      rect.setAttribute("opacity", S.lid.x > 0.03 && plainEye > 0.5 ? "1" : "0");
    }
    for (const n of closed) n.setAttribute("opacity", Math.max(0, S.shut.x).toFixed(3));
    for (const { cx, path } of hearts) {
      path.setAttribute("transform", `translate(${cx} 162) scale(${(Math.max(0, S.heart.x) * (1.05 + Math.sin(time * 7) * 0.08)).toFixed(3)})`);
      path.setAttribute("opacity", S.heart.x > 0.05 ? "1" : "0");
    }
    for (const { cx, path } of swirls) {
      path.setAttribute("transform", `translate(${cx} 162) rotate(${((time * 300) % 360).toFixed(1)})`);
      path.setAttribute("opacity", Math.max(0, S.swirl.x).toFixed(3));
    }
    for (let i = bits.length - 1; i >= 0; i--) {
      const b = bits[i];
      b.age += dt; b.x += (b.vx + Math.sin(b.age * 4) * 14) * dt; b.y += b.vy * dt;
      if (b.age >= b.life) { b.node.remove(); bits.splice(i, 1); continue; }
      const p = b.age / b.life;
      b.node.setAttribute("transform", `translate(${b.x.toFixed(1)} ${b.y.toFixed(1)}) scale(${(b.size * Math.min(1, p * 5)).toFixed(3)})`);
      b.node.setAttribute("opacity", (p < 0.6 ? 1 : (1 - p) / 0.4).toFixed(3));
    }
    for (const c of highlights) c.setAttribute("opacity", (S.hi.x * open * plainEye * (S.lid.x > 0.2 ? 0 : 1)).toFixed(3));
    for (const { cx, path } of arches) {
      path.setAttribute("d", `M${cx - 17} 168 Q${cx} ${150 - S.smile.x * 4} ${cx + 17} 168`);
      path.setAttribute("opacity", Math.max(0, S.smile.x).toFixed(3));
    }
    const L = Math.max(0, S.lanes.x);
    laneEls.forEach((n, i) => n.setAttribute("opacity", (L * (0.3 + 0.7 * Math.max(0, Math.sin(time * 4 - i * 0.9)))).toFixed(3)));
  }

  function frame(now: number) {
    const dt = Math.min(0.033, (now - last) / 1000);
    last = now;
    const alone = !paused();
    awake = Math.max(0, awake - dt);
    // Paused, he still finishes a hop and what already floats off him.
    if (!reduce.matches && !document.hidden && (alone || awake > 0 || hopY !== 0 || hopV !== 0 || hopDelay >= 0 || bits.length)) {
      time += dt;
      if (alone) blink(dt); else { blinkT = 0; open = 1; }
      behave(dt, alone);
      // Two half steps keep the stiff springs steady when a frame is late.
      for (let i = 0; i < 2; i++) for (const s of springs) step(s, dt / 2);
      render(dt);
    }
    raf = visible ? requestAnimationFrame(frame) : 0;
  }
  // Several of him share a page, so only those on screen cost anything.
  const seen = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    if (visible && !raf) { last = performance.now(); raf = requestAnimationFrame(frame); }
  }, { rootMargin: "80px" });
  seen?.observe(container);
  const onReduce = () => { if (reduce.matches) render(0, true); };
  reduce.addEventListener("change", onReduce);

  dress(outfit);
  setMood(options.mood ?? "watching");
  render(0, true);
  raf = requestAnimationFrame(frame);

  return {
    get mood() { return mood; },
    get outfit() { return nextOutfit ?? outfit; },
    setMood,
    setOutfit,
    hop,
    spin,
    squash() { stir(); S.sq.v += 7; S.earL.v -= 160; S.earR.v += 160; },
    destroy() {
      seen?.disconnect();
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onPointer);
      reduce.removeEventListener("change", onReduce);
      svg.remove();
    },
  };
}
