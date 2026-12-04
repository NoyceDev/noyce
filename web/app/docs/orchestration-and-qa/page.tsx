import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/orchestration-and-qa",
  "Tasks, DAG Orchestration, Browser Design Mode & Device QA | Gnomcode",
  "Orchestrate parallel agent workers from GitHub, Linear and Jira tasks, run outside agents as workers, drive Gnomcode via scriptable CLI, inspect UI in embedded Browser Design Mode, and run Playwright, Android, iOS Simulator, and Desktop QA."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/orchestration-and-qa"
      title="Tasks, DAG Orchestration, Browser Design Mode & Device QA"
      answer="Gnomcode connects issue backlogs to parallel agent execution and multi-surface verification: browse GitHub, Linear and Jira tasks with worktree previews, run outside agents as workers from the lead chat, fan out DAG worker plans with quota stops and provenance, script workflows from the gnomcode CLI, inspect live UI in embedded Browser Design Mode, and run Playwright, Android ADB, macOS iOS Simulator, and window-scoped Desktop QA."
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
        <h2>Embedded Browser &amp; Remote Design Mode</h2>
        <p>Preview local dev servers inside an isolated Electron WebContentsView with Design Mode element inspection, or switch to host-owned Remote Design Mode from a paired browser with coordinate scaling and instant revoke stop.</p>
      </section>
      <section>
        <h2>Playwright, Android, iOS Simulator &amp; Desktop QA</h2>
        <p>Enable web and mobile-web Playwright presets to capture screenshots and checks. Discover Android emulators and USB devices via ADB for rotated taps, scoped logs, and UI trees. Drive macOS iOS Simulators directly on Mac or through a paired Mac host fallback on Windows and Linux. Authorize a single desktop window for Desktop QA with window identity checks and a one-click emergency stop.</p>
      </section>
    </DocPage>
  );
}
