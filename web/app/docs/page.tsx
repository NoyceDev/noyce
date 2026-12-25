import { pageMetadata } from "../../lib/seo";
import branding from "../../branding.json";
import Link from "next/link";
import { CopyCommand } from "../components/CopyCommand";
import { PlatformDownloads } from "../downloads/PlatformDownloads";

export const metadata = pageMetadata("/docs", "Noyce Documentation", "Install Noyce, switch between Claude Code, Codex and Antigravity when a limit runs out, approve from your phone, and find every guide.");

const docsJsonLd = {
  "@context": "https://schema.org",
  "@type": "TechArticle",
  headline: `${branding.productName} Technical Documentation and Architecture Guide`,
  description:
    "Manual for running Claude Code, Codex and Antigravity with Noyce: setup, switching, phone control, CLI usage and REST API.",
  author: {
    "@type": "Organization",
    name: branding.productName,
    url: branding.baseUrl,
  },
  dependencies: "Windows (x64 & ARM64), macOS (arm64 & x86_64), and Linux (x86_64 & arm64)",
  articleSection: "Developer Tools",
};

export default function DocsPage() {
  const sections = [
    { id: "guides", title: "Guides" },
    { id: "integrations", title: "Integrations" },
    { id: "quickstart", title: "Getting started" },
    { id: "ide-features", title: "What is in Noyce" },
    { id: "supported-agents", title: "Supported Agents & Logs" },
    { id: "privacy", title: "Privacy Invariants" },
    { id: "cli", title: "CLI Command Reference" },
    { id: "api", title: "REST & WS API" },
    { id: "pricing-engine", title: "Cost & trust" },
    { id: "faq", title: "Troubleshooting & FAQ" },
  ];

  return (
    <div className="pm-page pm-docs pm-width">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(docsJsonLd) }}
      />

      <div className="sp-docs-layout">
        <aside className="sp-docs-sidebar font-mono text-xs">
            <nav aria-label="On this page">
              {sections.map((s) => (
                <a
                  key={s.id}
                  href={`#${s.id}`}
                  className="sp-docs-nav-link"
                >
                  {s.title}
                </a>
              ))}
            </nav>
            <Link href="/downloads" className="sp-docs-download-link">Get {branding.productName} <span aria-hidden="true">→</span></Link>
        </aside>

        <article className="sp-docs-article pm-prose">
          <header className="sp-docs-header">
            <h1>
              {branding.productName} documentation
            </h1>
            <p>
              Noyce is an open source Agentic Development Environment for Claude Code, Codex and Antigravity, plus other coding CLIs as terminal agents. Chat with all three in one place, give each its own Git worktree, switch with a handoff when a limit runs out, search every chat, compare two agents, let an agent test your app on an Android phone or iOS Simulator in the Device pane, and approve from your phone over an encrypted connection.
            </p>
          </header>

          {/* Section 1: Quickstart */}
          <section id="guides"><h2>Guides</h2><p>Find a guide by what you want to do.</p><h3>Get started</h3><p>Install Noyce, start a chat and learn the message box.</p><ul className="sp-guide-related"><li><Link href="/docs/getting-started">Getting started</Link></li><li><Link href="/docs/install-unsigned">Open Noyce the first time</Link></li><li><Link href="/docs/supported-agents">Supported agents</Link></li><li><Link href="/docs/composer">The message box</Link></li><li><Link href="/docs/file-formats">Supported file formats</Link></li><li><Link href="/docs/quick-actions">Quick actions</Link></li><li><Link href="/docs/slash-commands">Slash commands</Link></li><li><Link href="/docs/agent-questions">Agent questions and plan mode</Link></li><li><Link href="/docs/effort-and-compact">Thinking effort and compact context</Link></li><li><Link href="/docs/workspace-ide">Workspace and diff review</Link></li></ul><h3>Agents and limits</h3><p>Run several agents, watch their limits and switch when one runs out.</p><ul className="sp-guide-related"><li><Link href="/docs/switch-when-limit-reached">When a limit runs out</Link></li><li><Link href="/docs/model-switching">Model switching</Link></li><li><Link href="/docs/handoff-brief">Switch agents without losing context</Link></li><li><Link href="/docs/export-chat">Export a chat for a handoff</Link></li><li><Link href="/docs/quota-limits-explained">Quota limits explained</Link></li><li><Link href="/docs/auto-resume-after-limit-reset">Resume after a limit resets</Link></li><li><Link href="/docs/codex-limit-reached">Codex limit reached</Link></li><li><Link href="/docs/antigravity-quota-reached">Antigravity quota reached</Link></li><li><Link href="/docs/quota-and-cost">Quota and cost</Link></li><li><Link href="/docs/model-pricing">Model pricing</Link></li><li><Link href="/docs/insights">Insights</Link></li><li><Link href="/docs/account-profiles">Account profiles</Link></li><li><Link href="/docs/claude-code-vs-codex">Claude Code vs Codex</Link></li><li><Link href="/docs/compare-ai-coding-agents">Compare agents</Link></li><li><Link href="/docs/handoff-evals">Handoff evals</Link></li><li><Link href="/docs/agent-habits">Agent habits</Link></li></ul><h3>Workspace</h3><p>Panes, files, diffs, Git, worktrees and the browser.</p><ul className="sp-guide-related"><li><Link href="/docs/workspace-layout">Workspace layout</Link></li><li><Link href="/docs/devices-and-targets">Test on a phone or iOS Simulator (Device pane)</Link></li><li><Link href="/docs/editor-and-diff">Editor and diff review</Link></li><li><Link href="/docs/terminals">Terminals</Link></li><li><Link href="/docs/git-pane">Git pane</Link></li><li><Link href="/docs/pull-requests">Pull requests</Link></li><li><Link href="/docs/worktrees">Worktrees</Link></li><li><Link href="/docs/browser-pane">Browser pane, Annotate and preview ports</Link></li><li><Link href="/docs/remote-ssh">Agents on a remote machine over SSH</Link></li><li><Link href="/docs/search-ai-coding-history">Search your chats</Link></li><li><Link href="/docs/running">Running tasks, processes, containers and pods</Link></li><li><Link href="/docs/media-player">Media player</Link></li></ul><h3>Automation</h3><p>Hand work to Jake, workers, plans, schedules and bots.</p><ul className="sp-guide-related"><li><Link href="/docs/jake">Jake, the sidekick you can text</Link></li><li><Link href="/docs/automate-multiple-agents">Automate multiple agents</Link></li><li><Link href="/docs/workers">Workers</Link></li><li><Link href="/docs/agent-graph">Agent graph</Link></li><li><Link href="/docs/orchestration-and-qa">Orchestration &amp; device QA</Link></li><li><Link href="/docs/tasks">Tasks from GitHub, Linear and Jira</Link></li><li><Link href="/docs/automations">Automations</Link></li><li><Link href="/docs/project-trust">Project trust</Link></li><li><Link href="/docs/bots">Bots for Slack, GitHub and Linear</Link></li></ul><h3>Phone and account</h3><p>Reach your desktop from a phone or browser and get alerts.</p><ul className="sp-guide-related"><li><Link href="/docs/remote-access">Remote access</Link></li><li><Link href="/docs/prompt-from-phone">Prompt from phone</Link></li><li><Link href="/docs/approve-from-phone">Approve from your phone</Link></li><li><Link href="/docs/android-app">Android app</Link></li><li><Link href="/docs/codex-remote-linux-phone">Codex on a Linux host from your phone</Link></li><li><Link href="/docs/always-on-agents-from-phone">Reach your agents from your phone with your computer off</Link></li><li><Link href="/docs/offline-chats">Offline chats on your phone</Link></li><li><Link href="/docs/notifications">Notifications</Link></li><li><Link href="/docs/privacy">Privacy</Link></li></ul><h3>Alternatives</h3><p>How Noyce compares with similar tools, and what the category is called.</p><ul className="sp-guide-related"><li><Link href="/docs/alternatives">Alternatives in one table</Link></li><li><Link href="/docs/paradev-alternative-windows">Paradev alternative for Windows</Link></li><li><Link href="/docs/cmux-alternative-windows-linux">cmux alternative for Windows and Linux</Link></li><li><Link href="/docs/conductor-alternative-windows-linux">Conductor alternative for Windows and Linux</Link></li><li><Link href="/docs/vibe-kanban-alternative">Vibe Kanban alternative</Link></li><li><Link href="/docs/agentic-development-environment">What is an agentic development environment?</Link></li></ul><h3>Integrations</h3><p>Setup guides for GitHub, GitLab, Bitbucket, Jira and Slack are listed under <a href="#integrations">Integrations</a>.</p><h3>Reference</h3><p>Every command, setting and check.</p><ul className="sp-guide-related"><li><Link href="/docs/cli-reference">CLI reference</Link></li><li><Link href="/docs/mcp-tools">Noyce tools for agents (MCP)</Link></li><li><Link href="/docs/mcp-servers">MCP servers</Link></li><li><Link href="/docs/settings-reference">Settings reference</Link></li><li><Link href="/docs/plugins">Plugins</Link></li><li><Link href="/docs/writing-plugins">Writing a plugin</Link></li><li><Link href="/docs/diagnostics">Diagnostics</Link></li><li><Link href="/docs/updates">Updates</Link></li><li><Link href="/docs/uninstall">Uninstall</Link></li><li><Link href="/docs/remote-and-extensibility">Remote, MCP, plugins &amp; bots</Link></li><li><Link href="/docs/faq">FAQ</Link></li></ul></section>
          <section id="integrations"><h2>Integrations</h2><p>Connect the services your team already uses. Each guide covers setup, permissions and common errors.</p><ul className="sp-guide-related"><li><Link href="/docs/github-integration">GitHub integration</Link></li><li><Link href="/docs/gitlab-integration">GitLab integration</Link></li><li><Link href="/docs/bitbucket-integration">Bitbucket integration</Link></li><li><Link href="/docs/jira-integration">Jira integration</Link></li><li><Link href="/docs/slack-integration">Slack integration</Link></li><li><Link href="/docs/discord-integration">Discord integration</Link></li><li><Link href="/docs/bots">Bots</Link></li><li><Link href="/docs/mcp-servers">MCP servers</Link></li></ul></section>
          <section id="quickstart" className="mb-14 scroll-mt-24">
            <h2>
              Quickstart
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-4">
              Noyce runs locally with no external runtime dependencies. Check the platform guide for current release availability:
            </p>

            <PlatformDownloads />

            <p className="text-muted text-xs mt-4">
              Once installed, verify the installation by running:
            </p>
            <CopyCommand command="noyce status" />
          </section>

          {/* Section 1.5: Agentic IDE Features */}
          <section id="ide-features" className="mb-14 scroll-mt-24">
            <h2>
              What is in Noyce
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-6">
              Beyond chats with several agents and switching between them, Noyce includes Jake, the sidekick you can text, a full local-first workspace, a Git pane and pull request review loop, an embedded browser, remote hosts, MCP extensibility, durable automations and bots that take requests from Slack, GitHub and Linear.
            </p>
            <div className="grid grid-cols-1 md:grid-cols-3 gap-4 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-5">
                <div className="font-bold text-foreground text-sm mb-2">Workspace</div>
                <p className="text-muted leading-relaxed mb-3">
                  9x9 bento workspace grid with saved presets, Monaco editor with diagnostics, Quick Open, isolated Git worktrees, a Git pane, GitHub/GitLab/Bitbucket pull request loop, inline/split diff review with line comments, embedded browser, terminal continuity, generic CLI agents, and provider profiles.
                </p>
                <Link href="/docs/workspace-ide" className="text-accent underline">Read the workspace guide</Link>
              </div>
              <div className="bg-card border border-border rounded-lg p-5">
                <div className="font-bold text-foreground text-sm mb-2">Orchestration &amp; QA</div>
                <p className="text-muted leading-relaxed mb-3">
                  GitHub/Linear/Jira tasks, outside agents as workers, DAG worker orchestration with quota stops, scriptable CLI verbs (noyce worker, session, schedule), and the embedded Browser pane.
                </p>
                <Link href="/docs/orchestration-and-qa" className="text-accent underline">Read Orchestration &amp; QA guide</Link>
              </div>
              <div className="bg-card border border-border rounded-lg p-5">
                <div className="font-bold text-foreground text-sm mb-2">Remote, MCP, Plugins &amp; Bots</div>
                <p className="text-muted leading-relaxed mb-3">
                  Push alerts, multi-host mobile companion, headless host CLI, agents on SSH machines &amp; SSH port forwarding, stdio MCP server &amp; gateway, plugins, scheduled automations, bots that take approved requests from Slack, GitHub and Linear with redacted memory, and Slack notifications.
                </p>
                <Link href="/docs/remote-and-extensibility" className="text-accent underline">Read Remote &amp; Extensibility guide</Link>
              </div>
            </div>
          </section>

          {/* Section 2: Supported Agents */}
          <section id="supported-agents" className="mb-14 scroll-mt-24">
            <h2>
              Supported agents & adapters
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-6">
              Noyce has full support for Claude Code, OpenAI Codex and Google Antigravity. Other coding CLIs run as terminal agents with a raw terminal and no usage tracking. It reads their local activity files and needs no configuration in the agent for observation.
            </p>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-5">
                <div className="flex items-center justify-between mb-2">
                  <div className="font-bold text-foreground text-sm">Claude Code</div>
                  <span className="text-[10px] px-2 py-0.5 rounded bg-accent/15 text-accent border border-accent/30 font-semibold">
                    AUTO-DETECT
                  </span>
                </div>
                <p className="text-muted text-[11px] mb-3 leading-relaxed">
                  Extracts token usage, cached input reads, and thinking tokens from <code className="text-foreground">~/.claude/projects/</code>. Set your Claude subscription plan manually in Settings. By default Noyce does not read Claude credentials; the optional usage-limit source reads Claude Code&apos;s own sign-in only after you enable it.
                </p>
                <div className="text-[10px] text-muted">
                  Log Path: <code className="text-foreground">~/.claude/projects/*/*.jsonl</code>
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-5">
                <div className="flex items-center justify-between mb-2">
                  <div className="font-bold text-foreground text-sm">OpenAI Codex</div>
                  <span className="text-[10px] px-2 py-0.5 rounded bg-green/15 text-green border border-green/30 font-semibold">
                    LIMITS
                  </span>
                </div>
                <p className="text-muted text-[11px] mb-3 leading-relaxed">
                  Parses <code className="text-foreground">~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl</code> with session UUID attribution. Reads recorded 5-hour and weekly rate-limit windows, turn token usage, and mid-session model changes.
                </p>
                <div className="text-[10px] text-muted">
                  Log Path: <code className="text-foreground">~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl</code>
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-5">
                <div className="flex items-center justify-between mb-2">
                  <div className="font-bold text-foreground text-sm">Google Antigravity</div>
                  <span className="text-[10px] px-2 py-0.5 rounded bg-accent/15 text-accent border border-accent/30 font-semibold">
                    TRANSCRIPTS
                  </span>
                </div>
                <p className="text-muted text-[11px] mb-3 leading-relaxed">
                  Monitors active conversation transcripts in <code className="text-foreground">~/.gemini/antigravity/brain/</code>. Tracks step indexes, tool call execution states (Running/Waiting), model transitions, and token fields where recorded. Antigravity uses Google&apos;s Gemini models.
                </p>
                <div className="text-[10px] text-muted">
                  Log Path: <code className="text-foreground">~/.gemini/antigravity/brain/*/transcript.jsonl</code>
                </div>
              </div>
            </div>
          </section>

          {/* Section 3: Privacy Invariants */}
          <section id="privacy" className="mb-14 scroll-mt-24">
            <h2 className="text-2xl font-bold text-foreground mb-4 font-mono">
              Non-Negotiable Privacy Invariants
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-4">
              Noyce is designed for privacy-conscious developers. It upholds four non-negotiable architectural guarantees:
            </p>

            <div className="space-y-3 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-accent font-semibold mb-1">Local-first history</div>
                <div className="text-muted text-[11px] leading-relaxed">
                  Noyce stores redacted local chat for continuity. Chat events are excluded from non-E2EE account metadata sync. Paired Remote carries conversations over a separate encrypted channel.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-accent font-semibold mb-1">Project identifiers are minimized</div>
                <div className="text-muted text-[11px] leading-relaxed">
                  The live account snapshot includes project/session labels and automation metadata. HMAC rollup helpers do not make it hash-only. Read the privacy guide before turning sync on.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-accent font-semibold mb-1">Fail-open integrations</div>
                <div className="text-muted text-[11px] leading-relaxed">
                  Integrations and hooks operate asynchronously. If the Noyce daemon is stopped or slow, agent execution never blocks.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-accent font-semibold mb-1">Loopback-only network binding</div>
                <div className="text-muted text-[11px] leading-relaxed">
                  The local REST/WebSocket daemon binds strictly to <code className="text-foreground">127.0.0.1:41738</code> and requires bearer token validation alongside Host/Origin header verification.
                </div>
              </div>
            </div>
          </section>

          {/* Section 4: CLI Reference */}
          <section id="cli" className="mb-14 scroll-mt-24">
            <h2>
              CLI commands
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-4">
              The noyce CLI provides fast terminal commands for local inspection. The <Link href="/docs/cli-reference">CLI reference</Link> lists every command.
            </p>

            <div className="space-y-4 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-4">
                <CopyCommand command="noyce status" />
                <div className="text-muted text-[11px] mb-2">
                  Inspect currently active and idle agent sessions across all installed tools.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <CopyCommand command="noyce report --range 7d" />
                <div className="text-muted text-[11px] mb-2">
                  Shows a seven-day API-equivalent usage report with trust levels supplied by the local engine.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <CopyCommand command="noyce daemon" />
                <div className="text-muted text-[11px] mb-2">
                  Starts the local HTTP and WebSocket service on port 41738 that the desktop app and the local web app read from.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <CopyCommand command="noyce install" />
                <div className="text-muted text-[11px] mb-2">
                  Configures autostart, the system tray and shortcuts for the current platform on Windows, macOS and Linux.
                </div>
              </div>
            </div>
          </section>

          {/* Section 5: REST API */}
          <section id="api" className="mb-14 scroll-mt-24">
            <h2>
              REST API
            </h2>
            <p className="text-muted text-sm leading-relaxed mb-4">
              The daemon exposes a local JSON API on <code className="text-foreground">http://127.0.0.1:41738</code>:
            </p>

            <div className="space-y-3 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-card text-foreground border border-border font-semibold text-[10px]">GET</span>
                  <span className="text-foreground font-semibold">/api/v1/live</span>
                </div>
                <div className="text-muted text-[11px]">
                  Live snapshot containing active agents, KPI totals, quota pools, and recent sessions.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-card text-foreground border border-border font-semibold text-[10px]">GET</span>
                  <span className="text-foreground font-semibold">/api/v1/report?range=all|today|7d|30d</span>
                </div>
                <div className="text-muted text-[11px]">
                  Aggregated spend, prompt cache savings, and ROI breakdowns by provider and model.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-card text-foreground border border-border font-semibold text-[10px]">GET</span>
                  <span className="text-foreground font-semibold">/api/v1/quota</span>
                </div>
                <div className="text-muted text-[11px]">
                  Current per-model quota pools (used percentage, reset timestamps, window duration).
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-accent/20 text-accent font-semibold text-[10px]">POST</span>
                  <span className="text-foreground font-semibold">/api/v1/pricing/custom</span>
                </div>
                <div className="text-muted text-[11px]">
                  Override token pricing for specific models (input, output, and cache read rates per 1M tokens).
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-card text-foreground border border-border font-semibold text-[10px]">GET</span>
                  <span className="text-foreground font-semibold">/api/v1/pricing/models</span>
                </div>
                <div className="text-muted text-[11px]">
                  Returns complete JSON catalog of all supported models, per-million token rates, and known context limits.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-3.5">
                <div className="flex items-center gap-2 mb-1">
                  <span className="px-1.5 py-0.5 rounded bg-accent/20 text-accent font-semibold text-[10px]">POST</span>
                  <span className="text-foreground font-semibold">/api/v1/pricing/refresh</span>
                </div>
                <div className="text-muted text-[11px]">
                  Downloads the public model price list now instead of waiting for the daily check.
                </div>
              </div>
            </div>
          </section>

          {/* Pricing and quota remain in the local Rust engine. */}
          <section id="pricing-engine" className="sp-docs-section mb-14 scroll-mt-24">
            <h2>Cost and trust</h2>
            <p>Noyce calculates token costs, cache savings and quota usage locally. Costs use the rate catalog available on your desktop; usage on a model with no known rate is left out of the cost.</p>
            <h3>Reading model and pricing labels</h3>
            <dl className="sp-docs-label-list">
              <div><dt>Frontier</dt><dd>A model family or capability tier label. It is not a price or a measurement-confidence level.</dd></div>
              <div><dt>Tiered</dt><dd>The provider rate depends on a tier or request conditions such as context length, volume, or service level. A rate-based cost remains estimated unless usage is reconciled against an API or invoice.</dd></div>
              <div><dt>Exact</dt><dd>In a provider pricing catalog, the rate is listed by the provider for the named model and conditions. It does not make a cost in Noyce exact: a rate-based cost is an estimate and is shown with a ~.</dd></div>
            </dl>
            <div className="sp-docs-trust-grid" aria-label="How reliable each number is">
              <div><strong>Measured</strong><p>Read from local usage records or an exact provider limit response. Shown as the plain number.</p></div>
              <div><strong>Estimated</strong><p>Calculated from a rate catalog when provider usage is not an invoice. Shown with a ~, as in ~$1.20.</p></div>
              <div><strong>From the provider</strong><p>Reported directly by an opted-in provider API. Shown as the plain number.</p></div>
              <div><strong>Missing</strong><p>A limit with no reliable reading says Not reported or No reading; it is never replaced with zero. A cost with no known price says Cost not known.</p></div>
            </div>
            <p>API-equivalent cost estimates public model rates; it is not a subscription invoice. A model with no known rate gets no price; its usage is left out of the cost rather than guessed. Each turn keeps the price of the day it ran. Noyce downloads the public price list once a day; turn that off in Settings &gt; Advanced.</p>
          </section>
          {/* Section 7: FAQ */}
          <section id="faq" className="mb-14 scroll-mt-24">
            <h2>
              Troubleshooting & FAQ
            </h2>

            <div className="space-y-4 font-mono text-xs">
              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-foreground font-semibold mb-1">
                  Q: Why did an agent turn status switch from &quot;Thinking&quot; to &quot;Idle&quot;?
                </div>
                <div className="text-muted text-[11px] leading-relaxed">
                  Noyce stops showing a session as Running when its agent has recorded no recent activity or an open tool step has gone stale. New activity changes the session state again.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-foreground font-semibold mb-1">
                  Q: How is prompt cache savings computed?
                </div>
                <div className="text-muted text-[11px] leading-relaxed">
                  Prompt caching may reduce provider token rates. The local Rust pricing engine calculates cache savings using the selected model&apos;s rates: <br />
                  <code className="text-accent">(cached_tokens * raw_input_rate) - (cached_tokens * cached_rate)</code>.
                  The result is API-equivalent savings, not a subscription invoice or a guaranteed billed amount.
                </div>
              </div>

              <div className="bg-card border border-border rounded-lg p-4">
                <div className="text-foreground font-semibold mb-1">
                  Q: Can I use noyce completely offline?
                </div>
                <div className="text-muted text-[11px] leading-relaxed">
                  Yes. The local CLI, daemon, SQLite store, and tray app work without a Noyce account or internet access. Agent CLIs still need their own provider network. Account sync is optional for viewing desktop activity across devices.
                </div>
              </div>
            </div>
          </section>

          <section id="legal"><h2>Legal</h2><p><Link href="/privacy">Privacy</Link> and <Link href="/terms">Terms of Service</Link> describe storage, optional services and licensing.</p></section>
          {/* Bottom CTA */}
          <div className="sp-docs-cta">
            <p>
              Ready to see your agents in one place?
            </p>
            <div className="sp-docs-cta-actions">
              <Link
                href="/console"
                className="sp-docs-cta-primary"
              >
                Open the app &rarr;
              </Link>
              <Link
                href="/downloads"
                className="sp-docs-cta-secondary"
              >
                Download
              </Link>
            </div>
          </div>
        </article>
      </div>
    </div>
  );
}
