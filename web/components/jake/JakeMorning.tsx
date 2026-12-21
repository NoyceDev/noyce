"use client";

import { useEffect, useRef, useState } from "react";
import JakeMascot from "./JakeMascot";
import { JakeMessage, Typing } from "./JakeChat";
import { useInView, useReducedMotion } from "./hooks";

type Reply = null | "approve" | "open" | "later";

const REPLIES: Record<Exclude<Reply, null>, { you: string; jake: string }> = {
  approve: { you: "Approve", jake: "Published. The pull request for LIN-88 is ready for review." },
  open: { you: "Open", jake: "Opened LIN-88 in Noyce, with the diff and the test run." },
  later: { you: "Later", jake: "Got it. I'll ask again at noon." },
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
    <JakeMascot mood={reply === "approve" ? "done" : shown ? "waiting" : "working"} className="jk-morning-jake" followPointer={false} />
    <div className="jk-thread" aria-live="polite">
      {!shown ? <div className="jk-msg is-typing"><Typing /><span className="pm-sr">Jake is writing</span></div> : <JakeMessage time="8:02 AM" className="jk-brief">
        <p>Morning. Here&apos;s your night.</p>
        <ul>
          <li><span className="jk-dot is-danger" aria-hidden="true" />3 tickets went critical in Linear.</li>
          <li><span className="jk-dot is-warn" aria-hidden="true" />CI failed on main at 2:14. The fix is drafted.</li>
          <li><span className="jk-dot is-ok" aria-hidden="true" />LIN-88 is done and needs a yes.</li>
        </ul>
        {reply ? null : <div className="jk-actions" role="group" aria-label="Answer Jake">
          <button type="button" className="is-primary" onClick={() => setReply("approve")}>Approve</button>
          <button type="button" onClick={() => setReply("open")}>Open</button>
          <button type="button" onClick={() => setReply("later")}>Later</button>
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
