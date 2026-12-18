//! Preparation tests against a local bare repository standing in for the remote.

use super::*;
use std::process::Command as StdCommand;
use std::sync::atomic::AtomicUsize;

const TOKEN: &str = "tok-SECRET-9f3a7c";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "init.defaultBranch=main", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn file_url(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    format!("file:///{}", raw.trim_start_matches('/'))
}

/// A bare "remote" with `main` and `feature`, and a working copy that pushes to it.
struct Fixture {
    dir: tempfile::TempDir,
    url: String,
    work: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let bare = dir.path().join("remotes").join("acme").join("widgets.git");
        std::fs::create_dir_all(&bare).expect("bare dir");
        git(&bare, &["init", "--bare", "-b", "main"]);
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).expect("work dir");
        git(&work, &["init", "-b", "main"]);
        std::fs::write(work.join("README.md"), "hello\n").expect("write");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", "first"]);
        git(&work, &["checkout", "-b", "feature"]);
        std::fs::write(work.join("feature.txt"), "feature\n").expect("write");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", "feature"]);
        git(&work, &["checkout", "main"]);
        let url = file_url(&bare);
        git(&work, &["remote", "add", "origin", &url]);
        git(&work, &["push", "origin", "main", "feature"]);
        Self { dir, url, work }
    }

    fn push_feature_commit(&self, file: &str) {
        git(&self.work, &["checkout", "feature"]);
        std::fs::write(self.work.join(file), "more\n").expect("write");
        git(&self.work, &["add", "."]);
        git(&self.work, &["commit", "-m", "more"]);
        git(&self.work, &["push", "origin", "feature"]);
        git(&self.work, &["checkout", "main"]);
    }
}

#[derive(Default)]
struct FakeHost {
    launched: std::sync::Mutex<Vec<WorktreeRecord>>,
    fail_launch: AtomicBool,
    hold_agent: AtomicBool,
    agent_calls: AtomicUsize,
    gate: tokio::sync::Notify,
    /// The person has not chosen a trust level for any project yet.
    no_trust: AtomicBool,
    /// Clones noted for project trust.
    cloned: std::sync::Mutex<Vec<PathBuf>>,
}

impl PrepHost for FakeHost {
    fn credential<'a>(
        &'a self,
        _spec: &'a PrepSpec,
    ) -> BoxFuture<'a, Result<Option<GitCred>, String>> {
        Box::pin(async {
            Ok(Some(GitCred {
                username: "x-access-token".into(),
                token: TOKEN.into(),
                host: "github.com".into(),
            }))
        })
    }

    fn agent_ready<'a>(
        &'a self,
        _spec: &'a PrepSpec,
        _root: &'a Path,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.agent_calls.fetch_add(1, Ordering::SeqCst);
            if self.hold_agent.load(Ordering::SeqCst) {
                self.gate.notified().await;
            }
            Ok("ready".into())
        })
    }

    fn launch<'a>(
        &'a self,
        _spec: &'a PrepSpec,
        record: &'a WorktreeRecord,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            if self.fail_launch.load(Ordering::SeqCst) {
                return Err("The agent could not be started: test failure.".into());
            }
            self.launched.lock().expect("lock").push(record.clone());
            Ok(json!({"session_id": record.session_id}))
        })
    }

    fn trust_chosen(&self, _path: &Path) -> bool {
        !self.no_trust.load(Ordering::SeqCst)
    }

    fn note_clone<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, ()> {
        self.cloned.lock().expect("lock").push(path.to_path_buf());
        Box::pin(async {})
    }
}

fn env_in(dir: &Path, host: Arc<FakeHost>) -> PrepEnv {
    PrepEnv {
        local_root: dir.join("repos"),
        worktree_root: dir.join("worktrees"),
        state_dir: dir.join("state"),
        allow_local_urls: true,
        host,
    }
}

