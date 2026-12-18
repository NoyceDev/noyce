import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/gitlab-integration";
const title = "How to connect GitLab to Claude Code and Codex";

export const metadata = pageMetadata(
  path,
  "Connect GitLab to Claude Code and Codex | Noyce",
  "How to connect GitLab to Claude Code, Codex and Antigravity: sign in or add a token in Noyce, then open and review merge requests from agent work.",
);

const howto = buildHowToJsonLd(
  "Connect GitLab to Claude Code and Codex",
  "Create a GitLab personal access token with the api scope, connect it in Noyce and open a merge request from an agent branch.",
  [
    { name: "Create a personal access token", text: "In GitLab, open your avatar, Edit profile, Access tokens, create a token with the api scope and copy it." },
    { name: "Open GitLab settings in Noyce", text: "Open Settings, then GitLab." },
    { name: "Enter the host and token", text: "Keep gitlab.com or enter your self-hosted GitLab address, then paste the token." },
    { name: "Test and save", text: "Select Test connection, check that Noyce shows your GitLab username, then select Save token." },
    { name: "Open a merge request", text: "In a chat, open the Git pane, select Pull request... under Remote and pull request, fill in Target branch, MR title and MR description, and select Create merge request." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "No token is saved",
    message: "GitLab token is not configured. Noyce needs a Personal Access Token to talk to gitlab.com.",
    fix: "Open Settings, GitLab, paste a token with the api scope and select Save token.",
  },
  {
    title: "GitLab rejects the token",
    message: "GitLab rejected your Personal Access Token (HTTP 401). The token may be invalid, revoked, or expired.",
    fix: "Create a new token with the api scope, paste it and select Save token. GitLab tokens expire, by default within a year.",
  },
  {
    title: "The token lacks the api scope",
    message: "Your GitLab token does not have the api scope. GitLab accepted the token, but Noyce needs the api scope to open, approve and update merge requests.",
    fix: "Test connection shows this on GitLab 16 or later. Create a new token with the api scope and save it.",
  },
  {
    title: "GitLab denies an action",
    message: "GitLab denied this action (HTTP 403). Your Personal Access Token is missing the required api scope or lacks project permissions.",
    fix: "Check that the token has the api scope. If it does, ask a project maintainer for a role that can push and open merge requests.",
  },
  {
    title: "The host changed and the token is needed again",
    message: "The GitLab host changed from gitlab.com to git.example.com, so the saved token was not kept. A token only goes to the host it was saved for.",
    fix: "Paste a personal access token created on the new host, then select Save token. Settings also shows this before you save.",
  },
  {
    title: "GitLab cannot find the project",
    message: "GitLab could not find project group/app (HTTP 404). The remote path may be wrong or your token cannot access this repository.",
    fix: "Run git remote get-url origin in the project and check the path. Check that your GitLab account can open the project.",
  },
  {
    title: "A merge request already exists",
    message: "GitLab already has a merge request for this branch (HTTP 409). Noyce cannot open a second one.",
    fix: "Refresh the Git pane to see the existing merge request, or close it in GitLab and try again.",
  },
  {
    title: "GitLab cannot be reached",
    message: "Could not reach GitLab at git.example.com. The server may be offline, blocked by a VPN or firewall, or using an invalid host URL.",
    fix: "Check the GitLab host in Settings, including the port and http or https. Check that this computer can open the GitLab site.",
  },
  {
    title: "Merge is not available",
    message: "Merging from Noyce is supported for GitHub and Bitbucket Cloud only, and this remote is GitLab.",
    fix: "Merge the merge request on GitLab. Noyce shows its state when you refresh.",
  },
  {
    title: "Your approval is refused",
    message: "GitLab did not accept your approval (HTTP 403). Either you opened this merge request and project rules stop authors approving it, or your token lacks the api scope.",
    fix: "Ask a teammate to approve, or replace the token with one that has the api scope.",
  },
  {
    title: "The project is on a different GitLab host",
    message: "This project's origin remote is on git.corp.example, but Settings > GitLab is set to gitlab.other.example.",
    fix: "Noyce only talks to the GitLab host saved in Settings. If the remote's host is your GitLab server, enter it as the GitLab host, paste a token for it and save.",
  },
  {
    title: "The token cannot be saved",
    message: "Could not save GitLab credentials locally. Check file permissions for your Noyce home directory and try again.",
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
      answer="To connect GitLab to Claude Code, Codex or Antigravity, run the agent in Noyce and open Settings, GitLab: select Sign in with GitLab on GitLab.com, or paste a personal access token with the api scope for self-hosted GitLab. Noyce then opens merge requests from the agent's branch, shows pipelines, approvals and comments in the Git pane, and lets you send failed pipelines and review comments back to the agent."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Connect GitLab in four steps</h2>
        <ol>
          <li>In Noyce, open Settings, then GitLab.</li>
          <li>On GitLab.com, select Sign in with GitLab and approve in your browser. On self-hosted GitLab, enter the host, paste a personal access token with the <code>api</code> scope, select Test connection, then Save token.</li>
          <li>Start a Claude Code, Codex or Antigravity chat in a project whose <code>origin</code> remote is on that GitLab host.</li>
          <li>When the agent&apos;s changes are committed, open the Git pane, select Pull request... and then Create merge request.</li>
        </ol>
        <p>The rest of this page covers each step in detail, the review loop and the errors you may see.</p>
      </section>

      <section>
        <h2>What you need</h2>
        <ul>
          <li>A Git repository whose <code>origin</code> remote points to GitLab.com or to your own GitLab server.</li>
          <li>Git credentials that can already push to that remote, such as an SSH key. Noyce pushes with your normal Git setup.</li>
          <li>A GitLab account with a role that can push branches and open merge requests in the project.</li>
          <li>A personal access token with the <code>api</code> scope.</li>
        </ul>
      </section>

      <section id="sign-in">
        <h2>Sign in with GitLab</h2>
        <p>For GitLab.com, select Sign in with GitLab in Settings, GitLab and approve in your browser. Your repositories then show in the repository picker (Start from a repository... in the folder chip on the new chat screen). For self-hosted GitLab, or if you prefer, use a personal access token as below.</p>
        <p>Agents in Noyce chats can also use a typed GitLab tool through this sign-in: list and read merge requests, comment, create issues, and close or reopen them. Each write asks you first, unless you change Agent tools on the same Settings page. See <Link href="/docs/mcp-tools">Noyce tools for agents</Link>.</p>
      </section>

      <section>
        <h2>Create a GitLab personal access token</h2>
        <ol>
          <li>In GitLab, select your avatar, then Edit profile.</li>
          <li>In the left sidebar, open Access tokens (Access, Personal access tokens on newer versions).</li>
          <li>Start a new token. If GitLab asks which kind, choose the classic personal access token, which GitLab calls a legacy token.</li>
          <li>Enter a name, such as Noyce, and an expiry date. GitLab allows up to 365 days unless your administrator changed the limit.</li>
          <li>Select the <code>api</code> scope.</li>
          <li>Create the token and copy it. It usually starts with <code>glpat-</code>, and GitLab shows it only once.</li>
        </ol>
        <p>GitLab describes the current screens in <a href="https://docs.gitlab.com/user/profile/personal_access_tokens/">Personal access tokens</a>.</p>
      </section>

      <section>
        <h2>Connect GitLab in Noyce</h2>
        <ol>
          <li>Open Settings, then GitLab.</li>
          <li>In GitLab host, keep <code>gitlab.com</code>, or enter your server, such as <code>git.example.com</code> or <code>https://git.example.com</code>. Add the port if your server uses one, such as <code>git.example.com:8443</code>. Noyce uses https unless you type <code>http://</code>.</li>
          <li>Paste the token into Personal access token.</li>
          <li>Select Test connection. Noyce reads your GitLab user and, on GitLab 16 or later, checks that the token has the api scope. It shows Connected to your host as your username.</li>
          <li>Select Save token.</li>
        </ol>
        <p>Noyce saves the token in a file in its data folder that only your user account can read. It is not stored in the operating system keychain and never appears in logs. Select Remove token to delete it.</p>
        <p>To move to another GitLab server, change the host and paste a token for that server before you save or test. Noyce never sends a saved token to a different host, so it does not keep the old token when the host changes.</p>
      </section>

      <section>
        <h2>How Noyce recognizes a GitLab project</h2>
        <p>Noyce reads the <code>origin</code> remote of the project. Remotes on gitlab.com are always treated as GitLab. For a self-hosted server, the remote&apos;s host must match the GitLab host in Settings. HTTPS and SSH remotes both work, and an SSH port is ignored. Noyce saves one GitLab host at a time. If a project looks like GitLab but its host does not match, Noyce names both hosts and tells you what to change.</p>
      </section>

      <section>
        <h2>Open a merge request from agent work</h2>
        <p>There are two ways.</p>
        <ul>
          <li><strong>From the Git pane.</strong> Commit the agent&apos;s changes. Under Remote and pull request, select Pull request... to check the branch. Noyce detects GitLab and switches to merge request wording. Fill in Target branch, MR title and MR description and select Create merge request. Noyce pushes the branch to origin, then creates the merge request. If one is already open for the branch, Noyce shows it instead.</li>
          <li><strong>From a worktree chat.</strong> In the chat Overview, under Actions, select Open a pull request. Noyce commits all changes in the worktree, pushes the branch and opens a merge request into the branch the worktree started from, titled with the branch name.</li>
        </ul>
        <p>Learn more about worktrees and the Git pane in the <Link href="/docs/workspace-ide">workspace guide</Link>. If a Jira issue is linked to the chat, the worktree action also comments on it. See the <Link href="/docs/jira-integration">Jira integration</Link>.</p>
      </section>

      <section>
        <h2>Review the merge request with the agent</h2>
        <p>Select Refresh MR status to update it. The Git pane shows the merge request number, its state, approvals, Pipelines and MR comments, with Open logs next to each failed pipeline. Comments are marked as untrusted external text, because anyone with access to the project can write them.</p>
        <ul>
          <li>Tick failed pipelines or comments and select Send selected to agent. The agent gets them as a new message and can push a fix.</li>
          <li>Select Approve or Remove approval. GitLab may stop you approving a merge request you opened.</li>
          <li>Select Mark ready for review or Convert to draft.</li>
          <li>Merge on GitLab. Noyce does not merge GitLab merge requests.</li>
        </ul>
        <p>If Slack is connected, opening a merge request sends a PR opened message. See the <Link href="/docs/slack-integration">Slack integration</Link>.</p>
      </section>

      <section>
        <h2>Fix common GitLab errors</h2>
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
          <li><Link href="/docs/bitbucket-integration">Bitbucket integration</Link></li>
          <li><Link href="/docs/jira-integration">Jira integration</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
