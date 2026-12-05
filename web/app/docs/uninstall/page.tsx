import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/uninstall",
  "Uninstall Noyce on Windows, macOS, Linux, npm and Android | Noyce",
  "Remove Noyce's agent hooks and PATH links with noyce uninstall, remove the app for how you installed it, and delete your data if you want."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/uninstall"
      title="Uninstall Noyce"
      answer="Run noyce uninstall first. It removes what Noyce added outside its own folder: its Claude Code hooks, status line and MCP entry, and the noyce links on PATH. Then remove the app the way you installed it. Your chats, settings and projects stay in the Noyce data folder unless you run noyce uninstall --purge."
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
        <h2>{"Where is my data?"}</h2>
        <p>{"In ~/.noyce, or the folder in NOYCE_HOME if you set it. Logs from Claude Code, Codex and Antigravity live in their own folders (~/.claude, ~/.codex and ~/.gemini); Noyce only reads them, and uninstalling Noyce never deletes them."}</p>
        <p>{"If you signed in, your noyce.dev account is separate from the app. Delete it in Settings > Account > Delete account, on the desktop, the web app or the Android app."}</p>
      </section>
      <section>
        <h2>{"Something was left behind"}</h2>
        <p>{"If noyce uninstall could not remove a link because it needs administrator rights, it prints the sudo rm command to run. If Claude Code's settings file has invalid JSON, fix the file, then run noyce integrate claude --remove --mcp."}</p>
      </section>
    </DocPage>
  );
}
