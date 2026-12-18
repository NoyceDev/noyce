import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/slack-integration";
const title = "How to connect Slack to Claude Code and Codex";

export const metadata = pageMetadata(
  path,
  "Claude Code Slack Integration: Alerts and Posts | Noyce",
  "How to connect Slack to Claude Code, Codex and Antigravity: add a bot token in Noyce for agent alerts in a channel and agent posts you approve.",
);

const howto = buildHowToJsonLd(
  "Connect Slack to Claude Code and Codex",
  "Create a Slack app with a bot token, connect it in Noyce settings and choose a channel for agent notifications.",
  [
    { name: "Create a Slack app", text: "Open api.slack.com/apps, select Create New App and pick your workspace." },
    { name: "Add bot token scopes", text: "In OAuth & Permissions, add the chat:write and channels:read bot token scopes. Add groups:read for private channels." },
    { name: "Install the app and copy the token", text: "Select Install to Workspace, then copy the Bot User OAuth Token that starts with xoxb-." },
    { name: "Invite the bot to a channel", text: "In Slack, open the channel and run /invite with your app name." },
    { name: "Connect in Noyce", text: "Open Settings, Slack, choose Bot token (xoxb), paste the token, select Test connection, then Save." },
    { name: "Pick a channel and test", text: "Choose a default channel, then select Send test message under Notifications." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "The token does not start with xoxb-",
    message: "Slack bot tokens start with xoxb-. Open your Slack app -> OAuth & Permissions -> Bot User OAuth Token.",
    fix: "You pasted a different kind of token, such as a user token (xoxp-) or an app-level token (xapp-). Copy the Bot User OAuth Token from OAuth & Permissions instead.",
  },
  {
    title: "Slack rejected the token",
    message: "Slack rejected the token. It may be mistyped, expired, or revoked.",
    fix: "The token was copied with a typo, or the app was uninstalled or reinstalled. Open OAuth & Permissions, copy the current Bot User OAuth Token, paste it in Noyce and test again.",
  },
  {
    title: "A scope is missing",
    message: "Slack token is missing the `chat:write` scope.",
    fix: "Noyce names the missing scope. Add it under Bot Token Scopes, select Reinstall to Workspace, then paste the token in Noyce again and save.",
  },
  {
    title: "Private channels are not listed",
    message: "Only public channels are listed. To pick a private channel, add the groups:read scope to your Slack app, reinstall it, and reload this list.",
    fix: "Add groups:read, reinstall the app, invite the bot to the private channel, then select Refresh next to the channel picker.",
  },
  {
    title: "The bot is not in the channel",
    message: "The Slack bot is not in `#deploys`. Open `#deploys` in Slack and run `/invite` to add your bot, then try again.",
    fix: "Bots can only post in channels they belong to. In Slack, open the channel and run /invite @your-app-name. The channel picker marks these channels with Bot not in this channel.",
  },
  {
    title: "The channel no longer exists",
    message: "Slack could not find channel `#deploys`.",
    fix: "The channel was deleted, archived or renamed. Select Refresh and pick an active channel as the default or as the project override.",
  },
  {
    title: "No channel is selected",
    message: "No Slack channel selected. Pick a default channel in Settings > Slack before sending notifications.",
    fix: "With a bot token, Noyce needs a default channel. Pick one under Channels.",
  },
  {
    title: "The webhook URL is invalid or revoked",
    message: "Invalid Slack webhook URL. It must start with `https://hooks.slack.com/services/`.",
    fix: "Copy the full URL from Incoming Webhooks in your Slack app. You also see this message when Slack reports that a saved webhook was removed. In that case, add a new webhook and paste its URL.",
  },
  {
    title: "The saved credential is for the other method",
    message: "The saved Slack credential does not match the chosen connection method.",
    fix: "You switched between Bot token and Incoming webhook. Paste a credential for the method you chose and select Save, or switch back.",
  },
  {
    title: "Slack is rate limiting",
    message: "Slack rate-limited requests for 30s. Noyce will pause Slack notifications until the cooldown ends.",
    fix: "Nothing to change. Noyce waits for the time Slack asks for, up to 15 minutes, and then sends again.",
  },
  {
    title: "The system secret store is locked",
    message: "Noyce could not save the Slack credential in your system secret store (Keychain, Credential Manager or Secret Service).",
    fix: "Unlock your keychain and try again. On Linux, Noyce needs a running Secret Service, such as GNOME Keyring or KWallet.",
  },
  {
    title: "Slack cannot be reached",
    message: "Could not reach Slack (the connection failed). Check your internet connection, proxy, or firewall and try again.",
    fix: "Check that this computer can open slack.com. A VPN, proxy or firewall may block it.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-18"
      published="2026-12-05"
      title={title}
      answer="To connect Slack to Claude Code, Codex or Antigravity, run the agent in Noyce and add a Slack bot token (xoxb-...) or an incoming webhook URL in Settings, Slack. Noyce then posts to a channel when an agent finishes, needs your input or approval, hits an error, or opens a pull request, and with a bot token agents can post a message after you approve it. This is a setting in Noyce, not a plugin installed into Claude Code, and alerts carry only metadata, never chat text."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Connect Slack in four steps</h2>
        <ol>
          <li>At <a href="https://api.slack.com/apps">api.slack.com/apps</a>, create an app with the <code>chat:write</code> and <code>channels:read</code> bot token scopes, install it to your workspace and copy the Bot User OAuth Token.</li>
          <li>In Slack, run <code>/invite @your-app-name</code> in the channel you want to use.</li>
          <li>In Noyce, open Settings, Slack, choose Bot token (xoxb), paste the token, select Test connection, then Save.</li>
          <li>Pick a Default channel and select Send test message.</li>
        </ol>
        <p>The rest of this page covers each step in detail, the webhook method, which events are sent and the errors you may see.</p>
      </section>

      <section>
        <h2>What you need</h2>
        <ul>
          <li>The Noyce desktop app, running on the computer where your agents work.</li>
          <li>A Slack workspace where you can create and install apps. Some workspaces need an admin to approve new apps.</li>
        </ul>
      </section>

      <section>
        <h2>Choose a connection method</h2>
        <p>Noyce offers two methods in Settings, Slack, under Connection method.</p>
        <ul>
          <li><strong>Bot token (xoxb).</strong> Recommended. You pick the channel in Noyce, can send each project to its own channel, and Test connection checks the token with Slack.</li>
          <li><strong>Incoming webhook.</strong> Posts to the one channel you chose when you created the webhook in Slack. There is no channel picker and no per-project routing.</li>
        </ul>
      </section>

      <section>
        <h2>Create a Slack app with a bot token</h2>
        <ol>
          <li>Open <a href="https://api.slack.com/apps">api.slack.com/apps</a> and select Create New App. Give it a name, such as Noyce, and pick your workspace.</li>
          <li>Open OAuth &amp; Permissions. Under Scopes, Bot Token Scopes, select Add an OAuth Scope and add <code>chat:write</code> (post messages) and <code>channels:read</code> (list public channels).</li>
          <li>To post in a private channel, also add <code>groups:read</code>. Without it, Noyce lists public channels only.</li>
          <li>Select Install to Workspace and allow the app.</li>
          <li>Copy the Bot User OAuth Token shown under OAuth Tokens. It starts with <code>xoxb-</code>.</li>
          <li>In Slack, open each channel you want to use and run <code>/invite @your-app-name</code>. A bot can only post in channels it belongs to.</li>
        </ol>
        <p>Slack documents these steps in its <a href="https://docs.slack.dev/app-management/quickstart-app-settings">app quickstart</a>.</p>
      </section>

      <section>
        <h2>Connect Slack in Noyce</h2>
        <ol>
          <li>Open Settings, then Slack.</li>
          <li>Under Connection method, choose Bot token (xoxb).</li>
          <li>Paste the token into Bot User OAuth Token.</li>
          <li>Select Test connection. Noyce asks Slack to verify the token and shows Connection verified for your workspace name. Nothing is saved yet.</li>
          <li>Select Save. Noyce stores the token in your operating system keychain (Keychain on macOS, Credential Manager on Windows, Secret Service on Linux) and turns notifications on.</li>
          <li>Under Channels, open Default channel and pick a channel. Use Refresh after you invite the bot to a new channel.</li>
          <li>Under Notifications, select Send test message. A message that starts with [Noyce] should appear in the channel.</li>
        </ol>
      </section>

      <section>
        <h2>Use an incoming webhook instead</h2>
        <ol>
          <li>In your Slack app, open Incoming Webhooks and turn on Activate Incoming Webhooks.</li>
          <li>Select Add New Webhook to Workspace, choose the channel and select Authorize.</li>
          <li>Copy the URL under Webhook URLs for Your Workspace. It starts with <code>https://hooks.slack.com/services/</code>.</li>
          <li>In Noyce, open Settings, Slack, choose Incoming webhook, paste the URL into Incoming Webhook URL and select Save.</li>
          <li>Select Send test message. For webhooks, Test connection only checks the URL format, because Slack offers no way to check a webhook without posting to it.</li>
        </ol>
        <p>Slack explains webhooks in <a href="https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/">Sending messages using incoming webhooks</a>.</p>
      </section>

      <section>
        <h2>Send each project to its own channel</h2>
        <p>With a bot token, you can route a project to a different channel. Under Per-project channel override, type the project folder name (for example <code>my-app</code>) or its full folder path into Add project override, then pick a channel. Noyce checks the full path first, then the folder name, and falls back to the default channel.</p>
      </section>

      <section>
        <h2>Which events reach Slack</h2>
        <p>Each switch under Notifications controls one kind of message. All four are on by default.</p>
        <ul>
          <li><strong>Agent finished:</strong> a long turn finished, or a running chat ended.</li>
          <li><strong>Agent needs input or approval:</strong> an agent is waiting for you to allow or deny a step.</li>
          <li><strong>Agent errored:</strong> an agent stopped with an error.</li>
          <li><strong>PR opened by an agent:</strong> a pull request or merge request was opened from Noyce. The message links to it.</li>
        </ul>
        <p>The first three follow the rules in Settings, Notifications. If you turn off Long work finished there, Slack gets no finished messages either. A turn counts as long after 2 minutes by default. Noyce sends the same event for the same project and agent at most once a minute, so a busy agent does not flood the channel.</p>
        <p>A message looks like this: <code>[Noyce] my-app - Claude Code needs input or approval</code>.</p>
      </section>

      <section>
        <h2>What Noyce sends to Slack</h2>
        <p>Only metadata: the project folder name, the agent name, the event and, for pull requests, the link. Chat text, prompts, session titles and file contents are never sent. Noyce escapes Slack markup in names, so a folder name cannot ping a channel.</p>
        <p>Notifications only send messages and never read your channels. To let teammates ask an agent for work from Slack, add a <Link href="/docs/bots">bot</Link>: it listens over Socket Mode for mentions and direct messages, and each request waits for your approval before anything runs. To answer an agent while you are away from your desk, use <Link href="/docs/approve-from-phone">approvals from your phone</Link>.</p>
      </section>

      <section>
        <h2>Let agents post to Slack</h2>
        <p>With a bot token connected, agents in your chats get a <code>noyce_slack</code> tool that posts a message to a channel by ID or name. Each post asks you first, on the desktop or your phone, showing the channel and the exact text. Agent tools in Settings, Slack changes that: Ask first, Allow, or Off. A Slack connected with an incoming webhook cannot be used by agents. See <Link href="/docs/mcp-tools#integration-tools">Noyce tools for agents</Link>.</p>
      </section>

      <section>
        <h2>Disconnect Slack</h2>
        <p>Select Disconnect, then Yes, disconnect. Noyce removes the token or webhook URL from the keychain and clears the Slack settings. Notifications stop at once. To remove the app from your workspace too, uninstall it in your Slack app settings.</p>
      </section>

      <section>
        <h2>Fix common Slack errors</h2>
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
          <li><Link href="/docs/jira-integration">Jira integration</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
