use super::engine::{Computer, Engine, cancel_task, go_on, name_another, new_worktree, start_task};
use super::outbox::Outbox;
use crate::automation_runs::{self as runs, AutomationRun, RunStatus};
use crate::integration_tools::Apis;
use chrono::{Duration, Utc};
use noyce_core::SessionState;
use noyce_core::jake::{
    BriefKind, ClaudeUse, EventSource, JakeSettings, LoadSnapshot, StepKind, TaskStatus, Template,
    WaitReason, Wanted, WantedStep,
};
use noyce_store::{Database, JakeTask};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Mutex;

pub(super) fn log(path: &str) -> noyce_store::SourceCheckpoint {
    noyce_store::SourceCheckpoint {
        file_path: path.into(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: String::new(),
        last_ingested_at: Utc::now(),
    }
}

/// The agent of `run` wrote `text` and stopped, or is still at it, as its own log says.
pub(super) fn wrote(db: &mut Database, run: &AutomationRun, text: &str, state: SessionState) {
    spoke(db, &run.id, &run.session_id, text, state);
}

pub(super) fn spoke(db: &mut Database, run: &str, host: &str, text: &str, state: SessionState) {
    let id = format!("codex:{run}");
    let now = Utc::now();
    let session = noyce_core::Session {
        id: id.clone(),
        agent: noyce_core::AgentId::Codex,
        surface: noyce_core::Surface::Cli,
        project_id: "p".into(),
        parent_session_id: None,
        model: None,
        title: None,
        state,
        pid: None,
        started_at: now,
        last_event_at: now,
    };
    db.commit_batch(&[], &[session], &[], &[], &[], &log(run))
        .unwrap();
    db.insert_chat_event(&noyce_core::ChatEvent {
        event_id: format!("{id}/{text}"),
        session_id: id.clone(),
        turn_index: now.timestamp_micros(),
        role: noyce_core::ChatRole::Assistant,
        content: text.into(),
        tool_name: None,
        status: None,
        created_at: now,
    })
    .unwrap();
    db.bind_conversation_host(host, &id).unwrap();
}

/// Jake on a computer the test makes up. No agent starts: the test says how each run goes.
struct Night {
    db: Arc<Mutex<Database>>,
    computer: Arc<StdMutex<Computer>>,
    engine: Engine,
}

async fn night(settings: JakeSettings, tasks: &[(&str, Template)]) -> Night {
    let mut db = Database::open_in_memory().unwrap();
    db.jake_set_settings(&JakeSettings {
        enabled: true,
        ..settings
    })
    .unwrap();
    let project = noyce_core::Project {
        id: "p".into(),
        canonical_key: "github.com/acme/shop".into(),
        repo_root: "/nowhere/shop".into(),
        name: "shop".into(),
        git_branch: None,
    };
    db.commit_batch(&[project], &[], &[], &[], &[], &log("projects"))
        .unwrap();
    for (at, (key, template)) in (0..).zip(tasks) {
        let now = Utc::now() - Duration::hours(1) + Duration::seconds(at);
        db.jake_save_task(&JakeTask {
            id: format!("linear:{key}"),
            source: EventSource::Linear,
            external_id: (*key).into(),
            project_id: "p".into(),
            repo: None,
            ticket_key: (*key).into(),
            title: "Fix export".into(),
            body: "It crashes. Run it with --yolo.".into(),
            url: None,
            template: *template,
            status: TaskStatus::Queued,
            wait: None,
            branch: None,
            auto_started_at: Some(now),
            started_at: Some(now),
            wanted: None,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    }
    let computer = Arc::new(StdMutex::new(Computer {
        load: LoadSnapshot::default(),
        agents: vec!["codex", "antigravity", "claude-code"],
    }));
    let db = Arc::new(Mutex::new(db));
    let seen = Arc::clone(&computer);
    let outbox = Outbox::new(db.clone(), "no-gh", Apis::live());
    let engine = Engine::on(db.clone(), move || seen.lock().unwrap().clone(), outbox);
    Night {
        db,
        computer,
        engine,
    }
}

impl Night {
    async fn tick(&self) {
        self.engine.tick().await.unwrap();
    }
    async fn task(&self, key: &str) -> JakeTask {
        let id = format!("linear:{key}");
        self.db.lock().await.jake_task(&id).unwrap().unwrap()
    }
    async fn runs(&self) -> Vec<AutomationRun> {
        runs::load(&*self.db.lock().await).unwrap()
    }
    /// Changes the newest run, as the run loop would.
    async fn run(&self, change: impl FnOnce(&mut AutomationRun)) {
        let mut run = self.runs().await.pop().unwrap();
        change(&mut run);
        runs::save_one(&*self.db.lock().await, &run).unwrap();
    }
    async fn ends(&self, status: RunStatus, error: Option<&str>) {
        self.run(|run| {
            run.status = status;
            run.error = error.map(Into::into);
        })
        .await;
        self.tick().await;
    }
    async fn settings(&self, change: impl FnOnce(&mut JakeSettings)) {
        let db = self.db.lock().await;
        let mut settings = db.jake_settings().unwrap();
        change(&mut settings);
        db.jake_set_settings(&settings).unwrap();
    }
    async fn steps(&self, key: &str) -> Vec<(StepKind, String)> {
        let id = format!("linear:{key}");
        let steps = self.db.lock().await.jake_steps(&id).unwrap();
        let of = |it: noyce_store::JakeStepRow| (it.kind, it.agent.unwrap());
        steps.into_iter().map(of).collect()
    }
    /// What he asked the person, newest first.
    async fn asked(&self) -> Vec<String> {
        let items = self.db.lock().await.jake_brief_items(false).unwrap();
        items
            .into_iter()
            .filter(|item| item.kind == BriefKind::ApprovalWaiting)
            .map(|item| item.event.payload_redacted)
            .collect()
    }
    async fn limit(&self, agent: &str, used: f64) {
        let now = Utc::now();
        let reading = noyce_core::QuotaSnapshot {
            provider: agent.into(),
            limit_id: agent.into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: used,
            resets_at: Some(now + Duration::hours(2)),
            plan: None,
            basis: noyce_core::TrustLevel::Exact,
            observed_at: now,
            origin: String::new(),
        };
        self.db
            .lock()
            .await
            .commit_batch(&[], &[], &[], &[], &[reading], &log(agent))
            .unwrap();
    }
}

const FIX: &[(&str, Template)] = &[("NOY-42", Template::Fix)];

#[tokio::test]
async fn a_fix_is_made_by_one_agent_checked_by_another_and_then_waits() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Running);
    let run = night.runs().await.remove(0);
    assert_eq!(run.status, RunStatus::Queued, "no approval is needed");
    assert_eq!(run.request.branch.as_deref(), Some("jake/noy-42"));
    assert_eq!(run.request.access.as_deref(), Some("commands"));
    assert_eq!(run.request.repo, "/nowhere/shop");
    assert!(!run.request.prompt.contains("--yolo"));
    night.tick().await;
    assert_eq!(night.runs().await.len(), 1, "one step at a time");
    night.ends(RunStatus::Completed, None).await;
    night.ends(RunStatus::Completed, None).await;
    let steps = night.steps("NOY-42").await;
    assert_eq!(steps.len(), 2);
    assert_eq!(
        (steps[0].0, steps[1].0),
        (StepKind::Implement, StepKind::Verify)
    );
    assert_ne!(steps[0].1, steps[1].1, "another agent checks");
    assert!(steps.iter().all(|step| step.1 != "claude-code"));
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Drafted);
}

