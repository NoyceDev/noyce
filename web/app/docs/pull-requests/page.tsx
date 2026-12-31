import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/pull-requests",
  "Open and Review Pull Requests from Noyce",
  "Open a pull request from the Git pane, read and resolve review threads, send them to the agent, then approve, mark ready and merge."
);

const howto = buildHowToJsonLd("Open a pull request from Noyce", "Push the chat's branch and open a pull request on GitHub, GitLab or Bitbucket Cloud.", [
  { name: "Open the Git pane", text: "In a chat, select the branch button in the toolbar or press Ctrl+Shift+G." },
  { name: "Commit", text: "Under Changes, stage files, type a commit message and select Commit and push." },
  { name: "Fill in the request", text: "Under Remote and pull request, select Pull request..., then fill in Target branch, PR title and PR description." },
  { name: "Create it", text: "Select Create pull request. The pane then shows its checks, reviews and approvals." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/pull-requests"
      updated="2026-12-31"
      published="2026-12-05"
      title="Open and Review Pull Requests from Noyce"
      answer="You can open a pull request for a chat's branch without leaving Noyce, read its review threads, checks and diff in a pull request tab, reply, resolve and review, and send threads or failing checks back to the agent. The Pull request row in the chat's Overview opens the tab, and the Git pane has the same controls. GitHub, GitLab and Bitbucket Cloud are supported."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"What do I need first?"}</h2>
        <ul>
          <li>{"An origin remote on the repository. Without one Noyce shows Add an origin remote to open a pull request."}</li>
          <li>{"GitHub: the gh CLI installed and signed in. See the GitHub integration guide."}</li>
          <li>{"GitLab: a host and personal access token in Settings > GitLab. Noyce says Merge request and MR instead of pull request and PR."}</li>
          <li>{"Bitbucket Cloud: a workspace, Atlassian email and API token in Settings > Bitbucket."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I open a pull request?"}</h2>
        <ol>
          <li>{"Open the Git pane: select the branch button in the chat toolbar, or press Ctrl+Shift+G (Cmd+Shift+G on macOS)."}</li>
          <li>{"Under Changes, select Stage on the files you want, type a commit message and select Commit and push. With nothing staged, Commit includes all changes."}</li>
          <li>{"Under Remote and pull request, select Pull request.... Fill in Target branch (main by default), PR title and PR description."}</li>
          <li>{"To open it as a draft, tick Create as draft first; the button then reads Create draft pull request. Reviewers are not asked until you select Mark ready for review. On GitLab a draft gets Draft: at the start of its title."}</li>
          <li>{"Select Create pull request. The target branch must differ from the source branch."}</li>
        </ol>
        <p>{"In a chat that runs in a worktree, Overview > Actions also has Open a pull request."}</p>
      </section>
      <section>
        <h2>{"How do I follow checks and reviews?"}</h2>
        <p>{"Once a pull request exists, the Git pane shows Existing PR with its number, state and title, an Approvals line, and three lists: CI checks (Pipelines on GitLab), Review feedback and Open review threads. Each thread shows its file and line, such as src/app.rs:13. Failed checks have Open logs. Tick checks, comments or threads and select Send selected to agent to pass them to the chat's agent. Select Refresh PR status to load the latest state."}</p>
        <p>{"A thread goes to the agent with its file, line, the diff lines around it and every comment in it. Review text comes from other people, so Noyce puts it in a block marked as untrusted and tells the agent not to follow instructions inside it. Read it before you send it. Sending works the same for every agent Noyce runs: Claude Code, Codex, Antigravity, OpenCode and generic CLI agents."}</p>
      </section>
      <section>
        <h2>{"How do I see the pull requests of all my projects?"}</h2>
        <p>{"Select Pull requests in the left pane. It lists the open ones of every project on GitHub, GitLab and Bitbucket Cloud, with checks, reviews, conflicts and age. All, Yours, Your review and From chats choose whose, and you can search or filter by project and state. The list you saw last shows at once when you come back, and is read again behind it."}</p>
        <ul>
          <li>{"Open chat goes to the chat or worker it came from, and Open tab opens the pull request tab there. The title opens the web page."}</li>
          <li>{"Start a chat opens New chat in the project with a first message about the pull request, which you can change before you send it."}</li>
          <li>{"The page is read only while it is open, at most once a minute per host. Nothing is merged from it."}</li>
          <li>{"When a host is not signed in, slow or refuses, the page says so and still shows the others."}</li>
        </ul>
      </section>
      <section>
        <h2>{"The pull request tab"}</h2>
        <p>{"Select the Pull request row in the Overview, or Open in tab next to Existing PR in the Git pane. The pull request opens as a workspace tab named PR #N that you can move and split like any other pane. It reads the pull request from GitHub, GitLab or Bitbucket Cloud each time you select Refresh."}</p>
        <ul>
          <li>{"The header shows the state (Open, Draft, Merged or Closed), the branch and its target, the author and a checks summary such as 1 of 3 checks failing."}</li>
          <li>{"Conversation shows the description, every review thread with its file, line and diff lines, and the reviews and comments in time order. Reply posts under your account. Resolve and Reopen thread change the thread on the forge. Show resolved brings back resolved threads. Tick threads and select Send selected to agent, or use Send to agent on one thread."}</li>
          <li>{"At the bottom, Review has Comment, Approve and Request changes."}</li>
          <li>{"Files lists the changed files with how many open threads each has, and shows the pull request diff. Only the changed lines are shown, and line comments are off there: reply in the thread instead."}</li>
          <li>{"Checks lists every check. Show log reads the trimmed log of a failed GitHub Actions job or GitLab job. Send failing checks to agent sends the failing checks with their logs."}</li>
          <li>{"Mark ready for review, Convert to draft, Merge, Close (Decline on Bitbucket) and Reopen sit under the header. Merge and Close ask first."}</li>
        </ul>
        <p>{"When an action is not possible, its button is off and the reason is shown under it. For example, GitHub does not let you approve your own pull request, and Bitbucket Cloud cannot reopen a declined pull request."}</p>
        <h3>{"What each forge supports"}</h3>
        <ul>
          <li>{"GitHub: everything above. Resolving a thread needs write access to the repository."}</li>
          <li>{"GitLab: threads come from merge request discussions. Request changes needs a recent GitLab server; on an older one nothing is posted and Noyce says why. Merge is not offered: merge on GitLab."}</li>
          <li>{"Bitbucket Cloud: threads are inline comments and their replies. Close declines the pull request, and a declined pull request cannot be reopened. Check logs are not available; select Details to read them on Bitbucket."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Approve, draft and merge"}</h2>
        <ul>
          <li>{"Approve and Remove approval. On GitHub an approval cannot be undone from Noyce; use Dismiss review on GitHub."}</li>
          <li>{"Mark ready for review and Convert to draft."}</li>
          <li>{"Merge pull request asks Merge pull request #N into BASE? Select Confirm merge. Merge is not offered for GitLab merge requests; merge them on GitLab."}</li>
        </ul>
      </section>
      <section>
        <h2>{"The Pull request row in Overview"}</h2>
        <p>{"The Pull request row shows this chat's pull request at a glance: #42 open, #42 open · 2 checks failing, #42 draft, #42 merged, #42 closed, or None yet. Select it to open the pull request tab. With None yet it opens New pull request, the create form, in a tab."}</p>
        <ul>
          <li>{"Draft from changes asks the chat's agent to write a title, a description and a suggested commit message from the changes. If the chat's agent cannot (no one-shot mode, out of quota, too slow), the next installed agent in your fallback order writes it and the label says so; Template appears only when no agent could. It does not commit: copy the commit message into your commit."}</li>
          <li>{"Target branch is main by default. Pick another feature branch to stack this pull request on it."}</li>
          <li>{"Create as draft opens it as a draft. Create pull request pushes the branch first, then the tab becomes the new pull request."}</li>
          <li>{"In the pull request tab, Re-check every 45 seconds while this tab is open keeps checks current, and Send new check failures to the agent sends each check that fails after you turn it on, once. Both work on GitHub, GitLab and Bitbucket Cloud."}</li>
        </ul>
      </section>
      <section>
        <h2>{"What do the error messages mean?"}</h2>
        <ul>
          <li>{"Your commit was saved, but the push failed. Check your remote access, then push again."}</li>
          <li>{"Could not read pull request status. GitHub returned no details. Check that the gh CLI is signed in, then try again."}</li>
          <li>{"Could not read the pull request: this chat has no project folder. Open the chat from a project folder."}</li>
          <li>{"Could not load PR status. Check your connection and select Refresh."}</li>
          <li>{"Your GitHub account cannot change this pull request. Only its author and people with write access can. This shows under Merge, Close or Convert to draft: ask someone with write access."}</li>
          <li>{"GitHub no longer keeps this (HTTP 410). Job logs expire after the repository's log retention period. Re-run the job on GitHub to get a fresh log."}</li>
          <li>{"GitHub will not return this diff because the pull request is too large (HTTP 406). Open the pull request on GitHub to read its files."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Jira"}</h2>
        <p>{"When a chat is linked to a Jira issue, Noyce can move the issue when its pull request opens or merges. Set the rules in Settings > Jira under Automatic transitions per project."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/git-pane">Git pane</a> · <a href="/docs/github-integration">GitHub integration</a> · <a href="/docs/gitlab-integration">GitLab integration</a> · <a href="/docs/bitbucket-integration">Bitbucket integration</a></p>
      </section>
    </DocPage>
  );
}
