import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

const path = "/docs/paradev-alternative-windows";

export const metadata = pageMetadata(
  path,
  "Paradev (Superset) Alternative for Windows | Noyce",
  "Paradev, formerly Superset, lists Windows as not yet available. Noyce is an open-source app that runs Claude Code and Codex side by side on Windows.",
);

const rows: Array<[string, string, string]> = [
  ["Windows", "Its README says \"Windows: not yet available\".", "An installer for x64 and ARM64. Agents can also run inside WSL."],
  ["macOS and Linux", "A macOS app, and a Linux x64 AppImage marked experimental.", "A macOS disk image and a Linux .deb package."],
  ["Licence", "MIT.", "Apache-2.0."],
  ["Price", "A free plan. Pro is $20 per user per month on its pricing page.", "Free. There is no paid plan."],
  ["Phone", "iOS and Android apps. Its pricing page lists the mobile app and remote access from Pro upward.", "An Android app or a phone browser, included. It needs a Noyce account, and the desktop must be online."],
  ["Agents", "Claude Code, Codex, OpenCode, Gemini, Cursor Agent \"and any other CLI agent\".", "Claude Code, Codex and Antigravity in full. OpenCode with history and a launcher. Other CLIs as plain terminal agents."],
  ["Moving a task to another agent", "Its README describes Continue with another agent, which starts a different agent with the recent context.", "A briefing built on your machine. You start it, or Noyce suggests or makes the switch when a limit runs out."],
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="A Paradev alternative that runs on Windows"
      answer="Paradev, formerly called Superset, has no Windows desktop app yet: its README lists Windows as not yet available. Noyce is an open-source desktop app that runs Claude Code, Codex and Antigravity side by side on Windows, and on macOS and Linux. The facts about Paradev below were checked on 18 December 2026."
    >
      <section>
        <h2>Paradev and Noyce compared</h2>
        <table>
          <thead><tr><th></th><th>Paradev</th><th>Noyce</th></tr></thead>
          <tbody>
            {rows.map(([label, paradev, noyce]) => <tr key={label}><th>{label}</th><td>{paradev}</td><td>{noyce}</td></tr>)}
          </tbody>
        </table>
        <p>Checked on 18 December 2026 against the <a href="https://github.com/ParadevAI/Paradev">Paradev repository</a> and its <a href="https://paradev.com/pricing">pricing page</a>. Paradev&apos;s README also says it &quot;was previously named Superset&quot; and is unrelated to Apache Superset.</p>
      </section>

      <section>
        <h2>Run Noyce on Windows</h2>
        <ol>
          <li>Install the agents you use, such as Claude Code and Codex, and sign in to each. Noyce starts the official tools under your own accounts.</li>
          <li>Download the Windows installer from the <Link href="/downloads">downloads page</Link>. It is not code-signed, so Windows shows a warning. <a href="/docs/install-unsigned">Opening an unsigned build</a> explains what you will see.</li>
          <li>Open a project folder and start a chat. To keep agents out of each other&apos;s way, start each chat in its own Git worktree.</li>
          <li>If your project lives in WSL, pick its folder under the distro. Noyce reads the WSL distros that are running and starts the agent inside the distro.</li>
        </ol>
      </section>

      <section>
        <h2>Where Paradev is stronger</h2>
        <p>Paradev&apos;s README names many more agents than Noyce supports in full, among them Amp Code, Devin, Grok and Kiro. It has an iOS app, where Noyce has an Android app and the browser. Its pricing page lists Team and Enterprise plans, and Noyce has no team product.</p>
      </section>

      <section>
        <h2>Where Noyce is weaker</h2>
        <p>Noyce is newer, and its phone connection and handoff have had less real-world use. Hands-on testing of the desktop app on macOS and Linux has been limited. The desktop installers are not code-signed. OpenCode has history and usage from its logs but no limits, and any other agent runs without a structured chat, usage or limits. Testing on real phones and an independent security review of the phone connection are still open.</p>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/alternatives">All alternatives in one table</a> · <a href="/docs/getting-started">Getting started</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a></p>
      </section>
    </DocPage>
  );
}
