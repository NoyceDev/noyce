"use client";

import { useState } from "react";
import { JakeMessage } from "./JakeChat";

/** Teach him once: a rule you say in chat becomes a memory he keeps. */
export function JakeTeach() {
  return <div className="jk-teach-thread">
    <p className="jk-you">Always run the e2e tests before you open a PR.</p>
    <JakeMessage time="11:02 AM">
      <p>Got it. I&apos;ll do that for every pull request in this repo.</p>
      <span className="jk-chip is-memory"><svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5 6.5 12 13 4.5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" /></svg>Saved to memory</span>
    </JakeMessage>
    <p className="jk-day">Thursday</p>
    <JakeMessage time="3:15 PM"><p>Opened #151. I ran the e2e tests first, like you asked.</p></JakeMessage>
  </div>;
}

type Kind = { id: string; label: string };

const KINDS: Kind[] = [
  { id: "draft", label: "Open draft pull requests" },
  { id: "ready", label: "Open pull requests for review" },
  { id: "comment", label: "Comment on pull requests" },
  { id: "issue", label: "Comment on tickets" },
  { id: "event", label: "Put things in your calendar" },
];

/** You decide what needs a yes: one switch per kind of action, all off until you turn one on. */
export function JakeTrust() {
  const [trusted, setTrusted] = useState<Record<string, boolean>>({ draft: true });
  return <ul className="jk-trust">{KINDS.map((kind) => {
    const on = Boolean(trusted[kind.id]);
    return <li key={kind.id} className={on ? "is-on" : undefined}>
      <label>
        <span className="jk-trust-text">
          <span className="jk-trust-label">{kind.label}</span>
          <span className="jk-trust-state">{on ? "Trusted. He does it without asking." : "Asks you first"}</span>
        </span>
        <input type="checkbox" role="switch" checked={on} onChange={() => setTrusted((t) => ({ ...t, [kind.id]: !on }))} />
      </label>
    </li>;
  })}</ul>;
}
