"use client";

import { useRef } from "react";
import type { JakeMood } from "../../lib/jake-motion";
import JakeMascot from "./JakeMascot";
import { useInView, useReducedMotion, useStepper } from "./hooks";

type Beat = { time: string; mood: JakeMood; title: string; body: string };

export const NIGHT: Beat[] = [
  { time: "11:48 PM", mood: "watching", title: "You log off. Jake keeps watch.", body: "He checks your issues, pull requests, CI and agent limits on a schedule. Watching runs no model and spends no tokens." },
  { time: "3:02 AM", mood: "working", title: "A ticket lands. He starts it.", body: "LIN-88 is assigned to you. Jake opens a fresh worktree and builds the fix with Claude Code, on the plan you already pay for." },
  { time: "3:41 AM", mood: "waiting", title: "Codex checks it. Then he waits.", body: "A second agent reviews the change and runs the tests. Jake drafts the pull request and the ticket comment, and holds both for you." },
  { time: "8:15 AM", mood: "done", title: "You approve over coffee.", body: "Your morning brief says what happened overnight. One tap on your phone publishes the pull request and the comment." },
];

/** The 3 AM story: Jake's mood follows the step, and the steps play while the section is on screen. */
export default function JakeNight({ compact = false }: { compact?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref);
  const reduce = useReducedMotion();
  const { step, auto, choose } = useStepper(NIGHT.length, 4200, inView && !reduce);
  const beat = NIGHT[step];

  return <div ref={ref} className={`jk-night${compact ? " is-compact" : ""}${auto ? " is-playing" : ""}`} data-mood={beat.mood}>
    <div className="jk-night-stage" aria-hidden="true">
      <div className="jk-night-sky" />
      <p className="jk-night-clock">{beat.time}</p>
      <JakeMascot mood={beat.mood} className="jk-night-jake" />
    </div>
    <ol className="jk-night-steps">
      {NIGHT.map((item, i) => <li key={item.time}>
        <button type="button" aria-pressed={i === step} className={i === step ? "is-active" : undefined} onClick={() => choose(i)}>
          <span className="jk-night-time">{item.time}</span>
          <span className="jk-night-title">{item.title}</span>
          <span className="jk-night-body">{item.body}</span>
          <span className="jk-night-bar" aria-hidden="true"><i key={`${step}-${i}`} /></span>
        </button>
      </li>)}
    </ol>
    {compact && <p className="jk-night-caption" aria-live="polite">{beat.body}</p>}
  </div>;
}
