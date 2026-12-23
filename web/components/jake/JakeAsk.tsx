"use client";

import { useState } from "react";
import type { JakeOutfit } from "../../lib/jake-outfits";
import JakeMascot from "./JakeMascot";

const ASKS: { you: string; jake: string; outfit: JakeOutfit }[] = [
  { you: "Every Friday at 5, tell me what we finished.", jake: "Fridays at 5. I'll keep it short.", outfit: "secretary" },
  { you: "Remind me to call mum at 4.", jake: "I will. She'll like that.", outfit: "secretary" },
  { you: "Did anyone write about the invoice?", jake: "Maya did, this morning. I drafted an answer for you.", outfit: "detective" },
  { you: "Put milk on the shopping list.", jake: "Milk's on it. So are the eggs you forgot.", outfit: "morning" },
  { you: "How much room do my agents have left today?", jake: "Codex is at about half. Claude has plenty.", outfit: "reviewer" },
  { you: "Open a chat with Claude in my shop project.", jake: "It's open. Go on, I'll be here.", outfit: "builder" },
];

/** Everything that is not a ticket. Tap a message and he answers it. */
export function JakeAnything() {
  const [at, setAt] = useState(0);
  return <div className="jk-any">
    <ul className="jk-any-asks">{ASKS.map((it, i) => <li key={it.you}><button type="button" aria-pressed={i === at} onClick={() => setAt(i)}>{it.you}</button></li>)}</ul>
    <div className="jk-any-answer">
      <p className="jk-says is-below" key={at} aria-live="polite">{ASKS[at].jake}</p>
      <JakeMascot outfit={ASKS[at].outfit} />
    </div>
  </div>;
}
