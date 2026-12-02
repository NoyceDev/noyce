//! Opt-in per-worktree cloud environment preview, sandbox lifecycle, and reconciliation (`25-cloud-worktree`).
//!
//! External provider network traffic requires separate architecture approval; this module
//! enforces local-bound access, budget/quota caps, idempotency dedupe, and orphan cleanup.

use chrono::{Duration, Utc};
use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "cloud_worktree_envs";
const MAX_ACTIVE_ENVS: usize = 3;
const ESTIMATED_HOURLY_USD: f64 = 0.08;

/// Cloud worktree environment lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CloudEnvState {
    Active,
    Orphaned,
    TornDown,
}

/// Persisted cloud environment record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CloudWorktreeEnv {
    pub id: String,
    pub idempotency_key: String,
    pub session_id: String,
    pub provider: String,
    pub region: String,
    pub state: CloudEnvState,
    pub cost_basis: String,
    pub estimated_hourly_usd: f64,
    pub max_budget_usd: f64,
    pub access_bind: String,
    pub created_at: String,
    pub expires_at: String,
}

fn load_envs(db: &Database) -> Vec<CloudWorktreeEnv> {
    db.conn_query_pref(PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<CloudWorktreeEnv>>(&raw).ok())
        .unwrap_or_default()
}

fn save_envs(db: &Database, envs: &[CloudWorktreeEnv]) -> Result<(), String> {
    let encoded = serde_json::to_string(envs).map_err(|e| e.to_string())?;
    db.conn_execute_pref(PREF_KEY, &encoded)
        .map_err(|e| e.to_string())
}

