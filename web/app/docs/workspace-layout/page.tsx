import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/workspace-layout",
  "Arrange the Noyce Workspace: Panes, Overview and Activity",
  "Dock and move panes in a grid of up to nine, save layout presets, use Overview, follow and clear the Activity feed and open anything with Quick open."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/workspace-layout"
      updated="2026-12-24"
      published="2026-12-05"
      title="Arrange the Workspace: Panes, Overview and Activity"
      answer="A chat in Noyce is a workspace: the conversation plus panes for the Overview, files, diffs, terminals, Git and a browser. Panes sit in a grid of up to nine. You can dock, move, group and resize them, save the arrangement as a preset, and open anything with Quick open. On a phone one pane shows at a time."
    >
      <section>
        <h2>{"Which panes are there?"}</h2>
        <ul>
          <li>{"Chat: the conversation and the message box. It cannot be closed."}</li>
          <li>{"Overview: everything about the chat in sections. See the list below."}</li>
          <li>{"File and Diff: one pane per open file or diff."}</li>
          <li>{"Terminal: the agent terminal or a workspace terminal."}</li>
          <li>{"Git: the Git pane."}</li>
          <li>{"Pull request and Workers: a pull request, or this chat's workers and plans. Each opens from its Overview row."}</li>
          <li>{"Browser: a web page view on the desktop app."}</li>
        </ul>
        <p>{"The chat header is one row: the drag handle, the folder name, then Preview ports, Git, Jira and Add pane (the + button). Add pane opens New workspace terminal, Main agent terminal or Browser, other chats, and other running agents' terminals under Attach another running agent. When the pane is narrow, the folder name shortens first and then the buttons show only their icons."}</p>
        <p>{"Agents can arrange the panes of their own chat too: they can open the browser, the agent terminal, a diff, a file, Overview or Git, and change how much of a split a pane takes. See Noyce tools for agents."}</p>
        <p>{"Browser goes to the browser pane you used last, so it does not stack up new panes. When a browser pane is already open, New browser pane opens another one beside it."}</p>
      </section>
      <section id="sidebar">
        <h2>{"The sidebar"}</h2>
        <p>{"The sidebar on the left lists your projects, chats and pages such as Tasks. Pin sidebar open keeps it in place. When it is unpinned, it opens while the pointer rests on its narrow rail, the same as with the toggle button, and pushes the content over instead of covering it. It closes when the pointer leaves, or after you pick a chat or a page."}</p>
      </section>
      <section>
        <h2>{"How do I arrange panes?"}</h2>
        <ul>
          <li>{"Drag a pane by its grip handle (Drag NAME). A highlight shows the exact place it will take. Drop near an edge to Dock left, Dock right, Dock above or Dock below. Drop anywhere else on a pane, or on its header, to Add as a tab. Press Escape to cancel."}</li>
          <li>{"Move workspace pane in the title bar does the same with menus, and can also swap two panes: pick a Pane, a Placement (Left of, Right of, Above, Below, Tab with, Swap with) and a Target, then select Move pane."}</li>
          <li>{"Drag a divider to resize. With the keyboard, focus a divider and use the arrow keys; Home resets it to half. Dragging a divider almost to the edge closes that pane, except Chat."}</li>
          <li>{"In a tab group, Open active tab in separate pane splits the tab out again. Each tab has a close button; closing a terminal or chat tab hides it and it keeps running."}</li>
          <li>{"File, diff and terminal panes have Tool layout in their header. Dock tools moves the open tools to the left, right, top or bottom of the chat, and Split tools or Group as tabs puts them side by side or in one tab group. Other panes stay where they are."}</li>
        </ul>
        <p>{"The workspace shows up to nine panes. When nine are open and you open another file, diff, terminal, chat, browser the Git pane or the Workers pane, Noyce asks Replace which pane? Pick the pane to close and the new one takes its place. Terminals and chats you close keep running. Press Escape to cancel. On a window 1099 pixels wide or less, at most two columns show."}</p>
      </section>
      <section>
        <h2>{"Layout presets"}</h2>
        <p>{"Select Overview layout in the Overview header. Dock Overview moves it Left, Right, Top or Bottom. Preset offers Chat first, Overview left and Stacked, plus presets you saved. Save as preset asks for a Preset name. Maximize Overview gives the Overview the whole window and Restore Overview brings the chat back. Undo layout steps back through the last 10 changes, and Reset layout returns to the default with the Overview on the right."}</p>
        <p>{"Saved presets lists the presets you saved, each with Rename and Delete. Rename asks for a new name that is not already in use. Delete asks first and leaves the layout on screen as it is."}</p>
        <p>{"Picking a dock edge moves only the Overview; every other pane stays where you put it. A saved preset puts its panes back in their places, and panes it does not know stay open. Use Undo layout to step back. Layouts and presets are saved per workspace in this app. The buttons and the Command palette use the same names, such as Reset layout and Dock Overview left."}</p>
      </section>
      <section>
        <h2>{"What is in the Overview?"}</h2>
        <p>{"The Overview is a short list of rows. A row with a small arrow (→) opens a pane; a row with a chevron opens below itself. The words on the right say what is there, such as +23 -7, No conflicts, Running 2 or None yet. From top to bottom, rows appear when they apply:"}</p>
        <ul>
          <li>{"Agent terminal and Workspace terminal open those terminals in a pane. Each says Open while its terminal is open."}</li>
          <li>{"Changes lists changed files with Git letters, line counts and how many commits are to push or pull."}</li>
          <li>{"Merge conflicts predicts conflicts with other worktrees: No conflicts, or how many files clash. When the check could not run it says Not checked; point at it to read why. A chat without a project folder has no Merge conflicts or Workers row."}</li>
          <li>{"Files is the folder tree. Sources lists files attached to the chat. Artifacts, shown once an agent reply links a file, lists those files."}</li>
          <li>{"Tasks, Pull request and Workers each have their own guide. Pull request and Workers open in a pane; Workers holds both one-task workers and plans that split a job into several workers."}</li>
          <li>{"Browser opens the browser pane you used last and shows what is open there, or how many notes are waiting to be sent. After you close the browser its tabs wait in the background and the row says Hidden with the number of tabs; select it to bring them back. See the browser pane guide for Annotate."}</li>
          <li>{"Devices lets agents test on phones, simulators, windows and remote machines."}</li>
          <li>{"State shows what Noyce recorded about the chat: open requests, tasks, tests, decisions and changed files. Tick a request off, remove what is wrong, or rename the topic."}</li>
          <li>{"Show on phone shares the chat with your phone. Actions has resume and worktree actions."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Activity feed"}</h2>
        <p>{"Select Show activity in the title bar to open Activity: one list of events across all chats and worktrees, like a notification list. Each row shows the chat, a status such as Started, Approval needed, Waiting for you, Finished, Failed or Edits, and how long ago it happened. Repeated errors or approval requests from one chat share a row with a count. Rows that need you have the same yellow dot as a waiting chat in the sidebar and say why and what to do next. Select a row to open its chat, or its diff for Edits."}</p>
        <p>{"Filter by All agents, All worktrees or Needs attention only, and select Clear filters to reset. Load older activity pages back 30 items at a time; the feed refreshes every 5 seconds, and rows that happened since you last opened Activity are marked new."}</p>
        <p>{"To keep the list short, point at a row and select Dismiss (the X on the right), or select Clear all to dismiss everything the current filters show. Undo appears for a few seconds after either. Dismissed rows stay hidden after a restart and on your phone and the web console, because the desktop keeps the list. Dismissing only tidies the feed: a waiting approval is still waiting in its chat, and a row comes back if the chat needs you again later."}</p>
        <p>{"The number on the Activity button counts only things that need you and are still open: a chat waiting for an approval or an answer, or a session that stopped with an error. It goes away by itself when you deal with them anywhere, in the chat, from your phone, or when the session moves on. Started, finished and edit events never add to it."}</p>
        <p>{"Activity comes from the computer that runs your agents. On a connected phone or the web console it shows that computer's feed; the website demo shows sample activity."}</p>
      </section>
      <section>
        <h2>{"Quick open and search"}</h2>
        <ul>
          <li>{"Ctrl+P (Cmd+P) opens Quick open: files, open tabs, panes, chats and workspaces. Up to 20 files and 50 results show. It does not open the print dialog; to print a web page, use Print in the browser pane menu."}</li>
          <li>{"Ctrl+K (Cmd+K) opens the same list under the name Search chats."}</li>
          <li>{"Ctrl+Shift+P (Cmd+Shift+P) opens the Command palette. Type > in Quick open to switch to commands. Layout commands include Reset layout, Undo layout, Maximize Overview and Dock Overview left."}</li>
          <li>{"The Messages tab searches the text of every chat on this computer."}</li>
          <li>{"Ctrl+F (Cmd+F) in a chat opens Find in chat, also in the chat's three-dot menu and on a phone. It searches the whole conversation, not only the messages on screen: what you and the agents said and the steps they took, whichever agent or model wrote them. Enter goes to the next result, Shift+Enter to the previous one, and Esc closes it. While your computer is away, a phone searches only the messages saved on it and says so. The browser and file panes keep their own find."}</li>
          <li>{"With text selected in a chat's history, Ctrl+L (Cmd+L) quotes it into the message box and Ctrl+Shift+L (Cmd+Shift+L) asks about it in a side chat. In the web console these replace the browser's own Ctrl+L only while chat text is selected. See Quote and ask in side chat on the message box page."}</li>
        </ul>
        <p>{"File search covers the whole repository from the root. After you type a folder path such as src/, it lists only that folder's direct children."}</p>
      </section>
      <section>
        <h2>{"On a phone"}</h2>
        <p>{"On a screen 760 pixels wide or less, one pane shows at a time with a Back to chat bar. The Overview starts closed, and layout controls and drag handles are hidden."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/editor-and-diff">Editor and diff review</a> · <a href="/docs/terminals">Terminals</a> · <a href="/docs/git-pane">Git pane</a> · <a href="/docs/search-ai-coding-history">Search your chats</a> · <a href="/docs/workspace-ide">Workspace overview</a> · <a href="/docs/media-player">Media player</a></p>
      </section>
    </DocPage>
  );
}