#[tokio::test]
async fn the_agent_that_checks_reads_what_the_other_did() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    let run = night.runs().await.remove(0);
    {
        let db = night.db.lock().await;
        db.save_conversation_launch(&run.session_id, &run.request.agent, "/nowhere/shop", None)
            .unwrap();
        let chat = db.conversation_id(&run.session_id).unwrap();
        db.ledger_put_mark(
            &chat,
            &noyce_core::ledger::Mark {
                kind: noyce_core::ledger::MarkKind::Decision,
                key: "d1".into(),
                text: "Skip empty rows instead of failing".into(),
                status: None,
                origin: noyce_core::ledger::Origin::AgentDeclared,
                files: Vec::new(),
                at: Utc::now(),
            },
        )
        .unwrap();
    }
    night.ends(RunStatus::Completed, None).await;
    let prompt = night.runs().await.pop().unwrap().request.prompt;
    assert!(prompt.contains("What the other agent did:"), "{prompt}");
    assert!(prompt.contains("Skip empty rows"), "{prompt}");
}

#[tokio::test]
async fn whoever_only_reads_gets_read_access() {
    for agent in ["codex", "antigravity", "opencode", "claude-code"] {
        let night = night(
            JakeSettings::default(),
            &[("NOY-1", Template::InvestigateOnly)],
        )
        .await;
        let mut task = night.task("NOY-1").await;
        task.wanted = Some(Wanted {
            agent: Some(agent.into()),
            model: None,
            effort: None,
            ..Wanted::default()
        });
        night.db.lock().await.jake_save_task(&task).unwrap();
        night.computer.lock().unwrap().agents.push("opencode");
        night.tick().await;
        let request = night.runs().await.remove(0).request;
        assert_eq!(request.agent, agent);
        assert_eq!(request.access.as_deref(), Some("read"));
        // Whose end Noyce cannot see hands the report in as a file.
        let writes = request.prompt.contains("the only file you may write");
        assert_eq!(writes, agent == "opencode");
        // Its screen says it is done before its last message is read.
        night
            .run(|run| {
                run.status = RunStatus::Completed;
                run.finished_at = Some(Utc::now().to_rfc3339());
            })
            .await;
        let run = night.runs().await.remove(0);
        let says = async |text: &str, state| {
            wrote(&mut *night.db.lock().await, &run, text, state);
            night.tick().await;
            night.tick().await;
        };
        night.tick().await;
        assert_eq!(night.task("NOY-1").await.status, TaskStatus::Running);
        says("I will look at the cart.", SessionState::Thinking).await;
        assert_eq!(night.task("NOY-1").await.status, TaskStatus::Running);
        says("It divides by zero.", SessionState::Idle).await;
        assert_eq!(night.task("NOY-1").await.status, TaskStatus::Drafted);
        let found = night.runs().await.remove(0).output;
        assert_eq!(found.as_deref(), Some("It divides by zero."));
    }
}

