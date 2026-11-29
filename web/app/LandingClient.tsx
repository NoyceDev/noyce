"use client";

import Link from "next/link";
import AccountLink from "../components/AccountLink";
import { useEffect, useRef, useState } from "react";
import "./landing.css";
import "./controls.css";
import ThemeControl from "../components/ThemeControl";
import { PlatformDownloads, useDownloadLabel } from "./downloads/PlatformDownloads";
import { landingFaq } from "../lib/landing-faq";
import HeroWorkflow from "./components/HeroWorkflow";
import { ProviderLogo } from "./components/ProviderLogo";

const agents = [
  { name: "Claude Code", provider: "claude-code" },
  { name: "Codex", provider: "codex" },
  { name: "Antigravity", provider: "antigravity" },
] as const;
const features = [
  ["Hit a limit. Keep the task moving.", "Switch supported agents with a compact briefing of objectives and changed files. Keep the original history and continue with another model. Browse workspace files, diffs and agent documents in the same console."],
  ["Away from your desk. Still in control.", "Read the conversation, attach files up to 15 MiB, send the next instruction and answer approval prompts from your phone over an end-to-end encrypted channel. Claude Code approvals work through its hook; Codex and Antigravity approvals need protocol mode, which you turn on per agent."],
  ["One view of usage and limits.", "Compare recorded tokens, estimated API-equivalent spend and remaining quota across agents. Every number is labelled exact, estimated, from the vendor API or unknown, and unknown stays unknown."],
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
        <div className="sp-hero-copy"><h1>Switch agents. Keep the task moving.</h1><p>Run Claude Code, Codex and Antigravity from one local workspace. When one hits a limit, Gnomcode carries a concise handoff so the next agent picks up the task.</p><div className="sp-actions"><Link className="sp-button-primary" href="/downloads">{downloadLabel} <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6" /></svg></Link><a className="sp-button-outline" href="#demo">Try the live demo <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M12 5v14m-6-6 6 6 6-6" /></svg></a></div><small>Open source under Apache-2.0. For Windows, macOS and Linux.</small></div>
        <HeroWorkflow />
      </section>



      <section className="sp-marquee" id="agents" aria-label="Supported agents"><div className="sp-width"><span className="sp-label">Works with</span><ul className="sp-agent-row">{agents.map((agent) => <li className="sp-agent-item" key={agent.name}><ProviderLogo provider={agent.provider} size={24} /><strong>{agent.name}</strong></li>)}</ul></div></section>

      <section className="sp-features sp-width" id="features" data-reveal><div className="sp-section-head"><h2>Keep working across agents.</h2></div><div className="sp-feature-grid">{features.map(([title, copy]) => <article key={title}><h3>{title}</h3><p>{copy}</p><span className="sp-feature-line" aria-hidden="true" /></article>)}</div></section>

      <section className="sp-demo sp-width" id="demo" aria-labelledby="demo-title">
        <div className="sp-section-head"><div><h2 id="demo-title">Try the real app.</h2><p>This is Gnomcode itself, running on made-up data. Open <b>Build the checkout flow</b>: Claude Code is almost out of its limit, so press <b>Switch to Codex</b>.</p></div><span>Live demo</span></div>
        <div className="sp-demo-frame"><iframe src="/demo" title="Gnomcode live demo" loading="lazy" /></div>
      </section>

      <section className="sp-privacy" data-reveal><div className="sp-width"><div className="sp-section-head"><h2>Local by default. Encrypted when remote.</h2></div><div className="sp-privacy-grid">{[["Local history", "Keep redacted conversations on your desktop."], ["Encrypted Remote", "Conversations reach your paired device through E2EE."], ["No telemetry", "No product analytics or tracking. Open source and auditable."], ["Your choice", "Account metadata sync is optional and separately disclosed."]].map(([title, copy]) => <div key={title}><h3>{title}</h3><p>{copy}</p></div>)}</div></div></section>

      <section className="sp-start sp-width" data-reveal aria-labelledby="start-title"><h2 id="start-title">Start at your desk. Continue wherever you are.</h2><p>Install Gnomcode, open a workspace and launch your agent. Connect another device when you want to keep working away from your desktop.</p><div className="sp-actions"><Link className="sp-button-primary" href="/downloads">{downloadLabel}</Link><Link className="sp-button-outline" href="/docs/getting-started">Get started</Link></div></section>

      <section className="sp-width sp-landing-downloads" data-reveal><div className="sp-section-head"><h2>Choose your platform.</h2></div><PlatformDownloads /></section>

      <section className="sp-width sp-landing-faq" aria-labelledby="faq-title"><h2 id="faq-title">Questions before you start?</h2>{landingFaq.map(item => <details key={item.question}><summary>{item.question}</summary><p>{item.answer}</p></details>)}</section>
      <section className="sp-final sp-width" data-reveal><h2>Open your next session.</h2><p>Bring your agents into one workspace.</p><Link className="sp-button-primary" href="/downloads">Download <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M4 12h16m-6-6 6 6-6 6" /></svg></Link></section>
    </div>
    <footer className="sp-footer" data-reveal>
      <div className="sp-width sp-footer-grid">
        <div className="sp-footer-intro"><Link className="sp-brand" href="/"><Mark /><span>gnomcode</span></Link><h2>Keep your agents moving.</h2><p>Launch, switch and control AI coding agents. Local-first, with encrypted access from paired devices.</p></div>
        <div><span>Product</span><Link href="/auth">Console</Link><Link href="/docs/getting-started">Get started</Link><Link href="/downloads">Downloads</Link></div>
        <div><span>Resources</span><Link href="/docs">Documentation</Link><Link href="/docs/supported-agents">Supported agents</Link></div>
        <div><span>Legal</span><Link href="/privacy">Privacy</Link><Link href="/terms">Terms</Link><Link href="/auth">Account</Link><ThemeControl className="sp-footer-theme" /></div>
      </div>
      <div className="sp-width sp-footer-wordmark" aria-hidden="true">gnomcode<span>.</span></div>
      <div className="sp-width sp-footer-bottom"><span>© 2026 gnomcode</span><span>Open source, Apache-2.0</span><a href="#content">Back to top <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true"><path d="M12 19V5m-6 6 6-6 6 6" /></svg></a></div>
    </footer>
  </div>;
}
