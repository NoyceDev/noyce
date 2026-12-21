"use client";

import { useEffect, useState, type RefObject } from "react";

/** True while the element is on screen, so demos only animate when someone can see them. */
export function useInView(ref: RefObject<Element | null>, margin = "0px 0px -15% 0px"): boolean {
  const [inView, setInView] = useState(false);
  useEffect(() => {
    const node = ref.current;
    if (!node || typeof IntersectionObserver === "undefined") { setInView(true); return; }
    const observer = new IntersectionObserver(([entry]) => setInView(entry.isIntersecting), { rootMargin: margin });
    observer.observe(node);
    return () => observer.disconnect();
  }, [ref, margin]);
  return inView;
}

/** The user's reduced-motion setting, kept current. */
export function useReducedMotion(): boolean {
  const [reduce, setReduce] = useState(false);
  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduce(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return reduce;
}

/**
 * Steps 0..count-1 every `ms` while `playing`. Choosing a step by hand stops the autoplay, so a
 * reader is never pulled away from what they picked.
 */
export function useStepper(count: number, ms: number, playing: boolean, initial = 0) {
  const [step, setStep] = useState(initial);
  const [manual, setManual] = useState(false);
  useEffect(() => {
    if (!playing || manual) return;
    const timer = window.setTimeout(() => setStep((s) => (s + 1) % count), ms);
    return () => window.clearTimeout(timer);
  }, [step, playing, manual, count, ms]);
  return { step, auto: playing && !manual, choose: (next: number) => { setManual(true); setStep(next); } };
}