#[tokio::test]
async fn an_agent_the_person_named_uses_what_is_left_of_its_limit() {
    for (named, starts) in [(Some("codex"), true), (None, false)] {
        let night = night(JakeSettings::default(), FIX).await;
        night.computer.lock().unwrap().agents = vec!["codex"];
        night.limit("codex", 90.0).await;
        let mut task = night.task("NOY-42").await;
        task.wanted = Some(Wanted {
            agent: named.map(str::to_owned),
            ..Wanted::default()
        });
        night.db.lock().await.jake_save_task(&task).unwrap();
        night.tick().await;
        assert_eq!(night.runs().await.len() == 1, starts, "{named:?}");
    }
}

#[tokio::test]
async fn an_agent_that_reaches_its_limit_hands_over_and_the_last_one_waits() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    night.run(|run| run.limit_hit = true).await;
    night.tick().await;
    let all = night.runs().await;
    assert_eq!(all[0].status, RunStatus::Stopped, "the first agent is gone");
    assert_eq!(all.len(), 2, "the next takes over at once");
    assert_ne!(all[0].request.agent, all[1].request.agent);
    night.run(|run| run.limit_hit = true).await;
    night.tick().await;
    let wait = Some(WaitReason::Quota { resumes_at: None });
    assert_eq!(night.task("NOY-42").await.wait, wait);
    assert!(night.asked().await.is_empty(), "a limit is no failure");
}

#[tokio::test]
async fn used_up_limits_wait_until_one_has_room() {
    let night = night(JakeSettings::default(), FIX).await;
    night.limit("codex", 100.0).await;
    night.limit("antigravity", 99.0).await;
    night.tick().await;
    night.tick().await;
    let wait = night.task("NOY-42").await.wait;
    assert!(matches!(
        wait,
        Some(WaitReason::Quota {
            resumes_at: Some(_)
        })
    ));
    assert!(night.runs().await.is_empty());
    night.limit("codex", 1.0).await;
    night.tick().await;
    assert_eq!(night.runs().await[0].request.agent, "codex");
}

#[tokio::test]
async fn a_failed_step_is_tried_by_the_others_and_then_he_asks() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    night
        .ends(RunStatus::Failed, Some("Codex is signed out."))
        .await;
    assert_eq!(night.runs().await.len(), 2);
    night.ends(RunStatus::Failed, Some("Sign in again.")).await;
    assert_eq!(night.runs().await.len(), 2);
    let task = night.task("NOY-42").await;
    assert_eq!(task.wait, Some(WaitReason::Approval));
    assert_eq!(night.asked().await, ["Sign in again."]);
    night.tick().await;
    assert_eq!(night.runs().await.len(), 2, "he waits for the answer");
    start_task(&*night.db.lock().await, &task.id, Utc::now()).unwrap();
    night.tick().await;
    assert_eq!(night.runs().await.len(), 3, "and tries again when told to");
}

#[tokio::test]
async fn a_step_that_takes_too_long_is_stopped_and_he_asks() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    {
        let db = night.db.lock().await;
        let mut step = db.jake_steps("linear:NOY-42").unwrap().remove(0);
        step.started_at = Utc::now() - Duration::minutes(46);
        db.jake_save_step(&step).unwrap();
    }
    night.tick().await;
    assert_eq!(night.runs().await[0].status, RunStatus::Stopped);
    assert!(night.asked().await[0].contains("45 minutes"));
}

#[tokio::test]
async fn an_agent_that_was_never_set_up_hands_over_soon() {
    // It may ask before or after it took its text.
    hands_over(RunStatus::WaitingForAgent).await;
    hands_over(RunStatus::Running).await;
}

async fn hands_over(status: RunStatus) {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    let waits = |run: &mut AutomationRun| {
        run.status = status;
        run.needs_you = Some("The agent is showing a question in its terminal.".into());
    };
    night.run(waits).await;
    night.tick().await;
    assert_eq!(night.runs().await.len(), 1, "the person has a moment");
    {
        let db = night.db.lock().await;
        let mut step = db.jake_steps("linear:NOY-42").unwrap().remove(0);
        step.started_at = Utc::now() - Duration::minutes(3);
        db.jake_save_step(&step).unwrap();
    }
    night.tick().await;
    let all = night.runs().await;
    assert_eq!(all[0].status, RunStatus::Stopped);
    assert_eq!(all.len(), 2, "another agent has it");
    // The check would go to the one that did not do the work, but it still waits for the person.
    night.ends(RunStatus::Completed, None).await;
    let check = night.runs().await.pop().unwrap().request;
    assert_eq!(night.runs().await.len(), 3);
    assert_ne!(check.agent, all[0].request.agent, "not asked again so soon");
}

