"use client";

import { useEffect, useRef, type RefObject } from "react";
import { mountJake, type JakeHandle, type JakeMood } from "../../lib/jake-motion";
import type { JakeOutfit } from "../../lib/jake-outfits";

const MOOD_WORDS: Partial<Record<JakeMood, string>> = { waiting: "waiting for you", love: "purring", sleepy: "asleep" };

type Props = {
  mood?: JakeMood;
  outfit?: JakeOutfit;
  className?: string;
  followPointer?: boolean;
  /** Set when something next to him already says what he is doing. */
  decorative?: boolean;
  /** For callers that make him hop, spin or catch something. */
  handle?: RefObject<JakeHandle | null>;
};

/** Jake, drawn and animated in the browser. Clicking him makes him hop, unless the caller plays with him itself. */
export default function JakeMascot({ mood = "watching", outfit = "plain", className, followPointer = true, decorative = false, handle }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const own = useRef<JakeHandle | null>(null);
  const jake = handle ?? own;
  const words = `Jake, ${MOOD_WORDS[mood] ?? mood}`;

  useEffect(() => {
    if (!host.current) return;
    const mounted = mountJake(host.current, { mood, outfit, followPointer, label: words });
    jake.current = mounted;
    return () => { mounted.destroy(); jake.current = null; };
    // Mounted once; mood and outfit changes go through the effects below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [followPointer]);

  useEffect(() => {
    jake.current?.setMood(mood);
    host.current?.querySelector("svg")?.setAttribute("aria-label", words);
  }, [jake, mood, words]);
  useEffect(() => { jake.current?.setOutfit(outfit); }, [jake, outfit]);

  return <div ref={host} aria-hidden={decorative || undefined} className={`jk-mascot${className ? ` ${className}` : ""}`} onClick={handle ? undefined : () => jake.current?.hop()} />;
}
