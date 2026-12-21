"use client";

import { useEffect, useRef } from "react";
import { mountJake, type JakeHandle, type JakeMood } from "../../lib/jake-motion";

const MOOD_WORDS: Record<JakeMood, string> = { watching: "watching", working: "working", waiting: "waiting for you", done: "done" };

/** Jake, drawn and animated in the browser. Clicking him makes him hop. */
export default function JakeMascot({ mood = "watching", className, followPointer = true }: { mood?: JakeMood; className?: string; followPointer?: boolean }) {
  const host = useRef<HTMLDivElement>(null);
  const jake = useRef<JakeHandle | null>(null);

  useEffect(() => {
    if (!host.current) return;
    const handle = mountJake(host.current, { mood, followPointer, label: `Jake, ${MOOD_WORDS[mood]}` });
    jake.current = handle;
    return () => { handle.destroy(); jake.current = null; };
    // Mounted once; mood changes go through setMood below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [followPointer]);

  useEffect(() => {
    jake.current?.setMood(mood);
    host.current?.querySelector("svg")?.setAttribute("aria-label", `Jake, ${MOOD_WORDS[mood]}`);
  }, [mood]);

  return <div ref={host} className={`jk-mascot${className ? ` ${className}` : ""}`} onClick={() => jake.current?.hop()} />;
}