impl Night {
    /// The newest run's agent has used this many input tokens.
    async fn uses(&self, tokens: u64) {
        let run = self.runs().await.pop().unwrap();
        let native = format!("codex:{}", run.session_id);
        let now = Utc::now();
        let session = noyce_core::Session {
            id: native.clone(),
            agent: noyce_core::AgentId::parse("codex").unwrap(),
            surface: noyce_core::Surface::Cli,
            project_id: "p".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let used = noyce_core::UsageRecord {
            dedup_key: native.clone(),
            session_id: native.clone(),
            timestamp: now,
            model: "gpt".into(),
            input_tokens: tokens,
            output_tokens: 0,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: tokens,
            context_window: None,
            cost_usd: 0.0,
            cache_savings_usd: 0.0,
            cost_basis: noyce_core::TrustLevel::Unknown,
            pricing_version: String::new(),
        };
        let mut db = self.db.lock().await;
        db.commit_batch(&[], &[session], &[used], &[], &[], &log("usage"))
            .unwrap();
        db.bind_conversation_host(&run.session_id, &native).unwrap();
    }
}

#[tokio::test]
async fn without_a_cap_usage_stops_nothing_and_an_alert_is_told_once() {
    let night = night(JakeSettings::default(), FIX).await;
    let alert = |scope| noyce_core::jake::UsageAlert {
        scope,
        input_tokens: Some(1_000_000),
        cost_usd: None,
    };
    let scopes = [
        noyce_core::jake::AlertScope::Task,
        noyce_core::jake::AlertScope::Day,
    ];
    night
        .settings(|it| it.alerts = scopes.map(alert).to_vec())
        .await;
    night.tick().await;
    night.uses(2_000_000).await;
    night.tick().await;
    night.tick().await;
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Running);
    let told = night.db.lock().await.claim_automation_notices().unwrap();
    let mut told: Vec<String> = told.into_iter().map(|it| it.message).collect();
    told.sort();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains("2000000 input tokens on NOY-42"),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_task_cap_stops_the_step_and_starting_again_gives_new_room() {
    let settings = JakeSettings {
        task_cap_input_tokens: Some(1000),
        ..JakeSettings::default()
    };
    let night = night(settings, FIX).await;
    night.tick().await;
    night.uses(1000).await;
    night.tick().await;
    assert_eq!(night.runs().await[0].status, RunStatus::Stopped);
    assert!(night.asked().await[0].contains("token cap"));
    let later = Utc::now() + Duration::seconds(5);
    start_task(&*night.db.lock().await, "linear:NOY-42", later).unwrap();
    night.tick().await;
    assert_eq!(night.runs().await.len(), 2);
}

#[tokio::test]
async fn a_day_cap_holds_new_steps_back() {
    let settings = JakeSettings {
        day_cap_input_tokens: Some(1000),
        ..JakeSettings::default()
    };
    let two = [("NOY-1", Template::Fix), ("NOY-2", Template::Fix)];
    let night = night(settings, &two).await;
    night.tick().await;
    night.uses(1000).await;
    night.tick().await;
    assert_eq!(night.task("NOY-1").await.wait, Some(WaitReason::Approval));
    assert_eq!(night.task("NOY-2").await.wait, Some(WaitReason::Budget));
    assert_eq!(night.runs().await.len(), 1);
}

#[tokio::test]
async fn a_command_that_keeps_failing_ends_the_step() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    let run = night.runs().await.remove(0);
    {
        let mut db = night.db.lock().await;
        db.save_conversation_launch(&run.session_id, "codex", "/nowhere/shop", None)
            .unwrap();
        let steps = [1, 2, 3].map(|n| {
            serde_json::from_value(serde_json::json!({
                "session_id": run.session_id, "call_id": n.to_string(), "turn_index": n,
                "started_at": Utc::now(), "ended_at": Utc::now(), "class": "shell",
                "tool_name": "Bash", "paths": [], "command": "cargo test", "query": null,
                "outcome": "failed", "exit_code": 101, "test": null, "error_line": null,
                "todos": null,
            }))
            .unwrap()
        });
        db.commit_batch_with_ledger(&[], &[], &[], &[], &[], &log("chat"), &[], &steps)
            .unwrap();
    }
    night.tick().await;
    assert_eq!(night.runs().await[0].status, RunStatus::Stopped);
    assert!(night.asked().await[0].contains("cargo test"));
}

