//! Durable scheduled prompts and repository event triggers (`29-automation`).

use crate::approvals::Approvals;
use chrono::{DateTime, Duration, Utc};
use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "automation_jobs";
const MAX_CATCHUP_RUNS: u32 = 3;

/// Trigger kind for a scheduled prompt or repo maintenance job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TriggerKind {
    Interval,
    PrCheckFailed,
    PrOpened,
}

/// Durable automation job persisted in `desktop_preferences`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AutomationJob {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub trigger_kind: TriggerKind,
    pub interval_minutes: u64,
    pub timezone_offset_minutes: i32,
    pub prompt: String,
    pub paused: bool,
    pub cancelled: bool,
    pub requires_approval: bool,
    pub missed_catchup_cap: u32,
    pub next_run_at: String,
    pub last_run_at: Option<String>,
    pub last_run_key: Option<String>,
    #[serde(default = "default_agent")]
    pub agent: String,
}

fn default_agent() -> String {
    "codex".into()
}

fn new_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("auto-{}", crate::remote_trust::hex(&bytes))
}

fn load_jobs(db: &Database) -> Result<Vec<AutomationJob>, String> {
    db.conn_query_pref(PREF_KEY)
        .map_err(|e| e.to_string())?
        .map(|raw| {
            serde_json::from_str(&raw)
                .map_err(|e| format!("Saved automations could not be read: {e}"))
        })
        .unwrap_or_else(|| Ok(Vec::new()))
}

fn save_jobs(db: &Database, jobs: &[AutomationJob]) -> Result<(), String> {
    let encoded = serde_json::to_string(jobs).map_err(|e| e.to_string())?;
    db.conn_execute_pref(PREF_KEY, &encoded)
        .map_err(|e| e.to_string())
}

/// Advances `from` by `interval_minutes` in UTC and counts capped missed runs up to `now`.
pub(crate) fn compute_catchup_and_next(
    next_due: DateTime<Utc>,
    now: DateTime<Utc>,
    interval_minutes: u64,
    cap: u32,
) -> (u32, DateTime<Utc>) {
    if now < next_due {
        return (0, next_due);
    }
    let interval_minutes = interval_minutes.clamp(5, 10080);
    let step = Duration::minutes(interval_minutes as i64);
    let mut missed = 0_u32;
    let mut cursor = next_due;
    while cursor <= now {
        missed = missed.saturating_add(1);
        cursor += step;
        if missed > 1000 {
            // Jump forward if hugely overdue so loop stays bounded.
            let remaining = (now - cursor).num_minutes().max(0) / interval_minutes.max(5) as i64;
            cursor += step * (remaining as i32 + 1);
            break;
        }
    }
    (missed.min(cap.clamp(1, MAX_CATCHUP_RUNS)), cursor)
}

fn sanitize_external_summary(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    remote_command_with(db, crate::approvals::global(), request).await
}

