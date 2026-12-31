import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/browser-pane",
  "Browser Pane, Annotate and Preview Ports | Noyce",
  "Preview your app in Noyce's built-in browser, annotate a page with notes for the agent, let agents read pages, and open worktree ports."
);

const howto = buildHowToJsonLd("Preview a worktree's dev server in Noyce", "Start a dev server in a worktree and open it in the browser pane.", [
  { name: "Start the server", text: "In a worktree chat, start your dev server so it listens on the PORT Noyce sets for the worktree." },
  { name: "Find it", text: "Select Preview ports in the chat toolbar. Noyce lists the servers listening in the worktree's port range." },
  { name: "Open it", text: "Select Open in pane to load it in the browser pane, or Open in browser for your system browser." },
  { name: "Show the agent", text: "Select Annotate in the browser toolbar, click the parts of the page you want changed, write a note for each, then select Send to your agent." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/browser-pane"
      updated="2026-12-31"
      published="2026-12-05"
      title="Browser Pane, Annotate and Preview Ports"
      answer="The Noyce desktop app has a built-in browser pane for previewing your app next to the chat. You and the agent share its tabs: the agent can open pages, read them, take screenshots, and click, type and scroll, always in view and stoppable, but it cannot read your passwords or cookies or type into card or bank fields. Preview ports shows each worktree's dev servers so you can open them in one click."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"Where does it work?"}</h2>
        <p>{"Pages load in the browser pane only in the Noyce desktop app. In the web console and on a phone the pane says This device cannot embed the page because it lacks the isolated desktop browser, and offers to open the page in your system browser."}</p>
      </section>
      <section>
        <h2>{"How do I open it?"}</h2>
        <p>{"Select Browser in the Overview, or Add pane > Browser. The Browser row shows what is open (for example localhost:3000), how many notes are waiting to be sent, or Not open. It opens the browser pane you used last. When no pane is open yet and the chat's worktree has a preview address, it opens that address."}</p>
      </section>
      <section>
        <h2>{"Using the browser"}</h2>
        <ul>
          <li>{"Tabs: up to nine. New tab, Move left and Move right (Alt+Left and Alt+Right), and the close button (x) on each tab. Each tab shows the site's icon, or a globe when the site has none."}</li>
          <li>{"Address bar: Search or enter an address. A bare host name opens over https, localhost over http, and other text searches the web. Only http and https addresses are allowed."}</li>
          <li>{"Bookmark this page adds a star. The zoom chip shows the site's zoom; select it to reset."}</li>
          <li>{"Tools menu: Find in page (Ctrl+F), Zoom in, Zoom out, Reset zoom, Print, Developer tools (F12), History, Downloads, Show bookmarks bar, Clear browsing data and Open in system browser."}</li>
          <li>{"Clear browsing data removes history, cookies and site data, or cached files for the Last hour, Last 24 hours, Last 7 days or All time. It touches only the Noyce browser. Copies of your chats that Noyce kept before an update may still hold older history; delete them in Settings > About."}</li>
        </ul>
        <p>{"A page stays open while you look at another chat or another part of Noyce: when you come back it is where you left it, with its sign-in, its scroll position and what you typed. It loads again only when you reload it. Noyce keeps up to eight such pages; after that the one you left longest ago is closed and loads again when you return. Closing a tab closes its page."}</p>
        <p>{"All chats of a Noyce profile share one browser, so a site you sign in to in one chat is signed in for the others. Another profile has a browser of its own."}</p>
      </section>
      <section>
        <h2>{"Can agents click and type in the browser?"}</h2>
        <p>{"Yes, in the browser pane of their own chat, through the noyce_browser tool, for example to fill in a form and check the result. Each action shows above the page as Agent is controlling this tab, the page gets a copper outline while it runs, and Stop agent ends it at once. Noyce asks for no extra confirmation: the agent's own permission settings decide whether it may use the tool."}</p>
        <p>{"Agents can act in any account signed in to the Noyce browser, and a page can contain text meant to mislead an agent. Noyce marks everything it reads from a page as data, not instructions, and never lets an agent type into card, bank or verification-code fields. An agent may type into a password field when you let it sign in; what it types is never shown in the pane or stored by Noyce. To keep agents to reading pages, turn off Settings > Agents > Let agents control the browser pane."}</p>
      </section>
      <section>
        <h2>{"Annotate: show the agent what to change"}</h2>
        <p>{"Annotate lets you point at parts of a page and send notes about them to the chat's agent in one message. It works in the Noyce desktop app, on http and https pages."}</p>
        <ol>
          <li>{"Select Annotate in the browser toolbar, or press Ctrl+Shift+A. A bar says Click anything on the page to leave a note. Drag to mark an area. While it is on, clicks on the page do not follow links or press buttons."}</li>
          <li>{"Click an element, or drag to mark an area. A note box opens with What should change?. Press Enter to add the note, Shift+Enter for a new line, or Escape to cancel."}</li>
          <li>{"Each note becomes a numbered pin on the page. Pins follow the page when you scroll. Click a pin to edit or remove its note."}</li>
          <li>{"The tray under the page shows the count, for example 3 notes, and Send to your agent. Open the tray to see each note with its screenshot, edit or remove notes, or add a Message for all notes."}</li>
          <li>{"Select Send to send one message: your message first, then each note with its page address, the element's selector, its text, key styles, trimmed markup and a screenshot of the spot. Put in message box instead places it in the message box so you can check it before sending."}</li>
        </ol>
        <p>{"After sending, the pins clear, Annotate turns off and Noyce says, for example, Sent 3 notes to Claude Code. If sending fails, Noyce says why and keeps your notes. Press Escape or select Done to stop annotating."}</p>
        <p>{"Notes belong to the page they were made on. If the page changes, Noyce clears them and says so."}</p>
        <h3>{"Which agents see the screenshots?"}</h3>
        <p>{"Screenshots are attached as PNG files, and the message lists their paths. Claude Code, Codex, Antigravity and OpenCode can open them. Other command-line agents still get every note's words, selector and markup; the tray tells you when an agent may not be able to look at pictures."}</p>
        <h3>{"What is left out"}</h3>
        <p>{"Annotate runs apart from the page's own scripts, so the page cannot read your notes. The markup sent to the agent has no form values, no password or text box contents and no scripts, and text that looks like a key or token is replaced with [redacted]. A screenshot shows what was on screen, so close anything private before you add a note."}</p>
        <p>{"On the website and phone there is no Annotate button. Attach a screenshot in the message box to show the agent a page."}</p>
      </section>
      <section>
        <h2>{"What can an agent do in the browser?"}</h2>
        <p>{"Agents can ask to open an address, list the tabs, read a tab's text or take a screenshot, through the Noyce tools for agents or the noyce browser command. Requests go to the first browser pane of the chat that is open in the desktop app. A strip shows Agent requests open ADDRESS or Agent action in progress; the action runs once the pane has been visible for two seconds. Select Stop agent action to stop it. Page text is passed to the agent as untrusted content."}</p>
        <p>{"If the chat is not open in the desktop app, the agent gets Could not reach the browser because Noyce is offline. Start Noyce Desktop and retry. Only one request per chat can wait at a time."}</p>
      </section>
      <section>
        <h2>{"Page checks"}</h2>
        <p>{"Noyce has no automatic page check in this version. To see a page's console errors, open it in the browser pane and open its developer tools (F12)."}</p>
      </section>
      <section>
        <h2>{"Preview ports"}</h2>
        <p>{"Each worktree reserves 20 ports between 20000 and 29999, and agents in it get PORT set to the first one. Select Preview ports in the chat toolbar to see Reserved TCP ports and the servers listening there. For each server, Open in pane opens it in the browser pane, Open in browser opens your system browser, and Copy URL copies the address. Select Refresh after you start a server."}</p>
        <ul>
          <li>{"This workspace has no reserved ports. Open a chat in a managed worktree to use preview ports."}</li>
          <li>{"No listening servers detected in this worktree. Start a dev server that uses PORT, then refresh."}</li>
          <li>{"On the website and phone the addresses point at your desktop, so copy them to open there."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/worktrees">Worktrees</a> · <a href="/docs/devices-and-targets">Devices and targets</a> · <a href="/docs/mcp-tools">Noyce tools for agents</a> · <a href="/docs/orchestration-and-qa">Orchestration and QA</a></p>
      </section>
    </DocPage>
  );
}
