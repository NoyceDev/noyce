//! Pausing and going on, for every agent and both kinds of worker. A stand-in host says what the
//! agent's terminal shows, so no agent runs.

use super::*;
use crate::workers::{Host, HostFuture, LaunchRequest, Launched, Probe};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Stand {
    alive: bool,
    busy: Option<bool>,
    screen: &'static str,
    stop_fails: bool,
    stops: AtomicUsize,
}

fn stand(busy: Option<bool>) -> Stand {
    Stand {
        alive: true,
        busy,
        screen: "ready",
        stop_fails: false,
        stops: AtomicUsize::new(0),
    }
}

impl Host for Stand {
    fn launch<'a>(&'a self, _: &'a LaunchRequest) -> HostFuture<'a, Launched> {
        Box::pin(async { Err("not here".to_owned()) })
    }
    fn send_task<'a>(&'a self, _: &'a str, _: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn probe<'a>(&'a self, _: &'a str) -> HostFuture<'a, Probe> {
        Box::pin(async move {
            Ok(Probe {
                alive: self.alive,
                exit_code: None,
                stopped: false,
                tail: vec![self.screen.to_owned()],
                busy: self.busy,
                lost: false,
            })
        })
    }
    fn stop<'a>(&'a self, _: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async move {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.stop_fails {
                Err("The agent was not stopped.".to_owned())
            } else {
                Ok(())
            }
        })
    }
}

fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.test"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(done.status.success(), "{done:?}");
}

/// A worker's folder with one commit; Noyce's own folder stays out of Git as in a real one.
fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("folder");
    git(dir.path(), &["init", "-q"]);
    std::fs::write(dir.path().join(".gitignore"), ".noyce/\n").expect("ignore");
    std::fs::create_dir_all(dir.path().join(".noyce/worker")).expect("worker folder");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "start"]);
    dir
}

fn write_state(dir: &Path, text: &str) {
    std::fs::write(dir.join(STATE_FILE), text).expect("state");
}

#[tokio::test]
async fn a_worker_is_stopped_once_its_turn_ended_with_a_new_note() {
    let dir = folder();
    let cwd = dir.path().to_str().expect("utf8");
    write_state(dir.path(), "from an earlier pause");
    let asked = Pause::ask(cwd, "worker-lead-1", false).await;
    let now = Utc::now();

    let busy = stand(Some(true));
    write_state(dir.path(), "next: test it");
    let (seen, paused) = settle(&busy, "chat", cwd, &asked, now).await;
    let (_, still) = settle(&busy, "chat", cwd, &seen, now).await;
    assert!(!paused && !still, "it is in the middle of its turn");

    let idle = stand(Some(false));
    write_state(dir.path(), "from an earlier pause");
    let (seen, _) = settle(&idle, "chat", cwd, &asked, now).await;
    let (_, paused) = settle(&idle, "chat", cwd, &seen, now).await;
    assert!(!paused, "an old note is no answer");
    assert_eq!(idle.stops.load(Ordering::SeqCst), 0);

    // An agent that cannot say whether it is busy: its screen has to stand still.
    for busy in [Some(false), None] {
        let host = stand(busy);
        write_state(dir.path(), "next: test it");
        let (seen, paused) = settle(&host, "chat", cwd, &asked, now).await;
        assert!(
            !paused,
            "{busy:?}: one look says nothing about a still screen"
        );
        let (seen, paused) = settle(&host, "chat", cwd, &seen, now).await;
        assert!(paused, "{busy:?}");
        assert_eq!(host.stops.load(Ordering::SeqCst), 1);
        assert_eq!(seen.note.as_deref(), Some("Paused. Its work is saved."));
    }
}

