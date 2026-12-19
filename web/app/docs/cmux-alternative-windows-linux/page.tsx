import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

const path = "/docs/cmux-alternative-windows-linux";

export const metadata = pageMetadata(
  path,
  "cmux Alternative for Windows and Linux | Noyce",
  "cmux is a terminal for AI coding agents, macOS only for now. On Windows and Linux, Noyce runs the same agents in a desktop app. How the two differ.",
);

const rows: Array<[string, string, string]> = [
  ["What it is", "In its README's words, \"A Ghostty-based macOS terminal with vertical tabs and notifications for AI coding agents\".", "A desktop app with chats, an editor, diff review, a Git pane, terminals and a browser pane."],
  ["Platforms", "Its README says \"macOS only, for now\".", "Windows, macOS and Linux."],
  ["Licence", "GPL-3.0-or-later. Its server software is under the Business Source License 1.1.", "Apache-2.0."],
  ["Agents", "Its README says \"any agent that runs in a terminal works out of the box\".", "Claude Code, Codex and Antigravity in full. OpenCode with history and a launcher. Other CLIs as plain terminal agents."],
  ["Phone", "An iOS app in beta. Its README says early access is included with cmux Pro.", "An Android app or a phone browser, included. It needs a Noyce account, and the desktop must be online."],
  ["Price", "A free plan for the local terminal. Paid plans on its pricing page add cloud machines and the iOS app.", "Free. There is no paid plan."],
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="A cmux alternative for Windows and Linux"
      answer="cmux is a terminal for AI coding agents that runs on macOS, and its README says it is macOS only for now. On Windows and Linux, Noyce runs the same agents, but it is a different kind of tool: a larger desktop app built around chats, worktrees and diff review, not a terminal. The facts about cmux below were checked on 18 December 2026."
    >
      <section>
        <h2>They are not the same kind of tool</h2>
        <p>cmux is a terminal. You run each agent&apos;s own command in a tab, and cmux adds vertical tabs and notifications around it. Its README says it uses libghostty to draw the terminal and is not a fork of Ghostty.</p>
        <p>Noyce is a desktop app. It starts the agents for you and shows each one as a chat with its reasoning and tool steps, next to an editor, a diff view with line comments, a Git pane and usage limits. Each chat also has the agent&apos;s own terminal and a plain shell, but the terminal is one pane, not the whole product. If what you want is a fast terminal with good tabs, Noyce is more than you asked for.</p>
      </section>

      <section>
        <h2>cmux and Noyce compared</h2>
        <table>
          <thead><tr><th></th><th>cmux</th><th>Noyce</th></tr></thead>
          <tbody>
            {rows.map(([label, cmux, noyce]) => <tr key={label}><th>{label}</th><td>{cmux}</td><td>{noyce}</td></tr>)}
          </tbody>
        </table>
        <p>Checked on 18 December 2026 against the <a href="https://github.com/manaflow-ai/cmux">cmux repository</a> and its <a href="https://cmux.com/pricing">pricing page</a>.</p>
      </section>

      <section>
        <h2>What Noyce gives you on Windows and Linux</h2>
        <ul>
          <li>Several agents at once, each able to run in its own Git worktree and branch, so they do not edit the same files.</li>
          <li>A notification when an agent finishes or needs your approval, on the desktop and on your phone.</li>
          <li>On Windows, agents running inside WSL. On any system, chats on another machine you reach over SSH, kept running in tmux.</li>
          <li>Each agent&apos;s remaining limit in the status bar, and a handoff to another agent when one runs out.</li>
        </ul>
      </section>

      <section>
        <h2>Where cmux is stronger</h2>
        <p>cmux is a native macOS terminal, and Noyce is an Electron app. Any terminal agent works in cmux as it is, while Noyce supports three agents in full and runs the rest without a structured chat. cmux has an iOS app in beta; Noyce has an Android app and the browser.</p>
      </section>

      <section>
        <h2>Where Noyce is weaker</h2>
        <p>Noyce is newer, and its phone connection and handoff have had less real-world use. Hands-on testing of the desktop app on macOS and Linux has been limited. The desktop installers are not code-signed, so Windows and macOS show a warning when you open it. Testing on real phones and an independent security review of the phone connection are still open.</p>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/alternatives">All alternatives in one table</a> · <a href="/docs/terminals">Terminals</a> · <a href="/docs/remote-ssh">Agents on a remote machine over SSH</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/notifications">Notifications</a> · <a href="/docs/install-unsigned">Opening an unsigned build</a></p>
      </section>
    </DocPage>
  );
}
