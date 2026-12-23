"use client";

import { useEffect, useState, type RefObject } from "react";
import { useInView, useReducedMotion } from "../jake/hooks";

/**
 * A short story told in beats. It plays once while someone can see it, waits when paused, and jumps ahead when
 * the reader presses the thing it is about. A beat without a time waits until it gets one. With reduced motion it rests on `still` until it is pressed.
 */
export function useScene(ref: RefObject<Element | null>, waits: (number | undefined)[], still: number) {
  const inView = useInView(ref, "0px 0px -25% 0px");
  const reduce = useReducedMotion();
  const [at, setAt] = useState(0);
  const [paused, setPaused] = useState(false);
  const last = waits.length;
  const beat = reduce ? Math.max(at, still) : at;
  const wait = waits[at];
  useEffect(() => {
    if (!inView || reduce || paused || wait === undefined) return;
    const timer = window.setTimeout(() => setAt((n) => n + 1), wait);
    return () => window.clearTimeout(timer);
  }, [inView, reduce, paused, at, wait]);
  const ended = beat >= last;
  return {
    beat,
    go: (next: number) => { setPaused(false); setAt(reduce ? last : next); },
    control: {
      label: ended ? "Play again" : paused ? "Play" : "Pause",
      hidden: reduce && !ended,
      press: () => { if (ended) { setPaused(false); setAt(0); } else setPaused((it) => !it); },
    },
  };
}
