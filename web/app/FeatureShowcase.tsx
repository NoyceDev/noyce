"use client";

import { IPhone } from "../components/jake/JakePhone";
import Device from "../components/landing/Device";
import { useCallback, useEffect, useRef, useState } from "react";

// Each clip lives at /media/features/<id>.mp4 with a poster at /media/features/<id>.jpg, recorded
// by web/readme-record. A missing file falls back to a plain frame.
type Item = { id: string; tab: string; title: string; body: string; phone?: boolean };

export const showcaseItems: Item[] = [
  { id: "workspace", tab: "Workspace", title: "A grid for everything you are running.", body: "Chats, terminals, files and the editor tile into a grid up to nine by nine. Quick Open jumps to any file, layouts save, and agents can open, split and resize panes too." },
  { id: "devices", tab: "Devices", title: "Your agent tests on a real phone.", body: "The Device pane shows an Android phone (USB or Wi-Fi) or an iOS Simulator on a Mac live beside the chat. Through the noyce_device tool the agent reads the screen layout, taps, types, and checks logs and crashes. It installs and launches only the app you bound, and you see every step and can stop it." },
  { id: "phone", tab: "Phone remote", title: "Your desk, in your pocket.", body: "Follow chats, send instructions, answer approvals and questions, and use terminals from the Android app or any phone browser, over an end-to-end encrypted connection. Recent chats stay readable while the desktop is off.", phone: true },
  { id: "workers", tab: "Workers", title: "Plan once, let workers run.", body: "The lead chat plans the work and starts other agents as workers, each in its own worktree, with dependencies and a cap on how many run at once." },
  { id: "review", tab: "Review", title: "Comment on a line, and the agent fixes it.", body: "Read every change as an inline or side-by-side diff. Line comments go back to the agent as its next instruction." },
  { id: "limits", tab: "Limits and handoff", title: "See the limit before you hit it.", body: "When an agent is about to run out, hand the work to another agent or model. A short chat goes over whole. A longer one goes as a brief of your open requests, decisions, changed files and failing tests, which you can read and edit first." },
];

const DURATION = 8000;
const TICK = 80;

function Frame({ item, active, near, playing }: { item: Item; active: boolean; near: boolean; playing: boolean }) {
  const [posterOk, setPosterOk] = useState(true);
  const [videoOk, setVideoOk] = useState(true);
  const vref = useRef<HTMLVideoElement>(null);
  const iref = useRef<HTMLImageElement>(null);
  // The image can fail before React attaches onError, so check it once mounted.
  useEffect(() => { const i = iref.current; if (i && i.complete && i.naturalWidth === 0 && i.currentSrc) setPosterOk(false); }, [near]);
  const poster = `/media/features/${item.id}.jpg`;
  useEffect(() => {
    const v = vref.current;
    if (!v) return;
    if (active && playing) v.play().catch(() => undefined); else v.pause();
  }, [active, playing, videoOk]);
  return <div className={`pm-show-frame${active ? " is-active" : ""}`} aria-hidden={!active}>
    {posterOk
      ? <img ref={iref} src={near ? poster : undefined} alt="" width={item.phone ? 786 : 1280} height={item.phone ? 1544 : 800} decoding="async" onError={() => setPosterOk(false)} />
      : <div className="pm-show-blank"><span>{item.tab}</span></div>}
    {near && videoOk && posterOk && <video ref={vref} muted loop playsInline preload={active ? "auto" : "none"} poster={poster} onError={() => setVideoOk(false)}>
      <source src={`/media/features/${item.id}.mp4`} type="video/mp4" onError={() => setVideoOk(false)} />
    </video>}
  </div>;
}

