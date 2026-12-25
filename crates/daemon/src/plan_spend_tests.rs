use super::*;
use crate::lead::tests::{know, memory, plan_worker};
use noyce_core::{AgentId, Project, Session, SessionState, Surface, UsageRecord};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Writes what the agent in `chat` used into the ledger; `None` is usage without a price.
pub(crate) fn used(db: &mut Database, chat: &str, usd: Option<f64>) {
    let now = chrono::Utc::now();
    let project = Project::from_origin(None, "/tmp/plan-spend", None);
    let session = Session {
        id: chat.into(),
        agent: AgentId::Codex,
        surface: Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: None,
        model: None,
        title: None,
        state: SessionState::Idle,
        pid: None,
        started_at: now,
        last_event_at: now,
    };
    let record = UsageRecord {
        dedup_key: format!("{chat}-{usd:?}"),
        session_id: chat.into(),
        timestamp: now,
        model: "gpt-5".into(),
        input_tokens: 10,
        output_tokens: 10,
        reasoning_tokens: 0,
        cache_read_tokens: 0,
        cache_write_5m_tokens: 0,
        cache_write_1h_tokens: 0,
        context_tokens: 10,
        context_window: None,
        cost_usd: usd.unwrap_or_default(),
        cache_savings_usd: 0.0,
        cost_basis: match usd {
            Some(_) => TrustLevel::Estimated,
            None => TrustLevel::Unknown,
        },
        pricing_version: "test".into(),
    };
    let checkpoint = noyce_store::SourceCheckpoint {
        file_path: format!("{chat}.jsonl"),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: "fixture".into(),
        last_ingested_at: now,
    };
    db.commit_batch(&[project], &[session], &[record], &[], &[], &checkpoint)
        .expect("ledger");
}

async fn plan_of(db: &Arc<Mutex<Database>>, id: &str) -> Value {
    let list = json!({"type": "orchestration_list"});
    let list = crate::orchestration::remote_command(db, &list).await;
    let plans = list["plans"].as_array().expect("plans").clone();
    plans
        .into_iter()
        .find(|it| it["id"] == id)
        .expect("the plan")
}

async fn limit(db: &Arc<Mutex<Database>>, plan: &str, usd: Value) -> Value {
    let change = json!({"type": "orchestration_budget", "plan_id": plan, "budget_usd": usd});
    crate::orchestration::remote_command(db, &change).await
}

async fn run(db: &Arc<Mutex<Database>>, plan: &str) -> Value {
    let run = json!({"type": "orchestration_run", "plan_id": plan, "dry_run": true});
    crate::orchestration::remote_command(db, &run).await
}

#[tokio::test]
async fn what_an_agent_does_not_report_is_unknown_and_never_zero() {
    let db = memory();
    know(&*db.lock().await, "lead-1");
    let (plan, chat) = plan_worker(&db, "lead-1", "codex").await;
    let spend = plan_of(&db, &plan).await["spend"].clone();
    assert_eq!(
        spend,
        json!({"usd": null, "trust": "unknown", "unreported": 1, "level": "unset"})
    );
    used(&mut *db.lock().await, &chat, Some(1.2));
    assert_eq!(
        limit(&db, &plan, json!(5)).await["type"],
        "orchestration_ack"
    );
    let spend = plan_of(&db, &plan).await["spend"].clone();
    assert_eq!(
        spend,
        json!({"usd": 1.2, "trust": "estimated", "unreported": 0, "level": "below"})
    );
    // Part of it has no price: what is known is the least it can be.
    used(&mut *db.lock().await, &chat, None);
    let spend = plan_of(&db, &plan).await["spend"].clone();
    assert_eq!(
        spend,
        json!({"usd": 1.2, "trust": "unknown", "unreported": 1, "level": "below"})
    );
}

#[tokio::test]
async fn near_the_limit_and_at_it_the_person_and_the_main_chat_hear_once() {
    let db = memory();
    know(&*db.lock().await, "lead-1");
    let (plan, chat) = plan_worker(&db, "lead-1", "codex").await;
    let _ = limit(&db, &plan, json!(5)).await;
    let told = || async {
        let guard = db.lock().await;
        let notes: Vec<String> = guard
            .scheduled_messages("lead-1")
            .expect("queue")
            .into_iter()
            .filter(|it| it.id.contains("-limit-"))
            .map(|it| it.text)
            .collect();
        let notices = guard.automation_notices().expect("notices");
        let notices = notices.iter().filter(|it| it.id.starts_with("budget:"));
        assert_eq!(notices.count(), notes.len());
        notes
    };
    used(&mut *db.lock().await, &chat, Some(3.9));
    let _ = run(&db, &plan).await;
    assert!(told().await.is_empty());
    used(&mut *db.lock().await, &chat, Some(0.2));
    for _ in 0..3 {
        let _ = run(&db, &plan).await;
    }
    let near = told().await;
    assert_eq!(near.len(), 1, "{near:?}");
    assert!(near[0].contains("~$4.10 of its $5.00 spending limit"));
    used(&mut *db.lock().await, &chat, Some(1.0));
    for _ in 0..3 {
        let _ = run(&db, &plan).await;
    }
    assert_eq!(told().await.len(), 2);
    // Nothing waits, so the plan is not paused, and its worker goes on.
    let now = plan_of(&db, &plan).await;
    assert_eq!(now["state"], "running");
    assert_eq!(now["workers"][0]["status"], "running");
    assert_eq!(now["spend"]["level"], "reached");
}

#[tokio::test]
async fn at_the_limit_nothing_is_set_to_work_until_the_person_raises_it() {
    let db = memory();
    know(&*db.lock().await, "lead-1");
    let (plan, chat) = plan_worker(&db, "lead-1", "codex").await;
    let _ = limit(&db, &plan, json!(1)).await;
    used(&mut *db.lock().await, &chat, Some(1.5));
    let more = json!({"type": "orchestration_add", "plan_id": plan, "lead_id": "lead-1",
        "dry_run": true, "workers": [{"id": "w2", "prompt": "More"}]});
    let held = crate::orchestration::remote_command(&db, &more).await;
    assert_eq!(held["plan"]["state"], "paused_quota", "{held}");
    assert_eq!(held["plan"]["workers"][1]["status"], "pending");
    // A finished worker takes no new work either.
    let done = json!({"type": "orchestration_worker_update", "plan_id": plan, "worker_id": "w1", "status": "completed"});
    let _ = crate::orchestration::remote_command(&db, &done).await;
    let mine = crate::lead::mine(&*db.lock().await, "lead-1", Some(&plan), Some("w1"));
    assert_eq!(mine.expect("worker")[0].closed, Some(REACHED));

    // An agent cannot raise its own limit, and nonsense changes nothing.
    let own = json!({"type": "orchestration_budget", "plan_id": plan, "budget_usd": 9, "lead_id": "lead-1"});
    let refused = crate::orchestration::remote_command(&db, &own).await;
    assert_eq!(refused["type"], "error");
    for bad in [json!(0), json!(-1), json!("5")] {
        assert_eq!(limit(&db, &plan, bad).await["type"], "error");
    }
    assert_eq!(plan_of(&db, &plan).await["budget_usd"], 1.0);
    let _ = limit(&db, &plan, json!(10)).await;
    let going = run(&db, &plan).await;
    assert_eq!(going["plan"]["state"], "running");
    assert_eq!(going["plan"]["workers"][1]["status"], "running");
    // Without a limit there is nothing to reach.
    let free = limit(&db, &plan, Value::Null).await;
    assert_eq!(free["plan"]["budget_usd"], Value::Null);
}