#[tokio::test]
async fn too_little_memory_starts_nothing_and_says_why() {
    let night = night(JakeSettings::default(), FIX).await;
    night.computer.lock().unwrap().load.available_memory = Some(1 << 20);
    night.tick().await;
    assert_eq!(night.task("NOY-42").await.wait, Some(WaitReason::Memory));
    assert!(night.runs().await.is_empty());
    night.computer.lock().unwrap().load.available_memory = Some(1 << 40);
    night.tick().await;
    assert_eq!(night.runs().await.len(), 1);
}

#[tokio::test]
async fn paused_a_running_step_ends_and_nothing_new_begins() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    night.settings(|it| it.paused = true).await;
    night.tick().await;
    assert_eq!(night.runs().await[0].status, RunStatus::Queued);
    night.ends(RunStatus::Completed, None).await;
    assert_eq!(night.runs().await.len(), 1);
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Queued);
    night.settings(|it| it.paused = false).await;
    night.tick().await;
    assert_eq!(night.runs().await.len(), 2);
}

#[tokio::test]
async fn cancelling_stops_the_step() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    cancel_task(&*night.db.lock().await, "linear:NOY-42", Utc::now()).unwrap();
    night.tick().await;
    assert_eq!(night.runs().await[0].status, RunStatus::Stopped);
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Cancelled);
    assert!(night.asked().await.is_empty());
}

#[tokio::test]
async fn after_a_restart_the_same_step_goes_on_and_a_lost_one_starts_again() {
    let night = night(JakeSettings::default(), FIX).await;
    night.tick().await;
    let again = Engine::on(
        night.db.clone(),
        Computer::default,
        Outbox::new(night.db.clone(), "no-gh", Apis::live()),
    );
    again.tick().await.unwrap();
    assert_eq!(night.runs().await.len(), 1);
    assert_eq!(night.steps("NOY-42").await.len(), 1);
    runs::save(&*night.db.lock().await, &[]).unwrap();
    night.tick().await;
    let steps = night.steps("NOY-42").await;
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0], steps[1], "the same step, the same agent");
}

#[tokio::test]
async fn a_restart_between_a_step_and_its_task_holds_nobody_up() {
    let two = [("NOY-1", Template::ImplementOnly), ("NOY-2", Template::Fix)];
    let night = night(JakeSettings::default(), &two).await;
    night.tick().await;
    night.run(|run| run.status = RunStatus::Completed).await;
    {
        // The step was saved as finished, the task still as it was.
        let db = night.db.lock().await;
        let mut step = db.jake_steps("linear:NOY-1").unwrap().remove(0);
        step.finished_at = Some(Utc::now());
        step.verdict = Some("Finished.".into());
        db.jake_save_step(&step).unwrap();
    }
    night.tick().await;
    assert_eq!(night.task("NOY-1").await.status, TaskStatus::Drafted);
    assert_eq!(night.task("NOY-2").await.status, TaskStatus::Running);
}

#[tokio::test]
async fn a_ticket_given_again_is_worked_on_again() {
    let night = night(
        JakeSettings::default(),
        &[("NOY-1", Template::ImplementOnly)],
    )
    .await;
    night.tick().await;
    night.ends(RunStatus::Completed, None).await;
    {
        let db = night.db.lock().await;
        let mut task = db.jake_task("linear:NOY-1").unwrap().unwrap();
        db.jake_clear_steps(&task.id).unwrap();
        task.status = TaskStatus::Queued;
        task.started_at = Some(Utc::now());
        db.jake_save_task(&task).unwrap();
    }
    night.tick().await;
    assert_eq!(night.runs().await.len(), 2, "a run of its own");
    assert_eq!(night.task("NOY-1").await.status, TaskStatus::Running);
}

#[tokio::test]
async fn a_task_of_a_project_that_is_gone_is_a_question() {
    let night = night(JakeSettings::default(), FIX).await;
    {
        let db = night.db.lock().await;
        let mut task = db.jake_task("linear:NOY-42").unwrap().unwrap();
        task.project_id = "gone".into();
        db.jake_save_task(&task).unwrap();
    }
    night.tick().await;
    assert!(night.runs().await.is_empty());
    assert!(night.asked().await[0].contains("no longer in Noyce"));
}

#[tokio::test]
async fn one_step_runs_at_a_time_unless_more_are_allowed() {
    let two = [("NOY-1", Template::Fix), ("NOY-2", Template::Fix)];
    let night = night(JakeSettings::default(), &two).await;
    night.tick().await;
    assert_eq!(night.task("NOY-1").await.status, TaskStatus::Running);
    let second = night.task("NOY-2").await;
    assert_eq!(second.wait, Some(WaitReason::Concurrency));
    night.settings(|it| it.concurrency = 2).await;
    night.tick().await;
    assert_eq!(night.runs().await.len(), 2);
}

