"use client";

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { JakeMood } from "../../lib/jake-motion";
import JakeMascot from "./JakeMascot";
import { JakeMessage, Typing } from "./JakeChat";
import { useInView, useReducedMotion } from "./hooks";

/** One scene. Each card is drawn as the object the scene is about: `top` and `extra` carry its details. */
type Scene = { id: string; title: string; body: string; mood: JakeMood; time: string; message: ReactNode; top?: ReactNode; extra?: ReactNode };

const Plane = () => <svg viewBox="0 0 64 64" aria-hidden="true"><path d="M60 30c0-2-2-3.5-4-3.5H40L26 6h-6l7 20.5H14L9 19H4l3 13-3 13h5l5-7.5h13L20 58h6l14-20.5h16c2 0 4-1.5 4-3.5Z" fill="currentColor" /></svg>;

function Battery({ label, level, note, empty }: { label: string; level: number; note: string; empty?: boolean }) {
  return <figure className={`jk-battery${empty ? " is-empty" : ""}`} style={{ "--v": `${level}%` } as CSSProperties}>
    <figcaption><b>{label}</b><span>{note}</span></figcaption>
    <span className="jk-battery-cell" aria-hidden="true"><i /></span>
  </figure>;
}

/** A kitchen timer dial that really counts down while it is on screen. */
function Countdown() {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref);
  const [left, setLeft] = useState(20 * 60);
  useEffect(() => {
    if (!inView) return;
    const timer = window.setInterval(() => setLeft((s) => (s <= 1 ? 20 * 60 : s - 1)), 1000);
    return () => window.clearInterval(timer);
  }, [inView]);
  const mm = String(Math.floor(left / 60)).padStart(2, "0");
  const ss = String(left % 60).padStart(2, "0");
  return <div ref={ref} className="jk-timer" role="img" aria-label="Timer counting down from 20 minutes" style={{ "--p": `${left / 1200}` } as CSSProperties}>
    <span className="jk-timer-dial" aria-hidden="true"><b>{mm}:{ss}</b><small>then LIN-90</small></span>
  </div>;
}

const SCENES: Scene[] = [
  {
    id: "flight", title: "You're on a flight.", mood: "waiting", time: "2:20 PM",
    body: "CI breaks on main. He finds the failing test and drafts the fix.",
    top: <div className="jk-pass-top" role="img" aria-label="Boarding pass, Lahore to San Francisco">
      <p className="jk-pass-head"><span>Boarding pass</span><span>NC 214</span></p>
      <p className="jk-pass-route"><b>LHE</b><Plane /><b>SFO</b></p>
    </div>,
    extra: <dl className="jk-pass-fields"><div><dt>Boards</dt><dd>1:35 PM</dd></div><div><dt>Gate</dt><dd>B12</dd></div><div><dt>Seat</dt><dd>14A</dd></div><div><dt>Wi-Fi</dt><dd>Off</dd></div></dl>,
    message: <><p>CI failed on main. The fix is drafted.</p><span className="jk-chip is-ask">Needs a yes</span></>,
  },
  {
    id: "asleep", title: "You're asleep.", mood: "working", time: "3:41 AM",
    body: "A ticket lands at 3 AM. Jake builds it with Claude Code, then hands it to Codex to check.",
    top: <div className="jk-clock" role="img" aria-label="Bedside clock showing 3:41 AM"><b>3:41</b><small>AM</small><span>Alarm 7:30</span></div>,
    message: <><p>Built LIN-88 with Claude Code.</p><p>Codex checked it. Tests pass.</p></>,
  },
  {
    id: "promise", title: "You said you'd review #142.", mood: "watching", time: "10:30 AM",
    body: "Two days later, he reminds you. Once.",
    extra: <ul className="jk-todo" aria-label="Your list">
      <li className="is-done">Reply to Sam about the API</li>
      <li className="is-done">Fix the flaky login test</li>
      <li>Review #142 by Monday</li>
    </ul>,
    message: <p>You said you&apos;d look at #142. Want me to draft notes?</p>,
  },
  {
    id: "monday", title: "Monday, 9 AM.", mood: "watching", time: "9:00 AM",
    body: "He sorts the week's issues on a schedule you set.",
    top: <div className="jk-cal" role="img" aria-label="Calendar page, Monday the 28th"><span className="jk-cal-rings" aria-hidden="true" /><p className="jk-cal-month">December</p><p className="jk-cal-day">28</p></div>,
    extra: <p className="jk-cal-event"><time>9:00</time>Jake sorts the issues</p>,
    message: <p>5 new issues. 2 look urgent, so they come first.</p>,
  },
  {
    id: "timer", title: "Post it in 20 minutes.", mood: "watching", time: "3:42 PM",
    body: "Ask for a timer, a reminder or a job at a set time. He keeps the clock, and you say yes to what goes out.",
    top: <Countdown />,
    message: <p>Time&apos;s up. The release note for LIN-90 is ready. Send it?</p>,
  },
  {
    id: "limit", title: "Codex ran out. Claude Code took over.", mood: "working", time: "4:12 PM",
    body: "When one agent hits its plan limit mid-task, he moves the work to another agent you already pay for.",
    top: <div className="jk-dash" role="img" aria-label="Codex has reached its plan limit; Claude Code has about 64 percent left, so LIN-90 moves to Claude Code">
      <Battery label="Codex" level={0} note="Limit reached" empty />
      <Battery label="Claude Code" level={64} note="About 64% left" />
      <span className="jk-dash-move" aria-hidden="true"><i>LIN-90</i></span>
    </div>,
    message: <p>Codex reached its limit. Claude Code goes on with LIN-90.</p>,
  },
  {
    id: "laptop", title: "Laptop closed.", mood: "working", time: "9:14 AM",
    body: "He goes on from another computer of yours, with the same memory and the work he had started.",
    top: <p className="jk-screen-bar" aria-hidden="true"><i /><i /><i /></p>,
    extra: <ul className="jk-restore" aria-label="What moved with him"><li>Memory</li><li>Reminders</li><li>LIN-88</li></ul>,
    message: <p>I&apos;m on your server now. LIN-88 goes on here.</p>,
  },
  {
    id: "day", title: "What does Thursday look like?", mood: "watching", time: "6:05 PM",
    body: "Connect your calendar and mail, and he answers from them. New mail is drafted, never sent on its own.",
    extra: <div><p className="jk-cal-event"><time>10:00</time>Dentist</p><p className="jk-cal-event"><time>3:00</time>Demo with Sam</p></div>,
    message: <p>Dentist at 10, the demo at 3. You&apos;re free from 11 until then.</p>,
  },
];

