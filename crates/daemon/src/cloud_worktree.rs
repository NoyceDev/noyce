//! Cloud worktree sandboxes (`25-cloud-worktree`): not available in this version.
//!
//! No cloud provider is connected, so nothing can be started. Earlier builds recorded a sandbox
//! entry with an estimated price without starting anything; this module now refuses to preview or
//! start one, and keeps only list, reconcile and teardown so any old entries can be cleared.

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "cloud_worktree_envs";

/// Plain answer for any request to preview or start a cloud sandbox.
pub(crate) const NOT_AVAILABLE: &str = "Cloud sandboxes are not available in this version of Noyce, so nothing was started. Run agents on this computer, or on a machine you reach over SSH (Devices > SSH).";

/// Cloud worktree environment lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CloudEnvState {
    Active,
    Orphaned,
    TornDown,
}

/// Entry recorded by an earlier build. Only the fields needed to list and clear it are read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CloudWorktreeEnv {
    pub id: String,
    pub state: CloudEnvState,
    #[serde(flatten)]
    pub rest: serde_json::Map<String, Value>,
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

fn not_available() -> Value {
    json!({"type": "error", "code": "not_available", "message": NOT_AVAILABLE})
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("cloud_env_list") => {
            let guard = db.lock().await;
            json!({
                "type": "cloud_env_list",
                "available": false,
                "envs": load_envs(&guard),
                "note": NOT_AVAILABLE,
            })
        }
        Some("cloud_env_preview" | "cloud_env_provision") => not_available(),
        // Old entries never started anything: clearing them only tidies the saved list.
        Some("cloud_env_reconcile") => {
            let guard = db.lock().await;
            let mut envs = load_envs(&guard);
            let mut cleaned_ids = Vec::new();
            for env in &mut envs {
                if env.state != CloudEnvState::TornDown {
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
                return json!({"type": "error", "message": "That cloud sandbox entry is already gone."});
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
    async fn preview_and_provision_refuse_without_recording_or_pricing_anything() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        for kind in ["cloud_env_preview", "cloud_env_provision"] {
            let reply = remote_command(
                &db,
                &json!({"type": kind, "idempotency_key": "k1", "ttl_minutes": 60, "budget_usd": 0.5}),
            )
            .await;
            assert_eq!(reply["type"], "error", "{kind}");
            assert_eq!(reply["code"], "not_available", "{kind}");
            assert!(reply.get("estimated_total_usd").is_none(), "{kind}");
            assert!(!reply["message"].as_str().unwrap_or("").contains('$'));
        }
        let list = remote_command(&db, &json!({"type": "cloud_env_list"})).await;
        assert_eq!(list["available"], false);
        assert_eq!(list["envs"].as_array().map(Vec::len), Some(0));
        assert!(
            db.lock()
                .await
                .conn_query_pref(PREF_KEY)
                .expect("read")
                .is_none()
        );
    }

    #[tokio::test]
    async fn entries_from_earlier_builds_can_still_be_listed_and_cleared() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let old = r#"[{"id":"cenv-1","idempotency_key":"k1","session_id":"","provider":"sandbox","region":"iad","state":"active","cost_basis":"estimated","estimated_hourly_usd":0.08,"max_budget_usd":0.5,"access_bind":"127.0.0.1","created_at":"2026-01-01T00:00:00Z","expires_at":"2099-01-01T00:00:00Z"},{"id":"cenv-2","state":"orphaned"}]"#;
        db.lock()
            .await
            .conn_execute_pref(PREF_KEY, old)
            .expect("fixture");
        let list = remote_command(&db, &json!({"type": "cloud_env_list"})).await;
        assert_eq!(list["envs"].as_array().map(Vec::len), Some(2));

        let torn =
            remote_command(&db, &json!({"type": "cloud_env_teardown", "id": "cenv-1"})).await;
        assert_eq!(torn["type"], "cloud_env_torn_down");
        assert_eq!(torn["envs"][0]["state"], "torn_down");
        assert_eq!(torn["envs"][0]["region"], "iad", "other fields are kept");

        let reconciled = remote_command(&db, &json!({"type": "cloud_env_reconcile"})).await;
        assert_eq!(reconciled["cleaned_ids"], json!(["cenv-2"]));
    }
}
