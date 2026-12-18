import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/auto-resume-after-limit-reset";

export const metadata = pageMetadata(
  path,
  "Auto-Resume Claude Code After the Limit Resets | Noyce",
  "Queue a Claude Code or Codex chat in Noyce so its session reopens when the usage limit resets. What it does, what it leaves to you, and its limits.",
);

const faq = [
  {
    question: "Does Noyce send \"continue\" for me?",
    answer: "No. It reopens the session and stops there. The queue stores which session to reopen and its folder, never chat text, so nothing you typed is kept or replayed. Send later is how you choose the message that goes next.",
  },
  {
    question: "Which chats can be queued?",
    answer: "Claude Code and Codex chats that Noyce started. A session imported from the agent's own history is view-only until you choose Continue here. Antigravity chats and terminal agents cannot be queued.",
  },
  {
    question: "How does Noyce know the limit has reset?",
    answer: "It acts only on a limit reading it can trust. From the chat, queuing needs a reading from the last five minutes that shows the limit used up, and reopening the session needs a newer reading below 100 percent taken after the reset time. Exact limits, in Settings, Agents, is off until you turn it on. When on, Noyce uses the agent's own sign-in on your computer to ask the provider for your limits, which gives it those readings even while the agent is idle. The provider may not allow that, and it could affect your account. With no fresh reading, the chat stays queued and nothing happens.",
  },
  {
    question: "Does it resume more than once?",
    answer: "No. Each press queues one resume. Noyce removes the entry before it reopens the session, so a crash cannot repeat it.",
  },
  {
    question: "Does resuming change the agent's permissions?",
    answer: "Noyce reopens the session with the Project trust setting that project already has, and resuming never raises it. In a project left on Ask, the agent follows its own permission settings and waits for your answer when it asks, which you can give from your phone.",
  },
  {
    question: "What can it not do?",
    answer: "It does not get around the limit, and it does not work while the computer is off or Noyce is closed. While a chat is queued, Noyce asks the operating system not to sleep. It is also not a spending cap: spending limits are a separate feature, and their hard stop works for Claude Code only and lets the agent continue if Noyce cannot answer.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="Auto-resume Claude Code after the usage limit resets"
      answer="In a Noyce chat that has hit its limit, press Resume when it resets. Once Noyce reads that the limit has reset, it gets the Claude Code or Codex session running again and tells you it is ready. It does not type a prompt for you: to have the work carry on unattended, also schedule your next message with Send later for a time after the reset."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(faq)).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Queue a chat to resume</h2>
        <ol>
          <li>Run Claude Code or Codex in a Noyce chat.</li>
          <li>When the agent reports its limit, the chat shows a limit reached notice. Press Resume when it resets.</li>
          <li>Noyce waits for the reset time, then for a fresh limit reading below 100 percent.</li>
          <li>It makes sure the session is running, reopening it with the agent&apos;s own resume command if it had ended, and posts: Quota reset confirmed. Conversation reconnected and ready for your next message.</li>
          <li>To continue without you, write the next message before you leave and choose Send later with a time after the reset. The status bar shows when each limit resets.</li>
        </ol>
        <p>From a terminal, <code>noyce resume SESSION</code> queues a session. The daemon does the resuming, so it must be running.</p>
      </section>

      {faq.map((item) => (
        <section key={item.question}>
          <h2>{item.question}</h2>
          <p>{item.answer}</p>
        </section>
      ))}

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/switch-when-limit-reached">Switch to another agent instead of waiting</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="/docs/composer">The message box and Send later</a> · <a href="/docs/project-trust">Project trust</a> · <a href="/docs/approve-from-phone">Approve from your phone</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
