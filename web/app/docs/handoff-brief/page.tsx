import DocPage from "../../../components/DocPage";
import { buildFaqJsonLd, pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/handoff-brief",
  "Switch AI Coding Agents Without Losing Context | Noyce",
  "Noyce 2.5 keeps a record of each chat's requests, tests, files and decisions, and gives the next agent a brief you can read and correct."
);

const questions = [
  {
    question: "When can I use it?",
    answer: "It comes with Noyce 2.5, which is not out yet. Noyce 2.4 already switches agents with a shorter brief of your goals, the changed files and the recent activity.",
  },
  {
    question: "Does it use my tokens?",
    answer: "Writing the brief does not: Noyce builds it on your computer without calling a model. The next agent reads it, which costs input tokens like any message. For a long chat the brief is about 5,000 tokens, and you can choose about 3,000 or 12,000. A summary by the outgoing agent is optional and does use its tokens.",
  },
  {
    question: "Which agents does it work with?",
    answer: "Claude Code, Codex and Antigravity, in any direction. OpenCode chats keep a record too. Noyce cannot read the log of other command-line agents, so their chats have no record of commands and files.",
  },
  {
    question: "Does the record leave my computer?",
    answer: "Not on its own. It is stored in the local Noyce database and is not part of account sync. The next agent gets the brief, so its provider sees that text. Text that looks like a key, token or password is replaced before it is stored.",
  },
];

const EXAMPLE = `## Asked for and not reported done
- At the end, add one line per change to CHANGELOG.md under Unreleased.

## Rules the person set
- Never change shop/legacy.py, the billing service imports it.
- And money stays in integer pence, no floats.

## Asked for, probably done (check before you finish)
- Also make the report show the discount per line, only on lines that have one.

## Tests and commands that failed, latest first
- \`python3 -m unittest\`: 1 failing (test_bulk_discount_starts_at_ten)

## Files, latest first
Changed: tests/test_shop.py, shop/cart.py, shop/discounts.py`;

export default function Page() {
  return (
    <DocPage
      path="/docs/handoff-brief"
      published="2026-12-22"
      title="Switch AI Coding Agents Without Losing Context"
      answer="Noyce 2.5 will keep a record of every chat: what you asked for, the rules you set, which tests fail, what was decided and which files changed. When you move the chat from Claude Code to Codex or another agent, the next one gets a brief written from that record, and you can read and correct it first. Noyce 2.5 is not released yet."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildFaqJsonLd(questions)).replace(/</g, "\\u003c") }} />
      <section>
        <h2>What gets lost in a switch today?</h2>
        <p>A new agent cannot read the old one&apos;s memory. If it gets the last few messages, it misses what you said an hour ago: the changelog line you wanted at the end, or the file it must not touch. If it gets the whole transcript, you pay for every token of it again, and a long chat may not fit.</p>
      </section>
      <section>
        <h2>What does the next agent receive?</h2>
        <p>A chat of up to about 32,000 characters goes over whole. A longer one is cut down to what is still open, decided, changed and failing, plus the latest conversation. This is the start of a real brief, from a made-up shop project we use for testing:</p>
        <pre tabIndex={0} aria-label="Example brief"><code>{EXAMPLE}</code></pre>
        <p>The agent is told that the files on disk are the truth and that the brief is background, not a new request. It can look up older messages, a file&apos;s history or the full list of requests with the noyce_context tool.</p>
      </section>
      <section>
        <h2>Can I check it before it is sent?</h2>
        <p>Yes. In a long chat, Noyce shows the brief when you pick another agent. You can edit it, write what to do next, or have the outgoing agent add a summary. If you would rather not be asked, choose Switch right away in Settings.</p>
        <p>The record is also in the chat&apos;s Overview, under State. Tick off a request, remove something Noyce misread, or mark any message as a decision, a request or a rule. It works from your phone too.</p>
      </section>
      <section>
        <h2>How much better is it?</h2>
        <p>We replayed 53 real chats, stopped each one at several points (304 in total), and compared the brief from Noyce 2.4 with the new one against what happened next in the chat.</p>
        <table>
          <thead><tr><th>What the next turns needed</th><th>2.4 brief</th><th>2.5 brief</th></tr></thead>
          <tbody>
            <tr><td>Names of files, functions and commands they used</td><td>85.1%</td><td>91.4%</td></tr>
            <tr><td>The same, in chats of 32,000 to 90,000 characters</td><td>67.3%</td><td>86.9%</td></tr>
            <tr><td>The same, in chats over 90,000 characters</td><td>60.6%</td><td>71.1%</td></tr>
            <tr><td>The last three things the person asked</td><td>100%</td><td>99.6%</td></tr>
          </tbody>
        </table>
        <p>We then gave Codex and Antigravity a half-finished job from a chat of 118,000 characters and checked five things with a script: the tests pass, the report shows the discount, the changelog is updated, the forbidden file is untouched and money stays in whole pence. With the 2.4 brief each agent got 3 of 5 in all three runs. With the 2.5 brief each got 5 of 5 in all three. On a shorter version of the chat, Codex got 5 of 5 with both.</p>
        <p>Read these numbers with care. The replay chats come from one person, and we tuned the brief on the same chats. The live test is one small job. In long chats the new brief is about twice as long as the old one, so the next agent reads more.</p>
      </section>
      <section>
        <h2>What can it still miss?</h2>
        <p>Requests and rules are found by the way they are worded, so an unusual one can be missed and a remark can be taken for a request. That is why the brief is yours to edit. Work done before you update to 2.5 is known only from the messages. The agent&apos;s private reasoning is never carried over.</p>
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
        <p><a href="/docs/model-switching">Model switching</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/export-chat">Export a chat</a> · <a href="/docs/handoff-evals">Handoff evals</a></p>
      </section>
    </DocPage>
  );
}
