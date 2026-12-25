import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/editor-and-diff",
  "Edit Files and Review Diffs with Line Comments | Noyce",
  "Open and edit files in Noyce's editor, view images, and review an agent's changes inline or side by side with line comments you send back."
);

const howto = buildHowToJsonLd("Send review comments to an agent", "Comment on lines of an agent's diff in Noyce and send the comments to the agent.", [
  { name: "Open the diff", text: "In Overview, open Changes and select a file." },
  { name: "Comment on a line", text: "Select a line number, or drag across several, type in Review comment and select Save comment." },
  { name: "Pick the chat", text: "In the review bar, pick the chat in Send to, or keep the chat whose changes you are reviewing." },
  { name: "Send it", text: "Select Send, read the message Noyce will send, and select Send again. If the agent is busy, the comments are queued for its next turn." },
  { name: "Resolve what is fixed", text: "After the agent's fix, select Resolve on each comment it dealt with. Open comments go again with the next send." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/editor-and-diff"
      published="2026-12-05"
      title="Edit Files and Review Diffs with Line Comments"
      answer="Noyce opens project files in a code editor pane where you can read, edit and save them, and shows each change an agent made as a diff, inline or side by side. Comment on diff lines and send the comments to the agent as one review message, the way you would review a pull request."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I open a file?"}</h2>
        <p>{"Select it in Overview > Files, select a file link in an agent's reply, or press Ctrl+P (Cmd+P) and type its name. Each file opens in its own pane. Markdown files have Source and Preview views. HTML files show as a page with their scripts off, and PDF files as pages you can zoom, or as their text. Word, PowerPoint and Excel files show their text, slides with speaker notes, and sheets as a grid with formulas and comments. OpenDocument, Rich Text, older Office files and electronic books open the same way. Archives and emails list the files in them; select one to open it, and nothing is unpacked to your disk. Any other file shows its type, size and SHA-256."}</p>
        <p>{"Notebooks show their cells with code, results and plots. CSV files, SQLite databases and Parquet files show as tables with their column names and types; Source shows a CSV as text. Pictures in a pane, SVG drawings included, have a Text button for the words in them, and TIFF, HEIC and other pictures browsers cannot draw are converted first. Photoshop, Sketch and Figma files show the picture saved in them, and draw.io files their shapes and connections. A log or other text too large to load opens in pieces, with a search over all of it; type :500 to go to line 500."}</p>
        <p>{"A video shows its frames in a strip with their times, a player, the transcript and what changes on the picture. Select a time to see that exact frame at full size, then choose Add frame to message, or Select area for a part of it. While it plays, Show this frame does the same for the moment you stopped at. Save frames and Save text keep the pictures and the transcript, for example to attach to a GitHub issue. A recording shows its transcript and a player. Files up to 64 MiB play in Noyce; your browser decides which formats it can play. Reading the frames needs ffmpeg on the computer that runs Noyce."}</p>
      </section>
      <section>
        <h2>{"How do I edit and save?"}</h2>
        <p>{"Select Edit. Text, code, Markdown, JSON and CSV files in the project can be edited; very large files open read-only with Showing the start of a large file. Open it in your IDE to edit it. Press Ctrl+S (Cmd+S) or select Save. Discard drops your edits after asking. Unsaved edits are kept if you close the pane or reload, and come back with Recovered unsaved changes."}</p>
        <p>{"If the file changed on disk after you started editing, Noyce says so and keeps your edits. Choose Overwrite with my edits or Reload from disk (your edits are discarded)."}</p>
        <p>{"For Rust files, Check diagnostics runs rust-analyzer locally and lists what it finds."}</p>
      </section>
      <section>
        <h2>{"Other file actions"}</h2>
        <ul>
          <li>{"Open in IDE opens the project and file in the first editor it finds on your PATH, in this order: VS Code, Cursor, Antigravity, Windsurf, Zed, Sublime Text. With none installed, the system's default app opens the file."}</li>
          <li>{"Save to device downloads a copy."}</li>
          <li>{"Images open in a viewer. Use + and - to zoom, 0 to fit, 1 for actual size, the arrow keys to pan, or the mouse wheel and drag. Double-click toggles fit."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I send part of a file to the agent?"}</h2>
        <p>{"Select text in any open file, in a diff or in the Git pane. The toolbar next to it has Quote (Ctrl+L, Cmd+L on a Mac), which puts the text into the chat's message box with the file's path and its lines or page, and Ask in side chat (Ctrl+Shift+L, Cmd+Shift+L)."}</p>
        <p>{"For pictures, drawings and PDF pages, choose Select area and drag over the part you mean. Add to message attaches that part as a picture and names the file and the place. With the keyboard, Enter places an area, the arrow keys move it, Shift with the arrow keys resizes it, Enter adds it and Escape leaves."}</p>
        <p>{"It works with every agent and on your phone. A chat that Noyce only follows has no message box, so it offers the side chat."}</p>
      </section>
      <section>
        <h2>{"How do I review an agent's changes?"}</h2>
        <p>{"Open Overview > Changes and select a file, or select a file in the Git pane, Activity or the command palette. The diff opens with the keyboard in its lines, so n and j work at once. Binary files and very large diffs say so instead of showing lines."}</p>
        <p>{"The header keeps everything on one row so a short pane still shows the code: the file name, File 2 of 3 with Previous file and Next file, Change 3 of 12 with Previous change and Next change, the counts of added and removed lines, View and Close. A change is a run of added or removed lines, and the count follows you as you scroll. In a narrow pane the two navigations move to a second row."}</p>
        <p>{"View holds the display options, each with a check mark when it is on:"}</p>
        <ul>
          <li>{"Inline or Side by side switches the layout."}</li>
          <li>{"Hide unchanged lines folds long runs of unchanged lines into a bar such as Show 23 unchanged lines. Select the bar to open it; Noyce loads the rest of the file the first time. Turn it off to read the whole file."}</li>
          <li>{"Ignore whitespace treats lines that differ only in spaces or tabs as unchanged, so a re-indented block stops counting as a change. If nothing else changed, the diff says Only whitespace changed."}</li>
          <li>{"Wrap lines wraps long lines instead of scrolling sideways."}</li>
        </ul>
        <p>{"These choices are remembered on this device for every diff you open."}</p>
      </section>
      <section>
        <h2>{"What did one turn change?"}</h2>
        <p>{"In a Git repository, a finished turn shows a line such as 3 files changed. Select it to see the diff of that turn alone. It holds everything that changed in the folder while the agent worked, your own edits included. If another chat worked in the same folder at that time, Noyce says so, because it cannot tell whose change is whose. Files that Git ignores are not included."}</p>
      </section>
      <section>
        <h2>{"How do I go back to an earlier message?"}</h2>
        <p>{"Point at one of your messages (tap it on a phone) and choose Edit from here. Its words go into the message box. When you send, the chat goes on from before that message, and what came after stays readable under Earlier version of this chat."}</p>
        <p>{"Choose Only the chat, or the chat and its files. For the files, Noyce first lists what goes back, comes back or is removed, and asks. It touches only files this chat changed since then, and Undo the files brings them back. Files stay as they are while an agent works in the folder, during a merge or rebase, and after a commit or a change of branch: Noyce never undoes a commit. It keeps the files of a turn in the project's own .git folder for 30 days, for the newest 100 turns of a chat. To turn that off and remove what was kept, open Settings, General, Changes per turn."}</p>
        <p>{"This works with Claude Code, Codex, Antigravity and OpenCode chats that Noyce runs, on this computer and in WSL, and from your phone in chats you share with it. Chats on SSH machines do not have it."}</p>
      </section>
      <section>
        <h2>{"Keyboard shortcuts in the diff"}</h2>
        <p>{"They work as soon as a diff opens, and whenever the diff is the pane you used last, even after a click on its header. Shortcuts do nothing while you type in a box or use a menu."}</p>
        <ul>
          <li>{"n or F7: next change. p or Shift+F7: previous change. Focus moves to the change's first line, so c then opens a comment on it."}</li>
          <li>{"j: next file. k: previous file."}</li>
          <li>{"c on a focused line number: comment on that line."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Line comments"}</h2>
        <ol>
          <li>{"Select a line number, or focus it and press c. Drag across line numbers in one block to comment on a range. Comments go on the lines of the diff; lines opened from a fold show numbers but take no comments."}</li>
          <li>{"Type in Review comment (up to 4,000 characters) and select Save comment. The comment shows under its line in the diff, as in a pull request review, with Resolve, Edit and Delete."}</li>
          <li>{"While there are comments, one slim bar under the header counts them (for example 2 open · 1 outdated). Send to picks the chat that gets them: the chat whose changes you are reviewing, or another chat in the same project that Noyce runs. A message to another chat says whose changes the comments are about."}</li>
          <li>{"Select Send. Noyce shows the message first: it starts with Diff review comments: and lists each open comment with its file, its lines as they are now, and the code it was on. Select Send again to deliver it. If the agent is working, Noyce says Review comments queued for the next turn."}</li>
        </ol>
        <p>{"Sending works the same for every agent Noyce runs, including Claude Code, Codex, Antigravity, OpenCode and other command line agents, because the comments go as an ordinary message."}</p>
      </section>
      <section>
        <h2>{"Resolve, Reopen and Outdated"}</h2>
        <p>{"Comments stay after you send them, marked Sent, so you can check the agent's fix. Select Resolve when a comment is dealt with: it leaves the diff and is not sent again. The resolved count in the bar (for example 2 resolved) shows them again, with Reopen to put one back in the next send, and Delete resolved clears them. Open comments, sent or not, all go with the next send."}</p>
        <p>{"When the agent edits the file, each comment finds its lines again by their text and the lines around them, not by line number. If lines were added above, the comment moves with its code. If its code was rewritten or removed, the comment is marked Outdated and shows the code it was on; it is never moved onto other code. Outdated comments wait in a collapsed strip at the top of the diff, such as 1 outdated comment, together with comments on other files (Open file goes to them). They can still be sent, edited, resolved or deleted."}</p>
        <p>{"Comments are saved on the computer that runs the chat, so they come back after a reload and show the same on the phone."}</p>
        <h3>{"Chats that run in another app"}</h3>
        <p>{"A chat Noyce only watches (it runs in Claude desktop, a terminal or an IDE) cannot take messages from Noyce, but you can still comment on its diff. One line above the diff says where the comments go. Send to lists the other Noyce chats in the same project, never the watched chat itself. If there is none, the bar offers Start a new chat: pick the agent, and Noyce starts a new chat in the same project folder with the review as its first message, then opens it."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"Could not save: the reason, then Your edits are kept here; try again."}</li>
          <li>{"Could not load review comments. Reopen the diff to retry."}</li>
          <li>{"Could not send review comments because the chat did not accept the message. Check the chat for its error, then send again."}</li>
          <li>{"Sent to the agent, but could not record that the comments were sent. Select Retry saving: the comments are not sent twice."}</li>
          <li>{"This review is too long to send as one message. Resolve or delete some comments, or shorten them."}</li>
          <li>{"The new chat started, but the comments did not reach it. Send again: Noyce reuses that chat instead of starting another."}</li>
          <li>{"Could not load the rest of the file: the fold says so; select it again to retry. A file too large to show in full keeps its folds closed. If the computer running the chat sends only the changed lines (an older Noyce, or a chat on an SSH host), the folds say the lines are not shown."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/workspace-layout">Workspace layout</a> · <a href="/docs/git-pane">Git pane</a> · <a href="/docs/composer">The message box</a></p>
      </section>
    </DocPage>
  );
}
