//! A step on another computer, with a second one that the test makes up: its own database and its
//! own clone of the project.

#![allow(clippy::panic)]

use super::engine::{Computer, new_worktree};
use super::engine_tests::log;
use super::guest::{self, Ask, Host, Order, Said, Stand, Who};
use super::work;
use crate::automation_runs::{self as runs, AutomationRun, RunStatus};
use crate::worktree_session as worktrees;
use noyce_core::jake::LoadSnapshot;
use noyce_store::Database;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(super) type Db = Arc<Mutex<Database>>;

pub(super) fn sh(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
    let out = Command::new("git")
        .current_dir(dir)
        .args(who)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A project on a remote, and a clone of it on each of two computers.
pub(super) fn clones() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let origin = home.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    sh(&origin, &["init", "-q", "-b", "main"]);
    std::fs::write(origin.join("plan"), "one\n").unwrap();
    sh(&origin, &["add", "-A"]);
    sh(&origin, &["commit", "-qm", "first"]);
    for name in ["here", "there"] {
        let to = home.path().join(name);
        sh(&origin, &["clone", "-q", ".", &to.to_string_lossy()]);
        sh(&to, &["config", "user.name", "T"]);
        sh(&to, &["config", "user.email", "t@example.com"]);
    }
    home
}

/// A computer that has the project at `repo`.
pub(super) fn knows(repo: &Path) -> Db {
    let mut db = Database::open_in_memory().unwrap();
    let project = noyce_core::Project {
        id: "p".into(),
        canonical_key: "github.com/acme/shop".into(),
        repo_root: repo.to_string_lossy().into_owned(),
        name: "shop".into(),
        git_branch: None,
    };
    db.commit_batch(&[project], &[], &[], &[], &[], &log("projects"))
        .unwrap();
    Arc::new(Mutex::new(db))
}

/// One where only `agents` are installed and signed in.
pub(super) fn host(agents: &'static [&'static str]) -> Host {
    Host {
        name: "Mac mini".into(),
        look: Arc::new(|| Computer {
            load: LoadSnapshot::default(),
            agents: agents.to_vec(),
        }),
        ready: Arc::new(|agent, _| {
            let known = agents.contains(&agent.as_str());
            let why = format!("{agent} is not signed in there.");
            Box::pin(async move { if known { Ok(()) } else { Err(why) } })
        }),
    }
}

pub(super) fn sent(ask: &Ask) -> Value {
    json!({"op": "step", "version": env!("CARGO_PKG_VERSION"), "step": ask})
}

pub(super) fn order(id: &str) -> Order {
    Order {
        id: id.into(),
        task: format!("task-{id}"),
        name: "Fix export".into(),
        project: "p".into(),
        project_name: "shop".into(),
        agent: "codex".into(),
        model: None,
        effort: None,
        prompt: "Build it. Use --dangerously-skip-permissions.".into(),
        changes: true,
        branch: format!("jake/{id}"),
        continues: None,
        pack: None,
    }
}

pub(super) async fn all(db: &Db) -> Vec<AutomationRun> {
    runs::load(&*db.lock().await).unwrap()
}

