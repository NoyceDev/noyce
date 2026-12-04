"use client";

import Link from "next/link";
import type { ReactNode } from "react";
import branding from "../branding.json";
import SiteHeader from "../components/SiteHeader";
import SiteFooter from "../components/SiteFooter";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import "./landing.css";

// The product name comes from one place so a rename is a one-line change.
const NAME = branding.productName;
const CLI = NAME.toLowerCase();

// Built in: full chat, history and limits. Any other coding CLI on PATH runs in a terminal pane as a
// terminal agent; OpenCode, Aider, Goose, Cline and Gemini CLI ship as presets. Logos: public/agents/marks.
type Agent = { name: string; mark: string };
const agentRows: Agent[][] = [
  [
    { name: "Claude Code", mark: "claude-code" },
    { name: "Codex", mark: "codex" },
    { name: "Antigravity", mark: "antigravity" },
    { name: "OpenCode", mark: "opencode" },
    { name: "Gemini CLI", mark: "gemini-cli" },
    { name: "Goose", mark: "goose" },
    { name: "Cline", mark: "cline" },
    { name: "GitHub Copilot CLI", mark: "github-copilot" },
  ],
  [
    { name: "Amp", mark: "amp" },
    { name: "Qwen Code", mark: "qwen-code" },
    { name: "Cursor CLI", mark: "cursor" },
    { name: "Kimi CLI", mark: "kimi" },
    { name: "Kiro CLI", mark: "kiro" },
    { name: "OpenHands", mark: "openhands" },
    { name: "Kilo Code", mark: "kilo-code" },
    { name: "Qoder CLI", mark: "qoder" },
    { name: "CodeBuddy Code", mark: "codebuddy" },
  ],
];

type Feature = { id: string; title: string; body: string; points: string[]; shot: { src: string; alt: string; width: number; height: number; phone?: boolean } };

const features: Feature[] = [
  {
    id: "worktrees",
    title: "Run them side by side. Keep what works.",
    body: "Each agent works in its own Git worktree, so nobody edits anybody else's files. Send one request to two agents with Compare and merge the better result.",
    points: ["Conflicts between worktrees predicted before you merge", "New worktrees copy your .env and run your setup script, with your consent", "Idle agents hibernate and wake on your next message"],
    shot: { src: "/screens/heat-chat.webp", alt: `${NAME} on the desktop: a Claude Code chat building a checkout flow, with changed files and a limit warning offering to switch to Codex.`, width: 2400, height: 1500 },
  },
  {
    id: "limits",
    title: "See the limit before you hit it.",
    body: "Session and weekly windows for every agent, each number marked exact, estimated, from the API or unknown. When one is about to run out, hand the work to another with a short briefing of the goal and the changed files.",
    points: ["A warning about 30 minutes before a limit runs out", "The briefing is built on your machine, with no extra model call", "Tokens, spend at API prices and value against your plan"],
    shot: { src: "/screens/heat-insights.webp", alt: `${NAME} Insights: an activity heatmap, spend by agent, and limits for Claude Code, Codex and Antigravity.`, width: 2400, height: 1500 },
  },
  {
    id: "phone",
    title: "Your desk, in your pocket.",
    body: "Follow chats, send instructions and answer approvals from your phone over an end-to-end encrypted connection. Approvals are never automatic.",
    points: ["Android app with home-screen widgets for activity and limits", "Push alerts when an agent needs you", "Any phone browser works too"],
    shot: { src: "/screens/heat-phone-chat.webp", alt: `${NAME} on a phone: the checkout chat with a limit warning and a Switch to Codex button.`, width: 780, height: 1688, phone: true },
  },
];

const capabilities: { title: string; body: ReactNode }[] = [
  { title: "Review every change", body: "Monaco editor, inline or side-by-side diffs, and line comments the agent picks up. Arrange panes in a grid up to nine by nine and save the layout." },
  { title: "From branch to merged", body: "Stage, commit, push and open the pull request from the Git pane. Checks, CI and review fixes on GitHub, GitLab and Bitbucket." },
  { title: "Workers", body: "The lead chat plans the work and starts other agents as workers, each in its own worktree, with dependencies and a cap on how many run at once." },
  { title: "A browser it can use", body: "A real Chromium pane with your sign-ins. Agents can read and click; you see every action and can stop it. They never see passwords or cookies." },
  { title: "Tasks and integrations", body: "Start from GitHub, Linear and Jira issues. Slack alerts, an MCP server, and open-in for VS Code, Cursor, Zed and more." },
  { title: "Scriptable", body: <>Everything has a command: <code>{CLI} worktree</code>, <code>session</code>, <code>worker</code>, <code>schedule</code> and <code>browser</code>. Full-text search across every chat, on your machine.</> },
];

const privacy: { title: string; body: ReactNode }[] = [
  { title: "Runs on your machine", body: "The app listens on 127.0.0.1 only and checks every request." },
  { title: "No telemetry", body: <>No analytics, no tracking. <code>{CLI} doctor --network</code> lists every address it can contact.</> },
  { title: "Your permissions", body: <>It never passes <code>--dangerously-skip-permissions</code> or <code>--yolo</code> to an agent.</> },
  { title: "No account to start", body: "Sign in only when you want your phone to reach your desk." },
];

