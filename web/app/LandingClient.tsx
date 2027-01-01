"use client";

import Link from "next/link";
import { useRef, type MouseEvent } from "react";
import branding from "../branding.json";
import SiteHeader from "../components/SiteHeader";
import SiteFooter from "../components/SiteFooter";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import { useEntrances } from "../components/jake/hooks";
import JakeEveryone from "../components/jake/JakeEveryone";
import AppFrame from "../components/landing/AppFrame";
import Device from "../components/landing/Device";
import PhoneScene from "../components/landing/PhoneScene";
import ReviewScene from "../components/landing/ReviewScene";
import SwitchScene from "../components/landing/SwitchScene";
import "../components/jake/jake.css";
import "../components/jake/jake-page.css";
import "./landing.css";
import "../components/landing/landing-scenes.css";

// The product name comes from one place so a rename is a one-line change.
const NAME = branding.productName;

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

const privacy = [
  { title: "No tracking", body: `${NAME} has no analytics and reports nothing back about you.` },
  { title: "No account to start", body: "Sign in only when you want your phone to reach your desk." },
  { title: "You set the limits", body: `Your agents keep asking before they act. ${NAME} never switches that off by itself.` },
  { title: "Open source", body: "Anyone can read the code, change it and use it at no cost." },
];

// The whole laptop in the middle of what the header leaves free. On a screen it does not fit, the
// link jumps to its top as any other.
function toDemo(event: MouseEvent) {
  const laptop = document.querySelector("#demo > *");
  if (!laptop || laptop.getBoundingClientRect().height > innerHeight - 96) return;
  event.preventDefault();
  history.pushState(null, "", "#demo");
  laptop.scrollIntoView({ block: "center" });
}

export default function LandingPage() {
  const downloadLabel = useDownloadLabel();
  const page = useRef<HTMLDivElement>(null);
  useEntrances(page, ".nl-head, .nl-stage, .nl-crew, .pm-rows");

  return <div className="pm-site pm-home nl" ref={page}>
    <a className="pm-skip" href="#content">Skip to content</a>
    <SiteHeader />

    <div id="content">
      <section className="nl-hero" aria-labelledby="hero-title">
        <h1 id="hero-title">One agent hits its&nbsp;limit. <span>The next carries&nbsp;on.</span></h1>
        <div className="nl-hero-copy">
          <p>Claude Code, Codex, Antigravity and more in one app. When one runs out, switch to the next. When you leave your desk, carry on from your phone.</p>
          <div className="nl-ctas">
            <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/downloads">{downloadLabel}</Link>
            <a className="pm-btn pm-btn-ghost pm-btn-lg" href="#demo" onClick={toDemo}>Try it here</a>
          </div>
          <p className="nl-fine">{branding.description}. Windows, Mac, Linux and Android.</p>
        </div>
        <SwitchScene />
      </section>

      <section className="nl-sec pm-width" id="phone" aria-labelledby="phone-title">
        <div className="nl-head">
          <h2 id="phone-title">Leave your desk. Keep the chat.</h2>
          <p>The same chat opens on your phone. See what your agents are up to, answer them, and tell them what&apos;s next. Your computer stays on and does the work.</p>
        </div>
        <div className="nl-stage"><PhoneScene /></div>
      </section>

      <section className="nl-sec nl-all" id="agents" aria-labelledby="agents-title">
        <div className="nl-head is-center pm-width">
          <h2 id="agents-title">All of them, side by side.</h2>
          <p>Give each agent its own job and its own copy of your project, so nobody gets in anybody&apos;s way. Claude Code, Codex and Antigravity are built in, and other agents that run in a terminal work too.</p>
        </div>
        <div className="pm-marquee" aria-hidden="true">
          {agentRows.map((row, r) => <div key={r} className={`pm-marquee-row r${r + 1}`}>
            {[0, 1].map((copy) => <ul key={copy}>{row.map((agent) => <li key={agent.name}><img src={`/agents/marks/${agent.mark}.svg`} alt="" width={24} height={24} loading="lazy" decoding="async" />{agent.name}</li>)}</ul>)}
          </div>)}
        </div>
        <p className="pm-sr">Built in: Claude Code, Codex and Antigravity. Terminal agents include {agentRows.flat().slice(3).map((agent) => agent.name).join(", ")}, and any other coding CLI.</p>
        <div className="nl-stage pm-width" id="demo">
          <Device><AppFrame chat="flaky" beside="pipeline" about="Codex and Antigravity side by side" /></Device>
          <p className="nl-fine">This is the real app with made-up projects. Click around. <Link href="/features">See every feature</Link></p>
        </div>
      </section>

      <section className="nl-sec nl-split pm-width" id="review" aria-labelledby="review-title">
        <div className="nl-head">
          <h2 id="review-title">Read it before it ships.</h2>
          <p>See exactly what changed. Comment on a line, and the agent fixes it.</p>
        </div>
        <div className="nl-stage"><ReviewScene /></div>
      </section>

      <section className="nl-sec nl-jake pm-jake" id="jake" aria-labelledby="jake-title">
        <div className="nl-head is-center pm-width">
          <p className="nl-kicker">Or let Jake run it.</p>
          <h2 id="jake-title">Touch grass. <span className="jk-keep">Jake&apos;s got the code.</span></h2>
          <p>Text him what you need. He puts your coding agents on it, and nothing goes out until you say yes.</p>
          <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/jake">Meet Jake</Link>
        </div>
        <div className="nl-crew" aria-hidden="true"><JakeEveryone /></div>
      </section>

      <section className="pm-privacy pm-width" aria-labelledby="privacy-title">
        <div className="nl-head">
          <h2 id="privacy-title">Private by default.</h2>
          <p>{NAME} keeps your chats and keys on your computer. Your agents still talk to their own companies, just as they do without it.</p>
        </div>
        <dl className="pm-rows">{privacy.map((item) => <div key={item.title}><dt>{item.title}</dt><dd>{item.body}</dd></div>)}</dl>
      </section>

      <section className="pm-faq pm-width" aria-labelledby="faq-title">
        <div className="nl-head"><h2 id="faq-title">Good questions.</h2><p className="nl-fine"><Link href="/docs/faq">All the answers</Link></p></div>
        <div className="pm-faq-list">{landingFaq.map((item) => <details key={item.question}><summary>{item.question}<span aria-hidden="true" /></summary><p>{item.answer}</p></details>)}</div>
      </section>

      <section className="pm-downloads pm-width" id="download" aria-labelledby="downloads-title">
        <div className="nl-head is-center"><h2 id="downloads-title">Put them all to work.</h2></div>
        <PlatformDownloads />
      </section>
    </div>

    <SiteFooter />
  </div>;
}
