import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/jira-integration";
const title = "How to connect Jira to Claude Code and Codex";

export const metadata = pageMetadata(
  path,
  "Claude Code Jira Integration: How to Connect | Noyce",
  "How to connect Jira to Claude Code, Codex and Antigravity: sign in to Jira Cloud in Noyce, start a chat from an issue and update it from the agent.",
);

const howto = buildHowToJsonLd(
  "Connect Jira to Claude Code and Codex",
  "Create an Atlassian API token, connect your Jira Cloud site in Noyce and start an agent chat from a Jira issue.",
  [
    { name: "Create an Atlassian API token", text: "Open id.atlassian.com/manage-profile/security/api-tokens, select Create API token, name it, pick an expiry date and copy the token." },
    { name: "Open Jira settings in Noyce", text: "Open Settings, then Jira." },
    { name: "Enter your site, email and token", text: "Enter your site URL such as https://your-team.atlassian.net, your Atlassian account email and the API token." },
    { name: "Test and save", text: "Select Test connection, check that Noyce shows your Jira name, then select Save." },
    { name: "Start work from an issue", text: "Open Tasks in the left pane and choose Jira, select an issue, choose a project folder and an agent, and select Start chat or Start in worktree." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "The site URL is not accepted",
    message: "Enter a valid Jira Cloud site URL starting with https:// (for example, https://your-team.atlassian.net).",
    fix: "Use the address you open Jira at, starting with https://. Enter only the site, not a board or issue link.",
  },
  {
    title: "Jira rejects the email or token",
    message: "Jira rejected your email or API token. The token may be expired, revoked, or copied with extra spaces.",
    fix: "Check that the email is the Atlassian account that created the token. Tokens expire, so create a new one if needed. If you made the token with Create API token with scopes, create one with Create API token instead.",
  },
  {
    title: "Jira denies permission",
    message: "Jira denied permission for this action. Your account does not have access to this project or issue.",
    fix: "Noyce acts as your Jira account. Ask a Jira administrator for access to the project, or for permission to comment on or move its issues.",
  },
  {
    title: "Jira cannot find the site or issue",
    message: "Jira could not find the requested site or issue.",
    fix: "Check the spelling of the site URL and the issue key, and check that the issue was not deleted or moved to another project.",
  },
  {
    title: "A transition is not allowed",
    message: "Jira did not allow this transition. The issue's current workflow status cannot move to the selected transition.",
    fix: "Jira only offers transitions that are valid from the issue's current status. Load the project's transitions again and pick one that fits, or move the issue by hand in Jira.",
  },
  {
    title: "No issues to read transitions from",
    message: "Jira has no issues in ENG to read transitions from.",
    fix: "Noyce reads the transitions from the most recently updated issue in the project. Check the project key, or create one issue in the project and select Load transitions again.",
  },
  {
    title: "A different site needs the token again",
    message: "The Jira site changed from https://a.atlassian.net to https://b.atlassian.net, so the saved API token was not kept.",
    fix: "You changed the site URL. Paste an API token for the new site, then select Save or Test connection.",
  },
  {
    title: "The Jira site cannot be reached",
    message: "Could not reach the Jira site (your-team.atlassian.net: the connection failed).",
    fix: "Check your internet connection and the site URL. A VPN, proxy or firewall may block the site.",
  },
  {
    title: "Jira is not connected",
    message: "Jira is not connected yet. Open Settings > Jira, enter your site URL, email, and API token, then save your connection.",
    fix: "Save the connection in Settings, Jira first. The issues list offers an Open Jira settings button for this.",
  },
  {
    title: "Settings cannot be saved",
    message: "Could not save or read Jira settings. Check that Noyce's data folder is writable and try again.",
    fix: "Noyce could not write to its data folder. Check the disk and the folder permissions, then try again.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-31"
      published="2026-12-05"
      title={title}
      answer="To connect Jira to Claude Code, Codex or Antigravity, run the agent in Noyce and open Settings, Jira: select Sign in with Jira, or enter your Jira Cloud site URL, Atlassian email and an API token. You can then start a chat from a Jira issue with its key, summary and description as the first prompt, let the agent search, comment on and move issues with your approval, and have Noyce comment on the issue when you open a pull request or merge the work. This is a setting in Noyce, not a plugin installed into Claude Code."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Connect Jira in four steps</h2>
        <ol>
          <li>In Noyce, open Settings, then Jira.</li>
          <li>Select Sign in with Jira and pick your site in the browser. Or enter your site URL, Atlassian account email and an API token, select Test connection, then Save.</li>
          <li>Open Tasks, choose Jira and select an issue.</li>
          <li>Choose the project folder and the agent (Claude Code, Codex or Antigravity), then select Start chat or Start in worktree.</li>
        </ol>
        <p>The rest of this page covers each step in detail, automatic comments and transitions, and the errors you may see. This guide is for Jira Cloud.</p>
      </section>

      <section>
        <h2>What you need</h2>
        <ul>
          <li>A Jira Cloud site, such as <code>https://your-team.atlassian.net</code>. Noyce uses the Jira Cloud REST API with email and API token sign-in.</li>
          <li>An Atlassian account that can browse the projects you work in. To use automatic comments and transitions, it also needs permission to comment on and transition issues.</li>
          <li>The Noyce desktop app. Jira settings and the issue picker run on the desktop.</li>
        </ul>
      </section>

      <section id="sign-in">
        <h2>Sign in with Jira</h2>
        <p>In Settings, Jira, select Sign in with Jira. Atlassian opens in your browser and asks which site to use on its own page; pick the one with your projects. No API token is needed. The steps below are for connecting with an API token instead.</p>
        <p>Agents in Noyce chats can also use a typed Jira tool through this sign-in: search and read issues, comment, move an issue with a transition, and create issues. Each write asks you first, unless you change Agent tools on the same Settings page. See <Link href="/docs/mcp-tools">Noyce tools for agents</Link>.</p>
      </section>

      <section>
        <h2>Create an Atlassian API token</h2>
        <ol>
          <li>Sign in at <a href="https://id.atlassian.com/manage-profile/security/api-tokens">id.atlassian.com/manage-profile/security/api-tokens</a>.</li>
          <li>Select Create API token. Do not pick Create API token with scopes: Noyce signs in at your site address, and Atlassian documents scoped tokens for its separate api.atlassian.com gateway.</li>
          <li>Enter a name, such as Noyce, and choose an expiry date. Atlassian allows 1 to 365 days.</li>
          <li>Select Create, then copy the token. Atlassian shows it only once.</li>
        </ol>
        <p>Atlassian describes this in <a href="https://support.atlassian.com/atlassian-account/docs/manage-api-tokens-for-your-atlassian-account/">Manage API tokens for your Atlassian account</a>. The token acts with your own Jira permissions.</p>
      </section>

      <section>
        <h2>Connect Jira in Noyce</h2>
        <ol>
          <li>Open Settings, then Jira.</li>
          <li>In Site URL, enter your site, for example <code>https://your-team.atlassian.net</code>. It must start with https://. A trailing slash is removed.</li>
          <li>In Account email, enter the Atlassian email that created the token.</li>
          <li>In API token, paste the token.</li>
          <li>Select Test connection. Noyce asks Jira who you are and shows Connected to Jira as your name and email.</li>
          <li>Select Save. Noyce keeps the token in a private file in its data folder, readable only by your user account. It is never written to the settings database or to logs.</li>
        </ol>
        <p>To replace the token later, paste a new one and select Save. If you change the site URL, paste a token again before you save or test. Noyce never pairs a saved token with a new site, so it is never sent to an address it was not created for.</p>
      </section>

      <section>
        <h2>Start an agent chat from a Jira issue</h2>
        <ol>
          <li>Select Tasks in the left pane and choose Jira, or Browse issues in Settings, Jira.</li>
          <li>By default the list shows unresolved issues assigned to you, newest first. Type a key or words from the summary to filter, or turn off Assigned to me.</li>
          <li>With Assigned to me off, the list shows everyone&apos;s unresolved issues, the ones changed last first. A search then also finds issues that are done.</li>
          <li>For a custom search, open Browse issues in Settings, Jira, select JQL and enter a query. While a JQL query is set, the search box and Assigned to me are paused. Jira refuses a query that only sorts, so name at least a project, a person or a date.</li>
          <li>Select an issue, then choose the Project folder and the Agent: Claude Code, Codex or Antigravity.</li>
          <li>Select Start chat to work in the project folder, or Start in worktree to work on a new branch named after the key, such as <code>eng-42</code> for ENG-42.</li>
        </ol>
        <p>Noyce starts a chat with the agent you chose, links the issue to it, and sends the key, summary and description as the first message.</p>
      </section>

      <section>
        <h2>Link an issue to an existing chat</h2>
        <p>Open the chat and select the Jira button in the session header. Pick the issue and select Link. The header then shows the issue key, which opens the issue in Jira, and its status, which Noyce refreshes when you open the chat. Select the unlink button next to the key to remove the link.</p>
      </section>

      <section>
        <h2>Update Jira when you open a pull request or merge</h2>
        <p>For a chat that runs in its own worktree and has a linked issue, two actions in the chat Overview update Jira:</p>
        <ul>
          <li><strong>Open a pull request:</strong> Noyce adds a comment such as <em>Pull request opened from Noyce (branch eng-42)</em> with the pull request link.</li>
          <li><strong>Merge into the project:</strong> Noyce adds a comment that the worktree branch was merged.</li>
        </ul>
        <p>To move the issue as well, add a transition rule:</p>
        <ol>
          <li>In Settings, Jira, under Automatic transitions per project, type the project key, such as ENG.</li>
          <li>Select Load transitions. Noyce reads the transitions available on the most recently updated issue in that project.</li>
          <li>Choose a transition for When a pull request is opened, When a pull request is merged, or both.</li>
          <li>Select Add rule. The rule applies to every linked issue in that project.</li>
        </ol>
        <p>Jira only allows transitions that are valid from an issue&apos;s status at that moment. If Jira refuses, the comment is still posted and the result message tells you the transition failed. A slow or failing Jira never blocks the Git action.</p>
      </section>

      <section>
        <h2>Disconnect Jira</h2>
        <p>Select Disconnect in Settings, Jira. Noyce deletes the saved token, clears the site, email and transition rules, and removes every issue link from your chats. To revoke the token itself, delete it on the Atlassian API tokens page.</p>
      </section>

      <section>
        <h2>Fix common Jira errors</h2>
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
          <li><Link href="/docs/bitbucket-integration">Bitbucket integration</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
