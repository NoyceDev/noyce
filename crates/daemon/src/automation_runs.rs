//! Durable execution of approved recurring jobs and bot tasks.

use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tokio::sync::Mutex;

const KEY: &str = "automation_runs";
static CONTROL: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RunRequest {
    pub source: String,
    pub source_id: String,
    pub event_key: String,
    pub name: String,
    pub repo: String,
    pub agent: String,
    pub prompt: String,
    pub budget_usd: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunStatus {
    AwaitingApproval,
    Queued,
    Launching,
    WaitingForAgent,
    Delivering,
    Running,
    Completed,
    Failed,
    Stopping,
    Stopped,
}

impl RunStatus {
    fn can_start(self) -> bool {
        self == Self::AwaitingApproval
    }
    fn active(self) -> bool {
        !matches!(self, Self::Completed | Self::Failed | Self::Stopped)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AutomationRun {
    pub id: String,
    #[serde(flatten)]
    pub request: RunRequest,
    pub session_id: String,
    pub approval_id: Option<String>,
    pub status: RunStatus,
    pub created_at: String,
    pub updated_at: String,
    pub error: Option<String>,
    pub saw_busy: bool,
    #[serde(default)]
    pub launched: bool,
    #[serde(default)]
    pub submitted_at: Option<String>,
}

pub(crate) fn load(db: &Database) -> Result<Vec<AutomationRun>, String> {
    db.conn_query_pref(KEY)
        .map_err(|e| e.to_string())?
        .map(|raw| serde_json::from_str(&raw).map_err(|e| e.to_string()))
        .unwrap_or_else(|| Ok(Vec::new()))
}

fn save(db: &Database, runs: &[AutomationRun]) -> Result<(), String> {
    let encoded = serde_json::to_string(runs).map_err(|e| e.to_string())?;
    db.conn_execute_pref(KEY, &encoded)
        .map_err(|e| e.to_string())
}

fn save_one(db: &Database, run: &AutomationRun) -> Result<(), String> {
    let mut runs = load(db)?;
    let slot = runs
        .iter_mut()
        .find(|item| item.id == run.id)
        .ok_or("Run not found")?;
    *slot = run.clone();
    save(db, &runs)?;
    crate::bots::sync_run(db, run)
}

pub(crate) fn enqueue(
    db: &Database,
    request: RunRequest,
    approval_id: Option<String>,
) -> Result<AutomationRun, String> {
    if !matches!(
        request.agent.as_str(),
        "codex" | "claude-code" | "antigravity"
    ) || request.prompt.trim().is_empty()
        || request.prompt.encode_utf16().count() > 16000
    {
        return Err("Choose a supported agent and a task of 1–16000 characters.".into());
    }
    let mut runs = load(db)?;
    if let Some(existing) = runs.iter().find(|run| {
        run.request.source == request.source
            && run.request.source_id == request.source_id
            && run.request.event_key == request.event_key
    }) {
        return Ok(existing.clone());
    }
    if runs.iter().any(|run| {
        run.request.source == request.source
            && run.request.source_id == request.source_id
            && run.status.active()
    }) {
        return Err("This task already has a pending or active run.".into());
    }
    let mut bytes = [0_u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let id = format!("run-{}", crate::remote_trust::hex(&bytes));
    let now = chrono::Utc::now().to_rfc3339();
    let run = AutomationRun {
        session_id: id.clone(),
        id,
        request,
        approval_id,
        status: RunStatus::AwaitingApproval,
        created_at: now.clone(),
        updated_at: now,
        error: None,
        saw_busy: false,
        launched: false,
        submitted_at: None,
    };
    runs.push(run.clone());
    save(db, &runs)?;
    Ok(run)
}

pub(crate) async fn command(db: &Mutex<Database>, request: &Value) -> Value {
    let _control = CONTROL.lock().await;
    let result = async {
        let guard = db.lock().await;
        let mut runs = load(&guard)?;
        if request["type"] == "automation_runs_list" {
            return Ok(json!({"type":"automation_runs_list", "runs":runs}));
        }
        let run = runs
            .iter_mut()
            .find(|run| Some(run.id.as_str()) == request["id"].as_str())
            .ok_or("Run not found")?;
        if request["action"] == "start" && !source_enabled(&guard, run) {
            return Err("The source task is paused, cancelled, or disabled.".into());
        }
        match request["action"].as_str() {
            Some("start") if run.status.can_start() => {
                if let Some(id) = &run.approval_id {
                    crate::approvals::global().cancel(id);
                }
                run.status = RunStatus::Queued;
            }
            Some("stop") if run.status.active() => {
                if let Some(id) = &run.approval_id {
                    crate::approvals::global().cancel(id);
                }
                // Persist the stop intent before touching the process.
                run.status = RunStatus::Stopping;
                run.updated_at = chrono::Utc::now().to_rfc3339();
                let mut stopped = run.clone();
                save(&guard, &runs)?;
                crate::bots::sync_run(&guard, &stopped)?;
                drop(guard);
                stop_owned(&mut stopped).await;
                save_one(&*db.lock().await, &stopped)?;
                return Ok(json!({"type":"automation_run_updated", "run":stopped}));
            }
            _ => return Err("That action is not available for this run.".to_owned()),
        }
        run.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = run.clone();
        save(&guard, &runs)?;
        Ok(json!({"type":"automation_run_updated", "run":updated}))
    }
    .await;
    result.unwrap_or_else(|message: String| json!({"type":"error", "message":message}))
}

async fn launch(db: &Arc<Mutex<Database>>, run: &AutomationRun) -> Result<(), String> {
    let repo = Path::new(&run.request.repo);
    if !repo.is_dir() {
        return Err("The configured project folder is unavailable.".into());
    }
    let branch = format!("automation/{}", run.id);
    let isolated = crate::worktree_api::prepare_launch(repo, &run.session_id, true, Some(&branch))
        .await
        .map_err(|e| e.to_string())?;
    let cwd = isolated
        .as_ref()
        .map_or_else(|| repo.to_path_buf(), |record| record.cwd.clone().into());
    let record = match gnomcode_pty::launch_session_with_env(
        &run.session_id,
        &run.request.agent,
        &cwd,
        None,
        None,
        &[],
    )
    .await
    {
        Ok(record) => record,
        Err(error) => {
            if let Some(isolated) = &isolated {
                crate::worktree_api::abort_launch(isolated).await;
            }
            return Err(error.to_string());
        }
    };
    let saved = {
        let guard = db.lock().await;
        guard
            .save_conversation_launch(
                &record.session_id,
                &record.agent,
                &record.repo_path,
                record.model.as_deref(),
            )
            .and_then(|()| guard.rename_chat(&record.session_id, &run.request.name))
    };
    if let Err(error) = saved {
        let _ = gnomcode_pty::stop_session(&record.session_id).await;
        return Err(error.to_string());
    }
    Ok(())
}

/// Advances durable run state; launch and prompt delivery are claimed before side effects.
pub(crate) async fn tick(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let Ok(_control) = CONTROL.try_lock() else {
        return Ok(());
    };
    let runs = load(&*db.lock().await)?;
    for mut run in runs.into_iter().filter(|run| run.status.active()) {
        if matches!(run.status, RunStatus::AwaitingApproval | RunStatus::Queued)
            && !source_enabled(&*db.lock().await, &run)
        {
            run.status = RunStatus::Stopped;
            run.error =
                Some("The source task was paused, cancelled, or disabled before launch.".into());
            save_one(&*db.lock().await, &run)?;
            continue;
        }
        if run.status == RunStatus::AwaitingApproval {
            if let Some(id) = &run.approval_id {
                match crate::approvals::global().state(id) {
                    Some(gnomcode_core::approval::State::Allowed) => run.status = RunStatus::Queued,
                    Some(gnomcode_core::approval::State::Pending) => continue,
                    _ => {
                        run.status = RunStatus::Failed;
                        run.error = Some("Approval expired, was denied, or was lost after restart. Create a new run to try again.".into());
                    }
                }
            } else {
                continue;
            }
        }
        match run.status {
            RunStatus::Queued => {
                run.status = RunStatus::Launching;
                save_one(&*db.lock().await, &run)?;
                match launch(db, &run).await {
                    Ok(()) => {
                        run.status = RunStatus::WaitingForAgent;
                        run.launched = true;
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error);
                    }
                }
            }
            RunStatus::WaitingForAgent => {
                run.status = RunStatus::Delivering;
                save_one(&*db.lock().await, &run)?;
                match crate::deliver_conversation_prompt(db, &run.session_id, &run.request.prompt)
                    .await
                {
                    Ok(()) => {
                        run.status = RunStatus::Running;
                        run.submitted_at = Some(chrono::Utc::now().to_rfc3339());
                    }
                    Err(crate::HandoffError::NotReady | crate::HandoffError::Busy) => {
                        run.status = RunStatus::WaitingForAgent;
                        continue_if_fresh(&mut run);
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error.to_string());
                    }
                }
            }
            RunStatus::Launching | RunStatus::Delivering => {
                run.status = RunStatus::Failed;
                run.error = Some("Execution was interrupted. Inspect the linked terminal before retrying; the task was not replayed.".into());
            }
            RunStatus::Stopping => stop_owned(&mut run).await,
            RunStatus::Running => match gnomcode_pty::load_session_record(&run.session_id) {
                Ok(record) if gnomcode_pty::host_is_running(&run.session_id).unwrap_or(false) => {
                    let busy = gnomcode_pty::turn_busy(&record).await;
                    let (spent, fresh_idle) = {
                        let guard = db.lock().await;
                        let spent = record
                            .native_id
                            .as_deref()
                            .and_then(|id| guard.observed_session_spend(id).ok().flatten());
                        let fresh_idle = guard
                            .list_active_sessions(1000)
                            .unwrap_or_default()
                            .iter()
                            .any(|session| {
                                Some(session.id.as_str()) == record.native_id.as_deref()
                                    && session.state == gnomcode_core::SessionState::Idle
                                    && run
                                        .submitted_at
                                        .as_deref()
                                        .and_then(|at| {
                                            chrono::DateTime::parse_from_rfc3339(at).ok()
                                        })
                                        .is_some_and(|at| session.last_event_at > at)
                            });
                        (spent, fresh_idle)
                    };
                    if run
                        .request
                        .budget_usd
                        .zip(spent)
                        .is_some_and(|(budget, spent)| spent >= budget)
                    {
                        run.status = RunStatus::Stopping;
                        run.error = Some(
                            "Observed API-equivalent spending reached the configured budget."
                                .into(),
                        );
                        save_one(&*db.lock().await, &run)?;
                        stop_owned(&mut run).await;
                        save_one(&*db.lock().await, &run)?;
                        continue;
                    }
                    let native_state = record.native_id.as_deref().and_then(|id| {
                        db.try_lock()
                            .ok()
                            .and_then(|guard| guard.session_state(id).ok().flatten())
                    });
                    let working = busy == Some(true)
                        || matches!(
                            native_state,
                            Some(
                                gnomcode_core::SessionState::Thinking
                                    | gnomcode_core::SessionState::Tool
                            )
                        );
                    if working {
                        run.saw_busy = true;
                    }
                    if fresh_idle
                        || run.saw_busy
                            && (busy == Some(false)
                                || native_state == Some(gnomcode_core::SessionState::Idle))
                    {
                        run.status = RunStatus::Completed;
                    }
                }
                _ => {
                    run.status = RunStatus::Failed;
                    run.error =
                        Some("Agent process stopped before completion was confirmed.".into());
                }
            },
            _ => {}
        }
        if run.status != RunStatus::WaitingForAgent {
            run.updated_at = chrono::Utc::now().to_rfc3339();
        }
        save_one(&*db.lock().await, &run)?;
    }
    Ok(())
}

fn continue_if_fresh(run: &mut AutomationRun) {
    let expired = chrono::DateTime::parse_from_rfc3339(&run.updated_at).map_or(true, |started| {
        chrono::Utc::now()
            .signed_duration_since(started)
            .num_minutes()
            >= 10
    });
    if expired {
        run.status = RunStatus::Failed;
        run.error = Some("Agent setup did not become ready within ten minutes. Open its terminal to finish setup.".into());
    }
}

fn source_enabled(db: &Database, run: &AutomationRun) -> bool {
    match run.request.source.as_str() {
        "job" => crate::repo_triggers::run_enabled(db, &run.request.source_id),
        "bot" => crate::bots::run_enabled(db, &run.request.source_id),
        _ => false,
    }
}

/// Run slow agent launch separately from existing chat scheduling and quota recovery.
pub(crate) async fn serve(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        if let Err(error) = crate::repo_triggers::tick(&db).await {
            tracing::warn!("recurring task scheduling failed: {error}");
        }
        if let Err(error) = tick(&db).await {
            tracing::warn!("automation execution failed: {error}");
        }
    }
}

async fn stop_owned(run: &mut AutomationRun) {
    let result = match gnomcode_pty::host_is_running(&run.session_id) {
        Ok(false) => Ok(()),
        Ok(true) => gnomcode_pty::stop_session(&run.session_id).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => run.status = RunStatus::Stopped,
        Err(error) => {
            run.status = RunStatus::Stopping;
            run.error = Some(format!("Stop has not been acknowledged: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RunRequest {
        RunRequest {
            source: "job".into(),
            source_id: "one".into(),
            event_key: "due-one".into(),
            name: "Check project".into(),
            repo: "/fixture".into(),
            agent: "codex".into(),
            prompt: "Run project checks".into(),
            budget_usd: None,
        }
    }

    #[test]
    fn duplicate_events_do_not_create_another_worker() {
        let db = Database::open_in_memory().expect("db");
        let first = enqueue(&db, request(), None).expect("enqueue");
        let repeated = enqueue(&db, request(), None).expect("repeat");
        assert_eq!(first.id, repeated.id);
        assert_eq!(load(&db).expect("runs").len(), 1);
        assert_eq!(first.status, RunStatus::AwaitingApproval);
    }

    #[test]
    fn persisted_run_keeps_its_exact_session_and_never_replays_uncertain_delivery() {
        let db = Database::open_in_memory().expect("db");
        let mut run = enqueue(&db, request(), None).expect("enqueue");
        run.status = RunStatus::Delivering;
        save_one(&db, &run).expect("save");
        let restored = load(&db).expect("load").remove(0);
        assert_eq!(restored.session_id, run.session_id);
        assert!(!restored.status.can_start());
    }

    #[tokio::test]
    async fn hosted_worker_receives_prompt_once_and_reports_observed_completion() {
        const CHILD: &str = "GNOMCODE_AUTOMATION_WORKER_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::hosted_worker_receives_prompt_once_and_reports_observed_completion", "--nocapture"])
                .env(CHILD, "1").env("GNOMCODE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let captured = received.clone();
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let health = busy.clone();
        let app = axum::Router::new()
            .route(
                "/input",
                axum::routing::post(
                    move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                        let captured = captured.clone();
                        async move {
                            assert_eq!(headers["authorization"], "Bearer fixture");
                            captured.lock().await.push(body.to_vec());
                            axum::http::StatusCode::OK
                        }
                    },
                ),
            )
            .route(
                "/health",
                axum::routing::get(move || {
                    let health = health.clone();
                    async move {
                        axum::Json(json!({"busy":health.load(std::sync::atomic::Ordering::SeqCst)}))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        let repo = tempfile::tempdir().expect("repo");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let mut spec = request();
        spec.repo = repo.path().to_string_lossy().into_owned();
        let mut run = enqueue(&*db.lock().await, spec, None).expect("enqueue");
        // The preceding launch step owns this real authenticated loopback host.
        run.status = RunStatus::WaitingForAgent;
        save_one(&*db.lock().await, &run).expect("save");
        gnomcode_pty::save_session_record(&gnomcode_pty::SessionRecord {
            session_id: run.session_id.clone(),
            agent: "codex".into(),
            repo_path: run.request.repo.clone(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
        })
        .expect("host record");
        db.lock()
            .await
            .save_conversation_launch(&run.session_id, "codex", &run.request.repo, None)
            .expect("ownership");
        tick(&db).await.expect("deliver");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Running
        );
        let count = received.lock().await.len();
        assert!(count >= 2);
        assert!(
            received
                .lock()
                .await
                .iter()
                .any(|bytes| String::from_utf8_lossy(bytes).contains("Run project checks"))
        );
        busy.store(true, std::sync::atomic::Ordering::SeqCst);
        tick(&db).await.expect("working");
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        tick(&db).await.expect("completion");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Completed
        );
        tick(&db).await.expect("repeat");
        assert_eq!(received.lock().await.len(), count);
        let mut again = load(&*db.lock().await).expect("run").remove(0);
        again.status = RunStatus::Running;
        save_one(&*db.lock().await, &again).expect("running fixture");
        let stop = command(
            &db,
            &json!({"type":"automation_run_action", "id":again.id, "action":"stop"}),
        )
        .await;
        assert_eq!(
            stop["run"]["status"], "stopping",
            "failed stop must not claim the agent stopped"
        );
        assert!(gnomcode_pty::session_file_path(&again.session_id).exists());
        server.abort();
    }

    #[tokio::test]
    async fn due_interval_stages_one_real_run_and_pause_prevents_launch() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let created = crate::repo_triggers::remote_command(&db, &json!({"type":"automation_job_create", "name":"Checks", "repo":"missing-fixture", "prompt":"Run checks"})).await;
        let job_id = created["job"]["id"].as_str().expect("id");
        {
            let guard = db.lock().await;
            let raw = guard
                .conn_query_pref("automation_jobs")
                .expect("pref")
                .expect("jobs");
            let mut jobs: Value = serde_json::from_str(&raw).expect("json");
            jobs[0]["next_run_at"] =
                json!((chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339());
            guard
                .conn_execute_pref("automation_jobs", &jobs.to_string())
                .expect("due");
        }
        crate::repo_triggers::tick(&db).await.expect("stage");
        crate::repo_triggers::tick(&db).await.expect("repeat");
        let runs = load(&*db.lock().await).expect("runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::AwaitingApproval);
        crate::repo_triggers::remote_command(
            &db,
            &json!({"type":"automation_job_pause", "id":job_id, "paused":true}),
        )
        .await;
        let refused = command(
            &db,
            &json!({"type":"automation_run_action", "id":runs[0].id, "action":"start"}),
        )
        .await;
        assert_eq!(refused["type"], "error");
        tick(&db).await.expect("paused");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Stopped
        );
    }
}
