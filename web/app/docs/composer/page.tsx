import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/composer",
  "Message Box: Models, Effort, Attachments, Send Later | Noyce",
  "Pick the agent, model and thinking effort, choose where a chat runs, mention files, attach documents and videos, and send later."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/composer" updated="2026-12-25"
      published="2026-12-05"
      title="The Message Box: Models, Effort, Attachments and Send Later"
      answer="The message box at the bottom of every chat is where you choose the agent and model, set thinking effort, attach files, mention project files with @, insert quick actions with /, schedule a message for later, and pick up the next message Claude Code suggests. On the new chat screen it also picks the folder, where the chat runs and the account profile."
    >
      <section>
        <h2>{"Choose the agent and model"}</h2>
        <p>{"Select the agent button in the bar. The Agent menu lists Claude Code, Codex and Antigravity with how much of their limit is left, and the models of the selected agent. Installed terminal agents appear under Generic CLIs (raw terminal). Limits for every agent shows every limit window with its reset or run-out time; run-out times are estimates at your current pace."}</p>
        <p>{"Claude models show the version your chats last ran them on, such as Opus 5.5, rather than the bare name the Claude CLI lists."}</p>
        <p>{"If the model list cannot load, Noyce says so and the agent's default model is used."}</p>
        <p>{"A model you switch to shows on the chat at once, before its next turn. A chat started or continued without a pick shows the model its agent reports, and a model changed later in the agent's own terminal shows once Noyce reads it."}</p>
        <p>{"Text you have not sent stays in each chat's box on this device, through a reload. Deleting the chat removes it, and signing out of the website or phone app clears all of it."}</p>
      </section>
      <section>
        <h2>{"Thinking effort"}</h2>
        <p>{"For models with effort levels, a second button shows Select effort or the chosen level. Pick Provider default or a level such as Light, Medium, High or Extra high, then Done. In an existing chat, a new effort applies the next time this chat resumes. Effort is not offered for chats that run in WSL."}</p>
      </section>
      <section>
        <h2>{"On the new chat screen"}</h2>
        <ul>
          <li>{"The box opens with your last project folder and your last agent already picked, so you can type and send. Continue above it reopens your most recent chat that Noyce can carry on: one Noyce runs, or a terminal chat it can move in with Continue here. It is not shown when there is none."}</li>
          <li>{"The folder chip above the box shows the folder, and where it runs when that is not this computer. Its menu lists recent project folders for that place, Browse folders... to pick another, Start from a repository..., and Runs on: This computer, a WSL distribution, or an SSH machine you added in Settings, Machines (Looking for more places to run... shows while Noyce still lists them). A folder brings its own place, and a place brings its newest folder. When the newest folder's place cannot take a chat (a machine that was removed or cannot start one now, a distribution that is gone), the new chat starts on this computer in its newest folder there. A place you chose, or a project you started the new chat in, stays chosen: the reason shows above the box and Send waits until you choose another place. The menu opens on the chosen item; the arrow keys move through it, and Escape or Tab closes it."}</li>
          <li>{"Start from a repository... opens a picker with your five most recent GitHub, GitLab or Bitbucket repositories once you have signed in to them in Settings; search to find the rest, or choose Clone URL to paste an address. Pick a branch, then Use repository. Noyce clones it, makes the chat's worktree and asks how far to trust the project before the agent starts. On an SSH machine the clone goes to that machine; see Agents on a remote machine over SSH."}</li>
          <li>{"Options, next to Send, holds Compare with, Isolate in worktree and Account. With Compare on, you can also pick the second agent's model, effort and profile there. Account starts the agent with another account profile; a chat keeps that profile, also when it resumes. See account profiles. The button shows what is turned on."}</li>
          <li>{"If no agent CLI is installed where the chat runs, a Set up an agent card takes the place of the box, with each install command, the next step and Refresh: run an install command in a terminal, then refresh (on an SSH machine, press Test for it in Settings, Machines). It names where it looked: this computer, a WSL distribution, an SSH machine, or your desktop from a phone."}</li>
          <li>{"Agents that are not installed where the chat runs are left out of the Agent menu. One line at its end, More agents, names them and opens their install commands, with the same next step."}</li>
          <li>{"If the agent cannot start, the reason shows right above the box and your message stays in it."}</li>
        </ul>
        <p>{"The new chat starts when you send the first message."}</p>
      </section>
      <section>
        <h2>{"Mention files and insert quick actions"}</h2>
        <p>{"Type @ and part of a name to list files and folders in the project; pick one to insert its path. Type / at the start of an empty box to list your quick actions and the agent's own skills and commands."}</p>
      </section>
      <section>
        <h2>{"Attach files"}</h2>
        <p>{"Select Attach files, paste, or drop files on the box (Drop files to attach). Pasted screenshots are named Image 1.png, Image 2.png and so on, and a second file with a name already in the box gets (2) added, so each one keeps its own preview. You can attach any kind of file, up to 15 MiB each. Select an attachment to preview it, or its remove button to drop it. Cancel stops an upload in progress."}</p>
        <p>{"Agents cannot open Office files by themselves, so Noyce reads documents on your computer and gives the agent their text beside the file: the words, tables and headings, and also comments, tracked changes, footnotes, speaker notes, formulas, chart numbers, form fields and hidden slides and sheets, which are marked as hidden. What looks like a password or key is left out. Open the file in Noyce to see the same: pages and slides one at a time with their notes, and sheets as a grid. A long file is cut with a note that says so. Files of Office 97 to 2003, OpenDocument, Rich Text, electronic books and Apple Pages, Numbers and Keynote are read too; where only part of one can be read, a note says so. An archive or an email lists the files in it, and the agent gets the words of the files attached to an email. A file with a password or a damaged one says what to do. Of a file Noyce cannot read, the agent gets the type, size and SHA-256. The pages of a scanned PDF are read with the text recognition of your computer, up to 20 of them; the text says that it may contain mistakes."}</p>
        <p>See <a href="/docs/file-formats">supported file formats</a> for the whole list and what the agent gets from each.</p>
        <p>{"Pictures agents cannot open, such as SVG, HEIC, TIFF and BMP, and very large ones, get a PNG or JPEG copy beside the original. Of a database or Parquet file the agent gets the columns and first rows, and it has the file for the rest."}</p>
        <h3>{"Video and sound"}</h3>
        <p>{"Agents cannot watch a video, so Noyce reads it on your computer when you send it. The agent gets a text beside the file with its length and size, pictures that show its frames with their times, a list of what changes on the picture (new pictures, flashes, blank screens, things that move or pulse) and a transcript. It can also save any single frame at full size, or look closer at a part, with noyce media. While Noyce reads, the message box shows how far it is: Send now does not wait, and Cancel stops it. Nothing leaves your computer for this, except what your agent sends to its model."}</p>
        <p>{"This needs ffmpeg, which Noyce does not include. Windows: winget install Gyan.FFmpeg. macOS: brew install ffmpeg. Debian or Ubuntu: sudo apt install ffmpeg. When it is missing, Noyce shows the command for your system."}</p>
        <p>{"The transcript comes from subtitles when there are any: attach an srt or vtt file with the same name, or use a video with a subtitle track. Without them Noyce uses whisper.cpp and a speech model, if you installed both. Windows: scoop install whisper-cpp. macOS or Linux: brew install whisper.cpp. Put a ggml model, such as ggml-base.bin, in the models folder of Noyce's data folder (~/.noyce/models), or name one with NOYCE_WHISPER_MODEL. The model runs on your computer and can make mistakes in words, names and times."}</p>
        <p>{"A long video gets fewer frames for each minute, on at most 6 pictures. Over 10 minutes, 2 frames a second are compared, so a short flash can be missed. Only the first 3 hours of the picture and the first hour of speech are read. A note says when something is left out."}</p>
        <p>{"Noyce rejects a file with a reason: NAME is empty, NAME exceeds the 15 MiB limit, or NAME is already attached."}</p>
        <p>{"Attachments are saved in Noyce's own folder, never in the project, so they cannot end up in a commit. They are deleted with their chat, or 30 days after you attach them. Settings > Advanced > Chat attachments shows the folder and cleans up attachments older versions left inside projects."}</p>
      </section>
      <section>
        <h2>{"Send, queue and stop"}</h2>
        <p>{"Press Enter to send and Shift+Enter for a new line. While the agent works, the send button becomes Queue message: your message waits at the end of the chat as a lighter bubble and goes out when the turn ends. With an empty box, the button stops the agent."}</p>
        <p>{"Point at a waiting message or tap it: Send now adds it to the running turn or sends it as soon as the agent is ready, and asks before it stops anything; Edit changes its text or time, and Remove deletes it."}</p>
      </section>
      <section>
        <h2>{"Suggested messages"}</h2>
        <p>{"When Claude Code has finished a turn, it can suggest your next message. Noyce shows it in grey in the empty message box. Press Tab, or tap Use on a phone, to put it in the box, change it if you like, and send it yourself: Enter on the empty box does nothing. Escape hides it, and it goes away when you type, attach a file or the agent starts to work again."}</p>
        <p>{"The words are Claude Code's own; Noyce never writes one. Claude Code uses a short extra request for each suggestion, which counts toward your plan's usage or API cost, also when you are close to a limit. Settings, Agents, Suggested messages turns them off, and then Claude Code makes none in chats that start or resume from Noyce. If you turned suggestions off in Claude Code itself, they stay off."}</p>
        <p>{"Not every turn gets one. Codex and Antigravity do not suggest messages, and chats on SSH machines do not show them."}</p>
      </section>
      <section>
        <h2>{"Quote and ask in side chat"}</h2>
        <p>{"Select text anywhere in a chat's history, in your messages or the agent's replies, code blocks included. A small toolbar appears just above the selection with two actions. A selection that crosses two messages works too."}</p>
        <ul>
          <li>{"Quote (Ctrl+L, Cmd+L on a Mac) puts the selection into this chat's message box as a Markdown quote, with > in front of each line. Anything you already typed stays: the quote goes where your cursor was, or at the end, with a blank line around it, and the cursor waits after it for your question. Chats that run in another app or only in a terminal have no message box, so Quote is not offered there and the shortcut says why."}</li>
          <li>{"Ask in side chat (Ctrl+Shift+L, Cmd+Shift+L on a Mac) opens a second chat next to this one as a pane, named Side chat: and the main chat's title. It uses the same agent, model, thinking effort and account profile, in the same folder or worktree, and your quote is already in its message box. Your first message there also gives the agent a short brief of the main chat (the same brief as Copy handoff brief) and tells it this is a side conversation that must not change files unless you ask. A line at the top of the side chat links back to the main chat."}</li>
        </ul>
        <p>{"Side chats work with every agent you can start a chat with: Claude Code, Codex, Antigravity, OpenCode and CLI agents picked in the message box. They use the brief rather than the agent's own fork command, because a fork would copy the main chat's whole history into the side chat. A terminal command started from Settings cannot have a side chat."}</p>
        <p>{"If the side chat cannot start, for example because the agent is not installed or not signed in, or the folder is gone, its pane says what happened and how to fix it, with Try again. When the workspace already shows 9 panes, Noyce first asks which pane to replace."}</p>
        <p>{"Press Escape, click elsewhere or scroll the selection away to hide the toolbar. To reach it with the keyboard, press Tab while the text is selected, then use the arrow keys. The shortcuts act on text selected in a chat's history or in an open file, never in the message box or a terminal. On a phone the toolbar appears below the selection, clear of the phone's own copy menu. The website demo shows the side chat pane with a note, because it cannot start agents."}</p>
      </section>
      <section>
        <h2>{"Send later"}</h2>
        <p>{"In a chat, type a message and select the clock button, Send later. Pick a date and time under Send at and select Schedule message. Noyce confirms Scheduled for DATE and the message waits at the end of the chat, as a lighter bubble, until then. Scheduled messages survive a restart of Noyce."}</p>
      </section>
      <section>
        <h2>{"On a phone"}</h2>
        <p>{"On a narrow screen an idle chat shows one row: Attach, the message box and Send or Stop. Tap the box, type, attach a file or open a menu and the row expands to show the model, approval settings and Send later. The model button shows the agent's logo and a short model name; limits are in the model menu. When less than 30 percent of a limit is left, a small warning stays visible and opens the limits menu. Approval settings is an icon in the message box on phones and desktops, marked with a dot when the project's trust is permissive."}</p>
      </section>
      <section>
        <h2>{"Commands, effort and plan mode"}</h2>
        <p>{"Type / for the agent's commands (see Slash commands). Claude Code chats offer a thinking effort choice and a Compact button (see Thinking effort and compact context). Agents with a plan mode show a Plan mode toggle (see Agent questions and plan mode)."}</p>
      </section>
      <section>
        <h2>{"Dictate"}</h2>
        <p>{"This version of Noyce does not include a speech engine for dictation, so the message box shows no Dictate button and nothing is recorded. Type your message instead. Noyce never sends your voice to an online speech service."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/quick-actions">Quick actions</a> · <a href="/docs/slash-commands">Slash commands</a> · <a href="/docs/effort-and-compact">Thinking effort and compact context</a> · <a href="/docs/agent-questions">Agent questions and plan mode</a> · <a href="/docs/account-profiles">Account profiles</a> · <a href="/docs/compare-ai-coding-agents">Compare two agents</a> · <a href="/docs/worktrees">Worktrees</a></p>
      </section>
    </DocPage>
  );
}