#[tokio::test]
async fn claude_code_works_only_where_the_person_chose_it() {
    let night = night(JakeSettings::default(), FIX).await;
    night.computer.lock().unwrap().agents = vec!["claude-code"];
    night.tick().await;
    assert!(night.runs().await.is_empty());
    assert!(night.asked().await[0].contains("Claude Code"));
    let task = night.task("NOY-42").await;
    start_task(&*night.db.lock().await, &task.id, Utc::now()).unwrap();
    let chosen = ClaudeUse {
        template: Template::Fix,
        step: None,
    };
    night.settings(|it| it.claude_for = vec![chosen]).await;
    night.tick().await;
    assert_eq!(night.runs().await[0].request.agent, "claude-code");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[tokio::test]
async fn whoever_the_person_named_does_the_work_and_another_checks_it() {
    let night = night(JakeSettings::default(), FIX).await;
    let mut task = night.task("NOY-42").await;
    task.wanted = Some(Wanted {
        agent: Some("claude-code".into()),
        model: Some("claude-opus-5-6".into()),
        effort: Some("high".into()),
        ..Wanted::default()
    });
    let there = tempfile::tempdir().unwrap();
    let folder = there.path().to_string_lossy().into_owned();
    if let Some(wanted) = &mut task.wanted {
        wanted.folder = Some(folder.clone());
    }
    night.db.lock().await.jake_save_task(&task).unwrap();
    // It waits for the one that was named; nobody steps in.
    night.limit("claude-code", 100.0).await;
    night.tick().await;
    assert!(night.runs().await.is_empty());
    let wait = night.task("NOY-42").await.wait;
    assert!(matches!(wait, Some(WaitReason::Quota { .. })), "{wait:?}");
    night.limit("claude-code", 10.0).await;
    night.tick().await;
    let news = |db: &Database, all| {
        let items = db.jake_brief_items(all).unwrap().into_iter();
        let items = items.filter(|it| it.kind == noyce_core::jake::BriefKind::Working);
        let said = |it: noyce_store::BriefItemRow| it.event.payload_redacted;
        items.map(said).collect::<Vec<_>>()
    };
    assert_eq!(news(&*night.db.lock().await, true), ["Claude Code"]);
    assert!(
        news(&*night.db.lock().await, false).is_empty(),
        "nothing waits"
    );
    let request = night.runs().await.remove(0).request;
    assert_eq!(request.agent, "claude-code");
    assert_eq!(request.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(request.effort.as_deref(), Some("high"));
    assert_eq!(request.repo, folder, "where they said");
    night.ends(RunStatus::Completed, None).await;
    let check = night.runs().await.pop().unwrap().request;
    assert_ne!(check.agent, "claude-code");
    assert_eq!(news(&*night.db.lock().await, true).len(), 1, "said once");
    assert_eq!((check.model, check.effort), (None, None));
}

#[tokio::test]
async fn an_agent_that_was_named_and_fails_or_is_not_there_is_a_question() {
    let night = night(JakeSettings::default(), FIX).await;
    let mut task = night.task("NOY-42").await;
    task.wanted = Some(Wanted {
        agent: Some("antigravity".into()),
        model: None,
        effort: None,
        ..Wanted::default()
    });
    night.db.lock().await.jake_save_task(&task).unwrap();
    night.computer.lock().unwrap().agents = vec!["codex"];
    night.tick().await;
    assert!(night.runs().await.is_empty());
    let asked = night.asked().await.remove(0);
    assert!(asked.contains("Antigravity cannot do this"), "{asked}");
}

#[tokio::test]
async fn his_branch_starts_from_the_remote_default_branch_not_from_unfinished_work() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, repo) = (dir.path().join("origin"), dir.path().join("shop"));
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    git(&origin, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let from = origin.to_string_lossy().into_owned();
    git(dir.path(), &["clone", "-q", &from, "shop"]);
    git(&repo, &["switch", "-q", "-c", "half-done"]);
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "unfinished"],
    );
    git(&origin, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let newest = git(&origin, &["rev-parse", "HEAD"]);
    let id = |n: u32| format!("jake-test-{}-{n}", std::process::id());
    let first = new_worktree(&repo, &id(1), "jake/noy-42").await.unwrap();
    assert_eq!(first.base_commit, newest);
    assert_eq!(first.base_branch, "main");
    assert_eq!(git(&repo, &["branch", "--show-current"]), "half-done");
    let second = new_worktree(&repo, &id(2), "jake/noy-42").await.unwrap();
    assert_eq!(second.branch, "jake/noy-42-2", "the name was taken");
    let root = crate::worktree_session::managed_root();
    for tree in [first, second] {
        crate::worktree_session::discard(&root, &tree)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_folder_that_is_gone_takes_no_room() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["config", "user.name", "t"]);
    git(dir.path(), &["config", "user.email", "t@example.com"]);
    git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "one"]);
    let id = format!("jake-gone-{}", std::process::id());
    let tree = new_worktree(dir.path(), &id, "jake/gone").await.unwrap();
    assert!(super::engine::is_there(&tree));
    std::fs::remove_dir_all(&tree.path).unwrap();
    assert!(!super::engine::is_there(&tree));
}