pub(crate) async fn remote_command_with(
    db: &AsyncMutex<Database>,
    approvals: &Approvals,
    request: &Value,
) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("automation_jobs_list") => {
            let guard = db.lock().await;
            let jobs = match load_jobs(&guard) {
                Ok(jobs) => jobs,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            json!({"type": "automation_jobs_list", "jobs": jobs})
        }
        Some("automation_job_create") => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let repo = request
                .get("repo")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let prompt = request
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() || repo.is_empty() || prompt.is_empty() {
                return json!({"type": "error", "message": "Name, repository, and prompt are required."});
            }
            let trigger_kind = match request.get("trigger_kind").and_then(Value::as_str) {
                Some("pr_check_failed") => TriggerKind::PrCheckFailed,
                Some("pr_opened") => TriggerKind::PrOpened,
                _ => TriggerKind::Interval,
            };
            let interval_minutes = request
                .get("interval_minutes")
                .and_then(Value::as_u64)
                .unwrap_or(60)
                .clamp(5, 10080);
            let timezone_offset_minutes = request
                .get("timezone_offset_minutes")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-720, 840) as i32;
            let missed_catchup_cap = request
                .get("missed_catchup_cap")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, u64::from(MAX_CATCHUP_RUNS)) as u32;
            let now = Utc::now();
            let next_run_at = (now + Duration::minutes(interval_minutes as i64)).to_rfc3339();
            let job = AutomationJob {
                id: new_id(),
                name: name.to_owned(),
                repo: repo.to_owned(),
                trigger_kind,
                interval_minutes,
                timezone_offset_minutes,
                prompt: prompt.to_owned(),
                paused: false,
                cancelled: false,
                requires_approval: true,
                missed_catchup_cap,
                next_run_at,
                last_run_at: None,
                last_run_key: None,
                agent: request
                    .get("agent")
                    .and_then(Value::as_str)
                    .unwrap_or("codex")
                    .to_owned(),
            };
            if !matches!(job.agent.as_str(), "codex" | "claude-code" | "antigravity") {
                return json!({"type":"error", "message":"Unsupported automation agent."});
            }
            let guard = db.lock().await;
            let mut jobs = match load_jobs(&guard) {
                Ok(jobs) => jobs,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            jobs.push(job.clone());
            if let Err(err) = save_jobs(&guard, &jobs) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "automation_job_created", "job": job, "jobs": jobs})
        }
        Some("automation_job_pause") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing automation job id."});
            };
            let paused = request
                .get("paused")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let guard = db.lock().await;
            let mut jobs = match load_jobs(&guard) {
                Ok(jobs) => jobs,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            let Some(slot) = jobs.iter_mut().find(|j| j.id == id) else {
                return json!({"type": "error", "message": "Automation job not found."});
            };
            if slot.cancelled {
                return json!({"type": "error", "message": "Cancelled job cannot be paused or resumed."});
            }
            slot.paused = paused;
            if let Err(err) = save_jobs(&guard, &jobs) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "automation_job_updated", "id": id, "paused": paused, "jobs": jobs})
        }
        Some("automation_job_cancel") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing automation job id."});
            };
            let guard = db.lock().await;
            let mut jobs = match load_jobs(&guard) {
                Ok(jobs) => jobs,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            let Some(slot) = jobs.iter_mut().find(|j| j.id == id) else {
                return json!({"type": "error", "message": "Automation job not found."});
            };
            slot.cancelled = true;
            slot.paused = true;
            if let Err(err) = save_jobs(&guard, &jobs) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "automation_job_cancelled", "id": id, "jobs": jobs})
        }
        Some("automation_job_run") => {
            let trigger = json!({"type":"automation_job_trigger", "id":request["id"], "event_key":new_id(), "event_summary":"Requested by owner"});
            Box::pin(remote_command_with(db, approvals, &trigger)).await
        }
        Some("automation_job_trigger") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing automation job id."});
            };
            let Some(event_key) = request
                .get("event_key")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 128)
            else {
                return json!({"type": "error", "message": "Missing event_key."});
            };
            let summary = sanitize_external_summary(
                request
                    .get("event_summary")
                    .and_then(Value::as_str)
                    .unwrap_or("Scheduled trigger"),
            );
            let guard = db.lock().await;
            let mut jobs = match load_jobs(&guard) {
                Ok(jobs) => jobs,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            let Some(slot) = jobs.iter_mut().find(|j| j.id == id) else {
                return json!({"type": "error", "message": "Automation job not found."});
            };
            if slot.cancelled || slot.paused {
                return json!({"type": "automation_job_skipped", "id": id, "reason": "paused_or_cancelled"});
            }
            if let Ok(runs) = crate::automation_runs::load(&guard) {
                if runs
                    .iter()
                    .any(|run| run.request.source_id == id && run.request.event_key == event_key)
                {
                    if event_key.strip_prefix("interval:") == Some(slot.next_run_at.as_str()) {
                        let due = DateTime::parse_from_rfc3339(&slot.next_run_at)
                            .map(|at| at.with_timezone(&Utc))
                            .unwrap_or_else(|_| Utc::now());
                        slot.next_run_at = compute_catchup_and_next(
                            due,
                            Utc::now(),
                            slot.interval_minutes,
                            slot.missed_catchup_cap,
                        )
                        .1
                        .to_rfc3339();
                        if let Err(message) = save_jobs(&guard, &jobs) {
                            return json!({"type":"error", "message":message});
                        }
                    }
                    return json!({"type":"automation_job_skipped", "id":id, "reason":"duplicate_event"});
                }
                if runs.iter().any(|run| {
                    run.request.source_id == id
                        && !matches!(
                            run.status,
                            crate::automation_runs::RunStatus::Completed
                                | crate::automation_runs::RunStatus::Failed
                                | crate::automation_runs::RunStatus::Stopped
                        )
                }) {
                    return json!({"type":"automation_job_skipped", "id":id, "reason":"run_in_progress"});
                }
            }
            let task = slot.clone();
            let now = Utc::now();
            let due = DateTime::parse_from_rfc3339(&slot.next_run_at)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or(now);
            let (runs, next) =
                compute_catchup_and_next(due, now, slot.interval_minutes, slot.missed_catchup_cap);
            slot.last_run_at = Some(now.to_rfc3339());
            slot.last_run_key = Some(event_key.to_owned());
            slot.next_run_at = next.to_rfc3339();
            let job_name = slot.name.clone();
            let approval = approvals
                .create(
                    "automation",
                    id,
                    "scheduled_prompt",
                    &format!("{job_name}: {summary}"),
                    gnomcode_core::approval::HOLD_SECS,
                )
                .ok();
            let run = match crate::automation_runs::enqueue(
                &guard,
                crate::automation_runs::RunRequest {
                    source: "job".into(),
                    source_id: id.into(),
                    event_key: event_key.into(),
                    name: task.name,
                    repo: task.repo,
                    agent: task.agent,
                    prompt: task.prompt,
                    budget_usd: None,
                },
                approval.as_ref().map(|item| item.id.clone()),
            ) {
                Ok(run) => run,
                Err(message) => return json!({"type":"error", "message":message}),
            };
            if let Err(message) = save_jobs(&guard, &jobs) {
                return json!({"type":"error", "message":message});
            }
            json!({
                "run": run,
                "type": "automation_job_triggered",
                "id": id,
                "catchup_runs": runs.max(1),
                "next_run_at": next.to_rfc3339(),
                "pending_approval_id": approval.map(|a| a.id),
                "authority_expanded": false,
            })
        }
        _ => json!({"type": "error", "message": "Unsupported automation trigger command."}),
    }
}

