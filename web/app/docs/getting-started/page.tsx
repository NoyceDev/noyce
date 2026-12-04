import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";
const howTo = buildHowToJsonLd("How to install Noyce", "Install Noyce for Claude Code, Codex and Antigravity on Windows, macOS or Linux.", [
  { name: "Install Noyce", text: "On Windows run irm https://noyce.dev/downloads/install.ps1 | iex in PowerShell. On macOS or Linux run curl -fsSL https://noyce.dev/downloads/install.sh | bash. With Node.js on any platform run npm install -g @noycedev/cli." },
  { name: "Install an agent CLI", text: "Install and sign in to Claude Code, OpenAI Codex or Antigravity with its official CLI." },
  { name: "Open the app", text: "Run noyce console, choose a workspace folder and an installed agent, then launch." },
  { name: "Check the setup", text: "Run noyce doctor if an agent does not appear." },
]);
import { CopyCommand } from "../../components/CopyCommand";
export const metadata = pageMetadata("/docs/getting-started", "Getting Started with Noyce | Noyce", "Install Noyce, launch your first official agent CLI and find its conversation, terminal, usage and quota in one workspace.");
export default function Page() { return <DocPage path="/docs/getting-started" title={"Getting Started with Noyce"} answer={"Install Noyce with one command (PowerShell on Windows, curl on macOS and Linux, or npm anywhere), install and sign into an official agent CLI, then choose a workspace and launch it from Noyce. Local features require no Noyce account; each agent keeps its own provider account and permissions."}>
<script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howTo).replace(/</g, "\\u003c") }} />
<section><h2>{"How do I install Noyce?"}</h2><p>{"Noyce is open source (Apache-2.0). Pick the command for your system, or download an installer or archive from the downloads page and compare it with the published SHA-256 checksums. Windows installers are not Authenticode-signed and macOS apps are not notarized, so your OS may ask you to confirm the first launch."}</p>
<h3>Windows (PowerShell)</h3><CopyCommand command={"irm https://noyce.dev/downloads/install.ps1 | iex"} />
<h3>macOS and Linux</h3><CopyCommand command={"curl -fsSL https://noyce.dev/downloads/install.sh | bash"} />
<h3>Any platform with Node.js</h3><CopyCommand command={"npm install -g @noycedev/cli"} />
<p>{"Then run noyce --version to confirm the install and noyce console to open the app."}</p></section>
<section><h2>{"How do I open the first session?"}</h2><p>{"Run noyce console to open the app. In New chat, pick a folder and an installed Claude Code, Codex or Antigravity CLI, then launch. Complete vendor login, workspace trust and permission prompts in the agent terminal, under Overview in the chat. Send normal instructions in the conversation composer; use Shift+Enter for a new line."}</p></section>
<section><h2>How do files and approvals work?</h2><p>Open Files for a workspace folder tree, Changes for Git diffs, or Artifacts for documents referenced by Claude Code, Codex or Antigravity. Click a local document link in a reply to preview it. Expand preview gives the document more room; Download saves the complete file when available.</p><p>On desktop, choose Trust this project to remember tool and folder approval for future sessions in that exact workspace. Revoke it from Workspace. Permission and sandbox changes still ask individually. Remote approvals remain approve-once.</p></section>
<section><h2>{"Which agents should I connect?"}</h2><p>{"Claude Code, OpenAI Codex and Antigravity are the three built-in agents, with structured chat, history and limits. Other coding CLIs on your PATH, such as OpenCode, Aider, Goose, Cline or Gemini CLI, can run as terminal agents in their own worktree, with a raw terminal and no usage tracking or resume. Existing logs appear after local discovery; imported history stays read-only until you choose Continue here."}</p></section>
<section><h2>{"What should I check if no agent appears?"}</h2><p>{"Run noyce doctor and start a real session in your official CLI. Check PATH and the supported log roots, including CLAUDE_CONFIG_DIR and CODEX_HOME overrides, and GEMINI_HOME for Antigravity. Restart Noyce after installing a CLI. Model and quota data can remain unknown until the agent records them."}</p></section>
<section><h2>{"How do I use the CLI?"}</h2><p>{"Use the commands below with your own workspace path. Separate worktrees avoid two agents editing the same files at once."}</p></section>
<section><h2>CLI examples</h2><CopyCommand command={"noyce console"} /><CopyCommand command={"noyce doctor"} /><CopyCommand command={"noyce launch codex --repo ./project-a"} /></section>
</DocPage>; }
