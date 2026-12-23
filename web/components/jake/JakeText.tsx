"use client";

import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { AppScreen } from "./JakePhone";
import { CREW, type CrewMember } from "./crew";

/** What a visitor can text him before he is installed. He can't do any of it from here, and says so. */
const REPLIES: { id: CrewMember["id"]; jake: [string, string] }[] = [
  { id: "builder", jake: ["On it. Hands off payments.", "I'd start now, but I don't live on your computer yet."] },
  { id: "detective", jake: ["I already have a suspect.", "But I can't look around until you let me in."] },
  { id: "night", jake: ["I'll stay up. I always do.", "I just need somewhere to sit. Your computer looks nice."] },
];
const TEXTS = REPLIES.map((it) => ({ ...it, index: CREW.findIndex((who) => who.id === it.id), you: CREW.find((who) => who.id === it.id)?.you ?? "" }));

/** Beats: he starts typing, hello. Then for each text: typing, first answer, typing, second answer, the way in. */
const HELLO = [350, 1000], ANSWER = [500, 1000, 450, 1400, 450];

type Props = { reduce: boolean; onPick: (index: number) => void; onClose: () => void };

/** The chat behind the "Text Jake" button. */
export default function JakeText({ reduce, onPick, onClose }: Props) {
  const [sent, setSent] = useState<typeof TEXTS>([]);
  const [beat, setBeat] = useState(0);
  const thread = useRef<HTMLDivElement>(null);
  const waits = sent.length ? ANSWER : HELLO;
  const at = reduce ? waits.length : beat;
  const done = at >= waits.length;

  useEffect(() => {
    if (done) return;
    const timer = window.setTimeout(() => setBeat((it) => it + 1), waits[beat]);
    return () => window.clearTimeout(timer);
  }, [beat, done, waits]);
  useEffect(() => { thread.current?.focus({ preventScroll: true }); }, []);
  useEffect(() => {
    const key = (event: KeyboardEvent) => { if (event.key === "Escape") onClose(); };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose]);

  const pick = (text: (typeof TEXTS)[number]) => {
    setBeat(0);
    setSent((all) => [...all, text]);
    onPick(text.index);
    // The button that was pressed is gone now.
    thread.current?.focus({ preventScroll: true });
  };
  const left = TEXTS.filter((it) => !sent.includes(it));
  const typing = !done && (at === 1 || at === 3);

  return <AppScreen typing={typing} onBack={onClose}>
    <div ref={thread} className="ap-thread" tabIndex={0} role="log" aria-label="Chat with Jake"><div className="ap-lines">
      <p className="ap-day">Today</p>
      {sent.length || done ? <p className="ap-bub">Hey. What do you need?<time>now</time></p> : null}
      {sent.map((it, i) => {
        const seen = i < sent.length - 1 ? ANSWER.length : at;
        return <div key={it.id} className="ap-turn">
          <p className="ap-bub is-you">{it.you}<time>now</time></p>
          {seen >= 2 ? <p className="ap-bub">{it.jake[0]}<time>now</time></p> : null}
          {seen >= 4 ? <p className="ap-bub">{it.jake[1]}<time>now</time></p> : null}
        </div>;
      })}
      {typing ? <p className="ap-bub is-typing"><span className="jk-typing" aria-hidden="true"><i /><i /><i /></span></p> : null}
      {done && sent.length ? <div className="ap-get">
        <Link href="/downloads">Let him in</Link>
        <span>Windows, Mac, Linux and Android. Free and open source.</span>
      </div> : null}
      {done && left.length ? <div className="ap-picks" role="group" aria-label="Text Jake">
        {left.map((it) => <button key={it.id} type="button" onClick={() => pick(it)}>{it.you}</button>)}
      </div> : null}
    </div></div>
  </AppScreen>;
}
