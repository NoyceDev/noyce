import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/orchestration-and-qa",
  "Tasks, DAG Orchestration & Embedded Browser | Gnomcode",
  "Orchestrate parallel agent workers from GitHub, Linear and Jira tasks, run outside agents as workers, and drive Gnomcode via the scriptable CLI and an embedded Browser pane."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/orchestration-and-qa"
      title="Tasks, DAG Orchestration & Embedded Browser"
      answer="Gnomcode connects issue backlogs to parallel agent execution and browser verification: browse GitHub, Linear and Jira tasks with worktree previews, run outside agents as workers from the lead chat, fan out DAG worker plans with quota stops and provenance, script workflows from the gnomcode CLI, and check running apps in the embedded Browser pane."
    >
      <section>
        <h2>Tasks &amp; DAG Worker Orchestration</h2>
        <p>Pull paginated GitHub and Linear tasks with forged-link stripping, and work from Jira issues, then start isolated worktrees from a task preview. The lead chat can run outside agents, including a generic CLI agent, as workers, and proof attachments carry a review state. Draft multi-step DAG worker plans with dependency edges, run workers in parallel, stop automatically on quota limits, and inspect per-worker provenance.</p>
      </section>
      <section>
        <h2>Scriptable CLI</h2>
        <p>Automate Gnomcode from scripts and CI using typed CLI verbs (gnomcode worktree, session, worker, schedule, target and browser) for worktrees, sessions, workers, schedules, and targets. Dry-run and confirmation gates protect destructive actions while returning structured JSON output.</p>
      </section>
      <section>
        <h2>Embedded Browser</h2>
        <p>On desktop, the Browser pane is a real Chromium view with a persistent profile, history, bookmarks, downloads, find, zoom and tabs. Agents share its tabs but cannot read passwords or cookies, and their actions are visible and can be stopped. Agents can also open pages, list tabs, read text and take screenshots through the gnomcode browser command and the MCP server.</p>
      </section>
      <section>
        <h2>Device QA</h2>
        <p>Device QA controls for Android, iOS Simulator and a single desktop window exist in the desktop app but are still being verified end to end, so treat them as experimental.</p>
      </section>
    </DocPage>
  );
}
