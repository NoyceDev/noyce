"use client";

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import type { JakeHandle, JakeMood } from "../../lib/jake-motion";
import JakeArrival from "./JakeArrival";
import { JakeFace } from "./JakeChat";
import JakeMascot from "./JakeMascot";
import JakePhone from "./JakePhone";
import JakeText from "./JakeText";
import { CREW } from "./crew";
import { useInView, useReducedMotion, useStepper } from "./hooks";

type Play = { mood: JakeMood; line: string };

const POKES: Play[] = [
  { mood: "startled", line: "Hey." },
  { mood: "smug", line: "That tickles." },
  { mood: "suspicious", line: "What are you doing?" },
  { mood: "annoyed", line: "Okay. Enough." },
];
const DIZZY: Play = { mood: "dizzy", line: "The room is spinning." };
const PETTED: Play = { mood: "love", line: "Don't stop." };
const WOKEN: Play = { mood: "startled", line: "I wasn't asleep." };

/** The chat on the phone plays from your message to his last one. */
function useChat(key: string, playing: boolean, reduce: boolean) {
  const [shown, setShown] = useState({ key, beat: 0 });
  const beat = shown.key === key ? shown.beat : 0;
  useEffect(() => {
    if (reduce) { setShown({ key, beat: 4 }); return; }
    if (!playing || beat >= 4) return;
    const timer = window.setTimeout(() => setShown({ key, beat: beat + 1 }), [550, 950, 700, 1100][beat]);
    return () => window.clearTimeout(timer);
  }, [key, beat, playing, reduce]);
  return beat;
}

/**
 * Jake in the middle, his jobs floating around him. Throw him one and he dresses for it.
 * While you are texting him (the page's button), everything but him and the phone makes room.
 */
