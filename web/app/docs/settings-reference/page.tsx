import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/settings-reference",
  "Noyce Settings Reference: Every Section Explained",
  "What each Noyce settings section holds, from fallback order and hibernation to agent setup, plugins, attachments, diagnostics and updates."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/settings-reference"
      updated="2026-12-31"
      published="2026-12-05"
      title="Noyce Settings Reference"
      answer="Settings opens from the sidebar. Its pages sit in six groups: General (General, Jake, Profiles, Appearance, Keyboard, Notifications), Agents (Agents, Machines, Agent habits, Quick actions, MCP servers, Plugins), Integrations (GitHub, GitLab, Bitbucket, Jira, Linear, Slack, Discord, Spotify), Phone and account (Devices and phone, Account, Security), Advanced (Advanced, Diagnostics) and Help (Report a problem, About). The search box at the top of the list finds a page by its name or by a setting on it, such as theme or token; Enter opens the first match and Escape clears the search. The website and phone show Account, Jake, Profiles, Devices and phone, Appearance, Keyboard, Notifications, Quick actions, Security, the integrations without Spotify, and About; the rest is changed on the desktop."
    >
      <section>
        <h2>{"General"}</h2>
        <ul>
          <li>{"When a limit runs out: Switch to the next agent (Ask me, Automatically or Never), Fallback order with a model per agent, and Warn 30 minutes before."}</li>
          <li>{"Switching agents: Long chats sets what happens when a chat too long to carry over whole goes to another agent (Show the brief first, Add a summary or Switch right away). Brief size sets how much of the next agent's context the brief may take (Small, Standard or Large)."}</li>
          <li>{"Session hibernation: Auto-hibernate idle sessions stops idle agent processes to save memory, and Hibernate after picks 15 min, 30 min (the default), 60 min or 2 hr. Working sessions, pending approvals and queued messages are never stopped. Send or clear a draft before you step away. A hibernated chat shows Hibernated and wakes when you use it; the chat menu also has Hibernate and Wake session."}</li>
          <li>{"Desktop: Open at login starts Noyce when you sign in to the computer. Desktop app only."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Jake"}</h2>
        <ul>
          <li>{"Take on tickets turns his work on tickets on. Off, he still answers and reminds you. On my phone lets your phone text him; it is changed at the computer."}</li>
          <li>{"Thinks with: the agent he thinks with, or Whoever has room, and its Model."}</li>
          <li>{"Speaks up: whether he writes each time checks fail, Things you may have forgotten, and whether he offers to refine new work. Good morning: a message at a time you choose, with a switch for each thing in it."}</li>
          <li>{"Text him from Slack or Discord, Calendar and mail, and Computers and phones: where he lives, in which order your computers take over, who can read him, and the recovery code."}</li>
          <li>{"Watches: the sources he looks at. Tickets and projects: which project a team's tickets are for, and whether he does them, does them and has another agent check, or only looks into them."}</li>
          <li>{"Starts without asking: your rules, and the most in a day. Sends without asking: one switch per kind of action. Mail and invitations always wait for your yes."}</li>
          <li>{"Advanced: whether Claude Code works on tickets, how many agents at the same time (up to 3), how much of a limit to leave, the longest step, and warnings or stops for the tokens he uses."}</li>
        </ul>
        <p><a href="/docs/jake">Jake, the sidekick you can text</a> explains each.</p>
      </section>
      <section>
        <h2>{"Agents"}</h2>
        <ul>
          <li>{"One group per agent with setup steps marked Done, Waiting, Optional, Needed or Not checked: Installed, Signed in, Noyce hook (Claude Code), Phone and console approvals (Codex and Antigravity), and First session seen, then a Limits row: where the agent's limits come from (status line, its own logs or exact limits) and, for Claude Code, Codex and Antigravity, the Exact limits switch with what turning it on means, a status word and a line per place (this computer, each WSL distro). Every step that is not done shows the command to run in your own terminal, a Copy button and a line on what it does; Antigravity's install step has Open download page instead. After running a command, select Check again."}</li>
          <li>{"Give agents Noyce tools: on by default. Agents started from Noyce can check limits, propose a handoff and use the browser pane. Their own settings files are not changed."}</li>
          <li>{"Let agents use the web: on by default. Agents started from Noyce can search the web and read web pages, in chats and in scheduled tasks. See Web search and page reading below for what each agent does."}</li>
          <li>{"Long-lived Claude token: off until you save one. Use a long-lived Claude token for every Claude run in Noyce gives every Claude Code process Noyce starts the token from claude setup-token, so they stop refreshing the shared sign-in. Save, Test and Remove sit under the Token field. See Long-lived Claude token below."}</li>
          <li>{"WSL: on Windows, each running WSL distribution with a Set up button that connects its Claude Code limits and approvals to Noyce."}</li>
          <li>{"Trusted projects: folders where agents no longer ask for folder trust. Remove takes a folder off the list."}</li>
          <li>{"Terminal agents: profiles for other coding CLIs, with presets for each known CLI; one that is not installed is marked Not installed and cannot be picked. Fill in Name, Executable and Arguments (one per line), and under Launch options a working folder, environment overrides, a resume command and an icon. Pick a Workspace folder, optionally Use a new worktree, then Save profile or Launch session."}</li>
          <li>{"Workers: stop thresholds, stall time and the project check command for lead chat workers."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Machines"}</h2>
        <p>{"Add a machine you reach over SSH and test it. Each machine's card shows its status, its agents (Ready, Sign-in required or Not installed, with the command to fix it and Run in terminal), a Terminal button for a full shell there, and the agents, worktrees and port forwards Noyce started on it. Sign-in sync, below the machines, keeps the agent sign-ins you pick the same on your SSH machines, your WSL distros and the computers and VMs you approve; on the website and phone it is under Account, for the computer you are connected to. See Agents on a remote machine over SSH, and its first-time SSH guide."}</p>
      </section>
      <section>
        <h2>{"Agent habits"}</h2>
        <p>{"Instructions sent to every chat Noyce starts and to agents using Noyce tools: Check limits before long work. Habits for picks All projects or one project; Use project habits gives that project its own choices instead of inheriting them. Running chats get changes when they restart."}</p>
      </section>
      <section>
        <h2>{"Long-lived Claude token"}</h2>
        <p>{"Claude Code refreshes its sign-in every few hours, and each refresh token works only once. When several Claude processes that share one sign-in refresh together, the others are logged out, and Noyce often runs many at once: chats, workers, plans, scheduled tasks, bots, side chats and compare runs. A token from claude setup-token lasts about a year and never refreshes, so processes that use it cannot log the others out."}</p>
        <ul>
          <li>{"Get one: run claude setup-token in a terminal, sign in in the browser, and paste the token it prints into the Token field. Choose Save. It needs a Claude Pro, Max, Team or Enterprise plan."}</li>
          <li>{"Where it is kept: only in your system\u2019s secure storage (Windows data protection, the macOS Keychain or the Linux Secret Service; on Linux without a Secret Service, such as a server or WSL, an owner-only file in the Noyce data folder). It never goes into Noyce\u2019s settings database, logs, exports, sync or the phone, and Settings shows only its last four characters."}</li>
          <li>{"Who uses it: every Claude Code process Noyce starts, including chats in Noyce\u2019s terminals, as the CLAUDE_CODE_OAUTH_TOKEN variable of that process only. Codex, Antigravity, OpenCode, terminal agents and the terminals Noyce opens for you never get it. A Claude profile with its own config folder or API key keeps its own account. Claude in a WSL folder never gets this computer\u2019s token; it uses that distro\u2019s own sign-in or the distro\u2019s own token (below). Your shell, ~/.claude and the Keychain are not changed."}</li>
          <li>{"Bots, scheduled tasks and automations: the token also keeps these running when your normal Claude sign-in lapses (\u201cLogin expired\u201d). It can start runs but cannot show exact limits."}</li>
          <li>{"WSL distros: on Windows, each running distro where Claude has been used gets its own Long-lived Claude token section, because each distro keeps its own sign-in. Get its token with wsl -d <distro> claude setup-token, which the section shows with a copy button. That token is kept in its own secure storage entry, is given only to Claude runs in that distro, and is never used on this computer. This computer\u2019s token is never sent into a distro."}</li>
          <li>{"Test: runs one short claude -p request with only the token, in a scratch folder, so your normal sign-in is neither used nor touched. It reports that the token works, that it was rejected (run claude setup-token again and paste the new one), that Claude Code is not installed, or the error Claude printed. It gives up after 60 seconds."}</li>
          <li>{"When Claude refuses it: if a run started with the token gets a 401, Noyce marks the token Not working with the time and reason, and stops using it until you save a new one or a test passes. A worker or scheduled task refused this way is started again once with your normal sign-in, and its message says so."}</li>
          <li>{"Limits: the exact limits reading keeps using your normal sign-in. The token cannot use claude.ai connectors or Remote Control; MCP servers you set up locally still work."}</li>
          <li>{"macOS: the setting starts off after you save a token. Claude Code has been reported to remove its Keychain sign-in when a process given this token exits, which would log out Claude outside Noyce. Turn it on only if every Claude you use runs from Noyce."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Web search and page reading"}</h2>
        <p>{"Let agents use the web, in Settings > Agents, applies to every chat Noyce starts: new, resumed, handed off, woken, compared, workers, plans, side chats and SSH remote chats. It also applies to scheduled tasks, which run with nobody there to answer a permission prompt."}</p>
        <ul>
          <li>{"Claude Code: in a chat, its own permission settings decide when it may search or read a page. In a scheduled task, Noyce allows its WebSearch and WebFetch tools. Off removes both tools everywhere."}</li>
          <li>{"Codex: on asks for live search results, in chats and in scheduled tasks. Off turns its web search off, along with ChatGPT apps, whose search service can also reach the web."}</li>
          <li>{"Antigravity: searches the web and reads pages on its own, in chats and in scheduled tasks. Noyce cannot turn this off."}</li>
          <li>{"OpenCode: follows its own settings. Its webfetch tool is allowed by default, and its websearch tool depends on its provider. Noyce does not change either."}</li>
          <li>{"Terminal agents: follow their own settings."}</li>
        </ul>
        <p>{"With this off, the browser pane that Noyce tools give agents opens only pages on this computer, such as localhost. Off does not stop an agent from running a command that reaches the internet, such as curl. Commands follow the project's trust setting."}</p>
      </section>
      <section>
        <h2>{"GitHub, GitLab, Bitbucket, Jira and Linear"}</h2>
        <p>{"Sign in with the service's button: it opens in your browser and returns to Noyce. The tokens are kept in your system's secure storage, per account profile. Linear connects the workspace your browser is signed in to. Atlassian asks which Jira site to use on its own page. Bitbucket connects your account, so every workspace you can see is available. GitHub then shows Pick your repositories, which opens GitHub's install page for the Noyce app; without it, Noyce uses the GitHub CLI's own sign-in if it has one. GitLab, Bitbucket, Jira and Linear also take a pasted token instead."}</p>
        <p>{"Agent tools, on each of these pages, sets what agents may write to that service: Ask first (the default), Allow, or Off. See Noyce tools for agents."}</p>
      </section>
      <section>
        <h2>{"Bitbucket, GitLab, Jira and Slack"}</h2>
        <p>{"Each has a Setup guide button that opens its guide in your browser. Pasted tokens are stored in owner-only files on this computer and never logged."}</p>
      </section>
      <section>
        <h2>{"Quick actions and Notifications"}</h2>
        <p>{"Quick actions holds the saved prompts you insert with /. Notifications chooses which events alert you, whether Jake may, and your quiet hours. On a phone or browser it also has Notifications on this device and Send test, and in the Android app Stay connected. See "}<a href="/docs/notifications">{"Notifications"}</a>{"."}</p>
      </section>
      <section>
        <h2>{"Devices and phone"}</h2>
        <p>{"Use this desktop from your phone is the one Remote switch: it lets any device signed in to your account open your chats here. Chats on your phone chooses which: All my chats, or Only ones I pick, where you turn on Show on phone in a chat's Overview. It needs you to sign in under Account first, and signing in does not turn it on. The cloud in the title bar and the tray show the same switch and change it too. Under it, Turn on automatically when this computer is locked lets phones in while the screen is locked even when the switch is off. When the switch is off, a phone says where to turn it on. Signed-in devices lists other devices with Last seen and Remove."}</p>
      </section>
      <section>
        <h2>{"Account"}</h2>
        <ul>
          <li>{"Sign in with Continue with GitHub or with email and password. Sign out ends it."}</li>
          <li>{"What this desktop shares: Publish usage to your account (limits, spend and activity for your phone; chat text is never sent), Back up usage history, and Keep this computer awake for your phone. All three are off by default."}</li>
          <li>{"On the website: Export my data downloads everything your account holds, and Delete my account removes it after you type your email to confirm. Chats on your desktop stay there."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Appearance"}</h2>
        <p>{"Theme: System, Light or Dark. The app opens in Dark, a true black theme, until you choose; System follows your computer. Contrast: High uses pure black or white, stronger borders and brighter text. Font size: Small, Default, Large or Extra large. Light theme and Dark theme each have a preset (Noyce's own or one from a plugin), a background, a foreground and an accent, picked or typed as a hex value, with a code preview and a reset. Noyce adjusts the colors you pick so text stays readable. Badges show an icon, with the words in a tooltip when you point at it, and integrations show their own brand marks. Sidebar: Show scratch, temp and agent folders, and Show archived projects. Status bar: Show what is playing."}</p>
      </section>
      <section>
        <h2>{"Keyboard"}</h2>
        <p>{"Every shortcut, in groups. Choose Change, then press the keys. Escape leaves a shortcut as it was and Backspace takes its key away. A shortcut that shares its keys with another one, or that your browser keeps for itself, says so. Changes stay on this device."}</p>
      </section>
      <section>
        <h2>{"Plugins"}</h2>
        <p>{"Add a plugin takes a plugin from a folder, a zip file or a git address and shows what it adds and may access before you turn it on. Each installed plugin has an on switch, Update and Remove. Themes from plugins are presets in Appearance. See the plugins guide."}</p>
      </section>
      <section>
        <h2>{"Security"}</h2>
        <p>{"On the website and phone, Lock this device adds an app lock. On the desktop, your computer's own sign-in protects Noyce."}</p>
      </section>
      <section>
        <h2>{"Advanced"}</h2>
        <ul>
          <li>{"Plans: the monthly price of your Claude plan, ChatGPT plan and Google AI plan, used for Value in Insights."}</li>
          <li>{"Data: Export usage (CSV) and Re-read agent logs when numbers look stale."}</li>
          <li>{"Chat attachments: attachments are kept outside your projects in Noyce's folder and deleted with their chat or after 30 days. If older versions saved attachments in a project's .noyce/attachments folder, each project is listed with Move to Noyce and Delete. Both ask first."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Diagnostics and About"}</h2>
        <p>{"Diagnostics runs the same checks as noyce doctor, problems first, each marked OK, Needs attention or Problem with its To fix line, plus Check again and Handoff evals. About shows the version and where updates stand: Check now, Restart to update once a version is downloaded, or Update now for a command line installed with npm or Homebrew. Go back returns to the version you had before. The switch below is Update automatically in the desktop app, and Check for updates automatically for a command line install."}</p>
      </section>
      <section>
        <h2>{"Report a problem"}</h2>
        <p>{"Opens from the flag button in the status bar at the bottom of the desktop window, or from Settings. Choose Bug, Problem or Feedback, describe what happened, and optionally add a reply email. If you are signed in, your account email is filled in; change or clear it. Replies go to that address, and we email you a copy of your report. Two boxes, both off by default, add more detail: Include Noyce logs and Include device details. Each has a Preview what is sent control that shows the exact text before it is attached. Tokens, keys, other people's email addresses and your user name in file paths are removed first. Without the boxes ticked, only your description, your reply email if given and the Noyce version are sent. If sending fails, the message says why and your text stays in the form; after it succeeds, the form says where replies go. See the privacy notice for retention."}</p>
      </section>
      <section>
        <h2>{"If a section does not load"}</h2>
        <p>{"A section that cannot reach the desktop says Could not load this setting with the reason and a Retry button. On the website and phone, desktop-only sections say Open Noyce on your desktop, or connect to it, to change this."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/notifications">Notifications</a> · <a href="/docs/diagnostics">Diagnostics</a> · <a href="/docs/updates">Updates</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="/docs/media-player">Media player</a></p>
      </section>
    </DocPage>
  );
}
