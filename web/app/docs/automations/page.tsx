import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/automations",
  "Automations: Scheduled Tasks, Bots and Runs | Noyce",
  "Run an agent prompt on a schedule without approving each run, let bots take requests you approve, and review every run's changes."
);

const howto = buildHowToJsonLd("Create a scheduled task", "Have an agent run a prompt you wrote on a schedule, on its own.", [
  { name: "Open Automations", text: "Select Automations in the sidebar, then Scheduled tasks, then New scheduled task." },
  { name: "Say what to do", text: "Type a Name, pick the Agent and write what the agent should do." },
  { name: "Choose where", text: "Type the Project folder, pick it from Your projects, or select Browse. To run on an SSH machine, pick it under Runs on." },
  { name: "Choose when", text: "Under When, pick Every, Every day or Every weekday. Next run shows when it first runs." },
  { name: "Check what it may do", text: "Under What it may do without asking, check the project's trust setting, then select Save task." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/automations"
      updated="2026-12-31"
      published="2026-12-05"
      title="Automations: Scheduled Tasks, Bots and Runs"
      answer="Automations lets agents work without you starting each chat. A scheduled task runs a prompt you wrote on a schedule, on its own, in its own worktree when the folder is a Git project. A bot takes requests from other people on Slack, GitHub or Linear, and you approve each one. Runs shows every result, so you can open the chat and merge or discard the changes."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"Where is it?"}</h2>
        <p>{"Select Automations in the sidebar. It has three tabs: Scheduled tasks, Bots and Runs. The Runs tab shows a count when a run needs you. Automations works in the desktop app and the local console, and needs Noyce running on your computer. Scheduled tasks run on this computer, in WSL (choose a project folder inside a WSL distro) or on an SSH machine from Settings, Machines. Bot runs start on this computer or in WSL."}</p>
      </section>
      <section>
        <h2>{"Scheduled tasks"}</h2>
        <p>{"A scheduled task is a prompt you write once. At each due time Noyce starts the agent in a new worktree (or in the folder itself when it is no Git project), sends the prompt and watches the run. You wrote it, so it runs without asking you first. Select New scheduled task, fill in the form, then select Save task. Save task says what is still missing while it cannot save. Edit opens the same form."}</p>
        <h3>{"What"}</h3>
        <ul>
          <li>{"Name: how the task shows in the list, in Runs and in notifications."}</li>
          <li>{"Agent: Claude Code, Codex, Antigravity, OpenCode, installed terminal agents (Aider, Goose, Cline, Gemini CLI), or saved CLI profiles."}</li>
          <li>{"What should the agent do?: the exact message the agent gets at each run."}</li>
        </ul>
        <h3>{"Where"}</h3>
        <ul>
          <li>{"Runs on: This computer, or one of your SSH machines. It shows once a machine is saved in Settings, Machines, and it is the same picker Tasks uses. A machine runs the task in the project folder set for it there, in its own worktree on that machine when that folder is a Git project, and offers the agents its last Test found plus saved CLI profiles."}</li>
          <li>{"Project folder: the folder the agent works in, on this computer or in WSL. In a Git project each run gets its own worktree, a separate copy, so your checkout is not touched. In any other folder, such as the Desktop, the agent works in the folder itself: its changes are there at once, with no copy to check first, and the form says so. Your projects lists the projects Noyce knows, and Browse opens a folder picker."}</li>
        </ul>
        <p>{"At each run on an SSH machine Noyce makes the same checks as a chat started there: the machine answers, the folder exists, the agent is installed and tmux is there. For agents with a command-line sign-in check (Claude Code and Codex), a clearly signed-out agent stops the run up front with the fix; for OpenCode, terminal agents and saved CLI profiles, Noyce starts the run and reports a sign-in failure from the agent's output. Every run is asked to write a short summary to .noyce/automation/REPORT.md where it works; the run finishes when that summary appears, and Runs shows it. For agents whose screen Noyce cannot read (OpenCode, terminal agents and saved CLI profiles), Noyce falls back to the agent exiting (exit code 0 completes, non-zero fails with the agent's last output) and the run's time limit. If the connection drops on an SSH machine, the agent keeps working in tmux and the run waits for it, within the time limit. A run there follows the trust Noyce keeps for that folder where supported, and never skips all permissions."}</p>
        <h3>{"When"}</h3>
        <ul>
          <li>{"Every: a number of minutes or hours, from 5 minutes to 7 days. The first run is one gap after you save."}</li>
          <li>{"Every day or Every weekday, at a time on this computer's clock, for example 09:00. Every weekday skips Saturday and Sunday."}</li>
          <li>{"When a pull request opens, When checks fail on a pull request, and When someone asks for your review: these start a run from GitHub. They need GitHub signed in (see Bots) and a project whose origin remote is on GitHub. Noyce checks GitHub every 2 minutes, and only new events start a run. Text from the pull request is passed to the agent as information, not as instructions."}</li>
          <li>{"Next run: when the task would first run if you saved it now."}</li>
        </ul>
        <h3>{"What it may do without asking"}</h3>
        <p>{"Nobody is watching a scheduled run, so Claude Code, Codex and Antigravity follow the project's trust setting, which the form shows: Ask, Trust edits or Trust fully. A project set to Skip all permissions runs scheduled tasks as at Trust fully. Change opens the project's trust setting, which applies to every chat and task in that folder. In a project set to Ask the run stops at the first permission question and waits for you, so choose Trust edits for projects with scheduled tasks. OpenCode, terminal agents and saved CLI profiles have no scoped permission options, so a run uses the agent's own permission defaults and Noyce never passes a bypass flag."}</p>
        <ul>
          <li>{"Ask me before each run: off by default. When on, each due run waits in Runs until you select Approve and start."}</li>
        </ul>
        <h3>{"More options"}</h3>
        <ul>
          <li>{"Time limit: from 15 minutes to 12 hours, 1 hour by default. A run still going at its limit is stopped, and Runs says so."}</li>
          <li>{"If Noyce was closed at the time: Run once when Noyce is back runs one catch-up run however many times were missed. Skip it waits for the next time."}</li>
          <li>{"A time that comes while the previous run is still going is skipped, and the task row says why."}</li>
        </ul>
        <h3>{"The task list"}</h3>
        <p>{"Each task shows its schedule in plain words, its next run and its last result. The switch turns the task on or off; an off task never runs. Run now starts a run at once (it says Running, view while one is going). Edit changes the task and Delete removes it after you confirm."}</p>
      </section>
      <section>
        <h2>{"When a run needs you"}</h2>
        <p>{"If the agent stops to ask something anyway (a permission question, a sign-in or a trust screen in its terminal), the run shows Needs you in Runs and in Activity, and Noyce sends one notification. Open chat goes to the agent's chat and terminal so you can answer. Noyce reads these questions from the terminal of Claude Code and Codex. For Antigravity it sees sign-in and trust screens only, so another question waits until the time limit. For OpenCode and terminal agents Noyce cannot read prompts from the screen; the run finishes when .noyce/automation/REPORT.md is written or the agent exits, or stops at the time limit."}</p>
        <p>{"If the agent reaches its usage limit, the run shows Needs you with Resume when it resets: once the limit resets, Noyce reopens the chat and sends one message asking the agent to continue. Only Claude Code and Codex runs can be resumed this way; for other agents, open the chat and continue after the reset."}</p>
      </section>
      <section>
        <h2>{"Runs"}</h2>
        <p>{"Saved CLI profiles run once with the task instructions on standard input. Their result appears in Runs, where you can review and merge or discard their worktree. Local profile runs have no interactive chat; profiles on SSH machines also have a terminal."}</p>
        <p>{"Runs lists every run from scheduled tasks and bots, newest first, with the ones that need you at the top. Each run says what started it, which agent ran, when it started and ended, and one of: Needs you, Starting, Running, Finished, Failed (with the reason and what to do), Stopping or Stopped."}</p>
        <ul>
          <li>{"Open chat: the run's chat and terminal."}</li>
          <li>{"Stop run: ends a run that is going."}</li>
          <li>{"Review changes: lists the files the run changed in its worktree. Merge into project brings them into your project folder, and Discard deletes them. Both ask you to confirm."}</li>
        </ul>
        <p>{"You can also ask "}<a href="/docs/jake">{"Jake"}</a>{": how did the nightly checks go? He reads the runs and their results. His good morning says which ran, failed, did not start or wait for you."}</p>
      </section>
      <section>
        <h2>{"Bots"}</h2>
        <p>{"A bot lets people ask an agent for work from Slack, GitHub or Linear. Requests come from other people, so you approve each one before it runs, and it then shows in Runs like any other run. Each bot has its own name, agent, model and fallbacks, people who can ask, instructions and memory. See "}<a href="/docs/bots">{"Bots"}</a>{" for setup."}</p>
      </section>
      <section>
        <h2>{"Spending limits"}</h2>
        <p>{"Spending limits live in Insights, under Limits. Warn me when a chat costs more than sends one notification and adds an item to Activity. Stop a chat when it costs more than ends the agent's turn, as the chat's Stop button does, and the chat shows Stopped: reached your limit with Resume and Raise limit. A chat's cost adds up all of its sessions, including earlier ones after a model switch. Limits work for Claude Code, Codex, Antigravity and OpenCode. Costs are estimates from each agent's token use and current prices, not your bill. Chats Noyce is not running, such as ones started in a terminal or IDE, are reported but cannot be stopped. Custom terminal agents report no usage, so limits do not apply to them."}</p>
      </section>
      <section>
        <h2>{"Scheduled messages in a chat"}</h2>
        <p>{"To send one message to an existing chat at a set time, use Send later in the message box instead. It waits at the end of the chat, with the time it goes out."}</p>
        <p>{"From a script, noyce schedule create --session ID --prompt TEXT --delay-seconds N does the same and prints the message ID. noyce schedule list --session ID shows a chat's messages, and noyce schedule cancel --id ID --yes cancels one."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/project-trust">Project trust</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/composer">The message box</a> · <a href="/docs/quota-and-cost">Quota and cost</a> · <a href="/docs/insights">Insights</a> · <a href="/docs/notifications">Notifications</a> · <a href="/docs/automate-multiple-agents">Run Claude Code and Codex sessions in parallel</a></p>
      </section>
    </DocPage>
  );
}
