import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/agentic-development-environment";

export const metadata = pageMetadata(
  path,
  "What Is an Agentic Development Environment? | Noyce",
  "An agentic development environment is an app built around running AI coding agents. A plain definition, other names for it, and open-source examples.",
);

const faq = [
  {
    question: "Where does the term come from?",
    answer: "Warp used it on 24 June 2025, when it launched Warp 2.0 under that name. It is often shortened to ADE. The term is recent and its edges are loose: Augment Code's guide gives Warp, its own Intent and Google Antigravity as examples, while the awesome-agent-orchestrators list uses the same phrase for Emdash and Orca.",
  },
  {
    question: "What other names are used for it?",
    answer: "Several. The awesome-agent-orchestrators list files these tools under Parallel Coding Agents. Addy Osmani, writing on O'Reilly Radar in February 2026, calls them agent orchestration platforms. T3 Code describes itself as a control plane for coding agents. They describe much the same thing: one place to run, watch and review several agents.",
  },
  {
    question: "How is it different from an IDE or a CLI agent?",
    answer: "A CLI agent such as Claude Code or Codex does the coding in one terminal session. An IDE with an assistant keeps you in the editor and adds an agent to it. An agentic development environment sits above the agents: it starts them, keeps them apart, usually with one Git worktree per task, shows what each one changed, and lets you approve, review and merge. The agents and their providers still do the coding.",
  },
  {
    question: "Where does Noyce fit?",
    answer: "Noyce, the open-source Agentic Development Environment, is an Apache-2.0 desktop app for Windows, macOS and Linux. It runs Claude Code, Codex and Antigravity in full and other command-line agents as plain terminals, and can give each chat its own Git worktree. It puts weight on two things: showing each agent's usage limits, and moving a task to another agent with a brief of the work when a limit runs out. A phone or browser signed in to the same Noyce account can reach the desktop while it is online. It is newer than most tools in the table and has had less real-world use.",
  },
  {
    question: "What should I check before picking one?",
    answer: "Which systems it runs on, which agents it supports in full and which as a plain terminal, whether a phone can reach it and on what plan, whether it sends telemetry, and what happens when an agent runs out of usage. Then run one real task in two of them.",
  },
];

const tools: Array<{ name: string; href: string; licence: string; line: string }> = [
  { name: "Noyce", href: "https://github.com/NoyceDev/noyce", licence: "Apache-2.0", line: "A desktop app for Windows, macOS and Linux that shows each agent's limits and can hand a task to another agent with a brief of the work when one runs out." },
  { name: "Paseo", href: "https://github.com/getpaseo/paseo", licence: "Apache-2.0, according to its README", line: "Calls itself \"an open source agentic development environment for desktop, mobile, web, and CLI\"." },
  { name: "Orca", href: "https://github.com/stablyai/orca", licence: "MIT", line: "A desktop app for macOS, Windows and Linux with iOS and Android apps. \"Works with any CLI agent\", its README says." },
  { name: "Emdash Classic", href: "https://github.com/generalaction/emdash", licence: "Apache-2.0", line: "In its README's words, \"the open-source desktop app for running coding agents in parallel\", for macOS, Windows and Linux." },
  { name: "Paradev", href: "https://github.com/ParadevAI/Paradev", licence: "MIT", line: "Formerly Superset. Runs on macOS, with a Linux AppImage marked experimental. Its README lists Windows as not yet available." },
  { name: "T3 Code", href: "https://github.com/pingdotgg/t3code", licence: "MIT", line: "\"The open-source control plane for coding agents\", with desktop, web and mobile apps." },
  { name: "Vibe Kanban", href: "https://github.com/BloopAI/vibe-kanban", licence: "Apache-2.0", line: "Its maker closed in April 2026 and said the project would live on as community-maintained open source. Started with npx and used in a browser." },
  { name: "cmux", href: "https://github.com/manaflow-ai/cmux", licence: "GPL-3.0-or-later. Its server software is under the Business Source License 1.1.", line: "A macOS terminal for coding agents rather than a desktop app. It is here because people compare it with the others." },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-24"
      published="2026-12-18"
      title="What is an agentic development environment?"
      answer="An agentic development environment is an app built around running AI coding agents, usually several at once: you give each agent a task and its own copy of the code, then review and merge what it changed. An IDE is built around a person editing files. Here the editor is one pane among chats, diffs, terminals and usage limits."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(faq)).replace(/</g, "\\u003c") }} />

      {faq.slice(0, 3).map((item) => (
        <section key={item.question}>
          <h2>{item.question}</h2>
          <p>{item.answer}</p>
        </section>
      ))}

      <section>
        <h2>Open-source agentic development environments</h2>
        <table>
          <thead><tr><th>Tool</th><th>Licence</th><th>In one line</th></tr></thead>
          <tbody>
            {tools.map((tool) => <tr key={tool.name}><td><a href={tool.href}>{tool.name}</a></td><td>{tool.licence}</td><td>{tool.line}</td></tr>)}
          </tbody>
        </table>
        <p>Checked on 18 December 2026 against each project&apos;s repository. This is not a complete list. The category also has tools that are not open source, which this table leaves out. For platforms, phone access and handoff, see <a href="/docs/alternatives">the alternatives table</a>.</p>
      </section>

      {faq.slice(3).map((item) => (
        <section key={item.question}>
          <h2>{item.question}</h2>
          <p>{item.answer}</p>
        </section>
      ))}

      <section>
        <h2>Sources</h2>
        <ul>
          <li><a href="https://www.warp.dev/blog/reimagining-coding-agentic-development-environment">Warp, launch of Warp 2.0</a>, 24 June 2025</li>
          <li><a href="https://augmentcode.com/guides/what-is-an-agentic-development-environment">Augment Code, What is an agentic development environment</a></li>
          <li><a href="https://github.com/andyrewlee/awesome-agent-orchestrators">awesome-agent-orchestrators</a>, a list of open source and source available tools</li>
          <li><a href="https://www.oreilly.com/radar/conductors-to-orchestrators-the-future-of-agentic-coding/">Addy Osmani on O&apos;Reilly Radar, Conductors to Orchestrators</a>, 13 February 2026</li>
        </ul>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/alternatives">Alternatives in one table</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/getting-started">Getting started</a></p>
      </section>
    </DocPage>
  );
}
