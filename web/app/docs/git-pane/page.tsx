import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/git-pane",
  "Use the Git Pane: Branches, Commits and Stashes | Noyce",
  "Switch branches, stage single hunks and lines, commit with an agent-written message, pull, push, resolve conflicts and stash from the Git pane."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/git-pane"
      published="2026-12-05"
      title="Use the Git Pane: Branches, Commits and Stashes"
      answer="The Git pane is a small Git client for the chat's folder. Open it with the branch button in the chat toolbar or Ctrl+Shift+G, then switch or create branches, stage or discard whole files, hunks or single lines, commit or amend, pull, push or force push, finish a merge or rebase that stopped on conflicts, manage stashes, read recent commits and open a pull request. On a phone it opens as a full-screen sheet."
    >
      <section>
        <h2>{"How do I open it?"}</h2>
        <p>{"In a chat, select the branch button in the toolbar. It shows the branch name, or Git when there is none, and its tooltip reads Open Git pane (branch) · Ctrl+Shift+G. The keyboard shortcut is Ctrl+Shift+G, or Cmd+Shift+G on macOS. The pane header reads Git · branch with Refresh Git and Close Git pane buttons."}</p>
        <p>{"The toolbar also shows a dot titled Uncommitted changes when the folder has edits, a stash count, and a sync button such as 2↓ 1↑ when the branch tracks a remote. Select it to fetch, then pull and push. If it fails, Noyce shows Sync failed. Check your network and remote access, then try again."}</p>
      </section>
      <section>
        <h2>{"Branches"}</h2>
        <p>{"Type in Find or create a branch. Press Enter to switch to an exact match, or to create a branch with that name. Each branch shows Current or how far it is behind and ahead. Create branch says whether your uncommitted changes carry over to the new branch."}</p>
        <p>{"When you switch with uncommitted changes, Noyce asks what to do with them:"}</p>
        <ul>
          <li>{"Commit first: type a Commit message, then switch."}</li>
          <li>{"Stash and switch: the changes go to Stashes. Restore them later from there."}</li>
          <li>{"Move to a new worktree: the changes move to a new worktree so this checkout stays as it is. This choice is hidden when the chat already runs in a worktree."}</li>
        </ul>
        <p>{"Unsaved edits in the file editor block a switch: save or discard them first."}</p>
      </section>
      <section>
        <h2>{"Changes and commits"}</h2>
        <p>{"Changes lists every changed file with Stage or Unstage and a tag: Staged, Partly staged, New or Modified. Working tree clean means nothing changed. Type in the commit box: it says Commit message (staged files) when something is staged and Commit message (all changes) when nothing is. Select Commit, or Commit and push to push at once. Ctrl+Enter commits from the box."}</p>
      </section>
      <section>
        <h2>{"Stage, unstage or discard single hunks and lines"}</h2>
        <p>{"Select the lines button on a file row (Choose lines of the file) to open its changes under Not staged and Staged. Each hunk has Stage hunk and Discard hunk, or Unstage hunk when it is staged. Tick single lines to stage, unstage or discard only those: a bar shows how many lines are selected, with Stage lines, Discard lines or Unstage lines, and Clear."}</p>
        <p>{"Noyce builds every patch from Git's own diff on the desktop and applies it with git apply, so the result is exactly what Git would do. If the file changed since you opened it, nothing is applied: Noyce says the view is out of date and shows the current lines so you can choose again."}</p>
        <ul>
          <li>{"New files can be staged line by line. Deleted files can be staged partly, which keeps the file with fewer lines, or wholly, which stages the deletion."}</li>
          <li>{"Binary files, and changes that only alter the file mode, are whole-file only: use Stage or Unstage on the file row."}</li>
          <li>{"Line endings (CRLF) and a missing newline at the end of the file are kept as they are."}</li>
        </ul>
        <p>{"Discard is destructive, so it always asks first and says what is lost. Discard hunk and Discard lines put those lines back to the staged version, or to the last commit if nothing is staged; staged work is left alone. The trash button on a file row (Discard changes to the file) throws away every change to the file, staged and not staged, and undoes a rename. For a new file that was never committed it says Delete file, because discarding deletes it. Press Escape to cancel."}</p>
      </section>
      <section>
        <h2>{"Write the commit message with the agent"}</h2>
        <p>{"Write message asks the chat's agent to write a commit message from the staged changes, or from all changes when nothing is staged. The agent runs once in the background in its one-shot mode, from an empty folder in Noyce's data folder. It does not start a chat, is told not to run tools, and stops after 45 seconds. Secrets such as tokens and keys are removed from the diff before it is sent, and large diffs are cut short. A tag under the box names the agent that wrote it. Read the message before you commit."}</p>
        <ul>
          <li>{"Claude Code uses claude -p with no saved session. Codex uses codex exec in a read-only sandbox with no saved session. Antigravity uses agy -p in its sandbox. OpenCode uses opencode run."}</li>
          <li>{"Antigravity and OpenCode save every run. Noyce leaves those runs out of your chat list, and deletes the Antigravity conversation afterwards."}</li>
          <li>{"When the chat's agent cannot write it, the next installed agent in your Fallback order (Settings, When a limit runs out) writes it instead, and the line under the box says so, for example Written by Codex because Aider has no one-shot mode. This happens for custom CLI and plugin agents, which have no one-shot mode, and when the chat's agent is out of quota, not installed, fails or is too slow."}</li>
          <li>{"Only when no installed agent can write it does Noyce fill in a template, tagged Template, with the reasons."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Amend the last commit"}</h2>
        <p>{"Tick Amend last commit under the commit box to fold the staged changes, or all changes, into the last commit. Leave the message empty to keep the old one. With nothing to commit, Edit the last commit message does the same for the message alone. If the last commit is already on a remote branch, Noyce asks first: amending rewrites a commit other people may have, and you will need to force push."}</p>
      </section>
      <section>
        <h2>{"When a commit hook fails"}</h2>
        <p>{"If a pre-commit, prepare-commit-msg or commit-msg hook stops the commit, nothing is committed and the pane shows which hook failed and its full output. Fix with agent sends the output to the chat's agent with instructions to fix the problems without skipping the hook; commit again when it is done. Dismiss hides the output. Chats that run outside Noyce cannot receive messages from it, so the pane says to fix the problems yourself or paste the output into the agent's own window."}</p>
      </section>
      <section>
        <h2>{"Merge, rebase or cherry-pick conflicts"}</h2>
        <p>{"When a pull, merge, rebase, cherry-pick or revert stops on conflicts, Noyce keeps it stopped and shows a panel at the top of the pane: what stopped, the conflicted files, and three actions."}</p>
        <ul>
          <li>{"Resolve with agent sends the files and their conflict regions to the chat's agent, asking it to keep what both sides meant, remove every marker, and not continue or abort on its own. It works with every agent Noyce runs."}</li>
          <li>{"Continue stages the resolved files and finishes the step. It refuses while any file still has conflict markers and names the file. A rebase with more commits may stop again; the panel then shows the next conflicts."}</li>
          <li>{"Abort asks first, then puts the branch back as it was before the operation started."}</li>
        </ul>
        <p>{"Pull and Force push are turned off while an operation is stopped."}</p>
      </section>
      <section>
        <h2>{"Stashes"}</h2>
        <p>{"Stashes lists each stash with Apply, Pop and Drop. A Noyce badge marks stashes Noyce made when you chose Stash and switch. Drop asks first, because it deletes the stash for good."}</p>
      </section>
      <section>
        <h2>{"Recent commits"}</h2>
        <p>{"Recent commits shows the last 20 commits. Select one to open its diff, with the number of added and removed lines in the header."}</p>
      </section>
      <section>
        <h2>{"Remote and pull request"}</h2>
        <p>{"Pull fetches the branch the current branch tracks and brings its commits in. It rebases or merges as your Git config says (branch.<name>.rebase, then pull.rebase); when neither is set it merges, and the result says so. Noyce then lists the commits that came in, or says the branch was already up to date. If the pull stops on conflicts, the conflict panel opens."}</p>
        <p>{"Push sends the branch to origin. It is turned off with a reason when there is no branch (Check out a branch to push.) or no origin remote (Add an origin remote to push.). Pull request... opens the pull request form; the pull request guide covers it."}</p>
        <p>{"Force push... is a separate action for after an amend or rebase. Noyce fetches first, then shows which commits on the remote branch will be replaced and asks before it pushes. It pushes with --force-with-lease against the remote tip it just showed you, so if anyone pushes in between, Git refuses and nothing is overwritten. Noyce then says to pull or look at the new commits first."}</p>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"Could not load branches. Your files are unchanged. Check that this workspace is a Git repository and the desktop is online, then press Retry."}</li>
          <li>{"Could not load stashes or Could not load recent commits: select Refresh Git to try again. Existing stashes are not affected."}</li>
          <li>{"Git actions stop after 60 seconds, and Pull after two and a half minutes. If one times out, check the remote and try again."}</li>
          <li>{"This view is out of date: the file changed after you opened its lines. Nothing was applied; choose the lines again in the refreshed view."}</li>
          <li>{"The remote branch moved since Noyce checked it: someone pushed after the force push preview. Nothing was overwritten. Pull or look at their commits, then try again."}</li>
        </ul>
      </section>
      <section>
        <h2>{"When the grid is full"}</h2>
        <p>{"The workspace holds up to nine panes. If nine are open when you open Git, Noyce asks Replace which pane? Pick a pane to close and Git opens in its place, or press Escape to cancel. Terminals and chats you close keep running."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/pull-requests">Pull requests</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/editor-and-diff">Editor and diff review</a> · <a href="/docs/workspace-layout">Workspace layout</a></p>
      </section>
    </DocPage>
  );
}
