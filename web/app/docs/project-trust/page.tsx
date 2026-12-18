import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/project-trust",
  "Project Trust: Choose When Agents Ask Before Editing | Noyce",
  "Set one trust level per project folder to decide when Claude Code, Codex and other agents ask before they edit files or run commands."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/project-trust"
      updated="2026-12-19"
      published="2026-12-05"
      title={"Project trust: choose when agents ask"}
      answer={"Each project folder has one trust setting. It decides whether agents ask before they edit files or run commands. There are four levels: Ask, Trust edits, Trust fully and Skip all permissions. The setting covers the folder, its subfolders and its worktrees."}
    >
      <section>
        <h2>{"What is project trust?"}</h2>
        <p>{"Project trust is one setting for each project folder. It applies to the folder, its subfolders and its worktrees. You no longer choose per feature. Chats (new, resumed, after a model switch or a handoff), scheduled tasks, workers, bot runs, Compare and SSH remote chats all start with the project's trust. A chat reopened by auto-resume, restarted after a crash or started by an automatic switch in a project set to Skip all permissions starts at Trust fully instead, without the agent's skip flag."}</p>
      </section>
      <section>
        <h2>{"What are the four levels?"}</h2>
        <p>{"Ask is the default for new projects. Each agent follows its own permission settings, as it does outside Noyce, and asks when those say so. Most agents ask before edits and commands; recent Claude Code versions may use their own auto mode."}</p>
        <p>{"Trust edits is the recommended level. Agents edit files in the project and its worktrees without asking. They still ask before running commands (Codex is the exception, see the table below). Below Skip all permissions, an edit outside the project folder always comes to you, and so does one to the files that let a repository, an agent or an editor run code, at any depth (.git, .gitconfig, .claude, .codex, .agents, .gemini, .opencode, .mcp.json, opencode.json, .vscode, .cursor, .zed, .idea, .config, .husky, .envrc, .bashrc, .zshrc, .npmrc, mise.toml and the like). An edit a chat holds after Noyce started it at Trust edits or Trust fully always comes to you, because the agent already makes ordinary edits without asking. The same goes for a scheduled task or bot run whose agent may already edit without asking. So does any edit in a WSL chat or on an SSH machine, where Noyce cannot check a file's real path in time."}</p>
        <p>{"Trust fully lets agents edit files and run commands without asking. Codex and Antigravity keep their sandbox and still ask before a command that needs to leave it. Be careful: commands can affect this computer, not just the project. Worktrees only protect your code from edits."}</p>
        <p>{"Skip all permissions turns off every permission prompt and sandbox for the repository. Noyce shows a warning first, and you must confirm it before it saves. Claude Code and Antigravity get "}<code>{"--dangerously-skip-permissions"}</code>{", and Codex gets "}<code>{"--dangerously-bypass-approvals-and-sandbox"}</code>{". OpenCode and other CLI agents get nothing. Noyce never uses it on its own. Scheduled tasks, bot runs and chats Noyce starts again by itself (auto-resume, a resume when a limit resets, an automatic switch to another agent, or a scheduled or worker message to a stopped chat) run as at Trust fully in a Skip all project, and what they ask is answered as at Trust fully. Guardrails only warn or stop a chat. A Resume you choose yourself uses Skip all."}</p>
      </section>
      <section>
        <h2>{"What happens the first time?"}</h2>
        <p>{"The first time you start a chat in a folder with no setting, Noyce asks once. Ask is selected. Trust edits is marked as recommended."}</p>
      </section>
      <section>
        <h2>{"How do I change it?"}</h2>
        <p>{"In the sidebar, open the project's More menu and choose Project trust. The shield in the chat header (for example Trusted: edits) opens the same setting. From your phone or the web, an approved device can view and change it too."}</p>
        <p>{"A change applies to new launches. Agents that are already running keep their mode until they restart. Noyce lists them and offers Restart agent where it can. An agent Noyce starts on its own (auto-resume, an automatic switch at a limit, or a restart after a crash) never gets a skip flag: in a project set to Skip all permissions it starts at Trust fully. Such an agent is listed here too, and Restart agent starts it again at the project's level. The agent of a scheduled task or bot run comes back after a crash with that run's own access."}</p>
      </section>
      <section>
        <h2>{"What about the start-up trust screen?"}</h2>
        <p>{"Some agents ask \"Do you trust this folder?\" when they start. That screen guards against code a repository runs on its own, such as Claude Code hooks or a Codex project config, so answering it lets that code run. Noyce answers it for you only on your say-so: once you trust the project at Trust edits or above, or after you choose Trust this project on an approval there. That holds on this computer, in WSL, on an SSH machine or on a VM, including repositories Noyce cloned for you. Otherwise it never does, even in a repository Noyce cloned: you answer it in the chat, and the agent remembers your answer for that folder. A scheduled task answers it in the folder you chose for the task."}</p>
      </section>
      <section>
        <h2>{"Do bot runs follow trust?"}</h2>
        <p>{"Bot runs still need your approval for each request. That is about who asked, so it is separate from trust."}</p>
      </section>
      <section>
        <h2>{"What does each agent do?"}</h2>
        <table>
          <thead>
            <tr><th>{"Agent"}</th><th>{"Trust edits"}</th><th>{"Trust fully"}</th></tr>
          </thead>
          <tbody>
            <tr><td>{"Claude Code"}</td><td><code>{"--allowedTools mcp__noyce__* --permission-mode acceptEdits"}</code>{". Noyce's own tools run without asking."}</td><td>{"The same, plus Bash and PowerShell commands ("}<code>{"--allowedTools Bash PowerShell mcp__noyce__*"}</code>{"). Other tools, such as web fetch, still ask."}</td></tr>
            <tr><td>{"Codex"}</td><td><code>{"--sandbox workspace-write --ask-for-approval on-request"}</code>{". Codex has no edits-only mode, so commands also run inside its sandbox without asking. It asks before anything outside the project."}</td><td>{"The same, plus network access for sandboxed commands ("}<code>{"-c sandbox_workspace_write.network_access=true"}</code>{"). Codex keeps its sandbox at both levels."}</td></tr>
            <tr><td>{"Antigravity"}</td><td><code>{"--mode accept-edits"}</code>{". It still asks before running commands."}</td><td>{"The same, plus its terminal sandbox ("}<code>{"--sandbox"}</code>{") with the "}<code>{"proceed-in-sandbox"}</code>{" tool permission for this session only ("}<code>{"--settings"}</code>{"). Commands run inside the sandbox without asking, with no network access, and it asks before any command that needs to leave the sandbox. Where its sandbox cannot run (Windows before 11 24H2, or Linux that blocks unprivileged user namespaces) it asks before every command, and Noyce says so beside Trust fully and in the scheduled task form."}</td></tr>
            <tr><td>{"OpenCode"}</td><td colSpan={2}>{"No flags. Its default already allows edits and commands unless you add ask rules in opencode.jsonc, so the setting has no effect."}</td></tr>
            <tr><td>{"Other CLI agents"}</td><td colSpan={2}>{"They have no permission system Noyce can set, so the setting has no effect."}</td></tr>
          </tbody>
        </table>
        <p>{"Scheduled tasks and bot runs that nobody is watching use variants that refuse instead of asking where the agent allows it, and never a skip flag. Antigravity has no such option, so a scheduled Antigravity run can still stop at a command that needs to leave its sandbox. See the automations guide."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/automations">Automations</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/approve-from-phone">Approve from your phone</a></p>
      </section>
    </DocPage>
  );
}
