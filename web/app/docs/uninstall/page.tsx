import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/uninstall",
  "Uninstall Noyce on Windows, macOS, Linux, npm and Android",
  "Remove Noyce's agent hooks and PATH links with noyce uninstall, then remove the app, the Antigravity entry, saved tokens and, if you want, your data."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/uninstall"
      published="2026-12-06"
      title="Uninstall Noyce"
      answer="Run noyce uninstall first. It removes what Noyce added outside its own folder: its Claude Code hooks, status line and MCP entry, and the noyce links on PATH. Then remove the app the way you installed it, the Antigravity entry and any saved bot tokens. Your chats, settings and projects stay in the Noyce data folder unless you run noyce uninstall --purge."
    >
      <section>
        <h2>{"1. Run noyce uninstall"}</h2>
        <p>{"In a terminal, run noyce uninstall. It changes only Noyce's own entries: other hooks, other MCP servers and your own status line in Claude Code's settings stay as they are, and a noyce on PATH that Noyce did not create is left alone. It ends by printing the command that removes the program for your system."}</p>
        <p>{"To also delete your chats, settings, projects and logs, run noyce uninstall --purge. This cannot be undone. Quit Noyce first (tray or menu bar > Quit Noyce), or the data folder may be in use."}</p>
      </section>
      <section>
        <h2>{"2. Remove the app"}</h2>
        <ul>
          <li>{"Windows: Settings > Apps > Installed apps > Noyce > Uninstall. This removes the app, its shortcuts, start at sign-in and the noyce command from PATH."}</li>
          <li>{"macOS: quit Noyce from the menu bar, then move Noyce from Applications to the Trash."}</li>
          <li>{"Debian or Ubuntu: sudo apt remove noyce-desktop. This also removes /usr/bin/noyce."}</li>
          <li>{"Linux zip or the install script: delete the folder you unpacked, and ~/.local/bin/noyce if it is still there."}</li>
          <li>{"npm: npm uninstall -g @noycedev/cli."}</li>
          <li>{"Android: long-press Noyce > App info > Uninstall. On the desktop, Settings > Devices and phone > Remove takes the phone off the list."}</li>
        </ul>
      </section>
      <section>
        <h2>{"3. Remove what Noyce added to other agents"}</h2>
        <ul>
          <li>{"Claude Code: noyce uninstall already removed Noyce's hooks, status line and MCP entry from ~/.claude/settings.json and ~/.claude.json (or the folder in CLAUDE_CONFIG_DIR). A copy of your settings from before Noyce changed them is kept as settings.json.noyce.bak in the same folder. To remove only these entries and keep Noyce, run noyce integrate claude --remove --mcp."}</li>
          <li>{"Antigravity: Noyce adds an entry named noyce, and any MCP servers you set up in Noyce (marked noyceManaged), to ~/.gemini/config/mcp_config.json. Before you uninstall, turn off Settings > Agents > Give agents Noyce tools, which removes the noyce entry. Otherwise open the file and delete the noyce entry and any entry with noyceManaged. For a WSL project the file is in that distro's home folder."}</li>
          <li>{"Codex: Noyce passes its tools and MCP servers to each Codex it starts and does not write to ~/.codex, so there is nothing to remove."}</li>
        </ul>
      </section>
      <section>
        <h2>{"4. Remove saved tokens"}</h2>
        <p>{"Bot and integration tokens, such as the Discord bot token and Slack tokens, are encrypted with your system's protection. On Windows they are files in the secrets folder inside the Noyce data folder, so noyce uninstall --purge removes them. On macOS they are in the Keychain and on Linux in the Secret Service, which deleting the data folder does not touch. Before you uninstall, open Settings > Discord and select the trash icon (Remove), and do the same for Slack and any other integration you connected. To stop a bot for good, also reset its token in the Discord Developer Portal or the Slack app settings. Long-lived Claude tokens are kept the same way: one for this computer and, on Windows, one for each WSL distro you saved a token for. Remove each one in Settings > Agents > Claude Code, in the Long-lived Claude token section for this computer and for each distro."}</p>
      </section>
      <section>
        <h2>{"Where is my data?"}</h2>
        <p>{"In ~/.noyce, or the folder in NOYCE_HOME if you set it. On Windows ~ is your user folder, such as C:\\Users\\you\\.noyce. It holds your chats, settings, projects, logs and managed worktrees. Logs from Claude Code, Codex and Antigravity live in their own folders (~/.claude, ~/.codex and ~/.gemini); Noyce only reads them, and uninstalling Noyce never deletes them."}</p>
        <p>{"The desktop app also keeps its window state and the Browser pane's profile (cookies and sign-ins) in its own folder under %APPDATA% on Windows, ~/Library/Application Support on macOS or ~/.config on Linux. Delete that folder too if you want the Browser pane's sign-ins gone."}</p>
        <p>{"On Android, uninstalling the app deletes everything it kept on the phone, including offline chats. On the website, Settings > Security > Clear saved chats removes the chats saved in that browser, and signing out does the same."}</p>
        <p>{"If you signed in, your noyce.dev account is separate from the app. Delete it in Settings > Account > Delete account, on the desktop, the web app or the Android app."}</p>
      </section>
      <section>
        <h2>{"Something was left behind"}</h2>
        <p>{"If noyce uninstall could not remove a link because it needs administrator rights, it prints the sudo rm command to run. If Claude Code's settings file has invalid JSON, fix the file, then run noyce integrate claude --remove --mcp. If Antigravity's mcp_config.json is not valid JSON, Noyce leaves it alone: fix it, then remove the noyce entry by hand."}</p>
      </section>
    </DocPage>
  );
}