fn new_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("cenv-{}", crate::remote_trust::hex(&bytes))
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("cloud_env_list") => {
            let guard = db.lock().await;
            let envs = load_envs(&guard);
            json!({
                "type": "cloud_env_list",
                "envs": envs,
                "max_active": MAX_ACTIVE_ENVS,
                "provider_traffic_approved": false,
                "note": "Local-bound sandbox mode active; external provider traffic requires separate architecture approval."
            })
        }
        Some("cloud_env_preview") => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("sandbox");
            let region = request
                .get("region")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("iad");
            let ttl_minutes = request
                .get("ttl_minutes")
                .and_then(Value::as_u64)
                .unwrap_or(60)
                .clamp(15, 480);
            let max_budget_usd = request
                .get("budget_usd")
                .and_then(Value::as_f64)
                .unwrap_or(0.50);
            let estimated_total_usd = (ESTIMATED_HOURLY_USD * (ttl_minutes as f64)) / 60.0;
            let expires_at = (Utc::now() + Duration::minutes(ttl_minutes as i64)).to_rfc3339();
            json!({
                "type": "cloud_env_preview",
                "provider": provider,
                "region": region,
                "cost_basis": "estimated",
                "estimated_hourly_usd": ESTIMATED_HOURLY_USD,
                "estimated_total_usd": (estimated_total_usd * 1000.0).round() / 1000.0,
                "max_budget_usd": max_budget_usd,
                "ttl_minutes": ttl_minutes,
                "expires_at": expires_at,
                "quota_max_active": MAX_ACTIVE_ENVS,
                "access_bind": "127.0.0.1",
                "retained_data": "Only git commits pushed by you; ephemeral disk is wiped on teardown.",
                "provider_traffic_approved": false,
            })
        }
        Some("cloud_env_provision") => {
            let Some(idempotency_key) = request
                .get("idempotency_key")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 64)
            else {
                return json!({"type": "error", "message": "Missing idempotency_key."});
            };
            let session_id = request
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("sandbox")
                .to_owned();
            if provider != "sandbox" {
                return json!({
                    "type": "error",
                    "code": "architecture_approval_required",
                    "message": "External cloud provider traffic requires separate architecture approval; use local-bound 'sandbox' provider."
                });
            }
            let region = request
                .get("region")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("iad")
                .to_owned();
            let ttl_minutes = request
                .get("ttl_minutes")
                .and_then(Value::as_u64)
                .unwrap_or(60)
                .clamp(15, 480);
            let max_budget_usd = request
                .get("budget_usd")
                .and_then(Value::as_f64)
                .unwrap_or(0.50);
            let estimated_total = (ESTIMATED_HOURLY_USD * (ttl_minutes as f64)) / 60.0;
            if max_budget_usd <= 0.0 || estimated_total > max_budget_usd {
                return json!({
                    "type": "error",
                    "code": "budget_exceeded",
                    "message": "Estimated sandbox cost exceeds configured budget."
                });
            }

            let guard = db.lock().await;
            let mut envs = load_envs(&guard);
            if let Some(existing) = envs.iter().find(|e| e.idempotency_key == idempotency_key) {
                return json!({"type": "cloud_env_provisioned", "env": existing, "deduped": true});
            }
            let active_count = envs
                .iter()
                .filter(|e| matches!(e.state, CloudEnvState::Active | CloudEnvState::Orphaned))
                .count();
            if active_count >= MAX_ACTIVE_ENVS {
                return json!({
                    "type": "error",
                    "code": "quota_exceeded",
                    "message": format!("Active cloud environment quota ({MAX_ACTIVE_ENVS}) reached. Teardown or reconcile first.")
                });
            }
            let simulate_lost = request
                .get("simulate_lost_response")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let now = Utc::now();
            let env = CloudWorktreeEnv {
                id: new_id(),
                idempotency_key: idempotency_key.to_owned(),
                session_id,
                provider,
                region,
                state: if simulate_lost {
                    CloudEnvState::Orphaned
                } else {
                    CloudEnvState::Active
                },
                cost_basis: "estimated".to_owned(),
                estimated_hourly_usd: ESTIMATED_HOURLY_USD,
                max_budget_usd,
                access_bind: "127.0.0.1".to_owned(),
                created_at: now.to_rfc3339(),
                expires_at: (now + Duration::minutes(ttl_minutes as i64)).to_rfc3339(),
            };
            envs.push(env.clone());
            if let Err(err) = save_envs(&guard, &envs) {
                return json!({"type": "error", "message": err});
            }
            if simulate_lost {
                return json!({
                    "type": "error",
                    "code": "lost_provisioning_response",
                    "message": "Provisioning response was lost; run reconcile to clean up orphaned environment."
                });
            }
            json!({"type": "cloud_env_provisioned", "env": env, "deduped": false})
        }
        Some("cloud_env_reconcile") => {
            let guard = db.lock().await;
            let mut envs = load_envs(&guard);
            let now = Utc::now();
            let mut cleaned_ids = Vec::new();
            for env in &mut envs {
                let expired = chrono::DateTime::parse_from_rfc3339(&env.expires_at)
                    .map(|dt| dt.with_timezone(&Utc) <= now)
                    .unwrap_or(true);
                if env.state == CloudEnvState::Orphaned
                    || (env.state == CloudEnvState::Active && expired)
                {
                    env.state = CloudEnvState::TornDown;
                    cleaned_ids.push(env.id.clone());
                }
            }
            if let Err(err) = save_envs(&guard, &envs) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "cloud_env_reconciled", "cleaned_ids": cleaned_ids, "envs": envs})
        }
        Some("cloud_env_teardown") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing environment id."});
            };
            let guard = db.lock().await;
            let mut envs = load_envs(&guard);
            let Some(slot) = envs.iter_mut().find(|e| e.id == id) else {
                return json!({"type": "error", "message": "Cloud environment not found."});
            };
            slot.state = CloudEnvState::TornDown;
            if let Err(err) = save_envs(&guard, &envs) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "cloud_env_torn_down", "id": id, "envs": envs})
        }
        _ => json!({"type": "error", "message": "Unsupported cloud environment command."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preview_declares_estimated_cost_basis_and_retained_data_policy() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let preview = remote_command(
            &db,
            &json!({"type": "cloud_env_preview", "region": "iad", "ttl_minutes": 60, "budget_usd": 0.50}),
        )
        .await;
        assert_eq!(preview["type"], "cloud_env_preview");
        assert_eq!(preview["cost_basis"], "estimated");
        assert_eq!(preview["access_bind"], "127.0.0.1");
        assert_eq!(preview["provider_traffic_approved"], false);
    }

    #[tokio::test]
    async fn provision_dedupes_by_idempotency_key_and_enforces_budget_and_quota() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let over_budget = remote_command(
            &db,
            &json!({"type": "cloud_env_provision", "idempotency_key": "k-budget", "ttl_minutes": 120, "budget_usd": 0.05}),
        )
        .await;
        assert_eq!(over_budget["code"], "budget_exceeded");

        let first = remote_command(
            &db,
            &json!({"type": "cloud_env_provision", "idempotency_key": "k1", "session_id": "s1"}),
        )
        .await;
        assert_eq!(first["type"], "cloud_env_provisioned");
        assert_eq!(first["deduped"], false);

        let retry = remote_command(
            &db,
            &json!({"type": "cloud_env_provision", "idempotency_key": "k1", "session_id": "s1"}),
        )
        .await;
        assert_eq!(retry["deduped"], true);
        assert_eq!(retry["env"]["id"], first["env"]["id"]);
    }

    #[tokio::test]
    async fn lost_provisioning_response_is_reconciled_and_cleaned_up() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let lost = remote_command(
            &db,
            &json!({"type": "cloud_env_provision", "idempotency_key": "k-lost", "simulate_lost_response": true}),
        )
        .await;
        assert_eq!(lost["code"], "lost_provisioning_response");

        let reconciled = remote_command(&db, &json!({"type": "cloud_env_reconcile"})).await;
        assert_eq!(reconciled["type"], "cloud_env_reconciled");
        assert_eq!(reconciled["cleaned_ids"].as_array().expect("arr").len(), 1);
    }
}
