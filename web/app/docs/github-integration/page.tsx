import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/github-integration";
const title = "GitHub integration: pull requests and CI with your agents";

export const metadata = pageMetadata(
  path,
  "GitHub Pull Requests with Claude Code and Codex | Noyce",
  "Connect GitHub to Noyce through the gh CLI to open pull requests from agent work, read CI checks and reviews, and send fixes back to the agent.",
);

const howto = buildHowToJsonLd(
  "Connect GitHub to Noyce",
  "Install the GitHub CLI, sign in once and open a pull request from an agent branch in Noyce.",
  [
    { name: "Install the GitHub CLI", text: "Install gh from cli.github.com on the computer that runs Noyce, or inside the WSL distribution that holds your project." },
    { name: "Sign in", text: "Run gh auth login in a terminal, choose GitHub.com and finish the sign-in in your browser." },
    { name: "Check the sign-in", text: "Run gh auth status and check that it shows your account as logged in." },
    { name: "Check the remote", text: "Make sure the project's origin remote points to the repository on github.com." },
    { name: "Open a pull request", text: "In a chat, open the Git pane, select Pull request..., fill in the target branch, title and description, and select Create pull request." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "gh is missing or signed out",
    message: "GitHub CLI (gh) is not installed or not signed in. Install it and run `gh auth login`, or push the branch yourself.",
    fix: "Install gh and run gh auth login. If you installed gh while Noyce was running, quit and reopen Noyce so it finds the new program.",
  },
  {
    title: "The branch was pushed but no pull request was created",
    message: "Pushed my-branch to origin, but PR creation failed: GitHub CLI is not signed in.",
    fix: "Your commits are on GitHub already. Run gh auth login, then select Create pull request again.",
  },
  {
    title: "There is no origin remote",
    message: "This repository has no \"origin\" remote to push to.",
    fix: "Add the GitHub repository as origin, for example with git remote add origin followed by the repository address.",
  },
  {
    title: "The worktree has nothing to send",
    message: "Could not open the pull request: this worktree has no changes yet",
    fix: "The agent has not changed anything on this branch. Let it finish, then try again.",
  },
  {
    title: "Your approval is refused",
    message: "GitHub did not accept your approval (HTTP 403). Your GitHub CLI sign-in cannot review this repository: it may lack the repo scope, or you may not have access.",
    fix: "Run gh auth refresh -s repo, or ask for access to the repository. GitHub also stops you approving your own pull request.",
  },
  {
    title: "The gh sign-in expired",
    message: "GitHub rejected the GitHub CLI sign-in (HTTP 401). The login is missing or expired. Run gh auth login in a terminal, then try again.",
    fix: "Run gh auth login again.",
  },
  {
    title: "A check log cannot be fetched",
    message: "Could not fetch log for check 'build': no valid run ID is attached.",
    fix: "Noyce reads logs for GitHub Actions runs only. For other CI services, open the check link in your browser and paste the failure into the chat.",
  },
  {
    title: "gh is not set up inside WSL",
    message: "GitHub access is unavailable inside WSL Ubuntu. Run gh auth login there, then retry.",
    fix: "Projects in WSL use the gh inside that distribution. Install gh in WSL and sign in there as well.",
  },
  {
    title: "Git does not trust the folder",
    message: "Git does not trust this project's ownership. Check the folder owner in that environment, then retry.",
    fix: "The folder belongs to another user. Fix the owner, or mark it safe with git config --global --add safe.directory and the folder path.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      published="2026-12-05"
      title={title}
      answer="Noyce works with GitHub through the GitHub CLI (gh), so there is no token to paste into Noyce. Install gh, run gh auth login once, and Noyce uses that sign-in to open pull requests from agent work, show CI checks and review comments, send failures back to Claude Code, Codex or Antigravity, approve, merge, and list GitHub issues as tasks."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>What you need</h2>
        <ul>
          <li>Git, and a project whose <code>origin</code> remote points to a repository on github.com.</li>
          <li>Git credentials that can push to that remote. Noyce pushes with your normal Git setup.</li>
          <li>The <a href="https://cli.github.com/">GitHub CLI</a> (gh), installed where the project lives and signed in. For a project inside WSL, that means gh inside the WSL distribution.</li>
        </ul>
        <p>Noyce runs gh in the project folder for pull requests, checks and reviews, so it always uses your current gh sign-in.</p>
      </section>

      <section id="sign-in">
        <h2>Sign in with GitHub to pick repositories</h2>
        <p>To start a chat from a GitHub repository, and for the GitHub tools agents use, sign in under Settings, GitHub.</p>
        <ol>
          <li>Select Sign in with GitHub. GitHub opens in your browser; approve there and come back.</li>
          <li>Settings then shows Pick your repositories. Select Choose repositories to open GitHub&apos;s install page for the Noyce app, and choose the repositories Noyce may use. The page notices when you are done.</li>
          <li>To change the list later, use Change which ones under the same section.</li>
        </ol>
        <p>If the app is not installed yet, the repository picker (Start from a repository... in the folder chip on the new chat screen) shows Choose repositories on GitHub. If the GitHub CLI is signed in on this computer, Noyce uses that sign-in when the app is not installed, so you can skip the app.</p>
      </section>

      <section>
        <h2>Set up the GitHub CLI</h2>
        <ol>
          <li>Install gh by following the steps for your system at <a href="https://cli.github.com/">cli.github.com</a>.</li>
          <li>In a terminal, run <code>gh auth login</code>. Choose GitHub.com, pick HTTPS or SSH, and sign in through the browser.</li>
          <li>Run <code>gh auth status</code> and check that your account shows as logged in.</li>
          <li>If approvals fail later, add the repo scope with <code>gh auth refresh -s repo</code>.</li>
        </ol>
        <p>GitHub documents the options in the <a href="https://cli.github.com/manual/gh_auth_login">gh auth login manual</a>.</p>
      </section>

      <section>
        <h2>Open a pull request from agent work</h2>
        <p>There are two ways.</p>
        <ul>
          <li><strong>From the Git pane.</strong> Commit the agent&apos;s changes, then under Remote and pull request select Pull request.... Fill in Target branch, PR title and PR description and select Create pull request. Noyce pushes the branch, then runs gh to create the pull request. If one is already open for the branch, Noyce shows it.</li>
          <li><strong>From a worktree chat.</strong> In the chat Overview, under Actions, select Open a pull request. Noyce commits all changes in the worktree, pushes the branch and opens a pull request into the branch the worktree started from, with the title and body filled from the commits.</li>
        </ul>
        <p>Noyce never force-pushes. Read more about worktrees and the Git pane in the <Link href="/docs/workspace-ide">workspace guide</Link>.</p>
      </section>

      <section>
        <h2>Run the pull request review loop</h2>
        <p>The Pull request row in the chat Overview shows the pull request for the chat&apos;s branch in plain words, such as #42 open · 2 checks failing, Draft, Merged or None yet. Select it to open the pull request tab, or the create form when there is none yet:</p>
        <ul>
          <li><strong>Conversation</strong> lists the review threads with file, line and the diff lines around each. Reply, Resolve, or tick threads and select Send selected to agent. Review text is untrusted, because anyone who can comment on the repository can write it. Noyce marks it that way for the agent; read it before you send it.</li>
          <li><strong>Checks</strong> lists CI with state and duration. Show log reads a failed GitHub Actions job log. Send failing checks to agent sends the failures with their trimmed logs so the agent can fix the build.</li>
          <li><strong>Re-check every 45 seconds while this tab is open</strong> keeps the checks current. With <strong>Send new check failures to the agent</strong> also on, Noyce sends each check that fails after you turn it on, once. Both are off until you turn them on.</li>
          <li><strong>Draft from changes</strong> in the create form asks the chat&apos;s agent to write a title, a description and a suggested commit message, labelled with the agent&apos;s name, or Template when no agent could write it. Pick another branch as Target branch to stack the pull request on it, tick Create as draft if you want, then select Create pull request.</li>
        </ul>
        <p>The Git pane offers the same checks and comments with Send selected to agent, plus these actions:</p>
        <ul>
          <li>Approve. GitHub does not let Noyce remove an approval later, so use Dismiss review on GitHub for that.</li>
          <li>Mark ready for review or Convert to draft.</li>
          <li>Merge pull request, then Confirm merge. If GitHub refuses, for example because a required check failed or a review is missing, Noyce shows the reason GitHub gave. Fix it on the pull request and merge again.</li>
        </ul>
      </section>

      <section>
        <h2>Work on GitHub issues</h2>
        <p>Select Tasks in the left pane and choose GitHub, then the project in Repository. Noyce lists that repository&apos;s issues through gh, with Assigned to me, open and closed filters and a search box. Select an issue, then Start in worktree to start a chat on its own branch, or send it to a chat you already have. See <Link href="/docs/tasks">Tasks</Link>. To start from Jira issues instead, see the <Link href="/docs/jira-integration">Jira integration</Link>.</p>
      </section>

      <section>
        <h2>Get a Slack message when a pull request opens</h2>
        <p>If Slack is connected, every pull request opened from Noyce posts a message with its link. See the <Link href="/docs/slack-integration">Slack integration</Link>.</p>
      </section>

      <section>
        <h2>Fix common GitHub errors</h2>
        {problems.map((p) => (
          <div key={p.title}>
            <h3>{p.title}</h3>
            <p>Noyce says: <em>{p.message}</em></p>
            <p>{p.fix}</p>
          </div>
        ))}
      </section>

      <section>
        <h2>Other integration guides</h2>
        <ul>
          <li><Link href="/docs/gitlab-integration">GitLab integration</Link></li>
          <li><Link href="/docs/bitbucket-integration">Bitbucket integration</Link></li>
          <li><Link href="/docs/jira-integration">Jira integration</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
