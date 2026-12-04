import type { Metadata } from "next";
import branding from "../branding.json";
import packageInfo from "../package.json";
import { SITE_UPDATED } from "./site";

export function pageMetadata(path: string, title: string, description: string, index = true): Metadata {
  const url = `${branding.baseUrl}${path}`;
  const images = [{ url: `${branding.baseUrl}/og-image.png`, width: 1200, height: 630 }];
  return {
    title: { absolute: title }, description,
    alternates: { canonical: url, types: { "application/rss+xml": [{ url: "/changelog/feed.xml", title: "Noyce changelog" }] } },
    openGraph: { title, description, url, siteName: "Noyce", type: "website", images },
    twitter: { card: "summary_large_image", title, description, images: images.map(image => image.url) },
    robots: { index, follow: index },
  };
}

export function appMetadata(path: string, title: string, description: string): Metadata {
  return {
    title: { absolute: `${title} | Noyce` },
    description,
    manifest: "/manifest.webmanifest",
    robots: {
      index: false,
      follow: false,
      noarchive: true,
      nosnippet: true,
      googleBot: {
        index: false,
        follow: false,
      },
    },
    appleWebApp: {
      capable: true,
      statusBarStyle: "black-translucent",
      title: "Noyce",
    },
  };
}

export function buildSoftwareAppJsonLd() {
  return {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    "name": "Noyce",
    "operatingSystem": "Windows 10, Windows 11, macOS, Linux, Android 8+",
    "applicationCategory": "DeveloperApplication",
    "applicationSubCategory": "Agentic Development Environment",
    "offers": { "@type": "Offer", "price": "0", "priceCurrency": "USD" },
    "license": "https://www.apache.org/licenses/LICENSE-2.0",
    "isAccessibleForFree": true,
    "downloadUrl": `${branding.baseUrl}/downloads`,
    "installUrl": `${branding.baseUrl}/docs/getting-started`,
    "softwareHelp": `${branding.baseUrl}/docs`,
    "image": `${branding.baseUrl}/og-image.png`,
    "author": { "@type": "Person", "name": "Wahaj", "url": "https://github.com/mwahaj36" },
    "sameAs": ["https://github.com/NoyceDev/noyce", "https://www.npmjs.com/package/@noycedev/cli"],
    "alternateName": branding.formerName,
    "description": `${branding.description}, for Claude Code, OpenAI Codex and Antigravity: parallel worktrees, Git and pull request review, limit handoffs and encrypted phone control.`,
    "url": branding.baseUrl,
    "softwareVersion": packageInfo.version,
    "dateModified": SITE_UPDATED,
    "releaseNotes": `${branding.baseUrl}/changelog`,
    "screenshot": `${branding.baseUrl}/og-image.png`,
    "inLanguage": "en",
    "featureList": [
      "Switch between Claude Code, Codex and Antigravity with a handoff when a usage limit runs out",
      "See the agent's reasoning, tool steps and screenshots in every chat",
      "Approve or deny agent prompts from your phone over end-to-end encryption",
      "Run two agents on the same request in separate worktrees and keep the better result",
      "Search every chat across all three agents locally",
      "Track tokens, estimated cost and quota with declared trust levels",
      "Dockable workspace with Monaco editor, Git pane, saved layouts and an embedded browser",
      "Open pull requests and run the review loop on GitHub, GitLab and Bitbucket",
      "Pull tasks from GitHub, Linear and Jira and run outside agents as workers",
      "Local-first with no telemetry and fail-open hooks"
    ]
  };
}

export function buildWebSiteJsonLd() {
  return {
    "@context": "https://schema.org",
    "@type": "WebSite",
    "name": "Noyce",
    "url": branding.baseUrl,
    "dateModified": SITE_UPDATED,
    "alternateName": branding.formerName,
    "description": `${branding.description}, for Claude Code, OpenAI Codex and Antigravity: parallel worktrees, pull request review, agent handoffs, usage and quota tracking, and phone control.`,
    "publisher": { "@type": "Organization", "name": "Noyce", "url": branding.baseUrl, "logo": `${branding.baseUrl}/icons/noyce-192.png`, "sameAs": ["https://github.com/NoyceDev/noyce"] }
  };
}

export function buildFaqJsonLd(items: Array<{ question: string; answer: string }>) {
  return {
    "@context": "https://schema.org",
    "@type": "FAQPage",
    "mainEntity": items.map((item) => ({
      "@type": "Question",
      "name": item.question,
      "acceptedAnswer": {
        "@type": "Answer",
        "text": item.answer
      }
    }))
  };
}

export function buildHowToJsonLd(name: string, description: string, steps: Array<{ name: string; text: string }>) {
  return {
    "@context": "https://schema.org",
    "@type": "HowTo",
    "name": name,
    "description": description,
    "step": steps.map((s, idx) => ({
      "@type": "HowToStep",
      "position": idx + 1,
      "name": s.name,
      "text": s.text
    }))
  };
}


/** The site and its publisher, shared by every page that describes who is behind it. */
export function buildOrganizationJsonLd() {
  return {
    "@context": "https://schema.org",
    "@type": "Organization",
    "name": "Noyce",
    "alternateName": branding.formerName,
    "description": branding.description,
    "url": branding.baseUrl,
    "logo": `${branding.baseUrl}/icons/noyce-192.png`,
    "sameAs": ["https://github.com/NoyceDev/noyce", "https://www.npmjs.com/package/@noycedev/cli"],
    "contactPoint": [
      { "@type": "ContactPoint", "contactType": "customer support", "email": "support@noyce.dev", "availableLanguage": "en" },
      { "@type": "ContactPoint", "contactType": "privacy", "email": "privacy@noyce.dev", "availableLanguage": "en" },
      { "@type": "ContactPoint", "contactType": "security", "email": "security@noyce.dev", "availableLanguage": "en" }
    ]
  };
}

/** Breadcrumb trail for a docs page: Home, Documentation, the page. */
export function buildBreadcrumbJsonLd(trail: Array<{ name: string; path: string }>) {
  return {
    "@context": "https://schema.org",
    "@type": "BreadcrumbList",
    "itemListElement": trail.map((item, index) => ({
      "@type": "ListItem",
      "position": index + 1,
      "name": item.name,
      "item": `${branding.baseUrl}${item.path}`
    }))
  };
}
