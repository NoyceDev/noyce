import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
import { CopyCommand } from "../../components/CopyCommand";

export const metadata = pageMetadata(
  "/docs/handoff-evals",
  "Handoff Evals: Context That Survives an Agent Switch | Noyce",
  "Run Noyce's handoff evals to score how much of a conversation's goals, files and open tasks reach the next agent. Local sample cases, no quota used."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/handoff-evals" updated="2026-12-24"
      published="2026-12-05"
      title="Handoff Evals: Check How Much Context Survives a Switch"
      answer="When a chat moves to another agent, Noyce hands over a brief instead of the whole transcript when the chat is long. Handoff evals score that brief on sample conversations: did it keep the goals, the files and the unfinished work, stay within its length budget, and leave secrets out? They run on your computer, start no agent and use no quota."
    >
      <section>
        <h2>{"Run them in the app"}</h2>
        <p>{"Open Settings > Diagnostics. Under Handoff quality, select Run evals. When it finishes, the row says how many sample handoffs kept their context, the average score and when it last ran. If it fails, the error is shown; select Run evals to try again."}</p>
      </section>
      <section>
        <h2>{"Run them from a terminal"}</h2>
        <CopyCommand command="noyce evals handoff" />
        <p>{"--json prints the full report, --no-save skips storing it for the app, and --dir FOLDER runs your own cases instead of the built-in set. A low score never makes the command fail; it is a report only."}</p>
      </section>
      <section>
        <h2>{"How is a case scored?"}</h2>
        <p>{"Each case is a short made-up conversation plus what a handoff must carry. Noyce builds the same brief it would give a new agent and checks it:"}</p>
        <ul>
          <li>{"Goals: 40 percent of the score."}</li>
          <li>{"Files that matter: 25 percent."}</li>
          <li>{"Open tasks: 25 percent."}</li>
          <li>{"Staying within the length budget: 10 percent."}</li>
        </ul>
        <p>{"A case passes at 80 percent or more, within its budget, and with no secret leaked. The checks look for key phrases, so every score is an estimate, not an exact measure of what an agent understands."}</p>
      </section>
      <section>
        <h2>{"Write your own cases"}</h2>
        <p>{"A case is a JSON file with an id, a title, the source_agent and target_agent, the touched_files, a list of events (each with a role and content), and an expect block listing goals, files, open_tasks and optional forbidden strings that must never appear. Put your files in one folder and run noyce evals handoff --dir FOLDER. Reports from your own folder are not stored."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/model-switching">Model switching</a> · <a href="/docs/switch-when-limit-reached">When a limit runs out</a> · <a href="/docs/diagnostics">Diagnostics</a></p>
      </section>
    </DocPage>
  );
}
