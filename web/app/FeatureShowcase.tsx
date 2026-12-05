"use client";

import { useCallback, useEffect, useRef, useState } from "react";

// Each clip lives at /media/features/<id>.{webm,mp4} with a poster at /media/features/<id>.jpg.
// A feature may point at an existing still instead (poster). Missing files fall back to a plain frame.
type Item = { id: string; tab: string; title: string; body: string; poster?: string; video?: boolean };

export const showcaseItems: Item[] = [
  { id: "workspace", tab: "Workspace", title: "A grid for everything you are running.", body: "Chats, terminals, files and the editor tile into a grid up to nine by nine. Quick Open jumps to any file, and layouts save." },
  { id: "worktrees", tab: "Worktrees and Compare", title: "Every agent in its own worktree.", body: "Nobody edits anybody else's files. Send one request to two agents with Compare, keep the better result and merge it." },
  { id: "review", tab: "Review and pull requests", title: "From diff to merged pull request.", body: "Comment on diff lines and the agent picks them up. Stage, commit, push and open the pull request from the Git pane, then read checks and fix reviews." },
  { id: "browser", tab: "Browser pane", title: "A real browser the agent can use.", body: "A Chromium pane with your sign-ins. You see every click and can stop it, and agents never get your passwords or cookies." },
  { id: "terminals", tab: "Terminals", title: "A terminal beside every chat.", body: "Run your own commands next to the agent, or run any CLI agent as a terminal agent in its own worktree." },
  { id: "workers", tab: "Workers and plans", title: "Plan once, let workers run.", body: "The lead chat plans the work and starts other agents as workers, each in its own worktree, with dependencies and a cap on how many run at once." },
  { id: "graph", tab: "Agent graph", title: "See how a run unfolded.", body: "A graph of turns, tool calls and subagents for a chat, so you can follow what an agent did and why." },
  { id: "feed", tab: "Activity, side chat, selection", title: "Ask without losing your place.", body: "An activity feed of what needs you, a side chat that leaves the main conversation alone, and a toolbar on selected text to ask or quote." },
  { id: "limits", tab: "Limits and fallback", title: "See the limit before you hit it.", body: "When an agent is about to run out, hand the work to another agent or model with a short briefing of the goal and the changed files.", poster: "/screens/heat-chat.webp" },
  { id: "insights", tab: "Insights", title: "Usage, with the source of every number.", body: "Tokens, spend at API prices and limits for every agent, each number marked exact, estimated, from the API or unknown.", poster: "/screens/heat-insights.webp" },
  { id: "phone", tab: "Phone remote", title: "Your desk, in your pocket.", body: "Follow chats, send instructions and answer approvals from the Android app or any phone browser, over an end-to-end encrypted connection.", poster: "/screens/heat-phone-chat.webp" },
  { id: "automations", tab: "Automations and bots", title: "Work that starts without you.", body: "Scheduled prompts and pull request triggers run in their own worktree. Bots take requests from Slack, GitHub and Linear from people on your allow list." },
  { id: "extend", tab: "MCP, plugins and trust", title: "Extend it, and set how far it trusts.", body: "Add an MCP server once for every agent, install plugins after a permission review, and set project trust to Ask, Trust edits or Trust fully." },
];

const DURATION = 8000;
const TICK = 80;

function Frame({ item, active, near, playing }: { item: Item; active: boolean; near: boolean; playing: boolean }) {
  const [posterOk, setPosterOk] = useState(true);
  const [videoOk, setVideoOk] = useState(item.video !== false && !item.poster);
  const vref = useRef<HTMLVideoElement>(null);
  const iref = useRef<HTMLImageElement>(null);
  // The image can fail before React attaches onError, so check it once mounted.
  useEffect(() => { const i = iref.current; if (i && i.complete && i.naturalWidth === 0 && i.currentSrc) setPosterOk(false); }, [near]);
  const poster = item.poster ?? `/media/features/${item.id}.jpg`;
  useEffect(() => {
    const v = vref.current;
    if (!v) return;
    if (active && playing) v.play().catch(() => undefined); else v.pause();
  }, [active, playing, videoOk]);
  return <div className={`pm-show-frame${active ? " is-active" : ""}`} aria-hidden={!active}>
    {posterOk
      ? <img ref={iref} src={near ? poster : undefined} alt="" width={1280} height={800} decoding="async" onError={() => setPosterOk(false)} />
      : <div className="pm-show-blank"><span>{item.tab}</span></div>}
    {near && videoOk && posterOk && <video ref={vref} muted loop playsInline preload={active ? "auto" : "none"} poster={poster} onError={() => setVideoOk(false)}>
      <source src={`/media/features/${item.id}.webm`} type="video/webm" onError={() => setVideoOk(false)} />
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

  const cur = showcaseItems[index];
  const pct = running || elapsed ? Math.min(100, (elapsed / DURATION) * 100) : 0;

  return <div className="pm-show" ref={root}>
    <div className="pm-show-tabs" role="tablist" aria-label="Features" aria-orientation="vertical" onKeyDown={onKey}>
      {showcaseItems.map((item, i) => <button key={item.id} type="button" role="tab" id={`show-tab-${item.id}`} aria-selected={i === index} aria-controls="show-panel" tabIndex={i === index ? 0 : -1} className={i === index ? "is-active" : ""} onClick={() => jump(i)}>
        <span className="pm-show-tab-name">{item.tab}</span>
        <span className="pm-show-bar" aria-hidden="true"><i style={{ width: i === index ? `${pct}%` : i < index ? "100%" : "0%" }} /></span>
      </button>)}
    </div>
    <div className="pm-show-stage" id="show-panel" role="tabpanel" aria-labelledby={`show-tab-${cur.id}`}>
      <div className="pm-show-media pm-window">
        {showcaseItems.map((item, i) => <Frame key={item.id} item={item} active={i === index} near={i === index || i === (index + 1) % showcaseItems.length || visible && touched.current} playing={running && !reduced} />)}
      </div>
      <div className="pm-show-caption">
        <div>
          <h3>{cur.title}</h3>
          <p>{cur.body}</p>
        </div>
        <button type="button" className="pm-show-play" aria-pressed={playing} onClick={() => setPlaying((p) => !p)}>{playing ? "Pause tour" : "Play tour"}</button>
      </div>
    </div>
  </div>;
}