#[tokio::test]
async fn the_time_limit_and_pause_now_say_what_is_not_saved_and_touch_nothing() {
    let dir = folder();
    let cwd = dir.path().to_str().expect("utf8");
    for name in ["one.txt", "two.txt"] {
        std::fs::write(dir.path().join(name), "work").expect("file");
    }
    let asked = Pause::ask(cwd, "worker-lead-1", false).await;
    let host = stand(Some(true));
    let later = Utc::now() + chrono::Duration::seconds(181);
    let (seen, paused) = settle(&host, "chat", cwd, &asked, later).await;
    assert!(paused);
    let note = seen.note.expect("note");
    assert!(note.starts_with("Paused. 2 files are not committed; they are still in its folder."));
    assert!(note.contains("3 minutes"), "{note}");
    assert!(dir.path().join("one.txt").exists());

    std::fs::remove_file(dir.path().join("two.txt")).expect("remove");
    let at_once = Pause {
        now: true,
        ..asked.clone()
    };
    let (seen, paused) = settle(&host, "chat", cwd, &at_once, Utc::now()).await;
    assert!(paused);
    let note = seen.note.expect("note");
    assert!(
        note.contains("1 file is not committed; it is still"),
        "{note}"
    );
    assert!(!note.contains("3 minutes"), "{note}");

    // Stopping while the first task is handed over would only start the agent again.
    let early = Pause {
        unsent: true,
        ..at_once.clone()
    };
    assert!(!settle(&host, "chat", cwd, &early, Utc::now()).await.1);

    let stuck = Stand {
        stop_fails: true,
        ..stand(Some(true))
    };
    let (seen, paused) = settle(&stuck, "chat", cwd, &at_once, Utc::now()).await;
    assert!(!paused, "an agent that runs on is not paused");
    assert_eq!(seen.note.as_deref(), Some("The agent was not stopped."));

    // Nobody stops an agent whose terminal went away with the computer.
    let gone = Stand {
        alive: false,
        ..stand(None)
    };
    let (seen, paused) = settle(&gone, "chat", cwd, &Pause::lost(), Utc::now()).await;
    assert!(paused);
    assert_eq!(gone.stops.load(Ordering::SeqCst), 0);
    assert_eq!(
        seen.note.as_deref(),
        Some(
            "Its agent closed when Noyce or the computer restarted. 1 file is not committed; it is still in its folder."
        )
    );
}

async fn ask(db: &Arc<Mutex<Database>>, kind: &str, rest: Value) -> Value {
    let mut request = json!({"type": kind, "lead_id": "lead-1"});
    for (key, value) in rest.as_object().expect("fields") {
        request[key] = value.clone();
    }
    crate::lead::command(db, &request).await
}

