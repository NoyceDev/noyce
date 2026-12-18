import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/codex-limit-reached";

export const metadata = pageMetadata(
  path,
  "Codex Weekly Limit Reached? Your Options | Noyce",
  "Codex weekly limit reached? See when it resets, or hand the task to Claude Code or Antigravity with a short briefing and keep working in Noyce.",
);

const faq = [
  {
    question: "When does the Codex limit reset?",
    answer: "It depends on your plan. OpenAI's help centre lists a 5-hour and a weekly limit on some plans and a weekly limit only on others, and each window resets on its own schedule. Noyce reads the windows Codex records on your machine and shows the share used and the reset time for each, in the status bar and in Insights. A reading can be out of date, and Noyce says so when it is. Codex itself is the authority on your plan.",
  },
  {
    question: "How do I move the task to another agent?",
    answer: "In the Codex chat, press Switch when Noyce suggests another agent, or pick Claude Code or Antigravity and a model in the message box and send. Noyce starts a new session of that agent in the same project and gives it a briefing first. The Codex chat stays exactly as it was.",
  },
  {
    question: "What does the briefing carry?",
    answer: "Your objectives, the paths of files that changed in the project, and recent activity, with secrets redacted. Noyce builds it on your machine without calling a model. It does not carry Codex's private reasoning, the full transcript or the contents of your files, so the new agent does not start with Codex's complete working state. For a long chat Noyce asks which summary to send; the one written by the outgoing agent is not offered while Codex is at its limit, so the local one is used.",
  },
  {
    question: "What does switching cost?",
    answer: "Noyce is free and the briefing costs nothing to build. The receiving agent reads the briefing as a prompt and then does the work, so it spends its own tokens and counts against its own limits. You need to be signed in to that agent on a plan of your own. Switching does not add Codex usage or get around OpenAI's limit.",
  },
  {
    question: "Can Noyce switch for me?",
    answer: "Yes, if you choose that. In Settings, General, under When a limit runs out, pick Ask me, Automatically or Never, and set the order of agents and the model for each. Automatic switching only picks an agent that is signed in and has headroom Noyce could read in the last few minutes, and it starts the new agent with the Project trust setting that project already has, except that in a project set to Skip all permissions it starts at Trust fully, without the skip flag. If no agent qualifies, Noyce says so and does nothing.",
  },
  {
    question: "Can I go back to Codex after the reset?",
    answer: "Yes. The Codex chat is kept. Press Resume when it resets in that chat and Noyce gets the Codex session running again once it reads that the limit has reset, then sends one message asking Codex to continue where it stopped.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="Codex weekly limit reached: what are your options?"
      answer="When Codex says you have reached your weekly or 5-hour limit, you can wait for the reset or move the task to another agent you already pay for. Noyce shows when each Codex limit resets and can hand the task to Claude Code or Antigravity with a short briefing, so the work carries on while Codex is locked."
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
        <p><a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/model-switching">Switch Claude Code to Codex mid-task</a> · <a href="/docs/auto-resume-after-limit-reset">Resume after the limit resets</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="https://help.openai.com/en/articles/20001625-understanding-chatgpt-and-codex-shared-usage-limits">OpenAI on ChatGPT and Codex usage limits</a> · <a href="https://chatgpt.com/codex/pricing/">Codex pricing and usage</a></p>
      </section>
    </DocPage>
  );
}
