"use client";

import Link from "next/link";
import AccountLink from "../components/AccountLink";
import { useEffect, useRef, useState } from "react";
import "./landing.css";
import "./controls.css";
import ThemeControl from "../components/ThemeControl";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import HeroScreens from "./components/HeroScreens";
import { ProviderLogo } from "./components/ProviderLogo";

const agents = [
  { name: "Claude Code", provider: "claude-code" },
  { name: "Codex", provider: "codex" },
  { name: "Antigravity", provider: "antigravity" },
] as const;
const features = [
  ["Parallel Worktrees & Bento IDE", "Dock Overview, Files, Changes, Git, Terminal, and Browser in a grid of up to nine rows and columns, and save layout presets. Edit in Monaco with local diagnostics, jump via Quick Open, and review inline or side-by-side diffs with line comments sent to the agent."],
  ["Git, Pull Requests & Review Loop", "Stage, stash, commit, push and open pull requests from the Git pane. Follow checks, apply review fixes and watch CI on GitHub, GitLab and Bitbucket, with approve, mark ready and convert to draft."],
  ["Seamless Limit Handoffs", "When Claude Code, Codex, or Antigravity hits a limit, hand off to another agent with a compact briefing of the goal and changed files while preserving original history."],
  ["Tasks, Workers & DAG Orchestration", "Pull GitHub, Linear and Jira tasks with worktree previews, run outside agents as workers from the lead chat, fan out parallel DAG worker plans with quota stops and provenance, and script it all from the gnomcode CLI."],
  ["Multi-Surface QA & Design Mode", "Inspect live UI in embedded Browser or host-owned Remote Design Mode, run Playwright presets, drive Android ADB and macOS iOS Simulator, and run window-scoped Desktop QA."],
  ["Remote, SSH, Cloud & MCP", "Approve from your phone with push alerts, enroll headless hosts, forward SSH workspace ports, provision cloud worktrees, and connect stdio MCP server, scoped gateway, and TOML plugins."],
  ["Automations, Bots & Local Dictation", "Run durable scheduled prompts, enable GitHub/Linear/Slack bot inboxes with write approval, get Slack notifications for agent events, follow a unified activity feed, and dictate locally with press-to-talk."],
];


function Mark() { return <span className="sp-brand-mark sp-mark" aria-hidden="true" />; }

