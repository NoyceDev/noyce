"use client";

import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import branding from "../branding.json";
import AccountLink from "../components/AccountLink";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import "./landing.css";
import "./controls.css";

// The product name comes from one place so a rename is a one-line change.
const NAME = branding.productName;
const CLI = NAME.toLowerCase();
const REPO = branding.sourceRepository;

// Rear layers of the hero: what a day of agents looks like (demo data, labelled on the page).
// A phrase in [brackets] can light up as "needs you" when the cycle lands on it.
const rearRows: { depth: 1 | 2 | 3; text: string }[] = [
  { depth: 1, text: "claude-code  wt/checkout-tax  edit src/checkout/tax.ts  +18 -4  working 12:41      codex  wt/promo-tests  vitest 48 passed      antigravity  wt/onboarding-copy  [PR #212]  CI running      " },
  { depth: 3, text: "codex  wt/webhook-backoff  [diff +42 -7]  review      claude-code  worker 3/5  lint  quota ok      handoff: limit in 30 min  briefing ready      opencode  wt/docs-site  idle      " },
  { depth: 2, text: "antigravity  wt/settings-a11y  read DESIGN.md      claude-code  wt/invoice-retry  [tests pass]  ready to merge      codex  wt/cart-flake  [approve: run migrations?]      " },
  { depth: 2, text: "phone  paired  end-to-end encrypted  [approve]  steer  merge      127.0.0.1 only  no telemetry  apache-2.0      windows  macos  linux  android      " },
  { depth: 1, text: "git worktree add  ·  monaco  ·  diff review  ·  pull requests  github  gitlab  bitbucket  ·  workers  ·  browser  ·  jira  linear  slack  ·  mcp  ·  " },
];

