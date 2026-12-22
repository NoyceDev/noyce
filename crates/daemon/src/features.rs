//! Off-by-default feature toggles API and Remote RPC handlers (E3, ADR 0049).

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_core::FeatureToggles;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Returns the current E3 feature toggles.
///
/// # Errors
/// Returns `StatusCode::UNAUTHORIZED` on invalid auth or `StatusCode::INTERNAL_SERVER_ERROR` on DB failure.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = Arc::clone(&state.db);
    let toggles = tokio::task::spawn_blocking(move || db.blocking_lock().get_feature_toggles())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut reply = json!(toggles);
    // The setting is shown only where this copy of Noyce came with the program for it.
    reply["code_map_available"] = json!(noyce_pty::code_map::binary().is_some());
    Ok(Json(reply))
}

/// Persists updated E3 feature toggles.
///
/// # Errors
/// Returns `StatusCode::UNAUTHORIZED` on invalid auth or `StatusCode::INTERNAL_SERVER_ERROR` on DB failure.
pub(crate) async fn post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(toggles): Json<FeatureToggles>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        db.blocking_lock().set_feature_toggles(&toggles)?;
        take_back(&toggles);
        Ok::<_, noyce_store::Error>(())
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(toggles))
}

/// Undoes what a setting that is off now had put on this computer.
fn take_back(toggles: &FeatureToggles) {
    // Noyce's entry in Antigravity's own MCP config (a WSL distro's copy goes at its next launch
    // from Noyce).
    if !toggles.agent_tools_enabled {
        noyce_pty::agent_tools::remove_antigravity_entry(&noyce_platform::user_home_dir());
    }
    if !toggles.code_map_enabled {
        noyce_pty::code_map::clear_all(&noyce_platform::noyce_home());
    }
}

/// Handles E2EE Remote `features.get` and `features.set` requests.
pub(crate) async fn handle_remote(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("features.get") => match db.lock().await.get_feature_toggles() {
            Ok(toggles) => json!({ "type": "features", "features": toggles }),
            Err(err) => {
                json!({ "type": "error", "message": format!("Failed to load feature toggles: {err}") })
            }
        },
        Some("features.set") => {
            let Some(raw) = request.get("features") else {
                return json!({ "type": "error", "message": "Missing features payload" });
            };
            let Ok(toggles) = serde_json::from_value::<FeatureToggles>(raw.clone()) else {
                return json!({ "type": "error", "message": "Invalid features payload" });
            };
            let saved = db.lock().await.set_feature_toggles(&toggles);
            match saved {
                Ok(()) => {
                    let off = toggles;
                    let _ = tokio::task::spawn_blocking(move || take_back(&off)).await;
                    json!({ "type": "features", "features": toggles })
                }
                Err(err) => {
                    json!({ "type": "error", "message": format!("Failed to save feature toggles: {err}") })
                }
            }
        }
        _ => json!({ "type": "error", "message": "Unsupported feature toggle request" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{AppState, build_router};
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn feature_defaults_and_roundtrip() {
        let dir = tempdir().expect("tempdir");
        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("open db"),
        ));

        let initial = handle_remote(&db, &json!({ "type": "features.get" })).await;
        assert_eq!(initial["type"], "features");
        assert_eq!(initial["features"]["scheduled_messages_enabled"], true);
        assert_eq!(
            initial["features"]["account_sync_enabled"], false,
            "signing in never starts account sync on its own"
        );
        assert_eq!(initial["features"]["usage_history_sync_enabled"], false);
        assert_eq!(initial["features"]["agent_tools_enabled"], true);
        // Toggles saved before this setting existed keep agent tools on.
        let older: FeatureToggles =
            serde_json::from_str(r#"{"scheduled_messages_enabled":false}"#).expect("older");
        assert!(older.agent_tools_enabled);
        assert_eq!(initial["features"]["agent_web_enabled"], true);
        assert!(
            older.agent_web_enabled,
            "agents keep the web after an update"
        );
        assert_eq!(initial["features"]["agent_browser_control_enabled"], true);
        assert!(older.agent_browser_control_enabled);

        // Turning one off is saved, and turning it back on is saved too.
        let off = FeatureToggles {
            scheduled_messages_enabled: false,
            account_sync_enabled: false,
            usage_history_sync_enabled: false,
            keep_awake_for_remote: false,
            agent_tools_enabled: false,
            agent_web_enabled: false,
            agent_browser_control_enabled: false,
            code_map_enabled: true,
            agent_device_control_enabled: false,
        };
        let stored = handle_remote(&db, &json!({ "type": "features.set", "features": off })).await;
        assert_eq!(stored["features"]["scheduled_messages_enabled"], false);
        assert_eq!(stored["features"]["agent_web_enabled"], false);
        assert!(
            !db.lock()
                .await
                .get_feature_toggles()
                .expect("toggles")
                .agent_web_enabled,
            "turning the web off is saved"
        );
        assert_eq!(
            handle_remote(&db, &json!({ "type": "features.get" })).await["features"]["account_sync_enabled"],
            false,
            "an explicit choice is never overwritten by the default"
        );

        let updated = FeatureToggles {
            scheduled_messages_enabled: true,
            account_sync_enabled: true,
            usage_history_sync_enabled: true,
            keep_awake_for_remote: true,
            agent_tools_enabled: true,
            agent_web_enabled: true,
            agent_browser_control_enabled: true,
            code_map_enabled: true,
            agent_device_control_enabled: true,
        };
        let remote_set =
            handle_remote(&db, &json!({ "type": "features.set", "features": updated })).await;
        assert_eq!(remote_set["features"]["scheduled_messages_enabled"], true);
        assert_eq!(remote_set["features"]["account_sync_enabled"], true);

        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/settings/features")
                    .header("authorization", "Bearer test-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), 8192).await.expect("body");
        let parsed: FeatureToggles = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(parsed, updated);
    }
}
