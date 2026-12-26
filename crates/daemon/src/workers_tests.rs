//! Worker tests. A small shell script stands in for the outside agent, but it runs as a real
//! PTY host session (same host code as a normal chat), in a real git worktree.

use super::*;
use crate::pr_loop::{CreatedPr, ForgeFuture, ForgeKind, PrCheck, PrDetails, PrLoopError};
use chrono::Duration as ChronoDuration;
use noyce_core::TrustLevel;
use std::path::PathBuf;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repository with one commit and a bare `origin` it can push to.
fn repo_with_origin() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let origin = dir.path().join("origin.git");
    std::fs::create_dir_all(&origin).expect("origin dir");
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("repo dir");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("a.txt"), "one\n").expect("file");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().expect("utf8")],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    (dir, repo)
}

/// Hosts the fake agent script as a real PTY host session in a real worktree.
struct ScriptHost {
    worktrees: PathBuf,
    script: StdMutex<String>,
    launches: AtomicUsize,
    prompts: StdMutex<Vec<String>>,
    /// While set, the agent never accepts the task, like a terminal waiting on a first-run screen.
    refuse_task: AtomicBool,
}

impl ScriptHost {
    fn new(worktrees: PathBuf, script: &str) -> Arc<Self> {
        Arc::new(Self {
            worktrees,
            script: StdMutex::new(script.to_owned()),
            launches: AtomicUsize::new(0),
            prompts: StdMutex::new(Vec::new()),
            refuse_task: AtomicBool::new(false),
        })
    }
}

impl Host for ScriptHost {
    fn launch<'a>(&'a self, request: &'a LaunchRequest) -> HostFuture<'a, Launched> {
        Box::pin(async move {
            let n = self.launches.fetch_add(1, Ordering::SeqCst);
            let session_id = format!(
                "wtest-{}-{n}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            );
            let worktree = wt::create(
                &self.worktrees,
                Path::new(&request.repo_path),
                &session_id,
                Some(&request.branch),
            )
            .await
            .map_err(|e| e.to_string())?;
            let script = self.script.lock().expect("script").clone();
            let cwd = PathBuf::from(&worktree.cwd);
            let id = session_id.clone();
            tokio::spawn(async move {
                let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
                    ("cmd.exe", vec!["/c", script.as_str()])
                } else {
                    ("sh", vec!["-c", script.as_str()])
                };
                let _ = noyce_pty::run_pty_host(&id, "claude", &cwd, None, Some((program, &args)))
                    .await;
            });
            for _ in 0..100 {
                if noyce_pty::load_session_record(&session_id).is_ok() {
                    return Ok(Launched {
                        session_id,
                        worktree,
                    });
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err("the fake agent host did not start".to_owned())
        })
    }

    fn send_task<'a>(&'a self, session_id: &'a str, text: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async move {
            while self.refuse_task.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            self.prompts.lock().expect("prompts").push(text.to_owned());
            if let Ok(record) = noyce_pty::load_session_record(session_id) {
                let _ = noyce_pty::send_input(&record, b"\r").await;
            }
            Ok(())
        })
    }

    fn probe<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, Probe> {
        Box::pin(async move { Ok(probe_session(session_id).await) })
    }

    fn stop<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async move { stop_session_fully(session_id).await })
    }

    fn worktrees_root(&self) -> PathBuf {
        self.worktrees.clone()
    }
}

#[derive(Default)]
struct FakeForge {
    created: StdMutex<Vec<String>>,
    merged: StdMutex<Vec<u64>>,
}

impl ForgeProvider for FakeForge {
    fn kind(&self) -> ForgeKind {
        ForgeKind::Github
    }
    fn pr_details<'a>(&'a self, _: &'a Path, _: &'a str) -> ForgeFuture<'a, PrDetails> {
        Box::pin(async { Err(PrLoopError::new("none", "no PR")) })
    }
    fn failing_check_log<'a>(&'a self, _: &'a Path, _: &'a PrCheck) -> ForgeFuture<'a, String> {
        Box::pin(async { Ok(String::new()) })
    }
    fn create_pr<'a>(
        &'a self,
        _: &'a Path,
        head: &'a str,
        req: &'a CreatePrRequest,
    ) -> ForgeFuture<'a, CreatedPr> {
        Box::pin(async move {
            self.created.lock().expect("created").push(head.to_owned());
            Ok(CreatedPr {
                forge: ForgeKind::Github,
                number: Some(7),
                url: "https://example.test/pull/7".to_owned(),
                base_branch: req.base_branch.clone(),
                head_branch: head.to_owned(),
            })
        })
    }
    fn merge_pr<'a>(&'a self, _: &'a Path, number: u64) -> ForgeFuture<'a, ()> {
        Box::pin(async move {
            self.merged.lock().expect("merged").push(number);
            Ok(())
        })
    }
}

#[cfg(windows)]
const FINISH_AND_EXIT: &str = "ping -n 2 127.0.0.1 >nul & echo working & mkdir .noyce\\worker & echo All-done> .noyce\\worker\\REPORT.md & echo feature> feature.txt & echo finished-line";
#[cfg(not(windows))]
const FINISH_AND_EXIT: &str = "sleep 1; echo working; mkdir -p .noyce/worker; echo All-done > .noyce/worker/REPORT.md; echo feature > feature.txt; echo finished-line";

#[cfg(windows)]
const REPORT_THEN_LINGER: &str = "echo working & mkdir .noyce\\worker & echo All-done> .noyce\\worker\\REPORT.md & ping -n 60 127.0.0.1 >nul";
#[cfg(not(windows))]
const REPORT_THEN_LINGER: &str =
    "echo working; mkdir -p .noyce/worker; echo All-done > .noyce/worker/REPORT.md; sleep 60";

#[cfg(windows)]
const HELLO_THEN_SILENT: &str = "echo hello-from-worker & ping -n 60 127.0.0.1 >nul";
#[cfg(not(windows))]
const HELLO_THEN_SILENT: &str = "echo hello-from-worker; sleep 60";

#[cfg(windows)]
const FIRST_RUN: &str =
    "echo Syntax theme: Monokai Extended (ctrl+t to disable) & ping -n 60 127.0.0.1 >nul";
#[cfg(not(windows))]
const FIRST_RUN: &str = "echo 'Syntax theme: Monokai Extended (ctrl+t to disable)'; sleep 60";

#[cfg(windows)]
const CRASH: &str = "echo oops & exit /b 3";
#[cfg(not(windows))]
const CRASH: &str = "echo oops; exit 3";

struct Rig {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    supervisor: Supervisor,
    host: Arc<ScriptHost>,
    forge: Arc<FakeForge>,
}

fn rig(script: &str, settle_ms: u64) -> Rig {
    let (dir, repo) = repo_with_origin();
    let worktrees = dir.path().join("worktrees");
    let host = ScriptHost::new(worktrees, script);
    let forge = Arc::new(FakeForge::default());
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let supervisor = Supervisor {
        db,
        host: host.clone(),
        forge: forge.clone(),
        timing: Timing {
            settle: Duration::from_millis(settle_ms),
        },
    };
    Rig {
        _dir: dir,
        repo,
        supervisor,
        host,
        forge,
    }
}

impl Rig {
    async fn settings(&self, change: impl FnOnce(&mut Settings)) {
        let guard = self.supervisor.db.lock().await;
        let mut settings = load_settings(&guard);
        change(&mut settings);
        save_settings(&guard, &settings).expect("save settings");
    }

    async fn start(&self) -> Worker {
        self.supervisor
            .start(StartRequest {
                lead_id: "lead-1".into(),
                agent: "claude-code".into(),
                model: None,
                task: "Add a feature file\nwith details".into(),
                repo_path: self.repo.to_string_lossy().into_owned(),
            })
            .await
            .expect("worker starts")
    }

