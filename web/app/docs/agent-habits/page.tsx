import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
export const metadata = pageMetadata("/docs/agent-habits", "Agent Habits: Standing Instructions for Every Agent | Noyce", "Ask every agent to check its limits before long work and to attach proof before a pull request, set globally or per project.");
export default function Page() { return <DocPage path="/docs/agent-habits" published="2026-12-07" title={"Agent habits"} answer={"Settings > Agent habits holds short instructions Noyce gives to every agent it connects to its tools: Check limits before long work, and Attach proof before a pull request. Both are on by default."}>
<section><h2>{"How do habits reach the agent?"}</h2><p>{"Through Noyce's tools for agents, so Give agents Noyce tools in Settings must be on. Claude Code and Codex get them when Noyce starts them. Antigravity gets them through the Noyce entry in its MCP list. OpenCode and other terminal agents get them only if you connected them to Noyce's tools yourself. Chats already running get changes when they restart."}</p></section>
<section><h2>{"Per project"}</h2><p>{"Choose a project under Habits for and turn on Use project habits to save different values. Projects without their own values inherit the closest override or All projects. Habits are saved only in Noyce: no file is written to your project or the agent's settings."}</p></section>
<section><h2>{"Are habits enforced?"}</h2><p>{"Not yet. They are instructions the agent reads; Noyce does not block an agent that ignores them."}</p></section>
<section><h2>Related reading</h2><p><a href="/docs/mcp-tools">Mcp tools</a> · <a href="/docs/proof">Proof</a> · <a href="/docs/quota-and-cost">Quota and cost</a></p></section>
</DocPage>; }
