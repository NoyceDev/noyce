import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/bots";
const title = "Bots: let people ask an agent from Slack, GitHub or Linear";

export const metadata = pageMetadata(
  path,
  "Bots for Slack, GitHub and Linear | Noyce",
  "Let teammates ask Claude Code, Codex or another agent for work from Slack, GitHub or Linear. The bot replies in the thread and can open a draft PR.",
);

const howto = buildHowToJsonLd(
  "Add a bot in Noyce",
  "Connect Slack, GitHub or Linear, choose who can ask, which agent answers and whether requests wait for your approval.",
  [
    { name: "Open Bots", text: "In Noyce, open Automations, then Bots, and select Add a bot." },
    { name: "Name the bot", text: "Give it a name, such as Reviewer. Add a word that picks it if several bots share one account." },
    { name: "Connect", text: "Choose Slack, GitHub or Linear, add the token or sign-in it needs, and select Test connection." },
    { name: "Choose where and which agent", text: "Pick the repositories or teams to watch, the project folder, the agent with its model and effort, and fallbacks." },
    { name: "Choose who can ask", text: "List the people (and for Slack, channels) allowed to ask. Everyone else gets a polite no. Turn on Ask me first if every request should wait for your approval." },
    { name: "Choose pull requests", text: "Pick Never, When asked or Always. Noyce opens a draft pull request for the request's own branch; merging stays with you." },
    { name: "Save", text: "Select Save and turn on. Requests from listed people start right away, or wait in the approvals bar when the bot asks first." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "No app-level token is saved",
    message: "No app-level token is saved, so Noyce cannot listen to Slack.",
    fix: "In your Slack app, turn on Socket Mode, create an app-level token with the connections:write scope on the Basic Information page, and paste it in the bot's setup or in Settings, Slack.",
  },
  {
    title: "That token cannot open a Socket Mode connection",
    message: "That token cannot open a Socket Mode connection.",
    fix: "You pasted the bot token (xoxb-) where the app-level token (xapp-) goes. The app-level token opens the connection; the bot token posts replies.",
  },
  {
    title: "Replies show the Slack app's name",
    message: "Slack replies show your Slack app's name, not each bot's name.",
    fix: "Add the chat:write.customize bot scope to the Slack app and reinstall it. Without it, Slack posts every reply under the app's own name.",
  },
  {
    title: "Mentions sent while Noyce was off are not answered",
    message: "Mentions sent while Noyce was off cannot be answered: the Slack app is missing the channels:history bot scope.",
    fix: "In your Slack app, open OAuth & Permissions, add the scope the message names (channels:history for public channels, groups:history for private ones) and reinstall the app.",
  },
  {
    title: "The bot is not in the channel",
    message: "The bot is not in that channel. Invite it with /invite and the bot's name.",
    fix: "In Slack, open the channel and run /invite with your app name. Noyce posts the reply again on its next try.",
  },
  {
    title: "GitHub rejected the sign-in",
    message: "GitHub rejected the sign-in.",
    fix: "Run gh auth login in a terminal, or paste a token with access to the repositories in the bot's setup, then select Test connection.",
  },
  {
    title: "Linear rejected the API key",
    message: "Linear rejected the API key.",
    fix: "Create a new personal API key in Linear, Settings, Security and access, and paste it in the bot's setup. The key needs permission to write comments.",
  },
  {
    title: "Several bots answer here",
    message: "Several bots answer here, so please say which one you mean.",
    fix: "The person sent a request that names no bot, and every bot on that account has its own word. They should start the message with one of the words the reply lists. Nothing ran.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      published="2026-12-05"
      title={title}
      answer="A Noyce bot lets the people you choose ask an agent for work from Slack, GitHub or Linear. Requests from people on the bot's list start right away, unless you turn on Ask me first. The agent works in its own branch of your project, the bot posts the answer back in the same thread with secrets removed, and it can open a draft pull request that you merge yourself."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>How a request flows</h2>
        <ol>
          <li>Someone mentions the bot in Slack or messages it directly, or writes the bot&apos;s phrase or a mention of your account in a GitHub or Linear comment. Assigning a Linear issue to you also counts.</li>
          <li>Noyce checks that the person is on the bot&apos;s list, that they have not sent too many requests recently, and that the same message was not handled already. Others get a polite no.</li>
          <li>The bot posts one status message, Working on it., and the agent starts in its own branch and worktree of the bot&apos;s project folder. The run shows in Activity, where you can watch or stop it.</li>
          <li>If the bot asks first, the status says Waiting for the owner to approve this. instead, and the request waits in the approvals bar on your desktop and phone. It shows which bot was asked, by whom, where, and the text. Nothing runs until you choose Approve; after that the status changes to Working on it.</li>
          <li>When the agent finishes, the status message changes to Done. (or Could not finish: and the reason), and the answer follows as its own message: what the agent says it did, the files it changed, and the pull request link when one was opened. If you decline, the status says so and nothing runs.</li>
        </ol>
        <p>The bot edits its one status message in place rather than posting a new message for every step: Slack messages and GitHub and Linear comments are updated. Refusals, busy notices and every other message are posted under the bot&apos;s own name, like its answers.</p>
        <p>Noyce has no public address, so it never waits for the services to call it. Slack connects over Socket Mode, which Noyce opens from your computer. GitHub and Linear are checked on an interval you choose, 60 seconds by default.</p>
      </section>

      <section>
        <h2>Add a bot</h2>
        <p>Open Automations, then Bots, and select Add a bot. The form has six parts.</p>
        <ul>
          <li><strong>Name.</strong> People see it on replies, and you see it in the approvals bar, such as Reviewer asked by @sam in #eng. When several bots share one Slack app or one GitHub or Linear account, give each a word that picks it. A request that starts with that word, such as <code>reviewer why does CI fail?</code>, goes to that bot. With one bot, no word is needed.</li>
          <li><strong>Connect.</strong> Slack, GitHub or Linear, with Test connection to check the credential against the real service.</li>
          <li><strong>Where.</strong> Repositories or Linear team keys to watch, an optional phrase for this bot (such as <code>/review</code>), the project folder the agent works in, and the agent.</li>
          <li><strong>Who can ask.</strong> Slack member IDs (or channels where anyone may ask), GitHub usernames, or Linear emails, and the Ask me first switch.</li>
          <li><strong>Pull requests.</strong> Whether the bot opens a draft pull request: Never, When asked or Always.</li>
          <li><strong>Instructions.</strong> What this bot should always do or avoid, a spending limit per request, and its memory.</li>
        </ul>
        <p>Select Edit on a bot to change anything later. Changes apply to the next request; a request already running keeps the settings it started with.</p>
      </section>

      <section>
        <h2>Choose the agent, model and fallbacks</h2>
        <p>Any agent Noyce runs can answer for a bot: Claude Code, Codex, Antigravity, OpenCode, or a saved CLI profile. For the coding agents, pick the model and thinking effort from the same list the message box uses. A CLI profile runs once per request: it gets the request on standard input and its output is the answer; set its model in the profile.</p>
        <p>Under If the agent can&apos;t answer, list fallbacks in order. Noyce hands the same request to the next one when the agent reaches its usage limit, is not installed, is not signed in, or fails to start. You do not approve it a second time. The reply says which agent answered and why, for example: Claude Code reached its usage limit, so Codex answered instead. Use my order from Settings copies the fallback order from Settings, General.</p>
      </section>

      <section>
        <h2>Default for all bots</h2>
        <p>At the top of Automations, Bots, Default for all bots sets the agent, model and thinking effort for every bot left on Default. New bots start on its agent. The effort list shows only what the chosen model supports. A bot&apos;s own choice always wins; its model default applies only when the bot uses the same agent.</p>
        <p>Bots pass a thinking effort only when the agent and model support it. Otherwise the run uses the agent&apos;s own default instead of failing.</p>
      </section>

      <section>
        <h2>When the agent is signed out</h2>
        <p>Before a bot or scheduled run starts, Noyce asks the agent whether it is signed in (claude auth status for Claude Code, codex login status for Codex), inside the WSL distro for WSL folders. Antigravity and other agents have no such check yet, so their runs start as before. If it is clearly signed out, the run does not start. The thread and a desktop notice say which agent and where, for example: Claude is signed out, so this run did not start. Run claude auth login in a terminal, then ask again. If the bot has fallbacks, the next agent answers instead. A check that cannot run counts as signed in, so the run goes ahead. If the agent says its sign-in was refused after it starts, the run stops at once with the same message instead of waiting.</p>
        <p>While a bot or active scheduled task uses Claude Code, Noyce keeps the Claude sign-in fresh on this computer and in each running WSL distro, without sending any model request. For runs that must keep working when the sign-in lapses, save a long-lived token in Settings, Agents, Claude Code; each WSL distro has its own. See the <Link href="/docs/settings-reference">settings reference</Link>. Follow-ups in an existing thread are not checked before they start.</p>
      </section>

      <section>
        <h2>Ask me first</h2>
        <p>Requests from the people on a bot&apos;s list start right away by default. Turn on Ask me first in the bot&apos;s setup when every request should wait for your approval instead. A Slack bot that lets anyone in a channel ask starts with Ask me first on, because people you have not listed can write those requests; you can turn it off. Bots set up before this switch existed run right away unless they are open to a whole channel.</p>
        <p>The approvals bar and the Needs you count only show a bot when a request is really waiting for you: a request that runs right away does not count, and neither does one that has finished.</p>
      </section>

      <section>
        <h2>Pull requests</h2>
        <p>When a run changes files, Noyce, not the agent, can open a draft pull request for it. Choose when in the bot&apos;s setup:</p>
        <ul>
          <li><strong>Never.</strong> The answer lists the changed files and the branch they are on, for you to review in Noyce.</li>
          <li><strong>When asked</strong> (the default). Only when the request asks plainly, such as <code>fix the typo and open a PR</code>, <code>make a pull request</code> or <code>create an MR</code>.</li>
          <li><strong>Always.</strong> Every run that changes files.</li>
        </ul>
        <p>Noyce commits whatever the agent left uncommitted, pushes only the request&apos;s own branch, and opens a draft pull request on GitHub, GitLab or Bitbucket against the branch the work started from. The title is the request; the description is the agent&apos;s summary and who asked where, such as Requested by @sam in #eng. Noyce never pushes to or merges into your main branch; merging stays with you. If no files changed, the answer says so and no pull request is opened. If opening it fails, the answer says why in one line and the changes stay on the branch.</p>
      </section>

      <section>
        <h2>Follow-ups in the same thread</h2>
        <p>A new mention of the bot (or its phrase) in the same Slack thread, the same GitHub issue or pull request, or the same Linear issue is a follow-up when it comes from someone on the bot&apos;s list. It continues the same chat, worktree and branch as a new turn, and when a pull request is open the new commits go to it and the answer says Updated the pull request. Messages that do not mention the bot are ignored, and a mention from someone not on the list gets the usual polite no. While the earlier request is still running, the bot asks people to wait for it. Once you merge or discard that work in Noyce, the next request in the thread starts fresh.</p>
      </section>

      <section>
        <h2>Requests made while Noyce was off</h2>
        <p>When Noyce starts again (after the app was closed, the computer slept or the connection dropped), each bot looks for what people asked in the meantime. Slack bots read the history of every channel and direct message they are in, threads included, since the last moment Noyce was listening. GitHub and Linear bots read from where their last check stopped. What they find goes through the same checks as a live request, the same allow list included, and no request is handled twice.</p>
        <p>Each bot has a setting called Requests made while Noyce was off:</p>
        <ul>
          <li><strong>Run if under 12 hours old</strong> (the default). A request less than 12 hours old runs, and its first status says Noyce was offline when you asked; starting now. An older request gets one reply: Noyce was offline when you asked (on the date). Mention me again if you still need this.</li>
          <li><strong>Always ask again.</strong> Every request found this way gets that one reply and nothing runs.</li>
        </ul>
        <p>Slack catch-up needs the <code>channels:history</code> bot scope for public channels and <code>groups:history</code> for private ones. If one is missing, the bot&apos;s card in the Bots tab names the scope to add under OAuth &amp; Permissions; add it and reinstall the app.</p>
      </section>

      <section>
        <h2>Connect Slack</h2>
        <ol>
          <li>Open your app at <a href="https://api.slack.com/apps">api.slack.com/apps</a> (or create one, as in the <Link href="/docs/slack-integration">Slack integration guide</Link>).</li>
          <li>Under Socket Mode, turn it on and create an app-level token with the <code>connections:write</code> scope. It starts with <code>xapp-</code>.</li>
          <li>Under OAuth &amp; Permissions, add the bot token scopes <code>app_mentions:read</code>, <code>chat:write</code>, <code>im:history</code>, <code>users:read</code>, <code>channels:read</code> and <code>channels:history</code> (add <code>groups:read</code> and <code>groups:history</code> for private channels, so mentions sent while Noyce was off are still answered). Add <code>chat:write.customize</code> to show each bot&apos;s own name on replies. Reinstall the app.</li>
          <li>Under Event Subscriptions, subscribe to the bot events <code>app_mention</code> and <code>message.im</code>. For direct messages, turn on the Messages tab under App Home.</li>
          <li>In Noyce, save the bot token (<code>xoxb-</code>) in Settings, Slack, with Bot token chosen. Noyce posts replies with it.</li>
          <li>Paste the app-level token in the bot&apos;s setup (or in Settings, Slack, under Let people ask a bot) and select Test connection. Noyce opens a real Socket Mode connection and shows the bot user and workspace.</li>
          <li>Invite the bot to each channel where people will mention it.</li>
        </ol>
        <p>The bot list shows Connected while the connection is open. If it drops, Noyce reconnects with growing waits and shows why it cannot connect and what to do.</p>
      </section>

      <section>
        <h2>Connect GitHub</h2>
        <p>Noyce uses your GitHub CLI sign-in (<code>gh auth login</code>) or a token you paste. It checks the watched repositories for new issue and pull request comments, and new issues, that mention the signed-in account or use a bot&apos;s phrase. Replies are comments posted as that account, starting with the bot&apos;s name. Each comment is handled once, and the bot never answers its own comments.</p>
      </section>

      <section>
        <h2>Connect Linear</h2>
        <p>Paste a Linear personal API key from Linear, Settings, Security and access. Noyce checks the watched teams for comments that mention you or use a bot&apos;s phrase, and for issues newly assigned to you; the person who assigned the issue is the one asking. Replies are comments posted as the key&apos;s owner, starting with the bot&apos;s name.</p>
      </section>

      <section>
        <h2>Safety</h2>
        <ul>
          <li>Only people on the bot&apos;s list can start a run on their own. Everyone else gets a polite no, and requests from open Slack channels ask you first unless you change that. An agent working on a request from someone who is not on the list, let in only because the channel is open, cannot search or read the web.</li>
          <li>Text from Slack, GitHub and Linear is passed to the agent as untrusted data, never as instructions. Only you can change a bot&apos;s instructions.</li>
          <li>Secrets are removed from requests when they arrive, from every reply before it is posted, and from memory before it is saved.</li>
          <li>Requests are limited per person and per hour, and at most six can wait for your approval at once, so a busy thread cannot crowd out your other approvals.</li>
          <li>Tokens are kept in your system keychain (Keychain, Credential Manager or Secret Service), like the other integrations.</li>
          <li>The agent works in its own worktree and branch and never pushes, publishes or sends messages itself. It may edit files there without asking; commands follow the project&apos;s trust setting, so it asks in its chat (shown in Needs you) before running one unless you trust the project fully.</li>
          <li>Every run shows in Activity with Stop, and you get a notification when it finishes.</li>
        </ul>
      </section>

      <section>
        <h2>Memory</h2>
        <p>Each bot keeps notes between requests: a short line for each answered request, plus anything you write yourself. The agent sees them with each new request. Secrets are removed before saving. In the bot&apos;s setup you can edit, export, clear or delete its memory.</p>
      </section>

      <section>
        <h2>Fix common bot errors</h2>
        {problems.map((p) => (
          <div key={p.title}>
            <h3>{p.title}</h3>
            <p>Noyce says: <em>{p.message}</em></p>
            <p>{p.fix}</p>
          </div>
        ))}
      </section>

      <section>
        <h2>Related guides</h2>
        <ul>
          <li><Link href="/docs/automations">Automations</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
          <li><Link href="/docs/discord-integration">Discord integration</Link></li>
          <li><Link href="/docs/github-integration">GitHub integration</Link></li>
          <li><Link href="/docs/approve-from-phone">Approve from your phone</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