    /// Polls like the background loop does until `done` holds.
    async fn until(&self, id: &str, what: &str, done: impl Fn(&Worker) -> bool) -> Worker {
        for _ in 0..150 {
            self.supervisor.tick().await;
            if let Some(worker) = self.supervisor.get(id).await
                && done(&worker)
            {
                return worker;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let worker = self.supervisor.get(id).await;
        unreachable!("timed out waiting for {what}: {worker:?}")
    }

    async fn cleanup(&self, worker: &Worker) {
        let _ = self.supervisor.host.stop(&worker.session_id).await;
    }
}

fn quota(provider: &str, used: f64, window: QuotaWindow, resets_in_hours: i64) -> QuotaSnapshot {
    QuotaSnapshot {
        provider: provider.to_owned(),
        limit_id: provider.to_owned(),
        window,
        used_pct: used,
        resets_at: Some(Utc::now() + ChronoDuration::hours(resets_in_hours)),
        plan: None,
        basis: TrustLevel::Exact,
        observed_at: Utc::now(),
        origin: String::new(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_gets_worktree_task_file_launch_and_finish_is_detected() {
    if !crate::isolated_home(
        "workers::tests::worker_gets_worktree_task_file_launch_and_finish_is_detected",
    ) {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 300);
    let worker = rig.start().await;

    // Real worktree on its own branch, cut from the lead's branch, with the task inside.
    assert!(worker.worktree.branch.starts_with("worker/"));
    assert_eq!(worker.worktree.base_branch, "main");
    let tree = PathBuf::from(&worker.worktree.path);
    assert!(tree.join(".git").exists(), "a git worktree was created");
    assert_ne!(tree, rig.repo);
    let task = std::fs::read_to_string(tree.join(".noyce/worker/TASK.md")).expect("task file");
    assert!(task.contains("Add a feature file"));
    assert!(task.contains(".noyce/worker/REPORT.md"));
    // The PTY host is a real session the normal chat path can see.
    assert!(noyce_pty::load_session_record(&worker.session_id).is_ok());
    assert_eq!(rig.host.launches.load(Ordering::SeqCst), 1);

    let done = rig
        .until(&worker.id, "finish", |w| w.state == WorkerState::Finished)
        .await;
    assert!(done.report.as_deref().unwrap_or("").contains("All-done"));
    assert!(done.finished_at.is_some());
    // Finished can be seen from the report before the script's last line runs; the session
    // still has to end on its own shortly after.
    let mut alive = true;
    for _ in 0..50 {
        alive = probe_session(&worker.session_id).await.alive;
        if !alive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!alive, "the finished worker's session exited");
    let prompts = rig.host.prompts.lock().expect("prompts").clone();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("TASK.md"));
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_that_writes_its_report_and_goes_quiet_is_finished_while_alive() {
    if !crate::isolated_home(
        "workers::tests::worker_that_writes_its_report_and_goes_quiet_is_finished_while_alive",
    ) {
        return;
    }
    let rig = rig(REPORT_THEN_LINGER, 400);
    let worker = rig.start().await;
    let done = rig
        .until(&worker.id, "finish by report", |w| {
            w.state == WorkerState::Finished
        })
        .await;
    assert!(done.report.as_deref().unwrap_or("").contains("All-done"));
    assert!(probe_session(&worker.session_id).await.alive);
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn silent_worker_is_flagged_stalled_and_stop_really_ends_the_pty() {
    if !crate::isolated_home(
        "workers::tests::silent_worker_is_flagged_stalled_and_stop_really_ends_the_pty",
    ) {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 60_000);
    rig.settings(|s| s.stall_minutes = 0.02).await;
    let worker = rig.start().await;
    let stalled = rig
        .until(&worker.id, "stall", |w| w.state == WorkerState::Stalled)
        .await;
    assert!(stalled.last_line.contains("hello-from-worker"));

    let record = noyce_pty::load_session_record(&worker.session_id).expect("record");
    assert!(noyce_pty::is_pid_alive(record.child_pid));
    let stopped = rig.supervisor.stop(&worker.id).await.expect("stop");
    assert_eq!(stopped.state, WorkerState::Stopped);
    assert!(
        !noyce_pty::is_pid_alive(record.child_pid),
        "the agent process is gone"
    );
    assert!(!probe_session(&worker.session_id).await.alive);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_that_ends_without_a_report_fails_with_a_recovery() {
    if !crate::isolated_home(
        "workers::tests::worker_that_ends_without_a_report_fails_with_a_recovery",
    ) {
        return;
    }
    let rig = rig(CRASH, 300);
    let worker = rig.start().await;
    let failed = rig
        .until(&worker.id, "failure", |w| w.state == WorkerState::Failed)
        .await;
    let why = failed.error.expect("explained");
    assert!(why.contains("ended without a report"));
    assert!(why.contains("Retry"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_on_its_first_run_screen_fails_fast_as_not_signed_in() {
    if !crate::isolated_home(
        "workers::tests::claude_on_its_first_run_screen_fails_fast_as_not_signed_in",
    ) {
        return;
    }
    let rig = rig(FIRST_RUN, 300);
    rig.host.refuse_task.store(true, Ordering::SeqCst);
    let worker = rig.start().await;
    let failed = rig
        .until(&worker.id, "sign-in failure", |w| {
            w.state == WorkerState::Failed
        })
        .await;
    assert_eq!(failed.error.as_deref(), Some(SIGNED_OUT));
    assert!(
        !failed.last_line.contains("Syntax theme"),
        "raw terminal text leaked: {}",
        failed.last_line
    );
    rig.host.refuse_task.store(false, Ordering::SeqCst);
    rig.cleanup(&failed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_is_refused_past_the_stop_threshold_and_launches_nothing() {
    if !crate::isolated_home(
        "workers::tests::start_is_refused_past_the_stop_threshold_and_launches_nothing",
    ) {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 300);
    {
        let mut db = rig.supervisor.db.lock().await;
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "q".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "q".into(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(
            &[],
            &[],
            &[],
            &[],
            &[
                quota("codex", 90.0, QuotaWindow::Weekly, 48),
                quota("claude-code", 20.0, QuotaWindow::Weekly, 48),
            ],
            &checkpoint,
        )
        .expect("quota");
    }
    rig.settings(|s| {
        s.stop_pct.insert("codex".into(), 85.0);
    })
    .await;
    let refused = rig
        .supervisor
        .start(StartRequest {
            lead_id: "lead-1".into(),
            agent: "codex".into(),
            model: None,
            task: "do it".into(),
            repo_path: rig.repo.to_string_lossy().into_owned(),
        })
        .await;
    match refused {
        Err(StartError::Refused {
            message,
            alternatives,
        }) => {
            assert!(
                message.contains("90%") && message.contains("85%"),
                "{message}"
            );
            assert!(message.contains("Settings"));
            assert_eq!(alternatives.len(), 1);
            assert_eq!(alternatives[0].agent, "claude-code");
        }
        other => unreachable!("expected a refusal, got {other:?}"),
    }
    assert_eq!(
        rig.host.launches.load(Ordering::SeqCst),
        0,
        "nothing launched"
    );
    assert!(
        !rig._dir.path().join("worktrees").exists()
            || std::fs::read_dir(rig._dir.path().join("worktrees"))
                .map_or(true, |mut d| d.next().is_none()),
        "no worktree was created"
    );
    // A provider under its threshold still starts and records its reading.
    let ok = rig.start().await;
    assert_eq!(ok.limit_used_pct, Some(20.0));
    rig.cleanup(&ok).await;
}

#[test]
fn limit_decision_uses_data_only_and_ignores_reset_readings() {
    let settings = Settings::default();
    let now = Utc::now();
    // No reading: allowed, nothing invented.
    assert_eq!(
        decide_limit(&[], "anything", &settings, now),
        LimitDecision::Allow { used_pct: None }
    );
    // A reading whose window already reset no longer describes capacity.
    let stale = quota("codex", 99.0, QuotaWindow::Weekly, -1);
    assert_eq!(
        decide_limit(&[stale], "codex", &settings, now),
        LimitDecision::Allow { used_pct: None }
    );
    // The default threshold applies to providers without their own.
    let hot = quota("codex", 91.0, QuotaWindow::FiveHour, 2);
    assert!(matches!(
        decide_limit(std::slice::from_ref(&hot), "codex", &settings, now),
        LimitDecision::Refuse { .. }
    ));
    let mut lenient = settings;
    lenient.stop_pct.insert("codex".into(), 95.0);
    assert!(matches!(
        decide_limit(&[hot], "codex", &lenient, now),
        LimitDecision::Allow { .. }
    ));
    assert_eq!(provider_for("claude"), "claude-code");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finished_worker_runs_checks_then_pr_then_merges_only_on_click() {
    if !crate::isolated_home(
        "workers::tests::finished_worker_runs_checks_then_pr_then_merges_only_on_click",
    ) {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 300);
    rig.settings(|s| s.checks_command = "exit 0".into()).await;
    let worker = rig.start().await;
    let done = rig
        .until(&worker.id, "checks pass", |w| {
            w.steps[0].state == StepState::Passed
        })
        .await;
    assert_eq!(done.state, WorkerState::Finished);
    // Nothing leaves the machine without the user.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(rig.forge.created.lock().expect("created").is_empty());

    rig.supervisor
        .click(&worker.id, "pr")
        .await
        .expect("pr click");
    let with_pr = rig
        .until(&worker.id, "pr opened", |w| {
            w.steps[1].state == StepState::Passed
        })
        .await;
    assert_eq!(with_pr.pr_number, Some(7));
    assert_eq!(rig.forge.created.lock().expect("created").len(), 1);
    // The branch really reached origin with the worker's file, and the task file stayed out.
    let remote = git(
        &rig.repo,
        &["ls-remote", "--heads", "origin", &worker.worktree.branch],
    );
    assert!(remote.contains(&worker.worktree.branch));
    let files = git(
        &PathBuf::from(&worker.worktree.path),
        &["ls-tree", "-r", "--name-only", "HEAD"],
    );
    assert!(files.contains("feature.txt"));
    assert!(!files.contains("TASK.md") && !files.contains("REPORT.md"));
    assert!(rig.forge.merged.lock().expect("merged").is_empty());

    rig.supervisor
        .click(&worker.id, "merge")
        .await
        .expect("merge click");
    let merged = rig
        .until(&worker.id, "merged", |w| {
            w.steps[2].state == StepState::Passed
        })
        .await;
    assert_eq!(*rig.forge.merged.lock().expect("merged"), vec![7]);
    assert!(merged.steps[2].detail.contains("#7"));
    // Merging archives the worker chat (preserving history per invariant #1), collapses the
    // worker, preserves its PR link, and removes its git worktree checkout.
    assert!(merged.archived, "merged worker must be marked archived");
    assert_eq!(merged.pr_number, Some(7));
    assert!(merged.pr_url.is_some());
    assert!(
        !PathBuf::from(&worker.worktree.path).exists(),
        "merged worker worktree must be removed"
    );
    let (archived, hidden) = {
        let guard = rig.supervisor.db.lock().await;
        (
            guard
                .chat_presentation(&worker.session_id)
                .expect("presentation")
                .1,
            guard.hidden_conversations().expect("hidden"),
        )
    };
    assert!(
        archived,
        "merged worker chat {} must be archived",
        worker.session_id
    );
    assert!(
        !hidden.contains(&worker.session_id),
        "merged worker chat {} must not be deleted/hidden",
        worker.session_id
    );
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failing_checks_block_the_pull_request_with_an_explanation() {
    if !crate::isolated_home(
        "workers::tests::failing_checks_block_the_pull_request_with_an_explanation",
    ) {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 300);
    rig.settings(|s| s.checks_command = "exit 1".into()).await;
    let worker = rig.start().await;
    let done = rig
        .until(&worker.id, "checks fail", |w| {
            w.steps[0].state == StepState::Failed
        })
        .await;
    assert!(done.steps[0].detail.contains("Recovery"));
    let refused = rig
        .supervisor
        .click(&worker.id, "pr")
        .await
        .expect_err("blocked");
    assert!(refused.contains("checks"));
    assert!(rig.forge.created.lock().expect("created").is_empty());
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_merge_lead_goes_through_the_whole_pipeline_without_clicks() {
    if !crate::isolated_home(
        "workers::tests::auto_merge_lead_goes_through_the_whole_pipeline_without_clicks",
    ) {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 300);
    rig.settings(|s| {
        s.checks_command = "exit 0".into();
        s.auto_merge_leads = vec!["lead-1".into()];
    })
    .await;
    let worker = rig.start().await;
    rig.until(&worker.id, "auto merge", |w| {
        w.steps[2].state == StepState::Passed
    })
    .await;
    assert_eq!(*rig.forge.merged.lock().expect("merged"), vec![7]);
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_merge_never_merges_when_no_checks_ran() {
    if !crate::isolated_home("workers::tests::auto_merge_never_merges_when_no_checks_ran") {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 300);
    rig.settings(|s| {
        s.checks_command = String::new();
        s.auto_merge_leads = vec!["lead-1".into()];
    })
    .await;
    let worker = rig.start().await;
    let done = rig
        .until(&worker.id, "merge skipped", |w| {
            w.steps[2].state == StepState::Skipped
        })
        .await;
    assert_eq!(done.steps[0].state, StepState::Skipped);
    assert_eq!(done.steps[1].state, StepState::Passed);
    assert!(done.steps[2].detail.contains("No check command ran"));
    assert!(rig.forge.merged.lock().expect("merged").is_empty());
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_requests_say_what_to_fix() {
    if !crate::isolated_home("workers::tests::invalid_requests_say_what_to_fix") {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 300);
    let err = rig
        .supervisor
        .start(StartRequest {
            lead_id: "l".into(),
            agent: "codex".into(),
            model: None,
            task: "  ".into(),
            repo_path: rig.repo.to_string_lossy().into_owned(),
        })
        .await
        .expect_err("empty task");
    assert!(matches!(err, StartError::Invalid(m) if m.contains("no task")));
    let bad_model = rig
        .supervisor
        .start(StartRequest {
            lead_id: "l".into(),
            agent: "antigravity".into(),
            model: Some("--yolo".into()),
            task: "do it".into(),
            repo_path: rig.repo.to_string_lossy().into_owned(),
        })
        .await
        .expect_err("unsafe model");
    assert!(matches!(bad_model, StartError::Invalid(m) if m.contains("valid model")));
    assert_eq!(rig.host.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn settings_validation_rejects_out_of_range_values() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let reply = remote_command(
        &db,
        &json!({"type": "workers_settings_save", "settings": {"default_stop_pct": 400.0}}),
    )
    .await;
    assert_eq!(reply["type"], "error");
    assert!(
        reply["message"]
            .as_str()
            .unwrap_or("")
            .contains("between 1 and 100")
    );
    let ok = remote_command(
        &db,
        &json!({"type": "workers_settings_save", "settings": {"default_stop_pct": 85.0, "stop_pct": {"codex": 70.0}, "stall_minutes": 5.0}}),
    )
    .await;
    assert_eq!(ok["ok"], true);
    let read = remote_command(&db, &json!({"type": "workers_settings"})).await;
    assert_eq!(read["settings"]["stop_pct"]["codex"], 70.0);
}

#[test]
fn a_cut_off_first_message_is_sent_again_only_without_a_sign_it_arrived() {
    let prompt = prompt_text();
    let typed = format!("> {prompt}");
    // Still in the input box: press Enter, do not type it twice.
    assert_eq!(
        unsent_step(
            "generic-cli",
            typed.as_bytes(),
            &typed,
            None,
            false,
            &prompt
        ),
        Unsent::Submit
    );
    // Echoed above the agent's answer, a turn in progress, or a report: it arrived.
    let answered = format!("got: {prompt}\nworking...\n$ ");
    assert_eq!(
        unsent_step("generic-cli", b"$ ", &answered, None, false, &prompt),
        Unsent::Arrived
    );
    assert_eq!(
        unsent_step("codex", b"", "", Some(true), false, &prompt),
        Unsent::Arrived
    );
    assert_eq!(
        unsent_step("codex", b"", "", None, true, &prompt),
        Unsent::Arrived
    );
    // No sign of it anywhere: send it once more.
    assert_eq!(
        unsent_step("codex", b"> ", "Welcome\n> ", Some(false), false, &prompt),
        Unsent::Resend
    );
    assert_eq!(
        plain_text(b"\x1b[1mgot\x1b[0m: \x1b]0;title\x07Read"),
        "got: Read"
    );
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_finishes_or_fails_first_messages_it_cut_off() {
    if !crate::isolated_home(
        "workers::tests::a_restart_finishes_or_fails_first_messages_it_cut_off",
    ) {
        return;
    }
    const READS_A_LINE: &str = "echo ready; read line; echo \"got: $line\"; sleep 60";
    let rig = rig(READS_A_LINE, 300);
    let launch = |n: u32| {
        let request = LaunchRequest {
            agent: "generic-cli:stub".into(),
            model: None,
            effort: None,
            repo_path: rig.repo.to_string_lossy().into_owned(),
            branch: format!("worker/restart-{n}"),
        };
        let host = rig.host.clone();
        async move { host.launch(&request).await }
    };
    let ready = |id: String| async move {
        for _ in 0..100 {
            if probe_session(&id)
                .await
                .tail
                .iter()
                .any(|l| l.contains("ready"))
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };

    // The message reached the agent before the restart: it is not sent twice.
    let sent = launch(1).await.expect("launch");
    ready(sent.session_id.clone()).await;
    let record = noyce_pty::load_session_record(&sent.session_id).expect("record");
    noyce_pty::send_input(&record, format!("{}\r", prompt_text()).as_bytes())
        .await
        .expect("typed");
    tokio::time::sleep(Duration::from_millis(500)).await;
    resume_first_message(&*rig.host, &sent.session_id, &sent.worktree.cwd)
        .await
        .expect("already there");
    assert!(rig.host.prompts.lock().expect("prompts").is_empty());

    // It never arrived: it is sent once more.
    let unsent = launch(2).await.expect("launch");
    ready(unsent.session_id.clone()).await;
    resume_first_message(&*rig.host, &unsent.session_id, &unsent.worktree.cwd)
        .await
        .expect("sent again");
    assert_eq!(
        rig.host.prompts.lock().expect("prompts").as_slice(),
        [prompt_text()]
    );

    // The agent closed meanwhile: a one-task worker still Starting fails with Retry.
    rig.host.refuse_task.store(true, Ordering::SeqCst);
    let worker = rig.start().await;
    rig.supervisor
        .host
        .stop(&worker.session_id)
        .await
        .expect("stopped");
    rig.supervisor.resume_task(&worker.id).await;
    let failed = rig.supervisor.get(&worker.id).await.expect("worker");
    assert_eq!(failed.state, WorkerState::Failed);
    let why = failed.error.unwrap_or_default();
    assert!(
        why.contains("agent has closed since") && why.contains("Retry"),
        "{why}"
    );
    rig.host.refuse_task.store(false, Ordering::SeqCst);
    for id in [&sent.session_id, &unsent.session_id] {
        let _ = rig.supervisor.host.stop(id).await;
    }
}

#[test]
fn cancellation_and_idle_without_report_are_not_worker_completion() {
    let mut probe = Probe {
        alive: true,
        exit_code: None,
        stopped: false,
        tail: vec![],
        busy: Some(false),
        lost: false,
    };
    // Going quiet between turns is not finishing a task.
    assert!(!worker_completion_evidence(&probe, false));
    assert!(worker_completion_evidence(&probe, true));
    probe.tail.push("[DONE] cancelled".into());
    assert!(worker_cancelled(&probe));
    assert!(!worker_completion_evidence(&probe, true));
    probe.tail.clear();
    // Nor is the process ending: a clean exit with nothing written is not a completed task, and
    // taking it as one is what opens a pull request on work that was never done.
    probe.alive = false;
    probe.exit_code = Some(0);
    probe.stopped = true;
    assert!(worker_cancelled(&probe));
    assert!(!worker_completion_evidence(&probe, false));
    probe.stopped = false;
    assert!(!worker_completion_evidence(&probe, false));
    assert!(worker_completion_evidence(&probe, true));
}

#[test]
fn a_report_holding_only_a_prompt_is_not_a_finished_task() {
    assert!(!reported_work(None));
    for empty in ["", ">", "> ", "...", "---", "│ │", "❯", "1."] {
        assert!(!reported_work(Some(empty)), "{empty:?} is not a report");
    }
    assert!(reported_work(Some(
        "Added the parser and a test for the truncated-line case; all checks pass."
    )));
    // The shortest report a worker legitimately writes still reads as words.
    assert!(reported_work(Some("All-done")));
}

#[test]
fn an_agent_choice_names_the_environment_it_runs_in() {
    assert_eq!(split_environment("claude-code"), ("claude-code", ""));
    assert_eq!(
        split_environment("claude-code@wsl:Ubuntu"),
        ("claude-code", "wsl:Ubuntu")
    );
    // Both installs report the same provider, so limits and stop thresholds still line up.
    assert_eq!(provider_for("claude-code@wsl:Ubuntu"), "claude-code");
    assert_eq!(provider_for("claude@wsl:Ubuntu"), "claude-code");
    // Anything that is not a real origin is not trusted as one.
    for crafted in [
        "claude-code@wsl:../../etc",
        "claude-code@wsl:",
        "claude-code@elsewhere",
        "claude-code@",
    ] {
        assert_eq!(split_environment(crafted).1, "", "{crafted}");
    }
}

#[tokio::test]
async fn a_worker_is_refused_when_its_agent_cannot_reach_the_folder() {
    let rig = rig(FINISH_AND_EXIT, 50);
    // A distro cannot read another distro's files: refused before anything is created.
    let refused = rig
        .supervisor
        .start(StartRequest {
            lead_id: "lead-1".into(),
            agent: "claude-code@wsl:Ubuntu".into(),
            model: None,
            task: "Do the thing".into(),
            repo_path: r"\\wsl.localhost\Debian\home\a\proj".into(),
        })
        .await
        .expect_err("a worker in Ubuntu cannot work in Debian's files");
    let why = match refused {
        StartError::Invalid(why) | StartError::Failed(why) => why,
        StartError::Refused { message, .. } => message,
    };
    assert!(why.contains("Debian") && why.contains("Ubuntu"), "{why}");
    // On a Windows host a bare Linux folder is out of reach too. On a macOS or Linux host the
    // same path is an ordinary local folder, so this half is about the host, not the path.
    #[cfg(windows)]
    {
        let linux = rig
            .supervisor
            .start(StartRequest {
                lead_id: "lead-1".into(),
                agent: "claude-code".into(),
                model: None,
                task: "Do the thing".into(),
                repo_path: "/home/a/proj".into(),
            })
            .await
            .expect_err("a Windows agent cannot open a Linux-only folder");
        assert!(
            matches!(&linux, StartError::Invalid(why) if why.contains("Linux folder")),
            "{linux:?}"
        );
    }
    // The repository this rig actually works in is unaffected, on every platform.
    assert!(
        noyce_core::wsl::workspace_in_origin(&rig.repo.to_string_lossy(), "").is_ok(),
        "a plain repository is still allowed"
    );
}

#[tokio::test]
async fn a_distro_agent_takes_only_a_repository_that_distro_holds() {
    let rig = rig(FINISH_AND_EXIT, 50);
    // The worktree is cut beside the repository, so a Windows repository would run the Windows
    // copy of the agent. That is refused with the two ways out rather than silently done.
    let wrong = rig
        .supervisor
        .start(StartRequest {
            lead_id: "lead-1".into(),
            agent: "claude-code@wsl:Ubuntu".into(),
            model: None,
            task: "Do the thing".into(),
            repo_path: rig.repo.to_string_lossy().into_owned(),
        })
        .await
        .expect_err("a distro agent cannot take a Windows repository");
    let why = match wrong {
        StartError::Invalid(why) | StartError::Failed(why) => why,
        StartError::Refused { message, .. } => message,
    };
    assert!(
        why.contains("Claude Code") && why.contains("Ubuntu"),
        "{why}"
    );
    assert!(why.contains("Pick the Windows agent"), "{why}");
}

#[tokio::test]
async fn report_falls_back_to_worktree_root() {
    let dir = tempfile::tempdir().expect("directory");
    std::fs::write(dir.path().join("REPORT.md"), "Completed work").expect("report");
    assert_eq!(
        read_report_in(&dir.path().to_string_lossy())
            .await
            .as_deref(),
        Some("Completed work")
    );
}

#[test]
fn worker_preview_skips_shell_prompts() {
    assert!(!worker_output_line(">"));
    assert!(!worker_output_line("$"));
    assert!(!worker_output_line("\u{276f}"));
    assert!(worker_output_line("Implemented tests"));
}

/// A one-task worker as it is stored.
pub(crate) fn saved(chat: &str, state: &str) -> Value {
    json!({
        "id": "one", "lead_id": "lead-1", "agent": "codex", "agent_name": "Codex", "provider": "codex",
        "task": "Work", "session_id": chat, "state": state, "started_at": "", "finished_at": "x",
        "last_output_at": "", "last_line": "", "limit_used_pct": null, "report": null, "error": "It crashed",
        "steps": fresh_steps(), "pr_url": null, "pr_number": null, "retried_as": null,
        "worktree": {"session_id": chat, "repo": "/r", "path": "/t", "cwd": "/t", "branch": "worker/x",
            "base_branch": "main", "base_commit": "0", "created_at": ""},
    })
}

/// Of either kind, and also once its chat runs in another host: after a restart, or after the
/// person resumed it or went back in it.
#[tokio::test]
async fn workers_at_work_are_protected_from_hibernation() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let (_, planned) = crate::lead::tests::plan_worker(&db, "lead-1", "codex").await;
    let guard = db.lock().await;
    let workers = json!([saved("worker", "stalled"), saved("done", "finished")]);
    guard
        .conn_execute_pref(WORKERS_KEY, &workers.to_string())
        .expect("stored");
    for (chat, host) in [("worker", "resume-1"), (planned.as_str(), "resume-2")] {
        guard
            .save_conversation_launch(chat, "codex", "/r", None)
            .expect("chat");
        guard.continue_conversation(chat, host).expect("host");
        let root = guard.conversation_id(host).expect("root");
        assert!(kept_awake(&guard).contains(&root), "{chat}");
    }
    assert_eq!(kept_awake(&guard).len(), 2);
}

#[test]
fn clean_end_of_turn_with_output_is_completion() {
    let probe = Probe {
        alive: true,
        exit_code: None,
        stopped: true,
        tail: vec![
            "Implemented the requested change".into(),
            "[DONE] end_turn".into(),
            ">".into(),
        ],
        busy: Some(false),
        lost: false,
    };
    assert!(!worker_completion_evidence(&probe, false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_transition_pings_spawner_once_per_state() {
    if !crate::isolated_home("workers::tests::worker_transition_pings_spawner_once_per_state") {
        return;
    }
    let rig = rig(FINISH_AND_EXIT, 50);
    // Register lead-1 as a known session in the DB so queued pings are persisted for it.
    let now = chrono::Utc::now();
    {
        let mut guard = rig.supervisor.db.lock().await;
        // The lead works in another folder. In the same repository the worker's still-running fake
        // host would bind to the lead by the repository heuristic, and the ping would be
        // delivered to the worker's own terminal instead of queued, whenever the machine is slow
        // enough for that host to outlive the test's first look.
        let project = noyce_core::Project::from_origin(None, "/noyce-test-lead-elsewhere", None);
        let lead = noyce_core::Session {
            id: "lead-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Coordinator".into()),
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "lead-1.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "lead".into(),
            last_ingested_at: now,
        };
        guard
            .commit_batch(&[project], &[lead], &[], &[], &[], &cp)
            .expect("commit lead");
    }

    let worker = rig
        .supervisor
        .start(StartRequest {
            lead_id: "lead-1".into(),
            agent: "codex".into(),
            model: None,
            task: "Finish and ping".into(),
            repo_path: rig.repo.to_string_lossy().into_owned(),
        })
        .await
        .expect("start");
    let finished = rig
        .until(&worker.id, "finished", |w| w.state == WorkerState::Finished)
        .await;

    // The ping is queued with the change of state.
    let msg_id = format!("worker-ping-{}-finished", worker.id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let queued = loop {
        let found = rig
            .supervisor
            .db
            .lock()
            .await
            .get_scheduled_message("lead-1", &msg_id)
            .expect("query scheduled");
        if let Some(found) = found {
            break found;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "spawner ping must be queued"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert!(queued.text.contains(&worker.id));
    assert!(queued.text.contains("finished"));

    // More looks at the same state say nothing more.
    rig.supervisor.update(&finished.id, |_| ()).await;
    rig.supervisor.tick().await;
    assert_eq!(pings(&rig, &worker.id).await.len(), 1);
    assert!(
        rig.supervisor
            .db
            .lock()
            .await
            .has_automation_notice(&format!("worker-ping:{}:finished", worker.id))
            .expect("notice")
    );
    rig.cleanup(&worker).await;
}

/// The picker is built from installs found before the database read: the WSL scans run a login
/// shell per distro, so they never hold a pooled read connection.
#[test]
fn agent_choices_use_installs_found_before_the_read() {
    let db = Database::open_in_memory().expect("db");
    let installs = vec![(noyce_core::AgentId::Codex, true, vec!["Ubuntu".to_owned()])];
    let choices = agent_choices(&db, &installs);
    let ids: Vec<&str> = choices.iter().filter_map(|c| c["id"].as_str()).collect();
    assert_eq!(ids, ["codex", "codex@wsl:Ubuntu"]);
    assert_eq!(choices[0]["installed"], true);
    assert_eq!(choices[1]["origin"], "wsl:Ubuntu");
}

pub(crate) fn seed_tray_session(
    db: &mut Database,
    id: &str,
    agent: noyce_core::AgentId,
    state: noyce_core::SessionState,
    parent_session_id: Option<&str>,
    repo: &str,
) {
    let now = Utc::now();
    let project = noyce_core::Project::from_origin(None, repo, None);
    let session = noyce_core::Session {
        id: id.to_owned(),
        agent,
        surface: noyce_core::Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: parent_session_id.map(str::to_owned),
        model: None,
        title: Some(format!("Chat {id}")),
        state,
        pid: None,
        started_at: now,
        last_event_at: now,
    };
    let cp = noyce_store::SourceCheckpoint {
        file_path: format!("{repo}/{id}.log"),
        last_read_offset: 1,
        file_size: 1,
        fingerprint: format!("fp-{id}"),
        last_ingested_at: now,
    };
    db.commit_batch(&[project], &[session], &[], &[], &[], &cp)
        .expect("commit session");
}

#[test]
fn tray_counts_exclude_running_one_task_and_plan_workers_across_agents() {
    use noyce_core::{AgentId, SessionState};

    let mut db = Database::open_in_memory().expect("db");
    seed_tray_session(
        &mut db,
        "claude-code:user-chat",
        AgentId::ClaudeCode,
        SessionState::Thinking,
        None,
        "/repo/user",
    );

    let agents = [
        AgentId::ClaudeCode,
        AgentId::Codex,
        AgentId::Antigravity,
        AgentId::OpenCode,
        AgentId::GenericCli,
    ];

    // 5 one-task workers + 5 orchestration plan workers = 10 running workers across all agents.
    let mut one_task = Vec::new();
    let mut plan_workers = Vec::new();
    for (idx, &agent) in agents.iter().enumerate() {
        let one_host = format!("one-task-host-{idx}");
        let one_native = format!("{}:{one_host}", agent.as_str());
        seed_tray_session(
            &mut db,
            &one_native,
            agent,
            SessionState::Tool,
            None,
            &format!("/repo/one-{idx}"),
        );
        db.bind_conversation_host(&one_host, &one_native)
            .expect("bind one-task");
        one_task.push(json!({
            "id": format!("w-one-{idx}"),
            "session_id": one_host,
            "state": "running",
        }));

        let plan_host = format!("plan-host-{idx}");
        let plan_native = format!("{}:{plan_host}", agent.as_str());
        seed_tray_session(
            &mut db,
            &plan_native,
            agent,
            SessionState::Thinking,
            None,
            &format!("/repo/plan-{idx}"),
        );
        db.bind_conversation_host(&plan_host, &plan_native)
            .expect("bind plan");
        plan_workers.push(json!({
            "id": format!("pw-{idx}"),
            "label": format!("Worker {idx}"),
            "agent": agent.as_str(),
            "prompt": "do work",
            "session_id": plan_host,
            "status": "running",
        }));
    }

    // Also include a finished worker still inside the recent idle window: it must not count
    // in either ongoing_count or worker_count.
    seed_tray_session(
        &mut db,
        "codex:finished-worker",
        AgentId::Codex,
        SessionState::Idle,
        None,
        "/repo/finished",
    );
    db.bind_conversation_host("finished-host", "codex:finished-worker")
        .expect("bind finished");
    one_task.push(json!({
        "id": "w-finished",
        "session_id": "finished-host",
        "state": "finished",
    }));

    db.conn_execute_pref(WORKERS_KEY, &Value::Array(one_task).to_string())
        .expect("save workers");
    db.conn_execute_pref(
        crate::orchestration::PLANS_KEY,
        &json!([{
            "id": "plan-1",
            "title": "Plan",
            "repo_path": "/repo/plan",
            "state": "running",
            "workers": plan_workers,
        }])
        .to_string(),
    )
    .expect("save plans");

    let counts = tray_session_counts_with_hosts(&db, &[], &[]).expect("counts");
    assert_eq!(counts.ongoing_count, 1);
    assert_eq!(counts.active_count, 1);
    assert_eq!(counts.awaiting_approval_count, 0);
    assert_eq!(counts.worker_count, 10);
}

#[test]
fn tray_counts_include_workers_needing_attention_across_agents() {
    use noyce_core::{AgentId, SessionState};

    for agent in [
        AgentId::ClaudeCode,
        AgentId::Codex,
        AgentId::Antigravity,
        AgentId::OpenCode,
        AgentId::GenericCli,
    ] {
        let mut db = Database::open_in_memory().expect("db");
        seed_tray_session(
            &mut db,
            "claude-code:user-chat",
            AgentId::ClaudeCode,
            SessionState::Thinking,
            None,
            "/repo/user",
        );

        let host_id = format!("worker-host-{}", agent.as_str());
        let native_id = format!("{}:worker-native", agent.as_str());
        seed_tray_session(
            &mut db,
            &native_id,
            agent,
            SessionState::AwaitingApproval,
            None,
            "/repo/worker",
        );
        db.bind_conversation_host(&host_id, &native_id)
            .expect("bind");
        db.conn_execute_pref(
            WORKERS_KEY,
            &json!([{ "id": "w1", "session_id": host_id, "state": "running" }]).to_string(),
        )
        .expect("save worker");

        let counts = tray_session_counts_with_hosts(&db, &[], &[]).expect("counts");
        assert_eq!(
            counts.ongoing_count,
            2,
            "agent {} awaiting approval must be counted",
            agent.as_str()
        );
        assert_eq!(counts.awaiting_approval_count, 1);
        assert_eq!(counts.worker_count, 0);

        // Same when an orchestration plan worker's subagent is awaiting approval.
        let plan_native = format!("{}:plan-native", agent.as_str());
        seed_tray_session(
            &mut db,
            &plan_native,
            agent,
            SessionState::Thinking,
            None,
            "/repo/plan",
        );
        seed_tray_session(
            &mut db,
            &format!("{}:plan-sub", agent.as_str()),
            agent,
            SessionState::AwaitingApproval,
            Some(&plan_native),
            "/repo/plan",
        );
        db.bind_conversation_host("plan-host", &plan_native)
            .expect("bind plan");
        db.conn_execute_pref(
            crate::orchestration::PLANS_KEY,
            &json!([{
                "id": "p1",
                "state": "running",
                "workers": [{ "id": "pw1", "session_id": "plan-host", "status": "running" }]
            }])
            .to_string(),
        )
        .expect("save plan");

        let with_sub = tray_session_counts_with_hosts(&db, &[], &[]).expect("counts with sub");
        assert_eq!(with_sub.ongoing_count, 3);
        assert_eq!(with_sub.awaiting_approval_count, 2);
        assert_eq!(with_sub.worker_count, 0);
    }
}

#[test]
fn derive_attention_covers_all_agents_and_states() {
    use noyce_core::SessionState;

    // Inactive workers never need attention even if tail mentions sign-in or trust.
    let tail_sign_in = vec!["Please sign in to continue".to_owned()];
    assert!(
        !derive_attention(
            false,
            true,
            Some(SessionState::AwaitingApproval),
            Some("approval"),
            None,
            &tail_sign_in,
            "claude-code"
        )
        .needs_user
    );

    // Pending approval and question take priority across any agent.
    for agent in [
        "claude-code",
        "codex",
        "antigravity",
        "opencode",
        "generic-cli:custom",
    ] {
        let q = derive_attention(true, false, None, Some("question"), None, &[], agent);
        assert!(q.needs_user);
        assert_eq!(q.kind.as_deref(), Some("question"));
        assert_eq!(q.reason.as_deref(), Some("Waiting for your answer"));

        let a = derive_attention(true, false, None, Some("approval"), None, &[], agent);
        assert!(a.needs_user);
        assert_eq!(a.kind.as_deref(), Some("approval"));
        assert_eq!(a.reason.as_deref(), Some("Waiting for approval"));

        let db_wait = derive_attention(
            true,
            false,
            Some(SessionState::AwaitingApproval),
            None,
            None,
            &[],
            agent,
        );
        assert!(db_wait.needs_user);
        assert_eq!(db_wait.kind.as_deref(), Some("approval"));

        let trust = derive_attention(
            true,
            false,
            None,
            None,
            None,
            &["Do you trust this folder?".to_owned()],
            agent,
        );
        assert!(trust.needs_user);
        assert_eq!(trust.kind.as_deref(), Some("trust"));

        let sign_in = derive_attention(
            true,
            false,
            None,
            None,
            None,
            &["Please sign in".to_owned()],
            agent,
        );
        assert!(sign_in.needs_user);
        assert_eq!(sign_in.kind.as_deref(), Some("sign_in"));

        let stalled = derive_attention(true, true, None, None, None, &[], agent);
        assert!(stalled.needs_user);
        assert_eq!(stalled.kind.as_deref(), Some("stalled"));

        let ok = derive_attention(
            true,
            false,
            Some(SessionState::Thinking),
            None,
            None,
            &["Compiling...".to_owned()],
            agent,
        );
        assert!(!ok.needs_user);
    }

    // Claude first-run screen and delivery failure mapping.
    let first_run = derive_attention(
        true,
        false,
        None,
        None,
        None,
        &["Select login method".to_owned()],
        "claude-code@wsl:Ubuntu",
    );
    assert!(first_run.needs_user);
    assert_eq!(first_run.kind.as_deref(), Some("sign_in"));

    let delivery_trust = derive_attention(
        true,
        false,
        None,
        None,
        Some("finish its trust prompt"),
        &[],
        "codex",
    );
    assert!(delivery_trust.needs_user);
    assert_eq!(delivery_trust.kind.as_deref(), Some("trust"));
}

/// A worker of a chat asks only for what the person alone can do, and opens where to do it.
#[test]
fn a_worker_of_a_chat_asks_for_a_sign_in_and_is_silent_when_it_stalls() {
    let db = Database::open_in_memory().expect("db");
    let plans = serde_json::json!([{"lead_id":"lead","workers":[{"id":"w","session_id":"sess"}]}]);
    db.conn_execute_pref(crate::orchestration::PLANS_KEY, &plans.to_string())
        .expect("plans");
    let tell = |kind: &str| {
        let attention = WorkerAttention::of(kind, "Reason");
        emit_attention_notice(&db, "w", "sess", "codex", "Worker", &attention)
    };
    // An approval or a question is announced by the watch on every chat.
    assert!(!tell("stalled") && !tell("approval") && !tell("question"));
    assert!(tell("sign_in") && tell("trust"));
    let notices = db.automation_notices().expect("notices");
    assert!(notices.len() == 2 && notices.iter().all(|it| it.conversation_id == "sess"));
}

#[test]
fn emit_attention_notice_dedups_respects_settings_and_redacts() {
    let db = Database::open_in_memory().expect("db");
    let approval = WorkerAttention::of("approval", "Waiting for approval");

    // First emission succeeds; repeated poll ticks are deduplicated.
    assert!(emit_attention_notice(
        &db,
        "w1",
        "sess-1",
        "codex",
        "Worker sk-1234567890abcdef1234567890abcdef",
        &approval
    ));
    assert!(!emit_attention_notice(
        &db, "w1", "sess-1", "codex", "Worker 1", &approval
    ));

    // Stored notice is redacted.
    let notices = db.automation_notices().expect("notices");
    assert_eq!(notices.len(), 1);
    assert!(!notices[0].message.contains("sk-1234567890abcdef"));

    // Distinct kind (stalled) emits once.
    let stalled = WorkerAttention::of("stalled", "Stalled with no recent output");
    assert!(emit_attention_notice(
        &db, "w1", "sess-1", "codex", "Worker 1", &stalled
    ));
    assert!(!emit_attention_notice(
        &db, "w1", "sess-1", "codex", "Worker 1", &stalled
    ));

    // Respects disabled approval_waiting / needs_attention settings.
    let mut settings = db.get_notification_settings().expect("settings");
    settings.approval_waiting = false;
    db.save_notification_settings(&settings).expect("save");
    assert!(!emit_attention_notice(
        &db,
        "w2",
        "sess-2",
        "claude-code",
        "Worker 2",
        &approval
    ));

    settings.needs_attention = false;
    db.save_notification_settings(&settings).expect("save");
    assert!(!emit_attention_notice(
        &db,
        "w2",
        "sess-2",
        "claude-code",
        "Worker 2",
        &stalled
    ));
}

#[test]
fn failed_turn_overrides_report_and_busy_is_not_completion() {
    for tail in [
        "[ERROR] turn failed",
        "[ERROR] resource_exhausted",
        "[CANCEL] turn interrupted",
    ] {
        let probe = Probe {
            alive: true,
            exit_code: None,
            stopped: false,
            busy: Some(false),
            lost: false,
            tail: vec![tail.into()],
        };
        assert!(!worker_completion_evidence(&probe, true), "{tail}");
    }
    let probe = Probe {
        alive: true,
        exit_code: None,
        stopped: false,
        busy: Some(true),
        lost: false,
        tail: vec!["working".into()],
    };
    assert!(!worker_completion_evidence(&probe, true));
}

/// IDs of what the main chat `lead-1` was told about a worker, oldest first.
async fn pings(rig: &Rig, worker: &str) -> Vec<String> {
    let mut found: Vec<String> = rig
        .supervisor
        .db
        .lock()
        .await
        .scheduled_messages("lead-1")
        .expect("queue")
        .into_iter()
        .filter_map(|it| {
            it.id
                .strip_prefix(&format!("worker-ping-{worker}-"))
                .map(str::to_owned)
        })
        .collect();
    found.reverse();
    found
}

async fn know_lead(rig: &Rig) {
    let guard = rig.supervisor.db.lock().await;
    for lead in ["lead-1", "lead-2"] {
        guard
            .save_conversation_launch(lead, "claude-code", "/noyce-test-lead-elsewhere", None)
            .expect("lead");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sets_a_finished_worker_to_work_and_its_report_counts_anew() {
    if !crate::isolated_home(
        "workers::tests::a_message_sets_a_finished_worker_to_work_and_its_report_counts_anew",
    ) {
        return;
    }
    let rig = rig(REPORT_THEN_LINGER, 300);
    know_lead(&rig).await;
    rig.settings(|s| s.checks_command = "echo ok".into()).await;
    let worker = rig.start().await;
    let checked =
        |w: &Worker| w.state == WorkerState::Finished && w.steps[0].state == StepState::Passed;
    let done = rig.until(&worker.id, "first finish", checked).await;
    let tree = PathBuf::from(&done.worktree.path);
    std::fs::write(tree.join("one.txt"), "1\n").expect("work");
    rig.supervisor.open_pr(&worker.id).await;
    assert_eq!(rig.forge.created.lock().expect("created").len(), 1);

    let id = rig
        .supervisor
        .expect_message(&worker.session_id, "worker-lead-1")
        .await
        .expect("a worker's chat");
    assert_eq!(id, worker.id);
    // Until the agent has the message, the worker stays as it was.
    assert_eq!(
        rig.supervisor.get(&id).await.expect("worker").state,
        WorkerState::Finished
    );
    rig.supervisor.took_message(&id).await;
    let again = rig.supervisor.get(&id).await.expect("worker");
    assert_eq!(again.state, WorkerState::Running);
    assert_eq!((again.report, again.finished_at), (None, None));
    assert_eq!(again.steps[0].state, StepState::Pending);
    // The old report is still in the folder, and is not the answer to the message.
    for _ in 0..8 {
        rig.supervisor.tick().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(
        rig.supervisor.get(&id).await.expect("worker").state,
        WorkerState::Running
    );

    std::fs::write(tree.join("two.txt"), "2\n").expect("work");
    std::fs::write(tree.join(REPORT_FILE), "Second round done\n").expect("report");
    let second = rig.until(&id, "second finish", checked).await;
    assert!(
        second
            .report
            .as_deref()
            .unwrap_or("")
            .contains("Second round")
    );
    assert_eq!(pings(&rig, &id).await, ["finished", "finished-1"]);

    // The open pull request gets the new commits; there is no second one.
    rig.supervisor.open_pr(&id).await;
    let after = rig.supervisor.get(&id).await.expect("worker");
    assert_eq!(
        after.steps[1].state,
        StepState::Passed,
        "{:?}",
        after.steps[1]
    );
    assert_eq!(rig.forge.created.lock().expect("created").len(), 1);
    let pushed = git(
        &rig.repo,
        &[
            "ls-tree",
            "--name-only",
            &format!("origin/{}", worker.worktree.branch),
        ],
    );
    assert!(pushed.contains("two.txt"), "{pushed}");
    rig.cleanup(&worker).await;
}

#[test]
fn a_message_taken_right_before_a_restart_still_sets_the_worker_to_work() {
    let base = Baseline {
        message: "worker-lead-1".into(),
        report: Some(1),
        tail: 2,
    };
    let mut worker: Worker = serde_json::from_value(saved("chat", "failed"))
        .expect("a worker saved before messages existed");
    assert_eq!((worker.told, &worker.next, &worker.base), (0, &None, &None));
    take_message(&mut worker);
    assert_eq!(worker.state, WorkerState::Failed, "no message, no change");
    worker.next = Some(base.clone());
    let saved = serde_json::to_string(&worker).expect("json");
    let mut worker: Worker = serde_json::from_str(&saved).expect("after the restart");
    take_message(&mut worker);
    assert_eq!(worker.state, WorkerState::Running);
    assert_eq!(
        (worker.error, worker.next, worker.base),
        (None, None, Some(base))
    );
    assert_eq!(worker.told, 1, "an ID used before is not used again");
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_main_chat_hears_once_that_a_worker_waits_for_the_person() {
    if !crate::isolated_home(
        "workers::tests::the_main_chat_hears_once_that_a_worker_waits_for_the_person",
    ) {
        return;
    }
    let rig = rig(
        "echo 'Do you trust the files in this folder?'; sleep 60",
        300,
    );
    know_lead(&rig).await;
    let worker = rig.start().await;
    let waiting = rig
        // The question can be on the screen before the agent has its task.
        .until(&worker.id, "the question", |w| {
            w.waiting.is_some() && w.state != WorkerState::Starting
        })
        .await;
    assert_eq!(waiting.state, WorkerState::Running);
    for _ in 0..3 {
        rig.supervisor.tick().await;
    }
    assert_eq!(pings(&rig, &worker.id).await, ["waiting-trust"]);
    let guard = rig.supervisor.db.lock().await;
    let text = guard
        .scheduled_messages("lead-1")
        .expect("queue")
        .remove(0)
        .text;
    assert!(text.contains("Only the person can answer it"), "{text}");
    // The person's own notice stays.
    assert!(
        guard
            .automation_notices()
            .expect("notices")
            .iter()
            .any(|it| !it.id.starts_with("worker-ping"))
    );
    drop(guard);
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_one_task_worker_answers_only_to_its_main_chat() {
    if !crate::isolated_home("workers::tests::a_one_task_worker_answers_only_to_its_main_chat") {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 300);
    know_lead(&rig).await;
    let worker = rig.start().await;
    rig.until(&worker.id, "output", |w| w.last_line.contains("hello"))
        .await;
    let db = &rig.supervisor.db;
    let ask = |kind: &str, lead: &str| json!({"type": kind, "lead_id": lead, "worker_id": worker.id, "text": "Go on"});
    for kind in ["workers_message", "workers_read", "workers_stop"] {
        let refused = remote_command(db, &ask(kind, "lead-2")).await;
        assert_eq!(refused["type"], "error", "{kind}: {refused}");
    }
    assert!(probe_session(&worker.session_id).await.alive);
    // It keeps no transcript Noyce reads, so its screen is what there is.
    let read = remote_command(db, &ask("workers_read", "lead-1")).await;
    assert!(
        read["screen"]
            .as_str()
            .unwrap_or("")
            .contains("hello-from-worker"),
        "{read}"
    );
    let stopped = remote_command(db, &ask("workers_stop", "lead-1")).await;
    assert_eq!(stopped["worker"]["state"], "stopped", "{stopped}");
    assert!(!probe_session(&worker.session_id).await.alive);
    assert!(
        PathBuf::from(&worker.worktree.path).exists(),
        "its worktree stays"
    );
    let late = remote_command(db, &ask("workers_message", "lead-1")).await;
    assert_eq!(late["messages"][0]["delivery"], "failed", "{late}");
    let listed = remote_command(db, &json!({"type": "workers_list", "lead_id": "lead-1"})).await;
    for inner in ["told", "next", "base", "waiting", "digest"] {
        assert!(
            listed["workers"][0].get(inner).is_none(),
            "{inner} is not for the console"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paused_worker_closes_its_agent_stays_paused_and_is_told_once() {
    if !crate::isolated_home(
        "workers::tests::a_paused_worker_closes_its_agent_stays_paused_and_is_told_once",
    ) {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 300);
    know_lead(&rig).await;
    let started = rig.start().await;
    let worker = rig
        .until(&started.id, "running", |w| w.state == WorkerState::Running)
        .await;
    let id = worker.id.as_str();
    let chat = worker.session_id.as_str();
    rig.supervisor
        .pause(id, "worker-lead-p", false)
        .await
        .expect("pause");
    {
        let guard = rig.supervisor.db.lock().await;
        assert!(crate::pause::holds(&guard, chat, "worker-lead-other"));
        assert!(!crate::pause::holds(&guard, chat, "worker-lead-p"));
        assert!(kept_awake(&guard).contains(chat));
    }
    // The message that asks for it sets nothing to work again.
    rig.supervisor.expect_message(chat, "worker-lead-p").await;
    rig.supervisor.took_message(id).await;
    assert_eq!(
        rig.supervisor.get(id).await.expect("worker").state,
        WorkerState::Pausing
    );

    std::fs::write(
        Path::new(&worker.worktree.cwd).join(".noyce/worker/STATE.md"),
        "next: more\n",
    )
    .expect("note");
    std::fs::write(Path::new(&worker.worktree.path).join("left.txt"), "left").expect("work");
    let paused = rig
        .until(id, "paused", |w| w.state == WorkerState::Paused)
        .await;
    assert!(!probe_session(chat).await.alive, "its agent is closed");
    assert!(Path::new(&worker.worktree.path).join("left.txt").exists());
    let note = paused.pause.and_then(|it| it.note).expect("note");
    assert_eq!(
        note,
        "Paused. 1 file is not committed; it is still in its folder."
    );
    // Not failed at the next look, nor after a restart: what is stored says it all.
    for _ in 0..3 {
        rig.supervisor.tick().await;
    }
    let after = rig.supervisor.get(id).await.expect("worker");
    assert_eq!((after.state, after.error), (WorkerState::Paused, None));
    assert_eq!(pings(&rig, id).await, ["paused"]);
    assert!(
        rig.supervisor.retry(id).await.is_err(),
        "nothing starts it anew"
    );

    // It goes on.
    rig.supervisor.expect_message(chat, "worker-lead-q").await;
    rig.supervisor.took_message(id).await;
    let on = rig.supervisor.get(id).await.expect("worker");
    assert_eq!((on.state, on.pause), (WorkerState::Running, None));
    rig.supervisor
        .pause(id, "worker-lead-r", true)
        .await
        .expect("again");
    rig.until(id, "paused again", |w| w.state == WorkerState::Paused)
        .await;
    let stopped = rig.supervisor.stop(id).await.expect("stop");
    assert_eq!(stopped.state, WorkerState::Stopped);
    assert!(
        rig.supervisor
            .pause(id, "worker-lead-s", false)
            .await
            .is_err()
    );
    rig.cleanup(&worker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_whose_terminal_went_away_with_the_computer_is_paused_not_failed() {
    if !crate::isolated_home(
        "workers::tests::a_worker_whose_terminal_went_away_with_the_computer_is_paused_not_failed",
    ) {
        return;
    }
    let rig = rig(HELLO_THEN_SILENT, 300);
    know_lead(&rig).await;
    let started = rig.start().await;
    let worker = rig
        .until(&started.id, "running", |w| w.state == WorkerState::Running)
        .await;
    let host = noyce_pty::load_session_record(&worker.session_id).expect("record");
    rig.cleanup(&worker).await;
    // Its last act is to write that it was stopped.
    for _ in 0..100 {
        if !noyce_pty::is_pid_alive(host.host_pid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    noyce_pty::write_exit_info(
        &worker.session_id,
        &noyce_pty::ExitInfo {
            reason: noyce_pty::ExitReason::HostLost,
            at: Utc::now().to_rfc3339(),
            resumed: false,
            resume_error: None,
            exit_code: None,
            at_start: false,
        },
    );
    let paused = rig.until(&worker.id, "paused", |w| !w.state.active()).await;
    assert_eq!(paused.state, WorkerState::Paused);
    let note = paused.pause.and_then(|it| it.note).expect("note");
    assert!(note.contains("computer restarted"), "{note}");
    assert_eq!(pings(&rig, &worker.id).await, ["paused"]);
}

#[tokio::test]
async fn a_used_up_limit_is_said_in_plain_words() {
    let mut db = Database::open_in_memory().expect("db");
    assert_eq!(used_up(&db, "codex"), None, "no reading is no limit");
    for (used, stops) in [(99.0, false), (100.0, true)] {
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: format!("q{used}"),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "q".into(),
            last_ingested_at: Utc::now(),
        };
        let reading = [quota("codex", used, QuotaWindow::FiveHour, 3)];
        db.commit_batch(&[], &[], &[], &[], &reading, &checkpoint)
            .expect("reading");
        let why = used_up(&db, "codex@wsl:Ubuntu");
        assert_eq!(why.is_some(), stops, "{used}: {why:?}");
        if let Some(why) = why {
            assert!(why.contains("5-hour limit is used up until"), "{why}");
        }
    }
    assert_eq!(used_up(&db, "claude-code"), None);
}

/// A plan of `lead-1` whose only worker has finished with a new file in its worktree.
async fn finished_plan_worker(rig: &Rig) -> (String, String, WorktreeRecord) {
    let db = &rig.supervisor.db;
    crate::lead::tests::know(&*db.lock().await, "lead-1");
    let (plan, chat) = crate::lead::tests::plan_worker(db, "lead-1", "codex").await;
    let root = rig.supervisor.host.worktrees_root();
    let branch = format!("orch/{plan}-w1");
    let tree = wt::create(&root, &rig.repo, &chat, Some(&branch))
        .await
        .expect("worktree");
    std::fs::write(Path::new(&tree.path).join("feature.txt"), "feature\n").expect("work");
    crate::orchestration::finish_in(db, &plan, "w1", tree.clone()).await;
    (plan, chat, tree)
}

/// Goes on as the background loop of plans does until `step` of the worker `id` is `state`.
async fn until_step(rig: &Rig, id: &str, step: &str, state: StepState) -> Job {
    for _ in 0..150 {
        crate::orchestration::take_steps(&rig.supervisor).await;
        if let Some(job) = rig.supervisor.job(id).await
            && job.step(step) == state
        {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let job = rig.supervisor.job(id).await;
    unreachable!("timed out waiting for {step} {state:?}: {job:?}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_worker_gets_checks_pull_request_and_merge_like_a_one_task_worker() {
    if !crate::isolated_home(
        "workers::tests::a_plan_worker_gets_checks_pull_request_and_merge_like_a_one_task_worker",
    ) {
        return;
    }
    let rig = rig("exit 0", 300);
    rig.settings(|s| s.checks_command = "exit 0".into()).await;
    let (plan, chat, tree) = finished_plan_worker(&rig).await;
    let id = plan_key(&plan, "w1");
    until_step(&rig, &id, "checks", StepState::Passed).await;
    let db = &rig.supervisor.db;
    // What leaves the computer is the person's step, whoever leads the worker.
    for step in ["pr", "merge"] {
        let ask = json!({"type": "workers_step", "lead_id": "lead-1", "plan_id": plan, "worker_id": "w1", "step": step});
        assert_eq!(remote_command(db, &ask).await["message"], PERSONS_STEP);
    }
    for _ in 0..3 {
        crate::orchestration::take_steps(&rig.supervisor).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rig.forge.created.lock().expect("created").is_empty());
    let early = rig.supervisor.click(&id, "merge").await;
    assert!(early.expect_err("no pull request").contains("first"));

    rig.supervisor.click(&id, "pr").await.expect("pr click");
    let job = until_step(&rig, &id, "pr", StepState::Passed).await;
    assert_eq!(job.pr_number, Some(7));
    assert_eq!(job.title, "First");
    assert_eq!(
        *rig.forge.created.lock().expect("created"),
        std::slice::from_ref(&tree.branch)
    );
    assert!(rig.forge.merged.lock().expect("merged").is_empty());
    rig.supervisor
        .click(&id, "merge")
        .await
        .expect("merge click");
    until_step(&rig, &id, "merge", StepState::Passed).await;
    assert_eq!(*rig.forge.merged.lock().expect("merged"), vec![7]);
    assert!(!Path::new(&tree.path).exists(), "its worktree is gone");
    let guard = db.lock().await;
    assert!(guard.chat_presentation(&chat).expect("chat").1, "archived");
    let mine = crate::lead::mine(&guard, "lead-1", Some(&plan), Some("w1")).expect("mine");
    assert_eq!(mine[0].closed, Some(MERGED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_worker_is_merged_unasked_only_for_a_chat_that_allows_it() {
    if !crate::isolated_home(
        "workers::tests::a_plan_worker_is_merged_unasked_only_for_a_chat_that_allows_it",
    ) {
        return;
    }
    let rig = rig("exit 0", 300);
    rig.settings(|s| s.checks_command = "exit 0".into()).await;
    let (plan, _, _) = finished_plan_worker(&rig).await;
    let id = plan_key(&plan, "w1");
    let db = &rig.supervisor.db;
    // Nothing starts unasked while the plan is paused.
    assert!(
        crate::orchestration::hold(db, "lead-1", Some(&plan), true)
            .await
            .is_ok_and(|held| !held),
        "a finished plan has nothing to hold back"
    );
    until_step(&rig, &id, "checks", StepState::Passed).await;
    let allow =
        |on: bool| json!({"type": "workers_auto_merge", "lead_id": "lead-1", "enabled": on});
    assert_eq!(remote_command(db, &allow(true)).await["enabled"], true);
    until_step(&rig, &id, "merge", StepState::Passed).await;
    assert_eq!(*rig.forge.merged.lock().expect("merged"), vec![7]);
    let _ = remote_command(db, &allow(false)).await;
    assert!(!rig.supervisor.auto("lead-1").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_done_unasked_for_plan_workers_from_before_the_steps() {
    if !crate::isolated_home(
        "workers::tests::nothing_is_done_unasked_for_plan_workers_from_before_the_steps",
    ) {
        return;
    }
    let rig = rig("exit 0", 300);
    rig.settings(|s| {
        s.checks_command = "exit 0".into();
        s.auto_merge_leads = vec!["lead-1".into()];
    })
    .await;
    let (plan, _, _) = finished_plan_worker(&rig).await;
    let id = plan_key(&plan, "w1");
    // As such a worker was stored: no steps, and its worktree only in Noyce's own notes.
    let forget = |w: Steps<'_>| w.list.clear();
    rig.supervisor.steps(&id, forget).await.expect("worker");
    for _ in 0..3 {
        crate::orchestration::take_steps(&rig.supervisor).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rig.supervisor.job(&id).await.expect("job").steps.is_empty());
    // Asked for, the checks run there too.
    rig.supervisor.rerun_checks(&id).await.expect("checks");
    until_step(&rig, &id, "checks", StepState::Passed).await;
}
