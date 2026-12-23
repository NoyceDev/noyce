"use client";

import { useEffect, useReducer, useRef, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import type { JakeHandle, JakeMood } from "../../lib/jake-motion";
import JakeMascot from "./JakeMascot";
import { useInView, useReducedMotion } from "./hooks";

const AGENTS = [{ id: "claude-code", name: "Claude" }, { id: "codex", name: "Codex" }, { id: "antigravity", name: "Antigravity" }];
const JOBS = [
  { name: "Dark mode", back: "#17161c", ink: "#fff" },
  { name: "Login bug", back: "#c43d2a", ink: "#fff" },
  { name: "Faster search", back: "#f4b63f", ink: "#221704" },
  { name: "New sign-up", back: "#3a50a8", ink: "#fff" },
  { name: "Tidy the menu", back: "#6b503d", ink: "#fff" },
  { name: "Fix the typo", back: "#b8d8c0", ink: "#10251a" },
];
const TICK = 100;

type Desk = { job: number | null; left: number; total: number; done: number; asleep: boolean; willDoze: boolean };
type Plan = { kind: "give" | "wake" | "peek"; left: number };
type Room = { desks: Desk[]; stack: number[]; at: number; plan: Plan | null; rest: number; quiet: number; given: number; next: number; said: string };
type Action = { type: "tick" } | { type: "throw"; job: number; settle: boolean };

const EMPTY: Desk = { job: null, left: 0, total: 1, done: 0, asleep: false, willDoze: false };
const START: Room = {
  desks: [{ ...EMPTY, job: 0, left: 5200, total: 9000 }, EMPTY, { ...EMPTY, job: 3, left: 8200, total: 9500, willDoze: true }],
  stack: [1], at: 1, plan: null, rest: 700, quiet: 0, given: 0, next: 2, said: "",
};
const taken = (room: Room, job: number) => room.stack.includes(job) || room.desks.some((it) => it.job === job);

/** A tenth of a second in the room: the desks work, and Jake does the most useful thing he can see. */
function tick(room: Room, alone = true): Room {
  const desks = room.desks.map((it): Desk => {
    if (it.job === null || it.asleep) return it;
    if (it.done > 0) return it.done <= TICK ? EMPTY : { ...it, done: it.done - TICK };
    const left = it.left - TICK;
    if (left <= 0) return { ...it, left: 0, done: 1300 };
    return it.willDoze && left < it.total / 2 ? { ...it, left, asleep: true, willDoze: false } : { ...it, left };
  });
  const now: Room = { ...room, desks, quiet: Math.max(0, room.quiet - TICK) };
  if (now.plan) {
    if (now.plan.left > TICK) return { ...now, plan: { ...now.plan, left: now.plan.left - TICK } };
    const { kind } = now.plan;
    const after = { ...now, plan: null, rest: 450 };
    if (kind === "wake") return { ...after, desks: desks.map((it, i) => (i === now.at ? { ...it, asleep: false } : it)) };
    if (kind === "peek" || desks[now.at].job !== null || !now.stack.length) return after;
    const job = now.stack[now.stack.length - 1], total = 8000 + (now.given % 3) * 1600;
    return {
      ...after, stack: now.stack.slice(0, -1), given: now.given + 1, said: now.quiet ? `${AGENTS[now.at].name} has it: ${JOBS[job].name}.` : "",
      desks: desks.map((it, i) => (i === now.at ? { job, left: total, total, done: 0, asleep: false, willDoze: now.given % 3 === 1 } : it)),
    };
  }
  if (now.rest > 0) return { ...now, rest: now.rest - TICK };
  const go = (kind: Plan["kind"], at: number, stay: number): Room => ({ ...now, at, plan: { kind, left: stay + Math.abs(at - now.at) * 320 } });
  const nearest = (fits: (it: Desk) => boolean) => [0, 1, 2].filter((i) => fits(desks[i])).sort((a, b) => Math.abs(a - now.at) - Math.abs(b - now.at))[0];
  const free = nearest((it) => it.job === null), dozing = nearest((it) => it.asleep);
  if (now.stack.length && free !== undefined) return go("give", free, 350);
  if (dozing !== undefined) return go("wake", dozing, 900);
  // Nobody has thrown him anything for a while, so work turns up by itself.
  if (alone && !now.quiet && free !== undefined && !now.stack.length && !taken(now, now.next)) return { ...now, stack: [now.next], next: (now.next + 1) % JOBS.length, rest: 500 };
  if (now.stack.length) return { ...now, at: 1, rest: 300 };
  return { ...go("peek", (now.at + 1) % 3, 1500), next: taken(now, now.next) ? (now.next + 1) % JOBS.length : now.next };
}

function reduce(room: Room, action: Action): Room {
  if (action.type === "tick") return tick(room);
  if (taken(room, action.job)) return room;
  let next: Room = { ...room, stack: [...room.stack, action.job], quiet: 9000, said: "Jake has it." };
  // Without motion, or paused, there is no clock: he hands it over straight away.
  if (action.settle) for (let i = 0; i < 300 && next.stack.length; i++) next = tick(next, false);
  return next;
}

/** Three agents, three desks, one Jake. Throw him a job and he finds somebody for it. */
export default function JakeCrew() {
  const root = useRef<HTMLDivElement>(null);
  const spot = useRef<HTMLDivElement>(null);
  const jake = useRef<JakeHandle | null>(null);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const inView = useInView(root, "0px 0px -15% 0px");
  const still = useReducedMotion();
  const [room, send] = useReducer(reduce, START);

  useEffect(() => {
    if (!inView || still) return;
    const timer = window.setInterval(() => { if (document.documentElement.dataset.jakeStill === undefined) send({ type: "tick" }); }, TICK);
    return () => window.clearInterval(timer);
  }, [inView, still]);
  useEffect(() => { if (!still) jake.current?.hop(); }, [room.at, still]);

  async function toss(node: HTMLElement, job: number) {
    if (taken(room, job)) { node.style.translate = ""; return; }
    const to = spot.current?.getBoundingClientRect();
    if (to && !still) {
      const from = node.getBoundingClientRect(), base = node.style.translate || "0px 0px";
      const [bx, by] = base.split(" ").map((v) => parseFloat(v) || 0);
      const x = bx + to.left + to.width / 2 - (from.left + from.width / 2), y = by + to.top - (from.top + from.height / 2);
      await node.animate([{ translate: base }, { translate: `${(bx + x) / 2}px ${Math.min(by, y) - 34}px`, rotate: `${x > 0 ? 12 : -12}deg`, offset: 0.4, easing: "ease-in" }, { translate: `${x}px ${y}px`, rotate: "0deg" }], { duration: 430, easing: "ease-out" }).finished.catch(() => undefined);
      jake.current?.squash();
    }
    node.style.translate = "";
    send({ type: "throw", job, settle: still || document.documentElement.dataset.jakeStill !== undefined });
  }

  const full = room.stack.length > 0 && room.desks.every((it) => it.job !== null);
  const kind = room.plan?.kind;
  const mood: JakeMood = kind === "wake" ? "annoyed" : full ? "startled" : kind === "peek" ? "suspicious" : room.desks.every((it) => it.job !== null) ? "smug" : "watching";
  const says = kind === "wake" ? "Psst." : full ? "One second." : null;

  return <div ref={root} className="jk-crew">
    <ul className="jk-tray" aria-label="Throw Jake a job">{JOBS.map((it, i) => <li key={it.name}>
      <button
        type="button" className="jk-tag" aria-disabled={taken(room, i)} style={{ "--back": it.back, "--ink": it.ink } as CSSProperties}
        onPointerDown={(event: ReactPointerEvent<HTMLButtonElement>) => {
          if (event.button !== 0 || event.pointerType === "touch" || taken(room, i)) return;
          drag.current = { x: event.clientX, y: event.clientY, moved: false };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const d = drag.current;
          if (!d) return;
          const dx = event.clientX - d.x, dy = event.clientY - d.y;
          if (!d.moved && Math.hypot(dx, dy) < 5) return;
          d.moved = true;
          event.currentTarget.style.translate = `${dx}px ${dy}px`;
        }}
        onLostPointerCapture={(event) => { const moved = drag.current?.moved; drag.current = null; if (moved) { event.currentTarget.dataset.thrown = ""; void toss(event.currentTarget, i); } }}
        onClick={(event) => {
          // The click that ends a drag has already thrown it.
          if (event.currentTarget.dataset.thrown !== undefined) { delete event.currentTarget.dataset.thrown; return; }
          void toss(event.currentTarget, i);
        }}
      ><span>{it.name}</span></button>
    </li>)}</ul>

    <div className="jk-room" aria-hidden="true">
      {AGENTS.map((agent, i) => {
        const desk = room.desks[i], job = desk.job === null ? null : JOBS[desk.job];
        return <div key={agent.id} className="jk-desk" data-state={!job ? "free" : desk.asleep ? "asleep" : desk.done ? "done" : "busy"}>
          <div className="jk-screen">
            <img src={`/agents/marks/${agent.id}.svg`} alt="" width={56} height={56} loading="lazy" />
            <span className="jk-bar"><i style={{ scale: `${job ? 1 - desk.left / desk.total : 0} 1` }} /></span>
            <svg className="jk-tick" viewBox="0 0 24 24"><path d="M5 12.5 10 17.5 19.5 7" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" /></svg>
            <span className="jk-zz"><i>z</i><i>z</i><i>z</i></span>
          </div>
          {job ? <span className="jk-tag is-on" key={job.name} style={{ "--back": job.back, "--ink": job.ink } as CSSProperties}><span>{job.name}</span></span> : null}
          <b className="jk-board">{agent.name}</b>
        </div>;
      })}
      <div ref={spot} className="jk-runner" data-at={room.at} style={{ "--at": room.at } as CSSProperties}>
        {says ? <p className="jk-says" key={says}>{says}</p> : null}
        <div className="jk-stack">{room.stack.map((job) => <span key={job} className="jk-tag" style={{ "--back": JOBS[job].back, "--ink": JOBS[job].ink } as CSSProperties}><span>{JOBS[job].name}</span></span>)}</div>
        <JakeMascot handle={jake} outfit="plain" mood={mood} followPointer={false} decorative />
      </div>
    </div>
    <p className="pm-sr" aria-live="polite">{room.said}</p>
  </div>;
}
