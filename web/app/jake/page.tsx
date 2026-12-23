import { pageMetadata } from "../../lib/seo";
import JakeClient from "./JakeClient";

export const metadata = pageMetadata(
  "/jake",
  "Jake: Always-on assistant for Claude Code and Codex | Noyce",
  "Join the Jake waitlist. Jake will watch CI, turn tickets into pull requests with Claude Code and Codex, keep your reminders, and wait for your yes.",
);

export default function JakePage() {
  return <JakeClient />;
}
