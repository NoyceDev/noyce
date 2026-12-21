"use client";

import { useId, useState, type FormEvent } from "react";

type State = { kind: "idle" | "sending" | "joined" } | { kind: "error"; message: string };

/** Email sign-up for Jake's launch email. One email when he is out; nothing else. */
export default function JakeWaitlist({ onJoined, compact = false }: { onJoined?: () => void; compact?: boolean }) {
  const id = useId();
  const [state, setState] = useState<State>({ kind: "idle" });

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setState({ kind: "sending" });
    try {
      const response = await fetch("/api/waitlist", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email: form.get("email"), website: form.get("website") }),
      });
      const body = (await response.json().catch(() => ({}))) as { error?: string };
      if (!response.ok) { setState({ kind: "error", message: body.error ?? "We could not add you right now. Try again in a moment." }); return; }
      setState({ kind: "joined" });
      onJoined?.();
    } catch {
      setState({ kind: "error", message: "You seem to be offline. Check your connection and try again." });
    }
  }

  if (state.kind === "joined") {
    return <p className="jk-joined" role="status"><b>You&apos;re on the list.</b> Jake will email you once, when he&apos;s out. Check your inbox for a hello.</p>;
  }

  return <form className={`jk-waitlist${compact ? " is-compact" : ""}`} onSubmit={submit} noValidate={false}>
    <label className="pm-sr" htmlFor={`${id}-email`}>Email address</label>
    <div className="jk-waitlist-row">
      <input id={`${id}-email`} name="email" type="email" required autoComplete="email" inputMode="email" placeholder="you@work.dev" aria-describedby={`${id}-note`} />
      <button className="pm-btn pm-btn-primary pm-btn-lg" type="submit" disabled={state.kind === "sending"}>{state.kind === "sending" ? "Joining" : "Join the waitlist"}</button>
    </div>
    <input className="jk-hp" name="website" type="text" tabIndex={-1} autoComplete="off" aria-hidden="true" />
    <p id={`${id}-note`} className="jk-waitlist-note" role={state.kind === "error" ? "alert" : undefined}>
      {state.kind === "error" ? state.message : "One email when Jake is out. Unsubscribe in one click."}
    </p>
  </form>;
}
