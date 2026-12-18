import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/bitbucket-integration";
const title = "How to connect Bitbucket to Claude Code and Codex";

export const metadata = pageMetadata(
  path,
  "Connect Bitbucket to Claude Code and Codex | Noyce",
  "How to connect Bitbucket Cloud to Claude Code, Codex and Antigravity: sign in from Noyce, then open, review and merge pull requests from agent work.",
);

const howto = buildHowToJsonLd(
  "Connect Bitbucket to Claude Code and Codex",
  "Create a Bitbucket API token with scopes, connect it in Noyce and open a pull request from an agent branch.",
  [
    { name: "Create a Bitbucket API token", text: "In your Atlassian account, open Security, Create and manage API tokens, select Create API token with scopes, choose Bitbucket and add the repository, pull request, pipeline and user read scopes plus pull request write." },
    { name: "Open Bitbucket settings in Noyce", text: "Open Settings, then Bitbucket." },
    { name: "Enter your details", text: "Optionally enter your workspace slug, then enter your Atlassian account email and paste the API token." },
    { name: "Save and test", text: "Select Save credentials, then Test connection, and check that Noyce shows your Bitbucket username." },
    { name: "Open a pull request", text: "In a chat, open the Git pane, select Pull request..., fill in the target branch, title and description, and select Create pull request." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "No credentials are saved",
    message: "Bitbucket credentials are not configured. Noyce needs your Atlassian account email and a Bitbucket API token to access bitbucket.org.",
    fix: "Open Settings, Bitbucket on the computer that runs Noyce, enter your email and token and select Save credentials. You also see this when you change the email without pasting a token for that account.",
  },
  {
    title: "Bitbucket rejects the credentials",
    message: "Bitbucket rejected your credentials (HTTP 401). Your Atlassian email or your API token is wrong, revoked, or expired.",
    fix: "API tokens sign in with your Atlassian account email, not your Bitbucket username. Check the email, or create a new token if the old one expired, and save again.",
  },
  {
    title: "The token is missing a scope",
    message: "Bitbucket denied this action (HTTP 403). Your API token is missing the write:pullrequest:bitbucket scope, or your account cannot do this in the repository.",
    fix: "Noyce names the missing scope. Create a new token with all the scopes listed above and save it. If the token has them, ask a workspace admin for access to the repository.",
  },
  {
    title: "Bitbucket cannot find the repository",
    message: "Bitbucket could not find acme/app (HTTP 404). The workspace or repository slug may be wrong, or your credentials cannot access this repository.",
    fix: "Run git remote get-url origin and check the workspace and repository in the path. Check that your account can open the repository on bitbucket.org.",
  },
  {
    title: "Bitbucket refuses the merge or change",
    message: "Bitbucket refused the request (HTTP 400): ... The pull request may have unmet approvals, failing builds, a branch restriction, or a merge conflict.",
    fix: "Open the pull request on Bitbucket, resolve what it lists, then try again in Noyce.",
  },
  {
    title: "Your approval is refused",
    message: "Bitbucket did not accept your approval. You opened this pull request, and Bitbucket does not let authors approve their own work.",
    fix: "Ask a teammate to approve it.",
  },
  {
    title: "The rate limit is reached",
    message: "Bitbucket API rate limit reached (HTTP 429). Too many requests were sent in a short window. Wait a minute and try again.",
    fix: "Wait a minute, then refresh.",
  },
  {
    title: "Bitbucket cannot be reached",
    message: "Could not reach Bitbucket Cloud (bitbucket.org). Your network connection may be down, or a VPN or firewall is blocking api.bitbucket.org.",
    fix: "Check that this computer can open api.bitbucket.org.",
  },
  {
    title: "The worktree has nothing to send",
    message: "Could not open the pull request: this worktree has no changes yet",
    fix: "The agent has not changed anything on this branch. Let it finish its work, then try again.",
  },
  {
    title: "The credentials cannot be saved",
    message: "Could not save Bitbucket credentials locally. Check file permissions for your Noyce home directory and try again.",
    fix: "Noyce could not write to its data folder. Check the folder permissions and the disk, then try again.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-18"
      published="2026-12-05"
      title={title}
      answer="To connect Bitbucket to Claude Code, Codex or Antigravity, run the agent in Noyce and open Settings, Bitbucket: select Sign in with Bitbucket, or enter your Atlassian account email and a Bitbucket API token. Noyce then opens pull requests from the agent's branch, shows Bitbucket Pipelines results, approvals and comments, and lets you send failed builds and comments back to the agent, approve and merge. It works with Bitbucket Cloud, not Bitbucket Data Center."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Connect Bitbucket in four steps</h2>
        <ol>
          <li>In Noyce, open Settings, then Bitbucket.</li>
          <li>Select Sign in with Bitbucket and approve in your browser. Or enter your Atlassian account email and a Bitbucket API token, select Save credentials, then Test connection.</li>
          <li>Start a Claude Code, Codex or Antigravity chat in a project whose <code>origin</code> remote is on bitbucket.org.</li>
          <li>When the agent&apos;s changes are committed, open the Git pane, select Pull request... and then Create pull request.</li>
        </ol>
        <p>The rest of this page covers each step in detail, review and merge, and the errors you may see.</p>
      </section>

      <section>
        <h2>What you need</h2>
        <ul>
          <li>A repository on Bitbucket Cloud (bitbucket.org) whose <code>origin</code> remote points there. Bitbucket Data Center is not supported.</li>
          <li>Git credentials that can already push to that remote, such as an SSH key. Noyce pushes with your normal Git setup. The token in Noyce is used only for the Bitbucket API.</li>
          <li>A Bitbucket API token. Atlassian has retired app passwords for Bitbucket Cloud, so use an API token.</li>
        </ul>
      </section>

      <section id="sign-in">
        <h2>Sign in with Bitbucket</h2>
        <p>In Settings, Bitbucket, select Sign in with Bitbucket and approve in your browser. Bitbucket connects your account, so every workspace you can see is available, and its repositories show in the repository picker (Start from a repository... in the folder chip on the new chat screen). The steps below are for connecting with an API token instead.</p>
        <p>Agents in Noyce chats can also use a typed Bitbucket tool through this sign-in: list and read pull requests, and comment. Each write asks you first, unless you change Agent tools on the same Settings page. See <Link href="/docs/mcp-tools">Noyce tools for agents</Link>.</p>
      </section>

      <section>
        <h2>Create a Bitbucket API token</h2>
        <ol>
          <li>Open your Atlassian account settings and select the Security tab.</li>
          <li>Select Create and manage API tokens, then Create API token with scopes.</li>
          <li>Enter a name, such as Noyce, and an expiry date, then select Next.</li>
          <li>Choose Bitbucket as the app and select Next.</li>
          <li>Select these scopes. Settings, Bitbucket lists the same names.
            <ul>
              <li><code>read:repository:bitbucket</code></li>
              <li><code>read:pullrequest:bitbucket</code></li>
              <li><code>write:pullrequest:bitbucket</code></li>
              <li><code>read:pipeline:bitbucket</code></li>
              <li><code>read:user:bitbucket</code>, which Test connection needs to read your account</li>
              <li><code>read:workspace:bitbucket</code>, if you fill in Workspace in Noyce</li>
            </ul>
          </li>
          <li>Select Create token and copy it. Atlassian shows it only once.</li>
        </ol>
        <p>Atlassian describes the screens in <a href="https://support.atlassian.com/bitbucket-cloud/docs/create-an-api-token/">Create an API token</a> and the scopes in <a href="https://support.atlassian.com/bitbucket-cloud/docs/api-token-permissions/">API token permissions</a>. Pull request scopes do not include repository read, so select both.</p>
      </section>

      <section>
        <h2>Connect Bitbucket in Noyce</h2>
        <ol>
          <li>Open Settings, then Bitbucket.</li>
          <li>In Workspace, optionally enter your default workspace slug, the first part of a repository address such as <code>acme</code> in bitbucket.org/acme/app. Noyce takes the workspace from each repository&apos;s remote anyway.</li>
          <li>In Atlassian account email, enter the email of the Atlassian account that created the token.</li>
          <li>In API token, paste the token.</li>
          <li>Select Save credentials.</li>
          <li>Select Test connection. Noyce reads your account, then the workspace if you entered one, and shows Connected to Bitbucket Cloud as your username.</li>
        </ol>
        <p>Noyce saves the email, workspace and token in a file in its data folder that only your user account can read. The token never appears in logs. To change only the workspace, edit it and select Save workspace; the saved token is kept. A different email needs its own token. Select Remove credentials to delete them.</p>
      </section>

      <section>
        <h2>Open a pull request from agent work</h2>
        <p>There are two ways.</p>
        <ul>
          <li><strong>From the Git pane.</strong> Commit the agent&apos;s changes, then under Remote and pull request select Pull request.... Fill in Target branch, PR title and PR description and select Create pull request. Noyce pushes the branch first. If a pull request is already open for the branch, Noyce shows it.</li>
          <li><strong>From a worktree chat.</strong> In the chat Overview, under Actions, select Open a pull request. Noyce commits all changes in the worktree, pushes the branch and opens a pull request into the branch the worktree started from, titled with the branch name.</li>
        </ul>
      </section>

      <section>
        <h2>Review, approve and merge</h2>
        <p>Select Refresh PR status in the Git pane. It shows the pull request number and state, approvals, Bitbucket Pipelines and PR comments, with Open logs next to each failed build. Comments are marked as untrusted external text, because anyone with access to the repository can write them.</p>
        <ul>
          <li>Tick failed builds or comments and select Send selected to agent. The agent gets them as a new message and can push a fix.</li>
          <li>Select Approve or Remove approval. Bitbucket does not let you approve your own pull request.</li>
          <li>Select Mark ready for review or Convert to draft.</li>
          <li>Select Merge pull request, then Confirm merge. Bitbucket may run the merge in the background, so refresh to see the result.</li>
        </ul>
        <p>Read more about the panes in the <Link href="/docs/workspace-ide">workspace guide</Link>. If a Jira issue is linked to the chat, the worktree actions also comment on it. See the <Link href="/docs/jira-integration">Jira integration</Link>.</p>
      </section>

      <section>
        <h2>Fix common Bitbucket errors</h2>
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
          <li><Link href="/docs/github-integration">GitHub integration</Link></li>
          <li><Link href="/docs/gitlab-integration">GitLab integration</Link></li>
          <li><Link href="/docs/jira-integration">Jira integration</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
