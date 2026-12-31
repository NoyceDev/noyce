import DocPage from "../../components/DocPage";
import { pageMetadata } from "../../lib/seo";
import branding from "../../branding.json";

const relayHost = new URL(branding.remoteRelayUrl).host;
const PRIVACY_EMAIL = "privacy@noyce.dev";
const SECURITY_EMAIL = "security@noyce.dev";

export const metadata = pageMetadata(
  "/privacy",
  "Privacy — Noyce",
  "What Noyce keeps on your computer, what leaves it when you sign in or use Remote, which providers are involved, and how to delete your data.",
);

export default function Page() {
  return (
    <DocPage
      path="/privacy"
      updated="2026-12-31"
      title="Privacy"
      answer="Noyce runs on your computer and keeps your chats, code and history there. Nothing leaves it unless you sign in, use Remote from a phone or browser, turn on notifications, connect an integration or send a problem report. Each of those is described below, with what is sent and where."
    >
      <section>
        <h2>Who is responsible</h2>
        <p>
          Noyce is open-source software made and run by the Noyce developer. The developer operates the
          optional account, Remote relay and notification services described here. For any privacy question
          or request, write to <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a>.
        </p>
      </section>

      <section>
        <h2>What stays on your computer</h2>
        <p>
          Noyce keeps its data in <code>~/.noyce</code> (or the folder set in <code>NOYCE_HOME</code>).
          None of it is uploaded unless a feature below says so.
        </p>
        <ul>
          <li>The local database <code>state.db</code>: sessions, projects, usage, limits, settings, automations, queued messages, browser history and bookmarks, and chat history. Before an update changes it, Noyce keeps a copy of it in <code>state.db-copies</code>.</li>
          <li>Chat history is stored after redaction: values that look like tokens, passwords and keys are masked. Redaction lowers the risk but cannot catch every secret, so do not paste credentials into a chat.</li>
          <li>Attachments you add to a chat. They are removed after 30 days or when the chat is deleted.</li>
          <li>Screenshots agents take in the browser pane, proof files attached in older versions, worktrees, and the embedded browser&apos;s profile with its cookies and sign-ins.</li>
          <li>Credentials for integrations you connect, in files only your user account can read or in the operating system&apos;s secret store.</li>
        </ul>
        <p>
          Noyce reads the logs that Claude Code, Codex and Antigravity write on your computer. It never changes
          or uploads them.
        </p>
      </section>

      <section>
        <h2>Your coding agents and their providers</h2>
        <p>
          Noyce starts the official agent programs you installed. What an agent sends to its provider
          (Anthropic, OpenAI or Google) is between you and that provider, under their terms. Noyce does not
          sit in that traffic. When you let an agent use the embedded browser, the page text and screenshots
          it reads go to its provider like anything else the agent reads.
        </p>
      </section>

      <section>
        <h2>If you sign in</h2>
        <p>
          A Noyce account is optional and is needed only for Remote, notifications and usage across devices.
          Accounts run on Supabase. You can sign in with GitHub or with an email address and password.
        </p>
        <ul>
          <li><strong>Account:</strong> your email address and the sign-in details Supabase keeps for GitHub sign-in. Your desktop keeps its sign-in in <code>~/.noyce/session.json</code>, readable only by your user.</li>
          <li><strong>Devices:</strong> when each device was last seen and the public key used for Remote. A phone has a generic name such as &ldquo;Phone 81c0&rdquo;. While &ldquo;Use this desktop from your phone&rdquo; is on, a desktop is listed under its computer name (for example &ldquo;LAPTOP&rdquo;) so your phone shows the same name as the desktop; otherwise it has a generic name such as &ldquo;Desktop 3f2a&rdquo;.</li>
          <li><strong>Lost devices:</strong> if you use &ldquo;Remove a device everywhere&rdquo;, your account keeps how often you did, when the last time was, the name the device was given, and the ids of the lost devices. Your other devices need it to ask you before they let a device in. They also see when each sign-in to your account began and from which browser, so they can tell you about a new one. Delete my account removes it.</li>
          <li><strong>Desktop summary:</strong> off unless you turn on &ldquo;Publish usage to your account&rdquo; in Settings. While it is on and you are signed in, the desktop updates a summary about once a minute so your phone can show it. It holds usage and cost figures, limits, the activity heatmap, project names, and for up to 200 recent sessions the agent, model, state, times and token counts. It never holds chat text, session titles or file paths.</li>
          <li><strong>Usage history backup:</strong> off unless you turn it on. It stores per-session and per-turn usage figures (agent, model, project name, times, tokens and cost) so another device can restore them.</li>
          <li><strong>Sign-in sync:</strong> off unless you turn it on in Settings &gt; Machines. Each host that turns it on lists a public key and which agents it syncs. The agent sign-ins you choose are encrypted on the host that sends them, once for each host you approved, and the account stores only that ciphertext and a version number: neither Supabase nor the Noyce developer can open it. SSH machines you turn on get the sign-in from your computer over SSH, not through the account.</li>
        </ul>
        <p>
          Signing in on the desktop turns on one thing by itself: Jake is kept in your account, sealed for your
          devices (see <a href="#jake">Jake in your account</a>). Remote, the desktop
          summary, the usage history backup and sign-in sync stay off until you turn them on in Settings. Once you turn on Remote, any device signed
          in to the same account can reach this desktop. Turn it off, sign out, or remove a device in Settings to
          stop that.
        </p>
      </section>

      <section>
        <h2>Showing a chat to a guest</h2>
        <p>
          When you share a chat, the person you invite reads it from your computer through the same relay, encrypted
          the same way, for as long as you allow. They need no account. The link they get works once, and what opens
          the chat stands behind the &ldquo;#&rdquo; in it, which their browser does not send to noyce.dev. Your
          computer keeps the name they typed and the messages they suggested. Their browser keeps a key, not the chat.
          What they have read you cannot take back.
        </p>

        <h2>Remote from your phone or browser</h2>
        <p>
          Remote shows your desktop&apos;s chats, terminals, files and diffs on another device. That content is
          end-to-end encrypted between your devices: they agree a key with X25519 and encrypt every message
          with AES-256-GCM. Messages pass through the relay at <code>{relayHost}</code>, run by the Noyce
          developer on Fly.io. The relay cannot read them. It holds connections in memory only and stores no
          messages, but it does see IP addresses, room identifiers, timing and message sizes, and Fly.io may keep
          connection logs.
        </p>
        <p>
          A device you pair stays trusted until you sign out on it, remove it in Settings, or it does not
          connect for 90 days. The encryption has not had an independent security review yet.
        </p>
        <p>
          If you lose a device, use &ldquo;Remove a device everywhere&rdquo; in Settings. It signs out every device but
          the one you use and takes all of them off Remote. After that a computer lets a device in only when you say
          yes. A computer that cannot reach your account closes Remote after 60 minutes, and after 15 minutes once a
          device was removed this way, because it cannot know whether another one was lost.
        </p>
      </section>

      <section>
        <h2>Notifications</h2>
        <p>
          If you turn on notifications, Noyce saves your device&apos;s push address under your account. When an
          agent needs you, your desktop tells the Noyce website which kind of event happened, for which agent and
          conversation. The website sends a fixed message such as &ldquo;Claude Code needs your approval&rdquo; through
          your device&apos;s push service: Google Firebase Cloud Messaging on Android, or the push service of your
          browser (Google, Apple, Mozilla or Microsoft). That message has no chat text, tool output or file
          paths; its link includes the conversation&apos;s identifier and the id of the computer it is on. A device you use with Remote can show more: the
          chat&apos;s name and what the agent said, or what Jake wrote to you. Your computer encrypts those
          words with a key only it and that device have, so neither our service nor the push service can read them. Delivery records are deleted after a day.
          Turn notifications off in Settings, or sign out on that device, to remove its push address.
        </p>
      </section>

      <section id="jake">
        <h2>Jake in your account</h2>
        <p>
          Without an account Jake stays on your computer. While you are signed in he is also kept in your
          Noyce account, so another of your computers can go on when this one is off and your phone can show
          him when every computer is off. Everything is encrypted on your device before it is sent, with a key
          that only your approved devices have. Neither Supabase nor the Noyce developer can read it. A device
          is approved only with a code you take from its own screen (or over an SSH connection you set up);
          being signed in is not enough.
        </p>
        <ul>
          <li><strong>Sealed in your account:</strong> your conversation with him, what he learned, lists, reminders, tasks and drafts waiting for your yes, the settings that belong to you, your calendar and mail accounts with their passwords, your GitHub, GitLab, Linear, Jira and Bitbucket sign-ins of the default profile, the addresses of your recent projects (without user names or passwords), and for a file you sent him only its name, type, size and which device has it.</li>
          <li><strong>Never in your account:</strong> the files and pictures themselves, your code and unfinished work, your agents&apos; own chat history, and the settings of one computer, such as project trust.</li>
          <li><strong>From device to device only:</strong> files, unfinished code and steps on another computer travel between your computers, end-to-end encrypted.</li>
          <li><strong>What the account does see:</strong> your devices and the names and keys they list, which computer runs him, when and how much is written, and how big each item is. It sees neither what is in an item nor which list or ticket it is.</li>
          <li><strong>Phones and browsers:</strong> they run the console that noyce.dev serves, so a phone or browser trusts that site with Jake. The desktop app does not.</li>
          <li><strong>Removing a device</strong> makes a new key, so it reads nothing written after that; what it already read cannot be taken back. After a loss, use &ldquo;Remove a device everywhere&rdquo;, and end your sign-ins with the services he used. <strong>Start over</strong> deletes him from your account.</li>
          <li><strong>Keeping it:</strong> while the account exists. Delete my account removes all of it, and Export my data includes the sealed rows.</li>
        </ul>
      </section>

      <section id="sign-in">
        <h2>Signing in to GitHub, GitLab, Bitbucket, Linear and Jira</h2>
        <p>
          Sign in with GitHub, GitLab, Bitbucket, Linear or Jira in Settings uses a small sign-in service on
          noyce.dev at <code>/api/oauth</code>. It exists so the app does not have to carry the services&apos; app
          secrets. Your browser goes to the service you chose, approves there, and comes back through noyce.dev to
          Noyce on your computer. Noyce then trades the one-time code for tokens through the same service, and
          renews them through it when they expire. Noyce contacts the service only when you press Sign in, then to
          renew or revoke that sign-in; opening Settings does not contact it.
        </p>
        <ul>
          <li>The sign-in service stores nothing. The tokens pass through it on their way to your computer and are not kept there.</li>
          <li>Its logs hold only which service, which step and whether it worked. Codes, tokens and secrets are never logged.</li>
          <li>To limit abuse it counts requests per network address in memory for one minute; it does not store that count.</li>
          <li>On your computer, the tokens are kept in your operating system&apos;s secret store, per account profile; those of the default profile are also sealed in your account for your other devices (<a href="#jake">Jake in your account</a>). Signing out in Settings removes them everywhere, and asks the service to revoke them where it supports that.</li>
        </ul>
        <p>
          For GitHub, you also install the Noyce GitHub App on your GitHub account and choose which repositories
          it may use. You can change or remove that choice on GitHub at any time. If you do not install it and the
          GitHub CLI (<code>gh</code>) is signed in on your computer, Noyce uses that sign-in instead.
        </p>
      </section>

      <section>
        <h2>Integrations you connect</h2>
        <ul>
          <li><strong>GitHub:</strong> Noyce uses your Sign in with GitHub, or your own <code>gh</code> command and its sign-in, for repositories, pull requests and tasks. While the Pull requests page is open, it asks GitHub, GitLab and Bitbucket for the open pull requests of your projects, at most once a minute.</li>
          <li><strong>GitLab, Bitbucket and Jira:</strong> your sign-in, or a token you enter, is kept on your computer and sent only to that service. With Jira automation on, Noyce comments on the linked issue when a pull request opens or merges, and can move the issue to another status.</li>
          <li><strong>Linear:</strong> your sign-in, or a personal API key you enter, is kept on your computer and sent only to Linear.</li>
          <li><strong>Agent tools:</strong> agents in chats Noyce starts can read GitHub, GitLab, Bitbucket, Linear and Jira through these sign-ins, and never see the token. Before an agent writes, such as posting a comment, Noyce asks you and shows the account, the target and the exact text, unless you set that service to Allow under Agent tools.</li>
          <li><strong>Jake:</strong> off until you turn him on. He then asks only the services you told him to watch (GitHub, GitLab, Bitbucket, Linear or Jira) for tickets, reviews and failed checks, every few minutes, with the sign-ins above. What he finds and does is kept on your computer and, if you are signed in, sealed in your account (see <a href="#jake">Jake in your account</a>). What you ask him, and what he reads to answer you, such as a chat of yours, goes to the agent you chose to speak as him. Pull requests and comments wait for your approval unless you trust him with that kind of action.</li>
          <li><strong>Jake, calendar and mail:</strong> if you connect them, your computer talks to your calendar and mail provider directly, and the password is kept in your operating system&apos;s secret store. A mail is never sent without your yes.</li>
          <li><strong>Jake in Slack or Discord:</strong> if you link him, what you write to him there and what he answers, drafts that wait for your yes included, passes through that service.</li>
          <li><strong>Slack:</strong> the bot token or webhook is kept in your operating system&apos;s secret store. Messages name the project, agent and event, and link the pull request when there is one. They never include chat text or session titles.</li>
          <li><strong>Spotify:</strong> desktop-only, using your own Spotify Developer Client ID with PKCE. OAuth tokens are kept in your operating system&apos;s secret store (falling back to a private credential file only when no secret store is available) and never synced to your Noyce account or Remote phones. When connected, Noyce requests playback state, Connect devices, playlists, saved status, and search results from Spotify, and the daemon fetches album art from <code>i.scdn.co</code>, <code>mosaic.scdn.co</code>, and <code>image-cdn-*.spotifycdn.com</code>.</li>
        </ul>
        <p>No integration sends your chats, except what you and Jake say to each other where you linked him. What each service does with the data is governed by its own terms.</p>
      </section>

      <section id="ssh">
        <h2>Your SSH machines</h2>
        <ul>
          <li>Noyce connects to machines you add in Settings &gt; Machines with your own <code>ssh</code> command, SSH config, keys and ssh-agent. It never asks for or stores a password, and never accepts an unknown host key for you.</li>
          <li>Agents on a machine use the sign-ins made on that machine, unless you turn on sign-in sync for it in Settings &gt; Machines. Then Noyce writes this computer&apos;s sign-in for each agent you picked there over SSH (and, on Windows, into each WSL distro you turn on), and takes back a sign-in renewed there only when it is for the same account. Codex and Claude Code say which account a sign-in is for; OpenCode does not, so its renewals there are never taken back. A sign-in renewed on this computer always goes there.</li>
          <li>When you start a chat from a repository on a machine, your GitHub, GitLab or Bitbucket sign-in from this computer is handed to git on the machine for that one clone or update, through the SSH connection. It is not put on the command line or in the repository address, and is not saved on the machine.</li>
        </ul>
      </section>

      <section>
        <h2>Other network requests</h2>
        <ul>
          <li><strong>Update check, on by default:</strong> at start-up and every six hours the desktop reads the update manifest from noyce.dev. Updates download from noyce.dev or GitHub. Turn it off in Settings or set <code>NOYCE_AUTO_UPDATE=0</code>.</li>
          <li><strong>Exact Claude limits, off by default:</strong> after <code>noyce limits enable claude</code>, Noyce sends your Claude Code sign-in token to Anthropic every minute to read your usage limits. Nothing goes anywhere else.</li>
          <li><strong>Exact Codex limits, off by default:</strong> after <code>noyce limits enable codex</code>, Noyce sends your Codex sign-in token to OpenAI (chatgpt.com) every minute to read your usage limits. Nothing goes anywhere else.</li>
          <li>With either one on, Noyce reads the same limits for the sign-ins on SSH machines you added: the machine sends its short-lived access token, never the refresh token, to this computer over your SSH connection, and Noyce uses it only for that request.</li>
          <li>With either one on, Noyce, not the agent&apos;s own app, uses your sign-in. The provider may not allow that, and it could affect your account. Without it, Noyce estimates your limits.</li>
          <li><strong>Model price list, on by default:</strong> once a day the desktop downloads a public list of model prices from noyce.dev or GitHub, to work out what your usage would cost at API prices. The request says nothing about you or your usage. Turn it off in Settings or set <code>NOYCE_AUTO_UPDATE=0</code>.</li>
          <li><strong>Jake&apos;s projects, on by default while you are signed in:</strong> the computer Jake lives on and the next one clone and fetch your most recent projects that have a remote, from your own Git hosts, into Noyce&apos;s own folder. Turn it off in Settings &gt; Jake.</li>
          <li><strong>Containers and Kubernetes, while the Running page is open:</strong> every 10 seconds Noyce lists running containers with <code>docker</code> (or Podman) and pods with <code>kubectl</code> in its current context, and stops a container only when you press Stop and confirm. When <code>DOCKER_HOST</code>, a Docker context, a Podman connection or the kubectl context points at another computer or a cloud cluster, that is what Noyce contacts. On SSH machines, the same tools run there.</li>
          <li><strong>Problem reports, when you send one:</strong> see <a href="#reports">Reports you send</a>.</li>
        </ul>
        <p>
          <code>noyce doctor --network</code> lists every destination in this notice and shows which ones are
          on for your install. Without an account, Remote, notifications, integrations, SSH machines you add, the Running page, the update check and a report you send,
          Noyce makes no network requests of its own.
        </p>
      </section>

      <section id="reports">
        <h2>Reports you send</h2>
        <p>
          Settings &gt; Report a problem sends one message to the Noyce team, only when you press Send. A report contains:
        </p>
        <ul>
          <li><strong>Always:</strong> the type you chose (Bug, Problem or Feedback), the description you wrote and the Noyce version.</li>
          <li><strong>If you add one:</strong> your reply email. Replies go there, and we email you a copy of your report so you can answer it. Leave it empty to send without a reply address.</li>
          <li><strong>Only if you tick &quot;Include Noyce logs&quot;:</strong> recent lines from Noyce&apos;s own log files, attached as a text file. You can read the exact text first under Preview what is sent.</li>
          <li><strong>Only if you tick &quot;Include device details&quot;:</strong> your operating system, processor type, Noyce version, which agents are installed and their versions, and your Noyce settings, attached as a text file. You can read the exact text first.</li>
        </ul>
        <p>
          Before logs or device details are shown or sent, Noyce removes access tokens, API keys, Authorization headers,
          email addresses other than your reply email, and your user name in file paths. Both boxes are off every time.
          Your chats, code and files are never attached.
        </p>
        <p>
          The report goes from your computer to noyce.dev, which emails it to the Noyce team through Resend, our email
          provider. We keep a report only as long as we need it to answer you and fix the problem, and delete it from our
          inbox within 12 months. To have yours deleted sooner, write to <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a>.
          To limit abuse, noyce.dev counts reports per network address in memory for ten minutes; it does not store that count.
        </p>
      </section>

      <section>
        <h2>The website and Android app</h2>
        <p>
          noyce.dev is hosted on Vercel. It has no analytics, advertising or tracking, and sets no cookies. In the
          web app and the Android app, your browser storage keeps your sign-in, display preferences and, if you set
          one, a hashed app-lock PIN. When enabled (on by default), the console also keeps an encrypted on-device copy
          of your last 30 redacted chats and their shown or sent attachments in browser storage so you can read them
          read-only while your desktop is off. That copy never leaves your device, is never added to account sync, and
          is cleared automatically on sign-out, device removal, or from Settings &gt; Security. The Android app keeps a
          small summary on the phone for its home-screen
          widgets (today&apos;s usage, limits, agents waiting for you, with project names, and how many things Jake is
          working on and when his next reminder is). It is excluded from
          phone backups and asks for no permission beyond internet access.
        </p>
      </section>

      <section>
        <h2>Service providers</h2>
        <p>Data described above is processed by these providers on the developer&apos;s behalf:</p>
        <ul>
          <li>Supabase: accounts, devices, desktop summaries, usage backup, sign-in sync keys and encrypted sign-ins, Jake&apos;s sealed data and devices, and push addresses.</li>
          <li>Fly.io: the Remote relay.</li>
          <li>Vercel: the website, the sign-in service, the notification service and the report endpoint.</li>
          <li>Resend: email delivery of problem reports and their confirmation copies.</li>
          <li>Google Firebase Cloud Messaging and browser push services: notification delivery.</li>
          <li>GitHub: downloads and source code.</li>
        </ul>
        <p>These providers may process data outside your country. No data is sold or used for advertising.</p>
      </section>

      <section>
        <h2>Keeping and deleting data</h2>
        <ul>
          <li><strong>On your computer:</strong> you control it. Deleting a chat removes Noyce&apos;s copy and its attachments; the agent&apos;s own log stays where the agent wrote it. Copies of your chats that Noyce kept before an update still hold it, and browsing history you cleared since: the newest two stay for up to 30 days, one made when you went back to an older copy stays until you delete it, and Settings &gt; About lists and deletes them. Noyce deletes its record of agent activity (which tools ran and when) after 30 days. To remove everything, quit Noyce and delete <code>~/.noyce</code>.</li>
          <li><strong>Problem reports:</strong> kept in the Noyce team&apos;s inbox for up to 12 months, then deleted. Ask for earlier deletion at <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a>.</li>
          <li><strong>On your phone or browser:</strong> you can turn off offline chat saving or press &quot;Clear saved chats&quot; in Settings &gt; Security at any time. Signing out or removing the device also clears the encrypted local copy.</li>
          <li><strong>In your account:</strong> kept while the account exists. Signing out stops new updates and removes that device&apos;s push address, but does not delete what is already stored.</li>
          <li><strong>Deleting your account:</strong> in the web app or the Android app, open Settings &gt; Account and choose Delete my account. Your account, devices, desktop summaries, usage backup, sign-in sync keys and encrypted sign-ins, everything of Jake&apos;s, and push addresses are deleted straight away. You can also email <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a> from the address you signed up with, and it is done within 30 days.</li>
        </ul>
      </section>

      <section>
        <h2>Your rights</h2>
        <p>
          You can get a copy of the data held in your account, or delete the account, yourself: in the web app or
          the Android app, open Settings &gt; Account and choose Export my data or Delete my account. You can also
          ask for a copy, a correction or deletion, or object to the data&apos;s use, by writing to{" "}
          <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a>; you will get an answer within 30 days. Account data is used only to provide the features you turned on. You can also complain to
          the data protection authority where you live.
        </p>
      </section>

      <section>
        <h2>Security</h2>
        <p>
          The local service listens only on your own computer and requires a per-install key. Remote is end-to-end
          encrypted. Report security problems to <a href={`mailto:${SECURITY_EMAIL}`}>{SECURITY_EMAIL}</a>.
        </p>
      </section>

      <section>
        <h2>Children</h2>
        <p>
          Noyce is developer software and is not meant for anyone under 16. Do not create an account for a child.
          If a child&apos;s data reached us, email <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a> and it
          will be deleted.
        </p>
      </section>

      <section>
        <h2>Changes</h2>
        <p>
          The date at the top shows when this notice last changed. Changes to what leaves your computer are listed in
          the <a href="/changelog">changelog</a> before they ship.
        </p>
      </section>
    </DocPage>
  );
}
