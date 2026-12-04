import LandingClient from "./LandingClient";
import { pageMetadata, buildSoftwareAppJsonLd, buildFaqJsonLd, buildWebSiteJsonLd, buildOrganizationJsonLd } from "../lib/seo";
import { landingFaq } from "../lib/landing-faq";

export const metadata = pageMetadata(
  "",
  "Noyce: The Open-Source Agentic Development Environment",
  "Open-source Agentic Development Environment for Claude Code, Codex & Antigravity with worktrees, Monaco, Git and PR review, QA, and phone control."
);

const softwareApp = buildSoftwareAppJsonLd();
const faqSchema = buildFaqJsonLd(landingFaq);
const webSite = buildWebSiteJsonLd();
const organization = buildOrganizationJsonLd();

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
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(organization).replace(/</g, "\\u003c") }}
      />
      <LandingClient />
    </>
  );
}
