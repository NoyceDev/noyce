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

/**
 * Plays each part's entrance the first time it scrolls into view, and never again. Parts are only hidden once
 * this runs, so the page is whole without scripts, with reduced motion and for anything already on screen.
 * The opening is marked in the page itself and plays while it loads; here it is only cleared away.
 */
export function useEntrances(root: RefObject<HTMLElement | null>, parts: string) {
  useEffect(() => {
    const opening = root.current?.querySelector<HTMLElement>('[data-enter="now"]');
    const timer = window.setTimeout(() => { if (opening) delete opening.dataset.enter; }, 4200);
    return () => window.clearTimeout(timer);
  }, [root]);
  useEffect(() => {
    if (!root.current || typeof IntersectionObserver === "undefined" || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const timers: number[] = [];
    const nodes = [...root.current.querySelectorAll<HTMLElement>(parts)].filter((it) => it.getBoundingClientRect().top > window.innerHeight);
    const observer = new IntersectionObserver((entries) => {
      for (const { isIntersecting, target, boundingClientRect } of entries) {
        if (!isIntersecting) continue;
        observer.unobserve(target);
        const node = target as HTMLElement;
        // Side by side, they come in from left to right.
        node.style.setProperty("--wait", `${Math.max(0, boundingClientRect.left / window.innerWidth) * 0.32}s`);
        node.dataset.enter = "now";
        timers.push(window.setTimeout(() => { delete node.dataset.enter; }, 3000));
      }
    }, { rootMargin: "0px 0px -14% 0px" });
    for (const node of nodes) { node.dataset.enter = "wait"; observer.observe(node); }
    return () => {
      observer.disconnect();
      timers.forEach((it) => window.clearTimeout(it));
      for (const node of nodes) delete node.dataset.enter;
    };
  }, [root, parts]);
}
