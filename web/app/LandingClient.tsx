"use client";

import Link from "next/link";
import type { ReactNode } from "react";
import branding from "../branding.json";
import SiteHeader from "../components/SiteHeader";
import SiteFooter from "../components/SiteFooter";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import FeatureShowcase from "./FeatureShowcase";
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

type Integration = { name: string; note: string };
const forges: Integration[] = [
  { name: "GitHub", note: "Pull requests, checks, issues and a bot" },
  { name: "GitLab", note: "Merge requests and checks" },
  { name: "Bitbucket", note: "Pull requests and checks" },
  { name: "Jira", note: "Issues on the Tasks page, and agent tools" },
  { name: "Linear", note: "Issues on the Tasks page, agent tools and a bot" },
  { name: "Slack", note: "A bot, plus alerts when an agent needs you" },
  { name: "Discord", note: "A bot with slash commands and approval buttons" },
  { name: "MCP", note: "Add a server once for every agent, and use Noyce as one" },
];

const capabilities: { title: string; body: ReactNode }[] = [
  { title: "Start from any repository", body: "Pick a repository on GitHub, GitLab or Bitbucket, or paste a clone address. Noyce clones it, makes the chat's worktree and asks how far to trust the project, on this computer or an SSH machine." },
  { title: "Agents on your own machines", body: "Add an SSH machine and see which agents are installed and signed in there. Open a full terminal, run a sign-in command with one button, start a chat or clone a repository onto it. Your Git host sign-in here is used for the clone only, never saved there. Agent sign-ins reach a machine only if you turn on sign-in sync for it." },
  { title: "Every agent in its own worktree", body: "Nobody edits anybody else's files. Send one request to two agents with Compare, keep the better result and merge it." },
  { title: "Trust, per project", body: "Set each project to Ask, Trust edits, Trust fully or Skip all permissions. The stronger levels warn you first, and a new repository asks before its first agent starts." },
  { title: "Review every change", body: "Monaco editor, inline or side-by-side diffs, and line comments the agent picks up. Arrange panes in a grid up to nine by nine and save the layout." },
  { title: "From branch to merged", body: "Stage, commit and push from the Git pane, with the commit message written for you if you like. Open the pull request, read its checks and review comments, and send the fixes back to the agent, on GitHub, GitLab and Bitbucket." },
  { title: "See how a run unfolded", body: "A graph of a chat's turns, tool calls, workers and permission requests. Click a node to see it, or approve a request right there." },
  { title: "Ask without losing your place", body: "An activity feed of what needs you, a side chat that leaves the main conversation alone, and a toolbar on selected text to ask or quote." },
  { title: "Questions, plans and commands", body: "Answer an agent's question on a card, turn on plan mode where the agent has one, and use every one of its / commands from the chat." },
  { title: "A browser it can use", body: "A real Chromium pane with your sign-ins. Agents can click, type and scroll in their own chat's pane; you see every action and can stop it. They never get cookies. They can fill a password without the value ever being shown or returned, and Noyce will not let them type into card, bank or one-time-code fields." },
  { title: "Usage, spend and limits", body: "Tokens, spend at API prices and limits for every agent. An estimate carries a ~, and a missing reading is never shown as zero." },
  { title: "Work that starts without you", body: "Scheduled prompts and pull request triggers run in their own worktree, with a record of every run and why it failed." },
  { title: "Requests from your team", body: "Bots on Slack, Discord, GitHub and Linear take requests from people on your allow list and start the work on your machine." },
  { title: "Tasks and integrations", body: "GitHub, Linear and Jira issues on one Tasks page, ready to start a chat or worktree. Sign in to GitHub, GitLab, Bitbucket, Jira and Linear, and agents use typed tools that ask before they write. Slack alerts, an MCP server, and open-in for VS Code, Cursor, Zed and more." },
  { title: "Plugins and MCP", body: "Install plugins after a review of what they can do, and add an MCP server once so every agent can use it." },
  { title: "Scriptable", body: <>Everything has a command: <code>{CLI} worktree</code>, <code>session</code>, <code>worker</code>, <code>schedule</code> and <code>browser</code>. Full-text search across every chat, on your machine.</> },
];

const privacy: { title: string; body: ReactNode }[] = [
  { title: "Runs on your machine", body: "The app listens on 127.0.0.1 only and checks every request." },
  { title: "No telemetry", body: <>No analytics, no tracking. <code>{CLI} doctor --network</code> lists every address it can contact.</> },
  { title: "Your permissions", body: <>It passes <code>--dangerously-skip-permissions</code> or <code>--dangerously-bypass-approvals-and-sandbox</code> only for a project you set to Skip all permissions, never on its own.</> },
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
          <p>{branding.description}. Run Claude Code, Codex, Antigravity, OpenCode and any CLI agent side by side, each in its own worktree, and step in only when one needs you.</p>
          <div className="pm-ctas">
            <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/downloads">{downloadLabel}</Link>
            <a className="pm-btn pm-btn-ghost pm-btn-lg" href="#demo">Try the live demo</a>
          </div>
          <p className="pm-hero-note">Open source under Apache-2.0. Windows, macOS, Linux and Android.</p>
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

      <section className="pm-showcase pm-width" id="features" aria-labelledby="features-title">
        <div className="pm-section-head">
          <h2 id="features-title">Your whole dev loop, in one place.</h2>
          <p>Pick a feature, or let the tour play through them.</p>
        </div>
        <FeatureShowcase />
      </section>

      <section className="pm-integrations pm-width" id="integrations" aria-labelledby="integrations-title">
        <div className="pm-section-head">
          <h2 id="integrations-title">Connects to where work already lives.</h2>
          <p>Agents, forges, trackers and chat. Bots exist for Slack, Discord, GitHub and Linear; GitLab, Bitbucket and Jira are pull request and issue integrations.</p>
        </div>
        <ul className="pm-chips" aria-label="Integrations">{forges.map((item) => <li key={item.name}><b>{item.name}</b><span>{item.note}</span></li>)}</ul>
      </section>

      <section className="pm-capabilities pm-width" aria-labelledby="capabilities-title">
        <div className="pm-section-head">
          <h2 id="capabilities-title">Also in the box.</h2>
          <p>The details that make daily use smooth.</p>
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
          <p>Open source under Apache-2.0. Pick your platform.</p>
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