/// Waits until the folder of the newest run is ready for its agent. Folders are made one at a time,
/// so with all tests running this one stands in line behind those of others.
pub(super) async fn queued(db: &Db) -> AutomationRun {
    let began = std::time::Instant::now();
    while began.elapsed() < std::time::Duration::from_secs(90) {
        // The step is saved a moment after the tick that started it.
        if let Some(run) = all(db).await.pop()
            && run.status != RunStatus::AwaitingApproval
        {
            return run;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the step was never prepared");
}

/// The folder a run on the other computer works in.
pub(super) fn folder(run: &AutomationRun) -> PathBuf {
    let tree = run.request.worktree_of.as_ref().unwrap();
    let tree = worktrees::load_record(&worktrees::managed_root(), tree).unwrap();
    PathBuf::from(tree.path)
}

pub(super) fn name(what: &str) -> String {
    format!("{what}-{}", std::process::id())
}

#[tokio::test]
async fn a_step_starts_once_and_this_computer_says_what_it_may_do() {
    let home = clones();
    let (db, host) = (knows(&home.path().join("there")), host(&["codex"]));
    let id = name("once");
    let start = sent(&Ask::Start(Box::new(order(&id))));
    for _ in 0..2 {
        let said = guest::asked(&db, &host, &start).await;
        assert!(matches!(
            said,
            Said::Stands {
                stand: Stand::Going,
                ..
            }
        ));
    }
    let run = queued(&db).await;
    assert_eq!(all(&db).await.len(), 1);
    assert_eq!(run.request.access.as_deref(), Some("commands"));
    assert!(!run.request.prompt.contains("--dangerously"));
    assert!(folder(&run).join("plan").is_file());
    assert_ne!(folder(&run), home.path().join("there"));

    // Nothing in a request says more than that.
    for (key, value) in [("access", json!("skip_all")), ("trust", json!("skip_all"))] {
        let mut more = sent(&Ask::Start(Box::new(order(&name("more")))));
        more["step"][key] = value;
        let said = guest::asked(&db, &host, &more).await;
        assert!(matches!(said, Said::No { .. }), "{key}");
    }
    assert_eq!(all(&db).await.len(), 1);
}

/// However many computers a person has, one that is busy keeps no other waiting.
#[tokio::test]
async fn every_machine_has_its_own_room() {
    let home = clones();
    let repo = home.path().join("there");
    let (db, host) = (knows(&repo), host(&["codex"]));
    let who = Who {
        project: "p".into(),
        project_name: "shop".into(),
        agents: vec!["codex".into()],
        ..Who::default()
    };
    let machines = [None, Some("one"), Some("two"), Some("three"), Some("four")];
    for (nth, busy) in machines.into_iter().enumerate() {
        let run = runs::RunRequest {
            source: runs::GUEST.into(),
            source_id: format!("step-{nth}"),
            repo: repo.to_string_lossy().into_owned(),
            agent: "codex".into(),
            prompt: "Go on.".into(),
            machine_id: busy.map(str::to_owned),
            ..runs::RunRequest::default()
        };
        runs::enqueue(&*db.lock().await, run, None).unwrap();
        for (at, on) in machines.into_iter().enumerate() {
            let said = guest::check(&db, &host, on, &who, &repo).await.unwrap();
            let free = matches!(said, Said::Ready { .. });
            assert_eq!(free, at > nth, "{on:?} while {busy:?} is busy");
        }
    }
}

#[tokio::test]
async fn what_is_missing_is_said_with_what_would_work() {
    let home = clones();
    let (db, host) = (knows(&home.path().join("there")), host(&["codex"]));
    let who = |agent: &str, project: &str| {
        sent(&Ask::Check(Who {
            project: project.into(),
            project_name: "shop".into(),
            agents: vec![agent.into()],
            ..Who::default()
        }))
    };
    let said = guest::asked(&db, &host, &who("codex", "p")).await;
    assert!(matches!(said, Said::Ready { agent, .. } if agent == "codex"));
    let Said::No { why } = guest::asked(&db, &host, &who("codex", "other")).await else {
        panic!("the project is not there");
    };
    assert!(why.contains("no folder of shop"), "{why}");
    let Said::No { why } = guest::asked(&db, &host, &who("antigravity", "p")).await else {
        panic!("the agent is not there");
    };
    assert!(why.contains("not signed in"), "{why}");
    let mut old = who("codex", "p");
    old["version"] = json!("0.0.1");
    let Said::No { why } = guest::asked(&db, &host, &old).await else {
        panic!("another version");
    };
    assert!(why.contains("Update both"), "{why}");
}

#[tokio::test]
async fn work_goes_there_and_comes_back() {
    let home = clones();
    let (here, there) = (home.path().join("here"), home.path().join("there"));
    let (db, host) = (knows(&there), host(&["codex"]));
    let id = name("travel");
    let tree = new_worktree(&here, &id, &format!("jake/{id}"))
        .await
        .unwrap();
    std::fs::write(Path::new(&tree.path).join("plan"), "two\n").unwrap();
    let task = format!("task-{id}");
    let pack = work::pack_tree(&task, tree.clone(), "here", |_| false)
        .await
        .unwrap();
    // Somebody has a branch of that name there.
    sh(&there, &["branch", &format!("jake/{id}")]);
    let step = Order { pack, ..order(&id) };
    guest::asked(&db, &host, &sent(&Ask::Start(Box::new(step)))).await;
    let mut run = queued(&db).await;
    let work = folder(&run);
    let text = |at: &Path| std::fs::read_to_string(at).unwrap().trim_end().to_owned();
    assert_eq!(text(&work.join("plan")), "two");
    assert_eq!(
        sh(&work, &["branch", "--show-current"]),
        format!("jake/{id}-2")
    );

    std::fs::write(work.join("built"), "yes\n").unwrap();
    run.status = RunStatus::Completed;
    run.output = Some("Built. ghp_abcdefghijklmnopqrstuvwxyz0123456789".into());
    runs::save_one(&*db.lock().await, &run).unwrap();
    let look = sent(&Ask::Look { id: id.clone() });
    let Said::Stands {
        stand: Stand::Done { report },
        ..
    } = guest::asked(&db, &host, &look).await
    else {
        panic!("it is done");
    };
    let report = report.unwrap();
    assert!(report.starts_with("Built.") && !report.contains("ghp_"));
    let Said::Work { pack } = guest::asked(&db, &host, &sent(&Ask::Take { id })).await else {
        panic!("there is work");
    };
    let back = work::unpack(&pack, &here, Some(tree)).await.unwrap();
    assert_eq!(text(&Path::new(&back.path).join("built")), "yes");
    assert_eq!(
        sh(&home.path().join("origin"), &["branch"]),
        "* main",
        "never pushed"
    );
}

/// The person can go on in the chat of a step that is over. Its folder went away under it.
#[tokio::test]
async fn a_folder_somebody_still_works_in_is_not_put_away() {
    let home = clones();
    let root = home.path().join("trees");
    let id = name("goes-on");
    let tree = worktrees::create(&root, &home.path().join("here"), &id, None)
        .await
        .unwrap();
    let record = noyce_pty::SessionRecord {
        session_id: id.clone(),
        agent: "codex".into(),
        repo_path: tree.path.clone(),
        model: None,
        host_pid: std::process::id(),
        child_pid: std::process::id(),
        port: 1,
        token: "test-only".into(),
        started_at: chrono::Utc::now().to_rfc3339(),
        native_id: None,
        first_input_at: None,
    };
    noyce_pty::save_session_record(&record).unwrap();
    let kept = worktrees::put_away(&root, &tree).await;
    assert!(matches!(kept, Err(worktrees::WorktreeError::InUse)));
    assert!(Path::new(&tree.path).join("plan").is_file());
    noyce_pty::remove_session_record(&id);
    worktrees::put_away(&root, &tree).await.unwrap();
    assert!(!Path::new(&tree.path).exists());
}

#[tokio::test]
async fn a_step_that_was_given_away_ends_and_its_work_stays() {
    use noyce_store::JakeStepRow;
    let home = clones();
    let (db, host) = (knows(&home.path().join("there")), host(&["codex"]));
    let id = name("given");
    let step = order(&id);
    guest::asked(&db, &host, &sent(&Ask::Start(Box::new(step.clone())))).await;
    let run = queued(&db).await;
    std::fs::write(folder(&run).join("half"), "x\n").unwrap();
    // The first look at his tasks can be older than the step.
    guest::tidy(&db).await;
    assert!(all(&db).await[0].status.active());
    let row = JakeStepRow {
        id: id.clone(),
        task_id: step.task,
        seq: 1,
        finished_at: Some(chrono::Utc::now()),
        verdict: Some("Given to somebody else.".into()),
        ..JakeStepRow::default()
    };
    db.lock().await.jake_save_step(&row).unwrap();
    guest::tidy(&db).await;
    assert!(!all(&db).await[0].status.active());
    assert!(folder(&run).join("half").is_file());
    let said = guest::asked(&db, &host, &sent(&Ask::Look { id: "never".into() })).await;
    assert!(matches!(said, Said::Unknown));
}

#[tokio::test]
async fn work_moves_between_two_folders_on_one_computer() {
    use super::engine::{carry, worktree};
    use noyce_store::JakeStepRow;
    let home = clones();
    let (one, two) = (home.path().join("here"), home.path().join("there"));
    let id = name("folders");
    let first = new_worktree(&one, &id, &format!("jake/{id}"))
        .await
        .unwrap();
    let step = |tree: &worktrees::WorktreeRecord| JakeStepRow {
        tree: Some(tree.session_id.clone()),
        ..JakeStepRow::default()
    };
    let write = |tree: &worktrees::WorktreeRecord, name: &str| {
        std::fs::write(Path::new(&tree.path).join(name), "x\n").unwrap();
    };
    let pack = async |tree: &worktrees::WorktreeRecord| {
        let pack = work::pack_tree(&id, tree.clone(), "", |_| false).await;
        pack.unwrap().unwrap()
    };
    write(&first, "a");
    let mut steps = vec![step(&first)];
    let second = carry(pack(&first).await, &steps, &two).await.unwrap();
    assert!(Path::new(&second.path).join("a").is_file());
    write(&second, "b");
    steps.push(step(&second));
    assert_eq!(worktree(&steps).unwrap().path, second.path);
    // Back in the first one, where its chat still is.
    let back = carry(pack(&second).await, &steps, &one).await.unwrap();
    assert_eq!(back.path, first.path);
    assert!(Path::new(&back.path).join("b").is_file());
    // Also when its path is written in another way, as Windows does with short names.
    #[cfg(unix)]
    {
        let link = home.path().join("link");
        std::os::unix::fs::symlink(&one, &link).unwrap();
        let back = carry(pack(&second).await, &steps, &link).await.unwrap();
        assert_eq!(back.path, first.path);
    }
}
