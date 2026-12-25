import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/workers",
  "Run Agent Workers from a Lead Chat | Noyce",
  "Hand parts of a job to Claude Code, Codex or Antigravity workers in their own worktrees, one task at a time or as a plan, from the Workers pane."
);

const howto = buildHowToJsonLd("Start a worker from a lead chat", "Hand a task to another agent that works on its own branch, then check, open a pull request and merge.", [
  { name: "Open the Workers pane", text: "Open a chat whose folder is a Git repository, open Overview and select Workers." },
  { name: "Describe the task", text: "Select New plan, type the task, pick an Agent and select Start worker." },
  { name: "Watch it", text: "The worker card shows its state, branch, worktree, limit use and last output line." },
  { name: "Finish it", text: "When it finishes, Noyce runs the project checks. Then select Open PR and Merge, or turn on Open and merge pull requests automatically." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/workers"
      updated="2026-12-18"
      published="2026-12-05"
      title="Run Agent Workers from a Lead Chat"
      answer="A worker is a second agent that a lead chat starts on its own branch and Git worktree, so it cannot touch your checkout. Select Workers in the chat's Overview to open the Workers pane: it says what workers are in one sentence, has one main button, New plan, and lists every worker with its status. Select a worker to open its chat. One task starts a one-task worker; two or more make a plan. When a one-task worker finishes, Noyce runs your project checks, then can open a pull request and merge it."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I start a worker?"}</h2>
        <ol>
          <li>{"Open a chat whose folder is a Git repository. This chat becomes the lead chat."}</li>
          <li>{"Open Overview and select Workers. The row shows Running 2, 3 of 5 done or None yet, and its arrow means it opens a pane."}</li>
          <li>{"Select New plan. Under Agent, pick the agent: Claude Code, Codex, Antigravity, OpenCode or one of your custom CLI agents. Each entry shows how much of its tightest limit is used, for example Codex (42% used). Agents that are not installed are marked (not installed) and cannot be picked."}</li>
          <li>{"A custom CLI agent cannot say when its turn ends, so Noyce sees it finish only when it writes .noyce/worker/REPORT.md or exits. The form says so when you pick one. If it does neither, a one-task worker shows as Stalled and a plan keeps waiting for it."}</li>
          <li>{"Under Task, describe the work in up to 4,000 characters. Keep it to one task: Add another worker turns the form into a plan."}</li>
          <li>{"Select Start worker. The message Worker started in its own worktree. confirms it."}</li>
        </ol>
        <p>{"Noyce writes the task to .noyce/worker/TASK.md inside the worker's worktree and asks the agent to write its final report to .noyce/worker/REPORT.md. The task tells the agent not to push, open pull requests or merge: Noyce does those steps."}</p>
      </section>
      <section>
        <h2>{"What does a worker card show?"}</h2>
        <ul>
          <li>{"State: Starting, Running, Stalled, Finished, Failed or Stopped, and the time since it started."}</li>
          <li>{"Branch, Worktree and Limit (percent used of the provider's tightest limit)."}</li>
          <li>{"The last line the agent printed, and its Final report when it is done."}</li>
          <li>{"Select the card's top line to open the worker's chat. Buttons: Stop while it runs, and Retry for a failed, stopped or stalled worker. Retry starts a fresh worker on the same task."}</li>
        </ul>
        <p>{"A worker's own chat shows a Worker of banner with the lead chat's title and an Open lead chat button."}</p>
      </section>
      <section>
        <h2>{"What happens after a worker finishes?"}</h2>
        <p>{"The card lists three steps under After it finished: Project checks, Pull request and Merge, each Waiting, Running, Done, Failed or Skipped."}</p>
        <ol>
          <li>{"Project checks run on their own in the worker's worktree. Select Run checks to run them again."}</li>
          <li>{"When the checks pass or are skipped, select Open PR. Noyce pushes the branch and opens the pull request, then shows View PR."}</li>
          <li>{"When the pull request is open, select Merge."}</li>
        </ol>
        <p>{"Turn on Open and merge pull requests automatically, at the bottom of the Workers pane, to let Noyce open the pull request and merge each finished worker of this lead chat as soon as its checks pass or are skipped."}</p>
      </section>
      <section>
        <h2>{"Worker settings"}</h2>
        <p>{"Open Settings > Agents and scroll to Workers. These settings are on the desktop app and the local console only."}</p>
        <ul>
          <li>{"Stop starting workers at: a worker is refused when its provider has used this much of its tightest limit. The default is 90 percent, from 1 to 100. Each agent below it can have its own value; leave it empty to use the default."}</li>
          <li>{"Call a worker stalled after: a running agent that prints nothing for this many minutes is marked Stalled. The default is 10 minutes, from 1 to 1440."}</li>
          <li>{"Project check command: run in each finished worker's worktree before a pull request, up to 500 characters. Leave it empty and Noyce runs npm test when package.json has a test script, or cargo test when there is a Cargo.toml."}</li>
        </ul>
        <p>{"Select Save worker settings. Saved. confirms the change."}</p>
      </section>
      <section>
        <h2>{"Why was my worker not started?"}</h2>
        <ul>
          <li>{"Not started: over the stop threshold. The provider is past your stop percentage. Noyce lists other agents that still have room as Use buttons, or you can raise the threshold in Settings."}</li>
          <li>{"The lead chat has no folder, so there is no repository to branch from. Open a chat in a Git repository and try again."}</li>
          <li>{"The task is longer than 4000 characters. Put the detail in a file in the repository and point the worker at it."}</li>
          <li>{"Claude is not signed in on this computer. Run claude once in a terminal to sign in, then select Retry."}</li>
          <li>{"The task could not be handed to the agent. Open the worker's chat to finish its setup, such as a sign-in or trust prompt, then select Retry."}</li>
          <li>{"Noyce restarted before the task reached the agent. When the agent is still open, Noyce finishes handing over the task on its own: it presses Enter if the task is still in the input box and sends it again only when nothing shows it arrived. If the agent has closed, the worker fails with this reason; select Retry to start it again."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Why did a step fail?"}</h2>
        <ul>
          <li>{"No checks were run: no check command is set and none could be detected in this repository. Set a Project check command in Settings."}</li>
          <li>{"The worker made no changes, so there is nothing to open a pull request for. Retry with a clearer task, or discard it."}</li>
          <li>{"The branch could not be pushed. Fix the remote or your Git sign-in, then select Open PR again."}</li>
          <li>{"The agent exited with code N before it finished. Open the worker's chat to read what it printed, fix the cause, then Retry."}</li>
        </ul>
      </section>
      <section>
        <h2>{"One-task workers and plans"}</h2>
        <p>{"Both live in the Workers pane. A one-task worker starts right away, and when it finishes Noyce runs your checks and can open and merge a pull request. A plan splits a job into several workers that start in order, a few at a time; a worker can wait for an earlier one and gets its report. Plan workers start exactly like one-task workers: the same agents, the same task and report files, your project trust setting, and on the lead chat's SSH machine when the lead chat runs on one. Plans list their workers as Working, Done, Waiting for an open slot or Waiting for earlier workers. When a worker of a plan finishes, Noyce runs your checks for it too, and you open its pull request and merge it from the plan. The switch for automatic merging covers both kinds. A plan can have a spending limit: you are told at 80 percent, at the limit nothing new starts and workers at work go on, and a cost an agent does not report is shown as not reported. The orchestration guide covers plans."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/orchestration-and-qa">Orchestration and QA</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/pull-requests">Pull requests</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="/docs/agent-graph">Agent graph</a> · <a href="/docs/automate-multiple-agents">Run Claude Code and Codex sessions in parallel</a></p>
      </section>
    </DocPage>
  );
}
