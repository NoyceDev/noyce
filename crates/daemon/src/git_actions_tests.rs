//! Real-repository tests for partial staging, discard, pull, amend, force push, conflicts
//! and commit hook failures.

use super::*;

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Runs git and ignores failure (for commands expected to stop on conflicts).
fn sh_any(dir: &Path, args: &[&str]) {
    let _ = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
}

fn configure(dir: &Path) {
    sh(dir, &["config", "user.email", "t@example.com"]);
    sh(dir, &["config", "user.name", "Test"]);
    sh(dir, &["config", "commit.gpgsign", "false"]);
    sh(dir, &["config", "core.autocrlf", "false"]);
    sh(dir, &["config", "core.hooksPath", ".git/hooks"]);
}

fn numbered(count: usize) -> String {
    (1..=count).map(|n| format!("line {n}\n")).collect()
}

/// A repository with `file.txt` holding twenty numbered lines.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("repo");
    sh(dir.path(), &["init", "-q", "-b", "main"]);
    configure(dir.path());
    std::fs::write(dir.path().join("file.txt"), numbered(20)).expect("file");
    sh(dir.path(), &["add", "-A"]);
    sh(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).expect("write");
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).expect("read")
}

fn index(dir: &Path, name: &str) -> String {
    let out = std::process::Command::new("git")
        .args(["show", &format!(":{name}")])
        .current_dir(dir)
        .output()
        .expect("git show");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn replace_lines(text: &str, edits: &[(usize, &str)]) -> String {
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            edits
                .iter()
                .find(|(n, _)| *n == i + 1)
                .map_or_else(|| format!("{line}\n"), |(_, new)| (*new).to_owned())
        })
        .collect()
}

fn changed_indices(hunk: &Hunk, kind: LineKind, texts: &[&str]) -> Vec<usize> {
    hunk.lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind == kind && texts.contains(&l.text.as_str()))
        .map(|(i, _)| i)
        .collect()
}

#[tokio::test]
async fn stage_and_unstage_one_hunk_of_two() {
    let dir = repo();
    let path = dir.path();
    write(
        path,
        "file.txt",
        &replace_lines(&numbered(20), &[(2, "two\n"), (18, "eighteen\n")]),
    );
    let diffs = file_diffs(path, "file.txt").await.expect("diffs");
    let unstaged = diffs.unstaged.expect("unstaged");
    assert_eq!(unstaged.hunks.len(), 2, "{unstaged:?}");
    assert!(diffs.staged.is_none());

    let message = apply_selection(
        path,
        "file.txt",
        Target::Stage,
        &unstaged.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect("stage hunk");
    assert_eq!(message, "Staged 1 hunk of file.txt.");
    let cached = sh(path, &["diff", "--cached"]);
    assert!(
        cached.contains("+two") && !cached.contains("+eighteen"),
        "{cached}"
    );
    let rest = sh(path, &["diff"]);
    assert!(
        rest.contains("+eighteen") && !rest.contains("+two"),
        "{rest}"
    );

    let staged = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .staged
        .expect("staged");
    apply_selection(
        path,
        "file.txt",
        Target::Unstage,
        &staged.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect("unstage hunk");
    assert!(sh(path, &["diff", "--cached"]).is_empty());
    assert_eq!(
        read(path, "file.txt"),
        replace_lines(&numbered(20), &[(2, "two\n"), (18, "eighteen\n")])
    );
}

#[tokio::test]
async fn stage_and_unstage_single_lines() {
    let dir = repo();
    let path = dir.path();
    let original = numbered(20);
    let edited = replace_lines(&original, &[(5, "X\nY\nZ\n"), (6, "")]);
    write(path, "file.txt", &edited);
    let diff = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    let hunk = &diff.hunks[0];
    let mut lines = changed_indices(hunk, LineKind::Del, &["line 5"]);
    lines.extend(changed_indices(hunk, LineKind::Add, &["Y"]));
    let message = apply_selection(
        path,
        "file.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(lines),
        }],
    )
    .await
    .expect("stage lines");
    assert_eq!(message, "Staged 2 lines of file.txt.");
    // Line 5 is replaced by Y; line 6, X and Z stay unstaged.
    assert_eq!(
        index(path, "file.txt"),
        replace_lines(&original, &[(5, "line 6\nY\n"), (6, "")])
    );
    assert_eq!(read(path, "file.txt"), edited);

    let staged = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .staged
        .expect("staged");
    let y = changed_indices(&staged.hunks[0], LineKind::Add, &["Y"]);
    apply_selection(
        path,
        "file.txt",
        Target::Unstage,
        &staged.revision,
        &[Pick {
            hunk: 0,
            lines: Some(y),
        }],
    )
    .await
    .expect("unstage line");
    assert_eq!(
        index(path, "file.txt"),
        replace_lines(&original, &[(5, "")])
    );
    assert_eq!(read(path, "file.txt"), edited);
}

