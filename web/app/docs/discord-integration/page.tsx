import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/discord-integration";
const title = "Discord integration: ask an agent for work from Discord";

export const metadata = pageMetadata(
  path,
  "Discord Bot for Claude Code, Codex and Other Agents | Noyce",
  "Add a Discord bot to Noyce: mention it or use /noyce run, an agent works in its own branch, and the bot replies in a thread with approval buttons.",
);

const howto = buildHowToJsonLd(
  "Connect a Discord bot to Noyce",
  "Create a Discord application, paste its bot token in Noyce, add the bot to your server and choose who can ask.",
  [
    { name: "Create a Discord application", text: "Open the Discord developer portal, select New Application and give it a name." },
    { name: "Copy the bot token", text: "Open Bot, select Reset Token and copy the token. The Message Content intent can stay off." },
    { name: "Save the token in Noyce", text: "Open Settings, Discord, paste the token and select Save, then Test connection." },
    { name: "Add the bot to your server", text: "Open the install link Noyce shows after the test and pick your server." },
    { name: "Add the bot in Noyce", text: "Open Automations, Bots, add a Discord bot, choose the project folder and agent, and add the Discord user IDs of people who can ask." },
    { name: "Ask it for work", text: "Mention the bot in a channel, message it directly, or type /noyce run." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "The token is rejected",
    message: "Discord rejected the bot token.",
    fix: "The token was reset or mistyped. In the developer portal open your app, choose Bot, then Reset Token, and paste the new token in Settings, Discord with Replace.",
  },
  {
    title: "That is not a bot token",
    message: "That does not look like a Discord bot token.",
    fix: "You pasted the client secret, the public key or the application ID. Copy the token from the Bot page instead.",
  },
  {
    title: "The bot is not in your server",
    message: "The bot is not in any server yet. Open the install link in Settings, Discord to add it.",
    fix: "Select Test connection in Settings, Discord, open the install link it shows and pick your server. You need the Manage Server permission there.",
  },
  {
    title: "A permission is missing",
    message: "The bot is missing a permission in that channel.",
    fix: "In the server settings, give the bot's role View Channels, Send Messages, Send Messages in Threads, Create Public Threads, Read Message History, Embed Links and Attach Files in that channel. Channel overrides can take these away even when the role has them.",
  },
  {
    title: "/noyce does not appear",
    message: "Discord did not let the bot add the /noyce command in one of its servers.",
    fix: "The bot was added without the applications.commands scope. Add it again with the install link from Noyce, which includes that scope. Mentions and direct messages work meanwhile.",
  },
  {
    title: "The bot runs on another computer",
    message: "Active on Office PC. This computer does not answer.",
    fix: "A bot runs on one computer at a time, so each request is answered once. To run it here, select Use on this machine in Settings, Discord. The other computer stops first, which takes up to a minute.",
  },
  {
    title: "Noyce cannot check which computer runs the bot",
    message: "Noyce could not check which computer runs this Discord bot.",
    fix: "Check this computer's internet connection. Noyce checks again every 15 seconds; a computer that was running the bot keeps running it meanwhile.",
  },
  {
    title: "A request stops at its spending limit",
    message: "Could not finish. Noyce stopped it at its spending limit of $1.00 (API-equivalent cost).",
    fix: "Each request has a budget, set per bot. Raise it in Automations, Bots, then ask again. A follow-up in the same thread counts only its own spending.",
  },
  {
    title: "Someone cannot approve",
    message: "Only people on this bot's list in Noyce can approve or deny requests.",
    fix: "Add their Discord user ID under Who can ask in the bot's settings. Being in an open channel lets people ask, but not approve.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      published="2026-12-06"
      title={title}
      answer="The Noyce Discord bot lets people ask an agent for work from Discord. They mention the bot, message it directly or type /noyce run; the agent you chose (Claude Code, Codex, Antigravity, OpenCode or any CLI agent) works in its own branch, and the bot replies in a thread for each request. Requests can wait for approval with Approve and Deny buttons. Noyce connects out to Discord, so it needs no public address, and the bot token stays in your computer's credential store."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>What you need</h2>
        <ul>
          <li>The Noyce desktop app, running on the computer where your agents work.</li>
          <li>A Discord server where you have the Manage Server permission, to add the bot.</li>
        </ul>
      </section>

      <section>
        <h2>Create the Discord application</h2>
        <ol>
          <li>Open the <a href="https://discord.com/developers/applications">Discord developer portal</a> and select New Application.</li>
          <li>Open Bot and select Reset Token. Copy the token; Discord shows it once.</li>
          <li>Leave the privileged intents off. Noyce reads only messages that mention the bot, direct messages to it and the <code>/noyce</code> command, which Discord sends without the Message Content intent.</li>
        </ol>
      </section>

      <section>
        <h2>Connect it in Noyce</h2>
        <ol>
          <li>Open Settings, then Discord. Paste the token into Bot token and select Save. Noyce stores it in your operating system&apos;s credential store (Keychain on macOS, Windows data protection on Windows, Secret Service on Linux), never in its own files or logs, and from then on shows only that it is set, with Replace and Remove.</li>
          <li>Select Test connection. Noyce logs in to Discord and says how many servers the bot is in.</li>
          <li>Open Add the bot to a server and pick your server. The link asks for View Channels, Send Messages, Send Messages in Threads, Create Public Threads, Read Message History, Embed Links and Attach Files, and the applications.commands scope for <code>/noyce</code>.</li>
          <li>Open Automations, Bots, select Add a bot and choose Discord. Pick the project folder, the agent and its fallbacks, and paste the Discord user IDs of people who can ask (turn on Developer Mode in Discord, then right-click a person and choose Copy User ID). Optionally list channel IDs where anyone can ask.</li>
        </ol>
      </section>

      <section>
        <h2>Ask the bot for work</h2>
        <ul>
          <li><strong>Mention it:</strong> <code>@Noyce why does the build fail?</code> in a channel it can see. Picking the bot&apos;s role from Discord&apos;s @ menu works too: a mention of the bot&apos;s own role counts as a mention of the bot.</li>
          <li><strong>Message it directly:</strong> every direct message from a listed person is a request.</li>
          <li><strong>Slash command:</strong> <code>/noyce run prompt:</code> with your request, and <code>bot:</code> with a bot&apos;s word when several bots answer in one server. <code>/noyce status</code> lists your recent requests and <code>/noyce stop</code> stops your request running in that channel.</li>
        </ul>
        <p>The bot replies in a thread for each request and keeps one status message up to date. When the agent is done, the status says <em>The answer is below.</em> and the answer is posted as its own message after it, and after any <em>Approved by</em> line. Asking again in the same thread continues the same work in the same branch. Replies never ping anyone.</p>
      </section>

      <section>
        <h2>Approve requests from Discord</h2>
        <p>When a bot asks first (always for channels where anyone can ask), its status message has Approve and Deny buttons. Only people on the bot&apos;s list can use them; anyone else is told so privately. The decision shows in the thread, for example <em>Approved by @ada.</em> You can also decide in Noyce or on your phone, like any other approval.</p>
      </section>

      <section>
        <h2>One computer per bot</h2>
        <p>If you use Noyce on several computers with the same bot token, only one runs the bot, so each request is answered once. Settings, Discord shows <em>Active on this computer</em> or <em>Active on</em> the other computer&apos;s name. Select Use on this machine to move the bot: the other computer stops first, then this one starts, which takes up to a minute.</p>
        <p>The computers agree through the Noyce relay. It stores only a one-way code made from the token, a random ID for each computer and the computer&apos;s name sealed so only holders of the token can read it. The token, the bot&apos;s ID and your messages never reach Noyce&apos;s servers.</p>
      </section>

      <section>
        <h2>Requests sent while Noyce was off</h2>
        <p>When Noyce starts again, the bot reads the channels where it was asked recently and answers what it missed, as long as the request is from someone allowed to ask. Requests younger than 12 hours run and say Noyce was offline; older ones get one reply asking the person to mention the bot again (or every missed request does, if the bot is set to ask again). Noyce never looks back more than a day, never runs a request twice, and never answers what another computer already handled.</p>
      </section>

      <section>
        <h2>Messages the bot did not answer</h2>
        <p>Noyce never drops a message silently. When a message might have been meant for the bot but was not answered, for example because the sender is not on the bot&apos;s list or the message reached Noyce without its text, Noyce writes one line to <code>logs/discord.log</code> in the Noyce data folder (<code>~/.noyce</code>, or <code>NOYCE_HOME</code>). Each line has the channel, the author and the reason, never the message text. Report a problem can include this log when you tick Include Noyce logs.</p>
        <p>If Noyce cannot read a channel while catching up on missed requests, the Discord bot on the Bots screen shows a note naming the place and the fix: make sure the bot can View Channels and Read Message History there, then restart Noyce or choose Test.</p>
        <p>If the agent is signed out, the run stops at once and the thread says how to sign in again. See <Link href="/docs/bots">Bots</Link>.</p>
      </section>

      <section>
        <h2>Notifications in a channel</h2>
        <p>Under Notifications in Settings, Discord, turn on Post agent updates to a channel and paste a channel ID. The bot then posts a short line when an agent finishes, needs input or approval, hits an error, or opens a pull request, for any agent. Messages carry only the project name, the agent name and a pull request link, never chat text. Select Send a test notification to check it.</p>
      </section>

      <section>
        <h2>From your phone</h2>
        <p>The same Settings, Discord page works on your phone and in the browser over <Link href="/docs/remote-access">Remote</Link>: you can see which computer runs the bot, move it, change notifications and test the connection. Bot requests that wait for approval show in your phone&apos;s approvals too.</p>
      </section>

      <section>
        <h2>Uninstall the bot</h2>
        <ol>
          <li><strong>Remove the token from Noyce.</strong> Open Settings, Discord, select the trash icon (Remove), then Remove. Noyce deletes the token from your credential store and the bot stops listening. Remove the Discord bot in Automations, Bots too if you no longer need it.</li>
          <li><strong>Remove the bot from your server.</strong> In Discord, open Server Settings, Integrations, select the bot and choose Remove (or right-click the bot in the member list and choose Kick).</li>
          <li><strong>Revoke it in the developer portal.</strong> Open your application in the <a href="https://discord.com/developers/applications">developer portal</a>. Select Reset Token on the Bot page so the old token stops working, or delete the application under General Information to remove it entirely.</li>
        </ol>
      </section>

      <section>
        <h2>Let agents post to Discord</h2>
        <p>With your bot connected, agents in your chats get a <code>noyce_discord</code> tool that posts a message to a channel by its channel ID, as your bot. Each post asks you first, on the desktop or your phone, showing the channel and the exact text. Agent tools in Settings, Discord changes that: Ask first, Allow, or Off. See <Link href="/docs/mcp-tools#integration-tools">Noyce tools for agents</Link>.</p>
      </section>

      <section>
        <h2>Fix common Discord errors</h2>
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
          <li><Link href="/docs/bots">Bots</Link></li>
          <li><Link href="/docs/slack-integration">Slack integration</Link></li>
          <li><Link href="/docs/approve-from-phone">Approve from your phone</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
