import { Fragment } from "react";
import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/jake",
  "Jake: Text an Assistant That Runs Your Coding Agents | Noyce",
  "Text Jake what you need and he gets it done with the coding agents you already have. What he can do, what waits for your yes, and how to set him up."
);

const questions = [
  { question: "What does Jake cost?", answer: "Nothing extra. He thinks with one of the agents you already have, so what he does counts against that agent's limits. Under Advanced in Settings > Jake you can have him tell you, or stop, when a day passes a number of tokens." },
  { question: "Does he work while my computer is off?", answer: "One of your computers has to be on. Signed in with a second computer that reads him, the next one goes on when the first stops: within seconds after you close it properly, after about half a minute when it just vanishes. With every computer off, your phone still shows him and what you write waits." },
  { question: "Which agents can he use?", answer: "Codex, Antigravity, OpenCode and Claude Code. Claude Code thinks or works for him only if you chose it." },
  { question: "Can he see my files?", answer: "Only what you send him, and what Noyce shows of a chat's project. For work in a project he sets one of your agents going, in its own copy of the code." },
  { question: "Does he have a voice, or use my screen?", answer: "No. You text him, and he works through Noyce, not by moving your mouse." }
];

/** What he keeps to. web/test/jake-guide.test.mjs compares the numbers with the code. */
const limits: [string, string][] = [
  ["Jobs at the same time", "One on each computer. Agents at the same time, under Advanced, raises it to 3."],
  ["Steps in one message", "Up to 12, one after the other."],
  ["Checks that send work back", "2 rounds, then he asks you."],
  ["Longest step", "45 minutes. You can change it."],
  ["The same command failing", "After 3 times he stops and asks."],
  ["Finished work waiting for your answer", "5 copies of a project. Then he starts nothing new until you have answered or cleared some."],
  ["Room a computer needs", "2 GB of memory and 5 GB of disk. With less he waits."],
  ["Your agents' limits", "He leaves 15% for work where he picks the agent. You can change it. An agent you name may go to the end."],
  ["Work a rule starts", "5 a day. You can change it."],
  ["On battery", "Work a rule started waits while you are using a laptop on battery. What you ask for starts."],
  ["Reminders", "200, and at most every 5 minutes."],
  ["Mailboxes and calendars", "10. He lists up to 25 mails at a time, and names attachments without reading them."],
  ["How often he looks at tickets", "Every minute when there is news, every 5 minutes when it is quiet, every 15 on battery."],
  ["How long a question waits", "A day. If it still matters then, he asks again."],
  ["Computers and phones", "32 that can read him."],
  ["Work moving between computers", "15 MB. For more he asks first."],
  ["Projects kept ready", "5, up to 2 GB each."],
  ["Codes for a new device, Slack or Discord", "Good for 10 minutes."]
];

const settings: [string, string, string][] = [
  ["Take on tickets", "He works on tickets. Off, he still answers and reminds you.", "Off"],
  ["On my phone", "Text him from your phone.", "Off"],
  ["Thinks with", "The agent and model behind his answers.", "Whoever has room"],
  ["Failing checks", "A message each time checks on your branches fail. Off, they are only in his good morning. Needs Checks under Watches.", "On"],
  ["Good morning", "A message with what the day has, at a time you choose. You also choose what is in it: finished work, failing checks, automations, merge conflicts, reviews and questions, mail, tickets and your day.", "Off"],
  ["Things you may have forgotten", "Reviews, questions and promises that waited for a day.", "On"],
  ["Delete old messages", "After a week, a month, 3 months or a year. Important messages stay.", "Never"],
  ["Text him from", "Your own Slack or Discord bot.", "Not linked"],
  ["Calendar and mail", "The accounts he may read.", "None"],
  ["Computers and phones", "Who can read him, and which computer has him first.", "This computer"],
  ["Stay on", "He waits for the first computer instead of moving to the next.", "Off"],
  ["Projects ready", "Copies of recent projects on the computers he uses.", "On"],
  ["Watches", "Linear, GitHub, GitLab, Bitbucket, Jira and your checks.", "Nothing"],
  ["Tickets and projects", "Which project a team's tickets are for, and whether he does them, has them checked or only looks into them.", "None"],
  ["Starts without asking", "Rules for tickets or failed checks, and the most in a day.", "No rules"],
  ["Sends without asking", "Kinds of things he may send by himself.", "Nothing"],
  ["Writes in chats with full access", "Chats whose agent does everything without asking, and in which you let him write.", "None"],
  ["Advanced", "Claude Code for tickets, jobs at the same time, how much of a limit he leaves, the longest step, and tokens at which he tells you or stops.", "Claude Code off, 1 job, 15%, 45 minutes, no token limits"]
];