export default function LandingPage() {
  const downloadLabel = useDownloadLabel();

  const headerRef = useRef<HTMLElement>(null);
  const [menuOpen, setMenuOpen] = useState(false);

  useEffect(() => {
    let frame = 0;
    const update = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const progress = Math.min(window.scrollY / 72, 1);
        const inset = Math.max(16, (window.innerWidth - 1240) / 2) * progress;
        headerRef.current?.style.setProperty("--nav-top", `${12 * progress}px`);
        headerRef.current?.style.setProperty("--nav-inset", `${inset}px`);
        headerRef.current?.style.setProperty("--nav-radius", `${6 * progress}px`);
        headerRef.current?.style.setProperty("--nav-shadow", `${0.5 * progress}`);
        headerRef.current?.style.setProperty("--nav-border", `${progress}`);
      });
    };
    update();
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);



  useEffect(() => {
    const sections = document.querySelectorAll<HTMLElement>(".sp-page [data-reveal]");
    const observer = new IntersectionObserver((entries) => {
      entries.forEach((entry) => {
        if (entry.isIntersecting) {
          entry.target.classList.add("revealed");
          observer.unobserve(entry.target);
        }
      });
    }, { threshold: 0, rootMargin: "0px 0px 120px 0px" });
    sections.forEach((section) => {
      if (section.getBoundingClientRect().top > window.innerHeight) section.classList.add("reveal-pending");
      observer.observe(section);
    });
    return () => observer.disconnect();
  }, []);

  return <div className="sp-page">
    <a className="sp-skip" href="#content">Skip to content</a>
    <header onKeyDown={event => { if (event.key === "Escape") { setMenuOpen(false); event.currentTarget.querySelector<HTMLButtonElement>(".sp-menu")?.focus(); } }} className="sp-header" ref={headerRef}>
      <div className="sp-nav sp-width">
        <Link className="sp-brand" href="/"><Mark /><span>gnomcode</span></Link>
        <span className="sp-nav-slash" aria-hidden="true">/</span>
        <nav id="marketing-navigation" onClick={() => setMenuOpen(false)} className={menuOpen ? "sp-nav-links open" : "sp-nav-links"} aria-label="Main navigation">
          <a href="#features" onClick={() => setMenuOpen(false)}>Product</a>
          <a href="#agents" onClick={() => setMenuOpen(false)}>Agents</a>
          <Link href="/docs">Docs</Link>
          <Link href="/docs/getting-started">Get started</Link>
          <Link className="sp-nav-download-mobile" href="/downloads" onClick={() => setMenuOpen(false)}>Download</Link>
        </nav>
        <div className="sp-nav-right"><Link href="/downloads" className="sp-nav-cta">Download <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M5 19 19 5M5 5h14v14" /></svg></Link><AccountLink className="sp-nav-login sp-account-cta" arrow /></div>
        <button className="sp-menu" type="button" onClick={() => setMenuOpen(!menuOpen)} aria-expanded={menuOpen} aria-controls="marketing-navigation" aria-label="Toggle menu"><span /><span /><span /></button>
      </div>
    </header>

    <div id="content">
      <section className="sp-hero sp-width">
        <div className="sp-hero-copy"><h1>The open-source Agentic Development Environment.</h1><p>Run Claude Code, Codex, Antigravity, and generic CLIs in parallel across isolated Git worktrees. Edit in Monaco, review diffs, orchestrate DAG workers, test web/mobile/desktop, and approve from your phone.</p><div className="sp-actions"><Link className="sp-button-primary" href="/downloads">{downloadLabel} <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6" /></svg></Link><a className="sp-button-outline" href="#demo">Try the live demo <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M12 5v14m-6-6 6 6 6-6" /></svg></a></div><small>Gnomcode ADE — Apache-2.0, local-first, no account needed to start. Windows, macOS, Linux, and Android.</small></div>
        <HeroScreens />
      </section>



      <section className="sp-marquee" id="agents" aria-label="Supported agents"><div className="sp-width"><span className="sp-label">Works with</span><ul className="sp-agent-row">{agents.map((agent) => <li className="sp-agent-item" key={agent.name}><ProviderLogo provider={agent.provider} size={24} /><strong>{agent.name}</strong></li>)}</ul></div></section>

      <section className="sp-features sp-width" id="features" data-reveal><div className="sp-section-head"><h2>Built for parallel agentic engineering.</h2></div><div className="sp-feature-grid">{features.map(([title, copy]) => <article key={title}><h3>{title}</h3><p>{copy}</p><span className="sp-feature-line" aria-hidden="true" /></article>)}</div></section>

      <section className="sp-demo sp-width" id="demo" aria-labelledby="demo-title">
        <div className="sp-section-head"><div><h2 id="demo-title">Try the real app.</h2><p>This is Gnomcode itself, running on made-up data. Open <b>Build the checkout flow</b>: Claude Code is almost out of its limit, so press <b>Switch to Codex</b>.</p></div><span>Live demo</span></div>
        <div className="sp-demo-frame"><iframe src="/demo" title="Gnomcode live demo" loading="lazy" /></div>
      </section>

      <section className="sp-privacy" data-reveal><div className="sp-width"><div className="sp-section-head"><h2>Local by default. Encrypted when remote.</h2></div><div className="sp-privacy-grid">{[["Local history", "Redacted conversations stay on your computer. Search runs there too."], ["Encrypted Remote", "Chats and approvals reach your paired phone through end-to-end encryption. The relay only sees ciphertext."], ["No telemetry", "No product analytics or tracking. Open source and auditable."], ["Your choice", "Publishing usage numbers to your account is optional and never includes chat text."]].map(([title, copy]) => <div key={title}><h3>{title}</h3><p>{copy}</p></div>)}</div></div></section>

      <section className="sp-start sp-width" data-reveal aria-labelledby="start-title"><h2 id="start-title">Start at your desk. Continue wherever you are.</h2><p>Install Gnomcode, open a project and start an agent. Scan once to pair your phone, then follow and approve your agents from anywhere.</p><div className="sp-actions"><Link className="sp-button-primary" href="/downloads">{downloadLabel}</Link><Link className="sp-button-outline" href="/docs/getting-started">Get started</Link></div></section>

      <section className="sp-width sp-landing-downloads" data-reveal><div className="sp-section-head"><h2>Choose your platform.</h2></div><PlatformDownloads /></section>

      <section className="sp-width sp-landing-faq" aria-labelledby="faq-title"><h2 id="faq-title">Questions before you start?</h2>{landingFaq.map(item => <details key={item.question}><summary>{item.question}</summary><p>{item.answer}</p></details>)}</section>
      <section className="sp-final sp-width" data-reveal><h2>Open your next session.</h2><p>Bring your agents into one workspace.</p><Link className="sp-button-primary" href="/downloads">Download <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6" /></svg></Link></section>
    </div>
    <footer className="sp-footer" data-reveal>
      <div className="sp-width sp-footer-grid">
        <div className="sp-footer-intro"><Link className="sp-brand" href="/"><Mark /><span>gnomcode</span></Link><h2>Keep your agents moving.</h2><p>The local-first app for Claude Code, Codex and Antigravity: one chat, one set of limits, encrypted control from your phone.</p></div>
        <div><span>Product</span><Link href="/console">Open the app</Link><Link href="/docs/getting-started">Get started</Link><Link href="/downloads">Downloads</Link></div>
        <div><span>Resources</span><Link href="/docs">Documentation</Link><Link href="/docs/supported-agents">Supported agents</Link></div>
        <div><span>Legal</span><Link href="/privacy">Privacy</Link><Link href="/terms">Terms</Link><Link href="/auth">Account</Link><ThemeControl className="sp-footer-theme" /></div>
      </div>
      <div className="sp-width sp-footer-wordmark" aria-hidden="true">gnomcode<span>.</span></div>
      <div className="sp-width sp-footer-bottom"><span>© 2026 gnomcode</span><span>Open source, Apache-2.0</span><a href="#content">Back to top <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true"><path d="M12 19V5m-6 6 6-6 6 6" /></svg></a></div>
    </footer>
  </div>;
}
