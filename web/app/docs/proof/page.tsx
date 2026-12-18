import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/proof",
  "Proof: Attach Screenshots, Test Output and Logs | Noyce",
  "Attach screenshots, test output, logs and traces to a chat as proof, review each item, and let agents add proof with noyce proof add."
);

const howto = buildHowToJsonLd("Attach proof to a chat", "Keep evidence that a change works with the chat that made it.", [
  { name: "Open Proof", text: "In a chat, open Overview and find Proof, or select the Proof button in a diff header." },
  { name: "Add an item", text: "Select Add proof, choose Screenshot, Test, Log or Trace, and add a title." },
  { name: "Attach the evidence", text: "Choose a file, or paste test output or log lines, then select Attach proof." },
  { name: "Review it", text: "Mark the item Looks good or Needs work and add a review note." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/proof"
      updated="2026-12-18"
      published="2026-12-05"
      title="Attach Proof: Screenshots, Test Output and Logs"
      answer="Proof is evidence attached to a chat that shows a change works: a screenshot, test output, a log or a trace. You or the agent add it, and you mark each item Looks good or Needs work before you open a pull request. Proof is stored in Noyce's own folder, never in your repository."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"Where is it?"}</h2>
        <p>{"Open a chat's Overview and find Proof. Its summary reads No proof, a count with how many need work, all looks good or unreviewed. The diff header also has a Proof button. Proof is available on the computer that runs your agents, not on the website or phone."}</p>
      </section>
      <section>
        <h2>{"How do I add proof?"}</h2>
        <ol>
          <li>{"Select Add proof."}</li>
          <li>{"Choose the kind: Screenshot, Test, Log or Trace."}</li>
          <li>{"Optionally type a title, for example Mobile 390px layout."}</li>
          <li>{"Select Choose file, or paste test output, log lines or a trace into the text box. Screenshots need an image file."}</li>
          <li>{"Optionally add a note, then select Attach proof."}</li>
        </ol>
        <p>{"Each item can be up to 10 MiB. Files are copied to Noyce's folder (proof/CHAT under the Noyce data folder), so they never end up in a commit."}</p>
      </section>
      <section>
        <h2>{"How do I review it?"}</h2>
        <p>{"Each item starts Unreviewed. Mark it Looks good or Needs work, and type a review note such as what needs work, then select Save note. Copy copies the text. Remove deletes the item at once, without asking."}</p>
      </section>
      <section>
        <h2>{"How do agents add proof?"}</h2>
        <p>{"An agent can run noyce proof add FILE --kind screenshot|test|log|trace, with --title and --note. It attaches to the chat in NOYCE_SESSION_ID, or the most recent active chat; --session ID picks another. Agents started from Noyce with Give agents Noyce tools turned on can also use the noyce_proof_add and noyce_proof_list tools."}</p>
        <p>{"You can review from the terminal too: noyce proof list --session ID shows items and a summary, and noyce proof review ID --state looks_good, needs_work or unreviewed sets the state."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"Could not load proof attachments. Check that Noyce is running and retry."}</li>
          <li>{"Could not load this screenshot: the reason, then Check that Noyce is running, then retry. Select Retry to load it again."}</li>
          <li>{"Could not attach screenshot because no image file was selected. Choose an image file first."}</li>
          <li>{"Could not attach proof because no output text or file was provided. Paste the output or choose a file."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/pull-requests">Pull requests</a> · <a href="/docs/mcp-tools">Noyce tools for agents</a> · <a href="/docs/cli-reference">CLI reference</a> · <a href="/docs/browser-pane">Browser pane</a> · <a href="/docs/agent-habits">Agent habits</a></p>
      </section>
    </DocPage>
  );
}