const parts: [string, string][] = [
  ["start", "Start"], ["ask", "What to ask"], ["computers", "Several computers"], ["permission", "What waits for your yes"],
  ["cannot", "What he cannot do"], ["limits", "Limits"], ["settings", "Settings"], ["kept", "Where he is kept"], ["questions", "Questions"]
];

export default function Page() {
  return (
    <DocPage
      path="/docs/jake"
      published="2026-12-24"
      updated="2026-12-31"
      title="Jake, the Sidekick You Can Text"
      answer="Jake is your sidekick in Noyce. You text him what you want in plain words, and he gets it done with the coding agents you already have: a ticket, a review, a question, a reminder. Nothing other people would see goes out until you say yes, unless you allowed that kind of thing."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(questions)).replace(/</g, "\\u003c") }} />
      <nav aria-label="On this page">
        <p>{parts.map(([id, name], at) => <Fragment key={id}>{at > 0 && " · "}<a href={`#${id}`}>{name}</a></Fragment>)}</p>
      </nav>
      <section id="start">
        <h2>{"How do I start?"}</h2>
        <ol>
          <li>{"Select Jake in the sidebar. The first time he introduces himself: drag through an example night and choose what he watches, which agents do the work and what he may do without asking."}</li>
          <li>{"Write to him as you would to a person. Reply to a message, react to it, star it, search, or send pictures and files."}</li>
          <li>{"To have him work on tickets, turn on Take on tickets in Settings > Jake. While it is off he still answers and reminds you."}</li>
        </ol>
      </section>
      <section id="ask">
        <h2>{"What can I ask him?"}</h2>
        <ul>
          <li>{"Work on code: do SHOP-42, or do SHOP-42 with Claude Opus on high, in WSL. Without a name he takes an agent that has room."}</li>
          <li>{"Reviews: read this pull request. An agent reads what it changes, without running any of it, and he drafts the comment. GitHub, GitLab and Bitbucket."}</li>
          <li>{"Your chats: find one, read it, write in it, stop it or move it to another agent. He tells you the answer when it is there."}</li>
          <li>{"The other way round: say in any chat that Jake should know something or remind you, and its agent leaves him a note. He shows which chat it came from, and does nothing else for it until you say so."}</li>
          <li>{"What you would click in Noyce: make a folder, clone a repository, look at changes, commit, push, open or merge a pull request, tidy up chats."}</li>
          <li>{"Everyday things: reminders on days and times you choose, timers, lists, questions, and work to do later or every week."}</li>
          <li>{"Your automations: which ones there are, when each runs next, how the last runs went and what one of them found. He can also run, pause or stop one, or make a new one, on the computer you name."}</li>
          <li>{"Your calendar and mail, once connected: what is on, where the gaps are, who wrote. He writes answers and events for you."}</li>
        </ul>
        <p>{"Say how you want it done and he passes that on: what to leave alone, who does it, and whether another agent checks it. He adds no steps of his own."}</p>
      </section>
      <section id="computers">
        <h2>{"Can one text use several agents on several computers?"}</h2>
        <p>{"Yes. Write: get Codex to check the plan, then have Antigravity build it on the Mac mini. The steps run one after the other, in the order you gave, and each gets your words, the last report and the code. One message has a row for each step: who, where and how it stands. A tap opens that step's chat."}</p>
        <p>{"He knows the chats on all of them. Ask about one by what it is about: tell the chat about the oven plan on my laptop to compare two more suppliers. He finds it wherever it is, writes there and brings you the answer. The same goes for the rest of Noyce: say which computer you mean and he does it there. Remote has to be on, on both computers, and one that is off he names instead of guessing."}</p>
        <p>{"Separate jobs do not wait for each other when they are on different computers. Write: fix the login on my laptop while you update the docs on the VM. He starts an agent on each and answers in the same conversation. He does not have to move for that, and it works with every computer he can use, however many you have."}</p>
        <ul>
          <li>{"Where a step can run: this computer, WSL, another computer with Noyce that you allowed for Jake, or an SSH machine from Settings > Machines, which needs git, tmux, the project and the agent signed in."}</li>
          <li>{"The code goes along into a new worktree on its own branch. It is never pushed or merged on the way, and files Git ignores, such as .env, stay behind. Work over 15 MB does not go by itself: he asks."}</li>
          <li>{"Ask for a check and it can send the work back to the agent who did it. After two rounds he asks you: one more, go on anyway, or stop."}</li>
          <li>{"He looks first whether each computer, project, agent and plan is ready. What is missing he says at once, with what would work. He never swaps an agent or a computer by himself."}</li>
          <li>{"If a computer stops answering, its step goes on there. After ten minutes he tells you, and you can wait or name another one."}</li>
        </ul>
        <p>{"Each step has the permissions Jake's work has on the computer it runs on, never more. For steps, computers with Noyce need the same version."}</p>
      </section>
      <section id="permission">
        <h2>{"What does he do without asking?"}</h2>
        <p>{"He can do what you can do in Noyce: open and stop chats, show one on your phone, answer what an agent asks, use a terminal, look after schedules and machines. He asks before he pushes, merges, deletes, comments, sends, types in a terminal or changes what agents may do. Type yes or press the button; if you write something else, he reads that instead. What he finished waits in his chat with its text, ready to send or throw away. In Settings > Jake, under Sends without asking, you can allow single kinds: draft pull requests, pull requests for review, comments on pull requests, comments on tickets, and calendar entries. Mail and invitations always wait for your yes."}</p>
        <p>{"Permissions, passwords and sign-ins stay with you, and nothing runs in a terminal without your yes. He never uses an agent's mode that skips all permissions. The first time he is to write in a chat that has it, he asks you once for that chat; you can take it back in Settings > Jake."}</p>
      </section>
      <section id="cannot">
        <h2>{"What can he not do?"}</h2>
        <ul>
          <li>{"Work while every one of your computers is off. One has to be on."}</li>
          <li>{"Move your mouse, use your screen or speak."}</li>
          <li>{"Type passwords or keys, say yes to his own questions, add plugins or turn on Skip all permissions."}</li>
          <li>{"Move himself to another computer because you ask. You choose that in Settings > Jake; otherwise he moves only when his computer goes off or comes back."}</li>
          <li>{"Work on a project that a computer does not have. He says so."}</li>
          <li>{"Bring back mail, a comment or a merge once you said yes to it."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Can he start work while I am away?"}</h2>
        <p>{"Only by a rule you set. Under Starts without asking, choose the tickets (all of one source, or one label) and the project, or failed checks on a main branch, and how many he may start in a day. You can also just tell him: start everything labelled bug in shop by yourself. When he gets stuck or needs a decision he stops, tells you why and sends a notification."}</p>
        <p>{"He watches the sources you turn on: Linear, GitHub, GitLab, Bitbucket, Jira and the checks of your branches. Tell him which project a team's tickets are for, such as SHOP is the shop app."}</p>
      </section>
      <section>
        <h2>{"How do I see what he is doing?"}</h2>
        <p>{"He says who is on it when work starts, and a tap opens that chat. The chats he starts are in your list with his icon, and what he asked the agent is marked as his. He dresses for the work: a hard hat while code changes, glasses for a review, a magnifying glass while he looks into something, dark glasses when something waits for your yes. The tray icon is Jake too: he works while an agent works and looks up when something needs you. In a terminal, noyce jake status says the same in words."}</p>
      </section>
      <section>
        <h2>{"Where can I text him?"}</h2>
        <ul>
          <li>{"In Noyce on your computer."}</li>
          <li>{"On your phone, after you turn on On my phone in Settings > Jake on the computer and let the phone read him with a code, once. With every computer off it still shows the conversation, lists, reminders and tasks, and what you write waits."}</li>
          <li>{"In a direct message with your own Slack or Discord bot. Settings > Jake gives you a code to link it; nobody else who writes to the bot reaches him. What you say there passes through that service."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I connect calendar and mail?"}</h2>
        <p>{"In Settings > Jake, under Calendar and mail. Use a mail address with an app password (iCloud, Fastmail, Yahoo, GMX, mailbox.org, Gmail's mail and others, or your own server), or a calendar's private link, which also covers Google and Outlook calendars; a link can be read but not changed. Passwords are kept in the secret store of each of your computers and travel between them only encrypted. He never marks mail as read and never deletes it."}</p>
        <p>{"Good morning, in the same settings, has him say at a time you choose what the day has and what waits for you. A switch for each part decides what is in it: finished work, failing checks, automations, merge conflicts, reviews and questions, mail, tickets and your day. Automations are the scheduled tasks and bots of the computer he is on: which ran since yesterday, which failed, did not start or wait for you, and which run today. You can also just tell him: leave mail out of the good morning. If you want something in it that is not there, ask him to do that every morning."}</p>
        <p>{"Failing checks, under Speaks up, decides whether he writes each time checks on your branches fail. With it off he sends no message and no notification about them; they are in his good morning, he still answers when you ask, and rules that start work on failed checks go on."}</p>
        <p>{"All his times are yours: he goes by the time zone of the device you last talked to him from, also while he runs on a server with another clock. Things you may have forgotten brings up reviews and questions that waited for a day, and what you wrote you would do, once each."}</p>
      </section>
      <section id="kept">
        <h2>{"Where is he kept?"}</h2>
        <p>{"Without an account he stays on one computer. Signed in, his conversation, memory, lists, reminders, tasks and settings, your calendar and mail accounts and your GitHub, GitLab, Linear, Jira and Bitbucket sign-ins are kept in your Noyce account, encrypted before they leave your computer, so only your devices can read him. Noyce cannot. The account does see your devices and their names, which one runs him, and when and how much is written. Files and pictures you send him, and unfinished code, never go to the account: they go from device to device. Agent sign-ins follow only if you turn on sign-in sync."}</p>
        <p>{"GitHub through the gh command line is not copied: sign in with the GitHub button once and he can use it on your other computers. A computer with its own sign-in for a service keeps it. Signing out of a service withdraws the shared one everywhere. Signing a computer out of Noyce does not take them off it: remove the device for that."}</p>
      </section>
      <section>
        <h2>{"How do I add a computer or a phone?"}</h2>
        <p>{"Open Settings > Jake > Computers and phones. On the new device choose Show a code; on a device that has him choose Add a device, type or scan the code and say yes once. On a computer without a screen, noyce jake device join prints the code and noyce jake device add asks for it on the one that has him. A computer set up over SSH from one that has him needs no code. Being signed in is not enough: without the code a device reads nothing. A device you let into Remote can still use the chats and terminals you show on phones, and with a terminal it can do what you can on that computer, so take a device you do not trust off Remote too."}</p>
        <p>{"The first computer shows a recovery code once. Write it down and keep it away from your devices: with it and your account he comes back when every device is gone. If the devices and the code are both gone, Start over deletes him from the account and begins again. Removing a device makes a new key and a new recovery code. What that device already read cannot be taken back."}</p>
      </section>
      <section>
        <h2>{"Can he run on several computers?"}</h2>
        <p>{"Yes. One has him at a time. Put the computer that stays on first: a desktop, a VM or a laptop that stays plugged in. The others take over in your order when it is off, and he goes back when it is on again. Or choose Stay on, and he waits instead. He never moves only because another computer stays on. A computer without internet cannot have him; it shows its copy and messages wait."}</p>
        <p>{"Close one properly and the next has him within seconds. What other people would see is marked before it is sent, so a computer that takes over never sends it twice by itself: it checks the service where it can, or asks you."}</p>
      </section>
      <section>
        <h2>{"Are my projects ready there?"}</h2>
        <p>{"The computer he lives on and the next one keep your most recent projects with a remote ready, cloned into Noyce's own folder. Never into a folder of yours, without running setup scripts, at most five, up to 2 GB each and only while the disk has 10 GB left. A project that cannot be prepared is named with the reason. Turn it off in Settings > Jake, where you can also remove the copies. Uncommitted work travels directly between your computers while both are on; if it did not arrive, he says so and asks whether to wait or start again. Ask for work on a project that is only on another computer, and he copies it to his own first, then starts. A project without a Git address stays where it is: put Jake on that computer to work on it."}</p>
      </section>
      <section>
        <h2>{"What if I lose a device?"}</h2>
        <p>{"Choose Remove this device everywhere. It ends every other sign-in of your account (you sign in again on your other devices), takes the device off Remote and out of Jake with a new key, and names what else to end: the GitHub or Google session in its browser, the agents' own sign-ins and the services he was connected to. What the device already had stays on it."}</p>
      </section>
      <section id="limits">
        <h2>{"What are his limits?"}</h2>
        <table>
          <thead><tr><th>{"What"}</th><th>{"Limit"}</th></tr></thead>
          <tbody>{limits.map(([what, limit]) => <tr key={what}><td>{what}</td><td>{limit}</td></tr>)}</tbody>
        </table>
      </section>
      <section id="settings">
        <h2>{"What does each setting do?"}</h2>
        <p>{"All of these are in Settings > Jake, in this order. You can also ask him to change most of them, and he asks for your yes. What he may send without asking and which computers are his, only you change."}</p>
        <table>
          <thead><tr><th>{"Setting"}</th><th>{"What it does"}</th><th>{"At first"}</th></tr></thead>
          <tbody>{settings.map(([name, does, first]) => <tr key={name}><td>{name}</td><td>{does}</td><td>{first}</td></tr>)}</tbody>
        </table>
      </section>
      <section id="questions">
        <h2>Questions</h2>
        {questions.map((item) => (
          <div key={item.question}>
            <h3>{item.question}</h3>
            <p>{item.answer}</p>
          </div>
        ))}
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/notifications">Notifications</a> · <a href="/docs/tasks">Tasks from GitHub, Linear and Jira</a> · <a href="/docs/automations">Automations</a> · <a href="/docs/project-trust">Project trust</a> · <a href="/docs/privacy">Privacy</a></p>
      </section>
    </DocPage>
  );
}