export default function LandingPage() {
  const downloadLabel = useDownloadLabel();

  return <div className="pm-site pm-home">
    <a className="pm-skip" href="#content">Skip to content</a>
    <SiteHeader />

    <main id="content">
      <section className="pm-hero" aria-labelledby="hero-title">
        <div className="pm-hero-copy pm-width">
          <h1 id="hero-title">{NAME}: every coding agent,<br /> at once.</h1>
          <p>{NAME} is the open-source Agentic Development Environment. Run Claude Code, Codex and Antigravity side by side, each in its own worktree, and step in only when one needs you.</p>
          <div className="pm-ctas">
            <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/downloads">{downloadLabel}</Link>
            <a className="pm-btn pm-btn-ghost pm-btn-lg" href="#demo">Try the live demo</a>
          </div>
          <p className="pm-hero-note">Free and open source under Apache-2.0. Windows, macOS, Linux and Android.</p>
        </div>
        <div className="pm-hero-shot pm-width">
          <div className="pm-glow" aria-hidden="true" />
          <figure className="pm-window">
            <img src="/screens/heat-chat.webp" alt={`${NAME} on the desktop: a Claude Code chat with changed files and a limit warning offering to switch to Codex.`} width={2400} height={1500} fetchPriority="high" />
          </figure>
        </div>
      </section>

      <section className="pm-agents" id="agents" aria-labelledby="agents-title">
        <div className="pm-width pm-agents-head">
          <h2 id="agents-title">Works with the agents you already use</h2>
          <p><a href="https://claude.com/product/claude-code">Claude Code</a>, <a href="https://openai.com/codex/">Codex</a> and <a href="https://antigravity.google/">Antigravity</a> are built in, with their chats, history and limits. Any other coding CLI runs as a terminal agent in its own worktree.</p>
        </div>
        <div className="pm-marquee" aria-hidden="true">
          {agentRows.map((row, r) => <div key={r} className={`pm-marquee-row r${r + 1}`}>
            {[0, 1].map((copy) => <ul key={copy}>{row.map((agent) => <li key={agent.name}><img src={`/agents/marks/${agent.mark}.svg`} alt="" width={24} height={24} loading="lazy" decoding="async" />{agent.name}</li>)}</ul>)}
          </div>)}
        </div>
        <p className="pm-sr">Built in: Claude Code, Codex and Antigravity. Terminal agents include {agentRows.flat().slice(3).map((agent) => agent.name).join(", ")}, and any other coding CLI.</p>
      </section>

      <div id="features">
        {features.map((feature, i) => <section key={feature.id} id={feature.id} className={`pm-feature pm-width${i % 2 ? " is-flipped" : ""}${feature.shot.phone ? " has-phone" : ""}`} aria-labelledby={`${feature.id}-title`}>
          <div className="pm-feature-copy">
            <h2 id={`${feature.id}-title`}>{feature.title}</h2>
            <p>{feature.body}</p>
            <ul>{feature.points.map((point) => <li key={point}>{point}</li>)}</ul>
          </div>
          <figure className={feature.shot.phone ? "pm-feature-shot pm-phone" : "pm-feature-shot pm-window"}>
            <img src={feature.shot.src} alt={feature.shot.alt} width={feature.shot.width} height={feature.shot.height} loading="lazy" decoding="async" />
          </figure>
        </section>)}
      </div>

      <section className="pm-capabilities pm-width" aria-labelledby="capabilities-title">
        <div className="pm-section-head">
          <h2 id="capabilities-title">Everything around the agent.</h2>
          <p>Review, ship and automate without leaving the app.</p>
        </div>
        <dl className="pm-specs">
          {capabilities.map((item) => <div key={item.title}><dt>{item.title}</dt><dd>{item.body}</dd></div>)}
        </dl>
      </section>

      <section className="pm-demo pm-width" id="demo" aria-labelledby="demo-title">
        <div className="pm-section-head">
          <h2 id="demo-title">Try the real app.</h2>
          <p>This is {NAME} itself, on made-up data. Open <b>Build the checkout flow</b>: Claude Code is almost out of its limit, so press <b>Switch to Codex</b>.</p>
        </div>
        <div className="pm-demo-frame pm-window"><iframe src="/demo?theme=dark" title={`${NAME} live demo`} loading="lazy" /></div>
      </section>

      <section className="pm-privacy pm-width" aria-labelledby="privacy-title">
        <div className="pm-section-head">
          <h2 id="privacy-title">Private by default.</h2>
          <p>Your code, chats and keys stay on your computer. Remote access is end-to-end encrypted.</p>
        </div>
        <dl className="pm-rows">{privacy.map((item) => <div key={item.title}><dt>{item.title}</dt><dd>{item.body}</dd></div>)}</dl>
      </section>

      <section className="pm-downloads pm-width" id="download" aria-labelledby="downloads-title">
        <div className="pm-section-head">
          <h2 id="downloads-title">Download {NAME}.</h2>
          <p>Free and open source. Pick your platform.</p>
        </div>
        <div><PlatformDownloads /></div>
      </section>

      <section className="pm-faq pm-width" aria-labelledby="faq-title">
        <div className="pm-section-head"><h2 id="faq-title">Questions, answered.</h2></div>
        <div className="pm-faq-list">{landingFaq.map((item) => <details key={item.question}><summary>{item.question}<span aria-hidden="true" /></summary><p>{item.answer}</p></details>)}</div>
      </section>

      <section className="pm-final" aria-labelledby="final-title">
        <div className="pm-width">
          <h2 id="final-title">Start your next session.</h2>
          <p>Bring every agent into one place.</p>
          <div className="pm-ctas">
            <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/downloads">{downloadLabel}</Link>
            <Link className="pm-btn pm-btn-ghost pm-btn-lg" href="/docs/getting-started">Read the docs</Link>
          </div>
        </div>
      </section>
    </main>

    <SiteFooter />
  </div>;
}
