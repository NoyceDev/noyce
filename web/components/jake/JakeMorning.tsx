"use client";

import { useEffect, useRef, useState } from "react";
import JakeMascot from "./JakeMascot";
import { JakeMessage, Typing } from "./JakeChat";
import { useInView, useReducedMotion } from "./hooks";

type Reply = null | "send" | "show" | "wait";

const REPLIES: Record<Exclude<Reply, null>, { you: string; jake: string }> = {
  send: { you: "Send it", jake: "Sent. The pull request for LIN-88 is ready for review." },
  show: { you: "Show me", jake: "Here is the pull request as it would go out, with what the second agent checked." },
  wait: { you: "Not yet", jake: "Fine. It stays here until you say so." },
};

/** The morning message: he types it once when it comes on screen, and the buttons answer. */
export default function JakeMorning() {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, "0px 0px -25% 0px");
  const reduce = useReducedMotion();
  const [shown, setShown] = useState(false);
  const [reply, setReply] = useState<Reply>(null);

  useEffect(() => {
    if (shown || !inView) return;
    const timer = window.setTimeout(() => setShown(true), reduce ? 0 : 900);
    return () => window.clearTimeout(timer);
  }, [inView, reduce, shown]);

  return <div ref={ref} className={`jk-morning${shown ? " is-shown" : ""}`}>
    <div className="jk-morning-sky" aria-hidden="true" />
    <JakeMascot mood={reply === "send" ? "done" : shown ? "waiting" : "working"} className="jk-morning-jake" followPointer={false} />
    <div className="jk-thread" aria-live="polite">
      {!shown ? <div className="jk-msg is-typing"><Typing /><span className="pm-sr">Jake is writing</span></div> : <JakeMessage time="8:02 AM" className="jk-brief">
        <p>Morning. Here&apos;s your night.</p>
        <ul>
          <li><span className="jk-dot is-danger" aria-hidden="true" />3 new tickets in Linear.</li>
          <li><span className="jk-dot is-warn" aria-hidden="true" />CI failed on main at 2:14. The fix is drafted.</li>
          <li><span className="jk-dot is-ok" aria-hidden="true" />LIN-88 is done and needs a yes.</li>
        </ul>
        {reply ? null : <div className="jk-actions" role="group" aria-label="Answer Jake">
          <button type="button" className="is-primary" onClick={() => setReply("send")}>Send it</button>
          <button type="button" onClick={() => setReply("show")}>Show me</button>
          <button type="button" onClick={() => setReply("wait")}>Not yet</button>
        </div>}
      </JakeMessage>}
      {reply ? <>
        <p className="jk-you">{REPLIES[reply].you}</p>
        <JakeMessage time="8:03 AM"><p>{REPLIES[reply].jake}</p></JakeMessage>
        <button type="button" className="jk-replay" onClick={() => setReply(null)}>Answer again</button>
      </> : null}
    </div>
  </div>;
}