fn spec(url: &str, branch: Option<&str>) -> PrepSpec {
    spec_from_request(
        &json!({
            "provider": "github",
            "clone_url": url,
            "full_name": "acme/widgets",
            "branch": branch,
            "agent": "codex",
        }),
        "default",
        false,
        true,
    )
    .expect("spec")
}

async fn wait(env: &PrepEnv, id: &str) -> PrepRecord {
    for _ in 0..1200 {
        let record = status(env, id).expect("known");
        if record.phase != Phase::Running {
            return record;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let record = status(env, id).expect("known");
    assert_ne!(record.phase, Phase::Running, "preparation did not finish");
    record
}

fn assert_no_token(path: &Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("read dir").flatten() {
            assert_no_token(&entry.path());
        }
    } else if let Ok(raw) = std::fs::read(path) {
        assert!(
            !String::from_utf8_lossy(&raw).contains(TOKEN),
            "token found in {}",
            path.display()
        );
    }
}

async fn wait_for_question(env: &PrepEnv, id: &str) -> PrepRecord {
    for _ in 0..1200 {
        let record = status(env, id).expect("known");
        if record.waiting_trust.is_some() || record.phase != Phase::Running {
            return record;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    status(env, id).expect("known")
}

/// A repository chat asks the project trust question like a folder chat: the launch waits for
/// the answer, then goes on; cancelling there starts nothing.
#[tokio::test]
async fn a_new_project_waits_for_the_trust_question_before_the_launch() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    host.no_trust.store(true, Ordering::SeqCst);
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let mut asking = spec(&fx.url, None);
    asking.ask_trust = true;

    let held = wait_for_question(&env, &start(&env, asking.clone()).id).await;
    let folder = held.waiting_trust.clone().expect("asks before launch");
    assert_eq!(Some(folder.as_str()), held.clone_path.as_deref());
    assert_eq!(held.phase, Phase::Running);
    assert!(
        host.launched.lock().expect("lock").is_empty(),
        "nothing starts before the answer"
    );
    proceed(&env, &held.id).expect("known");
    let done = wait(&env, &held.id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    assert!(done.waiting_trust.is_none());
    assert_eq!(host.launched.lock().expect("lock").len(), 1);

    let again = wait_for_question(&env, &start(&env, asking).id).await;
    assert!(again.waiting_trust.is_some());
    cancel(&env, &again.id).expect("known");
    let stopped = wait(&env, &again.id).await;
    assert_eq!(stopped.phase, Phase::Canceled);
    assert_eq!(
        host.launched.lock().expect("lock").len(),
        1,
        "a cancelled question starts nothing"
    );

    // Once a level covers the project, or the console cannot ask, nothing waits.
    host.no_trust.store(false, Ordering::SeqCst);
    let mut chosen = spec(&fx.url, None);
    chosen.ask_trust = true;
    assert_eq!(wait(&env, &start(&env, chosen).id).await.phase, Phase::Done);
}

#[tokio::test]
async fn prepares_clone_fetch_worktree_and_launch_without_leaking_the_token() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let started = start(&env, spec(&fx.url, Some("feature")));
    assert_eq!(started.phase, Phase::Running);
    let done = wait(&env, &started.id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    assert!(done.steps.iter().all(|s| s.state == StepState::Done));
    let clone = PathBuf::from(done.clone_path.as_deref().expect("clone path"));
    assert!(
        clone.ends_with(Path::new("acme").join("widgets")),
        "{}",
        clone.display()
    );
    assert!(clone.starts_with(env.local_root.as_path()));

    let launched = host.launched.lock().expect("lock").clone();
    assert_eq!(launched.len(), 1);
    let tree = &launched[0];
    assert_eq!(tree.session_id, done.session_id);
    assert_eq!(tree.base_branch, "feature");
    assert!(
        Path::new(&tree.cwd).join("feature.txt").is_file(),
        "worktree has the branch"
    );
    assert_eq!(done.to_json()["session_id"], json!(done.session_id));
    // The clone the person picked is noted for project trust (its folder question).
    assert_eq!(
        *host.cloned.lock().expect("lock"),
        std::slice::from_ref(&clone)
    );

    // The token went nowhere on disk: not .git/config, not the remote URL, not the records.
    let origin = git(&clone, &["config", "--get", "remote.origin.url"]);
    assert_eq!(origin, fx.url);
    assert!(!origin.contains(TOKEN));
    assert_no_token(&clone.join(".git"));
    assert_no_token(&env.state_dir);
    assert!(!serde_json::to_string(&done).expect("json").contains(TOKEN));
    // No partial folder is left behind.
    let parent = clone.parent().expect("parent");
    let leftovers: Vec<_> = std::fs::read_dir(parent)
        .expect("read")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("noyce-partial"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn the_token_reaches_git_only_through_the_environment() {
    let cred = GitCred {
        username: "x-access-token".into(),
        token: TOKEN.into(),
        host: "github.com".into(),
    };
    let argv = git_argv(
        &["clone", "--", "https://github.com/acme/widgets.git", "w"],
        Some(&cred),
    );
    assert!(argv.iter().all(|a| !a.contains(TOKEN)), "argv: {argv:?}");
    assert!(argv.iter().all(|a| !a.contains("x-access-token")));
    assert_eq!(argv[0], "-c");
    assert_eq!(argv[1], "credential.helper=");
    // Git itself asks the helper and gets the token from the environment.
    let dir = tempfile::tempdir().expect("tempdir");
    let mut child = StdCommand::new("git")
        .args(git_argv(&["credential", "fill"], Some(&cred)))
        .envs(cred_env(&cred))
        .env("GIT_TERMINAL_PROMPT", "0")
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("git credential");
    {
        use std::io::Write as _;
        let mut stdin = child.stdin.take().expect("stdin");
        stdin
            .write_all(b"protocol=https\nhost=github.com\npath=acme/widgets.git\n\n")
            .expect("write");
    }
    let out = child.wait_with_output().expect("output");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains(&format!("password={TOKEN}")), "{text}");
    assert!(text.contains("username=x-access-token"), "{text}");
    // Without the environment there is nothing to hand over.
    let output = clean_output(
        &format!("fatal: https://x:{TOKEN}@github.com/a/b {TOKEN}"),
        Some(TOKEN),
    );
    assert!(!output.contains(TOKEN), "{output}");
    assert!(output.contains("***@github.com"), "{output}");
}

/// Git asks the helper again after a redirect, and for any other remote or submodule host.
/// Only HTTPS on the token's own host gets an answer.
#[test]
fn the_helper_hands_the_token_only_to_its_own_host_over_https() {
    let cred = GitCred {
        username: "x-access-token".into(),
        token: TOKEN.into(),
        host: "github.com".into(),
    };
    let fill = |input: &str| {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut child = StdCommand::new("git")
            .args(git_argv(&["credential", "fill"], Some(&cred)))
            .envs(cred_env(&cred))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .current_dir(dir.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("git credential");
        {
            use std::io::Write as _;
            let mut stdin = child.stdin.take().expect("stdin");
            stdin.write_all(input.as_bytes()).expect("write");
        }
        String::from_utf8_lossy(&child.wait_with_output().expect("output").stdout).into_owned()
    };
    assert!(fill("protocol=https\nhost=github.com\npath=a/b.git\n\n").contains(TOKEN));
    for other in [
        "protocol=https\nhost=evil.example\npath=a/b.git\n\n",
        "protocol=https\nhost=github.com.evil.example\n\n",
        "protocol=http\nhost=github.com\npath=a/b.git\n\n",
    ] {
        assert!(!fill(other).contains(TOKEN), "{other}");
    }
}

/// Issue 695: a clone the person made themselves, found where Noyce would clone, is reused but
/// never noted, so its agents' folder question is never answered for the person.
#[tokio::test]
async fn a_folder_already_there_is_reused_but_never_noted_as_noyces_clone() {
    let fx = Fixture::new();
    let first = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&first));
    let done = wait(&env, &start(&env, spec(&fx.url, None)).id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    let path = PathBuf::from(done.clone_path.expect("clone"));
    // The person's own clone in that place, made without Noyce.
    std::fs::remove_dir_all(&path).expect("remove");
    git(
        path.parent().expect("parent"),
        &["clone", &fx.url, &path.to_string_lossy()],
    );
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let again = wait(&env, &start(&env, spec(&fx.url, None)).id).await;
    assert_eq!(again.phase, Phase::Done, "{:?}", again.error);
    assert_eq!(
        again.clone_path.as_deref(),
        Some(path.to_string_lossy().as_ref())
    );
    assert!(host.cloned.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn reuses_a_matching_clone_and_keeps_dirty_work_and_branches() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let first = wait(&env, &start(&env, spec(&fx.url, Some("feature"))).id).await;
    assert_eq!(first.phase, Phase::Done, "{:?}", first.error);
    let clone = PathBuf::from(first.clone_path.expect("clone"));
    // The person works in the clone: a dirty tracked file, an untracked file, their own branch.
    std::fs::write(clone.join("README.md"), "my edit\n").expect("edit");
    std::fs::write(clone.join("scratch.txt"), "mine\n").expect("untracked");
    git(&clone, &["branch", "mine"]);
    let head_before = git(&clone, &["rev-parse", "HEAD"]);
    let mine_before = git(&clone, &["rev-parse", "mine"]);
    fx.push_feature_commit("second.txt");

    let second = wait(&env, &start(&env, spec(&fx.url, Some("feature"))).id).await;
    assert_eq!(second.phase, Phase::Done, "{:?}", second.error);
    assert_eq!(
        second.clone_path.as_deref(),
        Some(clone.to_string_lossy().as_ref())
    );
    let clone_step = second
        .steps
        .iter()
        .find(|s| s.id == StepId::Clone)
        .expect("step");
    assert!(
        clone_step.detail.contains("Reusing"),
        "{}",
        clone_step.detail
    );
    assert_eq!(
        std::fs::read_to_string(clone.join("README.md")).expect("read"),
        "my edit\n"
    );
    assert!(clone.join("scratch.txt").is_file());
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(git(&clone, &["rev-parse", "mine"]), mine_before);
    // Issue 695: a folder Noyce found and reused is never noted as its clone (only the first
    // run, which cloned it, noted it).
    assert_eq!(
        *host.cloned.lock().expect("lock"),
        std::slice::from_ref(&clone)
    );
    let launched = host.launched.lock().expect("lock").clone();
    assert!(
        Path::new(&launched[1].cwd).join("second.txt").is_file(),
        "new commit fetched"
    );
    assert!(
        !Path::new(&launched[0].cwd).join("second.txt").exists(),
        "first chat untouched"
    );
}

#[tokio::test]
async fn a_folder_holding_other_files_is_left_alone() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let segments = parse_clone_url(&fx.url, true).expect("url");
    let mut taken = env.local_root.clone();
    for part in &segments {
        taken.push(part);
    }
    std::fs::create_dir_all(&taken).expect("taken");
    std::fs::write(taken.join("notes.txt"), "keep me\n").expect("notes");
    // The next name holds a clone of another repository.
    let other = taken.with_file_name("widgets-2");
    std::fs::create_dir_all(&other).expect("other");
    git(&other, &["init", "-b", "main"]);
    git(
        &other,
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/else/where.git",
        ],
    );

    let done = wait(&env, &start(&env, spec(&fx.url, None)).id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    let clone = PathBuf::from(done.clone_path.expect("clone"));
    assert_eq!(clone, taken.with_file_name("widgets-3"));
    assert_eq!(
        std::fs::read_to_string(taken.join("notes.txt")).expect("notes"),
        "keep me\n"
    );
    assert_eq!(
        git(&other, &["config", "--get", "remote.origin.url"]),
        "https://example.com/else/where.git"
    );
    assert_eq!(
        done.branch.as_deref(),
        Some("main"),
        "default branch when none was chosen"
    );
    let detail = &done
        .steps
        .iter()
        .find(|s| s.id == StepId::Clone)
        .expect("step")
        .detail;
    assert!(detail.contains("left it alone"), "{detail}");
}

#[tokio::test]
async fn concurrent_starts_share_one_clone() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let a = start(&env, spec(&fx.url, Some("main")));
    let b = start(&env, spec(&fx.url, Some("feature")));
    let (a, b) = tokio::join!(wait(&env, &a.id), wait(&env, &b.id));
    assert_eq!(a.phase, Phase::Done, "{:?}", a.error);
    assert_eq!(b.phase, Phase::Done, "{:?}", b.error);
    assert_eq!(a.clone_path, b.clone_path);
    assert_ne!(a.session_id, b.session_id);
    assert_ne!(a.worktree_path, b.worktree_path);
    let clone = PathBuf::from(a.clone_path.expect("clone"));
    assert!(
        !clone.with_file_name("widgets-2").exists(),
        "no second clone"
    );
}

#[tokio::test]
async fn cancel_stops_and_retry_finishes() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    host.hold_agent.store(true, Ordering::SeqCst);
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let started = start(&env, spec(&fx.url, Some("main")));
    for _ in 0..200 {
        if host.agent_calls.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    cancel(&env, &started.id).expect("cancel");
    let stopped = wait(&env, &started.id).await;
    assert_eq!(stopped.phase, Phase::Canceled);
    let agent = stopped
        .steps
        .iter()
        .find(|s| s.id == StepId::Agent)
        .expect("step");
    assert_eq!(agent.state, StepState::Canceled);
    assert!(stopped.clone_path.is_none(), "nothing was cloned");
    assert!(host.launched.lock().expect("lock").is_empty());

    host.hold_agent.store(false, Ordering::SeqCst);
    let again = retry(&env, &started.id).expect("retry");
    assert_eq!(again.attempts, 2);
    let done = wait(&env, &started.id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    assert_eq!(host.launched.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn a_stale_partial_clone_is_replaced() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let segments = parse_clone_url(&fx.url, true).expect("url");
    let mut parent = env.local_root.clone();
    for part in &segments[..segments.len() - 1] {
        parent.push(part);
    }
    let stale = parent.join(".widgets.noyce-partial-prep-1");
    std::fs::create_dir_all(stale.join(".git")).expect("stale");
    let done = wait(&env, &start(&env, spec(&fx.url, None)).id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    assert!(!stale.exists());
}

#[tokio::test]
async fn retry_after_a_failed_launch_reuses_the_clone() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    host.fail_launch.store(true, Ordering::SeqCst);
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let started = start(&env, spec(&fx.url, Some("feature")));
    let failed = wait(&env, &started.id).await;
    assert_eq!(failed.phase, Phase::Failed);
    let launch = failed
        .steps
        .iter()
        .find(|s| s.id == StepId::Launch)
        .expect("step");
    assert_eq!(launch.state, StepState::Failed);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|e| e.contains("test failure"))
    );
    assert!(
        failed.worktree_path.is_none(),
        "the unused worktree was removed"
    );
    let clone = failed.clone_path.clone().expect("clone kept");

    host.fail_launch.store(false, Ordering::SeqCst);
    retry(&env, &started.id).expect("retry");
    let done = wait(&env, &started.id).await;
    assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
    assert_eq!(done.clone_path.as_deref(), Some(clone.as_str()));
    assert_eq!(done.session_id, failed.session_id);
    let detail = &done
        .steps
        .iter()
        .find(|s| s.id == StepId::Clone)
        .expect("step")
        .detail;
    assert!(detail.contains("Reusing"), "{detail}");
}

#[tokio::test]
async fn lost_access_and_missing_branches_are_explained() {
    let fx = Fixture::new();
    let host = Arc::new(FakeHost::default());
    let env = env_in(fx.dir.path(), Arc::clone(&host));
    let gone = file_url(&fx.dir.path().join("remotes").join("acme").join("gone.git"));
    let failed = wait(&env, &start(&env, spec(&gone, None)).id).await;
    assert_eq!(failed.phase, Phase::Failed);
    let message = failed.error.clone().unwrap_or_default();
    assert!(
        message.contains("did not let this sign-in read"),
        "{message}"
    );
    assert!(message.contains("press Retry"), "{message}");
    assert!(failed.clone_path.is_none());
    let clone = failed
        .steps
        .iter()
        .find(|s| s.id == StepId::Clone)
        .expect("step");
    assert_eq!(clone.state, StepState::Failed);
    assert!(!clone.output.contains(TOKEN));

    let missing = wait(&env, &start(&env, spec(&fx.url, Some("nope"))).id).await;
    assert_eq!(missing.phase, Phase::Failed);
    let message = missing.error.unwrap_or_default();
    assert!(message.contains("The branch nope is not on"), "{message}");
}

#[tokio::test]
async fn a_preparation_cut_short_by_a_restart_reads_as_stopped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let host = Arc::new(FakeHost::default());
    let env = env_in(dir.path(), host);
    let mut record = PrepRecord::new(
        "prep-restart-1".into(),
        spec("https://github.com/acme/widgets.git", None),
    );
    if let Some(step) = record.step_mut(StepId::Clone) {
        step.state = StepState::Running;
    }
    save(&env.state_dir, &record);
    let loaded = status(&env, "prep-restart-1").expect("loaded from disk");
    assert_eq!(loaded.phase, Phase::Failed);
    assert!(
        loaded
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Press Retry"))
    );
    assert!(status(&env, "../escape").is_none());
}

#[test]
fn clone_addresses_are_checked() {
    assert_eq!(
        parse_clone_url("https://github.com/Acme/Widgets.git", false).expect("https"),
        vec!["github.com", "Acme", "Widgets"]
    );
    assert_eq!(
        parse_clone_url("git@gitlab.example.com:group/sub/app.git", false).expect("scp"),
        vec!["gitlab.example.com", "group", "sub", "app"]
    );
    assert_eq!(
        parse_clone_url("ssh://git@git.corp:2222/team/app", false).expect("ssh"),
        vec!["git.corp-2222", "team", "app"]
    );
    for bad in [
        "https://user:secret@github.com/a/b.git",
        "https://user@github.com/a/b.git",
        "http://github.com/a/b.git",
        "ext::sh -c touch% /tmp/x",
        "-uhttps://github.com/a/b",
        "file:///tmp/a/b.git",
        "C:/Users/me/repo",
        "https://github.com/",
        "https://github.com/../..",
        "",
    ] {
        assert!(
            parse_clone_url(bad, false).is_err(),
            "{bad} should be refused"
        );
    }
    assert!(same_remote(
        "https://github.com/acme/widgets.git",
        "git@github.com:acme/widgets"
    ));
    assert!(!same_remote(
        "https://github.com/acme/widgets.git",
        "https://github.com/acme/other.git"
    ));
}

#[test]
fn request_fields_are_validated() {
    let err =
        spec_from_request(&json!({"agent": "codex"}), "default", false, false).expect_err("url");
    assert!(err.contains("clone URL"));
    let err = spec_from_request(
        &json!({"clone_url": "https://github.com/a/b.git", "provider": "linear", "agent": "codex"}),
        "default",
        false,
        false,
    )
    .expect_err("provider");
    assert!(err.contains("GitHub, GitLab or Bitbucket"));
    let ok = spec_from_request(
        &json!({"clone_url": "https://git.example.org/a/b.git", "agent": "codex", "distro": "Ubuntu"}),
        "default",
        true,
        false,
    )
    .expect("manual");
    assert_eq!(ok.provider, None);
    assert_eq!(ok.display, "a/b");
    assert!(ok.remote_origin);
}
