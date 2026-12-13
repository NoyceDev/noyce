use super::*;
use crate::bots::{BotOrigin, BotTaskState, ConnectorKind};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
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

/// A project with one commit, cut into a run worktree on `automation/run-test`.
fn project() -> (tempfile::TempDir, wt::WorktreeRecord) {
    let dir = tempfile::tempdir().expect("dir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Noyce Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("README.md"), "hello\n").expect("write");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "start"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let path = dir.path().join("worktree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "automation/run-test",
            &path.to_string_lossy(),
        ],
    );
    let record = wt::WorktreeRecord {
        session_id: "run-test".into(),
        repo: repo.to_string_lossy().into_owned(),
        path: path.to_string_lossy().into_owned(),
        cwd: path.to_string_lossy().into_owned(),
        branch: "automation/run-test".into(),
        base_branch: "main".into(),
        base_commit: base,
        created_at: chrono::Utc::now().to_rfc3339(),
        owner_kind: None,
        archived: false,
    };
    (dir, record)
}

fn task(wants_pr: bool) -> BotTask {
    BotTask {
        id: "task".into(),
        event_id: "E1".into(),
        connector: ConnectorKind::Github,
        target: "octo/repo".into(),
        branch: String::new(),
        untrusted_summary: "fix the typo in the README and open a PR".into(),
        untrusted_text: String::new(),
        state: BotTaskState::Completed,
        spent_usd: 0.0,
        test_evidence: None,
        write_approved: false,
        last_error: None,
        session_id: None,
        run_id: None,
        origin: Some(BotOrigin {
            user_id: "alice".into(),
            user_name: "alice".into(),
            place: "octo/repo".into(),
            place_label: "octo/repo#7".into(),
            thread: "7".into(),
        }),
        notified: Vec::new(),
        reply_failures: 0,
        created_at: None,
        answer: None,
        bot_id: "github".into(),
        bot_name: "Fixer".into(),
        plan: Vec::new(),
        attempt: 0,
        fallback_notes: Vec::new(),
        status_ref: None,
        worktree: None,
        wants_pr,
        pr_url: None,
        pr_number: None,
        outcome: None,
        offline: false,
        continues: None,
        channel_only: false,
        profile_id: "default".into(),
        host_id: None,
    }
}

const NO_GH: &str = "noyce-no-such-gh-binary";

#[tokio::test]
async fn a_run_without_changes_opens_no_pull_request() {
    let (_dir, record) = project();
    let asked = publish(&record, &task(true), "Nothing to fix.", NO_GH).await;
    assert_eq!(
        asked.outcome.as_deref(),
        Some("No files changed, so no pull request was opened.")
    );
    assert_eq!(asked.pr_url, None);
    // A plain question that changed nothing adds nothing to the answer.
    assert_eq!(
        publish(&record, &task(false), "", NO_GH).await,
        Published::default()
    );
}

#[tokio::test]
async fn changed_files_are_listed_and_kept_when_no_pull_request_was_asked_for() {
    let (_dir, record) = project();
    let path = Path::new(&record.path);
    std::fs::write(path.join("README.md"), "hello, fixed\n").expect("edit");
    std::fs::write(path.join("notes.txt"), "new\n").expect("new");
    let published = publish(&record, &task(false), "Fixed it.", NO_GH).await;
    assert_eq!(
        published.outcome.as_deref(),
        Some(
            "Changed 2 files: README.md, notes.txt. The changes are on branch automation/run-test for the owner to review in Noyce."
        )
    );
    // Nothing was committed or pushed for the owner: the files are as the agent left them.
    assert_eq!(git(path, &["rev-list", "--count", "main..HEAD"]), "0");
    assert!(!git(path, &["status", "--porcelain"]).is_empty());
}

#[tokio::test]
async fn a_pull_request_pushes_only_the_run_branch_and_keeps_changes_when_it_fails() {
    let (dir, record) = project();
    let path = Path::new(&record.path);
    let remote = dir.path().join("remote.git");
    git(
        dir.path(),
        &["init", "-q", "--bare", &remote.to_string_lossy()],
    );
    git(
        Path::new(&record.repo),
        &["remote", "add", "origin", &remote.to_string_lossy()],
    );
    // The agent committed one change and left another uncommitted.
    std::fs::write(path.join("README.md"), "hello, fixed\n").expect("edit");
    git(path, &["commit", "-qam", "agent commit"]);
    std::fs::write(path.join("test.txt"), "a test\n").expect("new");

    let published = publish(&record, &task(true), "Fixed the typo.", NO_GH).await;
    let outcome = published.outcome.expect("outcome");
    assert!(
        outcome
            .starts_with("Changed 2 files: README.md, test.txt.\nCould not open a pull request: "),
        "{outcome}"
    );
    assert!(
        outcome.ends_with("The changes are kept on branch automation/run-test."),
        "{outcome}"
    );
    assert_eq!(published.pr_url, None);
    // Noyce committed what was left and pushed the run's branch, and nothing else.
    assert!(git(path, &["status", "--porcelain"]).is_empty());
    let pushed = git(&remote, &["branch", "--list", "--format=%(refname:short)"]);
    assert_eq!(pushed, "automation/run-test");
    assert_eq!(
        git(&remote, &["rev-parse", "automation/run-test"]),
        git(path, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git(Path::new(&record.repo), &["rev-parse", "main"]),
        record.base_commit,
        "main is untouched"
    );
}

#[tokio::test]
async fn a_worktree_moved_off_its_own_branch_is_never_pushed() {
    let (dir, record) = project();
    let path = Path::new(&record.path);
    let remote = dir.path().join("remote.git");
    git(
        dir.path(),
        &["init", "-q", "--bare", &remote.to_string_lossy()],
    );
    git(
        Path::new(&record.repo),
        &["remote", "add", "origin", &remote.to_string_lossy()],
    );
    git(path, &["checkout", "-q", "-b", "elsewhere"]);
    std::fs::write(path.join("README.md"), "changed\n").expect("edit");
    let outcome = publish(&record, &task(true), "", NO_GH)
        .await
        .outcome
        .expect("outcome");
    assert!(
        outcome.contains(
            "Could not open a pull request: the run's worktree is no longer on its own branch."
        ),
        "{outcome}"
    );
    assert!(
        git(&remote, &["branch", "--list"]).is_empty(),
        "nothing pushed"
    );
}

#[test]
fn pull_request_title_body_and_number() {
    let mut asked = task(true);
    assert_eq!(title(&asked), "fix the typo in the README and open a PR");
    asked.untrusted_summary = "word ".repeat(30);
    assert_eq!(title(&asked).chars().count(), 73);
    assert!(title(&asked).ends_with('…'));
    asked.untrusted_summary = String::new();
    assert_eq!(title(&asked), "Fixer: requested change");
    let text = body(&task(true), "Fixed the typo in README.md.", true);
    assert!(
        !body(&task(true), "Fixed.", false).contains("<!--"),
        "GitLab and Bitbucket bodies carry no marker"
    );
    assert!(
        text.starts_with("Fixed the typo in README.md.\n\nRequested by @alice in octo/repo#7.")
    );
    assert!(text.contains("Review before merging"));
    assert!(
        text.ends_with(crate::github_bot::MARKER),
        "the bot never reads its own pull request as a request"
    );
    assert_eq!(
        pr_number("https://github.com/octo/repo/pull/12").as_deref(),
        Some("12")
    );
    assert_eq!(
        pr_number("https://gitlab.com/g/p/-/merge_requests/3/").as_deref(),
        Some("3")
    );
    assert_eq!(pr_number("https://github.com/octo/repo/pull/new"), None);
}
