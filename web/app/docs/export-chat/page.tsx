import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
import { CopyCommand } from "../../components/CopyCommand";

export const metadata = pageMetadata(
  "/docs/export-chat",
  "Export a Chat as Markdown for a Manual Handoff | Noyce",
  "Copy or save a whole Noyce chat as Markdown, with a handoff brief on top, to paste into another agent or keep. Every message, secrets redacted."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/export-chat"
      published="2026-12-05"
      updated="2026-12-22"
      title="Export a Chat as Markdown for a Manual Handoff"
      answer="Every chat in Noyce has an Export chat button. It copies or saves the whole conversation as one Markdown file: a short handoff brief on top, then every message in order. Paste it into any agent, in Noyce or anywhere else, and it can pick up where the chat left off. You can also keep the file as a record of the work."
    >
      <section>
        <h2>{"Export from a chat"}</h2>
        <p>{"Open a chat and select the Export chat icon (an arrow out of a box). It sits at the right end of the toolbar above the chat, and in the header of every chat pane you open beside it. The menu has three choices:"}</p>
        <ul>
          <li>{"Copy as Markdown: the whole chat on your clipboard, ready to paste into another agent."}</li>
          <li>{"Save as Markdown file: downloads a .md file named after the chat and the date. On a phone it opens the share sheet, where you can save it to your files."}</li>
          <li>{"Copy handoff brief only: just the header and the brief, when the next agent needs the gist and not the full history."}</li>
        </ul>
        <p>{"The menu says Exporting... while your computer builds the file, then a message says how much it exported, for example Copied the whole chat: 214 messages and 80 tool steps. It works the same on the desktop app, the website and your phone, and for chats running outside Noyce that you can only watch."}</p>
      </section>
      <section>
        <h2>{"What is in the file?"}</h2>
        <ul>
          <li>{"A header with the chat title, the project folder, the branch (and worktree, if the chat has one), and every agent and model the chat used, in order."}</li>
          <li>{"A handoff brief: the original request, the latest request, where the work stands (the agent's last reply), the questions the agent left open, and the files with uncommitted changes in the folder. It is built from the same summary Noyce gives an agent when you switch models, and it is labelled as such so the reader checks it against the transcript."}</li>
          <li>{"The full transcript: who said what and when, including the agent's thinking notes. Where the chat moved to another agent, a line marks the switch."}</li>
          <li>{"Tool steps in compact lists. Long tool output is cut at 2,000 characters, with a note saying how much was cut."}</li>
        </ul>
      </section>
      <section>
        <h2>{"What changes in Noyce 2.5?"}</h2>
        <p>From 2.5, which is not out yet, the brief at the top of the file is the same one a switch sends: open requests, rules, failing tests, decisions, changed files and the latest conversation. <a href="/docs/handoff-brief">See an example</a>.</p>
      </section>
      <section>
        <h2>{"Is it the whole chat or only what I have scrolled to?"}</h2>
        <p>{"The whole chat. The chat view loads history a page at a time as you scroll up, but the export reads every stored message from the database on your computer, across every agent the chat went through after a model switch or a handoff."}</p>
        <p>{"A very long chat is kept under 4 MB so it stays easy to paste and open. If it would be larger, the earliest messages are left out and the file says so at the top of the transcript; the brief still carries the original request."}</p>
      </section>
      <section>
        <h2>{"Secrets"}</h2>
        <p>{"Text that looks like an API key, token or password is replaced with <REDACTED> before the file leaves your computer, using the same redaction Noyce applies to stored chat history and handoffs. Read the file before you share it outside your team: a name, a path or a customer detail is not a secret to the redaction and stays in."}</p>
      </section>
      <section>
        <h2>{"Export from a terminal"}</h2>
        <CopyCommand command="noyce session export CHAT_ID --out chat.md" />
        <p>{"Without --out the Markdown prints to the terminal, so you can pipe it into another tool. --brief exports only the header and the handoff brief. Find chat IDs with noyce session list. The Noyce app (or noyce daemon) must be running."}</p>
      </section>
      <section>
        <h2>{"If the export fails"}</h2>
        <p>{"The menu shows what went wrong and a Try again button. If the website or phone says your desktop cannot export chats yet, update Noyce on your computer. If a copy is blocked because the export took a moment, the menu offers Copy now; if copying is blocked entirely, use Save as Markdown file and copy from the file."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/model-switching">Model switching</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/handoff-evals">Handoff evals</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
