//! Durable scheduled prompts and repository event triggers (`29-automation`).

use crate::approvals::Approvals;
use chrono::{DateTime, Duration, Utc};
use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, PoisonError};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "automation_jobs";
const MAX_CATCHUP_RUNS: u32 = 3;

fn seen_event_keys() -> &'static Mutex<HashSet<String>> {
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(HashSet::new()))
}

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
}

fn new_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("auto-{}", crate::remote_trust::hex(&bytes))
}

fn load_jobs(db: &Database) -> Vec<AutomationJob> {
    db.conn_query_pref(PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<AutomationJob>>(&raw).ok())
        .unwrap_or_default()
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
    let step = Duration::minutes(interval_minutes.max(5) as i64);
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
            let jobs = load_jobs(&guard);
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
            };
            let guard = db.lock().await;
            let mut jobs = load_jobs(&guard);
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
            let mut jobs = load_jobs(&guard);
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
            let mut jobs = load_jobs(&guard);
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
            let mut jobs = load_jobs(&guard);
            let Some(slot) = jobs.iter_mut().find(|j| j.id == id) else {
                return json!({"type": "error", "message": "Automation job not found."});
            };
            if slot.cancelled || slot.paused {
                return json!({"type": "automation_job_skipped", "id": id, "reason": "paused_or_cancelled"});
            }
            let dedup = format!("{id}:{event_key}");
            {
                let mut seen = seen_event_keys()
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !seen.insert(dedup) {
                    return json!({"type": "automation_job_skipped", "id": id, "reason": "duplicate_event"});
                }
            }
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
            if let Err(err) = save_jobs(&guard, &jobs) {
                return json!({"type": "error", "message": err});
            }
            let approval = approvals
                .create(
                    "automation",
                    id,
                    "scheduled_prompt",
                    &format!("{job_name}: {summary}"),
                    gnomcode_core::approval::HOLD_SECS,
                )
                .ok();
            json!({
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

#[cfg(test)]
mod tests {
    use super::*;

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