// Built in: full chat, history and limits. Any other coding CLI on PATH runs in a terminal pane as a
// terminal agent; OpenCode, Aider, Goose, Cline and Gemini CLI ship as presets. Logos: public/agents/marks.
type Agent = { name: string; mark: string; builtIn?: boolean };
const agentRows: Agent[][] = [
  [
    { name: "Claude Code", mark: "claude-code", builtIn: true },
    { name: "Codex", mark: "codex", builtIn: true },
    { name: "Antigravity", mark: "antigravity", builtIn: true },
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

type Shot = { src: string; alt: string; width: number; height: number; phone?: boolean };
type Scene = { id: string; index: string; title: string; body: string; lines: string[]; shot?: Shot; demo?: string[] };

const scenes: Scene[] = [
  {
    id: "worktrees", index: "01",
    title: "Every agent gets its own worktree.",
    body: "Start Claude Code, Codex and Antigravity side by side. Each one works in its own Git worktree, so nobody edits anybody else's files, and you merge what you keep.",
    lines: [
      "Compare: send one request to two agents and keep the better result",
      "Conflicts between worktrees predicted before you merge, without touching either checkout",
      "New worktrees copy your .env and run your setup script, after you say yes",
      "Idle agents hibernate to free memory and wake on your next message",
      "Terminal agents too: any coding CLI runs in its own worktree",
    ],
    shot: { src: "/screens/heat-chat.webp", alt: `${NAME} on the desktop: a Claude Code chat building a checkout flow, with changed files and a limit warning offering to switch to Codex.`, width: 2400, height: 1500 },
  },
  {
    id: "review", index: "02",
    title: "Review it like it is yours.",
    body: "Arrange chat, overview, files, diff, terminal, Git and browser panes in a grid of up to nine by nine, and save the layout. Read every change before it lands.",
    lines: [
      "Monaco editor with Quick Open, or open the file in VS Code, Cursor, Zed and others",
      "Inline or side-by-side diffs; comment on a line and the agent gets the comment",
      "Proof attachments keep screenshots, test output and logs with the session",
      "Full-text search across every chat from every agent, on your machine",
    ],
    demo: [
      "  src/checkout/CheckoutForm.tsx                     +13 -1",
      "- export function CheckoutForm({ onSubmit }: Props) {",
      "+ export function CheckoutForm({ onSubmit, saved }: Props) {",
      "+   const picker = saved.length > 0;",
      "+   if (picker) return <AddressPicker saved={saved} />;",
      "    return <AddressForm onSubmit={onSubmit} />;",
      "  # you, line 4: the picker needs a keyboard test",
    ],
  },
  {
    id: "git", index: "03",
    title: "From branch to merged, in one place.",
    body: "Stage, commit, push and open the pull request from the Git pane, then stay in the loop until it merges.",
    lines: [
      "GitHub, GitLab and Bitbucket",
      "Checks and CI followed for you; review fixes go back to the agent",
      "Approve, mark ready or convert to draft without opening a browser",
      "Jira issues move on their own when the pull request opens and merges",
    ],
    demo: [
      "  PR #212  onboarding copy               antigravity",
      "  checks   build ok  lint ok  e2e running",
      "  review   2 comments sent to the agent",
      "  state    draft -> ready for review",
    ],
  },
  {
    id: "workers", index: "04",
    title: "Hand work to workers.",
    body: "The lead chat plans the work and starts outside agents as workers, each in its own worktree. Finished workers merge back on their own.",
    lines: [
      "Dependency plans with a limit on how many run at once",
      "No worker starts on a provider that is close to its limit",
      "Pull tasks from GitHub, Linear and Jira and start from the task",
      `Script all of it: ${CLI} worktree, session, worker, schedule, browser`,
    ],
    demo: [
      `$ ${CLI} worker run plan.toml --max 3`,
      "  1 schema   codex        done     2m 10s",
      "  2 api      claude-code  working",
      "  3 ui       antigravity  waits on 2",
      "  4 docs     opencode     queued",
    ],
  },
  {
    id: "limits", index: "05",
    title: "See the limit before you hit it.",
    body: "Every number says whether it is exact, estimated, from the API or unknown. When an agent is about to run out, switch to another with a short briefing of the goal and the changed files.",
    lines: [
      "Session and weekly windows for each agent, with reset times",
      "A warning about 30 minutes before a limit runs out",
      "The briefing is built locally, with no extra model call",
      "Insights: tokens, spend at API prices and value against your plan",
    ],
    shot: { src: "/screens/heat-insights.webp", alt: `${NAME} Insights: a maroon-to-orange activity heatmap, spend by agent, and limits for Claude Code, Codex and Antigravity.`, width: 2400, height: 1500 },
  },
  {
    id: "phone", index: "06",
    title: "Your desk, in your pocket.",
    body: "Follow chats, send instructions and answer approvals from your phone over an end-to-end encrypted relay. Approvals are never automatic.",
    lines: [
      "Android app with home-screen widgets for activity, limits and what is waiting",
      "Push alerts when an agent needs you",
      "A phone terminal with Esc, Tab, arrows and Ctrl C",
      "Any phone browser works too",
    ],
    shot: { src: "/screens/heat-phone-chat.webp", alt: `${NAME} on a phone: the checkout chat with a limit warning and a Switch to Codex button.`, width: 780, height: 1688, phone: true },
  },
  {
    id: "browser", index: "07",
    title: "Test what it built.",
    body: "A real Chromium browser pane in the desktop app, with a profile that keeps your sign-ins. Agents can open and read tabs; you see every action and can stop it.",
    lines: [
      "Agents never read your passwords or cookies",
      "Preview ports for every worktree's dev server",
      "History, bookmarks, downloads, find and zoom",
    ],
    demo: [
      "  localhost:5173/checkout              wt/checkout-tax",
      "  agent  open tab        ok",
      "  agent  read page       ok",
      "  agent  click Pay now   waiting for you",
    ],
  },
];

const integrations = ["GitHub", "GitLab", "Bitbucket", "Jira", "Linear", "Slack", "MCP server", "VS Code", "Cursor", "Zed", "Windsurf", "WSL", "SSH"];

const privacy: [string, string][] = [
  ["127.0.0.1 only", "The local app listens on your own machine and checks every request."],
  ["No telemetry", `No analytics and no tracking. ${CLI} doctor --network lists every address it can contact.`],
  ["Permissions stay yours", "It never passes --dangerously-skip-permissions or --yolo to an agent."],
  ["Redacted history", "Chats are redacted before they are stored, and search runs locally."],
  ["No account to start", "Sign in only when you want your phone to reach your desk."],
];

function Mark() {
  return <svg className="ch-mark" viewBox="0 0 2048 2048" aria-hidden="true" focusable="false"><path d="M290.67 1756.53V291.47h1465.06z" /><path d="M799.39 789.88h957.95v957.95H799.39z" /></svg>;
}

function Arrow() {
  return <svg className="ch-arrow" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6" /></svg>;
}

// Splits a rear row into plain text and the [phrases] that can light up.
function RearText({ text }: { text: string }) {
  return <>{text.split(/(\[[^\]]+\])/g).map((part, i) => part.startsWith("[") ? <span key={i} className="ch-flag">{part.slice(1, -1)}</span> : <span key={i}>{part}</span>)}</>;
}

export default function LandingPage() {
  const downloadLabel = useDownloadLabel();
  const [menuOpen, setMenuOpen] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const hero = useRef<HTMLElement>(null);

  useEffect(() => {
    const onScroll = () => setScrolled(window.scrollY > 24);
    onScroll();
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  // The one that needs you comes forward: every few seconds a different phrase lights up.
  useEffect(() => {
    const root = hero.current;
    if (!root || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const flags = Array.from(root.querySelectorAll<HTMLElement>(".ch-rear-row > span:first-child .ch-flag"));
    if (flags.length < 2) return;
    let visible = true;
    let index = 0;
    const observer = new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; });
    observer.observe(root);
    const light = (i: number) => {
      root.querySelectorAll(".ch-flag[data-on]").forEach((flag) => flag.removeAttribute("data-on"));
      // Each row is drawn twice for a seamless loop; light the phrase in both copies.
      const row = flags[i].closest(".ch-rear-row");
      const n = Array.from(row?.querySelectorAll(":scope > span:first-child .ch-flag") ?? []).indexOf(flags[i]);
      row?.querySelectorAll(":scope > span").forEach((copy) => copy.querySelectorAll(".ch-flag")[n]?.setAttribute("data-on", ""));
    };
    const tick = () => {
      if (!visible || document.hidden) return;
      index = (index + 1 + Math.floor(Math.random() * (flags.length - 1))) % flags.length;
      light(index);
    };
    light(index);
    const timer = window.setInterval(tick, 3200);
    return () => { window.clearInterval(timer); observer.disconnect(); };
  }, []);

  // Sections arrive as you reach them; anything already on screen shows at once.
  useEffect(() => {
    const items = document.querySelectorAll<HTMLElement>(".ch-site [data-reveal]");
    const observer = new IntersectionObserver((entries) => {
      entries.forEach((entry) => {
        if (!entry.isIntersecting) return;
        entry.target.classList.add("is-in");
        observer.unobserve(entry.target);
      });
    }, { rootMargin: "0px 0px -6% 0px" });
    items.forEach((item) => {
      if (item.getBoundingClientRect().top > window.innerHeight) item.classList.add("is-pending");
      observer.observe(item);
    });
    return () => observer.disconnect();
  }, []);

  return <div className="ch-site">
    <a className="ch-skip" href="#content">Skip to content</a>
    <header className={scrolled ? "ch-header is-scrolled" : "ch-header"} onKeyDown={(event) => { if (event.key === "Escape") setMenuOpen(false); }}>
      <div className="ch-nav">
        <Link className="ch-brand" href="/" aria-label={`${NAME} home`}><Mark /><span>{NAME}</span></Link>
        <nav id="marketing-navigation" className={menuOpen ? "ch-links is-open" : "ch-links"} aria-label="Main navigation" onClick={() => setMenuOpen(false)}>
          <a href="#features">Product</a>
          <a href="#agents">Agents</a>
          <Link href="/docs">Docs</Link>
          <Link href="/changelog">Changelog</Link>
          <a href={REPO} rel="noopener">GitHub</a>
          <Link className="ch-links-download" href="/downloads">Download</Link>
        </nav>
        <div className="ch-nav-actions">
          <Link className="ch-nav-download" href="/downloads">Download</Link>
          <AccountLink className="ch-login" />
          <button className="ch-menu" type="button" aria-controls="marketing-navigation" aria-expanded={menuOpen} aria-label="Toggle menu" onClick={() => setMenuOpen((open) => !open)}><span /><span /></button>
        </div>
      </div>
    </header>

    <main id="content">
      <section className="ch-hero" ref={hero} aria-labelledby="hero-title">
        <div className="ch-dust ch-dust-far" aria-hidden="true" />
        <div className="ch-dust ch-dust-near" aria-hidden="true" />
        <div className="ch-rear ch-rear-top" aria-hidden="true">
          {rearRows.slice(0, 3).map((row, i) => <p key={i} className={`ch-rear-row d${row.depth}`}><span><RearText text={row.text} /></span><span><RearText text={row.text} /></span></p>)}
        </div>
        <div className="ch-front">
          <h1 id="hero-title">Every agent<br /> at once.</h1>
          <p className="ch-lede">{NAME} is the open-source Agentic Development Environment. Claude Code, Codex and Antigravity run side by side, each in its own Git worktree, and the one that <mark>needs you</mark> comes to the front.</p>
          <div className="ch-commands">
            <Link className="ch-cmd ch-cmd-go" href="/downloads"><span className="ch-prompt" aria-hidden="true">&gt;</span> {downloadLabel.toLowerCase()}<i className="ch-caret" aria-hidden="true" /></Link>
            <a className="ch-cmd" href="#demo"><span className="ch-prompt" aria-hidden="true">&gt;</span> try the live demo</a>
          </div>
          <p className="ch-facts">Apache-2.0 · local-first · no account · no telemetry</p>
        </div>
        <div className="ch-rear ch-rear-bottom" aria-hidden="true">
          {rearRows.slice(3).map((row, i) => <p key={i} className={`ch-rear-row d${row.depth}`}><span><RearText text={row.text} /></span><span><RearText text={row.text} /></span></p>)}
        </div>
        <p className="ch-demo-note">Session lines are demo data</p>
      </section>

      <section className="ch-agents" id="agents" aria-labelledby="agents-title">
        <div className="ch-width ch-agents-head">
          <h2 id="agents-title">Bring any agent.</h2>
          <p>Claude Code, Codex and Antigravity are built in, with their chats, history and limits. Any other coding CLI on your machine runs as a terminal agent in its own worktree.</p>
        </div>
        <div className="ch-carousel" aria-hidden="true">
          {agentRows.map((row, r) => <div key={r} className={`ch-carousel-row r${r + 1}`}>
            {[0, 1].map((copy) => <ul key={copy}>{row.map((agent) => <li key={agent.name} className={agent.builtIn ? "is-built-in" : undefined}>
              <img src={`/agents/marks/${agent.mark}.svg`} alt="" width={28} height={28} loading="lazy" decoding="async" />
              <span className="ch-agent-name">{agent.name}</span><small>{agent.builtIn ? "built in" : "terminal"}</small>
            </li>)}</ul>)}
          </div>)}
        </div>
        <p className="ch-sr">Built in: Claude Code, Codex and Antigravity. Terminal agents include {agentRows.flat().filter((agent) => !agent.builtIn).map((agent) => agent.name).join(", ")}, and any other coding CLI.</p>
      </section>

      <div id="features" className="ch-scenes">
        {scenes.map((scene, i) => <section key={scene.id} id={scene.id} className={`ch-scene${scene.shot?.phone ? " has-phone" : ""}${i % 2 ? " is-flipped" : ""}`} aria-labelledby={`${scene.id}-title`}>
          <div className="ch-scene-copy" data-reveal>
            <span className="ch-index" aria-hidden="true">{scene.index}</span>
            <h2 id={`${scene.id}-title`}>{scene.title}</h2>
            <p>{scene.body}</p>
            <ul className="ch-lines">{scene.lines.map((line, n) => <li key={line} style={{ ["--i" as string]: n }}>{line}</li>)}</ul>
          </div>
          {scene.shot && <figure className={scene.shot.phone ? "ch-shot ch-shot-phone" : "ch-shot"} data-reveal>
            <img src={scene.shot.src} alt={scene.shot.alt} width={scene.shot.width} height={scene.shot.height} loading="lazy" decoding="async" />
          </figure>}
          {scene.demo && <figure className="ch-readout" data-reveal>
            <pre aria-label={`Example for ${scene.title}`}>{scene.demo.map((line, n) => <span key={n} className={line.startsWith("+") ? "is-add" : line.startsWith("-") ? "is-del" : line.startsWith("$") ? "is-cmd" : line.trimStart().startsWith("#") ? "is-note" : undefined} style={{ ["--i" as string]: n }}>{line}{"\n"}</span>)}</pre>
            <figcaption>Example</figcaption>
          </figure>}
        </section>)}
      </div>

      <section className="ch-integrations" aria-labelledby="integrations-title" data-reveal>
        <h2 id="integrations-title" className="ch-width">Works with what you already use.</h2>
        <div className="ch-ticker" aria-hidden="true"><p>{[0, 1].map((copy) => <span key={copy}>{integrations.map((name) => <b key={name}>{name}</b>)}</span>)}</p></div>
        <p className="ch-sr">{integrations.join(", ")}</p>
      </section>

      <section className="ch-demo ch-width" id="demo" aria-labelledby="demo-title" data-reveal>
        <div className="ch-section-head">
          <h2 id="demo-title">Try the real app.</h2>
          <p>This is {NAME} itself, on made-up data. Open <b>Build the checkout flow</b>: Claude Code is almost out of its limit, so press <b>Switch to Codex</b>.</p>
        </div>
        <div className="ch-demo-frame"><iframe src="/demo" title={`${NAME} live demo`} loading="lazy" /></div>
      </section>

      <section className="ch-privacy ch-width" aria-labelledby="privacy-title" data-reveal>
        <h2 id="privacy-title">Local. Quiet. Yours.</h2>
        <dl>{privacy.map(([term, detail]) => <div key={term}><dt>{term}</dt><dd>{detail}</dd></div>)}</dl>
      </section>

      <section className="ch-downloads ch-width" id="download" aria-labelledby="downloads-title" data-reveal>
        <h2 id="downloads-title">Choose your platform.</h2>
        <PlatformDownloads />
      </section>

      <section className="ch-faq ch-width" aria-labelledby="faq-title" data-reveal>
        <h2 id="faq-title">Questions before you start?</h2>
        <div>{landingFaq.map((item) => <details key={item.question}><summary>{item.question}</summary><p>{item.answer}</p></details>)}</div>
      </section>

      <section className="ch-final" aria-labelledby="final-title" data-reveal>
        <h2 id="final-title">Open your<br /> next session.</h2>
        <Link className="ch-button" href="/downloads">{downloadLabel} <Arrow /></Link>
      </section>
    </main>

    <footer className="ch-footer">
      <div className="ch-width ch-footer-grid">
        <div className="ch-footer-intro"><Link className="ch-brand" href="/"><Mark /><span>{NAME}</span></Link><p>Every agent at once. Open source under Apache-2.0.</p></div>
        <nav aria-label="Product"><span>Product</span><Link href="/console">Open the app</Link><Link href="/downloads">Downloads</Link><Link href="/changelog">Changelog</Link></nav>
        <nav aria-label="Resources"><span>Resources</span><Link href="/docs">Documentation</Link><Link href="/docs/getting-started">Get started</Link><Link href="/docs/supported-agents">Supported agents</Link><a href={REPO} rel="noopener">GitHub</a></nav>
        <nav aria-label="Legal"><span>Legal</span><Link href="/privacy">Privacy</Link><Link href="/terms">Terms</Link><Link href="/auth">Account</Link></nav>
      </div>
      <p className="ch-wordmark" aria-hidden="true">{NAME}</p>
      <div className="ch-width ch-footer-bottom"><span>© 2026 {NAME}</span><a href="#content">Back to top</a></div>
    </footer>
  </div>;
}
