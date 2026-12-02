import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/workspace-ide",
  "Workspace IDE, Editor, Worktrees & Diff Review | Gnomcode",
  "Use Gnomcode's 9x9 bento workspace grid, Monaco editor, Quick Open, isolated Git worktrees, inline and side-by-side diff review, PR toolbar, terminal continuity, and provider profiles."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/workspace-ide"
      title="Workspace IDE, Editor, Worktrees & Diff Review"
      answer="Gnomcode combines multi-agent chat with a full local workspace: a dockable 9x9 bento grid, Monaco code editor with local diagnostics, Quick Open and command palette, isolated Git worktrees, inline and side-by-side diff review with line comments, Git and PR actions, terminal continuity, generic CLI discovery, and per-provider account profiles."
    >
      <section>
        <h2>9x9 Bento Workspace Grid &amp; Docking</h2>
        <p>Dock independent Overview, file editor, diff, workspace shell, hosted agent terminal, and browser preview panes in a logical grid of up to nine rows and nine columns. Terminal tabs can be dragged out into separate blocks without restarting their processes. Column ratios and row heights resize independently. Collapse the sidebar explicitly and save named workspace presets that persist across reloads.</p>
      </section>
      <section>
        <h2>Monaco Editor, Quick Open &amp; Sources</h2>
        <p>Open any workspace file directly from the file tree, an inline reply link, or Quick Open (Ctrl+P / Cmd+P) and the command palette (Ctrl+K / Cmd+K). Edit in Monaco with revision conflict detection, external-change reload, and local diagnostics. Attach images, Markdown, PDFs, and code files with isolated previews before sending.</p>
      </section>
      <section>
        <h2>Isolated Git Worktrees &amp; Diff Review</h2>
        <p>Toggle worktree isolation when launching a chat so parallel agents never edit the same checkout. Archive, recover, merge, or discard worktrees from Overview. Inspect Changes in inline or side-by-side diff view, leave anchored line comments, detect stale hunks after edits, and send structured review feedback back to the agent.</p>
      </section>
      <section>
        <h2>Git &amp; PR Toolbar, Terminal Continuity &amp; Profiles</h2>
        <p>Commit, switch branches with dirty-tree guards, push, and open draft PRs with structured CI and review status directly from the session toolbar. Reattach dropped terminal streams with scrollback restore and idempotent input deduplication. Discover generic CLIs such as OpenCode alongside Claude Code, Codex, and Antigravity, and manage separate provider account profiles without mixing CLI homes.</p>
      </section>
    </DocPage>
  );
}
