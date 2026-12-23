//! A step on an SSH machine. The `ssh` of these tests runs everything here, in a home of its own.

#![allow(clippy::panic)]

use super::guest::{Ask, Order, Said, Stand, Who, tidy};
use super::guest_tests::{all, clones, knows, name, order, queued, sh};
use super::{engine::new_worktree, shell, work};
use crate::automation_runs::{self as runs, RunStatus};
use crate::ssh::SshTarget;
use serde_json::json;
use std::path::Path;

fn program(at: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(at, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the test `which` again in a process of its own, where `ssh` and the home are made up.
/// `true` in that process.
fn apart(which: &str) -> bool {
    const CHILD: &str = "NOYCE_JAKE_SHELL_TEST";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    program(&bin.join("codex"), "exit 0");
    // Not every computer that runs the tests has it.
    program(&home.path().join("tmux"), "echo tmux 3.4");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("jake::shell_tests::{which}"),
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HOME", home.path())
        .env("CODEX_HOME", home.path().join(".codex"))
        .env("NOYCE_HOME", home.path().join("noyce"))
        .env("TMUX_TMPDIR", home.path())
        .env(
            "PATH",
            crate::ssh::test_ssh::local_ssh_path(home.path()).unwrap(),
        )
        .status()
        .unwrap();
    assert!(status.success());
    false
}

fn home() -> std::path::PathBuf {
    std::env::var_os("HOME").unwrap().into()
}

/// The machine, with its own clone of the project.
fn machine(origin: &Path) -> SshTarget {
    let shop = home().join("shop");
    sh(origin, &["clone", "-q", ".", &shop.to_string_lossy()]);
    serde_json::from_value(json!({
        "id": "vm", "name": "oracle-vm", "host": "lab", "cwd": shop
    }))
    .unwrap()
}

async fn knows_both(repo: &Path, target: &SshTarget) -> super::guest_tests::Db {
    let db = knows(repo);
    let targets = serde_json::to_string(&[target]).unwrap();
    db.lock()
        .await
        .conn_execute_pref("ssh_targets", &targets)
        .unwrap();
    db
}

#[tokio::test]
async fn an_ssh_machine_says_who_can_do_a_step_there() {
    if !apart("an_ssh_machine_says_who_can_do_a_step_there") {
        return;
    }
    let clones = clones();
    let target = machine(&clones.path().join("origin"));
    let db = knows_both(&clones.path().join("here"), &target).await;
    let check = async |agent: &str| {
        let who = Who {
            project: "p".into(),
            project_name: "shop".into(),
            agents: vec![agent.into()],
            ..Who::default()
        };
        shell::answer(&db, &target, Ask::Check(who)).await
    };
    let said = check("codex").await;
    assert!(matches!(said, Ok(Said::Ready { agent, .. }) if agent == "codex"));
    let Ok(Said::No { why }) = check("antigravity").await else {
        panic!("it is not there");
    };
    assert!(why.contains("oracle-vm") && why.contains("agy"), "{why}");
    // Its line is cut.
    program(&home().join("ssh"), "exit 255");
    assert!(check("codex").await.is_err());
}

#[tokio::test]
async fn work_goes_to_an_ssh_machine_and_comes_back() {
    if !apart("work_goes_to_an_ssh_machine_and_comes_back") {
        return;
    }
    let clones = clones();
    let here = clones.path().join("here");
    let target = machine(&clones.path().join("origin"));
    let db = knows_both(&here, &target).await;
    let id = name("shell");
    let tree = new_worktree(&here, &id, &format!("jake/{id}"))
        .await
        .unwrap();
    std::fs::write(Path::new(&tree.path).join("plan"), "two\n").unwrap();
    let pack = work::pack_tree(&format!("task-{id}"), tree.clone(), "", |_| false)
        .await
        .unwrap();
    // Somebody has a branch of that name there.
    sh(&home().join("shop"), &["branch", &format!("jake/{id}")]);
    let step = Order { pack, ..order(&id) };
    let ask = async |ask: Ask| shell::answer(&db, &target, ask).await;
    for _ in 0..2 {
        let said = ask(Ask::Start(Box::new(step.clone()))).await;
        let going = matches!(
            said,
            Ok(Said::Stands {
                stand: Stand::Going,
                ..
            })
        );
        assert!(going);
    }
    let mut run = queued(&db).await;
    assert_eq!(run.error, None);
    assert_eq!(all(&db).await.len(), 1);
    assert_eq!(run.request.machine_id.as_deref(), Some("vm"));
    assert_eq!(run.request.access.as_deref(), Some("commands"));
    let there = run.request.machine_tree.clone().unwrap();
    let folder = Path::new(&there.path).to_owned();
    assert!(folder.starts_with(home().join(".noyce/worktrees/checkouts")));
    assert_eq!(there.branch, format!("jake/{id}-2"));
    let text = |at: &Path| std::fs::read_to_string(at).unwrap().trim_end().to_owned();
    assert_eq!(text(&folder.join("plan")), "two");
    assert_eq!(
        text(&home().join("shop/plan")),
        "one",
        "the person's own folder"
    );

    std::fs::write(folder.join("built"), "yes\n").unwrap();
    run.status = RunStatus::Completed;
    run.output = Some("Built it.".into());
    runs::save_one(&*db.lock().await, &run).unwrap();
    let said = ask(Ask::Look { id: id.clone() }).await;
    assert!(matches!(
        said,
        Ok(Said::Stands {
            stand: Stand::Done { .. },
            ..
        })
    ));
    let Ok(Said::Work { pack }) = ask(Ask::Take { id: id.clone() }).await else {
        panic!("there is work");
    };
    let back = work::unpack(&pack, &here, Some(tree)).await.unwrap();
    assert_eq!(text(&Path::new(&back.path).join("built")), "yes");
    // Nothing of the way is left in either clone.
    for clone in [&here, &home().join("shop")] {
        let left = std::fs::read_dir(clone.join(".git")).unwrap();
        let left = left.filter(|it| {
            let name = it.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("noyce-")
        });
        assert_eq!(left.count(), 0);
    }

    // The next step of the task finds the folder there.
    let next = Order {
        id: format!("{id}/2"),
        pack: Some(*pack),
        continues: Some(id.clone()),
        ..step
    };
    ask(Ask::Start(Box::new(next))).await.unwrap();
    let mut again = queued(&db).await;
    assert_eq!(
        again.request.machine_tree.as_ref().unwrap().path,
        there.path
    );
    assert_eq!(again.request.continues.as_ref(), Some(&run.id));
    again.status = RunStatus::Completed;
    runs::save_one(&*db.lock().await, &again).unwrap();

    // The task is over, long enough ago.
    for mut run in all(&db).await {
        run.created_at = "2026-01-01T00:00:00Z".into();
        runs::save_one(&*db.lock().await, &run).unwrap();
    }
    tidy(&db).await;
    assert!(!folder.exists());
    let branches = sh(&home().join("shop"), &["branch"]);
    assert!(branches.contains(&format!("jake/{id}")), "{branches}");
}

#[tokio::test]
async fn a_step_that_only_read_on_an_ssh_machine_says_what_it_found() {
    if !apart("a_step_that_only_read_on_an_ssh_machine_says_what_it_found") {
        return;
    }
    let target: SshTarget =
        serde_json::from_value(json!({"id": "vm", "host": "lab", "cwd": "/srv"})).unwrap();
    let folder = home().join("work");
    std::fs::create_dir_all(folder.join(".noyce/automation")).unwrap();
    std::fs::write(folder.join(runs::MACHINE_REPORT), "").unwrap();
    let day = home().join(".codex/sessions/2026/12/20");
    std::fs::create_dir_all(&day).unwrap();
    let write = |file: &str, cwd: &Path, said: &str, over: bool| {
        let mut lines = vec![
            json!({"timestamp": "2026-12-20T10:00:00Z", "type": "session_meta",
                "payload": {"id": file, "cwd": cwd, "timestamp": "2026-12-20T10:00:00Z"}}),
            json!({"timestamp": "2026-12-20T10:00:05Z", "type": "response_item",
                "payload": {"type": "message", "role": "assistant",
                    "content": [{"type": "output_text", "text": "I look at it."}]}}),
            json!({"timestamp": "2026-12-20T10:00:09Z", "type": "response_item",
                "payload": {"type": "message", "role": "assistant",
                    "content": [{"type": "output_text", "text": said}]}}),
        ];
        if over {
            lines.push(
                json!({"timestamp": "2026-12-20T10:00:10Z", "type": "event_msg",
                "payload": {"type": "task_complete", "last_agent_message": said}}),
            );
        }
        let text: String = lines.iter().map(|it| format!("{it}\n")).collect();
        let file = day.join(format!("rollout-{file}.jsonl"));
        std::fs::write(&file, text).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
    };
    let last = async || shell::last_answer(&target, "codex", &folder.to_string_lossy()).await;
    let began = |at: &str| {
        let at: chrono::DateTime<chrono::Utc> = at.parse().unwrap();
        let report = std::fs::File::options()
            .write(true)
            .open(folder.join(runs::MACHINE_REPORT))
            .unwrap();
        report.set_modified(at.into()).unwrap();
    };
    began("2026-12-20T09:59:00Z");
    assert_eq!(last().await, None);
    let said = |over| {
        let text = "All good.\nVERDICT: ok".to_owned();
        Some(shell::Last { text, over })
    };
    write("b", Path::new("/somewhere/else"), "Not this one.", true);
    write("a", &folder, "All good.\nVERDICT: ok", false);
    assert_eq!(last().await, said(false), "it still works");
    write("a", &folder, "All good.\nVERDICT: ok", true);
    assert_eq!(last().await, said(true));
    // Long work: more of it than is read, with the chat's own line far before the answer.
    let file = day.join("rollout-a.jsonl");
    let short = std::fs::read_to_string(&file).unwrap();
    let (first, rest) = short.split_once('\n').unwrap();
    let noise = json!({"timestamp": "2026-12-20T10:00:01Z", "type": "event_msg",
        "payload": {"type": "agent_reasoning", "text": "x".repeat(1_000)}});
    let long = format!("{first}\n{}{rest}", format!("{noise}\n").repeat(5_000));
    std::fs::write(&file, long).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let open = std::fs::File::options().write(true).open(&file).unwrap();
    open.set_modified(later).unwrap();
    assert_eq!(last().await, said(true));
    // The same chat goes on with the next step: what it said before is no answer to that.
    began("2026-12-20T10:05:00Z");
    assert_eq!(last().await, None);
}

#[test]
fn an_agent_on_an_ssh_machine_gets_what_its_step_may_do_and_no_more() {
    use crate::ssh_remote::{AGENTS, Given};
    let tree = serde_json::from_value(json!({"session_id": "s", "repo": "/r", "path": "/t",
        "cwd": "/t", "branch": "jake/x", "base_branch": "main", "base_commit": "c",
        "created_at": ""}))
    .unwrap();
    for agent in AGENTS {
        for access in ["read", "commands", "skip_all", "anything"] {
            for again in [false, true] {
                let given = Given {
                    tree: &tree,
                    access,
                    again,
                };
                let words = given.words(agent);
                let resumes = !agent.resume.is_empty()
                    && words.starts_with(
                        &agent
                            .resume
                            .iter()
                            .map(|it| (*it).to_owned())
                            .collect::<Vec<_>>(),
                    );
                assert_eq!(resumes, again && !agent.resume.is_empty());
                let words = words.join(" ");
                for never in ["dangerously", "bypass", "yolo"] {
                    assert!(!words.contains(never), "{}: {words}", agent.id);
                }
            }
        }
    }
}
