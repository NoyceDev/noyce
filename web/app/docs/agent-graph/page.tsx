import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/agent-graph",
  "Agent Graph: See What Every Agent Did, Step by Step | Noyce",
  "See a chat as a graph: each agent session, handoff, turn, tool call, subagent and worker, with what needs you and what failed. Same after a restart."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/agent-graph"
      updated="2026-12-19"
      published="2026-12-05"
      title="Agent Graph: Big-Picture View of Every Agent"
      answer="The Agent graph shows a chat as big-picture cards from left to right: what started it, the chat, each agent session it ran in (with rolled-up turns, tool, skill and MCP counts, files changed, duration and cost), subagents, workers, permission requests and confirmed results. Clicking a session or subagent opens a side panel listing its turns and steps. Cards that need you or failed are marked in plain words, and the graph is built from the history Noyce stores, so it reads the same after a restart or a handoff."
    >
      <section>
        <h2>{"Open the graph"}</h2>
        <ul>
          <li>{"In a chat, open Overview and choose Agent graph. It opens in a pane beside the chat."}</li>
          <li>{"Or press Ctrl+Shift+P and type Agent graph. Agent graph shows the chat you are in; Agent graph: all active chats shows every chat that is working, waiting for you, or was used in the last 2 hours, with the plans and scheduled tasks behind them."}</li>
        </ul>
        <p>{"The graph opens at the card that needs you, or the latest error, or the newest work. Fit shows the whole graph and the percentage button returns to 100%."}</p>
      </section>
      <section>
        <h2>{"What the cards are"}</h2>
        <ul>
          <li>{"Task: what started the chat. Your first request, a scheduled task, a bot request from Slack, GitHub or Linear, a linked Jira issue, a worker's task or a plan step."}</li>
          <li>{"Chat: the conversation, with its folder. Open chat, Open changes and any pull request link are here."}</li>
          <li>{"Agent session: one agent and model the chat ran on, with rolled-up counts for turns, tool calls, skills, MCP calls, files changed, duration and cost (an estimate is shown as ~$1.20; no cost is shown when part of the session has no known rate). When a chat switches agents, for example from Claude Code to Codex, the sessions are joined by a petrol line that says when it switched and, when Noyce recorded one, why (limit reached)."}</li>
          <li>{"Permission request: the agent is waiting for your yes or no. Its line is dashed, and its details have Approve and Deny."}</li>
          <li>{"Subagent: a helper the agent started under a session. More than five subagents collapse into one node while failed or waiting ones stay visible."}</li>
          <li>{"Worker: a job this chat handed to another agent. Open its chat or its own graph from the card."}</li>
          <li>{"Result: confirmed pull requests and attached proof for the chat."}</li>
        </ul>
        <p>{"Needs you and Error are written on the card. A green pulsing dot means the agent is working on it now."}</p>
      </section>
      <section>
        <h2>{"Side panel for turns and details"}</h2>
        <p>{"Click a card, or move to it with the arrow keys and press Enter. Clicking an agent session or subagent opens a side panel listing its turns and tool, skill or MCP steps. Other cards show their status, timestamps, input or summary, and actions: Open chat, Approve or Deny, Open diff, Open pull request or Open its graph. Secrets in any text are replaced with <REDACTED> before they reach the graph."}</p>
        <p>{"Agents' logs keep what each tool call was asked to do, not its full result, so a tool step shows its input and the turn shows the agent's reply."}</p>
      </section>
      <section>
        <h2>{"Moving around"}</h2>
        <ul>
          <li>{"Drag the background to move. The mouse wheel zooms where the pointer is; a trackpad scrolls."}</li>
          <li>{"Arrow keys: Left goes to the card a card hangs under, Right to its first card, Up and Down to the nearest card in the same column. Enter shows details, Escape closes them, plus and minus zoom, 0 fits."}</li>
          <li>{"The small button on a card's right edge hides or shows what is under it."}</li>
          <li>{"When a session has more than five subagents, extra ones collapse into a single node; clicking it expands them."}</li>
        </ul>
        <p>{"On a phone, or in a narrow pane, the graph is an indented list with the same cards and statuses. Tap a row for its details."}</p>
      </section>
      <section>
        <h2>{"Which agents show their steps?"}</h2>
        <ul>
          <li>{"Claude Code: turns, tool calls, skills, MCP tools and subagents."}</li>
          <li>{"Codex: turns and tool calls."}</li>
          <li>{"Antigravity: turns and tool calls."}</li>
          <li>{"OpenCode: turns. Its log has no tool steps, and its session card says so."}</li>
          <li>{"Other terminal agents: the session only, with the note that the agent does not report its steps."}</li>
        </ul>
      </section>
      <section>
        <h2>{"If the graph does not load"}</h2>
        <p>{"The pane says what went wrong and tries again every few seconds. If it keeps failing, restart Noyce on your computer. If the website or phone cannot load it, update Noyce on your computer."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/model-switching">Model switching</a> · <a href="/docs/workers">Workers</a> · <a href="/docs/approve-from-phone">Approve from your phone</a> · <a href="/docs/export-chat">Export a chat</a></p>
      </section>
    </DocPage>
  );
}
