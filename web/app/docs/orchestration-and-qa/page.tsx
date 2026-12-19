import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/orchestration-and-qa",
  "Multi-Agent Orchestration: Tasks, Workers and QA | Noyce",
  "Run parallel agent workers from GitHub, Linear and Jira tasks, add outside agents as workers, and drive Noyce from the CLI and the Browser pane."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/orchestration-and-qa"
      updated="2026-12-19"
      published="2026-12-02"
      title="Tasks, DAG Orchestration & Embedded Browser"
      answer="Noyce connects issue backlogs to parallel agent execution and browser verification: browse GitHub, Linear and Jira tasks with worktree previews, run outside agents as workers from the lead chat, fan out DAG worker plans with quota stops and provenance, script workflows from the noyce CLI, and check running apps in the embedded Browser pane."
    >
      <section>
        <h2>Tasks &amp; DAG Worker Orchestration</h2>
        <p>Pull paginated GitHub and Linear tasks with forged-link stripping, and work from Jira issues, then start isolated worktrees from a task preview. The lead chat can run outside agents, including a generic CLI agent, as workers, and proof attachments carry a review state. Draft multi-step DAG worker plans with dependency edges, run workers in parallel, stop automatically on quota limits, and inspect per-worker provenance.</p>
        <p>In a chat&apos;s Overview, select Workers to open the Workers pane, then select New plan. Describe the first worker&apos;s task, select Add another worker for each part of the job, and name the plan. From the second worker on, choose whether it starts Right away or After an earlier worker finishes. Run at once sets how many workers run together. Start plan saves the plan and starts it. With only one task, the same form starts a one-task worker instead; see the workers guide.</p>
        <p>Each worker runs in its own worktree and chat, with any agent a one-task worker can run: Claude Code, Codex, Antigravity, OpenCode or a custom CLI agent. It gets its task in .noyce/worker/TASK.md and writes its report to .noyce/worker/REPORT.md. When the lead chat runs on an SSH machine, the plan&apos;s workers run there too. Noyce marks a worker Done when it writes its report or its agent goes idle after its turn, and Failed when its agent exits with an error, with the reason. Waiting workers then start on their own, and a worker that waited for another gets that worker&apos;s report with its task. The plan shows how many workers are done, each worker&apos;s state (Working, Done, Waiting for an open slot or Waiting for earlier workers), and ends as Done or Some workers failed. Select a worker to open its chat. A worker that failed shows why and a Retry button: it starts again on a new branch, the first try&apos;s branch stays for review, and workers that waited for it wait again. When a usage or budget limit is reached, no new workers start until you press Resume. Cancel plan stops the plan&apos;s running workers. A plan that was saved but never started shows Run.</p>
      </section>
      <section>
        <h2>Scriptable CLI</h2>
        <p>Automate Noyce from scripts and CI using typed CLI verbs (noyce worktree, session, worker, schedule, target and browser) for worktrees, sessions, workers, schedules, and targets. Dry-run and confirmation gates protect destructive actions while returning structured JSON output.</p>
      </section>
      <section>
        <h2>Embedded Browser</h2>
        <p>On desktop, the Browser pane is a real Chromium view with a persistent profile, history, bookmarks, downloads, find, zoom and tabs. Agents share its tabs but cannot read passwords or cookies, and their actions are visible and can be stopped. Agents can also open pages, list tabs, read text and take screenshots through the noyce browser command and the MCP server.</p>
      </section>
      <section>
        <h2>Device QA</h2>
        <p>The Device pane shows an Android phone or emulator (over USB or Wi-Fi) or an iOS Simulator on a Mac beside the chat. Bind your app&apos;s package name or bundle ID, and the chat&apos;s agent can test it through the noyce_device tool: read the screen layout, tap, swipe and type, install and launch the bound app, and read logs and crashes. You see what the agent is doing in the pane and can stop it. See <a href="/docs/devices-and-targets">Test on devices</a>. Capturing or controlling another app&apos;s window is not available in this version, and real iPhones are not supported.</p>
      </section>
    </DocPage>
  );
}