#[tokio::test]
async fn discard_lines_and_hunks_leaves_staged_work_alone() {
    let dir = repo();
    let path = dir.path();
    // Staged: line 1. Unstaged: lines 10 and 19.
    write(
        path,
        "file.txt",
        &replace_lines(&numbered(20), &[(1, "ONE\n")]),
    );
    sh(path, &["add", "file.txt"]);
    write(
        path,
        "file.txt",
        &replace_lines(
            &numbered(20),
            &[(1, "ONE\n"), (10, "ten\nextra\n"), (19, "nineteen\n")],
        ),
    );
    let diff = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    assert_eq!(diff.hunks.len(), 2);
    let extra = changed_indices(&diff.hunks[0], LineKind::Add, &["extra"]);
    let message = apply_selection(
        path,
        "file.txt",
        Target::Discard,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(extra),
        }],
    )
    .await
    .expect("discard line");
    assert_eq!(message, "Discarded 1 line of file.txt.");
    assert_eq!(
        read(path, "file.txt"),
        replace_lines(
            &numbered(20),
            &[(1, "ONE\n"), (10, "ten\n"), (19, "nineteen\n")]
        )
    );
    let diff = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    apply_selection(
        path,
        "file.txt",
        Target::Discard,
        &diff.revision,
        &[Pick {
            hunk: 1,
            lines: None,
        }],
    )
    .await
    .expect("discard hunk");
    assert_eq!(
        read(path, "file.txt"),
        replace_lines(&numbered(20), &[(1, "ONE\n"), (10, "ten\n")])
    );
    // The staged change was never touched.
    assert_eq!(
        index(path, "file.txt"),
        replace_lines(&numbered(20), &[(1, "ONE\n")])
    );
}

#[tokio::test]
async fn new_files_stage_unstage_and_discard_by_line() {
    let dir = repo();
    let path = dir.path();
    write(path, "new.txt", "alpha\nbeta\ngamma\n");
    let diffs = file_diffs(path, "new.txt").await.expect("diffs");
    assert!(diffs.untracked);
    let diff = diffs.unstaged.expect("unstaged");
    assert_eq!(diff.kind, "new");
    let picked = changed_indices(&diff.hunks[0], LineKind::Add, &["alpha", "gamma"]);
    apply_selection(
        path,
        "new.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(picked),
        }],
    )
    .await
    .expect("stage new lines");
    assert_eq!(index(path, "new.txt"), "alpha\ngamma\n");
    assert_eq!(read(path, "new.txt"), "alpha\nbeta\ngamma\n");

    // Unstage one line of the staged new file: it stays in the index with the rest.
    let staged = file_diffs(path, "new.txt")
        .await
        .expect("diffs")
        .staged
        .expect("staged");
    assert_eq!(staged.kind, "new");
    let gamma = changed_indices(&staged.hunks[0], LineKind::Add, &["gamma"]);
    apply_selection(
        path,
        "new.txt",
        Target::Unstage,
        &staged.revision,
        &[Pick {
            hunk: 0,
            lines: Some(gamma),
        }],
    )
    .await
    .expect("unstage new line");
    assert_eq!(index(path, "new.txt"), "alpha\n");

    // Discard one line of an untracked file.
    write(path, "scratch.txt", "keep\ndrop\n");
    let diff = file_diffs(path, "scratch.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    let drop = changed_indices(&diff.hunks[0], LineKind::Add, &["drop"]);
    apply_selection(
        path,
        "scratch.txt",
        Target::Discard,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(drop),
        }],
    )
    .await
    .expect("discard untracked line");
    assert_eq!(read(path, "scratch.txt"), "keep\n");
}

