import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/tasks",
  "Start Work from GitHub, Linear and Jira Issues | Noyce",
  "Browse GitHub and Linear issues in a chat's Overview, create a worktree for one, and send its details to the agent. Jira issues link from the sidebar."
);

const howto = buildHowToJsonLd("Start work from an issue", "Pick a GitHub or Linear issue in Noyce and hand it to the agent in the current chat.", [
  { name: "Open Tasks", text: "In a chat, open Overview and expand Tasks." },
  { name: "Find the issue", text: "Choose GitHub or Linear, pick Open, Closed or All, and type in Filter tasks." },
  { name: "Select it", text: "Select an issue to see its summary and the branch name Noyce suggests." },
  { name: "Hand it over", text: "Select Create worktree for a separate branch, or Send context to post the issue to the agent." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/tasks"
      title="Start Work from GitHub, Linear and Jira Issues"
      answer="The Tasks section in a chat's Overview lists GitHub issues for the chat's repository and Linear issues for your account. Select one to create a worktree for it or to send its details to the agent. Jira issues have their own picker, opened from Jira issues in the sidebar."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"What do I need first?"}</h2>
        <ul>
          <li>{"GitHub: the GitHub CLI (gh) installed and signed in with gh auth login, and a chat whose folder is a Git repository with a GitHub remote."}</li>
          <li>{"Linear: a Linear API key with read-only scope in the LINEAR_API_KEY environment variable of the environment Noyce starts from. Restart Noyce after you set it."}</li>
          <li>{"Jira: connect Jira Cloud in Settings > Jira. See the Jira integration guide."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I find an issue?"}</h2>
        <p>{"In a chat, open Overview and expand Tasks. Choose GitHub or Linear, pick Open, Closed or All in the state filter, and type in Filter tasks. Ten issues show per page; use Previous and Next to move between pages and Refresh to load again. When Noyce is offline it shows the last list with Showing cached tasks (offline)."}</p>
      </section>
      <section>
        <h2>{"What can I do with an issue?"}</h2>
        <p>{"Select an issue to see its key, title, summary and an Open link to the issue page. Branch shows the branch name Noyce suggests for it."}</p>
        <ul>
          <li>{"Create worktree makes a Git worktree on that branch from the chat's repository, so the work stays apart from your checkout. A message shows the branch it created."}</li>
          <li>{"Send context posts the issue's details to the agent in this chat as a message. It is turned off for chats that Noyce only watches."}</li>
        </ul>
        <p>{"Issue text comes from outside your computer. Read it before you ask an agent to act on it."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"GitHub CLI is unavailable. Install gh and sign in there, then retry."}</li>
          <li>{"GitHub access is unavailable. Run gh auth login there, then retry."}</li>
          <li>{"Open a git workspace to load GitHub issues. The chat's folder is not a Git repository."}</li>
          <li>{"Linear is not configured. Set LINEAR_API_KEY (read-only scope) in your environment to view Linear issues."}</li>
          <li>{"Linear access was revoked or unauthorized. Update LINEAR_API_KEY to reconnect, then restart Noyce."}</li>
          <li>{"Worktree creation is already in progress for this task. Wait for the first request to finish."}</li>
        </ul>
        <p>{"When the chat runs in WSL, the GitHub messages name the WSL environment: install and sign in to gh inside that distribution."}</p>
      </section>
      <section>
        <h2>{"Jira issues"}</h2>
        <p>{"After you connect Jira in Settings > Jira, select Jira issues in the sidebar to browse and pick an issue. In a chat, the Jira button in the toolbar links an issue to the chat; the linked issue shows as a badge with an unlink button. Jira can move a linked issue automatically when its pull request opens or merges. The Jira integration guide covers setup and transition rules."}</p>
      </section>
      <section>
        <h2>{"From the CLI"}</h2>
        <p>{"Run noyce target tasks --provider github or noyce target tasks --provider linear to list issues as JSON. Add --session ID to use a chat's repository. The daemon must be running."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/jira-integration">Jira integration</a> · <a href="/docs/github-integration">GitHub integration</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/workers">Workers</a></p>
      </section>
    </DocPage>
  );
}
