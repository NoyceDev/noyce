//! What is offered after a restart, and what reopening does to it.

use super::*;
use crate::lead::tests::{know, memory, plan_worker, terminal};

/// A chat whose host process is gone.
fn lose(host: &str, agent: &str) {
    noyce_pty::save_session_record(&noyce_pty::SessionRecord {
        session_id: host.to_owned(),
        agent: agent.to_owned(),
        repo_path: "/noyce-test-repo".into(),
        model: None,
        host_pid: u32::MAX - 1,
        child_pid: u32::MAX - 1,
        port: 1,
        token: "fixture".into(),
        started_at: chrono::Utc::now().to_rfc3339(),
        native_id: None,
        first_input_at: None,
    })
    .expect("record");
}

async fn offered(db: &Arc<Mutex<Database>>) -> Vec<String> {
    let reply = command(db, &json!({"type": "reopen_list"})).await;
    reply["chats"]
        .as_array()
        .expect("chats")
        .iter()
        .map(|it| it["session_id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chats_that_ran_are_offered_once_and_nothing_starts_by_itself() {
    if !crate::isolated_home(
        "reopen::tests::chats_that_ran_are_offered_once_and_nothing_starts_by_itself",
    ) {
        return;
    }
    let db = memory();
    let agents = [
        "claude-code",
        "codex",
        "antigravity",
        "opencode",
        "generic-cli:aider",
    ];
    {
        let guard = db.lock().await;
        for agent in agents {
            let id = format!("own-{}", agent.replace(':', "-"));
            guard
                .save_conversation_launch(&id, agent, "/noyce-test-repo", None)
                .expect("launch");
            lose(&id, agent);
        }
        for id in ["archived", "deleted", "survived", "stopped", "jake-12345"] {
            know(&guard, id);
        }
        guard.archive_chat("archived", true).expect("archive");
        guard.hide_conversation("deleted").expect("delete");
    }
    lose("archived", "codex");
    lose("deleted", "codex");
    lose("jake-12345", "codex");
    lose("a-shell", "terminal");
    let _alive = terminal("survived", "codex").await;
    noyce_pty::write_exit_info(
        "stopped",
        &noyce_pty::ExitInfo {
            reason: noyce_pty::ExitReason::Stopped,
            at: chrono::Utc::now().to_rfc3339(),
            resumed: false,
            resume_error: None,
            exit_code: None,
            at_start: false,
        },
    );
    crate::automation::end_exited_hosts(&db).await;
    let mut expected: Vec<String> = agents
        .iter()
        .map(|agent| format!("own-{}", agent.replace(':', "-")))
        .collect();
    expected.sort();
    assert_eq!(offered(&db).await, expected);
    for id in &expected {
        let info = noyce_pty::read_exit_info(id).expect("exit");
        assert!(
            !info.resumed && info.resume_error.is_none(),
            "{id}: nobody tried"
        );
    }

    // Dismissed ones do not come back, also not at the next look.
    let gone = json!({"type": "reopen_dismiss", "sessions": [expected[0]]});
    let _ = command(&db, &gone).await;
    crate::automation::end_exited_hosts(&db).await;
    assert_eq!(offered(&db).await, expected[1..]);

    // None of them has a conversation to go on with here: each stays, and says why.
    let ask = json!({"type": "reopen_chats", "sessions": expected[1..]});
    let reply = command(&db, &ask).await;
    assert_eq!(reply["done"], true, "{reply}");
    let list = command(&db, &json!({"type": "reopen_list"})).await;
    for row in list["chats"].as_array().expect("chats") {
        assert!(!row["reason"].as_str().unwrap_or("").is_empty(), "{row}");
    }
    assert_eq!(offered(&db).await, expected[1..]);

    // A chat that closes while Noyce runs is not from the last time.
    know(&*db.lock().await, "later");
    lose("later", "codex");
    crate::automation::end_exited_hosts(&db).await;
    assert!(!offered(&db).await.contains(&"later".to_owned()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_worker_is_offered_and_a_paused_one_is_not() {
    if !crate::isolated_home("reopen::tests::a_lost_worker_is_offered_and_a_paused_one_is_not") {
        return;
    }
    let db = memory();
    know(&*db.lock().await, "lead-1");
    let (lost_plan, lost) = plan_worker(&db, "lead-1", "codex").await;
    let (paused_plan, paused) = plan_worker(&db, "lead-1", "codex").await;
    crate::orchestration::pause_worker(&db, &paused_plan, "w1", "worker-lead-x", true)
        .await
        .expect("pause");
    for id in [&lost, &paused] {
        db.lock()
            .await
            .save_conversation_launch(id, "codex", "/noyce-test-repo", None)
            .expect("launch");
        lose(id, "codex");
    }
    crate::automation::end_exited_hosts(&db).await;
    assert_eq!(offered(&db).await, [lost.as_str()], "{lost_plan}");
}

#[tokio::test]
async fn a_phone_is_told_only_about_chats_it_shares() {
    let db = Database::open_in_memory().expect("db");
    know(&db, "shared");
    know(&db, "private");
    db.set_conversation_remote_exposed("shared", true)
        .expect("share");
    let mut reply = json!({"type": "reopen_list",
        "chats": [{"session_id": "shared"}, {"session_id": "private"}]});
    assert!(crate::remote_scope::needs_remote_filter("reopen_list"));
    crate::remote_scope::filter_remote_reply(&db, &mut reply);
    assert_eq!(reply["chats"], json!([{"session_id": "shared"}]));
    for kind in ["reopen_chats", "reopen_dismiss"] {
        let refused = |request: Value| crate::remote_scope::remote_refusal(&db, &request).is_some();
        assert!(
            !refused(json!({"type": kind, "sessions": ["shared"]})),
            "{kind}"
        );
        assert!(
            refused(json!({"type": kind, "sessions": ["shared", "private"]})),
            "{kind}"
        );
        assert!(refused(json!({"type": kind})), "{kind}: all of them");
    }
}