export default function JakeStage({ texting, onClose }: { texting: boolean; onClose: () => void }) {
  const center = useRef<HTMLDivElement>(null);
  const place = useRef<number | null>(null);
  const [asked, setAsked] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const spot = useRef<HTMLButtonElement>(null);
  const jake = useRef<JakeHandle | null>(null);
  const inView = useInView(root, "0px");
  const reduce = useReducedMotion();
  const [still, setStill] = useState(false);
  const moving = inView && !still && !reduce && !texting;
  const { step, auto, choose } = useStepper(CREW.length, 7600, moving);
  const who = CREW[step];
  const beat = useChat(who.id, inView && !texting, reduce || still);
  const [answer, setAnswer] = useState<{ id: string; yes: boolean } | null>(null);
  const answered = answer?.id === who.id ? answer : null;
  const [play, setPlay] = useState<Play | null>(null);
  const [recent, setRecent] = useState<string[]>(() => CREW.map((it) => it.id));
  const [asleep, setAsleep] = useState(false);
  const playTimer = useRef(0);
  const pokes = useRef({ count: 0, at: 0 });
  const stroke = useRef({ way: 0, at: 0, x: 0, y: 0 });

  const act = useCallback((next: Play, ms = 1800) => {
    window.clearTimeout(playTimer.current);
    setPlay(next);
    playTimer.current = window.setTimeout(() => setPlay(null), ms);
  }, []);
  useEffect(() => () => window.clearTimeout(playTimer.current), []);

  useEffect(() => { setRecent((ids) => [who.id, ...ids.filter((id) => id !== who.id)]); }, [who.id]);

  // The page's pause button stops everything that moves by itself. What you do to him still works.
  useEffect(() => {
    const html = document.documentElement;
    if (still) html.dataset.jakeStill = ""; else delete html.dataset.jakeStill;
    return () => { delete html.dataset.jakeStill; };
  }, [still]);

  // Once you have played with him and leave him alone, he nods off. Any move wakes him.
  useEffect(() => {
    if (auto || !moving) { setAsleep(false); return; }
    let timer = 0;
    const wait = () => { window.clearTimeout(timer); timer = window.setTimeout(() => setAsleep(true), 14000); };
    const stir = () => { setAsleep((was) => { if (was) act(WOKEN); return false; }); wait(); };
    wait();
    window.addEventListener("pointermove", stir, { passive: true });
    window.addEventListener("keydown", stir);
    return () => { window.clearTimeout(timer); window.removeEventListener("pointermove", stir); window.removeEventListener("keydown", stir); };
  }, [auto, moving, act]);

  // The words above come and go at once; he and the phone travel to their new place.
  useLayoutEffect(() => {
    const node = center.current;
    if (!node) return;
    const top = node.offsetTop + (node.offsetParent as HTMLElement).offsetTop, from = place.current;
    place.current = top;
    if (from === null || from === top || reduce) return;
    node.animate([{ transform: `translateY(${from - top}px)` }, { transform: "none" }], { duration: 850, easing: "cubic-bezier(.16, 1, .3, 1)" });
  }, [texting]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (texting) { jake.current?.hop(); setAnswer(null); setAsked(false); } }, [texting]);

  const wear = (index: number) => { window.clearTimeout(playTimer.current); setPlay(null); setAnswer(null); choose(index); };

  const reply = (yes: boolean) => { choose(step); setAnswer({ id: who.id, yes }); };

  function poke() {
    const now = performance.now();
    pokes.current = { count: now - pokes.current.at < 1400 ? pokes.current.count + 1 : 0, at: now };
    const n = pokes.current.count;
    if (n > POKES.length) { jake.current?.spin(); act(DIZZY, 3600); pokes.current.count = -1; return; }
    jake.current?.hop();
    act(who.id === "night" && n === 0 ? WOKEN : POKES[Math.min(n, POKES.length - 1)]);
  }

  /** Stroking him back and forth, without a button held, is petting. */
  function pet(event: ReactPointerEvent) {
    const s = stroke.current, now = performance.now();
    if (event.buttons || event.pointerType === "touch") return;
    if (now - s.at > 350) { s.way = 0; s.x = event.clientX; s.y = event.clientY; }
    s.way += Math.hypot(event.clientX - s.x, event.clientY - s.y);
    s.x = event.clientX; s.y = event.clientY; s.at = now;
    if (s.way > 900) { s.way = 0; act(PETTED, 2600); }
  }

  const near = (x: number, y: number, room = 1) => {
    const r = spot.current?.getBoundingClientRect();
    return Boolean(r && Math.abs(x - (r.left + r.width / 2)) < (r.width / 2) * room && Math.abs(y - (r.top + r.height / 2)) < (r.height / 2) * room);
  };

  /** The job flies into his paws, and he turns round dressed for it. */
  async function toss(node: HTMLElement, index: number) {
    const to = spot.current?.getBoundingClientRect();
    if (to && !reduce) {
      const from = node.getBoundingClientRect();
      const base = node.style.translate || "0px 0px";
      const [bx, by] = base.split(" ").map((v) => parseFloat(v) || 0);
      const dx = bx + to.left + to.width / 2 - (from.left + from.width / 2), dy = by + to.top + to.height * 0.62 - (from.top + from.height / 2);
      await node.animate([
        { translate: base, scale: "1", rotate: "0deg" },
        { translate: `${bx + (dx - bx) * 0.5}px ${by + (dy - by) * 0.5 - 70}px`, scale: "1.06", rotate: `${dx > 0 ? 14 : -14}deg`, offset: 0.5, easing: "ease-in" },
        { translate: `${dx}px ${dy}px`, scale: "0.2", rotate: `${dx > 0 ? 50 : -50}deg` },
      ], { duration: 520, easing: "ease-out" }).finished.catch(() => undefined);
      node.style.translate = "";
      node.animate([{ scale: "0", opacity: 0 }, { scale: "0", opacity: 0, offset: 0.55 }, { scale: "1", opacity: 1 }], { duration: 1100, easing: "cubic-bezier(.16, 1, .3, 1)" });
      jake.current?.squash();
    } else node.style.translate = "";
    wear(index);
  }

  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const jobHandlers = (index: number) => ({
    onPointerDown: (event: ReactPointerEvent<HTMLButtonElement>) => {
      if (event.button !== 0 || event.pointerType === "touch") return;
      drag.current = { x: event.clientX, y: event.clientY, moved: false };
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: ReactPointerEvent<HTMLButtonElement>) => {
      const d = drag.current;
      if (!d) return;
      const dx = event.clientX - d.x, dy = event.clientY - d.y;
      if (!d.moved && Math.hypot(dx, dy) < 5) return;
      d.moved = true;
      event.currentTarget.classList.add("is-held");
      event.currentTarget.style.translate = `${dx}px ${dy}px`;
      if (near(event.clientX, event.clientY, 1.7)) act({ mood: "startled", line: "For me?" }, 500);
    },
    onLostPointerCapture: (event: ReactPointerEvent<HTMLButtonElement>) => {
      const node = event.currentTarget, d = drag.current;
      node.classList.remove("is-held");
      if (!d?.moved) { drag.current = null; return; }
      if (near(event.clientX, event.clientY, 1.15)) { void toss(node, index); return; }
      const back = node.style.translate;
      node.style.translate = "";
      if (!reduce) node.animate([{ translate: back }, { translate: "0px 0px" }], { duration: 600, easing: "cubic-bezier(.16, 1, .3, 1)" });
    },
    onClick: (event: { currentTarget: HTMLButtonElement }) => {
      // The click that ends a drag is not a tap.
      const dragged = drag.current?.moved;
      drag.current = null;
      if (!dragged) void toss(event.currentTarget, index);
    },
  });

  const mood: JakeMood = play?.mood ?? (asleep ? "sleepy" : answered?.yes ? "done" : answered ? "smug" : who.mood);
  const line = play?.line ?? (texting && !asked ? "You rang?" : asleep ? null : answered ? (answered.yes ? "Done." : "Take your time.") : who.line);

  return <div ref={root} className="jk-stage" data-who={who.id} data-still={still || undefined}>
    <div className="jk-stage-light" aria-hidden="true" />

    <div className="jk-notes" aria-hidden="true">
      {CREW.map((it) => {
        const place = recent.indexOf(it.id);
        return <div key={it.id} className="jk-note" data-place={Math.min(place, 3)}>
          <JakeFace size={38} />
          <p><b>Jake</b>{it.note}</p>
          <time>{place === 0 ? "now" : place === 1 ? "7:42" : "2:14"}</time>
        </div>;
      })}
    </div>

    <div ref={center} className="jk-center">
      {line ? <p className="jk-says" key={line} aria-hidden="true">{line}</p> : null}
      <JakeArrival />
      <button ref={spot} type="button" className="jk-lead" aria-label="Poke Jake" onClick={poke} onPointerMove={pet}>
        <JakeMascot handle={jake} mood={mood} outfit={who.id} decorative />
      </button>
      {texting
        ? <JakeText reduce={reduce} onPick={(index) => { setAsked(true); wear(index); jake.current?.hop(); }} onClose={onClose} />
        : <JakePhone who={who} beat={beat} answer={answered ? (answered.yes ? "yes" : "no") : null} onAnswer={reply} />}
    </div>

    <div className="jk-ask" key={who.id}>
      <p className="jk-ask-q">{answered ? (answered.yes ? who.yes : "Fine. It stays here until you say so.") : who.ask}</p>
      {answered
        ? <button type="button" className="jk-ask-again" onClick={() => setAnswer(null)}>Ask me again</button>
        : <div className="jk-ask-row">
          <button type="button" className="is-yes" onClick={() => reply(true)}>Yes</button>
          <button type="button" onClick={() => reply(false)}>Not yet</button>
        </div>}
    </div>

    <ul className="jk-jobs" aria-label="Give Jake a job">
      {CREW.map((it, index) => <li key={it.id} className={`jk-job is-${it.id}`}>
        <button type="button" {...jobHandlers(index)}><span>{it.job}</span></button>
      </li>)}
    </ul>

    <div className="jk-dock" role="group" aria-label="Pick a Jake">
      {CREW.map((it, index) => <button key={it.id} type="button" aria-pressed={index === step} onClick={() => wear(index)}>
        <JakeMascot outfit={it.id} mood={it.mood === "sleepy" ? "sleepy" : "watching"} followPointer={false} handle={undefined} decorative />
        <span>{it.name}</span>
      </button>)}
    </div>
    <button type="button" className="jk-pause" onClick={() => setStill((it) => !it)}>
      <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">{still ? <path d="M4 2.5v11l9-5.5z" fill="currentColor" /> : <path d="M4 3h3v10H4zM9 3h3v10H9z" fill="currentColor" />}</svg>
      {still ? "Play motion" : "Pause motion"}
    </button>
    <p className="pm-sr" aria-live="polite">{auto || texting ? "" : `${who.name} Jake: ${who.jake.join(" ")}`}</p>
  </div>;
}
