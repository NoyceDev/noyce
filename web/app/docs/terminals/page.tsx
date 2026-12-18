import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/terminals",
  "Agent Terminal and Workspace Terminals in Noyce",
  "Use the agent terminal for sign-in and prompts, open workspace shells in the chat folder, and use terminal keys on a phone."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/terminals"
      updated="2026-12-18"
      published="2026-12-05"
      title="Agent Terminal and Workspace Terminals"
      answer="Each chat has two kinds of terminal. The agent terminal is the agent's own process, where you sign in, answer trust prompts and see raw output. A workspace terminal is a plain shell in the chat's folder for your own commands. Both open as panes and keep running when you hide them."
    >
      <section>
        <h2>{"The agent terminal"}</h2>
        <p>{"Open it from Overview > Agent terminal, from Add pane > Main agent terminal, or from buttons such as Answer in terminal when the agent waits for setup. Use it to sign in to the agent, accept a folder trust prompt, or type into the agent directly. The pane header reads Agent terminal and the project name."}</p>
        <p>{"Hiding this pane keeps the agent running. Use Stop in the chat to end it. Chats started in another app have no agent terminal here: use a workspace terminal, or Continue in Noyce to take the chat over."}</p>
      </section>
      <section>
        <h2>{"Workspace terminals"}</h2>
        <p>{"A workspace terminal is a shell in the chat's folder, independent of the agent. Open one from Add pane > New workspace terminal or the New terminal button; each opens a new pane named Workspace terminal 1, 2 and so on. Overview > Workspace terminal shows as on while a shell is open, and brings back shells that are still running."}</p>
        <p>{"Drag one terminal onto another to group them as tabs. Each tab has a close button that hides that pane. Hide terminal in the pane header also hides it, and the shell keeps running."}</p>
        <p>{"To stop a shell, select End shell in its header. Noyce asks End Workspace terminal N? first, because anything still running in it stops. Other shells and the agent keep running."}</p>
      </section>
      <section>
        <h2>{"Choose a shell"}</h2>
        <p>{"The + on a workspace terminal lists the shells installed for the chat's folder and marks the project's default, which you can change there. Terminals already open keep running when the default changes."}</p>
        <ul>
          <li>{"Windows: PowerShell 7, Windows PowerShell, Command Prompt, Git Bash and each installed WSL distro, opened in the same folder."}</li>
          <li>{"A folder inside a WSL distro: that distro's own login shell."}</li>
          <li>{"macOS and Linux: the shells in /etc/shells and your $SHELL, which is the default."}</li>
          <li>{"SSH chats: the remote machine's login shell, shown as Remote shell."}</li>
        </ul>
        <p>{"For a shell on an SSH machine without a chat, use Terminal on the machine's card in Settings, Machines. See Agents on a remote machine over SSH."}</p>
        <p>{"If a saved shell is no longer installed, Noyce names it and opens the platform default instead."}</p>
      </section>
      <section id="copy-paste">
        <h2>{"Copy and paste"}</h2>
        <ul>
          <li>{"Ctrl+C copies the selected text. With nothing selected it interrupts the running command, as in any terminal. Ctrl+Shift+C always copies."}</li>
          <li>{"Ctrl+V or Shift+Insert pastes."}</li>
          <li>{"Right-click copies the selection, or pastes when nothing is selected."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Watch another agent"}</h2>
        <p>{"Add pane > Attach another running agent lists agents running in other Noyce chats. Pick one to open its terminal as a pane, named Agent terminal · title. Agents running outside Noyce are listed under Running outside Noyce: Noyce can watch them but cannot attach a terminal until you open the chat and choose Continue in Noyce."}</p>
      </section>
      <section>
        <h2>{"On a phone or tablet"}</h2>
        <p>{"On touch screens a row of Terminal keys appears: Esc, Tab, Shift Tab, the four arrows, Enter and Ctrl C. The phone app and website reach the agent terminal over the encrypted Remote connection, and a terminal you open from the phone works there too. What you type shows on screen without waiting for the round trip to your computer."}</p>
      </section>
      <section>
        <h2>{"Terminal agents"}</h2>
        <p>{"Other coding CLIs, such as OpenCode, Aider or Goose, run as terminal agents: the chat is the terminal. The chat shows Tokens, cost and limits are not reported. with Open agent terminal and Stop session. Set them up in Settings > Agents under Terminal agents."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"N typed characters were not sent: they are kept and go out when you type again or press Reattach."}</li>
          <li>{"The terminal could not load. Close the pane and open it again."}</li>
          <li>{"Starting a shell can take a moment. Wait a few seconds on a slow machine or in WSL."}</li>
          <li>{"Could not end this shell: the reason, then It is still running. Try End shell again, or type exit in it."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/workspace-layout">Workspace layout</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/remote-access">Remote access</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/running">Running tasks, processes and ports</a></p>
      </section>
    </DocPage>
  );
}
