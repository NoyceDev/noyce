import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

const path = "/docs/vibe-kanban-alternative";

export const metadata = pageMetadata(
  path,
  "Vibe Kanban Alternative: Open Source and Local | Noyce",
  "Vibe Kanban's maker closed in April 2026 and the project stays open source. How it differs from Noyce, an open-source desktop app for parallel agents.",
);

const rows: Array<[string, string, string]> = [
  ["How you run it", "From a terminal with npx vibe-kanban, then in a browser.", "A desktop app for Windows, macOS and Linux."],
  ["Planning", "Its README describes planning work as kanban issues.", "No board of its own. Tasks lists GitHub issues, Linear and Jira."],
  ["Agents", "Its README says \"10+ coding agents\", among them Claude Code, Codex, Gemini CLI, GitHub Copilot, Amp, Cursor and OpenCode.", "Claude Code, Codex and Antigravity in full. OpenCode with history and a launcher. Other CLIs as plain terminal agents."],
  ["Phone", "Its README describes reaching the web page through a tunnel such as Cloudflare Tunnel or ngrok.", "An Android app or a phone browser over an end-to-end encrypted relay, included. It needs a Noyce account, and the desktop must be online."],
  ["Licence", "Apache-2.0.", "Apache-2.0."],
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-24"
      published="2026-12-18"
      title="A Vibe Kanban alternative that is open source and local"
      answer="Vibe Kanban still exists. Its maker, bloop, closed in April 2026 and said the project would live on as community-maintained open source. If you are looking for another open-source tool that runs Claude Code, Codex and other agents in parallel on your own machine, Noyce is a desktop app for Windows, macOS and Linux. The facts about Vibe Kanban below were checked on 18 December 2026."
    >
      <section>
        <h2>What happened to Vibe Kanban</h2>
        <p>On 10 April 2026 the <a href="https://vibekanban.com/blog/shutdown">Vibe Kanban blog</a> announced the end of bloop, the company behind it. The post says remote services would stay available for 30 days, after which Vibe Kanban would move to a fully local design, and that local workspaces keep working. It also says: &quot;The Vibe Kanban project will live on, open source and community maintained.&quot;</p>
        <p>The <a href="https://github.com/BloopAI/vibe-kanban">repository</a> is still public and not archived. Its README says &quot;Vibe Kanban is sunsetting&quot; and links to that post, and the latest commit on the day of checking was dated 5 December 2026.</p>
      </section>

      <section>
        <h2>Vibe Kanban and Noyce compared</h2>
        <table>
          <thead><tr><th></th><th>Vibe Kanban</th><th>Noyce</th></tr></thead>
          <tbody>
            {rows.map(([label, vibe, noyce]) => <tr key={label}><th>{label}</th><td>{vibe}</td><td>{noyce}</td></tr>)}
          </tbody>
        </table>
        <p>Checked on 18 December 2026 against the Vibe Kanban repository and blog post linked above.</p>
      </section>

      <section>
        <h2>What Noyce does differently</h2>
        <ul>
          <li>It shows each agent&apos;s remaining usage limit and can hand a task to another agent with a brief of the work when one runs out. The receiving agent spends its own tokens.</li>
          <li>It reads the history Claude Code, Codex and Antigravity keep on your machine, so chats started outside Noyce are searchable too.</li>
          <li>A phone reaches the desktop through an encrypted relay once both are signed in to a Noyce account, with no tunnel to set up.</li>
        </ul>
      </section>

      <section>
        <h2>Where Vibe Kanban is stronger</h2>
        <p>Its README describes a kanban board for planning, and Noyce has none. It lists more agents than Noyce supports in full. It starts from one npx command.</p>
      </section>

      <section>
        <h2>Where Noyce is weaker</h2>
        <p>Noyce is newer, and its phone connection and handoff have had less real-world use. Hands-on testing of the desktop app on macOS and Linux has been limited. The desktop installers are not code-signed, so Windows and macOS show a warning when you open it. Testing on real phones and an independent security review of the phone connection are still open.</p>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/alternatives">All alternatives in one table</a> · <a href="/docs/tasks">Tasks</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/remote-access">Remote access</a> · <a href="/docs/install-unsigned">Opening an unsigned build</a></p>
      </section>
    </DocPage>
  );
}
