import { pageMetadata } from "../../lib/seo";
import JakeClient from "./JakeClient";

export const metadata = pageMetadata(
  "/jake",
  "Jake: Always-on assistant for Claude Code and Codex | Noyce",
  "Join the Jake waitlist. Jake will monitor CI and agent limits, turn tickets into pull requests with Claude Code and Codex, and wait for your approval.",
);

export default function JakePage() {
  return <JakeClient />;
}
