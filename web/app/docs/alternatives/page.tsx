import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

const path = "/docs/alternatives";

export const metadata = pageMetadata(
  path,
  "Alternatives to Conductor, Paradev, cmux and More | Noyce",
  "One table of tools that run AI coding agents in parallel: platforms, licence, phone access and agent handoff for Noyce, Paradev, cmux and others.",
);

const tools: Array<{ name: string; href: string; platforms: string; phone: string; handoff: string }> = [
  {
    name: "Noyce",
    href: "https://github.com/NoyceDev/noyce",
    platforms: "Windows, macOS and Linux. Apache-2.0.",
    phone: "Android app or a phone browser, included. It needs a Noyce account, and the desktop must be online. You can also text Jake, its assistant, through your own Slack or Discord bot.",
    handoff: "A brief built on your machine; a short chat goes over whole. You start it, or Noyce suggests or makes the switch when a limit runs out.",
  },
  {
    name: "Paradev (formerly Superset)",
    href: "https://github.com/ParadevAI/Paradev",
    platforms: "macOS, and a Linux AppImage marked experimental. Its README says \"Windows: not yet available\". MIT.",
    phone: "iOS and Android apps. Its README says the mobile app needs Paradev Pro.",
    handoff: "Its README describes Continue with another agent, which starts a different agent with the recent context.",
  },
  {
    name: "cmux",
    href: "https://github.com/manaflow-ai/cmux",
    platforms: "Its README says \"macOS only, for now\". GPL-3.0-or-later. Its server software is under the Business Source License 1.1.",
    phone: "An iOS app in beta, included with cmux Pro.",
    handoff: "Its README does not document one.",
  },
  {
    name: "Conductor",
    href: "https://www.conductor.build/",
    platforms: "macOS. Its installation page says it is \"not available for Windows or Linux yet\". Its docs do not state a licence.",
    phone: "The docs pages checked do not document one.",
    handoff: "Its docs do not document one.",
  },
  {
    name: "Vibe Kanban",
    href: "https://github.com/BloopAI/vibe-kanban",
    platforms: "Started with npx and used in a browser. Apache-2.0.",
    phone: "Its README does not document a phone app. It describes reaching the web page through a tunnel.",
    handoff: "Its README says \"Switch between 10+ coding agents\" and does not describe carrying a task's context to another agent.",
  },
  {
    name: "Orca",
    href: "https://github.com/stablyai/orca",
    platforms: "macOS, Windows and Linux. MIT.",
    phone: "iOS and Android apps. Its docs also describe bots you can ask from Slack, Discord or Telegram.",
    handoff: "Its docs describe Hand off to agent, which gives a chat's work to another agent, and a coordinator agent that gives parts of a task to workers.",
  },
  {
    name: "T3 Code",
    href: "https://github.com/pingdotgg/t3code",
    platforms: "macOS, Windows, Linux and the web. MIT.",
    phone: "iOS and Android apps.",
    handoff: "Its README says \"Let Claude hand a task to Codex\".",
  },
  {
    name: "Paseo",
    href: "https://github.com/getpaseo/paseo",
    platforms: "Desktop, web and CLI. Apache-2.0 according to its README.",
    phone: "iOS and Android apps.",
    handoff: "Its README lists a /paseo-handoff skill to \"hand off work between agents\".",
  },
  {
    name: "Emdash Classic",
    href: "https://github.com/generalaction/emdash",
    platforms: "macOS, Windows and Linux. Apache-2.0.",
    phone: "Its README does not document phone access.",
    handoff: "Its README does not document one.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-26"
      published="2026-12-18"
      title="Alternatives to Conductor, Paradev, cmux and Vibe Kanban"
      answer="These are the tools people compare when they want to run several AI coding agents side by side. The table says where each one runs, its licence, how a phone reaches it and what it documents about handing a task from one agent to another. Every fact was checked on the project's own site or repository on 18 December 2026, and Orca's again on 26 December."
    >
      <section>
        <h2>The tools side by side</h2>
        <p>Every tool here runs agents from more than one vendor, such as Claude Code and Codex. Each name links to the project.</p>
        <table>
          <thead>
            <tr><th>Tool</th><th>Platforms and licence</th><th>Phone access</th><th>Handing a task to another agent</th></tr>
          </thead>
          <tbody>
            {tools.map((tool) => (
              <tr key={tool.name}><td><a href={tool.href}>{tool.name}</a></td><td>{tool.platforms}</td><td>{tool.phone}</td><td>{tool.handoff}</td></tr>
            ))}
          </tbody>
        </table>
        <p>Checked on 18 December 2026, and Orca on 26 December. &quot;Does not document&quot; means the README or docs page linked here does not describe it on that date. The project may still have it, and all of these change often, so check the project before you rely on a row.</p>
      </section>

      <section>
        <h2>How to choose</h2>
        <ul>
          <li>On a Mac, all of them are options. Conductor and cmux are Mac apps and list no Windows or Linux version.</li>
          <li>On Windows, Noyce, Orca, T3 Code and Emdash Classic each list a Windows desktop app.</li>
          <li>If you want a terminal rather than a larger app, cmux is the one built as a terminal.</li>
          <li>If you want a planning board, Vibe Kanban&apos;s README describes planning work as kanban issues. Noyce has no board of its own.</li>
          <li>If running out of usage in one agent is your main problem, compare what each tool documents in the last column, then test the handoff on a real task.</li>
        </ul>
      </section>

      <section>
        <h2>Where Noyce is weaker</h2>
        <p>Noyce is newer than most of these, and its phone connection and handoff have had less real-world use. Hands-on testing of the desktop app on macOS and Linux has been limited. The desktop installers are not code-signed, so Windows and macOS show a warning when you open it. OpenCode has history and usage from its logs but no limits, and any other agent runs as a plain terminal agent, without a structured chat, usage or limits. There is an Android app but no iOS app, so an iPhone uses the browser.</p>
      </section>

      <section>
        <h2>Closer comparisons</h2>
        <p><a href="/docs/paradev-alternative-windows">Paradev alternative for Windows</a> · <a href="/docs/cmux-alternative-windows-linux">cmux alternative for Windows and Linux</a> · <a href="/docs/conductor-alternative-windows-linux">Conductor alternative for Windows and Linux</a> · <a href="/docs/vibe-kanban-alternative">Vibe Kanban alternative</a></p>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/agentic-development-environment">What is an agentic development environment?</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/install-unsigned">Opening an unsigned build</a></p>
      </section>
    </DocPage>
  );
}
