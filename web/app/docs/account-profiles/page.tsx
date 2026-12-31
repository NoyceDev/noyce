import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/account-profiles",
  "Use Multiple Claude Code Accounts on One Machine | Noyce",
  "Add account profiles to start Claude Code, Codex or Antigravity under a second sign-in, such as separate work and personal accounts."
);

const howto = buildHowToJsonLd("Add a second agent account in Noyce", "Create an account profile that points an agent at its own config folder, sign in once, then start chats with it.", [
  { name: "Create a config folder", text: "Make an empty folder for the second account, for example C:\\Users\\you\\.claude-work or /home/you/.claude-work." },
  { name: "Sign in to the agent with that folder", text: "Start the agent CLI once with its config variable set to the folder (CLAUDE_CONFIG_DIR for Claude Code, CODEX_HOME for Codex) and sign in." },
  { name: "Add the profile", text: "On the new chat screen, open Options next to Send and select Account, fill in Name and Config folder under Add a profile, then select Add profile." },
  { name: "Start a chat with it", text: "Pick the profile under Profile for this chat, select Done, then send your first message." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/account-profiles"
      updated="2026-12-18"
      published="2026-12-05"
      title="Use Several Claude Code or Codex Accounts"
      answer="An account profile tells Noyce to start an agent with a different config folder, so you can use multiple Claude Code accounts on one machine, such as work and personal, and the same for Codex. You add profiles from Options, Account, next to Send on the new chat screen. Noyce stores only the label and the folder path, never your credentials."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How does a profile work?"}</h2>
        <p>{"Each agent CLI keeps its sign-in in a config folder. A profile points the agent at another folder when Noyce starts it, by setting one environment variable for that launch:"}</p>
        <ul>
          <li>{"Claude Code: CLAUDE_CONFIG_DIR"}</li>
          <li>{"Codex: CODEX_HOME"}</li>
          <li>{"Antigravity: GEMINI_HOME"}</li>
          <li>{"OpenCode: OPENCODE_HOME"}</li>
        </ul>
        <p>{"Noyce does not copy, read or change the credentials in that folder. It only checks whether a sign-in file is there, so it can show whether the profile is signed in."}</p>
      </section>
      <section>
        <h2>{"How do I add a profile?"}</h2>
        <ol>
          <li>{"Create an empty folder for the second account. The path must be absolute and the folder must already exist."}</li>
          <li>{"Sign in to the agent with that folder. For Claude Code in PowerShell run $env:CLAUDE_CONFIG_DIR=\"C:\\Users\\you\\.claude-work\"; claude and sign in. In bash or zsh run CLAUDE_CONFIG_DIR=/home/you/.claude-work claude. For Codex use CODEX_HOME the same way."}</li>
          <li>{"In Noyce, select New chat and choose the agent in the message box."}</li>
          <li>{"Open Options next to Send and select Account. Under Add a profile, type a name such as Work in Name and the folder path in Config folder."}</li>
          <li>{"Select Add profile, then Done. The new profile is selected for this chat."}</li>
        </ol>
        <p>{"Account is in Options on the new chat screen only, because a profile is picked when a chat starts. A chat keeps its profile for its whole life, also when it resumes or restarts, so to use another account start a new chat. Account is not offered for terminal agents or SSH machines. A profile belongs to one agent, so a Claude Code profile does not appear when Codex is selected."}</p>
      </section>
      <section>
        <h2>{"How do I know a profile is signed in?"}</h2>
        <p>{"The Profile for this chat list shows each profile with its state, and the box under it says what to do:"}</p>
        <ul>
          <li>{"Signed in: the agent's sign-in file is in the folder."}</li>
          <li>{"Not signed in: the folder exists but has no sign-in yet. Run the agent once with the folder as described above."}</li>
          <li>{"Folder not found: Noyce cannot find the folder, so the chat will not start. Create the folder, or remove the profile and add it again with the right path."}</li>
          <li>{"Sign-in status unknown: Noyce cannot check the folder, for example one inside WSL. The chat still starts; sign in there if the agent asks."}</li>
        </ul>
        <p>{"Default sign-in starts the agent with its normal config folder."}</p>
      </section>
      <section>
        <h2>{"Which rules apply to the folder path?"}</h2>
        <ul>
          <li>{"The label must be 1 to 64 characters."}</li>
          <li>{"The path must be absolute, must exist and must not contain .. segments."}</li>
          <li>{"A Windows path cannot be used for a chat that runs in WSL, and a WSL or Linux path cannot be used for a chat that runs on Windows. Add a separate profile for each."}</li>
        </ul>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"Profile config root must be an absolute path: type the full path, starting with a drive letter or /."}</li>
          <li>{"Profile config root is unavailable: the folder does not exist. Create it, then add the profile again."}</li>
          <li>{"Profile 'name' was not found; refusing to launch under default identity: the profile was removed. Pick another profile or Default sign-in."}</li>
          <li>{"Profile 'name' is for Codex, not claude-code: the profile belongs to another agent. Pick the matching agent first."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Can I remove a profile?"}</h2>
        <p>{"Yes. Select the profile under Profile for this chat, then select the trash icon (Remove) next to its path. Removing a profile does not delete the folder or sign the account out."}</p>
      </section>
      <section>
        <h2>{"Can I use profiles from the CLI?"}</h2>
        <p>{"Run noyce target profiles to list them with their IDs, then start a chat with noyce session launch --agent claude --repo PATH --profile ID. The daemon must be running."}</p>
      </section>
      <section>
        <h2>{"Limits"}</h2>
        <p>{"When an agent has more than one account, Limits for every agent in the agent menu and the Limits column in Insights can list each account on its own row. When you compare two agents, the first agent's profile applies only to it. Pick the second agent's own profile next to Compare with, or leave it on Default sign-in."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/composer">The message box</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