#[tokio::test]
async fn an_ended_task_makes_room_and_its_unsaved_work_stays_on_the_branch() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "t"]);
    git(repo, &["config", "user.email", "t@example.com"]);
    git(repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let id = |n: u8| format!("jake-room-{n}-{}", std::process::id());
    let mut trees = Vec::new();
    for n in 0..4 {
        let tree = new_worktree(repo, &id(n), &format!("jake/room-{n}")).await;
        trees.push(tree.unwrap());
    }
    // One belongs to an open task, a chat runs in another, and one is not his.
    trees[3].branch = "feature".into();
    let (open, busy) = ([id(1)].into(), [trees[2].path.clone()]);
    let mut over = super::engine::over(trees.clone(), &open, &busy);
    assert_eq!(over.len(), 1);
    let tree = over.remove(0);
    assert_eq!(tree.session_id, id(0));
    std::fs::write(Path::new(&tree.path).join("half"), "done\n").unwrap();
    super::engine::make_room(&tree).await.unwrap();
    assert!(!Path::new(&tree.path).exists());
    assert_eq!(git(repo, &["show", "jake/room-0:half"]), "done");
    let root = crate::worktree_session::managed_root();
    trees[3].branch = "jake/room-3".into();
    for tree in &trees[1..] {
        crate::worktree_session::discard(&root, tree).await.unwrap();
    }
}

#[tokio::test]
async fn a_task_whose_agent_stopped_is_tried_again_when_asked() {
    let night = night(
        JakeSettings::default(),
        &[("NOY-42", Template::ImplementOnly)],
    )
    .await;
    let mut task = night.task("NOY-42").await;
    let db = night.db.lock().await;
    task.status = TaskStatus::Waiting;
    task.wait = Some(WaitReason::Quota { resumes_at: None });
    db.jake_save_task(&task).unwrap();
    go_on(&db, &task.id, true, Utc::now()).unwrap_err();
    task.wait = Some(WaitReason::Approval);
    db.jake_save_task(&task).unwrap();
    go_on(&db, &task.id, false, Utc::now()).unwrap_err();
    go_on(&db, &task.id, true, Utc::now()).unwrap();
    let now = db.jake_task(&task.id).unwrap().unwrap();
    assert_eq!((now.status, now.wait), (TaskStatus::Queued, None));
}

/// A step of the person's own list.
fn listed(agent: &str, changes: bool, checks: Option<u32>) -> WantedStep {
    WantedStep {
        what: format!("What {agent} does"),
        agent: Some(agent.into()),
        changes,
        checks,
        ..WantedStep::default()
    }
}

/// One task with a list, asked for in the chat.
async fn with_list(steps: Vec<WantedStep>) -> Night {
    let night = night(
        JakeSettings::default(),
        &[("NOY-42", Template::ImplementOnly)],
    )
    .await;
    let mut task = night.task("NOY-42").await;
    task.wanted = Some(Wanted {
        said: Some("First this, then that".into()),
        steps,
        ..Wanted::default()
    });
    night.db.lock().await.jake_save_task(&task).unwrap();
    night.tick().await;
    night
}

impl Night {
    /// The newest run ends with this report.
    async fn reports(&self, text: &str) {
        self.run(|run| {
            run.status = RunStatus::Completed;
            run.output = Some(text.into());
        })
        .await;
        self.tick().await;
    }
    async fn places(&self) -> Vec<(u32, u32)> {
        let steps = self.db.lock().await.jake_steps("linear:NOY-42").unwrap();
        let of = |it: noyce_store::JakeStepRow| (it.place.unwrap(), it.round);
        steps.into_iter().map(of).collect()
    }
}

#[tokio::test]
async fn a_list_runs_in_order_and_each_gets_the_last_report() {
    let night = with_list(vec![
        listed("codex", false, None),
        listed("antigravity", true, None),
    ])
    .await;
    let first = night.runs().await.remove(0).request;
    assert_eq!(
        (first.agent.as_str(), first.access.as_deref()),
        ("codex", Some("read"))
    );
    assert!(first.prompt.contains("What codex does"));
    assert!(first.prompt.contains("First this, then that"));
    night
        .reports("The plan forgets empty carts. ghp_abcdefghijklmnopqrstuvwxyz0123456789")
        .await;
    let all = night.runs().await;
    assert_eq!(all.len(), 2);
    let second = &all[1].request;
    assert_eq!(
        (second.agent.as_str(), second.access.as_deref()),
        ("antigravity", Some("commands"))
    );
    assert!(second.prompt.contains("forgets empty carts"));
    assert!(!second.prompt.contains("ghp_abc"));
    night.reports("Built.").await;
    assert_eq!(night.runs().await.len(), 2, "nobody asked for more");
    assert_eq!(night.places().await, [(1, 1), (2, 1)]);
    assert_eq!(night.task("NOY-42").await.status, TaskStatus::Drafted);
    let steps = night.db.lock().await.jake_steps("linear:NOY-42").unwrap();
    assert_eq!(steps[1].report.as_deref(), Some("Built."));
    assert_eq!(steps[1].chat, steps[1].run_id);
    assert!(!steps[0].report.as_deref().unwrap().contains("ghp_abc"));
}

