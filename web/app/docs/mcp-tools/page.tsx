import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/mcp-tools",
  "Noyce Tools for Agents: the noyce MCP Server",
  "The MCP tools Noyce gives Claude Code, Codex and Antigravity: session status, quota, browser and device actions, handoffs, and their limits."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/mcp-tools"
      updated="2026-12-31"
      published="2026-12-05"
      title="Noyce Tools for Agents (MCP Server)"
      answer="Noyce gives agents a small set of tools through a local MCP server, noyce mcp-server. With them an agent can read session state and limits, drive the browser pane or a connected phone, manage worker orchestration plans, and propose a handoff. The tools cannot approve anything, bypass permissions, read chat text or change files directly. Agents started from Noyce get them automatically."
    >
      <section>
        <h2>{"How do agents get the tools?"}</h2>
        <p>{"Settings > Agents > Give agents Noyce tools is on by default. Claude Code, Codex and Antigravity (in protocol mode) chats started from Noyce then get the tools for that launch only. Noyce does not edit the agents' own settings files: Claude Code reads a config file kept in Noyce's data folder, alongside your own MCP servers, and Codex gets command-line overrides. If the noyce program cannot be found, the agent starts without the tools. In a Codex protocol chat, Codex asks before each MCP tool call; Noyce shows that as an approval card (MCP: noyce and the tool name) in the app and on your phone, and the tool runs only after you choose Allow."}</p>
        <p>{"For a Claude Code you start yourself, run noyce integrate claude --mcp. It adds a noyce entry under mcpServers in Claude Code's user config, ~/.claude.json (or .claude.json in CLAUDE_CONFIG_DIR), and says whether it was added or already there. Restart Claude Code to load it. In Claude Code, run /mcp to check that the noyce server is listed."}</p>
      </section>
      <section>
        <h2>{"Which tools are there?"}</h2>
        <ul>
          <li>{"noyce_pr_status: read pull request status for a session; action status (default) reads Git PR status, action loop reads review and CI loop status with workspace. Optional session_id defaults to the current chat."}</li>
          <li>{"noyce_session_status: active and recent sessions with their agent, model, state, title and API-equivalent cost_usd with a cost_basis (how it was measured: estimated, or unknown with a null cost), without chat content. Optional session_id."}</li>
          <li>{"noyce_running: read-only Running snapshot of background tasks, listening ports and Docker/Kubernetes status. Optional kind: all (default), tasks, ports or containers. Requires the daemon."}</li>
          <li>{"noyce_quota_status: each provider's limit windows, each with how it was measured (exact, api, estimated or unknown). Unknown values are null, never zero. Optional provider: claude-code, codex or antigravity."}</li>
          <li>{"noyce_targets: read-only discovery of installed agents, reported models, execution machines (WSL distros and SSH targets), saved CLI profile IDs and names, and CLI presets. Profile launch configuration and credentials are omitted. Optional kind: all (default), agents, models, machines or profiles."}</li>
          <li>{"noyce_browser: uses the browser pane of the agent's own chat in the desktop app, never your own browser. It can open a url, list tabs, read a tab's text, list its buttons, links and fields (snapshot), take a screenshot of the view, the whole page or one element, read recent page errors, and click, type, press keys, scroll, choose options and wait for something to appear. Everything the page wrote is returned marked as data, not instructions. A screenshot returns a local file path."}</li>
          <li>{"noyce_workspace: sees and arranges the panes of the agent's own chat in the desktop app. It reports what is open and where, opens or brings forward the browser, the agent terminal, a diff, a file, Overview or Git, and sets how much of its split a pane takes."}</li>
          <li>{"noyce_worktree: lists, inspects, creates and removes managed git worktrees for Noyce sessions using the daemon's existing worktree handlers. Actions are list, status (returns path, branch, git state, setup state and dev ports when available), setup_status, create (repo_path and optional branch) and remove (refused while an agent is running inside it)."}</li>
          <li>{"noyce_device: sees and drives the Android phone, emulator or iOS Simulator picked in the chat's Device pane. It can list devices, read the on-screen layout (ui_tree), take a screenshot, tap an element or a point, long-press, swipe, type text, press keys such as back and home, wait for the screen to settle or for an element, install, launch, stop or clear the chat's app, and read logs and crashes. install, launch, stop and clear_data only touch the app picked for that chat, and an install file must be inside the chat's project folder. Typed text is never echoed back. Settings > Agents > Let agents control devices turns off everything that changes the device; list, status, screenshot, ui_tree, logs and crash_check still work. See Test on devices for the pane itself."}</li>
          <li>{"noyce_automation: manages scheduled and event-triggered automation jobs. Supports list_jobs, create_job, toggle_job (pause or resume by id), run_job (queue an immediate run while Noyce is running), list_runs (the newest runs and how each went) and read_run (one run with its whole result). Jobs follow each repository's project trust setting and never bypass or escalate permissions."}</li>
          <li>{"noyce_worker: manages worker orchestration plans in git worktrees. Actions are list, status (by plan_id and optional worker_id), create (single-task prompt or a workers array with id, label, agent, prompt and optional model, effort and depends_on), run (with optional retry for a failed worker), cancel, and step (checks, pr or merge for a finished worker; pr and merge only when you turned on automatic merging for the chat). create takes an optional budget_usd, the plan's spending limit, which only you can change later. create requires a title and saves a draft; run starts the returned plan_id. session_id defaults to the calling chat (stored as lead_id and used to resolve repo_path when omitted). Returns structured plan and worker IDs, branches and statuses. Never accepts permission-bypass flags."}</li>
          <li>{"noyce_propose_handoff: proposes moving a session to target_agent and target_model, with an optional reason of up to 300 characters and an idempotency_key of up to 64. The proposal shows with your other approvals. It never switches by itself: if you allow it, Noyce switches the chat once the agent finishes its turn."}</li>
          <li>{"noyce_context looks up the calling chat's own record (open requests, tests, topics, a file's history, older messages), and noyce_record_decision adds a decision to it, so the next agent keeps it. An agent can only reach the chat that started it."}</li>
          <li>{"noyce_memory: what agents learned about the project: search it, or add one fact under conventions, decisions, in progress or gotchas. It is a Markdown file per project in Noyce's data folder that you can read and edit; only you take something out."}</li>
          <li>{"ask_question: shows a question card in the chat and waits for your answer or a skip. Never used for passwords or codes."}</li>
          <li>{"noyce_tell_jake: leaves a note for Jake, with a time if he should remind you. He shows it with the name of the chat it came from and does nothing else for it until you say so. Agents have it once you have met Jake."}</li>
          <li>{"noyce_jake, noyce_steps, noyce_chat, noyce_app, noyce_calendar and noyce_mail: only in the chat that speaks as Jake. They let him use Noyce as you do; noyce_steps puts several agents or computers on one task, in order. What pushes, merges, deletes, runs in a terminal or changes permissions waits for your yes. Passwords, his own requests and Skip all stay with you."}</li>
        </ul>
      </section>
      <section id="integration-tools">
        <h2>{"Tools for GitHub, GitLab, Bitbucket, Linear, Jira, Slack and Discord"}</h2>
        <p>{"When you sign in to one of these services in Settings, agents also get a typed tool for it: noyce_github, noyce_gitlab, noyce_bitbucket, noyce_linear, noyce_jira, noyce_slack and noyce_discord. They use the sign-in of the chat's profile and never see the token."}</p>
        <ul>
          <li>{"GitHub: list and read issues and pull requests, comment, create an issue, and close or reopen an issue or pull request."}</li>
          <li>{"GitLab: list and read merge requests, comment on one, create an issue, and close or reopen an issue."}</li>
          <li>{"Bitbucket: list and read pull requests, and comment."}</li>
          <li>{"Linear: list your issues, read one, comment, move an issue to another workflow state of its team (by name, such as Done, or by ID), and create an issue in a team with an optional assignee (me, an email or a name), labels the team already has, and priority."}</li>
          <li>{"Jira: search and read issues, comment, move an issue with a transition such as Done, and create an issue in a project (Task unless you name another issue type)."}</li>
          <li>{"Slack: post a message to a channel, by ID (C0123456789) or name (#builds). It needs a bot token (xoxb-...); a Slack connected with an incoming webhook cannot be used by agents. The bot must be in the channel."}</li>
          <li>{"Discord: post a message to a channel by its channel ID, as your Noyce bot. In Discord, turn on Developer Mode, right-click the channel and choose Copy Channel ID."}</li>
        </ul>
        <p>{"Every write asks you first. The approval shows the service, the account that will write, the target and the exact text, on the desktop or your phone. Agent tools in each service's Settings page changes this: Ask first (the default), Allow to write without asking, or Off so agents can read but not write. Allow covers the kinds of write the tool had when you chose it: when a later version lets the tool do more (for example create or close issues where it could only comment), it asks first again, and Settings says so, until you choose Allow again. Slack and Discord tools only post, so Off removes them."}</p>
      </section>
      <section>
        <h2>{"What can agents never do through it?"}</h2>
        <ul>
          <li>{"Approve or grant a permission. A request that tries is refused with Agent requests cannot grant permission."}</li>
          <li>{"Bypass permissions, edit files or merge worktrees. Reading and writing in your other chats is only for the chat that speaks as Jake, and he never writes to an agent that skips all permissions."}</li>
          <li>{"Use the browser out of your sight. Browser actions show in the pane, and you can stop them. A stopped action tells the agent to ask you before trying again."}</li>
          <li>{"Type into card, bank or verification-code fields. The agent is told to ask you to fill those in. It may type into a password field, and Noyce never shows or stores what it typed."}</li>
          <li>{"Act in another chat's browser pane, or in your own browser and its profile."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Limits and known gaps"}</h2>
        <ul>
          <li>{"Browser actions: http and https only, one waiting action per chat, and a 30-second wait. Offline, the agent gets Could not reach the browser because Noyce is offline. Start Noyce Desktop and retry."}</li>
          <li>{"Handoff proposals need the Noyce app running and wait 30 minutes for an answer. Offline, the agent is told Noyce is not running and to ask you to open the app. An allowed handoff retries for 10 minutes while the agent is busy, then leaves a notice on the chat."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Technical details"}</h2>
        <p>{"The server speaks JSON-RPC 2.0 over stdio, one message per line, and supports initialize, tools/list and tools/call. It reads the local Noyce database directly, so noyce_browser, noyce_propose_handoff, and noyce_worker create, run and cancel need the desktop app running (noyce_worker list and status can read the local database)."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/github-integration">GitHub integration</a> · <a href="/docs/browser-pane">Browser pane</a> · <a href="/docs/cli-reference">CLI reference</a> · <a href="/docs/remote-and-extensibility">Remote, MCP, plugins and bots</a> · <a href="/docs/agent-habits">Agent habits</a> · <a href="/docs/mcp-servers">MCP servers</a></p>
      </section>
    </DocPage>
  );
}
