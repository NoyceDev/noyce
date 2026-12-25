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

export default function Page() {
  return (
    <DocPage
      path="/docs/jake"
      published="2026-12-24"
      updated="2026-12-26"
      title="Jake, the Sidekick You Can Text"
      answer="Jake is your sidekick in Noyce. You text him what you want in plain words, and he gets it done with the coding agents you already have: a ticket, a review, a question, a reminder. Nothing other people would see goes out until you say yes, unless you allowed that kind of thing."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(questions)).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I start?"}</h2>
        <ol>
          <li>{"Select Jake in the sidebar. The first time he introduces himself: drag through an example night and choose what he watches, which agents do the work and what he may do without asking."}</li>
          <li>{"Write to him as you would to a person. Reply to a message, react to it, star it, search, or send pictures and files."}</li>
          <li>{"To have him work on tickets, turn on Take on tickets in Settings > Jake. While it is off he still answers and reminds you."}</li>
        </ol>
      </section>
      <section>
        <h2>{"What can I ask him?"}</h2>
        <ul>
          <li>{"Work on code: do SHOP-42, or do SHOP-42 with Claude Opus on high, in WSL. Without a name he takes an agent that has room."}</li>
          <li>{"Reviews: read this pull request. An agent reads what it changes, without running any of it, and he drafts the comment. GitHub, GitLab and Bitbucket."}</li>
          <li>{"Your chats: find one, read it, write in it, stop it or move it to another agent. He tells you the answer when it is there."}</li>
          <li>{"What you would click in Noyce: make a folder, clone a repository, look at changes, commit, push, open or merge a pull request, tidy up chats."}</li>
          <li>{"Everyday things: reminders on days and times you choose, timers, lists, questions, and work to do later or every week."}</li>
          <li>{"Your calendar and mail, once connected: what is on, where the gaps are, who wrote. He writes answers and events for you."}</li>
        </ul>
        <p>{"Say how you want it done and he passes that on: what to leave alone, who does it, and whether another agent checks it. He adds no steps of his own."}</p>
      </section>
      <section>
        <h2>{"Can one text use several agents on several computers?"}</h2>
        <p>{"Yes. Write: get Codex to check the plan, then have Antigravity build it on the Mac mini. The steps run one after the other, in the order you gave, and each gets your words, the last report and the code. One message has a row for each step: who, where and how it stands. A tap opens that step's chat."}</p>
        <ul>
          <li>{"Where a step can run: this computer, WSL, another computer with Noyce that you allowed for Jake, or an SSH machine from Settings > Machines, which needs git, tmux, the project and the agent signed in."}</li>
          <li>{"The code goes along into a new worktree on its own branch. It is never pushed or merged on the way, and files Git ignores, such as .env, stay behind. Work over 15 MB does not go by itself: he asks."}</li>
          <li>{"Ask for a check and it can send the work back to the agent who did it. After two rounds he asks you: one more, go on anyway, or stop."}</li>
          <li>{"He looks first whether each computer, project, agent and plan is ready. What is missing he says at once, with what would work. He never swaps an agent or a computer by himself."}</li>
          <li>{"If a computer stops answering, its step goes on there. After ten minutes he tells you, and you can wait or name another one."}</li>
        </ul>
        <p>{"Each step has the permissions Jake's work has on the computer it runs on, never more. Computers with Noyce need the same version."}</p>
      </section>
      <section>
        <h2>{"What does he do without asking?"}</h2>
        <p>{"He can do what you can do in Noyce: open and stop chats, show one on your phone, answer what an agent asks, use a terminal, look after schedules and machines. He asks before he pushes, merges, deletes, comments, sends, types in a terminal or changes what agents may do. Type yes or press the button; if you write something else, he reads that instead. What he finished waits in his chat with its text, ready to send or throw away. In Settings > Jake, under Sends without asking, you can allow single kinds: draft pull requests, pull requests for review, comments on pull requests, comments on tickets, and calendar entries. Mail and invitations always wait for your yes."}</p>
        <p>{"Permissions, passwords and sign-ins stay with you, and nothing runs in a terminal without your yes. He never uses an agent's mode that skips all permissions, and never writes to a chat that has it."}</p>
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
        <p>{"Good morning, in the same settings, has him say at a time you choose what the day has and what waits for you. Things you may have forgotten brings up reviews and questions that waited for a day, and what you wrote you would do, once each."}</p>
      </section>
      <section>
        <h2>{"Where is he kept?"}</h2>
        <p>{"Without an account he stays on one computer. Signed in, his conversation, memory, lists, reminders, tasks and settings, your calendar and mail accounts and your GitHub, GitLab, Linear, Jira and Bitbucket sign-ins are kept in your Noyce account, encrypted before they leave your computer, so only your devices can read him. Noyce cannot. The account does see your devices and their names, which one runs him, and when and how much is written. Files and pictures you send him, and unfinished code, never go to the account: they go from device to device. Agent sign-ins follow only if you turn on sign-in sync."}</p>
        <p>{"GitHub through the gh command line is not copied: sign in with the GitHub button once and he can use it on your other computers. A computer with its own sign-in for a service keeps it. Signing out withdraws the shared one everywhere."}</p>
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
        <p>{"The computer he lives on and the next one keep your most recent projects with a remote ready, cloned into Noyce's own folder. Never into a folder of yours, without running setup scripts, at most five, up to 2 GB each and only while 10 GB are free. A project that cannot be prepared is named with the reason. Turn it off in Settings > Jake, where you can also remove the copies. Uncommitted work travels directly between your computers while both are on; if it did not arrive, he says so and asks whether to wait or start again."}</p>
      </section>
      <section>
        <h2>{"What if I lose a device?"}</h2>
        <p>{"Choose Remove this device everywhere. It ends every other sign-in of your account (you sign in again on your other devices), takes the device off Remote and out of Jake with a new key, and names what else to end: the GitHub or Google session in its browser, the agents' own sign-ins and the services he was connected to. What the device already had stays on it."}</p>
      </section>
      <section>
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