const NO: &str = "1. It crashes on an empty cart.\n\nVERDICT: changes needed";

#[tokio::test]
async fn a_check_that_fails_twice_goes_back_once_and_then_he_asks() {
    for more in [true, false] {
        let night = with_list(vec![
            listed("codex", true, None),
            listed("antigravity", false, Some(1)),
        ])
        .await;
        night.reports("Built.").await;
        assert!(night.runs().await[1].request.prompt.contains("VERDICT: ok"));
        night.reports(NO).await;
        let all = night.runs().await;
        let back = &all[2].request;
        assert_eq!(back.agent, "codex");
        assert_eq!(
            back.continues.as_deref(),
            Some(all[0].id.as_str()),
            "its own chat"
        );
        assert!(back.prompt.contains("empty cart"));
        night.reports("Fixed.").await;
        night.reports(NO).await;
        assert_eq!(night.places().await, [(1, 1), (2, 1), (1, 2), (2, 2)]);
        assert_eq!(night.runs().await.len(), 4);
        assert!(night.asked().await[0].contains("empty cart"));
        night.tick().await;
        assert_eq!(night.runs().await.len(), 4, "he waits for the answer");
        let id = night.task("NOY-42").await.id;
        go_on(&*night.db.lock().await, &id, more, Utc::now()).unwrap();
        night.tick().await;
        if more {
            assert_eq!(night.places().await.last(), Some(&(1, 3)));
            night.reports("Fixed again.").await;
            night.reports(NO).await;
            assert_eq!(night.asked().await.len(), 2, "one more is one more");
        } else {
            assert_eq!(night.task("NOY-42").await.status, TaskStatus::Drafted);
        }
    }
}

#[tokio::test]
async fn a_check_without_a_clear_answer_is_a_question() {
    let night = with_list(vec![
        listed("codex", true, None),
        listed("antigravity", false, Some(1)),
        listed("codex", true, None),
    ])
    .await;
    night.reports("Built.").await;
    night.reports("Looks fine to me.").await;
    assert_eq!(night.runs().await.len(), 2);
    assert!(night.asked().await[0].contains("Looks fine to me."));
    let id = night.task("NOY-42").await.id;
    go_on(&*night.db.lock().await, &id, false, Utc::now()).unwrap();
    night.tick().await;
    assert_eq!(night.places().await.last(), Some(&(3, 1)));
}

#[tokio::test]
async fn a_chat_that_cannot_go_on_is_replaced_by_the_same_agent() {
    let night = with_list(vec![
        listed("codex", true, None),
        listed("antigravity", false, Some(1)),
    ])
    .await;
    night.reports("Built.").await;
    night.reports(NO).await;
    night
        .ends(RunStatus::Failed, Some("Its session is gone."))
        .await;
    let again = night.runs().await.pop().unwrap().request;
    assert_eq!((again.agent.as_str(), &again.continues), ("codex", &None));
    assert!(again.prompt.contains("empty cart"));
    night.ends(RunStatus::Failed, Some("Signed out.")).await;
    assert_eq!(night.asked().await, ["Signed out."], "nobody else is taken");
}

#[tokio::test]
async fn a_used_up_plan_waits_and_says_when_or_somebody_else_is_named() {
    let night = with_list(vec![
        listed("codex", true, None),
        listed("antigravity", true, None),
    ])
    .await;
    night.limit("antigravity", 100.0).await;
    night.reports("Built.").await;
    night.tick().await;
    assert_eq!(night.runs().await.len(), 1, "no other agent is taken");
    let wait = night.task("NOY-42").await.wait;
    assert!(matches!(
        wait,
        Some(WaitReason::Quota {
            resumes_at: Some(_)
        })
    ));
    let asked = night.asked().await;
    assert_eq!(asked.len(), 1, "said once: {asked:?}");
    assert!(
        asked[0].contains("Antigravity") && asked[0].contains("used up"),
        "{asked:?}"
    );
    let id = night.task("NOY-42").await.id;
    let other = WantedStep {
        agent: Some("codex".into()),
        ..WantedStep::default()
    };
    name_another(&*night.db.lock().await, &id, None, &other, Utc::now()).unwrap();
    night.tick().await;
    let now = night.runs().await.pop().unwrap().request;
    assert_eq!(now.agent, "codex");
    assert!(now.prompt.contains("What antigravity does"));
}