function SceneCard({ scene }: { scene: Scene }) {
  const ref = useRef<HTMLElement>(null);
  const inView = useInView(ref, "0px 0px -20% 0px");
  const reduce = useReducedMotion();
  const [shown, setShown] = useState(false);

  useEffect(() => {
    if (shown || !inView) return;
    const timer = window.setTimeout(() => setShown(true), reduce ? 0 : 700);
    return () => window.clearTimeout(timer);
  }, [inView, reduce, shown]);

  return <article ref={ref} className={`jk-scene is-${scene.id}${shown ? " is-shown" : ""}`} aria-labelledby={`scene-${scene.id}`}>
    {scene.top}
    <div className="jk-scene-copy">
      <h3 id={`scene-${scene.id}`}>{scene.title}</h3>
      <p>{scene.body}</p>
    </div>
    {scene.extra}
    <div className="jk-scene-art">
      <JakeMascot mood={scene.mood} className="jk-scene-jake" followPointer={false} />
      <div className="jk-scene-bubble">
        {shown ? <JakeMessage time={scene.time}>{scene.message}</JakeMessage> : <div className="jk-msg is-typing"><Typing /></div>}
      </div>
    </div>
  </article>;
}

const MORE = [
  "Chat in Slack or Discord", "Approve from your phone", "A morning message", "Reminders and timers",
  "Lists", "Drafts your mail", "Two agents check each other", "Moves work when a limit hits",
  "Remembers your rules", "GitHub, GitLab, Linear and Jira", "Off until you turn him on",
];

/** The last card: a sheet of stickers for everything else he does. */
function MoreCard() {
  return <article className="jk-scene is-more" aria-labelledby="scene-more">
    <div className="jk-scene-copy">
      <h3 id="scene-more">And more.</h3>
      <p>Everything waits for your OK unless you chose to trust it.</p>
    </div>
    <ul className="jk-stickers">{MORE.map((item) => <li key={item}>{item}</li>)}</ul>
    <div className="jk-scene-art">
      <JakeMascot mood="done" className="jk-scene-jake" followPointer={false} />
      <div className="jk-scene-bubble"><JakeMessage time="Any time"><p>What should I take on first?</p></JakeMessage></div>
    </div>
  </article>;
}

/** Three columns balanced by measured card height, so they end at about the same line. */
const COLUMNS = [["flight", "asleep", "promise"], ["monday", "limit", "laptop"], ["timer", "day", "more"]];

/** Scenes from a week with Jake, each drawn as the thing it is about, laid out like objects on a desk. */
export default function JakeScenes() {
  const byId = new Map(SCENES.map((scene) => [scene.id, scene]));
  return <div className="jk-scenes">{COLUMNS.map((ids) => <div key={ids[0]} className="jk-scenes-col">
    {ids.map((id) => {
      const scene = byId.get(id);
      return scene ? <SceneCard key={id} scene={scene} /> : <MoreCard key={id} />;
    })}
  </div>)}</div>;
}