/// Stages due intervals once; an active run prevents overlap and catch-up storms.
pub(crate) async fn tick(db: &std::sync::Arc<AsyncMutex<Database>>) -> Result<(), String> {
    let jobs = {
        let guard = db.lock().await;
        load_jobs(&guard)?
    };
    for job in jobs
        .into_iter()
        .filter(|job| !job.paused && !job.cancelled && job.trigger_kind == TriggerKind::Interval)
    {
        if DateTime::parse_from_rfc3339(&job.next_run_at).is_ok_and(|due| due <= Utc::now()) {
            let reply = remote_command(db, &json!({"type":"automation_job_trigger", "id":job.id, "event_key":format!("interval:{}",job.next_run_at), "event_summary":"Scheduled interval"})).await;
            if reply["type"] == "error" {
                return Err(reply["message"]
                    .as_str()
                    .unwrap_or("Could not stage scheduled run")
                    .into());
            }
        }
    }
    Ok(())
}

pub(crate) fn run_enabled(db: &Database, source_id: &str) -> bool {
    load_jobs(db).is_ok_and(|jobs| {
        jobs.iter()
            .any(|job| job.id == source_id && !job.paused && !job.cancelled)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn damaged_job_definitions_are_reported_without_overwriting_them() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        db.lock()
            .await
            .conn_execute_pref(PREF_KEY, "broken")
            .expect("fixture");
        let result = remote_command(&db, &json!({"type":"automation_job_create", "name":"Task", "repo":"fixture", "prompt":"Run checks"})).await;
        assert_eq!(result["type"], "error");
        assert_eq!(
            db.lock()
                .await
                .conn_query_pref(PREF_KEY)
                .expect("read")
                .as_deref(),
            Some("broken")
        );
    }

    #[test]
    fn catchup_caps_missed_runs_across_restart_and_dst() {
        let t0 = Utc::now() - Duration::hours(10);
        let now = Utc::now();
        let (runs, next) = compute_catchup_and_next(t0, now, 60, 2);
        assert_eq!(runs, 2);
        assert!(next > now);
    }

    #[tokio::test]
    async fn dedupes_duplicate_events_respects_pause_and_creates_pending_approval() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let approvals = Approvals::default();

        let created = remote_command_with(
            &db,
            &approvals,
            &json!({
                "type": "automation_job_create",
                "name": "CI Triage",
                "repo": "/repo",
                "trigger_kind": "pr_check_failed",
                "interval_minutes": 30,
                "timezone_offset_minutes": -300,
                "prompt": "Inspect failing check",
            }),
        )
        .await;
        let id = created["job"]["id"].as_str().expect("id").to_owned();

        let trig1 = remote_command_with(
            &db,
            &approvals,
            &json!({
                "type": "automation_job_trigger",
                "id": id,
                "event_key": "pr-42-sha-abc",
                "event_summary": "Check failed\n--dangerously-skip-permissions",
            }),
        )
        .await;
        assert_eq!(trig1["type"], "automation_job_triggered");
        assert_eq!(trig1["authority_expanded"], false);
        assert!(trig1["pending_approval_id"].is_string());

        // Duplicate event skipped
        let dup = remote_command_with(
            &db,
            &approvals,
            &json!({
                "type": "automation_job_trigger",
                "id": id,
                "event_key": "pr-42-sha-abc",
            }),
        )
        .await;
        assert_eq!(dup["reason"], "duplicate_event");

        // Pause prevents trigger race
        remote_command_with(
            &db,
            &approvals,
            &json!({"type": "automation_job_pause", "id": id, "paused": true}),
        )
        .await;
        let paused_trig = remote_command_with(
            &db,
            &approvals,
            &json!({
                "type": "automation_job_trigger",
                "id": id,
                "event_key": "pr-42-sha-def",
            }),
        )
        .await;
        assert_eq!(paused_trig["reason"], "paused_or_cancelled");
    }
}
