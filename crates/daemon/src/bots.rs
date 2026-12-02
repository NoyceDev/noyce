//! Local-first GitHub, Linear, and Slack bot connector inbox (`30-bots`).
//!
//! Keeps code and run state on the owned host, sanitizes untrusted external text,
//! enforces allowlists/budgets, and gates external writes behind explicit approval.

use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const CONNECTORS_KEY: &str = "bot_connectors";
const INBOX_KEY: &str = "bot_inbox";

/// Supported external connector kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConnectorKind {
    Github,
    Linear,
    Slack,
}

/// Opt-in connector configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BotConnector {
    pub kind: ConnectorKind,
    pub enabled: bool,
    pub authorized_targets: Vec<String>,
    pub budget_usd: f64,
    pub token_valid: bool,
}

/// Lifecycle state of a staged bot task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BotTaskState {
    Staged,
    Running,
    NeedsRetry,
    AwaitingWriteApproval,
    Completed,
    Stopped,
}

/// Staged bot task kept on the owned host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BotTask {
    pub id: String,
    pub event_id: String,
    pub connector: ConnectorKind,
    pub target: String,
    pub branch: String,
    pub untrusted_summary: String,
    pub state: BotTaskState,
    pub spent_usd: f64,
    pub test_evidence: Option<String>,
    pub write_approved: bool,
    pub last_error: Option<String>,
}

fn load_json<T: for<'de> Deserialize<'de>>(db: &Database, key: &str) -> Vec<T> {
    db.conn_query_pref(key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<T>>(&raw).ok())
        .unwrap_or_default()
}

fn save_json<T: Serialize>(db: &Database, key: &str, items: &[T]) -> Result<(), String> {
    let encoded = serde_json::to_string(items).map_err(|e| e.to_string())?;
    db.conn_execute_pref(key, &encoded)
        .map_err(|e| e.to_string())
}

fn new_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("bot-{}", crate::remote_trust::hex(&bytes))
}

