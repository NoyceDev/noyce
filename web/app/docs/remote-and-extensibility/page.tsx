import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/remote-and-extensibility",
  "Remote Hosts, SSH, MCP, Plugins & Bots | Noyce",
  "Extend Noyce to remote hosts, SSH machines, the stdio MCP server, plugins, scheduled automations, and bots for Slack, GitHub and Linear."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/remote-and-extensibility" updated="2026-12-19"
      published="2026-12-02"
      title="Remote Hosts, SSH, MCP, Plugins & Bots"
      answer="Noyce scales beyond one desk without giving up local-first privacy: opt-in push alerts and multi-host mobile companion, headless host enrollment, agents on SSH machines kept running in tmux, loopback SSH port forwarding, stdio MCP server and scoped MCP gateway, plugins, durable scheduled prompts, and bots that take approved requests from Slack, GitHub and Linear with owner-only instructions and redacted memory."
    >
      <section>
        <h2>Push Alerts, Mobile Companion &amp; Remote Hosts</h2>
        <p>Opt in to budget and approval push notifications with session deep-links and automatic retry/revocation handling. Switch between paired hosts in the mobile companion using versioned host capabilities, sign in a headless host with noyce account login, and enroll or revoke it with noyce host.</p>
      </section>
      <section>
        <h2>SSH Machines</h2>
        <p>Start agents on a machine you reach over SSH, kept running in tmux, with remote worktrees, and Changes, the Git pane, Files, the workspace terminal and pull requests working on that machine. See <a href="/docs/remote-ssh">agents on a remote machine over SSH</a>. Ports on those machines can be forwarded to this computer on loopback only.</p>
      </section>
      <section>
        <h2>MCP Server, MCP Gateway &amp; Plugins</h2>
        <p>Expose session status, quota provenance, and pending handoffs over stdio via the built-in MCP server, or wire noyce integrate --mcp with the scoped MCP approval gateway. Add plugins for colour themes, prompts, terminal agent presets and sandboxed panels, reviewed before they turn on; see <a href="/docs/plugins">Plugins</a>.</p>
      </section>
      <section>
        <h2>Scheduled Automations, Bots &amp; Bot Memory</h2>
        <p>Create durable interval or repo-trigger maintenance schedules with deduplication and capped catch-up. Add <Link href="/docs/bots">bots</Link> that let the people you choose ask an agent for work from Slack, GitHub or Linear; each request waits for your approval and the answer goes back to the same thread. Slack can also notify you of agent events. Store owner-editable bot instructions and redacted local Markdown memory with provenance, diff preview, export, and optimistic concurrency so untrusted task text can never rewrite instructions or elevate permissions.</p>
      </section>
    </DocPage>
  );
}