#[tokio::test]
async fn deleted_files_stage_partly_as_an_edit_and_wholly_as_a_deletion() {
    let dir = repo();
    let path = dir.path();
    write(path, "gone.txt", "a\nb\nc\n");
    sh(path, &["add", "gone.txt"]);
    sh(path, &["commit", "-q", "-m", "gone"]);
    std::fs::remove_file(path.join("gone.txt")).expect("delete");
    let diff = file_diffs(path, "gone.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    assert_eq!(diff.kind, "deleted");
    let b = changed_indices(&diff.hunks[0], LineKind::Del, &["b"]);
    apply_selection(
        path,
        "gone.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(b),
        }],
    )
    .await
    .expect("stage one removed line");
    assert_eq!(index(path, "gone.txt"), "a\nc\n");

    let diff = file_diffs(path, "gone.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    apply_selection(
        path,
        "gone.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect("stage the deletion");
    assert!(sh(path, &["ls-files", "gone.txt"]).is_empty());
}

#[tokio::test]
async fn crlf_and_missing_final_newline_survive_line_staging() {
    let dir = repo();
    let path = dir.path();
    write(path, "win.txt", "a\r\nb\r\nc\r\n");
    write(path, "tail.txt", "one\ntwo");
    sh(path, &["add", "-A"]);
    sh(path, &["commit", "-q", "-m", "endings"]);
    write(path, "win.txt", "a\r\nB\r\nc\r\nd\r\n");
    write(path, "tail.txt", "one\nTWO");

    let diff = file_diffs(path, "win.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    let picks = {
        let mut lines = changed_indices(&diff.hunks[0], LineKind::Del, &["b\r"]);
        lines.extend(changed_indices(&diff.hunks[0], LineKind::Add, &["B\r"]));
        lines
    };
    assert_eq!(picks.len(), 2, "{:?}", diff.hunks[0]);
    apply_selection(
        path,
        "win.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: Some(picks),
        }],
    )
    .await
    .expect("stage crlf lines");
    assert_eq!(index(path, "win.txt"), "a\r\nB\r\nc\r\n");

    let diff = file_diffs(path, "tail.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    assert!(diff.hunks[0].lines.iter().any(|l| l.no_newline));
    apply_selection(
        path,
        "tail.txt",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect("stage tail");
    assert_eq!(index(path, "tail.txt"), "one\nTWO");
}

#[tokio::test]
async fn binary_files_are_whole_file_only_and_stale_views_change_nothing() {
    let dir = repo();
    let path = dir.path();
    std::fs::write(path.join("logo.bin"), [0u8, 1, 2, 3, 0, 9]).expect("bin");
    sh(path, &["add", "logo.bin"]);
    sh(path, &["commit", "-q", "-m", "bin"]);
    std::fs::write(path.join("logo.bin"), [0u8, 7, 7, 7, 0, 9]).expect("bin2");
    let diff = file_diffs(path, "logo.bin")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    assert_eq!(diff.kind, "binary");
    assert!(diff.whole_file_only.is_some());
    let error = apply_selection(
        path,
        "logo.bin",
        Target::Stage,
        &diff.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect_err("binary");
    assert_eq!(error.code, "selection");

    write(
        path,
        "file.txt",
        &replace_lines(&numbered(20), &[(3, "three\n")]),
    );
    let seen = file_diffs(path, "file.txt")
        .await
        .expect("diffs")
        .unstaged
        .expect("unstaged");
    write(
        path,
        "file.txt",
        &replace_lines(&numbered(20), &[(3, "THREE\n")]),
    );
    let error = apply_selection(
        path,
        "file.txt",
        Target::Stage,
        &seen.revision,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
    )
    .await
    .expect_err("stale");
    assert_eq!(error.code, "stale");
    assert!(sh(path, &["diff", "--cached"]).is_empty());

    let error = file_diffs(path, "../outside.txt")
        .await
        .expect_err("outside");
    assert_eq!(error.code, "invalid_path");
}

#[tokio::test]
async fn discard_file_returns_tracked_files_to_head_and_deletes_new_ones() {
    let dir = repo();
    let path = dir.path();
    write(path, "file.txt", "staged\n");
    sh(path, &["add", "file.txt"]);
    write(path, "file.txt", "staged and more\n");
    let message = discard_file(path, "file.txt", None).await.expect("discard");
    assert_eq!(message, "Discarded all changes to file.txt.");
    assert_eq!(read(path, "file.txt"), numbered(20));
    assert!(sh(path, &["status", "--porcelain"]).is_empty());

    write(path, "loose.txt", "never committed\n");
    let message = discard_file(path, "loose.txt", None)
        .await
        .expect("delete new");
    assert!(message.starts_with("Deleted loose.txt"), "{message}");
    assert!(!path.join("loose.txt").exists());

    write(path, "added.txt", "staged new\n");
    sh(path, &["add", "added.txt"]);
    discard_file(path, "added.txt", None)
        .await
        .expect("delete staged new");
    assert!(!path.join("added.txt").exists());
    assert!(sh(path, &["status", "--porcelain"]).is_empty());

    sh(path, &["mv", "file.txt", "renamed.txt"]);
    discard_file(path, "renamed.txt", Some("file.txt"))
        .await
        .expect("undo rename");
    assert_eq!(read(path, "file.txt"), numbered(20));
    assert!(!path.join("renamed.txt").exists());
    assert!(sh(path, &["status", "--porcelain"]).is_empty());
}

/// A bare remote with two clones, `a` and `b`, both on `main` tracking `origin/main`.
struct Remote {
    _bare: tempfile::TempDir,
    a: tempfile::TempDir,
    b: tempfile::TempDir,
}

fn remote() -> Remote {
    let bare = tempfile::tempdir().expect("bare");
    sh(bare.path(), &["init", "-q", "--bare", "-b", "main"]);
    let seed = repo();
    let url = bare.path().to_string_lossy().into_owned();
    sh(seed.path(), &["remote", "add", "origin", &url]);
    sh(seed.path(), &["push", "-q", "-u", "origin", "main"]);
    let clone = || {
        let dir = tempfile::tempdir().expect("clone");
        // Set before checkout: Windows runners default to core.autocrlf=true, which
        // would check files out with CRLF and leave them looking modified.
        sh(
            dir.path(),
            &["clone", "-q", "-c", "core.autocrlf=false", &url, "."],
        );
        configure(dir.path());
        dir
    };
    Remote {
        a: clone(),
        b: clone(),
        _bare: bare,
    }
}

fn commit_file(dir: &Path, name: &str, text: &str, message: &str) {
    write(dir, name, text);
    sh(dir, &["add", name]);
    sh(dir, &["commit", "-q", "-m", message]);
}

#[tokio::test]
async fn pull_fast_forwards_and_lists_what_came_in() {
    let r = remote();
    commit_file(r.b.path(), "b.txt", "from b\n", "Add b");
    sh(r.b.path(), &["push", "-q"]);
    let pulled = pull(r.a.path()).await.expect("pull");
    assert_eq!(pulled.mode, "fast-forward");
    assert_eq!(pulled.incoming_count, 1);
    assert_eq!(pulled.incoming[0].subject, "Add b");
    assert!(
        pulled
            .message
            .starts_with("Pulled 1 commit from origin/main"),
        "{}",
        pulled.message
    );
    assert!(pulled.stat.contains("1 file changed"), "{}", pulled.stat);
    let again = pull(r.a.path()).await.expect("pull again");
    assert_eq!(again.mode, "up-to-date");
}

#[tokio::test]
async fn pull_follows_the_rebase_or_merge_setting() {
    let r = remote();
    commit_file(r.b.path(), "b.txt", "from b\n", "Add b");
    sh(r.b.path(), &["push", "-q"]);
    commit_file(r.a.path(), "a.txt", "from a\n", "Add a");
    sh(r.a.path(), &["config", "pull.rebase", "true"]);
    let pulled = pull(r.a.path()).await.expect("rebase pull");
    assert_eq!(pulled.mode, "rebase");
    assert_eq!(sh(r.a.path(), &["log", "-1", "--format=%s"]), "Add a");
    assert_eq!(
        sh(r.a.path(), &["rev-list", "--merges", "--count", "HEAD"]),
        "0"
    );

    commit_file(r.b.path(), "b2.txt", "again\n", "Add b2");
    sh(r.b.path(), &["push", "-q"]);
    sh(r.a.path(), &["config", "pull.rebase", "false"]);
    let pulled = pull(r.a.path()).await.expect("merge pull");
    assert_eq!(pulled.mode, "merge");
    assert_eq!(
        sh(r.a.path(), &["rev-list", "--merges", "--count", "HEAD"]),
        "1"
    );
}

#[tokio::test]
async fn pull_conflicts_stop_and_can_be_aborted_or_continued() {
    let r = remote();
    commit_file(r.b.path(), "file.txt", "b wins\n", "B edit");
    sh(r.b.path(), &["push", "-q"]);
    commit_file(r.a.path(), "file.txt", "a wins\n", "A edit");
    sh(r.a.path(), &["config", "pull.rebase", "false"]);
    let before = sh(r.a.path(), &["rev-parse", "HEAD"]);
    let error = pull(r.a.path()).await.expect_err("conflict");
    assert_eq!(error.code, "conflicts", "{}", error.message);
    assert_eq!(error.extra["conflict"]["operation"], "merge");
    assert_eq!(error.extra["conflict"]["conflicted"][0], "file.txt");
    let excerpts = conflict_excerpts(r.a.path()).await.expect("excerpts");
    assert_eq!(excerpts[0].regions, 1);
    assert!(
        excerpts[0].excerpt.contains("<<<<<<<"),
        "{}",
        excerpts[0].excerpt
    );

    abort_operation(r.a.path()).await.expect("abort");
    assert_eq!(sh(r.a.path(), &["rev-parse", "HEAD"]), before);
    assert_eq!(repo_state(r.a.path()).await.expect("state").operation, None);

    // Now with rebase: stop, resolve, continue.
    sh(r.a.path(), &["config", "pull.rebase", "true"]);
    let error = pull(r.a.path()).await.expect_err("conflict");
    assert_eq!(error.extra["conflict"]["operation"], "rebase");
    write(r.a.path(), "file.txt", "both\n");
    let message = continue_operation(r.a.path()).await.expect("continue");
    assert!(message.starts_with("Rebase finished"), "{message}");
    assert_eq!(read(r.a.path(), "file.txt"), "both\n");
    assert_eq!(sh(r.a.path(), &["log", "-1", "--format=%s"]), "A edit");
    assert_eq!(
        sh(r.a.path(), &["log", "-2", "--format=%s"]),
        "A edit\nB edit"
    );
}

#[tokio::test]
async fn cherry_pick_conflicts_report_state_and_abort() {
    let dir = repo();
    let path = dir.path();
    sh(path, &["checkout", "-q", "-b", "side"]);
    commit_file(path, "file.txt", "side\n", "Side edit");
    let pick = sh(path, &["rev-parse", "HEAD"]);
    sh(path, &["checkout", "-q", "main"]);
    commit_file(path, "file.txt", "main\n", "Main edit");
    sh_any(path, &["cherry-pick", &pick]);
    let state = repo_state(path).await.expect("state");
    assert_eq!(state.operation, Some("cherry-pick"));
    assert_eq!(state.conflicted, vec!["file.txt".to_owned()]);
    abort_operation(path).await.expect("abort");
    assert_eq!(repo_state(path).await.expect("state").operation, None);
    assert_eq!(read(path, "file.txt"), "main\n");

    sh_any(path, &["cherry-pick", &pick]);
    write(path, "file.txt", "main and side\n");
    continue_operation(path).await.expect("continue");
    assert_eq!(sh(path, &["log", "-1", "--format=%s"]), "Side edit");
}

#[tokio::test]
async fn amend_rewrites_unpushed_commits_and_asks_first_for_pushed_ones() {
    let r = remote();
    let path = r.a.path();
    commit_file(path, "a.txt", "one\n", "First try");
    write(path, "a.txt", "one and a fix\n");
    let message = amend(path, Some("Add a"), false, false)
        .await
        .expect("amend");
    assert!(message.starts_with("Amended the last commit"), "{message}");
    assert_eq!(sh(path, &["log", "-1", "--format=%s"]), "Add a");
    assert_eq!(sh(path, &["show", "HEAD:a.txt"]), "one and a fix");
    assert_eq!(sh(path, &["rev-list", "--count", "origin/main..HEAD"]), "1");

    sh(path, &["push", "-q"]);
    let refused = amend(path, Some("Add a file"), false, false)
        .await
        .expect_err("pushed");
    assert_eq!(refused.code, "amend_pushed");
    assert!(
        refused.message.contains("origin/main"),
        "{}",
        refused.message
    );
    assert_eq!(sh(path, &["log", "-1", "--format=%s"]), "Add a");
    let message = amend(path, Some("Add a file"), true, true)
        .await
        .expect("amend pushed");
    assert!(message.contains("Force push"), "{message}");
    assert_eq!(sh(path, &["log", "-1", "--format=%s"]), "Add a file");
}

#[tokio::test]
async fn force_push_with_lease_refuses_when_the_remote_moved() {
    let r = remote();
    let (a, b) = (r.a.path(), r.b.path());
    commit_file(a, "a.txt", "one\n", "Add a");
    sh(a, &["push", "-q"]);
    sh(b, &["pull", "-q", "--no-rebase"]);
    amend(a, Some("Add a, amended"), true, true)
        .await
        .expect("amend");
    let preview = force_push_preview(a).await.expect("preview");
    assert_eq!(preview.replaced_count, 1);
    assert_eq!(preview.replaced[0].subject, "Add a");
    assert_eq!(preview.adding_count, 1);

    // Someone else pushes after the preview: the lease must refuse.
    commit_file(b, "b.txt", "two\n", "Add b");
    sh(b, &["push", "-q"]);
    let remote_tip = sh(b, &["rev-parse", "HEAD"]);
    let error = force_push(a, &preview.expected).await.expect_err("lease");
    assert_eq!(error.code, "lease_refused", "{}", error.message);
    assert_eq!(
        sh(b, &["ls-remote", "origin", "refs/heads/main"])
            .split_whitespace()
            .next(),
        Some(remote_tip.as_str())
    );

    // A fresh look shows the new commit; agreeing to it lets the push through.
    let preview = force_push_preview(a).await.expect("preview again");
    assert_eq!(preview.replaced_count, 2);
    let message = force_push(a, &preview.expected).await.expect("force push");
    assert!(message.starts_with("Force pushed main"), "{message}");
    let local = sh(a, &["rev-parse", "HEAD"]);
    assert_eq!(
        sh(b, &["ls-remote", "origin", "refs/heads/main"])
            .split_whitespace()
            .next(),
        Some(local.as_str())
    );

    let error = force_push(a, "not-a-sha").await.expect_err("bad sha");
    assert_eq!(error.code, "invalid_expected");
}

#[cfg(unix)]
fn failing_hook(dir: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let hooks = dir.join(".git/hooks");
    std::fs::create_dir_all(&hooks).expect("hooks");
    let hook = hooks.join(name);
    std::fs::write(
        &hook,
        "#!/bin/sh\necho 'lint: src/bad.rs:3 has a tab' >&2\necho 'run make fmt' \nexit 1\n",
    )
    .expect("hook");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

#[cfg(unix)]
#[tokio::test]
async fn a_failing_pre_commit_hook_is_reported_with_its_output() {
    let dir = repo();
    let path = dir.path();
    failing_hook(path, "pre-commit");
    write(path, "file.txt", "changed\n");
    let before = sh(path, &["rev-parse", "HEAD"]);
    let error = wt::git_commit_options(path, "Change file", false, false)
        .await
        .expect_err("hook");
    let WorktreeError::HookFailed { hook, output } = &error else {
        unreachable!("expected a hook failure, got {error}");
    };
    assert_eq!(hook, "pre-commit");
    assert!(output.contains("src/bad.rs:3 has a tab"), "{output}");
    assert!(output.contains("run make fmt"), "{output}");
    let reply = error_from_worktree(&error).reply();
    assert_eq!(reply["code"], "hook_failed");
    assert!(reply["output"].as_str().unwrap_or("").contains("has a tab"));
    assert_eq!(sh(path, &["rev-parse", "HEAD"]), before);

    let amended = amend(path, Some("Amend"), false, false)
        .await
        .expect_err("hook on amend");
    assert_eq!(amended.code, "hook_failed");
    assert_eq!(sh(path, &["rev-parse", "HEAD"]), before);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failing_commit_msg_hook_is_named() {
    let dir = repo();
    let path = dir.path();
    failing_hook(path, "commit-msg");
    write(path, "file.txt", "changed\n");
    let error = wt::git_commit_options(path, "bad message", false, false)
        .await
        .expect_err("hook");
    assert!(
        matches!(&error, WorktreeError::HookFailed { hook, .. } if hook == "commit-msg"),
        "{error}"
    );
}

#[test]
fn partial_patches_keep_counts_and_headers_right() {
    let raw = "diff --git a/n.txt b/n.txt\nnew file mode 100644\nindex 0000000..1111111\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,3 @@\n+a\n+b\n+c\n";
    let file = parse_file_diff("n.txt", raw).expect("parsed");
    assert_eq!(file.kind, "new");
    let forward = build_patch(
        &file,
        &[Pick {
            hunk: 0,
            lines: Some(vec![1]),
        }],
        Direction::Forward,
    )
    .expect("forward");
    assert_eq!(
        forward,
        "diff --git a/n.txt b/n.txt\nnew file mode 100644\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,1 @@\n+b\n"
    );
    let reverse = build_patch(
        &file,
        &[Pick {
            hunk: 0,
            lines: Some(vec![1]),
        }],
        Direction::Reverse,
    )
    .expect("reverse");
    assert_eq!(
        reverse,
        "diff --git a/n.txt b/n.txt\n--- a/n.txt\n+++ b/n.txt\n@@ -1,2 +1,3 @@\n a\n+b\n c\n"
    );
    let whole = build_patch(
        &file,
        &[Pick {
            hunk: 0,
            lines: None,
        }],
        Direction::Forward,
    )
    .expect("whole");
    assert_eq!(whole, raw);
    let none = build_patch(&file, &[], Direction::Forward).expect_err("nothing");
    assert!(none.contains("at least one"), "{none}");
}