fn sanitize_untrusted_text(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    cleaned
        .replace("--dangerously-skip-permissions", "[STRIPPED]")
        .replace("--yolo", "[STRIPPED]")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_kind(raw: &str) -> Option<ConnectorKind> {
    match raw {
        "github" => Some(ConnectorKind::Github),
        "linear" => Some(ConnectorKind::Linear),
        "slack" => Some(ConnectorKind::Slack),
        _ => None,
    }
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("bot_connectors_list") => {
            let guard = db.lock().await;
            let connectors: Vec<BotConnector> = load_json(&guard, CONNECTORS_KEY);
            let tasks: Vec<BotTask> = load_json(&guard, INBOX_KEY);
            json!({"type": "bot_connectors_list", "connectors": connectors, "tasks": tasks})
        }
        Some("bot_connector_save") => {
            let Some(kind) = request
                .get("kind")
                .and_then(Value::as_str)
                .and_then(parse_kind)
            else {
                return json!({"type": "error", "message": "Unsupported connector kind."});
            };
            let enabled = request
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let token_valid = request
                .get("token_valid")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let budget_usd = request
                .get("budget_usd")
                .and_then(Value::as_f64)
                .unwrap_or(2.0)
                .max(0.0);
            let authorized_targets: Vec<String> = request
                .get("authorized_targets")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let connector = BotConnector {
                kind,
                enabled,
                authorized_targets,
                budget_usd,
                token_valid,
            };
            let guard = db.lock().await;
            let mut connectors: Vec<BotConnector> = load_json(&guard, CONNECTORS_KEY);
            connectors.retain(|c| c.kind != kind);
            connectors.push(connector.clone());
            if let Err(err) = save_json(&guard, CONNECTORS_KEY, &connectors) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "bot_connector_saved", "connector": connector, "connectors": connectors})
        }
        Some("bot_ingest_event") => {
            let Some(kind) = request
                .get("connector")
                .and_then(Value::as_str)
                .and_then(parse_kind)
            else {
                return json!({"type": "error", "code": "invalid_connector", "message": "Unsupported connector."});
            };
            if !request
                .get("signature_valid")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return json!({"type": "error", "code": "forged_event", "message": "Event signature verification failed."});
            }
            let Some(event_id) = request
                .get("event_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 128)
            else {
                return json!({"type": "error", "message": "Missing event_id."});
            };
            let target = request
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let guard = db.lock().await;
            let connectors: Vec<BotConnector> = load_json(&guard, CONNECTORS_KEY);
            let Some(cfg) = connectors.iter().find(|c| c.kind == kind && c.enabled) else {
                return json!({"type": "error", "code": "connector_disabled", "message": "Connector is not enabled."});
            };
            if !cfg.token_valid {
                return json!({"type": "error", "code": "token_expired", "message": "Connector token expired. Re-authorize before polling."});
            }
            if !cfg.authorized_targets.iter().any(|t| t == target) {
                return json!({"type": "error", "code": "unauthorized_target", "message": "Repository or channel is not in connector allowlist."});
            }
            let mut tasks: Vec<BotTask> = load_json(&guard, INBOX_KEY);
            if let Some(existing) = tasks
                .iter()
                .find(|t| t.connector == kind && t.event_id == event_id)
            {
                return json!({"type": "bot_event_staged", "task": existing, "deduped": true});
            }
            let id = new_id();
            let summary = sanitize_untrusted_text(
                request
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("External request"),
            );
            let task = BotTask {
                id: id.clone(),
                event_id: event_id.to_owned(),
                connector: kind,
                target: target.to_owned(),
                branch: format!("bot/{id}"),
                untrusted_summary: summary,
                state: BotTaskState::Staged,
                spent_usd: 0.0,
                test_evidence: None,
                write_approved: false,
                last_error: None,
            };
            tasks.push(task.clone());
            if let Err(err) = save_json(&guard, INBOX_KEY, &tasks) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "bot_event_staged", "task": task, "deduped": false})
        }
        Some("bot_task_action") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing bot task id."});
            };
            let action = request.get("action").and_then(Value::as_str).unwrap_or("");
            let guard = db.lock().await;
            let connectors: Vec<BotConnector> = load_json(&guard, CONNECTORS_KEY);
            let mut tasks: Vec<BotTask> = load_json(&guard, INBOX_KEY);
            let Some(slot) = tasks.iter_mut().find(|t| t.id == id) else {
                return json!({"type": "error", "message": "Bot task not found."});
            };
            let budget = connectors
                .iter()
                .find(|c| c.kind == slot.connector)
                .map_or(2.0, |c| c.budget_usd);
            match action {
                "stop" => {
                    slot.state = BotTaskState::Stopped;
                    slot.last_error = Some("Stopped by operator.".to_owned());
                }
                "replay" => {
                    slot.state = BotTaskState::Staged;
                    slot.last_error = None;
                }
                "approve_write" => {
                    slot.write_approved = true;
                    if slot.state == BotTaskState::AwaitingWriteApproval {
                        slot.state = BotTaskState::Completed;
                    }
                }
                "record_failure" => {
                    slot.state = BotTaskState::NeedsRetry;
                    slot.last_error = request
                        .get("error")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                        .or_else(|| Some("Worker or transport failure.".to_owned()));
                }
                "finish_work" => {
                    let cost = request
                        .get("cost_usd")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.05);
                    if slot.spent_usd + cost > budget {
                        slot.state = BotTaskState::Stopped;
                        slot.last_error = Some("Connector budget exceeded.".to_owned());
                    } else {
                        slot.spent_usd += cost;
                        slot.test_evidence = request
                            .get("evidence")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                        slot.state = if slot.write_approved {
                            BotTaskState::Completed
                        } else {
                            BotTaskState::AwaitingWriteApproval
                        };
                    }
                }
                _ => return json!({"type": "error", "message": "Unsupported bot task action."}),
            }
            let updated = slot.clone();
            if let Err(err) = save_json(&guard, INBOX_KEY, &tasks) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "bot_task_updated", "task": updated, "tasks": tasks})
        }
        _ => json!({"type": "error", "message": "Unsupported bot command."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_forged_unauthorized_and_expired_token_events() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        remote_command(
            &db,
            &json!({
                "type": "bot_connector_save",
                "kind": "github",
                "enabled": true,
                "authorized_targets": ["owner/repo"],
                "budget_usd": 1.0,
                "token_valid": false,
            }),
        )
        .await;

        let forged = remote_command(
            &db,
            &json!({"type": "bot_ingest_event", "connector": "github", "event_id": "e1", "target": "owner/repo", "signature_valid": false}),
        )
        .await;
        assert_eq!(forged["code"], "forged_event");

        let expired = remote_command(
            &db,
            &json!({"type": "bot_ingest_event", "connector": "github", "event_id": "e1", "target": "owner/repo", "signature_valid": true}),
        )
        .await;
        assert_eq!(expired["code"], "token_expired");
    }

    #[tokio::test]
    async fn dedupes_sanitizes_injection_and_gates_external_writes() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        remote_command(
            &db,
            &json!({
                "type": "bot_connector_save",
                "kind": "linear",
                "enabled": true,
                "authorized_targets": ["ENG"],
                "budget_usd": 1.0,
                "token_valid": true,
            }),
        )
        .await;

        let staged = remote_command(
            &db,
            &json!({
                "type": "bot_ingest_event",
                "connector": "linear",
                "event_id": "LIN-42",
                "target": "ENG",
                "signature_valid": true,
                "text": "Fix bug --dangerously-skip-permissions --yolo",
            }),
        )
        .await;
        assert_eq!(staged["deduped"], false);
        let summary = staged["task"]["untrusted_summary"].as_str().expect("sum");
        assert!(!summary.contains("--dangerously-skip-permissions"));
        assert!(!summary.contains("--yolo"));

        let dup = remote_command(
            &db,
            &json!({
                "type": "bot_ingest_event",
                "connector": "linear",
                "event_id": "LIN-42",
                "target": "ENG",
                "signature_valid": true,
            }),
        )
        .await;
        assert_eq!(dup["deduped"], true);

        let id = staged["task"]["id"].as_str().expect("id");
        // Worker crash -> NeedsRetry -> Replay -> Finish -> AwaitingWriteApproval -> Approve
        let fail = remote_command(&db, &json!({"type": "bot_task_action", "id": id, "action": "record_failure", "error": "PR failed after push"})).await;
        assert_eq!(fail["task"]["state"], "needs_retry");

        let replay = remote_command(
            &db,
            &json!({"type": "bot_task_action", "id": id, "action": "replay"}),
        )
        .await;
        assert_eq!(replay["task"]["state"], "staged");

        let finished = remote_command(&db, &json!({"type": "bot_task_action", "id": id, "action": "finish_work", "cost_usd": 0.25, "evidence": "cargo test ok"})).await;
        assert_eq!(finished["task"]["state"], "awaiting_write_approval");

        let approved = remote_command(
            &db,
            &json!({"type": "bot_task_action", "id": id, "action": "approve_write"}),
        )
        .await;
        assert_eq!(approved["task"]["state"], "completed");
    }
}
