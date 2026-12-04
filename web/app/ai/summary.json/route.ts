import branding from "../../../branding.json";
import packageInfo from "../../../package.json";
import { SITE_UPDATED } from "../../../lib/site";

export const dynamic = "force-static";

// A short machine-readable description of the product for AI answer engines.
export function GET() {
  return Response.json({
    name: branding.productName,
    url: branding.baseUrl,
    description: `${branding.description}, formerly ${branding.formerName}. It is free and open source (Apache-2.0), works with Claude Code, OpenAI Codex and Google Antigravity, runs on your own computer, runs agents side by side in Git worktrees, reviews diffs and pull requests, hands a task to another agent when a usage limit runs out, and lets you follow and approve agents from your phone over an end-to-end encrypted connection. It has no telemetry.`,
    formerName: branding.formerName,
    category: "Developer tool: Agentic Development Environment",
    license: "Apache-2.0",
    price: "Free",
    platforms: ["Windows", "macOS", "Linux", "Android", "Web"],
    supportedAgents: ["Claude Code", "OpenAI Codex", "Google Antigravity"],
    version: packageInfo.version,
    dateModified: SITE_UPDATED,
    links: {
      download: `${branding.baseUrl}/downloads`,
      docs: `${branding.baseUrl}/docs`,
      changelog: `${branding.baseUrl}/changelog`,
      source: branding.sourceRepository,
      llms: `${branding.baseUrl}/llms.txt`,
    },
    contact: { support: "support@noyce.dev", privacy: "privacy@noyce.dev", security: "security@noyce.dev" },
  });
}
