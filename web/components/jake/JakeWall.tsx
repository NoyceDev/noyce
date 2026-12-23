"use client";

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import JakeMascot from "./JakeMascot";
import JakeMove from "./JakeMove";
import { JakeLockScreen } from "./JakePhone";
import { useInView } from "./hooks";

/** A kitchen timer that really counts down while it is on screen. */
function Countdown() {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref);
  const [left, setLeft] = useState(20 * 60);
  useEffect(() => {
    if (!inView) return;
    const timer = window.setInterval(() => { if (document.documentElement.dataset.jakeStill === undefined) setLeft((s) => (s <= 1 ? 20 * 60 : s - 1)); }, 1000);
    return () => window.clearInterval(timer);
  }, [inView]);
  return <div ref={ref} className="jk-dial" style={{ "--p": left / 1200 } as CSSProperties}>
    <b>{String(Math.floor(left / 60)).padStart(2, "0")}:{String(left % 60).padStart(2, "0")}</b><small>Pasta</small>
  </div>;
}

type Tile = { id: string; title: string; body: string; art: ReactNode };

const TILES: Tile[] = [
  {
    id: "night", title: "He takes the night shift.", body: "Set the rule once. When the right ticket comes in, he starts on it while you sleep.",
    art: <><span className="jk-moon" /><b className="jk-clock">3:41</b><JakeMascot outfit="night" mood="sleepy" followPointer={false} decorative /></>,
  },
  {
    id: "broke", title: "It broke. He has the fix.", body: "He sees it first, writes the fix and holds it for you.",
    art: <><div className="jk-checks">{["Tests", "Checkout", "Release"].map((it) => <span key={it} className={it === "Checkout" ? "is-bad" : undefined}><i />{it}</span>)}</div><JakeMascot outfit="builder" mood="working" followPointer={false} decorative /></>,
  },
  { id: "timer", title: "Remembers so you don't.", body: "Once, or every Friday at 5.", art: <Countdown /> },
  {
    id: "words", title: "Texts like a person.", body: "His own words on your phone, sealed so only you can read them.",
    art: <JakeLockScreen text="It's ready. Have a look before Sam does." />,
  },
  {
    id: "limit", title: "One runs out. The next steps in.", body: "When an agent hits its limit, another one you allow carries on.",
    art: <div className="jk-relay"><span className="is-empty"><img src="/agents/marks/codex.svg" alt="" width={34} height={34} loading="lazy" /><i /></span><JakeMascot outfit="plain" mood="watching" followPointer={false} decorative /><span><img src="/agents/marks/antigravity.svg" alt="" width={34} height={34} loading="lazy" /><i /></span></div>,
  },
  {
    id: "move", title: "Close the laptop. He keeps going.", body: "He moves to your other computer with everything he knows and the work he started.",
    art: <JakeMove />,
  },
  {
    id: "memory", title: "Tell him once.", body: "He writes it down. You can read it, change it or tear it up.",
    art: <><p className="jk-sticky">No launches on a Friday.<br />Ever.</p><JakeMascot outfit="reviewer" mood="smug" followPointer={false} decorative /></>,
  },
  {
    id: "morning", title: "Good morning, sorted.", body: "What got done, what broke and what needs you, at the time you pick.",
    art: <><ul className="jk-brief"><li>Checkout is fixed. Needs your yes.</li><li>Three new tickets. One is urgent.</li><li>Dentist at 10.</li></ul><JakeMascot outfit="morning" mood="done" followPointer={false} decorative /></>,
  },
  {
    id: "day", title: "Knows your Thursday.", body: "Connect your calendar and mail. He finds the gaps and drafts the answers.",
    art: <><div className="jk-dayline"><span className="is-a"><b>10:00</b>Dentist</span><span className="is-free"><b>11:00</b>All yours</span><span className="is-b"><b>3:00</b>Demo</span></div><JakeMascot outfit="secretary" mood="watching" followPointer={false} decorative /></>,
  },
];

/** What he does when nobody is looking, each with the Jake who does it. */
export default function JakeWall() {
  return <div className="jk-wall">{TILES.map((tile) => <article key={tile.id} className={`jk-tile is-${tile.id}`} aria-labelledby={`tile-${tile.id}`}>
    <div className="jk-tile-art" aria-hidden="true">{tile.art}</div>
    <div className="jk-tile-copy"><h3 id={`tile-${tile.id}`}>{tile.title}</h3><p>{tile.body}</p></div>
  </article>)}</div>;
}
