import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/remote-and-extensibility",
  "Remote Hosts, SSH, Cloud Worktrees, MCP, Plugins, Bots & Dictation | Gnomcode",
  "Extend Gnomcode across remote hosts, SSH tunnels, cloud sandboxes, stdio MCP server and gateway, declarative TOML plugins, scheduled automations, bot inboxes with redacted memory, and local dictation."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/remote-and-extensibility"
      title="Remote Hosts, SSH, Cloud Worktrees, MCP, Plugins, Bots & Dictation"
      answer="Gnomcode scales beyond one desk without giving up local-first privacy: opt-in push alerts and multi-host mobile companion, headless host enrollment, SSH workspaces with loopback port forwarding, cloud worktree sandboxes, stdio MCP server and scoped MCP gateway, declarative TOML plugins, durable scheduled prompts, GitHub/Linear/Slack bot inboxes with owner-only instructions and redacted Markdown memory, and local-only press-to-talk dictation."
    >
      <section>
        <h2>Push Alerts, Mobile Companion &amp; Remote Hosts</h2>
        <p>Opt in to budget and approval push notifications with session deep-links and automatic retry/revocation handling. Switch between paired hosts in the mobile companion using versioned host capabilities, and enroll or revoke headless hosts with gnomcode host.</p>
      </section>
      <section>
        <h2>SSH Workspaces &amp; Cloud Worktree Sandboxes</h2>
        <p>Save SSH workspace targets with loopback-only port forwarding and stale-tunnel tracking. Preview estimated cost before provisioning idempotent cloud worktree sandboxes with budget caps, reconciliation, and teardown.</p>
      </section>
      <section>
        <h2>MCP Server, MCP Gateway &amp; Declarative Plugins</h2>
        <p>Expose session status, quota provenance, and pending handoffs over stdio via the built-in MCP server, or wire gnomcode integrate --mcp with the scoped MCP approval gateway. Install declarative TOML plugins with contrast and safety validation, toggle states, and one-click rollback.</p>
      </section>
      <section>
        <h2>Scheduled Automations, Bots, Bot Memory &amp; Local Dictation</h2>
        <p>Create durable interval or repo-trigger maintenance schedules with deduplication and capped catch-up. Enable opt-in GitHub, Linear, and Slack bot inboxes on your own host where external writes require explicit approval. Slack can also notify you of agent events. Store owner-editable bot instructions and redacted local Markdown memory with provenance, diff preview, export, and optimistic concurrency so untrusted task text can never rewrite instructions or elevate permissions. Dictate prompts with local-only press-to-talk speech models, editable composer insertion, and explicit terminal confirmation without remote audio transfers.</p>
      </section>
    </DocPage>
  );
}
