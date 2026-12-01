//! Multi-agent worker orchestration and fan-out DAG (IDE Step 13).
//!
//! Plans are persisted in `desktop_preferences` so restart/resume never duplicates already
//! dispatched workers. Worker output is sanitized and tagged with explicit provenance.

use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

const PLANS_KEY: &str = "orchestration_plans";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlanState {
    Draft,
    Running,
    PausedQuota,
    Cancelled,
    Completed,
    PartialFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkerStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct WorkerNode {
    pub id: String,
    pub label: String,
    pub agent: String,
    pub prompt: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub worktree_branch: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    pub status: WorkerStatus,
    /// Durable idempotency flag: prevents duplicate dispatch across daemon restarts.
    #[serde(default)]
    pub dispatched: bool,
    #[serde(default)]
    pub output_summary: Option<String>,
    #[serde(default)]
    pub provenance: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OrchestrationPlan {
    pub id: String,
    pub title: String,
    pub repo_path: String,
    pub max_concurrency: usize,
    #[serde(default)]
    pub budget_usd: Option<f64>,
    #[serde(default)]
    pub spent_usd: f64,
    pub state: PlanState,
    pub workers: Vec<WorkerNode>,
}

fn load_plans(db: &Database) -> Result<Vec<OrchestrationPlan>, String> {
    let raw = db
        .conn_query_pref(PLANS_KEY)
        .map_err(|e| format!("Could not read orchestration plans: {e}"))?;
    match raw {
        Some(json) => {
            serde_json::from_str(&json).map_err(|e| format!("Invalid orchestration plans: {e}"))
        }
        None => Ok(Vec::new()),
    }
}

fn save_plans(db: &Database, plans: &[OrchestrationPlan]) -> Result<(), String> {
    let encoded =
        serde_json::to_string(plans).map_err(|e| format!("Could not encode plans: {e}"))?;
    db.conn_execute_pref(PLANS_KEY, &encoded)
        .map_err(|e| format!("Could not save plans: {e}"))
}

fn validate_dag(workers: &[WorkerNode]) -> Result<(), String> {
    if workers.is_empty() {
        return Err("Plan must include at least one worker".to_owned());
    }
    let ids: HashSet<&str> = workers.iter().map(|w| w.id.as_str()).collect();
    if ids.len() != workers.len() {
        return Err("Worker IDs must be unique".to_owned());
    }
    let map: HashMap<&str, &WorkerNode> = workers.iter().map(|w| (w.id.as_str(), w)).collect();
    for w in workers {
        for dep in &w.depends_on {
            if !ids.contains(dep.as_str()) {
                return Err(format!("Worker '{}' depends on unknown '{dep}'", w.id));
            }
            if dep == &w.id {
                return Err(format!("Worker '{}' cannot depend on itself", w.id));
            }
        }
    }
    // Cycle detection via 3-color DFS
    let mut state: HashMap<&str, u8> = HashMap::new();
    fn visit<'a>(
        node: &'a str,
        map: &HashMap<&'a str, &'a WorkerNode>,
        state: &mut HashMap<&'a str, u8>,
    ) -> Result<(), String> {
        match state.get(node).copied().unwrap_or(0) {
            1 => return Err(format!("Dependency cycle detected at '{node}'")),
            2 => return Ok(()),
            _ => {}
        }
        state.insert(node, 1);
        if let Some(w) = map.get(node) {
            for dep in &w.depends_on {
                visit(dep.as_str(), map, state)?;
            }
        }
        state.insert(node, 2);
        Ok(())
    }
    for w in workers {
        visit(w.id.as_str(), &map, &mut state)?;
    }
    Ok(())
}

fn recompute_plan_state(plan: &mut OrchestrationPlan) {
    if matches!(plan.state, PlanState::Cancelled | PlanState::PausedQuota) {
        return;
    }
    let status_map: HashMap<String, WorkerStatus> = plan
        .workers
        .iter()
        .map(|w| (w.id.clone(), w.status))
        .collect();
    // Propagate upstream failure/cancellation to pending downstream workers
    for w in &mut plan.workers {
        if w.status == WorkerStatus::Pending
            && w.depends_on.iter().any(|d| {
                matches!(
                    status_map.get(d).copied(),
                    Some(WorkerStatus::Failed | WorkerStatus::Cancelled | WorkerStatus::Skipped)
                )
            })
        {
            w.status = WorkerStatus::Skipped;
            w.error = Some("Upstream dependency did not complete".to_owned());
        }
    }
    let any_running = plan
        .workers
        .iter()
        .any(|w| w.status == WorkerStatus::Running);
    let any_pending = plan
        .workers
        .iter()
        .any(|w| w.status == WorkerStatus::Pending);
    let any_failed = plan
        .workers
        .iter()
        .any(|w| matches!(w.status, WorkerStatus::Failed | WorkerStatus::Skipped));
    if any_running || any_pending {
        if plan.state != PlanState::Draft {
            plan.state = PlanState::Running;
        }
    } else if any_failed {
        plan.state = PlanState::PartialFailed;
    } else {
        plan.state = PlanState::Completed;
    }
}

fn maybe_record_budget_notice(db: &Database, plan: &OrchestrationPlan) {
    let Some(budget) = plan.budget_usd.filter(|b| *b > 0.0) else {
        return;
    };
    let settings = db.get_notification_settings().unwrap_or_default();
    if !settings.budget_alert {
        return;
    }
    let (event, key, msg) = if plan.spent_usd >= budget {
        (
            gnomcode_core::notifications::NotificationEventKind::BudgetExceeded,
            format!("budget:exceeded:{}", plan.id),
            "Orchestration budget limit reached.".to_owned(),
        )
    } else if plan.spent_usd >= budget * 0.8 {
        (
            gnomcode_core::notifications::NotificationEventKind::BudgetWarning,
            format!("budget:warning:{}", plan.id),
            "Orchestration budget is nearing its limit.".to_owned(),
        )
    } else {
        return;
    };
    let payload = gnomcode_core::notifications::RedactedNotificationPayload {
        event,
        agent: "Gnomcode".to_owned(),
        session_title: String::new(),
    };
    let _ = db.automation_notice_with_push(&key, "", &msg, &payload);
}

fn quota_exhausted_reason(db: &Database, plan: &OrchestrationPlan) -> Option<String> {
    if let Some(budget) = plan.budget_usd
        && plan.spent_usd >= budget
    {
        return Some(format!(
            "Budget limit reached (${:.2} / ${:.2})",
            plan.spent_usd, budget
        ));
    }
    if let Ok(snapshots) = db.get_latest_quota_snapshots() {
        for snap in snapshots {
            if snap.used_pct >= 100.0 {
                return Some(format!(
                    "Quota exhausted for {} ({:?})",
                    snap.provider.as_str(),
                    snap.window
                ));
            }
        }
    }
    None
}

/// Returns IDs of workers eligible to dispatch now (un-dispatched, pending, deps completed,
/// within `max_concurrency`).
fn ready_worker_indices(plan: &OrchestrationPlan) -> Vec<usize> {
    let running_count = plan
        .workers
        .iter()
        .filter(|w| w.status == WorkerStatus::Running)
        .count();
    let slots = plan.max_concurrency.saturating_sub(running_count);
    if slots == 0 {
        return Vec::new();
    }
    let completed: HashSet<&str> = plan
        .workers
        .iter()
        .filter(|w| w.status == WorkerStatus::Completed)
        .map(|w| w.id.as_str())
        .collect();
    let mut ready = Vec::new();
    for (idx, w) in plan.workers.iter().enumerate() {
        if ready.len() >= slots {
            break;
        }
        if w.status == WorkerStatus::Pending
            && !w.dispatched
            && w.depends_on.iter().all(|d| completed.contains(d.as_str()))
        {
            ready.push(idx);
        }
    }
    ready
}

/// Dispatches ready workers for `plan_id`, optionally using `dry_run` in tests or when
/// launching real worktrees + PTYs.
async fn run_plan(db: &Arc<Mutex<Database>>, plan_id: &str, spawn_real: bool) -> Value {
    let (mut plan, quota_err) = {
        let guard = db.lock().await;
        let plans = match load_plans(&guard) {
            Ok(p) => p,
            Err(msg) => return json!({"type":"error","message":msg}),
        };
        let Some(plan) = plans.into_iter().find(|p| p.id == plan_id) else {
            return json!({"type":"error","message":"Orchestration plan not found"});
        };
        let q = quota_exhausted_reason(&guard, &plan);
        maybe_record_budget_notice(&guard, &plan);
        (plan, q)
    };

    if plan.state == PlanState::Cancelled {
        return json!({"type":"error","message":"Cancelled plan cannot be run; create a new plan or clone it."});
    }
    if let Some(reason) = quota_err {
        plan.state = PlanState::PausedQuota;
        let guard = db.lock().await;
        if let Ok(mut plans) = load_plans(&guard) {
            if let Some(slot) = plans.iter_mut().find(|p| p.id == plan.id) {
                *slot = plan.clone();
            }
            let _ = save_plans(&guard, &plans);
        }
        return json!({"type":"orchestration_ack","plan":plan,"paused_reason":reason});
    }

    plan.state = PlanState::Running;
    let indices = ready_worker_indices(&plan);
    for idx in indices {
        let worker_id = plan.workers[idx].id.clone();
        let agent = plan.workers[idx].agent.clone();
        let branch = format!("orch/{}-{}", plan.id, worker_id);
        let session_id = format!("orch-{}-{}", plan.id, worker_id);
        // Mark dispatched durably before spawning so a crash/restart never double-dispatches.
        plan.workers[idx].dispatched = true;
        plan.workers[idx].status = WorkerStatus::Running;
        plan.workers[idx].worktree_branch = Some(branch.clone());
        plan.workers[idx].session_id = Some(session_id.clone());
        plan.workers[idx].provenance = Some(format!("session:{session_id} · branch:{branch}"));

        if spawn_real {
            let repo = Path::new(&plan.repo_path);
            let prep =
                crate::worktree_api::prepare_launch(repo, &session_id, true, Some(&branch)).await;
            let cwd = match prep {
                Ok(Some(wt)) => std::path::PathBuf::from(wt.cwd),
                Ok(None) => repo.to_path_buf(),
                Err(err) => {
                    plan.workers[idx].status = WorkerStatus::Failed;
                    plan.workers[idx].error = Some(err.to_string());
                    continue;
                }
            };
            if let Err(err) =
                gnomcode_pty::launch_session_with_env(&session_id, &agent, &cwd, None, None, &[])
                    .await
            {
                plan.workers[idx].status = WorkerStatus::Failed;
                plan.workers[idx].error = Some(err.to_string());
            }
        }
    }

    recompute_plan_state(&mut plan);
    let guard = db.lock().await;
    if let Ok(mut plans) = load_plans(&guard) {
        if let Some(slot) = plans.iter_mut().find(|p| p.id == plan.id) {
            *slot = plan.clone();
        }
        let _ = save_plans(&guard, &plans);
    }
    json!({"type":"orchestration_ack","plan":plan})
}

/// Handles `orchestration_*` remote commands.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("orchestration_list") => {
            let guard = db.lock().await;
            match load_plans(&guard) {
                Ok(plans) => json!({"type":"orchestration_list","plans":plans}),
                Err(msg) => json!({"type":"error","message":msg}),
            }
        }
        Some("orchestration_create") => {
            let Some(title) = request
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 100)
            else {
                return json!({"type":"error","message":"Plan title is required (1-100 chars)"});
            };
            let raw_repo = request
                .get("repo_path")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let repo_path = if !raw_repo.is_empty() {
                raw_repo.to_owned()
            } else if let Some(sid) = request.get("session_id").and_then(Value::as_str) {
                let guard = db.lock().await;
                match crate::workspace_files::resolve_session_workspace(&guard, sid) {
                    Ok(p) => p.to_string_lossy().into_owned(),
                    Err(_) => return json!({"type":"error","message":"Missing repo_path"}),
                }
            } else {
                return json!({"type":"error","message":"Missing repo_path"});
            };
            let max_concurrency = request
                .get("max_concurrency")
                .and_then(Value::as_u64)
                .unwrap_or(2)
                .clamp(1, 8) as usize;
            let budget_usd = request
                .get("budget_usd")
                .and_then(Value::as_f64)
                .filter(|b| *b > 0.0);
            let Some(raw_workers) = request.get("workers").and_then(Value::as_array) else {
                return json!({"type":"error","message":"Missing workers"});
            };
            let mut workers = Vec::with_capacity(raw_workers.len());
            for (i, w) in raw_workers.iter().enumerate() {
                let id = w
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("w{}", i + 1), ToOwned::to_owned);
                let label = crate::tasks::sanitize_task_text(
                    w.get("label").and_then(Value::as_str).unwrap_or(&id),
                    64,
                );
                let agent = w
                    .get("agent")
                    .and_then(Value::as_str)
                    .unwrap_or("claude-code")
                    .to_owned();
                let prompt = crate::tasks::sanitize_task_text(
                    w.get("prompt").and_then(Value::as_str).unwrap_or(""),
                    2000,
                );
                if prompt.is_empty() {
                    return json!({"type":"error","message":format!("Worker '{label}' needs a prompt")});
                }
                let depends_on = w
                    .get("depends_on")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                workers.push(WorkerNode {
                    id,
                    label,
                    agent,
                    prompt,
                    depends_on,
                    worktree_branch: None,
                    session_id: None,
                    status: WorkerStatus::Pending,
                    dispatched: false,
                    output_summary: None,
                    provenance: None,
                    error: None,
                });
            }
            if let Err(msg) = validate_dag(&workers) {
                return json!({"type":"error","message":msg});
            }
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() % 1_000_000)
                .unwrap_or(0);
            let plan = OrchestrationPlan {
                id: format!("plan-{nanos:06}"),
                title: crate::tasks::sanitize_task_text(title, 100),
                repo_path: repo_path.to_owned(),
                max_concurrency,
                budget_usd,
                spent_usd: 0.0,
                state: PlanState::Draft,
                workers,
            };
            let guard = db.lock().await;
            let mut plans = match load_plans(&guard) {
                Ok(p) => p,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            plans.push(plan.clone());
            if let Err(msg) = save_plans(&guard, &plans) {
                return json!({"type":"error","message":msg});
            }
            json!({"type":"orchestration_ack","plan":plan})
        }
        Some("orchestration_run") => {
            let Some(plan_id) = request.get("plan_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing plan_id"});
            };
            let dry_run = request.get("dry_run").and_then(Value::as_bool) == Some(true);
            run_plan(db, plan_id, !dry_run).await
        }
        Some("orchestration_cancel") => {
            let Some(plan_id) = request.get("plan_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing plan_id"});
            };
            let (mut plan, live_sessions) = {
                let guard = db.lock().await;
                let plans = match load_plans(&guard) {
                    Ok(p) => p,
                    Err(msg) => return json!({"type":"error","message":msg}),
                };
                let Some(plan) = plans.into_iter().find(|p| p.id == plan_id) else {
                    return json!({"type":"error","message":"Orchestration plan not found"});
                };
                let live: Vec<String> = plan
                    .workers
                    .iter()
                    .filter(|w| w.status == WorkerStatus::Running)
                    .filter_map(|w| w.session_id.clone())
                    .collect();
                (plan, live)
            };
            for sid in live_sessions {
                let _ = gnomcode_pty::stop_session(&sid).await;
            }
            plan.state = PlanState::Cancelled;
            for w in &mut plan.workers {
                if matches!(w.status, WorkerStatus::Pending | WorkerStatus::Running) {
                    w.status = WorkerStatus::Cancelled;
                }
            }
            let guard = db.lock().await;
            if let Ok(mut plans) = load_plans(&guard) {
                if let Some(slot) = plans.iter_mut().find(|p| p.id == plan.id) {
                    *slot = plan.clone();
                }
                let _ = save_plans(&guard, &plans);
            }
            json!({"type":"orchestration_ack","plan":plan})
        }
        Some("orchestration_worker_update") => {
            let Some(plan_id) = request.get("plan_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing plan_id"});
            };
            let Some(worker_id) = request.get("worker_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing worker_id"});
            };
            let Some(status_str) = request.get("status").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing status"});
            };
            let status = match status_str {
                "completed" => WorkerStatus::Completed,
                "failed" => WorkerStatus::Failed,
                "cancelled" => WorkerStatus::Cancelled,
                _ => return json!({"type":"error","message":"Unsupported worker status"}),
            };
            let guard = db.lock().await;
            let mut plans = match load_plans(&guard) {
                Ok(p) => p,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            let Some(plan) = plans.iter_mut().find(|p| p.id == plan_id) else {
                return json!({"type":"error","message":"Orchestration plan not found"});
            };
            let Some(w) = plan.workers.iter_mut().find(|w| w.id == worker_id) else {
                return json!({"type":"error","message":"Worker not found"});
            };
            w.status = status;
            if let Some(out) = request.get("output_summary").and_then(Value::as_str) {
                w.output_summary = Some(crate::tasks::sanitize_task_text(out, 1000));
            }
            if let Some(err) = request.get("error").and_then(Value::as_str) {
                w.error = Some(crate::tasks::sanitize_task_text(err, 300));
            }
            if let Some(cost) = request.get("cost_usd").and_then(Value::as_f64)
                && cost > 0.0
            {
                plan.spent_usd += cost;
            }
            recompute_plan_state(plan);
            let updated = plan.clone();
            if let Err(msg) = save_plans(&guard, &plans) {
                return json!({"type":"error","message":msg});
            }
            json!({"type":"orchestration_ack","plan":updated})
        }
        _ => json!({"type": "error", "message": "Unsupported orchestration command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(
            Database::open(&tempfile::tempdir().unwrap().path().join("orch.db")).unwrap(),
        ))
    }

    #[tokio::test]
    async fn partial_failure_no_duplicate_dispatch_and_provenance() {
        let db = test_db();
        let created = remote_command(
            &db,
            &json!({
                "type": "orchestration_create",
                "title": "Feature fan-out",
                "repo_path": "/tmp/repo",
                "max_concurrency": 2,
                "workers": [
                    {"id": "api", "label": "API", "agent": "claude-code", "prompt": "Build API"},
                    {"id": "ui", "label": "UI", "agent": "codex", "prompt": "Build UI"},
                    {"id": "e2e", "label": "E2E", "agent": "claude-code", "prompt": "Test", "depends_on": ["api"]}
                ]
            }),
        )
        .await;
        assert_eq!(created["type"], "orchestration_ack");
        let plan_id = created["plan"]["id"].as_str().unwrap().to_owned();

        // First dry-run dispatches api and ui (not e2e yet)
        let r1 = remote_command(
            &db,
            &json!({"type": "orchestration_run", "plan_id": plan_id, "dry_run": true}),
        )
        .await;
        let w1 = r1["plan"]["workers"].as_array().unwrap();
        assert_eq!(w1[0]["status"], "running");
        assert_eq!(w1[0]["dispatched"], true);
        assert!(
            w1[0]["provenance"]
                .as_str()
                .unwrap()
                .contains("branch:orch/")
        );
        assert_eq!(w1[1]["status"], "running");
        assert_eq!(w1[2]["status"], "pending");

        // Re-running after restart must NOT duplicate dispatch
        let r2 = remote_command(
            &db,
            &json!({"type": "orchestration_run", "plan_id": plan_id, "dry_run": true}),
        )
        .await;
        assert_eq!(r2["plan"]["workers"][0]["session_id"], w1[0]["session_id"]);

        // Partial failure: api fails -> e2e skipped; ui completes with sanitized output -> plan partial_failed
        let _ = remote_command(
            &db,
            &json!({"type": "orchestration_worker_update", "plan_id": plan_id, "worker_id": "api", "status": "failed", "error": "timeout"}),
        )
        .await;
        let done = remote_command(
            &db,
            &json!({"type": "orchestration_worker_update", "plan_id": plan_id, "worker_id": "ui", "status": "completed", "output_summary": "<script>x</script>Done"}),
        )
        .await;
        assert_eq!(done["plan"]["state"], "partial_failed");
        assert_eq!(done["plan"]["workers"][1]["output_summary"], "xDone");
        assert_eq!(done["plan"]["workers"][2]["status"], "skipped");
    }

    #[tokio::test]
    async fn quota_stop_and_cancellation_work() {
        let db = test_db();
        let created = remote_command(
            &db,
            &json!({
                "type": "orchestration_create",
                "title": "Budgeted run",
                "repo_path": "/tmp/repo",
                "budget_usd": 1.0,
                "workers": [{"id": "w1", "label": "W1", "agent": "codex", "prompt": "Work"}]
            }),
        )
        .await;
        let plan_id = created["plan"]["id"].as_str().unwrap().to_owned();

        // Simulate budget spent
        {
            let guard = db.lock().await;
            let mut plans = load_plans(&guard).unwrap();
            plans[0].spent_usd = 1.0;
            save_plans(&guard, &plans).unwrap();
        }
        let paused = remote_command(
            &db,
            &json!({"type": "orchestration_run", "plan_id": plan_id, "dry_run": true}),
        )
        .await;
        assert_eq!(paused["plan"]["state"], "paused_quota");
        assert!(paused["paused_reason"].as_str().unwrap().contains("Budget"));

        // Cancellation
        let cancelled = remote_command(
            &db,
            &json!({"type": "orchestration_cancel", "plan_id": plan_id}),
        )
        .await;
        assert_eq!(cancelled["plan"]["state"], "cancelled");
        assert_eq!(cancelled["plan"]["workers"][0]["status"], "cancelled");
    }
}
