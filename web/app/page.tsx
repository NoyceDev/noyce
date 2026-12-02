import LandingClient from "./LandingClient";
import { pageMetadata, buildSoftwareAppJsonLd, buildFaqJsonLd, buildWebSiteJsonLd } from "../lib/seo";
import { landingFaq } from "../lib/landing-faq";

export const metadata = pageMetadata(
  "",
  "Gnomcode ADE: Open-Source Agentic Development Environment",
  "Run Claude Code, Codex, Antigravity, and generic CLIs in parallel across isolated Git worktrees with Monaco, diff review, DAG orchestration, device QA, MCP, bots, and encrypted phone control."
);

const softwareApp = buildSoftwareAppJsonLd();
const faqSchema = buildFaqJsonLd(landingFaq);
const webSite = buildWebSiteJsonLd();

export default function LandingPage() {
  return (
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(softwareApp).replace(/</g, "\\u003c") }}
      />
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(faqSchema).replace(/</g, "\\u003c") }}
      />
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(webSite).replace(/</g, "\\u003c") }}
      />
      <LandingClient />
    </>
  );
}
