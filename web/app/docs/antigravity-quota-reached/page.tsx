import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/antigravity-quota-reached";

export const metadata = pageMetadata(
  path,
  "Antigravity Quota Reached? What to Do Next | Noyce",
  "Antigravity quota reached? Check which model pool is out and when it resets, or hand the task to Claude Code or Codex with a short briefing in Noyce.",
);

const faq = [
  {
    question: "When does the Antigravity quota reset?",
    answer: "Antigravity groups its models into pools, and each pool has its own 5-hour and weekly windows that depend on your plan. Exact limits for Antigravity, in Settings, Agents, is off until you turn it on. When on, Noyce asks Antigravity on your own computer for those windows, under your own sign-in, and shows the share used and the reset time for each pool in the status bar and in Insights. Google may not allow that, and it could affect your account. A reading can be out of date, and Noyce says so when it is. Antigravity itself is the authority on your account.",
  },
  {
    question: "Is another Antigravity model still available?",
    answer: "It can be. Quota is counted per pool, so a model in a different pool may still have room when one pool is used up. Pick another model in the message box. Noyce treats this as a real alternative only when it has a reading for that other pool.",
  },
  {
    question: "How do I move the task to another agent?",
    answer: "In the Antigravity chat, press Switch when Noyce suggests another agent, or pick Claude Code or Codex and a model in the message box and send. Noyce starts a new session of that agent in the same project and gives it a briefing first. The Antigravity chat stays exactly as it was.",
  },
  {
    question: "What does the briefing carry?",
    answer: "Your objectives, the paths of files that changed in the project, and recent activity, with secrets redacted. Noyce builds it on your machine without calling a model. It does not carry Antigravity's private reasoning, the full transcript or the contents of your files, so the new agent does not start with Antigravity's complete working state.",
  },
  {
    question: "What does switching cost?",
    answer: "Noyce is free and the briefing costs nothing to build. The receiving agent reads the briefing as a prompt and then does the work, so it spends its own tokens and counts against its own limits. You need to be signed in to that agent on a plan of your own. Switching does not add Antigravity quota or get around Google's limit.",
  },
  {
    question: "Can Noyce resume Antigravity after the reset?",
    answer: "Not automatically. Resume when it resets works for Claude Code and Codex chats only. For Antigravity, return to the chat after the reset time Noyce shows, or schedule your next message with Send later for a time after it.",
  },
  {
    question: "How does Noyce run Antigravity?",
    answer: "Noyce starts Google's own Antigravity command-line tool on your machine, under your own sign-in, and never calls Google's models itself. It does not raise your quota or change what your plan allows.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      title="Antigravity quota reached: what to do next"
      answer="When Antigravity says your quota is reached, check which model pool ran out and when it resets, switch to a model in another pool, or move the task to another agent you already pay for. Noyce shows each Antigravity pool's reset time and can hand the task to Claude Code or Codex with a short briefing."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(faq)).replace(/</g, "\\u003c") }} />

      {faq.map((item) => (
        <section key={item.question}>
          <h2>{item.question}</h2>
          <p>{item.answer}</p>
        </section>
      ))}

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/model-switching">Switch Claude Code to Codex mid-task</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="/docs/supported-agents">Supported agents</a> · <a href="https://antigravity.google/terms">Google&apos;s terms for Antigravity</a></p>
      </section>
    </DocPage>
  );
}