export default function FeatureShowcase() {
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [visible, setVisible] = useState(false);
  const [hidden, setHidden] = useState(false);
  const [reduced, setReduced] = useState(true);
  const root = useRef<HTMLDivElement>(null);
  const touched = useRef(false);

  useEffect(() => {
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    setReduced(mq.matches);
    if (!mq.matches) setPlaying(true);
    const onChange = () => { setReduced(mq.matches); if (mq.matches) setPlaying(false); };
    mq.addEventListener("change", onChange);
    const onVis = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", onVis);
    const io = new IntersectionObserver(([e]) => setVisible(e.isIntersecting), { threshold: 0.35 });
    if (root.current) io.observe(root.current);
    return () => { mq.removeEventListener("change", onChange); document.removeEventListener("visibilitychange", onVis); io.disconnect(); };
  }, []);

  const running = playing && visible && !hidden;
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setElapsed((e) => e + TICK), TICK);
    return () => clearInterval(t);
  }, [running]);
  useEffect(() => {
    if (elapsed >= DURATION) { setIndex((i) => (i + 1) % showcaseItems.length); setElapsed(0); }
  }, [elapsed]);

  const jump = useCallback((i: number) => { touched.current = true; setIndex(i); setElapsed(0); }, []);
  const onKey = (e: React.KeyboardEvent) => {
    const n = showcaseItems.length;
    const next = e.key === "ArrowDown" || e.key === "ArrowRight" ? (index + 1) % n : e.key === "ArrowUp" || e.key === "ArrowLeft" ? (index + n - 1) % n : e.key === "Home" ? 0 : e.key === "End" ? n - 1 : -1;
    if (next < 0) return;
    e.preventDefault(); jump(next);
    root.current?.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  };

  // Keep the current tab in view when the strip scrolls (phones), moving only the strip, not the page.
  useEffect(() => {
    const strip = root.current?.querySelector<HTMLElement>(".pm-show-tabs");
    const tab = strip?.querySelectorAll<HTMLElement>('[role="tab"]')[index];
    if (!strip || !tab || strip.scrollWidth <= strip.clientWidth) return;
    const s = strip.getBoundingClientRect(), t = tab.getBoundingClientRect();
    if (t.left < s.left + 32) strip.scrollBy({ left: t.left - s.left - 32 });
    else if (t.right > s.right - 32) strip.scrollBy({ left: t.right - s.right + 32 });
  }, [index]);

  const cur = showcaseItems[index];
  const pct = running || elapsed ? Math.min(100, (elapsed / DURATION) * 100) : 0;

  const frames = (phone: boolean) => <div className="pm-show-media">
    {showcaseItems.map((item, i) => Boolean(item.phone) === phone && <Frame key={item.id} item={item} active={i === index} near={i === index || i === (index + 1) % showcaseItems.length || visible && touched.current} playing={running && !reduced} />)}
  </div>;

  return <div className="pm-show" ref={root}>
      <div className="pm-show-tabs" role="tablist" aria-label="Features" aria-orientation="horizontal" onKeyDown={onKey}>
        {showcaseItems.map((item, i) => <button key={item.id} type="button" role="tab" id={`show-tab-${item.id}`} aria-selected={i === index} aria-controls="show-panel" tabIndex={i === index ? 0 : -1} className={i === index ? "is-active" : ""} onClick={() => jump(i)}>
          <span className="pm-show-tab-name">{item.tab}</span>
          <span className="pm-show-bar" aria-hidden="true"><i style={{ width: i === index ? `${pct}%` : i < index ? "100%" : "0%" }} /></span>
        </button>)}
      </div>
    <div className="pm-show-stage" id="show-panel" data-phone={cur.phone} role="tabpanel" aria-labelledby={`show-tab-${cur.id}`}>
      <Device>{frames(false)}</Device>
      <div className="pm-show-phone"><IPhone>{frames(true)}<span className="ap-home" aria-hidden="true" /></IPhone></div>
    </div>
      <div className="pm-show-caption">
        <div>
          <h2>{cur.title}</h2>
          <p>{cur.body}</p>
        </div>
        <button type="button" className="pm-show-play" aria-pressed={playing} onClick={() => setPlaying((p) => !p)}>{playing ? "Pause tour" : "Play tour"}</button>
      </div>
  </div>;
}
