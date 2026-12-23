import Link from "next/link";
import type { ReactNode } from "react";
import branding from "../branding.json";
import { lastUpdated } from "../lib/site";
import { buildBreadcrumbJsonLd } from "../lib/seo";

export default function DocPage({
  title,
  answer,
  children,
  path,
  updated,
  published,
}: {
  title: string;
  answer: string;
  children: ReactNode;
  /** The page's own address, for breadcrumbs and the canonical entity. */
  path?: string;
  /** ISO date this page last changed; a page that passes none shows the site review date, or `published` if later. */
  updated?: string;
  /** ISO date this page first went up, for a page added after the docs launched. */
  published?: string;
}) {
  const modified = lastUpdated(updated, published);
  const shown = new Date(`${modified}T00:00:00Z`).toLocaleDateString("en-US", { year: "numeric", month: "long", day: "numeric", timeZone: "UTC" });
  const schema = {
    "@context": "https://schema.org",
    "@type": "TechArticle",
    "headline": title,
    "description": answer,
    "inLanguage": "en",
    "datePublished": published ?? "2026-10-29",
    "dateModified": modified,
    "image": `${branding.baseUrl}/og-image.png`,
    ...(path ? { "mainEntityOfPage": { "@type": "WebPage", "@id": `${branding.baseUrl}${path}` } } : {}),
    "author": {
      "@type": "Organization",
      "name": "Noyce",
      "url": branding.baseUrl,
    },
    "publisher": {
      "@type": "Organization",
      "name": "Noyce",
      "url": branding.baseUrl,
    },
  };

  return (
    <div className="pm-page pm-doc pm-width">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(schema).replace(/</g, "\\u003c") }}
      />
      {path && <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(buildBreadcrumbJsonLd([{ name: "Noyce", path: "/" }, { name: "Documentation", path: "/docs" }, { name: title, path }])).replace(/</g, "\\u003c") }}
      />}
      <article className="pm-prose">
        <header className="pm-doc-header">
          <Link href="/docs">Documentation</Link>
          <h1>{title}</h1>
          <p>Last updated <time dateTime={modified}>{shown}</time></p>
        </header>
        <p className="pm-doc-lede">{answer}</p>
        {children}
        <section>
          <h2>Try {branding.productName}</h2>
          <p>
            Download it for Windows, macOS, Linux or Android, open a project and start an agent.
          </p>
          <p>
            <Link href="/downloads">Download</Link> · <Link href="/docs/getting-started">Installation guide</Link>
          </p>
        </section>
        <section>
          <h2>Related guides</h2>
          <nav className="pm-related" aria-label="Related guides">
            <Link href="/docs/getting-started">Getting started</Link>
            <Link href="/docs/supported-agents">Supported agents</Link>
            <Link href="/docs/model-switching">Model switching</Link>
            <Link href="/docs/remote-access">Remote access</Link>
            <Link href="/docs/quota-and-cost">Quota and cost</Link>
            <Link href="/docs/claude-code-vs-codex">Claude Code vs Codex</Link>
            <Link href="/docs/prompt-from-phone">Prompt from your phone</Link>
            <Link href="/docs/switch-when-limit-reached">When a limit runs out</Link>
            <Link href="/docs/approve-from-phone">Approve from your phone</Link>
            <Link href="/docs/search-ai-coding-history">Search your chats</Link>
            <Link href="/docs/compare-ai-coding-agents">Compare agents</Link>
            <Link href="/docs/android-app">Android app</Link>
            <Link href="/docs#integrations">Integrations</Link>
            <Link href="/docs/worktrees">Worktrees</Link>
            <Link href="/docs/workspace-layout">Workspace layout</Link>
            <Link href="/docs/jake">Jake</Link>
            <Link href="/docs/automations">Automations</Link>
            <Link href="/docs/settings-reference">Settings reference</Link>
            <Link href="/docs/cli-reference">CLI reference</Link>
            <Link href="/docs/faq">FAQ</Link>
          </nav>
        </section>
      </article>
    </div>
  );
}
