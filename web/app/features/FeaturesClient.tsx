"use client";

import type { ReactNode } from "react";
import FeatureShowcase from "../FeatureShowcase";
import "../../components/jake/jake-page.css";
import "../../components/landing/landing-scenes.css";
import "../landing.css";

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
  { title: "Agents on your own machines", body: "Add an SSH machine and see which agents are installed and signed in there. Open a full terminal, run a sign-in command with one button, start a chat or clone a repository onto it." },
  { title: "Every agent in its own worktree", body: "Nobody edits anybody else's files. Send one request to two agents with Compare, keep the better result and merge it." },
  { title: "Review every change", body: "Monaco editor, inline or side-by-side diffs, and line comments the agent picks up. Arrange panes in a grid up to nine by nine and save the layout." },
  { title: "From branch to merged", body: "Stage, commit and push from the Git pane, open the pull request, read its checks and review comments, and send fixes back to the agent on GitHub, GitLab and Bitbucket." },
  { title: "A browser it can use", body: "A real Chromium pane with your sign-ins. Agents can click, type and scroll in their own chat's pane; you see every action and can stop it. They never get cookies or sensitive fields." },
  { title: "Work that starts without you", body: "Scheduled prompts, pull request triggers, and bots on Slack, Discord, GitHub and Linear start work in isolated worktrees on your machine." },
  { title: "Usage, spend and limits", body: "Tokens, spend at API prices and limits for every agent. An estimate carries a ~, and a missing reading is never shown as zero." },
];

export default function FeaturesClient() {
  return <div className="pm-site nl pm-home pm-features" id="content">
    <section className="pm-showcase pm-width" id="features" aria-labelledby="features-title">
      <div className="pm-section-head">
        <h1 id="features-title">Everything Noyce does.</h1>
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
        <h2 id="capabilities-title">And the rest.</h2>
        <p>The details that make daily use smooth.</p>
      </div>
      <dl className="pm-specs">
        {capabilities.map((item) => <div key={item.title}><dt>{item.title}</dt><dd>{item.body}</dd></div>)}
      </dl>
    </section>
  </div>;
}