/// `(status of the first worker, plan state, whether the plan is held, note)`
async fn plan_now(db: &Arc<Mutex<Database>>, plan: &str) -> (String, String, bool, String) {
    let list =
        crate::orchestration::remote_command(db, &json!({"type": "orchestration_list"})).await;
    let plan = list["plans"]
        .as_array()
        .expect("plans")
        .iter()
        .find(|it| it["id"] == plan)
        .expect("plan")
        .clone();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    (
        text(&plan["workers"][0]["status"]),
        text(&plan["state"]),
        plan["hold"] == true,
        text(&plan["workers"][0]["pause"]["note"]),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_of_every_agent_pauses_keeps_what_waits_and_goes_on() {
    if !crate::isolated_home(
        "pause::tests::a_plan_of_every_agent_pauses_keeps_what_waits_and_goes_on",
    ) {
        return;
    }
    use crate::lead::tests::{AGENTS, know, memory, passes, plan_worker, terminal};
    let db = memory();
    know(&*db.lock().await, "lead-1");
    for agent in AGENTS {
        let (plan, chat) = plan_worker(&db, "lead-1", agent).await;
        db.lock()
            .await
            .save_conversation_launch(&chat, agent, "/noyce-test-repo", None)
            .expect("launch");
        let _ = crate::orchestration::remote_command(
            &db,
            &json!({"type": "orchestration_add", "lead_id": "lead-1", "plan_id": plan, "dry_run": true,
                "workers": [{"id": "after", "agent": agent, "prompt": "Then this", "depends_on": ["w1"]}]}),
        )
        .await;
        let shown = terminal(&chat, agent).await;

        // Another chat may do neither.
        for kind in ["workers_pause", "workers_resume"] {
            let stranger = json!({"type": kind, "lead_id": "lead-2", "plan_id": plan});
            let reply = crate::lead::command(&db, &stranger).await;
            assert_eq!(reply["type"], "error", "{agent}: {reply}");
        }

        let reply = ask(&db, "workers_pause", json!({"plan_id": plan})).await;
        assert_eq!(reply["workers"][0]["state"], "pausing", "{agent}: {reply}");
        assert_eq!(plan_now(&db, &plan).await.0, "pausing", "{agent}");
        assert!(
            passes(&db, 60, &shown, |it| it.typed.contains("wip:")).await,
            "{agent}: it is asked"
        );
        let waiting = ask(
            &db,
            "workers_message",
            json!({"plan_id": plan, "worker_id": "w1", "text": "One more thing"}),
        )
        .await;
        assert_eq!(
            waiting["messages"][0]["delivery"], "failed",
            "{agent}: {waiting}"
        );
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(
                plan_now(&db, &plan).await.0,
                "pausing",
                "{agent}: the message is no work"
            );
        }

        let host = stand(Some(false));
        let later = Utc::now() + chrono::Duration::seconds(181);
        crate::orchestration::settle_pauses(&db, &host, later).await;
        let (status, state, held, note) = plan_now(&db, &plan).await;
        assert_eq!(
            (status.as_str(), state.as_str(), held),
            ("paused", "running", true),
            "{agent}"
        );
        assert!(note.starts_with("Paused."), "{agent}: {note}");
        // The main chat hears it once.
        crate::orchestration::settle_pauses(&db, &host, later).await;
        let told = db
            .lock()
            .await
            .scheduled_messages("lead-1")
            .expect("queue")
            .iter()
            .filter(|it| it.id.starts_with(&format!("worker-ping-{plan}-w1-paused")))
            .count();
        assert_eq!(told, 1, "{agent}");

        // The pause ended its terminal, and going on starts a new one: without that the queue
        // waits a minute for a sign that the agent took the message before. Its start is set
        // ahead because the clock of WSL jumps back by seconds.
        let shown = terminal(&chat, agent).await;
        let mut record = noyce_pty::load_session_record(&chat).expect("record");
        record.started_at = (Utc::now() + chrono::Duration::seconds(10)).to_rfc3339();
        noyce_pty::save_session_record(&record).expect("save");
        let reply = ask(&db, "workers_resume", json!({"plan_id": plan})).await;
        assert_eq!(reply["type"], "workers_resume", "{agent}: {reply}");
        for _ in 0..80 {
            if plan_now(&db, &plan).await.0 == "running" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (status, state, held, _) = plan_now(&db, &plan).await;
        assert_eq!(
            (status.as_str(), state.as_str(), held),
            ("running", "running", false),
            "{agent}"
        );
        assert!(
            passes(&db, 60, &shown, |it| it
                .typed
                .contains("Go on with your task"))
            .await,
            "{agent}: it is told to go on"
        );
        let again = ask(
            &db,
            "workers_resume",
            json!({"plan_id": plan, "worker_id": "w1"}),
        )
        .await;
        assert!(
            again["message"]
                .as_str()
                .expect("why")
                .contains("already at work"),
            "{agent}: {again}"
        );
        noyce_pty::remove_session_record(&chat);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_workers_of_a_chat_pause_together_and_a_failed_resume_says_why() {
    if !crate::isolated_home(
        "pause::tests::all_workers_of_a_chat_pause_together_and_a_failed_resume_says_why",
    ) {
        return;
    }
    use crate::lead::tests::{know, memory, plan_worker};
    let db = memory();
    {
        let guard = db.lock().await;
        know(&guard, "lead-1");
        know(&guard, "lead-2");
    }
    let none = ask(&db, "workers_pause", json!({})).await;
    assert_eq!(none["type"], "error", "{none}");
    let (first, _) = plan_worker(&db, "lead-1", "codex").await;
    let (second, _) = plan_worker(&db, "lead-1", "opencode").await;
    let (other, _) = plan_worker(&db, "lead-2", "codex").await;
    let reply = ask(&db, "workers_pause", json!({"now": true})).await;
    assert_eq!(
        reply["workers"].as_array().expect("workers").len(),
        2,
        "{reply}"
    );
    // No waiting: the next look stops them, and nothing was sent.
    let host = stand(Some(true));
    crate::orchestration::settle_pauses(&db, &host, Utc::now()).await;
    for plan in [&first, &second] {
        let (status, _, _, note) = plan_now(&db, plan).await;
        assert_eq!(status, "paused");
        assert!(note.contains("no note on what is next"), "{note}");
    }
    assert_eq!(
        plan_now(&db, &other).await.0,
        "running",
        "the other chat's worker goes on"
    );

    // Its folder is gone, so its agent cannot start: it stays paused and says why.
    let reply = ask(
        &db,
        "workers_resume",
        json!({"plan_id": first, "worker_id": "w1"}),
    )
    .await;
    let why = reply["workers"][0]["message"]
        .as_str()
        .expect("why")
        .to_owned();
    let (status, _, _, note) = plan_now(&db, &first).await;
    assert_eq!(status, "paused", "{reply}");
    assert_eq!(note, why);
}
