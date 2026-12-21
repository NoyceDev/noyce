// Jake mascot motion: draws Jake as SVG and animates him with damped springs.
// Presentation only. Moods: watching, working, waiting, done.

const NS = "http://www.w3.org/2000/svg";
const COLOURS = { light: "#FFB38A", mid: "#DD9064", dark: "#B85A2A", eye: "#1B1512" };

export type JakeMood = "watching" | "working" | "waiting" | "done";

type MoodTarget = { eye: [number, number]; hi: number; smile: number; tilt: number; ears: number; lanes: number };

/** Per-mood targets. eye = [width, height] in drawing units. */
export const MOODS: Record<JakeMood, MoodTarget> = {
  watching: { eye: [24, 44], hi: 0, smile: 0, tilt: 0, ears: 0, lanes: 0 },
  working: { eye: [24, 28], hi: 0, smile: 0, tilt: 2, ears: -7, lanes: 1 },
  waiting: { eye: [32, 34], hi: 1, smile: 0, tilt: -6, ears: 7, lanes: 0 },
  done: { eye: [26, 8], hi: 0, smile: 1, tilt: 0, ears: 4, lanes: 0 },
};

export type JakeHandle = { setMood(mood: JakeMood): void; hop(): void; destroy(): void };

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
export function mountJake(container: HTMLElement, options: { mood?: JakeMood; label?: string; followPointer?: boolean } = {}): JakeHandle {
  const { label = "Jake", followPointer = true } = options;
  const svg = el("svg", { viewBox: "0 0 300 280", role: "img", "aria-label": label });
  svg.style.overflow = "visible";
  const lanes = el("g", { "aria-hidden": "true" }, svg);
  const laneEls = ([["M236 44 L246 20 H256 L246 44 Z", COLOURS.light], ["M252 44 L262 20 H272 L262 44 Z", COLOURS.mid], ["M268 44 L278 20 H288 L278 44 Z", COLOURS.dark]] as const)
    .map(([d, fill]) => el("path", { d, fill, opacity: 0 }, lanes));
  const shadow = el("ellipse", { cx: 150, cy: 262, rx: 86, ry: 8, fill: "#000", opacity: 0.35 }, svg);
  const body = el("g", {}, svg);
  const head = el("g", {}, body);
  const earL = el("g", {}, head);
  el("path", { d: "M60 132 L82 50 L134 102 Z", fill: COLOURS.mid }, earL);
  el("path", { d: "M80 78 L83.75 64 L104 88 Z", fill: COLOURS.light }, earL);
  const earR = el("g", {}, head);
  el("path", { d: "M240 132 L218 50 L166 102 Z", fill: COLOURS.mid }, earR);
  el("path", { d: "M220 78 L216.25 64 L196 88 Z", fill: COLOURS.light }, earR);
  el("path", { d: "M56 138 Q56 96 100 96 H200 Q244 96 244 138 V190 A44 44 0 0 1 200 234 H100 A44 44 0 0 1 56 190 Z", fill: COLOURS.mid }, head);
  const eyes = el("g", {}, head);
  const pupils = [118, 182].map((cx) => ({ cx, rect: el("rect", { fill: COLOURS.eye }, eyes) }));
  const highlights = [124, 188].map((cx) => el("circle", { cx, cy: 155, r: 5, fill: COLOURS.light, opacity: 0 }, eyes));
  const arches = [118, 182].map((cx) => ({ cx, path: el("path", { fill: "none", stroke: COLOURS.eye, "stroke-width": 10, "stroke-linecap": "round", opacity: 0 }, eyes) }));
  container.append(svg);

  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const S = {
    gx: spring(0, 120, 14), gy: spring(0, 120, 14),
    ew: spring(24, 220, 18), eh: spring(44, 220, 18),
    hi: spring(0, 90, 14), smile: spring(0, 90, 14),
    tilt: spring(0, 60, 11), nod: spring(0, 90, 10),
    earL: spring(0, 220, 13), earR: spring(0, 220, 13),
    sq: spring(1, 380, 14), lanes: spring(0, 40, 12),
  };
  const springs = Object.values(S);
  let mood: JakeMood = "watching", time = 0, last = performance.now(), raf = 0, prevTilt = 0;
  let open = 1, blinkT = 0, nextBlink = 2, nextGlance = 1, nextFlick = 4, nextRead = 0, readX = -8;
  let hopY = 0, hopV = 0, nextHop = 0.6, hopDelay = -1, lastPointer = -10;
  let pointer: [number, number] | null = null;

  const onPointer = (event: PointerEvent) => {
    const r = svg.getBoundingClientRect();
    if (!r.width) return;
    pointer = [(event.clientX - (r.left + r.width / 2)) / r.width, (event.clientY - (r.top + r.height * 0.55)) / r.height];
    lastPointer = time;
  };
  if (followPointer) window.addEventListener("pointermove", onPointer, { passive: true });

  function hop() {
    if (reduce.matches || hopY !== 0 || hopDelay >= 0) return;
    S.sq.v -= 3.2; hopDelay = 0.11;
  }

  function setMood(next: JakeMood) {
    mood = next;
    const M = MOODS[next];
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

  function behave(dt: number) {
    const M = MOODS[mood];
    if ((nextFlick -= dt) <= 0) { (Math.random() < 0.5 ? S.earL : S.earR).v += rand(-110, 110); nextFlick = rand(3, 8); }
    if (mood === "watching") {
      if (pointer && time - lastPointer < 2.5) {
        S.gx.t = Math.max(-11, Math.min(11, pointer[0] * 30));
        S.gy.t = Math.max(-7, Math.min(7, pointer[1] * 22));
      } else if ((nextGlance -= dt) <= 0) { S.gx.t = rand(-10, 10); S.gy.t = rand(-5, 4); nextGlance = rand(0.9, 3.2); }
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
      if ((nextHop -= dt) <= 0) { hop(); nextHop = rand(1.4, 2.4); }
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
    const sx = S.sq.x * (1 + breathe * 0.006), sy = (2 - S.sq.x) * (1 + breathe * 0.012);
    body.setAttribute("transform", `translate(0 ${hopY.toFixed(2)}) translate(150 234) scale(${sx.toFixed(4)} ${sy.toFixed(4)}) translate(-150 -234)`);
    shadow.setAttribute("rx", (86 * (1 + hopY / 300)).toFixed(1));
    shadow.setAttribute("opacity", (0.35 * (1 + hopY / 200)).toFixed(3));
    head.setAttribute("transform", `rotate(${(S.tilt.x + S.nod.x * 0.3).toFixed(2)} 150 234) translate(0 ${S.nod.x.toFixed(2)})`);
    earL.setAttribute("transform", `rotate(${clampEar(S.earL.x).toFixed(2)} 95 128)`);
    earR.setAttribute("transform", `rotate(${clampEar(S.earR.x).toFixed(2)} 205 128)`);
    eyes.setAttribute("transform", `translate(${S.gx.x.toFixed(2)} ${S.gy.x.toFixed(2)})`);
    const w = S.ew.x, h = Math.max(2, S.eh.x * open * (1 - S.smile.x * 0.85)), r = Math.min(w, h) / 2;
    for (const { cx, rect } of pupils) {
      rect.setAttribute("x", (cx - w / 2).toFixed(2)); rect.setAttribute("y", (162 - h / 2).toFixed(2));
      rect.setAttribute("width", w.toFixed(2)); rect.setAttribute("height", h.toFixed(2));
      rect.setAttribute("rx", r.toFixed(2)); rect.setAttribute("ry", r.toFixed(2));
      rect.setAttribute("opacity", (1 - S.smile.x).toFixed(3));
    }
    for (const c of highlights) c.setAttribute("opacity", (S.hi.x * open).toFixed(3));
    for (const { cx, path } of arches) {
      path.setAttribute("d", `M${cx - 17} 168 Q${cx} ${150 - S.smile.x * 4} ${cx + 17} 168`);
      path.setAttribute("opacity", Math.max(0, S.smile.x).toFixed(3));
    }
    const L = Math.max(0, S.lanes.x);
    laneEls.forEach((n, i) => n.setAttribute("opacity", (L * (0.3 + 0.7 * Math.max(0, Math.sin(time * 4 - i * 0.9)))).toFixed(3)));
  }

  function frame(now: number) {
    const dt = Math.min(0.033, (now - last) / 1000);
    last = now; time += dt;
    if (!reduce.matches && !document.hidden) {
      blink(dt); behave(dt);
      for (const s of springs) step(s, dt);
      render(dt);
    }
    raf = requestAnimationFrame(frame);
  }
  const onReduce = () => { if (reduce.matches) render(0, true); };
  reduce.addEventListener("change", onReduce);

  setMood(options.mood ?? "watching");
  render(0, true);
  raf = requestAnimationFrame(frame);

  return {
    setMood,
    hop,
    destroy() {
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onPointer);
      reduce.removeEventListener("change", onReduce);
      svg.remove();
    },
  };
}
