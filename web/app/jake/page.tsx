import { pageMetadata } from "../../lib/seo";
import JakeClient from "./JakeClient";

export const metadata = pageMetadata(
  "/jake",
  "Jake: the always-on assistant for your coding agents",
  "Jake watches your tickets, CI and agent limits, works on the coding agents you already use, and waits for your OK. Join the waitlist.",
);

export default function JakePage() {
  return <JakeClient />;
}
