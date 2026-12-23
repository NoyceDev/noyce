"use client";

import Link from "next/link";
import { useState } from "react";
import branding from "../../branding.json";
import { JakeFace } from "../../components/jake/JakeChat";
import JakeMascot from "../../components/jake/JakeMascot";
import JakeMorning from "../../components/jake/JakeMorning";
import JakeScenes from "../../components/jake/JakeScenes";
import { JakeTeach, JakeTrust } from "../../components/jake/JakeTeach";
import JakeWaitlist from "../../components/jake/JakeWaitlist";
import "../../components/jake/jake.css";

const NEVER = [
  "He never skips permissions.",
  "He does nothing until you turn him on.",
  "He stops when the same check fails three times, and tells you why.",
  "He uses your own agents and plans, with no API keys and no second bill.",
  "He runs on your machine, with no telemetry, open source.",
];

export default function JakeClient() {
  const [joined, setJoined] = useState(false);
  return <div className="pm-site jk-page">
    <section className="jk-hero" aria-labelledby="jake-title">
      <div className="jk-hero-glow" aria-hidden="true" />
      <JakeMascot mood={joined ? "done" : "watching"} className="jk-hero-jake" />
      <div className="jk-hero-copy pm-width">
        <h1 id="jake-title">Meet Jake.</h1>
        <p className="jk-lede">He keeps working when you stop. Jake watches your tickets, CI and agent limits, does the work on the coding agents you already use, and waits for your OK. Text him about the rest of your day too. He is not out yet, so get on the list.</p>
        <JakeWaitlist onJoined={() => setJoined(true)} />
      </div>
      <a className="jk-scroll" href="#morning"><span className="jk-scroll-mouse" aria-hidden="true" />See what he does</a>
    </section>

    <section id="morning" className="jk-section pm-width" aria-labelledby="morning-title">
      <div className="jk-split">
        <div className="jk-head">
          <h2 id="morning-title">Good morning.</h2>
          <p>One message at the time you pick: what broke, what got done, and what needs you. In {branding.productName}, on your phone, or in Slack or Discord.</p>
          <p className="jk-hint">Try the buttons.</p>
        </div>
        <JakeMorning />
      </div>
    </section>

    <section className="jk-section pm-width" aria-labelledby="scenes-title">
      <div className="jk-head">
        <h2 id="scenes-title">While you&apos;re away.</h2>
        <p>A week with Jake. The names and numbers are examples.</p>
      </div>
      <JakeScenes />
    </section>

    <section className="jk-section pm-width" aria-labelledby="teach-title">
      <div className="jk-split">
        <div className="jk-head">
          <h2 id="teach-title">Teach him once.</h2>
          <p>Tell Jake how you work, in plain words. He keeps it as a memory you can read and edit, and follows it next time.</p>
        </div>
        <JakeTeach />
      </div>
    </section>

    <section className="jk-section pm-width" aria-labelledby="trust-title">
      <div className="jk-split">
        <div className="jk-head">
          <h2 id="trust-title">You decide what needs a yes.</h2>
          <p>Everything waits for your OK until you say otherwise. Trust one kind of action at a time, and take it back whenever you like. A mail always waits.</p>
          <ul className="jk-never">{NEVER.map((line) => <li key={line}>{line}</li>)}</ul>
        </div>
        <JakeTrust />
      </div>
    </section>

    <section className="jk-final" aria-labelledby="final-title">
      <div className="pm-width">
        <div className="jk-final-copy">
          <h2 id="final-title">He&apos;s almost ready.</h2>
          <p>Get one email when Jake is out. Until then, {branding.productName} runs your agents side by side today.</p>
          <p className="jk-final-links"><Link href="/downloads">Download {branding.productName}</Link><a href={branding.sourceRepository} rel="noopener">Follow on GitHub</a></p>
        </div>
        <div className="jk-perch">
          <JakeMascot mood="waiting" className="jk-perch-jake" followPointer={false} />
          <div className="jk-perch-card">
            <p className="jk-env-from" aria-hidden="true">From Jake, at {branding.productName}</p>
            <span className="jk-stamp" aria-hidden="true"><JakeFace size={40} /></span>
            <span className="jk-postmark" aria-hidden="true"><b>Jake</b><small>Not out yet</small></span>
            <JakeWaitlist />
          </div>
        </div>
      </div>
    </section>
  </div>;
}
