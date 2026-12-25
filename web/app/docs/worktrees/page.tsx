import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/worktrees",
  "Git Worktrees per Agent: Isolate, Merge or Discard | Noyce",
  "Run each agent in its own Git worktree, set it up with a recipe, see predicted merge conflicts, then merge, open a pull request or discard it."
);

const howto = buildHowToJsonLd("Run an agent in its own worktree", "Start a chat in a separate Git worktree and bring the result back into your project.", [
  { name: "Turn on isolation", text: "On the new chat screen, open Options next to Send and tick Isolate in worktree." },
  { name: "Send the first message", text: "Pick the folder and agent, type the request and send. The agent works on its own branch." },
  { name: "Check for conflicts", text: "Open Overview and look at Merge conflicts to see whether the branch merges cleanly." },
  { name: "Finish", text: "When the agent is idle, open Overview > Actions and choose Merge into the project, Open a pull request or Discard the branch." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/worktrees"
      updated="2026-12-18"
      published="2026-12-05"
      title="Git Worktrees for Each Agent"
      answer="A worktree is a second checkout of your repository on its own branch. When a chat runs in a worktree, the agent edits that copy and never touches your main checkout until you merge. Tick Isolate in worktree under Options on the new chat screen, then use Overview > Actions to merge, open a pull request or discard the branch."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I start a chat in a worktree?"}</h2>
        <p>{"On the new chat screen, open Options next to Send and tick Isolate in worktree. It is off by default and is not remembered between chats. The folder must be a Git repository. Other ways to get a worktree:"}</p>
        <ul>
          <li>{"Compare with another agent always gives each agent its own worktree."}</li>
          <li>{"Workers always run in their own worktree."}</li>
          <li>{"Create worktree in the Tasks section makes one for an issue."}</li>
          <li>{"Move to a new worktree in the Git pane moves uncommitted changes out of your checkout when you switch branch."}</li>
          <li>{"Use a new worktree when you launch a terminal agent from Settings > Agents."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I bring the work back?"}</h2>
        <p>{"Open Overview > Actions. When the chat has a worktree it shows Working on branch NAME. and these actions:"}</p>
        <ul>
          <li>{"Merge into the project merges the branch into your project folder. Noyce asks Merge NAME? first."}</li>
          <li>{"Open a pull request pushes the branch and opens a pull request."}</li>
          <li>{"Archive worktree marks the worktree as archived. Its folder and branch stay on disk, and conflict checks skip it. Noyce asks first, and the button is hidden once the worktree is archived."}</li>
          <li>{"Recover worktree appears only when the worktree folder is missing, for example after you deleted it outside the app. It clears the stale record after asking. It does not restore deleted files."}</li>
          <li>{"Discard the branch deletes the branch and its changes. Noyce asks Discard NAME? first, because this cannot be undone."}</li>
        </ul>
        <p>{"Resume this chat and the other actions appear when the agent is idle. While an action runs, its button and a status line say what is happening, for example Merging into the project. The result stays in Actions: a short message such as Merged into the project., or what went wrong and how to fix it. The Git pane shows where the branch stands afterwards."}</p>
        <p>{"Continue in Noyce appears only for chats started in another app. Chats Noyce already runs do not show it."}</p>
      </section>
      <section>
        <h2>{"Merge conflicts before they happen"}</h2>
        <p>{"The Merge conflicts section in Overview predicts conflicts between this worktree, its base branch and the other worktrees, including your uncommitted changes. It uses Git without changing any files, and checks again every 20 seconds. It shows None predicted, a number of conflicts, or Unavailable."}</p>
        <p>{"Each conflicting file names the other side and the kind of conflict, such as Both changed the same lines or One changed it, the other deleted it. Open diff shows this worktree's edit. Tell the agent sends the list to the agent, Open other chat jumps to the other worktree's chat, and Check again runs the check now."}</p>
      </section>
      <section>
        <h2>{"When a merge into the project stops on conflicts"}</h2>
        <p>{"If Merge into the project hits conflicts, Noyce keeps the merge in your project folder instead of undoing it, and Actions shows the conflicted files with three choices. The worktree and its branch are not touched."}</p>
        <ul>
          <li>{"Resolve with agent sends the files and their conflict regions to this chat's agent, asking it to resolve them in the project folder and not to continue or abort on its own."}</li>
          <li>{"Continue commits the merge once no file has conflict markers left, then finishes the merge as usual and removes the worktree. It refuses and names the file while markers remain."}</li>
          <li>{"Abort asks first, then puts the base branch back exactly as it was before the merge. Merge into the project can be tried again later."}</li>
        </ul>
        <p>{"The panel comes back if you reopen the chat while the merge is still stopped. The Git pane of a chat in that project folder shows the same merge. Chats that run outside Noyce cannot receive messages from it, so Resolve with agent is not offered there and the panel says to resolve the files yourself."}</p>
      </section>
      <section>
        <h2>{"Set up new worktrees with a recipe"}</h2>
        <p>{"A new worktree lacks files Git ignores, such as .env, and installed dependencies. Add a recipe to the repository and Noyce prepares each new worktree. Create .noyce/worktree.yaml with up to three lists:"}</p>
        <pre tabIndex={0}><code>{"copy:\n  - .env.local\nsetup:\n  - npm ci\ntabs:\n  - terminal\n  - file:README.md"}</code></pre>
        <ul>
          <li>{"copy: files or folders to copy from your main checkout. Paths must be relative and stay inside the repository."}</li>
          <li>{"setup: commands to run in the new worktree. Each one may run for up to 5 minutes."}</li>
          <li>{"tabs: panes to open: terminal opens a workspace terminal, overview, files and changes open the Overview, and file:PATH opens a file."}</li>
        </ul>
        <p>{"You can also list paths to copy, one per line, in a .worktreeinclude file at the repository root. Lines starting with # are ignored."}</p>
      </section>
      <section>
        <h2>{"Why does Noyce ask before running a recipe?"}</h2>
        <p>{"Setup commands come from the repository, so Noyce shows Run worktree setup recipe? with every file and command before anything runs. Choose Allow once, Always for this repo, Skip or Decide later. If the recipe changes, Noyce asks again. A recipe that only copies files or opens tabs runs without asking."}</p>
        <p>{"While setup runs, a banner says Setting up worktree. The agent may start before this finishes. If a step fails, the banner explains why and how to recover, with Retry, Retry and overwrite (when a file already exists) and Dismiss."}</p>
      </section>
      <section>
        <h2>{"Ports for dev servers"}</h2>
        <p>{"Each worktree gets its own block of 20 TCP ports between 20000 and 29999, so two agents can run dev servers at once. Agents started in the worktree get PORT set to the first port, plus NOYCE_PORT_BASE, NOYCE_PORT_END and NOYCE_PORT_RANGE. Select Preview ports in the chat toolbar to see listening servers and open them. The browser pane guide covers this dialog."}</p>
      </section>
      <section>
        <h2>{"From the CLI"}</h2>
        <p>{"With the daemon running, noyce worktree status --session ID shows a chat's worktree. merge, discard and archive need --yes (or --dry-run to preview), and recover updates the record after changes made outside Noyce."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/compare-ai-coding-agents">Compare two agents</a> · <a href="/docs/project-trust">Project trust</a> · <a href="/docs/git-pane">Git pane</a> · <a href="/docs/pull-requests">Pull requests</a> · <a href="/docs/browser-pane">Browser pane and preview ports</a> · <a href="/docs/running">Running tasks, processes and ports</a></p>
      </section>
    </DocPage>
  );
}
