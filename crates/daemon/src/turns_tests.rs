use super::*;

fn ask(id: &str) -> Ask {
    Ask {
        id: id.into(),
        command: format!("build {id}"),
        ..Ask::default()
    }
}

fn waited(id: &str, seconds: u64) -> Ask {
    Ask {
        waited: Duration::from_secs(seconds),
        ..ask(id)
    }
}

#[test]
fn one_runs_at_a_time_and_the_rest_go_in_the_order_they_came() {
    let (mut queue, start) = (Queue::default(), Instant::now());
    let at = |seconds| start + Duration::from_secs(seconds);
    assert_eq!(queue.ask(ask("a"), at(0)), Answer::Go);
    let runs = |seconds| Some(("build a".to_owned(), Duration::from_secs(seconds)));
    assert_eq!(queue.ask(ask("b"), at(1)), Answer::Wait(1, runs(1)));
    assert_eq!(queue.ask(ask("c"), at(2)), Answer::Wait(2, runs(2)));
    // Asking again is how it stays, and costs nobody their place.
    assert_eq!(queue.ask(ask("a"), at(3)), Answer::Go);
    assert_eq!(queue.ask(ask("c"), at(4)), Answer::Wait(2, runs(4)));
    queue.free("a");
    assert_eq!(queue.ask(ask("c"), at(5)), Answer::Wait(1, None));
    assert_eq!(queue.ask(ask("b"), at(5)), Answer::Go);
    queue.free("b");
    assert_eq!(queue.ask(ask("c"), at(6)), Answer::Go);
}

#[test]
fn a_place_is_free_when_its_command_falls_silent_or_takes_too_long() {
    let (mut queue, start) = (Queue::default(), Instant::now());
    let at = |time: Duration| start + time;
    assert_eq!(queue.ask(ask("a"), start), Answer::Go);
    assert!(matches!(
        queue.ask(ask("b"), at(SILENT / 2)),
        Answer::Wait(..)
    ));
    assert_eq!(queue.ask(ask("b"), at(SILENT)), Answer::Go);

    let mut queue = Queue::default();
    let long = Ask {
        own: true,
        ..ask("long")
    };
    assert_eq!(queue.ask(long, start), Answer::Go);
    assert!(matches!(
        queue.ask(ask("b"), at(LONGEST / 2)),
        Answer::Wait(..)
    ));
    assert_eq!(queue.ask(ask("b"), at(LONGEST)), Answer::Go);
}

#[test]
fn after_a_restart_the_command_that_runs_is_heard_before_another_starts() {
    let (mut queue, start) = (Queue::default(), Instant::now());
    let at = |seconds| start + Duration::from_secs(seconds);
    assert!(matches!(
        queue.ask(waited("b", 30), start),
        Answer::Wait(..)
    ));
    let runs = Ask {
        running: Some(Duration::from_secs(60)),
        ..ask("a")
    };
    assert_eq!(queue.ask(runs, at(1)), Answer::Go);
    assert!(matches!(
        queue.ask(waited("b", 36), at(6)),
        Answer::Wait(1, Some(_))
    ));
    // One that had waited longer keeps its place in front of b.
    assert!(matches!(
        queue.ask(waited("c", 90), at(6)),
        Answer::Wait(1, Some(_))
    ));
    queue.free("a");
    assert!(matches!(
        queue.ask(waited("b", 43), at(13)),
        Answer::Wait(1, None)
    ));
    assert_eq!(queue.ask(waited("c", 97), at(13)), Answer::Go);
}

#[test]
fn others_see_a_short_command_without_secrets() {
    let long = format!("cargo test\n  --package {}", "x".repeat(200));
    let seen = short(&long);
    assert!(seen.starts_with("cargo test --package xxx") && seen.ends_with("..."));
    let secret = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
    assert!(!short(&format!("deploy --token {secret}")).contains(secret));
}

/// The queue is one per process, so everything that goes through it is in one test.
#[tokio::test]
async fn commands_and_noyces_own_checks_share_the_queue() {
    let db = crate::lead::tests::memory();
    crate::lead::tests::know(&*db.lock().await, "lead-t");
    let (_, chat) = crate::lead::tests::plan_worker(&db, "lead-t", "codex").await;
    let take = |id: &str, chat: &str| json!({"type": "turn_take", "id": id, "chat": chat, "command": format!("build {id}")});

    // The chat of this holder has no agent any more, so it keeps nobody waiting.
    assert_eq!(
        remote_command(&db, &take("gone", "ended")).await["go"],
        true
    );
    // The next one goes at once, not only when the holder has been silent for a while.
    assert_eq!(
        remote_command(&db, &take("next", "ended")).await["go"],
        true
    );
    let _ = remote_command(&db, &json!({"type": "turn_free", "id": "next"})).await;
    let checks = place(&db, &chat, "cargo test").await;
    let waits = remote_command(&db, &take("one", "other")).await;
    assert_eq!(waits["go"], false, "{waits}");
    assert_eq!(waits["running"], "cargo test");

    // The main chat of the worker sees its command, and only that another one waits.
    let list = json!({"type": "turns_list", "lead_id": "lead-t"});
    let list = remote_command(&db, &list).await;
    let of = |list: &Value, state: &str| {
        let turns = list["turns"].as_array().expect("turns").clone();
        turns
            .into_iter()
            .rfind(|it| it["state"] == state)
            .expect("a turn")
    };
    assert_eq!(of(&list, "running")["command"], "cargo test");
    assert_eq!(of(&list, "running")["worker"], "First");
    assert_eq!(of(&list, "waiting")["command"], Value::Null);
    let all = remote_command(&db, &json!({"type": "turns_list"})).await;
    assert_eq!(of(&all, "waiting")["command"], "build one");

    drop(checks);
    assert_eq!(remote_command(&db, &take("one", "other")).await["go"], true);
    for id in ["gone", "one"] {
        let _ = remote_command(&db, &json!({"type": "turn_free", "id": id})).await;
    }
    let left = remote_command(&db, &json!({"type": "turns_list"})).await;
    assert_eq!(left["turns"], json!([]));
}
