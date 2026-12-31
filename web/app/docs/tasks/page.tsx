import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/tasks",
  "Start Work from GitHub, Linear and Jira Issues | Noyce",
  "Tasks lists GitHub, Linear and Jira issues in one page. Filter to your own, then start a chat or worktree for one, or send it to a chat."
);

const howto = buildHowToJsonLd("Start work from an issue", "Pick a GitHub, Linear or Jira issue in Noyce and hand it to an agent.", [
  { name: "Open Tasks", text: "Select Tasks in the left pane, or Tasks in the bottom bar on a phone." },
  { name: "Choose the source", text: "Pick GitHub, Linear or Jira. For GitHub, pick the project whose repository to read." },
  { name: "Find the issue", text: "Keep Assigned to me on for your own work, choose Open, Closed or All, and search by word or key." },
  { name: "Hand it over", text: "Select the issue, choose the project folder, agent and model, then Start in worktree or Start chat. Or pick a chat under Or send it to a chat and select Send." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/tasks"
      updated="2026-12-31"
      published="2026-12-05"
      title="Start Work from GitHub, Linear and Jira Issues"
      answer="Tasks, in the left pane, lists issues from GitHub, Linear and Jira in one page. Choose a source, keep Assigned to me on to see your own work, and select an issue to read it. Start in worktree opens a new chat on its own branch with the issue as the first message; Send gives it to a chat that is already working."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"What do I need first?"}</h2>
        <ul>
          <li>{"GitHub: the GitHub CLI (gh) installed and signed in with gh auth login, and a project in Noyce that was cloned from GitHub."}</li>
          <li>{"Linear: sign in with Linear in Settings, Linear (or paste a personal API key there). Linear connects the workspace your browser is signed in to; switch workspace on Linear's page before you approve if you are in more than one."}</li>
          <li>{"Jira: connect Jira Cloud in Settings, Jira. See the Jira integration guide."}</li>
        </ul>
        <p>{"A source that is not connected says so in the page, with a button to its settings."}</p>
      </section>
      <section>
        <h2>{"How do I find an issue?"}</h2>
        <ul>
          <li>{"GitHub reads the issues of the project you pick in Repository."}</li>
          <li>{"Linear reads every team in your workspace. Search matches titles and keys such as ENG-42."}</li>
          <li>{"Jira reads unresolved issues on your site. Search matches keys and summaries."}</li>
        </ul>
        <p>{"Assigned to me is on when the page opens; turn it off to see everyone's issues. Show picks Open, Closed or All for GitHub and Linear. Twenty issues show per page, with Previous and Next. A list you have opened shows at once when you come back to it, and is asked for again when it is older than five minutes, while the page stays open, or when you select Refresh. Noyce remembers the source you used last. When a source cannot be reached, the page shows the last list it saw and says so."}</p>
      </section>
      <section>
        <h2>{"What can I do with an issue?"}</h2>
        <p>{"Select an issue to see its status, who it is assigned to, its labels and description, and a link to open it on the site it came from. Then:"}</p>
        <ul>
          <li>{"Start in worktree starts a new chat in its own Git worktree, on a branch named after the issue (the page shows the name), and sends the issue as the first message."}</li>
          <li>{"Start chat does the same in the project folder itself, without a worktree."}</li>
          <li>{"Or send it to a chat posts the issue to a chat you already have, and opens that chat."}</li>
        </ul>
        <p>{"When you have added SSH machines in Settings, Machines, Runs on picks where the new chat starts. Pick a machine and the chat starts in that machine's project folder, with the agents found there. See Agents on a remote machine over SSH."}</p>
        <p>{"A Jira issue is also linked to the chat, so the chat shows it as a badge and Jira can move it when the pull request opens or merges. Issue text comes from outside your computer: read it before you ask an agent to act on it."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"This project folder is not a git repository, or has no GitHub remote: pick a project that was cloned from GitHub in Repository."}</li>
          <li>{"GitHub CLI is unavailable, or GitHub access is unavailable: install gh, run gh auth login, then Refresh. When the project is in WSL, do this inside that distribution."}</li>
          <li>{"Linear is not configured: sign in with Linear in Settings, Linear."}</li>
          <li>{"Could not start a chat: the message says why; Retry runs it again. A worktree branch with the same name that already exists also stops it."}</li>
        </ul>
      </section>
      <section>
        <h2>{"On a phone"}</h2>
        <p>{"Tasks is in the bottom bar and works the same through your computer, Jira included. A phone can name only folders Noyce already knows as projects."}</p>
      </section>
      <section>
        <h2>{"From the CLI"}</h2>
        <p>{"Run noyce target tasks --provider github or noyce target tasks --provider linear to list issues as JSON. Add --session ID to use a chat's repository. The daemon must be running."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/jira-integration">Jira integration</a> · <a href="/docs/github-integration">GitHub integration</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/remote-ssh">Agents over SSH</a> · <a href="/docs/workers">Workers</a></p>
      </section>
    </DocPage>
  );
}
