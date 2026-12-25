import { readFileSync } from "node:fs";
import path from "node:path";
import { MetadataRoute } from "next";
import branding from "../branding.json";
import { SITE_UPDATED, lastUpdatedIn } from "../lib/site";

const pages: Array<[string, number]> = [
  ["", 1], ["/jake", 0.9], ["/features", 0.8], ["/downloads", 0.9], ["/docs", 0.8], ["/docs/getting-started", 0.8], ["/docs/faq", 0.8],
  ["/docs/switch-when-limit-reached", 0.8], ["/docs/approve-from-phone", 0.7], ["/docs/project-trust", 0.7], ["/docs/android-app", 0.7],
  ["/docs/compare-ai-coding-agents", 0.7], ["/docs/search-ai-coding-history", 0.7],
  ["/docs/supported-agents", 0.7], ["/docs/model-switching", 0.7], ["/docs/claude-code-vs-codex", 0.7],
  ["/docs/prompt-from-phone", 0.6], ["/docs/remote-access", 0.6], ["/docs/quota-and-cost", 0.6],
  ["/docs/quota-limits-explained", 0.6], ["/docs/model-pricing", 0.6], ["/docs/automate-multiple-agents", 0.6],
  ["/docs/workspace-ide", 0.7], ["/docs/orchestration-and-qa", 0.7], ["/docs/remote-and-extensibility", 0.7],
  ["/docs/github-integration", 0.7], ["/docs/gitlab-integration", 0.7], ["/docs/bitbucket-integration", 0.7],
  ["/docs/jira-integration", 0.7], ["/docs/slack-integration", 0.7], ["/docs/discord-integration", 0.7], ["/docs/bots", 0.6],
  ["/docs/account-profiles", 0.6], ["/docs/workers", 0.6], ["/docs/agent-graph", 0.6], ["/docs/tasks", 0.6], ["/docs/pull-requests", 0.6],
  ["/docs/git-pane", 0.6], ["/docs/worktrees", 0.7], ["/docs/workspace-layout", 0.6], ["/docs/editor-and-diff", 0.6],
  ["/docs/terminals", 0.6], ["/docs/browser-pane", 0.6], ["/docs/devices-and-targets", 0.6], ["/docs/remote-ssh", 0.5],
  ["/docs/composer", 0.6], ["/docs/file-formats", 0.6], ["/docs/quick-actions", 0.5], ["/docs/plugins", 0.5], ["/docs/writing-plugins", 0.4], ["/docs/jake", 0.8], ["/docs/automations", 0.6], ["/docs/insights", 0.6],
  ["/docs/notifications", 0.6], ["/docs/settings-reference", 0.6], ["/docs/cli-reference", 0.7], ["/docs/mcp-tools", 0.6], ["/docs/mcp-servers", 0.7],
  ["/docs/diagnostics", 0.6], ["/docs/handoff-brief", 0.7], ["/docs/handoff-evals", 0.5], ["/docs/export-chat", 0.6], ["/docs/updates", 0.5], ["/docs/uninstall", 0.6], ["/docs/install-unsigned", 0.6],
  ["/docs/agent-questions", 0.6], ["/docs/slash-commands", 0.6], ["/docs/effort-and-compact", 0.5], ["/docs/running", 0.5],
  ["/docs/agent-habits", 0.5], ["/docs/offline-chats", 0.5], ["/docs/media-player", 0.4],
  ["/docs/codex-remote-linux-phone", 0.7], ["/docs/always-on-agents-from-phone", 0.7], ["/docs/auto-resume-after-limit-reset", 0.7], ["/docs/codex-limit-reached", 0.7], ["/docs/antigravity-quota-reached", 0.7],
  ["/docs/alternatives", 0.8], ["/docs/paradev-alternative-windows", 0.7], ["/docs/cmux-alternative-windows-linux", 0.7], ["/docs/conductor-alternative-windows-linux", 0.7],
  ["/docs/vibe-kanban-alternative", 0.7], ["/docs/agentic-development-environment", 0.7],
  ["/changelog", 0.6], ["/docs/privacy", 0.4], ["/privacy", 0.3], ["/terms", 0.3],
];

/** The date a page shows as last updated, read from the dates it passes to its layout, else the site review date. */
function updatedOn(route: string): string {
  try {
    return lastUpdatedIn(readFileSync(path.join(process.cwd(), "app", route, "page.tsx"), "utf8"));
  } catch { return SITE_UPDATED; }
}

export default function sitemap(): MetadataRoute.Sitemap {
  return pages.map(([route, priority]) => ({
    url: `${branding.baseUrl}${route}`,
    lastModified: new Date(updatedOn(route)),
    changeFrequency: route === "/downloads" || route === "" || route === "/changelog" ? "weekly" : "monthly",
    priority,
  }));
}
