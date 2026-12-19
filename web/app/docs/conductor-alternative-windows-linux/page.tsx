import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

const path = "/docs/conductor-alternative-windows-linux";

export const metadata = pageMetadata(
  path,
  "Conductor Alternative for Windows and Linux | Noyce",
  "Conductor runs parallel coding agents on a Mac and is not available for Windows or Linux yet. Noyce is an open-source app for all three systems.",
);

const rows: Array<[string, string, string]> = [
  ["Platforms", "macOS. Its installation page says it is \"not available for Windows or Linux yet\".", "Windows, macOS and Linux."],
  ["Agents", "Claude Code, Codex, Cursor, OpenCode, Muse Code and Antigravity.", "Claude Code, Codex and Antigravity in full. OpenCode with history and a launcher. Other CLIs as plain terminal agents."],
  ["Workspaces", "\"Each task gets its own workspace, branch, files, terminal, diff, and review path.\"", "A chat can run in its own Git worktree and branch, with a setup recipe and its own range of dev ports."],
  ["Licence", "Its docs do not state one.", "Apache-2.0, with the source on GitHub."],
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="A Conductor alternative for Windows and Linux"
      answer="Conductor runs coding agents in parallel on a Mac, and its installation page says it is not available for Windows or Linux yet. Noyce is an open-source desktop app for Windows, Linux and macOS that runs Claude Code, Codex and Antigravity side by side, each able to run in its own Git worktree. The facts about Conductor below were checked on 18 December 2026."
    >
      <section>
        <h2>What changed at Conductor</h2>
        <p>Conductor&apos;s <a href="https://www.conductor.build/announcement">announcement</a> says &quot;Conductor is joining Meta&quot; and that its hosted service, Conductor Cloud, will close &quot;over the next few weeks&quot;. It also says: &quot;Plans have changed! We&apos;ll still be developing Conductor.&quot; The page carries no date.</p>
      </section>

      <section>
        <h2>Conductor and Noyce compared</h2>
        <table>
          <thead><tr><th></th><th>Conductor</th><th>Noyce</th></tr></thead>
          <tbody>
            {rows.map(([label, conductor, noyce]) => <tr key={label}><th>{label}</th><td>{conductor}</td><td>{noyce}</td></tr>)}
          </tbody>
        </table>
        <p>Checked on 18 December 2026 against Conductor&apos;s <a href="https://www.conductor.build/docs/installation">installation page</a> and <a href="https://www.conductor.build/docs/">docs</a>.</p>
      </section>

      <section>
        <h2>Moving from Conductor</h2>
        <ol>
          <li>On the new machine, install the same agent tools you used in Conductor and sign in to each. Noyce starts the official Claude Code, Codex and Antigravity tools under your own accounts.</li>
          <li>Clone your repository and open the folder in Noyce. Branches you pushed from Conductor are ordinary Git branches, so check them out as usual.</li>
          <li>For each task, start a chat in its own worktree. Noyce creates the worktree and branch, and can run a setup recipe after asking you.</li>
          <li>Review the diff, leave line comments for the agent, then open a pull request or merge the worktree from the chat.</li>
        </ol>
        <p>Noyce reads the session history that Claude Code and Codex keep in their own local folders, including chats started outside Noyce. On a Mac where those tools saved sessions, they appear in the session list and in search, read-only until you choose Continue here. There is no importer for Conductor workspaces or settings, and agent history does not move between computers by itself.</p>
      </section>

      <section>
        <h2>Where Conductor is stronger</h2>
        <p>Conductor lists Cursor and Muse Code among its agents, which Noyce does not support in full. Its docs also list OpenCode, which Noyce supports through a log adapter and launcher rather than first-class. Noyce is also the newer of the two. If you work only on a Mac and Conductor covers your agents, nothing on this page is a reason to move.</p>
      </section>

      <section>
        <h2>Where Noyce is weaker</h2>
        <p>Noyce&apos;s phone connection and handoff have had less real-world use. Hands-on testing of the desktop app on macOS and Linux has been limited. The desktop installers are not code-signed, so Windows and macOS show a warning when you open it. OpenCode has history and usage from its logs but no limits, and any other agent runs without a structured chat, usage or limits.</p>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/alternatives">All alternatives in one table</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/pull-requests">Pull requests</a> · <a href="/docs/search-ai-coding-history">Search your chats</a> · <a href="/docs/getting-started">Getting started</a> · <a href="/docs/install-unsigned">Opening an unsigned build</a></p>
      </section>
    </DocPage>
  );
}
