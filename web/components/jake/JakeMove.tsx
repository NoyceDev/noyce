"use client";

import { useEffect, useRef, useState } from "react";
import type { JakeMood } from "../../lib/jake-motion";
import JakeMascot from "./JakeMascot";
import { useInView, useReducedMotion } from "./hooks";

/** The lid comes down on him, he squeezes out of the side, hops over and lands on the server. */
const SCENES = [
  { id: "open", ms: 2300, mood: "watching" },
  { id: "close", ms: 800, mood: "startled" },
  { id: "squeeze", ms: 900, mood: "annoyed" },
  { id: "run", ms: 1700, mood: "watching" },
  { id: "home", ms: 3600, mood: "done" },
  { id: "leave", ms: 450, mood: "watching" },
] as const satisfies readonly { id: string; ms: number; mood: JakeMood }[];
const HOME = 4;

export default function JakeMove() {
  const root = useRef<HTMLDivElement>(null);
  const inView = useInView(root, "0px 0px -20% 0px");
  const reduce = useReducedMotion();
  const [at, setAt] = useState(0);
  const scene = SCENES[reduce ? HOME : at];

  useEffect(() => {
    if (!inView || reduce) return;
    let timer = 0;
    const next = () => {
      // Held by the page's pause button: look again in a moment.
      if (document.documentElement.dataset.jakeStill !== undefined) { timer = window.setTimeout(next, 300); return; }
      setAt((it) => (it + 1) % SCENES.length);
    };
    timer = window.setTimeout(next, SCENES[at].ms);
    return () => window.clearTimeout(timer);
  }, [at, inView, reduce]);

  return <div ref={root} className="jk-move" data-scene={scene.id}>
    <div className="jk-laptop"><span className="jk-lid"><i /></span><span className="jk-base" /></div>
    <div className="jk-server">{[0, 1, 2].map((it) => <span key={it}><i /><i /><b /></span>)}</div>
    <div className="jk-mover"><div className="jk-hopper"><JakeMascot mood={scene.mood} followPointer={false} decorative /></div></div>
  </div>;
}
