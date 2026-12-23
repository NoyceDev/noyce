"use client";

import { useRef, useState } from "react";
import type { JakeHandle } from "../../lib/jake-motion";
import JakeMascot from "./JakeMascot";

type Kind = { id: string; label: string };

const KINDS: Kind[] = [
  { id: "draft", label: "Share a draft of his work" },
  { id: "ready", label: "Ask your team for a review" },
  { id: "comment", label: "Comment on a teammate's work" },
  { id: "issue", label: "Reply on tickets" },
  { id: "event", label: "Put things in your calendar" },
];

/** The bouncer and his list: everything asks first until you wave it through. */
export default function JakeDoor() {
  const jake = useRef<JakeHandle | null>(null);
  const [trusted, setTrusted] = useState<Record<string, boolean>>({});
  const count = KINDS.filter((it) => trusted[it.id]).length;
  const line = count === 0 ? "Nobody's on the list." : count === KINDS.length ? "Big list. You're the boss." : count === 1 ? "One name. Got it." : `${count} names. Got it.`;
  return <div className="jk-door">
    <div className="jk-door-man">
      <p className="jk-says" key={line} aria-hidden="true">{line}</p>
      <JakeMascot handle={jake} outfit="bouncer" mood={count === KINDS.length ? "startled" : "watching"} />
    </div>
    <ul className="jk-trust">{KINDS.map((kind) => {
      const on = Boolean(trusted[kind.id]);
      return <li key={kind.id} className={on ? "is-on" : undefined}>
        <label>
          <span className="jk-trust-text">
            <span className="jk-trust-label">{kind.label}</span>
            <span className="jk-trust-state">{on ? "Goes ahead" : "Asks you first"}</span>
          </span>
          <input type="checkbox" role="switch" checked={on} onChange={() => { setTrusted((t) => ({ ...t, [kind.id]: !on })); jake.current?.squash(); }} />
        </label>
      </li>;
    })}</ul>
  </div>;
}
