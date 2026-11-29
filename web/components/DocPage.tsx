import Link from "next/link";
import type { ReactNode } from "react";
import branding from "../branding.json";
import { SITE_UPDATED } from "../lib/site";
import { buildBreadcrumbJsonLd } from "../lib/seo";

export default function DocPage({
  title,
  answer,
  children,
  path,
  updated = false,
}: {
  title: string;
  answer: string;
  children: ReactNode;
  /** The page's own address, for breadcrumbs and the canonical entity. */
  path?: string;
  /** Legal notices show the date of the notice itself, not the site review date. */
  updated?: boolean;
}) {
  const schema = {
    "@context": "https://schema.org",
    "@type": "TechArticle",
    "headline": title,
    "description": answer,
    "inLanguage": "en",
    "datePublished": "2026-10-29",
    "dateModified": SITE_UPDATED,
    "image": `${branding.baseUrl}/og-image.png`,
    ...(path ? { "mainEntityOfPage": { "@type": "WebPage", "@id": `${branding.baseUrl}${path}` } } : {}),
    "author": {
      "@type": "Organization",
      "name": "Gnomcode",
      "url": branding.baseUrl,
    },
    "publisher": {
      "@type": "Organization",
      "name": "Gnomcode",
      "url": branding.baseUrl,
    },
  };

  return (
    <div className="sp-console-shell sp-docs-page sp-guide-page mx-auto px-6 font-sans">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(schema).replace(/</g, "\\u003c") }}
      />
      {path && <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(buildBreadcrumbJsonLd([{ name: "Gnomcode", path: "/" }, { name: "Documentation", path: "/docs" }, { name: title, path }])).replace(/</g, "\\u003c") }}
      />}
      <article className="sp-docs-article">
        <header className="sp-docs-header">
          <Link href="/docs">Documentation</Link>
          <h1>{title}</h1>
          {updated ? <p>Last updated October 29, 2026</p> : <p>Last updated <time dateTime={SITE_UPDATED}>November 29, 2026</time></p>}
        </header>
        <p className="sp-guide-answer">{answer}</p>
        {children}
        <section>
          <h2>Try Gnomcode</h2>
          <p>
            Download it for Windows, macOS, Linux or Android, open a project and start an agent.
          </p>
          <p>
            <Link href="/downloads">Download</Link> · <Link href="/docs/getting-started">Installation guide</Link>
          </p>
        </section>
        <section>
          <h2>Related guides</h2>
          <nav className="sp-guide-related" aria-label="Related guides">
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
            <Link href="/docs/faq">FAQ</Link>
          </nav>
        </section>
      </article>
    </div>
  );
}
