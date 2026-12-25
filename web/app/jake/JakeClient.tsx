"use client";

import Link from "next/link";
import { useCallback, useRef, useState } from "react";
import branding from "../../branding.json";
import { JakeAnything } from "../../components/jake/JakeAsk";
import JakeCrew from "../../components/jake/JakeCrew";
import JakeDoor from "../../components/jake/JakeDoor";
import JakeStage from "../../components/jake/JakeStage";
import JakeWall from "../../components/jake/JakeWall";
import { useEntrances } from "../../components/jake/hooks";
import SiteFooter from "../../components/SiteFooter";
import JakeEveryone from "../../components/jake/JakeEveryone";
import "../../components/jake/jake.css";
import "../../components/jake/jake-page.css";

const NEVER = [
  "He does nothing until you turn him on.",
  "He never skips permissions.",
  "When he gets stuck, he stops and tells you why.",
  "He uses the agents and plans you already have. No second bill.",
  "Only your devices can read him. No tracking, and open source.",
];

function TextJake({ onText }: { onText: () => void }) {
  return <button type="button" className="pm-btn pm-btn-primary pm-btn-lg jk-try" onClick={onText}>Text Jake</button>;
}

export default function JakeClient() {
  const [texting, setTexting] = useState(false);
  const page = useRef<HTMLDivElement>(null);
  const text = () => {
    page.current?.querySelector<HTMLElement>(".jk-top")?.removeAttribute("data-enter");
    setTexting(true);
    window.scrollTo({ top: 0, behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  };
  const close = useCallback(() => {
    setTexting(false);
    requestAnimationFrame(() => page.current?.querySelector<HTMLElement>(".jk-top .jk-try")?.focus({ preventScroll: true }));
  }, []);
  useEntrances(page, ".jk-sec-head, .jk-crew, .jk-any, .jk-tile, .jk-door, .jk-never, .jk-end-copy, .jk-end-name");
  return <div ref={page} className="pm-site jk-page">
    <section className="jk-top" data-enter="now" data-texting={texting || undefined} aria-labelledby="jake-title">
      <div className="jk-top-copy pm-width">
        <p className="jk-meet">Meet Jake, your open-source dev sidekick.</p>
        <h1 id="jake-title">Touch grass. <span className="jk-keep">Jake&apos;s got the code.</span></h1>
        <p>Text him what you need. He puts your coding agents on it, and nothing goes out until you say yes.</p>
        <TextJake onText={text} />
        <p className="jk-fine">Windows, Mac, Linux and Android.<span className="jk-fine-more"> Free and open source.</span> <Link href="/downloads">Download</Link> · <Link href="/docs/jake">How he works</Link></p>
      </div>
      <JakeStage texting={texting} onClose={close} />
    </section>

    <section className="jk-sec pm-width" aria-labelledby="crew-title">
      <div className="jk-sec-head">
        <h2 id="crew-title">One agent or five. Jake runs them.</h2>
        <p>Throw him a job. He can keep up to three going at once. Or say who does what, and where: Codex checks the plan, then Antigravity builds it on your Mac mini.</p>
      </div>
      <JakeCrew />
    </section>

    <section className="jk-sec pm-width" aria-labelledby="wall-title">
      <div className="jk-sec-head">
        <h2 id="wall-title">What he does while you&apos;re out.</h2>
      </div>
      <JakeWall />
    </section>

    <section className="jk-sec pm-width" aria-labelledby="door-title">
      <div className="jk-sec-head">
        <h2 id="door-title">Nothing gets past him without your yes.</h2>
        <p>Wave through what you trust, one thing at a time. Change your mind whenever you like. Mail always asks.</p>
      </div>
      <JakeDoor />
      <ul className="jk-never">{NEVER.map((line) => <li key={line}>{line}</li>)}</ul>
    </section>

    <section className="jk-sec pm-width" aria-labelledby="any-title">
      <div className="jk-sec-head">
        <h2 id="any-title">He does more than code.</h2>
        <p>Your day, your lists, your inbox, and anything you can do in {branding.productName}.</p>
      </div>
      <JakeAnything />
    </section>

    {/* The question, his name and the footer share the last screen. */}
    <div className="jk-last">
    <section className="jk-end" aria-labelledby="end-title">
      <div className="jk-end-copy pm-width">
        <h2 id="end-title">So, what do you need?</h2>
        <TextJake onText={text} />
      </div>
      <div className="jk-end-room"><div className="jk-end-fit"><div className="jk-end-name" aria-hidden="true">
        {[..."JAKE"].map((letter) => <span key={letter}>{letter}</span>)}
        <JakeEveryone />
      </div></div></div>
    </section>
    <SiteFooter />
    </div>
  </div>;
}
